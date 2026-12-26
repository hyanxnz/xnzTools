use crate::error::{Error, Result};
use crate::kind::FileKind;
use crate::output::OutputOptions;
use crate::params::Params;
use crate::registry::{Registry, Runner};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub tool: String,
    #[serde(default)]
    pub params: Map<String, Value>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// A reusable chain of file tools, stored as plain JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub output: OutputOptions,
}

impl Workflow {
    pub fn active_steps(&self) -> impl Iterator<Item = (usize, &Step)> {
        self.steps.iter().enumerate().filter(|(_, s)| s.enabled)
    }

    /// Checks that every step exists, has valid parameters and can take what the previous one makes.
    /// Returns the kind that comes out at the end.
    pub fn validate(&self, registry: &Registry, input: FileKind) -> Result<FileKind> {
        let mut kind = input;
        let mut any = false;
        for (i, step) in self.active_steps() {
            any = true;
            let fail = |mut e: Error| {
                e.detail = format!("step {}: {}", i + 1, e.detail);
                e
            };
            let def = registry.get(&step.tool).map_err(fail)?;
            if !def.spec.chainable || !matches!(def.runner, Runner::Each(_) | Runner::Collect(_)) {
                return Err(fail(Error::unsupported(format!("`{}` cannot be a workflow step", step.tool))));
            }
            if !def.spec.accepts_kind(kind) {
                return Err(fail(Error::unsupported(format!("`{}` does not accept {kind:?} files", step.tool))));
            }
            Params::resolve(&def.spec.params, &step.params).map_err(fail)?;
            kind = def.spec.output_kind(kind).unwrap_or(kind);
        }
        if any { Ok(kind) } else { Err(Error::input("the workflow has no enabled steps")) }
    }
}
