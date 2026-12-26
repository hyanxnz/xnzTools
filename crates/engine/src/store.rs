//! Everything the app remembers: preferences, pinned tools, presets, workflows and history.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use xnz_core::storage::{load, save};
use xnz_core::{Error, JobSummary, OutputOptions, ParamKind, Registry, Result, Workflow};

const RECENTS: usize = 12;
const HISTORY_FILES: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub lang: String,
    pub sidebar: bool,
    /// Global shortcut that opens the launcher. Empty turns it off.
    pub shortcut: String,
    pub tray: bool,
    pub read_clipboard: bool,
    pub history: bool,
    pub history_limit: usize,
    pub keys: BTreeMap<String, String>,
    pub output: OutputOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "auto".into(),
            lang: "auto".into(),
            sidebar: true,
            shortcut: "Alt+Shift+Space".into(),
            tray: false,
            read_clipboard: true,
            history: true,
            history_limit: 200,
            keys: BTreeMap::new(),
            output: OutputOptions::default(),
        }
    }
}

impl Settings {
    /// Brings hand-edited or imported values back into range.
    fn clean(mut self) -> Self {
        if !["auto", "light", "dark"].contains(&self.theme.as_str()) {
            self.theme = "auto".into();
        }
        if !["auto", "pt-BR", "en"].contains(&self.lang.as_str()) {
            self.lang = "auto".into();
        }
        self.history_limit = self.history_limit.clamp(1, 5000);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub tool: String,
    pub name: String,
    pub params: Map<String, Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
    /// Page that states the limits a built-in preset follows, and the day it was checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Set for workflows, whose `tool` is the workflow id, empty when it was never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub tool: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub files: Vec<PathBuf>,
    pub count: usize,
    pub done: usize,
    pub failed: usize,
    pub bytes_in: u64,
    pub bytes_out: u64,
    #[serde(default)]
    pub params: Map<String, Value>,
    pub output_dir: Option<PathBuf>,
}

/// Pinned and recent tools.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Marks {
    favorites: Vec<String>,
    recents: Vec<String>,
}

#[derive(Default)]
struct State {
    settings: Settings,
    marks: Marks,
    presets: Vec<Preset>,
    workflows: Vec<Workflow>,
    history: Vec<HistoryEntry>,
}

/// What "export settings" writes. History stays out: it names the user's files.
#[derive(Serialize, Deserialize)]
struct Backup {
    app: String,
    version: u32,
    settings: Settings,
    favorites: Vec<String>,
    presets: Vec<Preset>,
    workflows: Vec<Workflow>,
}

pub struct Store {
    dir: PathBuf,
    state: Mutex<State>,
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        let state = State {
            settings: load::<Settings>(&dir.join("settings.json")).clean(),
            marks: load(&dir.join("tools.json")),
            presets: load(&dir.join("presets.json")),
            workflows: load(&dir.join("workflows.json")),
            history: load(&dir.join("history.json")),
        };
        Self { dir: dir.into(), state: Mutex::new(state) }
    }
    fn write<T: Serialize>(&self, file: &str, value: &T) -> Result<()> {
        save(&self.dir.join(file), value)
    }

    pub fn settings(&self) -> Settings {
        self.state.lock().settings.clone()
    }
    pub fn set_settings(&self, s: Settings) -> Result<Settings> {
        let mut st = self.state.lock();
        st.settings = s.clean();
        self.write("settings.json", &st.settings)?;
        let keep = if st.settings.history { st.settings.history_limit } else { st.history.len() };
        if st.history.len() > keep {
            st.history.truncate(keep);
            self.write("history.json", &st.history)?;
        }
        Ok(st.settings.clone())
    }

    pub fn favorites(&self) -> Vec<String> {
        self.state.lock().marks.favorites.clone()
    }
    pub fn set_favorites(&self, ids: Vec<String>) -> Result<()> {
        let mut st = self.state.lock();
        st.marks.favorites = ids;
        self.write("tools.json", &st.marks)
    }
    pub fn recents(&self) -> Vec<String> {
        self.state.lock().marks.recents.clone()
    }
    pub fn touch_recent(&self, id: &str) -> Result<Vec<String>> {
        let mut st = self.state.lock();
        st.marks.recents.retain(|r| r != id);
        st.marks.recents.insert(0, id.into());
        st.marks.recents.truncate(RECENTS);
        self.write("tools.json", &st.marks)?;
        Ok(st.marks.recents.clone())
    }

    pub fn presets(&self) -> Vec<Preset> {
        self.state.lock().presets.clone()
    }
    pub fn set_presets(&self, presets: Vec<Preset>) -> Result<()> {
        let mut st = self.state.lock();
        st.presets = presets.into_iter().filter(|p| !p.builtin).collect();
        self.write("presets.json", &st.presets)
    }

    pub fn workflows(&self) -> Vec<Workflow> {
        self.state.lock().workflows.clone()
    }
    /// Adds the workflow, or replaces the one with the same id. New ones get an id.
    pub fn save_workflow(&self, mut wf: Workflow) -> Result<Workflow> {
        let mut st = self.state.lock();
        if wf.id.trim().is_empty() {
            wf.id = fresh_id(&st.workflows);
        }
        match st.workflows.iter_mut().find(|w| w.id == wf.id) {
            Some(w) => *w = wf.clone(),
            None => st.workflows.push(wf.clone()),
        }
        self.write("workflows.json", &st.workflows)?;
        Ok(wf)
    }
    pub fn delete_workflow(&self, id: &str) -> Result<()> {
        let mut st = self.state.lock();
        st.workflows.retain(|w| w.id != id);
        self.write("workflows.json", &st.workflows)
    }
    /// Reads a workflow someone shared. It gets a new id and never brings a destination folder or a
    /// replace-originals switch from another machine.
    pub fn import_workflow(&self, path: &Path, registry: &Registry) -> Result<Workflow> {
        let mut wf = read_workflow(path, registry)?;
        wf.id.clear();
        wf.output.dir = None;
        wf.output.replace_original = false;
        self.save_workflow(wf)
    }

    pub fn history(&self) -> Vec<HistoryEntry> {
        self.state.lock().history.clone()
    }
    pub fn clear_history(&self) -> Result<()> {
        let mut st = self.state.lock();
        st.history.clear();
        self.write("history.json", &st.history)
    }
    pub(crate) fn record(&self, entry: HistoryEntry) -> Result<()> {
        let mut st = self.state.lock();
        if !st.settings.history {
            return Ok(());
        }
        st.history.insert(0, entry);
        let limit = st.settings.history_limit;
        st.history.truncate(limit);
        self.write("history.json", &st.history)
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        let st = self.state.lock();
        let backup = Backup {
            app: "xnzTools".into(),
            version: 1,
            settings: st.settings.clone(),
            favorites: st.marks.favorites.clone(),
            presets: st.presets.clone(),
            workflows: st.workflows.clone(),
        };
        save(path, &backup)
    }
    /// Settings and pins are replaced; presets and workflows are merged by id, so nothing made here is lost.
    pub fn import(&self, path: &Path) -> Result<()> {
        let backup: Backup = serde_json::from_slice(&std::fs::read(path)?)
            .map_err(|e| Error::input(format!("not an xnzTools settings file: {e}")))?;
        if backup.app != "xnzTools" || backup.version != 1 {
            return Err(Error::input("not an xnzTools settings file"));
        }
        let mut st = self.state.lock();
        st.settings = backup.settings.clean();
        st.marks.favorites = backup.favorites;
        for p in backup.presets.into_iter().filter(|p| !p.builtin) {
            st.presets.retain(|x| x.id != p.id);
            st.presets.push(p);
        }
        for w in backup.workflows {
            st.workflows.retain(|x| x.id != w.id);
            st.workflows.push(w);
        }
        self.write("settings.json", &st.settings)?;
        self.write("tools.json", &st.marks)?;
        self.write("presets.json", &st.presets)?;
        self.write("workflows.json", &st.workflows)
    }
}

/// Parses a workflow file and checks that this version can run it.
pub fn read_workflow(path: &Path, registry: &Registry) -> Result<Workflow> {
    let wf: Workflow =
        serde_json::from_slice(&std::fs::read(path)?).map_err(|e| Error::input(format!("not a workflow file: {e}")))?;
    if wf.steps.len() > 100 {
        return Err(Error::input("a workflow can have at most 100 steps"));
    }
    if let Some(first) = wf.active_steps().next() {
        let accepts = registry.get(&first.1.tool)?.spec.accepts.clone();
        let mut last = Err(Error::input("the workflow has no enabled steps"));
        for kind in accepts {
            last = wf.validate(registry, kind);
            if last.is_ok() {
                break;
            }
        }
        last?;
    }
    Ok(wf)
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn fresh_id(existing: &[Workflow]) -> String {
    let base = now_ms();
    (0..).map(|i| format!("wf{:x}", base + i)).find(|id| existing.iter().all(|w| w.id != *id)).unwrap_or_default()
}

/// Parameters fit to be stored: passwords never are.
pub fn storable(registry: &Registry, tool: &str, params: &Map<String, Value>) -> Map<String, Value> {
    let Some(def) = registry.find(tool) else { return Map::new() };
    let secret = |k: &str| def.spec.params.iter().any(|p| p.key == k && matches!(p.kind, ParamKind::Password));
    params.iter().filter(|(k, _)| !secret(k)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub(crate) fn entry(
    name: Option<String>,
    tool: String,
    inputs: &[PathBuf],
    params: Map<String, Value>,
    sum: &JobSummary,
) -> HistoryEntry {
    let output_dir = sum.outputs.first().and_then(|o| o.path.parent()).map(Path::to_path_buf);
    HistoryEntry {
        name,
        tool,
        at: now_ms(),
        files: inputs.iter().take(HISTORY_FILES).cloned().collect(),
        count: inputs.len(),
        done: sum.done,
        failed: sum.failed,
        bytes_in: sum.bytes_in,
        bytes_out: sum.bytes_out,
        params,
        output_dir,
    }
}

/// Defaults of every parameter, as a front end would send them.
pub fn defaults(registry: &Registry, tool: &str) -> Value {
    registry
        .find(tool)
        .map_or(json!({}), |d| d.spec.params.iter().map(|p| (p.key.to_string(), p.default.clone())).collect::<Map<_, _>>().into())
}
