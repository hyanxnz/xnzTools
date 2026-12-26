use crate::ctx::{CallCtx, Ctx, Outcome};
use crate::error::{Error, ErrorCode, Result};
use crate::params::Params;
use crate::spec::{Arity, Surface, ToolSpec};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub type EachFn = fn(&Ctx, &Path, &Params) -> Result<Outcome>;
pub type CollectFn = fn(&Ctx, &[PathBuf], &Params) -> Result<Outcome>;
pub type TextFn = fn(&str, &Params) -> Result<TextOut>;
/// Backend function for dedicated screens. Arguments and result are JSON.
pub type CallFn = fn(&CallCtx, Value) -> Result<Value>;

#[derive(Clone, Copy)]
pub enum Runner {
    Each(EachFn),
    Collect(CollectFn),
    Text(TextFn),
    /// Lives in the UI, optionally backed by `CallFn`s.
    Ui,
}

#[derive(Clone)]
pub struct ToolDef {
    pub spec: ToolSpec,
    pub runner: Runner,
}

/// Something wrong at a position in the input text. Lines and columns are 1-based.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// A labeled value shown next to the output. `key` is translated as `fact.<key>`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Fact {
    pub key: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TextOut {
    pub text: String,
    /// Syntax hint for the output pane: `json`, `xml`, `yaml`, ...
    pub lang: Option<&'static str>,
    pub facts: Vec<Fact>,
    pub diagnostics: Vec<Diagnostic>,
}

impl TextOut {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
    pub fn lang(mut self, l: &'static str) -> Self {
        self.lang = Some(l);
        self
    }
    pub fn fact(mut self, key: &'static str, value: impl ToString) -> Self {
        self.facts.push(Fact { key, value: value.to_string() });
        self
    }
    pub fn invalid(line: usize, column: usize, message: impl Into<String>) -> Self {
        let d = Diagnostic { line, column, message: message.into() };
        Self { diagnostics: vec![d], ..Default::default() }
    }
}

#[derive(Default)]
pub struct Registry {
    tools: Vec<ToolDef>,
    index: HashMap<&'static str, usize>,
    calls: HashMap<&'static str, CallFn>,
}

impl Registry {
    fn add(&mut self, spec: ToolSpec, runner: Runner) {
        let id = spec.id;
        self.tools.push(ToolDef { spec, runner });
        assert!(self.index.insert(id, self.tools.len() - 1).is_none(), "duplicate tool id `{id}`");
    }
    pub fn each(&mut self, spec: ToolSpec, run: EachFn) {
        assert_eq!(spec.arity, Arity::Each, "{}", spec.id);
        self.add(spec, Runner::Each(run));
    }
    pub fn collect(&mut self, spec: ToolSpec, run: CollectFn) {
        assert_eq!(spec.arity, Arity::Collect, "{}", spec.id);
        self.add(spec, Runner::Collect(run));
    }
    pub fn text(&mut self, spec: ToolSpec, run: TextFn) {
        assert_eq!(spec.surface, Surface::Text, "{}", spec.id);
        self.add(spec, Runner::Text(run));
    }
    /// A tool whose screen is entirely custom.
    pub fn ui(&mut self, spec: ToolSpec) {
        assert_eq!(spec.surface, Surface::Custom, "{}", spec.id);
        self.add(spec, Runner::Ui);
    }
    pub fn call(&mut self, name: &'static str, f: CallFn) {
        assert!(self.calls.insert(name, f).is_none(), "duplicate call `{name}`");
    }

    pub fn tools(&self) -> &[ToolDef] {
        &self.tools
    }
    pub fn find(&self, id: &str) -> Option<&ToolDef> {
        self.index.get(id).map(|i| &self.tools[*i])
    }
    pub fn get(&self, id: &str) -> Result<&ToolDef> {
        self.find(id).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no tool named `{id}`")))
    }
    pub fn get_call(&self, name: &str) -> Result<CallFn> {
        self.calls.get(name).copied().ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no call named `{name}`")))
    }

    pub fn run_text(&self, id: &str, input: &str, params: &serde_json::Map<String, Value>) -> Result<TextOut> {
        let def = self.get(id)?;
        let Runner::Text(f) = def.runner else {
            return Err(Error::unsupported(format!("`{id}` does not process text")));
        };
        let p = Params::resolve(&def.spec.params, params)?;
        crate::engine::guard(|| f(input, &p))
    }
}
