//! Runs tools over files: scheduling, progress, cancellation, isolation of failures and undo.

use crate::ctx::{CallCtx, CancelToken, Ctx, Note, Outcome};
use crate::env::Env;
use crate::error::{Error, ErrorCode, Result};
use crate::input::InputItem;
use crate::kind::FileKind;
use crate::memory::MemoryBudget;
use crate::names::stem_of;
use crate::output::{Committer, OutputOptions, collect_name, to_trash};
use crate::params::Params;
use crate::registry::{Registry, Runner, ToolDef};
use crate::spec::{Arity, Cost, Produces, ToolSpec};
use crate::workflow::Workflow;
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub type JobId = u64;

#[derive(Debug, Clone, Deserialize)]
pub struct JobRequest {
    pub tool: String,
    pub inputs: Vec<InputItem>,
    #[serde(default)]
    pub params: Map<String, Value>,
    #[serde(default)]
    pub output: OutputOptions,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OutFile {
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobEvent {
    Queued {
        job: JobId,
        tool: String,
        total: usize,
    },
    ItemStarted {
        job: JobId,
        index: usize,
    },
    ItemProgress {
        job: JobId,
        index: usize,
        value: f32,
    },
    ItemDone {
        job: JobId,
        index: usize,
        outputs: Vec<OutFile>,
        bytes_in: u64,
        ms: u64,
        report: Option<Value>,
        note: Option<Note>,
    },
    ItemSkipped {
        job: JobId,
        index: usize,
    },
    ItemFailed {
        job: JobId,
        index: usize,
        error: Error,
    },
    Finished {
        job: JobId,
        summary: JobSummary,
    },
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct JobSummary {
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cancelled: bool,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub ms: u64,
    /// Every file delivered, in input order.
    pub outputs: Vec<OutFile>,
    pub reports: Vec<Value>,
    pub errors: Vec<(usize, Error)>,
    pub can_undo: bool,
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: &JobEvent);
}

impl EventSink for () {
    fn emit(&self, _: &JobEvent) {}
}

/// Runs `f`, turning a panic (a bug, usually in a third-party decoder) into an ordinary error.
pub fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let msg = p.downcast_ref::<&str>().map(ToString::to_string).or_else(|| p.downcast_ref::<String>().cloned());
        Err(Error::internal(format!("panic: {}", msg.unwrap_or_default())))
    })
}

/// Counting semaphore shared by all jobs, in units of CPU cores.
struct Permits {
    free: Mutex<usize>,
    changed: Condvar,
}

struct Permit<'a>(&'a Permits, usize);

impl Permits {
    fn acquire(&self, n: usize, cancel: &CancelToken) -> Result<Permit<'_>> {
        let mut free = self.free.lock();
        while *free < n {
            cancel.check()?;
            self.changed.wait_for(&mut free, Duration::from_millis(50));
        }
        *free -= n;
        Ok(Permit(self, n))
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.0.free.lock() += self.1;
        self.0.changed.notify_all();
    }
}

struct UndoRecord {
    job: JobId,
    created: Vec<PathBuf>,
    trashed: Vec<PathBuf>,
}

const UNDO_DEPTH: usize = 30;
/// Decoders for nested formats recurse; the 2 MB default is not enough for hostile files.
const STACK: usize = 16 << 20;
const PROGRESS_INTERVAL_MS: u64 = 60;

pub struct Engine {
    pub registry: Arc<Registry>,
    pub env: Env,
    sink: Arc<dyn EventSink>,
    memory: Arc<MemoryBudget>,
    permits: Permits,
    cores: usize,
    next_id: AtomicU64,
    running: Mutex<HashMap<JobId, CancelToken>>,
    undo: Mutex<VecDeque<UndoRecord>>,
}

struct ItemResult {
    outcome: Outcome,
    files: Vec<OutFile>,
    trashed: Vec<PathBuf>,
    skipped: bool,
}

/// Work shared by the threads of one job.
struct Job<'a> {
    id: JobId,
    cancel: CancelToken,
    commit: &'a Committer,
}

impl Engine {
    pub fn new(registry: Registry, env: Env, sink: Arc<dyn EventSink>) -> Arc<Self> {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        Arc::new(Self {
            registry: Arc::new(registry),
            env,
            sink,
            memory: MemoryBudget::for_this_machine(),
            permits: Permits { free: Mutex::new(cores), changed: Condvar::new() },
            cores,
            next_id: AtomicU64::new(1),
            running: Mutex::default(),
            undo: Mutex::default(),
        })
    }

    /// Validates and starts a job in the background.
    pub fn submit(self: &Arc<Self>, req: JobRequest) -> Result<JobId> {
        self.check(&req)?;
        let (id, cancel) = self.open();
        let me = self.clone();
        self.spawn(move || {
            let _ = me.execute(id, &cancel, &req);
        })?;
        Ok(id)
    }

    /// Runs a job on the calling thread and returns its summary.
    pub fn run(&self, req: &JobRequest) -> Result<JobSummary> {
        self.check(req)?;
        let (id, cancel) = self.open();
        self.execute(id, &cancel, req)
    }

    pub fn submit_workflow(self: &Arc<Self>, wf: Workflow, inputs: Vec<InputItem>) -> Result<JobId> {
        self.check_workflow(&wf, &inputs)?;
        let (id, cancel) = self.open();
        let me = self.clone();
        self.spawn(move || {
            let _ = me.execute_workflow(id, &cancel, &wf, &inputs);
        })?;
        Ok(id)
    }

    pub fn run_workflow(&self, wf: &Workflow, inputs: &[InputItem]) -> Result<JobSummary> {
        self.check_workflow(wf, inputs)?;
        let (id, cancel) = self.open();
        self.execute_workflow(id, &cancel, wf, inputs)
    }

    pub fn cancel(&self, job: JobId) {
        if let Some(t) = self.running.lock().get(&job) {
            t.cancel();
        }
    }

    pub fn active_jobs(&self) -> usize {
        self.running.lock().len()
    }

    /// Runs a tool on one file into `dir`, outside of any job. Used for live previews.
    pub fn preview(
        &self,
        tool: &str,
        input: &Path,
        params: &Map<String, Value>,
        dir: &Path,
        cancel: CancelToken,
    ) -> Result<Outcome> {
        let def = self.registry.get(tool)?;
        let p = Params::resolve(&def.spec.params, params)?;
        let Runner::Each(f) = def.runner else {
            return Err(Error::unsupported("this tool has no single-file preview"));
        };
        let ctx = self.ctx(cancel, Box::new(|_| {}), dir.into(), stem_of(input));
        guard(|| f(&ctx, input, &p))
    }

    /// Runs a backend call for a dedicated screen.
    pub fn call(&self, name: &str, args: Value, cancel: CancelToken, progress: &(dyn Fn(Value) + Send + Sync)) -> Result<Value> {
        let f = self.registry.get_call(name)?;
        let ctx = CallCtx { env: &self.env, cancel, progress: Box::new(progress) };
        guard(|| f(&ctx, args))
    }

    /// Reverts a finished job: results go to the recycle bin and replaced originals come back.
    pub fn undo(&self, job: JobId) -> Result<usize> {
        let rec = {
            let mut undo = self.undo.lock();
            let i = undo.iter().position(|r| r.job == job);
            i.and_then(|i| undo.remove(i)).ok_or_else(|| Error::new(ErrorCode::NothingToDo, "nothing to undo"))?
        };
        // Locate the originals first: once the results are discarded, the newest entry for a replaced
        // path would be the result itself.
        let originals = find_in_trash(&rec.trashed)?;
        let mut n = 0;
        for p in rec.created.iter().filter(|p| p.exists()) {
            to_trash(p)?;
            n += 1;
        }
        restore(originals)?;
        Ok(n + rec.trashed.len())
    }

    fn spawn(&self, f: impl FnOnce() + Send + 'static) -> Result<()> {
        std::thread::Builder::new().name("xnz-job".into()).stack_size(STACK).spawn(f)?;
        Ok(())
    }

    fn open(&self) -> (JobId, CancelToken) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancel = CancelToken::default();
        self.running.lock().insert(id, cancel.clone());
        (id, cancel)
    }

    fn check(&self, req: &JobRequest) -> Result<()> {
        let def = self.registry.get(&req.tool)?;
        Params::resolve(&def.spec.params, &req.params)?;
        if !matches!(def.runner, Runner::Each(_) | Runner::Collect(_)) {
            return Err(Error::unsupported(format!("`{}` does not process files", req.tool)));
        }
        if req.inputs.is_empty() || req.inputs.len() < def.spec.min_inputs {
            return Err(Error::new(ErrorCode::NothingToDo, format!("needs at least {} file(s)", def.spec.min_inputs)));
        }
        Ok(())
    }

    fn check_workflow(&self, wf: &Workflow, inputs: &[InputItem]) -> Result<()> {
        let first = inputs.first().ok_or_else(|| Error::new(ErrorCode::NothingToDo, "no files"))?;
        wf.validate(&self.registry, FileKind::detect(&first.path)).map(|_| ())
    }

    fn ctx<'a>(
        &'a self,
        cancel: CancelToken,
        progress: Box<dyn Fn(f32) + Send + Sync + 'a>,
        stage: PathBuf,
        name: String,
    ) -> Ctx<'a> {
        Ctx { env: &self.env, cancel, progress, stage, name, memory: self.memory.clone() }
    }

    fn item_progress(&self, job: JobId, index: usize) -> Box<dyn Fn(f32) + Send + Sync + '_> {
        let start = Instant::now();
        let last = AtomicU64::new(0);
        Box::new(move |value| {
            let now = start.elapsed().as_millis() as u64;
            let prev = last.load(Ordering::Relaxed);
            if now >= prev + PROGRESS_INTERVAL_MS
                && last.compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
            {
                self.sink.emit(&JobEvent::ItemProgress { job, index, value });
            }
        })
    }

    fn weight(&self, cost: Cost) -> usize {
        match cost {
            Cost::Cpu | Cost::Io => 1,
            Cost::Heavy => (self.cores / 2).max(1),
        }
    }

    fn execute(&self, id: JobId, cancel: &CancelToken, req: &JobRequest) -> Result<JobSummary> {
        let def = self.registry.get(&req.tool)?;
        let params = Params::resolve(&def.spec.params, &req.params)?;
        let commit = Committer::new(req.output.clone(), stage_tag(id));
        let job = Job { id, cancel: cancel.clone(), commit: &commit };
        // Files that are joined into one are one unit of work, reported on the first item.
        let total = if def.spec.arity == Arity::Collect { 1 } else { req.inputs.len() };
        self.sink.emit(&JobEvent::Queued { job: id, tool: req.tool.clone(), total });
        let summary = match def.spec.arity {
            Arity::Each => {
                self.for_each(&job, &req.inputs, def.spec.cost, |index, item| self.run_each(&job, def, &params, index, item))
            }
            Arity::Collect => self.for_each(&job, &req.inputs[..1], def.spec.cost, |_, first| {
                self.run_collect(&job, def, &params, &req.inputs, first)
            }),
        };
        drop(commit); // Whoever hears "finished" must find no staging folder.
        Ok(self.close(id, summary))
    }

    fn run_each(&self, job: &Job, def: &ToolDef, params: &Params, index: usize, item: &InputItem) -> Result<ItemResult> {
        let Runner::Each(f) = def.runner else { unreachable!("checked on submit") };
        accept(&def.spec, &item.path)?;
        let progress = self.item_progress(job.id, index);
        if def.spec.produces == Produces::Report {
            let ctx = self.ctx(job.cancel.clone(), progress, PathBuf::new(), stem_of(&item.path));
            let outcome = guard(|| f(&ctx, &item.path, params))?;
            return Ok(ItemResult { outcome, files: vec![], trashed: vec![], skipped: false });
        }
        let dest = job.commit.dest_dir(item)?;
        let stage = job.commit.stage(&dest, index)?;
        let ctx = self.ctx(job.cancel.clone(), progress, stage.clone(), job.commit.name_for(&stem_of(&item.path), index));
        let outcome = guard(|| f(&ctx, &item.path, params))?;
        job.cancel.check()?;
        self.deliver(job, &stage, &dest, outcome, &item.path, def.spec.suffix)
    }

    fn run_collect(
        &self,
        job: &Job,
        def: &ToolDef,
        params: &Params,
        items: &[InputItem],
        first: &InputItem,
    ) -> Result<ItemResult> {
        let Runner::Collect(f) = def.runner else { unreachable!("checked on submit") };
        for i in items {
            accept(&def.spec, &i.path).map_err(|e| e.about(&i.path))?;
        }
        let paths: Vec<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
        let progress = self.item_progress(job.id, 0);
        if def.spec.produces == Produces::Report {
            let ctx = self.ctx(job.cancel.clone(), progress, PathBuf::new(), String::new());
            let outcome = guard(|| f(&ctx, &paths, params))?;
            return Ok(ItemResult { outcome, files: vec![], trashed: vec![], skipped: false });
        }
        let dest = job.commit.dest_dir(first)?;
        let stage = job.commit.stage(&dest, 0)?;
        let name = job.commit.name_for(&collect_name(&first.path, def.spec.suffix), 0);
        let ctx = self.ctx(job.cancel.clone(), progress, stage.clone(), name);
        let outcome = guard(|| f(&ctx, &paths, params))?;
        job.cancel.check()?;
        self.deliver(job, &stage, &dest, outcome, &first.path, def.spec.suffix)
    }

    fn deliver(&self, job: &Job, stage: &Path, dest: &Path, outcome: Outcome, source: &Path, suffix: &str) -> Result<ItemResult> {
        let d = job.commit.deliver(stage, dest, &outcome.outputs, source, suffix)?;
        let files = d.files.into_iter().map(|path| OutFile { size: size_of_path(&path), path }).collect();
        Ok(ItemResult { outcome, files, trashed: d.trashed, skipped: d.skipped })
    }

    /// Spreads items over a few threads. One item failing never stops the others.
    fn for_each<F>(&self, job: &Job, items: &[InputItem], cost: Cost, run: F) -> JobSummary
    where
        F: Fn(usize, &InputItem) -> Result<ItemResult> + Sync,
    {
        let start = Instant::now();
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, u64, Result<ItemResult>)>> = Mutex::default();
        let weight = self.weight(cost);
        let threads = match cost {
            Cost::Cpu => self.cores,
            Cost::Heavy => 2,
            Cost::Io => 4,
        }
        .min(items.len());

        let work = || {
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(index) else { break };
                let Ok(_permit) = job.cancel.check().and_then(|()| self.permits.acquire(weight, &job.cancel)) else { break };
                self.sink.emit(&JobEvent::ItemStarted { job: job.id, index });
                let t = Instant::now();
                let bytes_in = size_of_path(&item.path);
                let result = run(index, item);
                let ms = t.elapsed().as_millis() as u64;
                match &result {
                    Ok(r) if r.skipped => self.sink.emit(&JobEvent::ItemSkipped { job: job.id, index }),
                    Ok(r) => self.sink.emit(&JobEvent::ItemDone {
                        job: job.id,
                        index,
                        outputs: r.files.clone(),
                        bytes_in,
                        ms,
                        report: r.outcome.report.clone(),
                        note: r.outcome.note.clone(),
                    }),
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => self.sink.emit(&JobEvent::ItemFailed { job: job.id, index, error: e.clone() }),
                }
                results.lock().push((index, bytes_in, result));
            }
        };
        std::thread::scope(|s| {
            for _ in 1..threads {
                let spawned = std::thread::Builder::new().name("xnz-worker".into()).stack_size(STACK).spawn_scoped(s, work);
                if spawned.is_err() {
                    break; // Out of threads: carry on with the ones we have.
                }
            }
            work();
        });

        let mut results = results.into_inner();
        results.sort_by_key(|(i, ..)| *i);
        let mut sum = JobSummary { cancelled: job.cancel.is_cancelled(), ..Default::default() };
        let mut rec = UndoRecord { job: job.id, created: vec![], trashed: vec![] };
        for (index, bytes_in, r) in results {
            match r {
                Ok(r) if r.skipped => sum.skipped += 1,
                Ok(r) => {
                    sum.done += 1;
                    sum.bytes_in += bytes_in;
                    sum.bytes_out += r.files.iter().map(|f| f.size).sum::<u64>();
                    rec.created.extend(r.files.iter().map(|f| f.path.clone()));
                    rec.trashed.extend(r.trashed);
                    sum.outputs.extend(r.files);
                    sum.reports.extend(r.outcome.report);
                }
                Err(e) if e.is_cancelled() => {}
                Err(e) => {
                    sum.failed += 1;
                    sum.errors.push((index, e));
                }
            }
        }
        sum.ms = start.elapsed().as_millis() as u64;
        sum.can_undo = !rec.created.is_empty();
        if sum.can_undo {
            let mut undo = self.undo.lock();
            undo.push_back(rec);
            if undo.len() > UNDO_DEPTH {
                undo.pop_front();
            }
        }
        sum
    }

    fn close(&self, id: JobId, summary: JobSummary) -> JobSummary {
        self.running.lock().remove(&id);
        self.sink.emit(&JobEvent::Finished { job: id, summary: summary.clone() });
        summary
    }

    /// Steps before the first `Collect` run per file, in parallel, and are delivered per file. With a
    /// `Collect`, the per-file results are gathered in input order and the rest runs as one unit.
    fn execute_workflow(&self, id: JobId, cancel: &CancelToken, wf: &Workflow, inputs: &[InputItem]) -> Result<JobSummary> {
        let mut steps: Vec<(&ToolDef, Params)> = vec![];
        for (_, s) in wf.active_steps() {
            let def = self.registry.get(&s.tool)?;
            steps.push((def, Params::resolve(&def.spec.params, &s.params)?));
        }
        let split = steps.iter().position(|(d, _)| d.spec.arity == Arity::Collect).unwrap_or(steps.len());
        let (per_file, rest) = steps.split_at(split);
        let cost = if steps.iter().any(|(d, _)| d.spec.cost == Cost::Heavy) { Cost::Heavy } else { Cost::Cpu };
        let suffix = steps.last().map_or("-xnz", |(d, _)| d.spec.suffix);
        let commit = Committer::new(wf.output.clone(), stage_tag(id));
        let job = Job { id, cancel: cancel.clone(), commit: &commit };
        self.sink.emit(&JobEvent::Queued { job: id, tool: format!("workflow:{}", wf.id), total: inputs.len() });

        let summary = if rest.is_empty() {
            self.for_each(&job, inputs, cost, |index, item| {
                let dest = commit.dest_dir(item)?;
                let stage = commit.stage(&dest, index)?;
                let progress = self.item_progress(id, index);
                let (files, note) = self.chain(&job, per_file, vec![item.path.clone()], &*progress, Some((&stage, index)))?;
                let outcome = Outcome { outputs: files, report: None, note };
                self.deliver(&job, &stage, &dest, outcome, &item.path, suffix)
            })
        } else {
            // Reported per file: returning here would leave the job open for ever.
            let scratch = tempfile::Builder::new().prefix("xnz-wf-").tempdir().map_err(Error::from);
            let gathered: Mutex<Vec<(usize, Vec<PathBuf>)>> = Mutex::default();
            let mut sum = self.for_each(&job, inputs, cost, |index, item| {
                let dir = scratch.as_ref().map_err(Clone::clone)?.path().join(index.to_string());
                std::fs::create_dir_all(&dir)?;
                let progress = self.item_progress(id, index);
                let (files, note) = self.chain(&job, per_file, vec![item.path.clone()], &*progress, Some((&dir, index)))?;
                gathered.lock().push((index, files));
                let outcome = Outcome { outputs: vec![], report: None, note };
                Ok(ItemResult { outcome, files: vec![], trashed: vec![], skipped: false })
            });
            let mut gathered = gathered.into_inner();
            gathered.sort_by_key(|(i, _)| *i);
            let files: Vec<PathBuf> = gathered.into_iter().flat_map(|(_, f)| f).collect();
            if !cancel.is_cancelled() && !files.is_empty() {
                let tail = self.for_each(&job, &inputs[..1], cost, |_, first| {
                    let dest = commit.dest_dir(first)?;
                    let stage = commit.stage(&dest, 0)?;
                    let progress = self.item_progress(id, 0);
                    let (files, note) = self.chain(&job, rest, files.clone(), &*progress, Some((&stage, 0)))?;
                    let outcome = Outcome { outputs: files, report: None, note };
                    self.deliver(&job, &stage, &dest, outcome, &first.path, suffix)
                });
                sum.outputs = tail.outputs;
                sum.bytes_out = tail.bytes_out;
                sum.ms += tail.ms;
                sum.can_undo = tail.can_undo;
                sum.failed += tail.failed;
                sum.errors.extend(tail.errors);
            }
            sum
        };
        drop(commit); // Whoever hears "finished" must find no staging folder.
        Ok(self.close(id, summary))
    }

    /// Feeds `files` through `steps`. Only the last step writes to `last` (stage, index); the others
    /// use scratch folders that vanish on return.
    fn chain(
        &self,
        job: &Job,
        steps: &[(&ToolDef, Params)],
        mut files: Vec<PathBuf>,
        progress: &(dyn Fn(f32) + Send + Sync),
        last: Option<(&Path, usize)>,
    ) -> Result<(Vec<PathBuf>, Option<Note>)> {
        let mut note = None;
        // A step with nothing to do says nothing useful about a file that other steps did change.
        let telling = |n: &Note| steps.len() == 1 || !(n.code.starts_with("already_") || n.code.starts_with("no_"));
        let mut keep = vec![];
        if steps.is_empty() {
            // Nothing to do per file before a collecting step: hand the originals over.
            return Ok((files, None));
        }
        for (s, (def, params)) in steps.iter().enumerate() {
            let is_last = s + 1 == steps.len();
            let dir = match last {
                Some((stage, _)) if is_last => stage.to_path_buf(),
                _ => {
                    let t = tempfile::Builder::new().prefix("xnz-step-").tempdir()?;
                    let p = t.path().to_path_buf();
                    keep.push(t);
                    p
                }
            };
            let report = |f: f32| progress((s as f32 + f) / steps.len() as f32);
            let mut next = vec![];
            match def.runner {
                Runner::Each(f) => {
                    let many = files.len() > 1;
                    for (i, file) in files.iter().enumerate() {
                        job.cancel.check()?;
                        accept(&def.spec, file)?;
                        let mut name = stem_of(file);
                        if is_last {
                            name = job.commit.name_for(&name, if many { i } else { last.map_or(0, |l| l.1) });
                        }
                        // Siblings from a fan-out may share a name, so each gets its own folder first.
                        let sub = if is_last && !many { dir.clone() } else { dir.join(format!(".{i}")) };
                        std::fs::create_dir_all(&sub)?;
                        let total = files.len() as f32;
                        let ctx =
                            self.ctx(job.cancel.clone(), Box::new(move |v| report((i as f32 + v) / total)), sub.clone(), name);
                        let out = guard(|| f(&ctx, file, params))?;
                        next.extend(if is_last && many { hoist(&sub, &dir, &out.outputs)? } else { out.outputs });
                        note = out.note.filter(telling).or(note);
                    }
                }
                Runner::Collect(f) => {
                    for file in &files {
                        accept(&def.spec, file)?;
                    }
                    let name = collect_name(&files[0], def.spec.suffix);
                    let name = if is_last { job.commit.name_for(&name, 0) } else { name };
                    let ctx = self.ctx(job.cancel.clone(), Box::new(report), dir, name);
                    let out = guard(|| f(&ctx, &files, params))?;
                    next.extend(out.outputs);
                    note = out.note.filter(telling).or(note);
                }
                Runner::Text(_) | Runner::Ui => return Err(Error::unsupported(def.spec.id)),
            }
            files = next;
            if files.is_empty() {
                return Err(Error::new(ErrorCode::NothingToDo, format!("`{}` produced nothing", def.spec.id)));
            }
        }
        Ok((files, note))
    }
}

/// Moves everything in `from` up into `to`, numbering names that are already there.
fn hoist(from: &Path, to: &Path, outputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut moved: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut out = vec![];
    for o in outputs {
        let rel = o.strip_prefix(from).map_err(|_| Error::internal("tool wrote outside its staging area"))?;
        let mut parts = rel.components();
        let top = from.join(parts.next().ok_or_else(|| Error::internal("empty output path"))?);
        if !moved.contains_key(&top) {
            let target = crate::names::next_free(&to.join(top.file_name().unwrap_or_default()), |p| p.exists());
            std::fs::rename(&top, &target)?;
            moved.insert(top.clone(), target);
        }
        let rest = parts.as_path();
        out.push(if rest.as_os_str().is_empty() { moved[&top].clone() } else { moved[&top].join(rest) });
    }
    Ok(out)
}

fn stage_tag(id: JobId) -> String {
    format!("{}-{id}", std::process::id())
}

fn accept(spec: &ToolSpec, path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::new(ErrorCode::NotFound, path.display().to_string()));
    }
    let kind = FileKind::detect(path);
    if spec.accepts_kind(kind) { Ok(()) } else { Err(Error::unsupported(format!("{kind:?} is not accepted here"))) }
}

fn size_of_path(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| if m.is_file() { m.len() } else { 0 }).unwrap_or(0)
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
mod recycle {
    use super::*;
    use crate::names::same_path;
    pub type Item = trash::TrashItem;

    fn fail(e: trash::Error) -> Error {
        Error::internal(format!("recycle bin: {e}"))
    }

    /// The newest entry for each path, which is the one this job put there.
    pub fn find_in_trash(paths: &[PathBuf]) -> Result<Vec<Item>> {
        if paths.is_empty() {
            return Ok(vec![]);
        }
        let mut items = trash::os_limited::list().map_err(fail)?;
        items.sort_by_key(|i| std::cmp::Reverse(i.time_deleted));
        paths
            .iter()
            .map(|p| {
                let at = items.iter().position(|i| same_path(&i.original_path(), p));
                at.map(|i| items.remove(i))
                    .ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no longer in the recycle bin: {}", p.display())))
            })
            .collect()
    }

    pub fn restore(items: Vec<Item>) -> Result<()> {
        if items.is_empty() { Ok(()) } else { trash::os_limited::restore_all(items).map_err(fail) }
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
mod recycle {
    use super::*;
    pub fn find_in_trash(paths: &[PathBuf]) -> Result<Vec<()>> {
        if paths.is_empty() { Ok(vec![]) } else { Err(Error::unsupported("restore the originals from the Trash manually")) }
    }
    pub fn restore(_: Vec<()>) -> Result<()> {
        Ok(())
    }
}

use recycle::{find_in_trash, restore};
