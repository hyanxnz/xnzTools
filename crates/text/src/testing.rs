//! Shared helpers for this crate's tests.

use serde_json::Value;
use xnz_core::{CallCtx, Env, Registry, Result, TextOut};

pub fn registry() -> Registry {
    let mut r = Registry::default();
    crate::register(&mut r);
    r
}

pub fn try_run(tool: &str, input: &str, params: Value) -> Result<TextOut> {
    registry().run_text(tool, input, params.as_object().expect("params are an object"))
}

pub fn run(tool: &str, input: &str, params: Value) -> TextOut {
    try_run(tool, input, params).unwrap_or_else(|e| panic!("{tool}: {e} (param {:?})", e.param))
}

pub fn fact<'a>(out: &'a TextOut, key: &str) -> &'a str {
    let found = out.facts.iter().find(|f| f.key == key);
    &found.unwrap_or_else(|| panic!("no fact `{key}` in {:?}", out.facts)).value
}

pub fn try_call(name: &str, args: Value) -> Result<Value> {
    let env = Env::at(std::env::temp_dir());
    registry().get_call(name).unwrap()(&CallCtx::standalone(&env), args)
}

pub fn call(name: &str, args: Value) -> Value {
    try_call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}
