//! A temporary folder plus direct access to the registered tools and calls.
//! Nothing here reaches the recycle bin: `files.trash` is tested beside its code, with a stand-in.
#![allow(dead_code)]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use xnz_core::output::collect_name;
use xnz_core::{CallCtx, Ctx, Env, Outcome, Params, Registry, Result, Runner};

pub struct Lab {
    dir: tempfile::TempDir,
    pub env: Env,
    pub registry: Registry,
}

impl Lab {
    pub fn new() -> Self {
        let dir = tempfile::Builder::new().prefix("xnz-tést-").tempdir().unwrap();
        fs::create_dir_all(dir.path().join("out")).unwrap();
        let mut registry = Registry::default();
        xnz_files::register(&mut registry);
        Self { env: Env::at(dir.path().join("data")), registry, dir }
    }
    pub fn at(&self, name: &str) -> PathBuf {
        name.split('/').fold(self.dir.path().to_path_buf(), |p, part| p.join(part))
    }
    pub fn write(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let p = self.at(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, data).unwrap();
        p
    }
    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    /// Files below `name`, relative, with `/`, sorted.
    pub fn files(&self, name: &str) -> Vec<String> {
        let root = self.at(name);
        let mut out = vec![];
        let mut todo = vec![root.clone()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push(p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        out.sort();
        out
    }
    /// Runs a tool the way the engine would, each time into a new folder.
    pub fn run(&self, id: &str, inputs: &[PathBuf], params: Value) -> Result<Outcome> {
        let tool = self.registry.get(id)?;
        let p = Params::resolve(&tool.spec.params, params.as_object().unwrap())?;
        let n = fs::read_dir(self.at("out")).unwrap().count();
        let dir = self.at(&format!("out/{n}"));
        fs::create_dir(&dir).unwrap();
        let ctx = |name: String| Ctx::standalone(&self.env, &dir, &name);
        match &tool.runner {
            Runner::Each(run) => run(&ctx(xnz_core::names::stem_of(&inputs[0])), &inputs[0], &p),
            Runner::Collect(run) => run(&ctx(collect_name(&inputs[0], tool.spec.suffix)), inputs, &p),
            _ => panic!("{id} has no runner"),
        }
    }
    pub fn call(&self, name: &str, args: Value) -> Result<Value> {
        self.registry.get_call(name)?(&CallCtx::standalone(&self.env), args)
    }
    pub fn cancelled(&self, name: &str, args: Value) -> bool {
        let ctx = CallCtx::standalone(&self.env);
        ctx.cancel.cancel();
        self.registry.get_call(name).unwrap()(&ctx, args).is_err_and(|e| e.is_cancelled())
    }
}

pub fn name(p: &Path) -> &str {
    p.file_name().unwrap().to_str().unwrap()
}
