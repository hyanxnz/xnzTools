use crate::env::Env;
use crate::error::{Error, Result};
use crate::memory::{MemoryBudget, MemoryGuard};
use crate::names::sanitize;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Default, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    /// Call between units of work; `?` turns a cancellation into an early return.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(Error::cancelled()) } else { Ok(()) }
    }
}

/// What a file tool gets to work with. Tools write only to paths handed out by `output*`: a staging
/// area whose content reaches the user's folder if, and only if, the run succeeds.
pub struct Ctx<'a> {
    pub env: &'a Env,
    pub cancel: CancelToken,
    pub(crate) progress: Box<dyn Fn(f32) + Send + Sync + 'a>,
    pub(crate) stage: PathBuf,
    pub(crate) name: String,
    pub(crate) memory: Arc<MemoryBudget>,
}

impl Ctx<'_> {
    /// A context for tests and one-off runs, writing straight into `dir`.
    pub fn standalone<'a>(env: &'a Env, dir: &Path, name: &str) -> Ctx<'a> {
        Ctx {
            env,
            cancel: CancelToken::default(),
            progress: Box::new(|_| {}),
            stage: dir.into(),
            name: name.into(),
            memory: MemoryBudget::for_this_machine(),
        }
    }
    pub fn check(&self) -> Result<()> {
        self.cancel.check()
    }
    /// Reports completion between 0 and 1. Cheap to call often; events are throttled.
    pub fn progress(&self, fraction: f32) {
        (self.progress)(fraction.clamp(0.0, 1.0));
    }
    /// `done` of `total`, plus a cancellation check. The usual call inside a loop.
    pub fn step(&self, done: usize, total: usize) -> Result<()> {
        self.progress(done as f32 / total.max(1) as f32);
        self.check()
    }
    /// Base name for results, without extension.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Path for the tool's single result.
    pub fn output(&self, ext: &str) -> PathBuf {
        self.output_named(&format!("{}.{ext}", self.name))
    }
    pub fn output_named(&self, file_name: &str) -> PathBuf {
        self.stage.join(sanitize(file_name))
    }
    /// A folder for tools that produce many files; it is delivered as one unit.
    pub fn output_dir(&self, label: &str) -> Result<PathBuf> {
        let dir = self.stage.join(sanitize(&format!("{}{label}", self.name)));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
    /// Scratch space, removed when dropped.
    pub fn temp(&self) -> Result<tempfile::TempDir> {
        Ok(tempfile::Builder::new().prefix("xnz-").tempdir()?)
    }
    /// Waits for room to hold `bytes` in memory. Keep the guard for as long as the data lives.
    pub fn reserve(&self, bytes: u64) -> MemoryGuard {
        self.memory.reserve(bytes)
    }
}

/// Context for `CallFn`s behind dedicated screens.
pub struct CallCtx<'a> {
    pub env: &'a Env,
    pub cancel: CancelToken,
    pub progress: Box<dyn Fn(Value) + Send + Sync + 'a>,
}

impl<'a> CallCtx<'a> {
    pub fn standalone(env: &'a Env) -> Self {
        Self { env, cancel: CancelToken::default(), progress: Box::new(|_| {}) }
    }
}

/// A translated remark about a successful run: `note.<code>`, with `{placeholders}` from `args`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub code: &'static str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<&'static str, String>,
}

impl Note {
    pub fn new(code: &'static str) -> Self {
        Self { code, args: BTreeMap::new() }
    }
    pub fn arg(mut self, key: &'static str, value: impl ToString) -> Self {
        self.args.insert(key, value.to_string());
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub outputs: Vec<PathBuf>,
    pub report: Option<Value>,
    pub note: Option<Note>,
}

impl Outcome {
    pub fn file(path: PathBuf) -> Self {
        Self { outputs: vec![path], ..Default::default() }
    }
    pub fn files(outputs: Vec<PathBuf>) -> Self {
        Self { outputs, ..Default::default() }
    }
    pub fn report(value: impl Serialize) -> Result<Self> {
        Ok(Self { report: Some(serde_json::to_value(value)?), ..Default::default() })
    }
    pub fn with_note(mut self, note: Note) -> Self {
        self.note = Some(note);
        self
    }
    pub fn with_report(mut self, value: Value) -> Self {
        self.report = Some(value);
        self
    }
}
