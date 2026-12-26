use crate::store::{Store, entry, storable};
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use xnz_core::{Arity, Engine, Env, EventSink, InputItem, JobEvent, JobId, JobRequest, Produces, Registry, Result, Workflow};

struct Pending {
    name: Option<String>,
    tool: String,
    inputs: Vec<PathBuf>,
    params: Map<String, Value>,
}

/// Forwards every event and writes a history entry when a job that made something finishes.
struct Recorder {
    next: Arc<dyn EventSink>,
    store: Arc<Store>,
    pending: Mutex<HashMap<JobId, Pending>>,
}

impl EventSink for Recorder {
    fn emit(&self, event: &JobEvent) {
        if let JobEvent::Finished { job, summary } = event
            && let Some(p) = self.pending.lock().remove(job)
            && summary.done + summary.failed > 0
        {
            // History is a convenience: failing to write it must not turn a good job into an error.
            let _ = self.store.record(entry(p.name, p.tool, &p.inputs, p.params, summary));
        }
        self.next.emit(event);
    }
}

/// The engine plus everything the app remembers. What the desktop shell talks to.
pub struct App {
    pub engine: Arc<Engine>,
    pub store: Arc<Store>,
    recorder: Arc<Recorder>,
}

impl App {
    pub fn new(registry: Registry, env: Env, sink: Arc<dyn EventSink>) -> Self {
        let store = Arc::new(Store::open(&env.data_dir));
        let recorder = Arc::new(Recorder { next: sink, store: store.clone(), pending: Mutex::default() });
        Self { engine: Engine::new(registry, env, recorder.clone()), store, recorder }
    }

    pub fn submit(&self, req: JobRequest) -> Result<JobId> {
        let def = self.engine.registry.get(&req.tool)?;
        // Looking at a file is not worth remembering.
        let keep = def.spec.produces != Produces::Report || def.spec.arity == Arity::Collect;
        let p = Pending {
            name: None,
            tool: req.tool.clone(),
            inputs: paths(&req.inputs),
            params: storable(&self.engine.registry, &req.tool, &req.params),
        };
        self.start(keep.then_some(p), || self.engine.submit(req))
    }

    pub fn submit_workflow(&self, wf: Workflow, inputs: Vec<InputItem>) -> Result<JobId> {
        let p = Pending { name: Some(wf.name.clone()), tool: wf.id.clone(), inputs: paths(&inputs), params: Map::new() };
        self.start(Some(p), || self.engine.submit_workflow(wf, inputs))
    }

    /// Holds the lock across the submission: a job quick enough to finish at once waits for its record.
    fn start(&self, p: Option<Pending>, submit: impl FnOnce() -> Result<JobId>) -> Result<JobId> {
        let mut pending = self.recorder.pending.lock();
        let id = submit()?;
        if let Some(p) = p {
            pending.insert(id, p);
        }
        Ok(id)
    }
}

fn paths(items: &[InputItem]) -> Vec<PathBuf> {
    items.iter().map(|i| i.path.clone()).collect()
}
