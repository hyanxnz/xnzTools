//! Tool contracts, job engine, safe output handling and storage for xnzTools.
//!
//! This crate knows nothing about any specific tool, nor about the desktop shell or the CLI.
//! Domain crates (`xnz-image`, `xnz-pdf`, ...) register [`ToolDef`]s in a [`Registry`]; front ends
//! hand that registry to an [`Engine`] and listen to its events.

pub mod ctx;
pub mod engine;
pub mod env;
pub mod error;
pub mod input;
pub mod kind;
pub mod memory;
pub mod names;
pub mod output;
pub mod params;
pub mod registry;
pub mod spec;
pub mod storage;
pub mod workflow;

pub use ctx::{CallCtx, CancelToken, Ctx, Note, Outcome};
pub use engine::{Engine, EventSink, JobEvent, JobId, JobRequest, JobSummary, OutFile};
pub use env::Env;
pub use error::{Error, ErrorCode, Result};
pub use input::{InputItem, expand_inputs};
pub use kind::FileKind;
pub use output::{Conflict, OutputOptions};
pub use params::Params;
pub use registry::{CallFn, Diagnostic, Fact, Registry, Runner, TextOut, ToolDef};
pub use spec::{Arity, Category, Component, Cost, Param, ParamKind, Produces, Surface, ToolSpec};
pub use workflow::{Step, Workflow};
