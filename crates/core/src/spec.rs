use crate::kind::FileKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Image,
    Video,
    Audio,
    Pdf,
    Files,
    Dev,
    Text,
    Design,
    Network,
    General,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Pdf,
        Self::Files,
        Self::Dev,
        Self::Text,
        Self::Design,
        Self::Network,
        Self::General,
    ];
}

/// Which screen a tool gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// Generic file workbench: list, options, preview, output, run.
    Files,
    /// Generic text workbench: input, options, output.
    Text,
    /// Dedicated screen in the UI.
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Arity {
    /// Runs once per input file.
    Each,
    /// Consumes all inputs, in order, in a single run (merge, zip, ...).
    Collect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Produces {
    /// Same family as the input.
    Same,
    Kind(FileKind),
    /// Only a report; nothing is written.
    Report,
}

/// How much of the machine one run takes, for scheduling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    /// Single-threaded: one run per core.
    Cpu,
    /// Multi-threaded on its own (video, AV1): at most two at once.
    Heavy,
    /// Dominated by disk.
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Ffmpeg,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ParamKind {
    Bool,
    Int {
        min: i64,
        max: i64,
        unit: Option<&'static str>,
    },
    Float {
        min: f64,
        max: f64,
        step: f64,
        unit: Option<&'static str>,
    },
    Text {
        multiline: bool,
    },
    Select {
        options: Vec<&'static str>,
    },
    /// `#rrggbb` or `#rrggbbaa`.
    Color,
    /// Bytes.
    Size,
    /// Path to one extra file.
    File {
        kinds: Vec<FileKind>,
    },
    /// `90`, `1:30` or `00:01:30.500`. Empty means "not set".
    Time,
    /// `1-3, 7, 10-`. Empty means "all".
    Pages,
    Password,
}

#[derive(Debug, Clone, Serialize)]
pub struct Param {
    pub key: &'static str,
    #[serde(flatten)]
    pub kind: ParamKind,
    pub default: Value,
    /// Shown only when every listed parameter has one of the listed values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<(&'static str, Vec<Value>)>,
    /// Tucked under "More options".
    pub advanced: bool,
    /// Text parameters only: running with an empty value is an error.
    pub required: bool,
}

impl Param {
    fn new(key: &'static str, kind: ParamKind, default: Value) -> Self {
        Self { key, kind, default, when: vec![], advanced: false, required: false }
    }
    pub fn bool(key: &'static str, default: bool) -> Self {
        Self::new(key, ParamKind::Bool, json!(default))
    }
    pub fn int(key: &'static str, min: i64, max: i64, default: i64) -> Self {
        Self::new(key, ParamKind::Int { min, max, unit: None }, json!(default))
    }
    pub fn float(key: &'static str, min: f64, max: f64, step: f64, default: f64) -> Self {
        Self::new(key, ParamKind::Float { min, max, step, unit: None }, json!(default))
    }
    pub fn text(key: &'static str, default: &str) -> Self {
        Self::new(key, ParamKind::Text { multiline: false }, json!(default))
    }
    pub fn multiline(key: &'static str, default: &str) -> Self {
        Self::new(key, ParamKind::Text { multiline: true }, json!(default))
    }
    pub fn select(key: &'static str, options: &[&'static str], default: &'static str) -> Self {
        debug_assert!(options.contains(&default), "{key}: default `{default}` is not an option");
        Self::new(key, ParamKind::Select { options: options.to_vec() }, json!(default))
    }
    pub fn color(key: &'static str, default: &str) -> Self {
        Self::new(key, ParamKind::Color, json!(default))
    }
    pub fn size(key: &'static str, default_bytes: u64) -> Self {
        Self::new(key, ParamKind::Size, json!(default_bytes))
    }
    pub fn file(key: &'static str, kinds: &[FileKind]) -> Self {
        Self::new(key, ParamKind::File { kinds: kinds.to_vec() }, json!(""))
    }
    pub fn time(key: &'static str, default: &str) -> Self {
        Self::new(key, ParamKind::Time, json!(default))
    }
    pub fn pages(key: &'static str) -> Self {
        Self::new(key, ParamKind::Pages, json!(""))
    }
    pub fn password(key: &'static str) -> Self {
        Self::new(key, ParamKind::Password, json!(""))
    }
    pub fn unit(mut self, u: &'static str) -> Self {
        match &mut self.kind {
            ParamKind::Int { unit, .. } | ParamKind::Float { unit, .. } => *unit = Some(u),
            _ => debug_assert!(false, "{}: unit on a non-number", self.key),
        }
        self
    }
    /// Adds a visibility condition on a select parameter.
    pub fn when(mut self, key: &'static str, any_of: &[&str]) -> Self {
        self.when.push((key, any_of.iter().map(|v| json!(v)).collect()));
        self
    }
    /// Adds a visibility condition on a boolean parameter.
    pub fn when_on(mut self, key: &'static str) -> Self {
        self.when.push((key, vec![json!(true)]));
        self
    }
    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// Everything a front end needs to know about a tool, except words: names, descriptions and
/// labels live in `locales/<lang>/*.json`, keyed by `id` and parameter `key`.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    pub id: &'static str,
    pub category: Category,
    pub surface: Surface,
    pub arity: Arity,
    pub accepts: Vec<FileKind>,
    pub produces: Produces,
    pub params: Vec<Param>,
    pub cost: Cost,
    pub requires: Vec<Component>,
    /// Touches the network. The UI must say so before running.
    pub network: bool,
    /// Appended to the file name when the result would land on top of its own source.
    pub suffix: &'static str,
    /// Can be a workflow step.
    pub chainable: bool,
    /// Rendering a preview of one file is quick enough to do while options change.
    pub live_preview: bool,
    /// Minimum number of inputs for `Collect` tools.
    pub min_inputs: usize,
    /// Text tools only: `false` for generators, which show "generate again" instead of an input pane.
    pub takes_input: bool,
}

impl ToolSpec {
    fn base(id: &'static str, category: Category, surface: Surface) -> Self {
        Self {
            id,
            category,
            surface,
            arity: Arity::Each,
            accepts: vec![],
            produces: Produces::Report,
            params: vec![],
            cost: Cost::Cpu,
            requires: vec![],
            network: false,
            suffix: "-xnz",
            chainable: false,
            live_preview: false,
            min_inputs: 1,
            takes_input: true,
        }
    }
    /// One result per input file. Chainable by default.
    pub fn each(id: &'static str, category: Category, accepts: &[FileKind], produces: Produces) -> Self {
        let chainable = produces != Produces::Report;
        Self { accepts: accepts.to_vec(), produces, chainable, ..Self::base(id, category, Surface::Files) }
    }
    /// Many inputs, one result.
    pub fn collect(id: &'static str, category: Category, accepts: &[FileKind], produces: Produces) -> Self {
        Self { arity: Arity::Collect, ..Self::each(id, category, accepts, produces) }
    }
    pub fn text(id: &'static str, category: Category) -> Self {
        Self::base(id, category, Surface::Text)
    }
    pub fn custom(id: &'static str, category: Category) -> Self {
        Self::base(id, category, Surface::Custom)
    }
    /// Keeps the file runner (CLI, workflows, batch) but gives the tool a dedicated screen.
    pub fn own_screen(mut self) -> Self {
        self.surface = Surface::Custom;
        self
    }
    /// Lets a `custom` tool show up as a Smart Drop suggestion for these kinds.
    pub fn accepting(mut self, kinds: &[FileKind]) -> Self {
        self.accepts = kinds.to_vec();
        self
    }
    pub fn params(mut self, params: Vec<Param>) -> Self {
        self.params = params;
        self
    }
    pub fn cost(mut self, cost: Cost) -> Self {
        self.cost = cost;
        self
    }
    pub fn requires(mut self, c: Component) -> Self {
        self.requires.push(c);
        self
    }
    pub fn network(mut self) -> Self {
        self.network = true;
        self
    }
    pub fn suffix(mut self, s: &'static str) -> Self {
        self.suffix = s;
        self
    }
    pub fn not_chainable(mut self) -> Self {
        self.chainable = false;
        self
    }
    pub fn live_preview(mut self) -> Self {
        self.live_preview = true;
        self
    }
    pub fn min_inputs(mut self, n: usize) -> Self {
        self.min_inputs = n;
        self
    }
    /// Marks a text tool as a generator.
    pub fn no_input(mut self) -> Self {
        self.takes_input = false;
        self
    }
    pub fn accepts_kind(&self, k: FileKind) -> bool {
        self.accepts.iter().any(|a| a.accepts(k))
    }
    /// Family of files this tool outputs when given `input`.
    pub fn output_kind(&self, input: FileKind) -> Option<FileKind> {
        match self.produces {
            Produces::Same => Some(input),
            Produces::Kind(k) => Some(k),
            Produces::Report => None,
        }
    }
}
