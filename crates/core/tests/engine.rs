//! Exercises the engine with tiny fake tools, so failures here are the engine's own.

use parking_lot::Mutex;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use xnz_core::*;

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);
impl EventSink for Recorder {
    fn emit(&self, e: &JobEvent) {
        self.0.lock().push(serde_json::to_value(e).unwrap()["type"].as_str().unwrap().into());
    }
}

fn upper(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let text = fs::read_to_string(input)?;
    if text.contains("PANIC") {
        panic!("decoder exploded");
    }
    if text.contains("PARTIAL") {
        fs::write(ctx.output("txt"), "half")?;
        return Err(Error::corrupt("bad data"));
    }
    let out = ctx.output(p.str("ext"));
    fs::write(&out, text.to_uppercase())?;
    Ok(Outcome::file(out))
}
fn slow(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    for i in 0..200 {
        ctx.step(i, 200)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = ctx.output("txt");
    fs::copy(input, &out)?;
    Ok(Outcome::file(out))
}
fn split(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let dir = ctx.output_dir("-parts")?;
    let mut out = vec![];
    for (i, w) in fs::read_to_string(input)?.split_whitespace().enumerate() {
        let p = dir.join(format!("{i}.txt"));
        fs::write(&p, w)?;
        out.push(p);
    }
    Ok(Outcome::files(out))
}
fn join(ctx: &Ctx, inputs: &[PathBuf], _: &Params) -> Result<Outcome> {
    let all: Vec<String> = inputs.iter().map(fs::read_to_string).collect::<Result<_, _>>()?;
    let out = ctx.output("txt");
    fs::write(&out, all.join("+"))?;
    Ok(Outcome::file(out))
}

fn tools() -> Registry {
    use {Category::Text as C, FileKind::Text as T, Produces::Same as S};
    let mut r = Registry::default();
    r.each(ToolSpec::each("t.upper", C, &[T], S).suffix("-up").params(vec![Param::select("ext", &["txt", "md"], "txt")]), upper);
    r.each(ToolSpec::each("t.slow", C, &[T], S), slow);
    r.each(ToolSpec::each("t.split", C, &[T], S), split);
    r.collect(ToolSpec::collect("t.join", C, &[T], S).suffix("-joined"), join);
    r
}

fn engine() -> (Arc<Engine>, Arc<Recorder>) {
    let rec = Arc::new(Recorder::default());
    (Engine::new(tools(), Env::at(std::env::temp_dir()), rec.clone()), rec)
}

struct Dir(tempfile::TempDir);
impl Dir {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn file(&self, name: &str, text: &str) -> InputItem {
        let p = self.0.path().join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p.into()
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.path().join(name)).unwrap_or_else(|e| panic!("{name}: {e}; have {:?}", self.list()))
    }
    fn list(&self) -> Vec<String> {
        let mut v: Vec<_> =
            fs::read_dir(self.0.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
}

fn req(tool: &str, inputs: Vec<InputItem>, params: Value, output: OutputOptions) -> JobRequest {
    JobRequest { tool: tool.into(), inputs, params: params.as_object().unwrap().clone(), output }
}

#[test]
fn writes_beside_the_source_without_touching_it() {
    let (e, rec) = engine();
    let d = Dir::new();
    let i = d.file("São João 🎉.txt", "olá");
    let s = e.run(&req("t.upper", vec![i], json!({}), OutputOptions::default())).unwrap();
    assert_eq!((s.done, s.failed), (1, 0));
    assert_eq!(d.read("São João 🎉.txt"), "olá");
    assert_eq!(d.read("São João 🎉-up.txt"), "OLÁ");
    assert_eq!(d.list().len(), 2, "staging folder must be gone: {:?}", d.list());
    let ev = rec.0.lock();
    assert_eq!((ev[0].as_str(), ev.last().unwrap().as_str()), ("queued", "finished"));
}

#[test]
fn one_bad_file_does_not_stop_the_batch_nor_leave_debris() {
    let (e, _) = engine();
    let d = Dir::new();
    let items = vec![d.file("a.txt", "ok"), d.file("b.txt", "PANIC"), d.file("c.txt", "PARTIAL"), d.file("d.txt", "ok")];
    let s = e.run(&req("t.upper", items, json!({"ext": "md"}), OutputOptions::default())).unwrap();
    assert_eq!((s.done, s.failed), (2, 2));
    let codes: Vec<_> = s.errors.iter().map(|(i, e)| (*i, e.code)).collect();
    assert_eq!(codes, [(1, ErrorCode::Internal), (2, ErrorCode::Corrupt)]);
    assert_eq!(d.list(), ["a.md", "a.txt", "b.txt", "c.txt", "d.md", "d.txt"]);
}

#[test]
fn same_stem_from_two_folders_never_clobbers() {
    let (e, _) = engine();
    let d = Dir::new();
    let items = vec![d.file("x/n.txt", "um"), d.file("y/n.txt", "dois"), d.file("z/n.txt", "tres")];
    let dir = Some(d.0.path().join("out"));
    for conflict in [Conflict::Overwrite, Conflict::Skip] {
        let o = OutputOptions { dir: dir.clone(), conflict, ..Default::default() };
        let _ = fs::remove_dir_all(d.0.path().join("out"));
        let s = e.run(&req("t.upper", items.clone(), json!({}), o)).unwrap();
        assert_eq!(s.done, 3);
        let mut got: Vec<_> = s.outputs.iter().map(|o| fs::read_to_string(&o.path).unwrap()).collect();
        got.sort();
        assert_eq!(got, ["DOIS", "TRES", "UM"], "{conflict:?}");
    }
}

#[test]
fn conflict_policies() {
    let (e, _) = engine();
    let d = Dir::new();
    let i = d.file("a.txt", "novo");
    d.file("a.md", "existente");
    let run = |c| {
        let o = OutputOptions { conflict: c, ..Default::default() };
        e.run(&req("t.upper", vec![i.clone()], json!({"ext": "md"}), o)).unwrap()
    };
    assert_eq!(run(Conflict::Skip).skipped, 1);
    assert_eq!(d.read("a.md"), "existente");
    assert_eq!(run(Conflict::Rename).done, 1);
    assert_eq!((d.read("a.md"), d.read("a (2).md")), ("existente".into(), "NOVO".into()));
}

#[test]
fn mirrors_folder_structure_and_applies_pattern() {
    let (e, _) = engine();
    let d = Dir::new();
    d.file("in/a.txt", "1");
    d.file("in/sub/b.txt", "2");
    d.file("in/sub/ignored.bin", "\0\0");
    let items = expand_inputs(&[d.0.path().join("in")], &[FileKind::Text], 100);
    assert_eq!(items.len(), 2);
    let o = OutputOptions { dir: Some(d.0.path().join("out")), pattern: "{n:2}-{name}".into(), ..Default::default() };
    assert_eq!(e.run(&req("t.upper", items, json!({}), o)).unwrap().done, 2);
    assert_eq!((d.read("out/01-a.txt"), d.read("out/sub/02-b.txt")), ("1".into(), "2".into()));
}

#[test]
fn cancel_is_prompt_and_clean() {
    let (e, _) = engine();
    let d = Dir::new();
    let items: Vec<_> = (0..50).map(|i| d.file(&format!("{i}.txt"), "x")).collect();
    let id = e.submit(req("t.slow", items, json!({}), OutputOptions::default())).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    let t = Instant::now();
    e.cancel(id);
    while e.active_jobs() > 0 {
        assert!(t.elapsed() < Duration::from_millis(500), "took too long to cancel");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(d.list().len(), 50, "no results and no staging left behind");
}

/// Lists the destination at the very moment the job says it is over.
struct AtTheEnd(PathBuf, Mutex<Vec<String>>);
impl EventSink for AtTheEnd {
    fn emit(&self, event: &JobEvent) {
        if matches!(event, JobEvent::Finished { .. }) {
            let names = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
            self.1.lock().extend(names);
        }
    }
}

#[test]
fn staging_is_gone_when_a_job_says_it_finished() {
    let d = Dir::new();
    let items = vec![d.file("in/a.txt", "um"), d.file("in/b.txt", "dois")];
    let out = d.0.path().join("out");
    let o = OutputOptions { dir: Some(out.clone()), ..Default::default() };
    for run in 0..3 {
        let _ = fs::remove_dir_all(&out);
        let end = Arc::new(AtTheEnd(out.clone(), Default::default()));
        let e = Engine::new(tools(), Env::at(std::env::temp_dir()), end.clone());
        let sum = match run {
            0 => e.run(&req("t.upper", items.clone(), json!({}), o.clone())),
            1 => e.run_workflow(&wf(json!([{"tool": "t.upper"}]), o.clone()), &items),
            _ => e.run_workflow(&wf(json!([{"tool": "t.upper"}, {"tool": "t.join"}]), o.clone()), &items),
        };
        assert_eq!(sum.unwrap().failed, 0);
        let seen = end.1.lock();
        assert!(!seen.is_empty() && seen.iter().all(|n| n.ends_with(".txt")), "run {run}: {seen:?}");
    }
}

#[test]
fn rejects_wrong_kind_missing_file_and_bad_params() {
    let (e, _) = engine();
    let d = Dir::new();
    let bin = d.file("x.bin", "\0\0\0\0");
    let gone = InputItem::from(d.0.path().join("gone.txt"));
    let s = e.run(&req("t.upper", vec![bin, gone], json!({}), OutputOptions::default())).unwrap();
    let codes: Vec<_> = s.errors.iter().map(|(_, e)| e.code).collect();
    assert_eq!(codes, [ErrorCode::Unsupported, ErrorCode::NotFound]);
    let i = d.file("a.txt", "a");
    let err = e.run(&req("t.upper", vec![i], json!({"ext": "exe"}), OutputOptions::default())).unwrap_err();
    assert_eq!(err.param.as_deref(), Some("ext"));
    assert_eq!(e.run(&req("t.upper", vec![], json!({}), OutputOptions::default())).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn destination_that_cannot_be_created_is_an_error_not_a_crash() {
    let (e, _) = engine();
    let d = Dir::new();
    let i = d.file("a.txt", "a");
    d.file("blocked", "a file where a folder should go");
    let o = OutputOptions { dir: Some(d.0.path().join("blocked")), ..Default::default() };
    assert_eq!(e.run(&req("t.upper", vec![i], json!({}), o)).unwrap().failed, 1);
}

fn wf(steps: Value, output: OutputOptions) -> Workflow {
    Workflow { id: "w".into(), name: "w".into(), steps: serde_json::from_value(steps).unwrap(), output }
}

#[test]
fn workflow_fans_out_then_collects() {
    let (e, _) = engine();
    let d = Dir::new();
    let items = vec![d.file("a.txt", "um dois"), d.file("b.txt", "tres")];
    let o = OutputOptions { dir: Some(d.0.path().join("out")), ..Default::default() };
    let w = wf(json!([{"tool": "t.split"}, {"tool": "t.upper"}, {"tool": "t.slow", "enabled": false}, {"tool": "t.join"}]), o);
    let s = e.run_workflow(&w, &items).unwrap();
    assert_eq!((s.failed, s.outputs.len()), (0, 1), "{:?}", s.errors);
    assert_eq!(fs::read_to_string(&s.outputs[0].path).unwrap(), "UM+DOIS+TRES");
}

#[test]
fn workflow_fan_out_as_last_step_keeps_every_result() {
    let (e, _) = engine();
    let d = Dir::new();
    let items = vec![d.file("a.txt", "um dois tres")];
    // A constant pattern gives all three results the same name.
    let o = OutputOptions { dir: Some(d.0.path().join("out")), pattern: "same".into(), ..Default::default() };
    let s = e.run_workflow(&wf(json!([{"tool": "t.split"}, {"tool": "t.upper"}]), o), &items).unwrap();
    let mut got: Vec<_> = s.outputs.iter().map(|o| fs::read_to_string(&o.path).unwrap()).collect();
    got.sort();
    assert_eq!(got, ["DOIS", "TRES", "UM"]);
}

#[test]
fn workflow_validation_names_the_step() {
    let (e, _) = engine();
    let bad = wf(json!([{"tool": "t.upper"}, {"tool": "t.nope"}]), OutputOptions::default());
    assert!(bad.validate(&e.registry, FileKind::Text).unwrap_err().detail.starts_with("step 2"));
    let kind = wf(json!([{"tool": "t.upper"}]), OutputOptions::default());
    assert_eq!(kind.validate(&e.registry, FileKind::Image).unwrap_err().code, ErrorCode::Unsupported);
}

/// Uses the real recycle bin, with uniquely named temporary files that are purged at the end.
#[test]
fn replace_original_can_be_undone() {
    let (e, _) = engine();
    let d = Dir::new();
    let i = d.file("orig.txt", "abc");
    let o = OutputOptions { replace_original: true, ..Default::default() };
    let id = e.submit(req("t.upper", vec![i], json!({}), o)).unwrap();
    while e.active_jobs() > 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(d.list(), ["orig.txt"]);
    assert_eq!(d.read("orig.txt"), "ABC");
    e.undo(id).unwrap();
    assert_eq!(d.list(), ["orig.txt"]);
    assert_eq!(d.read("orig.txt"), "abc");
    assert_eq!(e.undo(id).unwrap_err().code, ErrorCode::NothingToDo);
    #[cfg(windows)]
    {
        let root = PathBuf::from(d.0.path().canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
        let mine: Vec<_> = trash::os_limited::list().unwrap().into_iter().filter(|t| t.original_parent == root).collect();
        trash::os_limited::purge_all(mine).unwrap();
    }
}
