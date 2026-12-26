use crate::events::{Batcher, Inbox};
use crate::media::Previews;
use crate::shell;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};
use xnz_core::kind::ext_of;
use xnz_core::{
    CancelToken, Env, Error, ErrorCode, EventSink, FileKind, InputItem, JobId, JobRequest, Result, TextOut, Workflow,
    expand_inputs,
};
use xnz_engine::store::{HistoryEntry, Preset, Settings};
use xnz_engine::{App, Suggestion, presets, visual};

/// Decoders for nested formats recurse; hostile files must not overflow the default 2 MB stack.
const STACK: usize = 16 << 20;
const LIST_LIMIT: usize = 50_000;
const TEXT_LIMIT: u64 = 20_000_000;

pub struct State {
    pub app: App,
    pub inbox: Inbox,
    pub previews: Previews,
    calls: Mutex<HashMap<(String, u64), CancelToken>>,
    /// Paths the user picked, dropped or pasted. The UI can only read these.
    opened: Mutex<HashSet<PathBuf>>,
    /// Destinations chosen in a save dialog. The UI can only write to these.
    saves: Mutex<HashSet<PathBuf>>,
    first: Mutex<Vec<PathBuf>>,
}

impl State {
    pub fn new(app: &AppHandle, first: Vec<PathBuf>) -> Self {
        let sink: Arc<dyn EventSink> = match Batcher::new(app.clone()) {
            Ok(b) => Arc::new(b),
            Err(_) => Arc::new(()),
        };
        Self {
            app: App::new(xnz_engine::registry(), Env::detect(), sink),
            inbox: Inbox::default(),
            previews: Previews::default(),
            calls: Mutex::default(),
            opened: Mutex::default(),
            saves: Mutex::default(),
            first: Mutex::new(first),
        }
    }
    pub fn may_read(&self, p: &Path) -> bool {
        self.opened.lock().contains(p) || self.previews.owns(p)
    }
    fn open(&self, paths: impl IntoIterator<Item = PathBuf>) {
        self.opened.lock().extend(paths);
    }
    fn readable(&self, p: &Path) -> Result<()> {
        if self.may_read(p) {
            Ok(())
        } else {
            Err(Error::new(ErrorCode::PermissionDenied, "this file was not opened by the user"))
        }
    }
    fn writable(&self, p: &Path) -> Result<()> {
        if self.saves.lock().remove(p) {
            Ok(())
        } else {
            Err(Error::new(ErrorCode::PermissionDenied, "choose where to save first"))
        }
    }
}

type S<'a> = tauri::State<'a, State>;

/// Runs blocking work on its own thread with a generous stack, keeping the UI thread free.
async fn blocking<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&State) -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    std::thread::Builder::new().name("xnz-command".into()).stack_size(STACK).spawn(move || {
        let r = xnz_core::engine::guard(|| f(&app.state::<State>()));
        let _ = tx.blocking_send(r);
    })?;
    rx.recv().await.unwrap_or_else(|| Err(Error::internal("the operation ended without an answer")))
}

#[tauri::command(async)]
pub fn bootstrap(app: AppHandle, state: S) -> Value {
    let store = &state.app.store;
    let engine = &state.app.engine;
    let mut all = presets::builtin();
    all.extend(store.presets());
    json!({
        "version": app.package_info().version.to_string(),
        "portable": engine.env.portable,
        "data_dir": engine.env.data_dir,
        "system_lang": shell::system_lang(),
        "tools": engine.registry.tools().iter().map(|t| &t.spec).collect::<Vec<_>>(),
        "settings": store.settings(),
        "favorites": store.favorites(),
        "recents": store.recents(),
        "presets": all,
        "workflows": store.workflows(),
        "templates": presets::templates(),
        "open": std::mem::take(&mut *state.first.lock()),
    })
}

#[tauri::command]
pub fn ready(window: WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub fn show_main(app: AppHandle) {
    shell::show_main(&app);
}

#[tauri::command]
pub async fn call(app: AppHandle, window: WebviewWindow, id: u64, name: String, args: Value) -> Result<Value> {
    let key = (window.label().to_string(), id);
    let cancel = CancelToken::default();
    app.state::<State>().calls.lock().insert(key.clone(), cancel.clone());
    let reporter = app.clone();
    let label = key.0.clone();
    let result = blocking(app.clone(), move |s| {
        let out = s.app.engine.call(&name, args, cancel, &|value| {
            let _ = reporter.emit_to(&label, "call-progress", json!({ "id": id, "value": value }));
        })?;
        // An image pasted from the clipboard, or a finished recording, becomes a file of ours that the UI may show.
        let made = out.get("image_path").or_else(|| out.get("path").filter(|_| name == "record.stop"));
        if let Some(p) = made.and_then(Value::as_str) {
            s.open([PathBuf::from(p)]);
        }
        Ok(out)
    })
    .await;
    app.state::<State>().calls.lock().remove(&key);
    result
}

#[tauri::command]
pub fn cancel_call(window: WebviewWindow, state: S, id: u64) {
    if let Some(c) = state.calls.lock().get(&(window.label().to_string(), id)) {
        c.cancel();
    }
}

#[tauri::command]
pub async fn run_text(app: AppHandle, tool: String, input: String, params: Map<String, Value>) -> Result<TextOut> {
    blocking(app, move |s| s.app.engine.registry.run_text(&tool, &input, &params)).await
}

#[tauri::command(async)]
pub fn submit(state: S, request: JobRequest) -> Result<JobId> {
    state.app.submit(request)
}
#[tauri::command(async)]
pub fn submit_workflow(state: S, workflow: Workflow, inputs: Vec<InputItem>) -> Result<JobId> {
    state.app.submit_workflow(workflow, inputs)
}
#[tauri::command]
pub fn cancel_job(state: S, job: JobId) {
    state.app.engine.cancel(job);
}
#[tauri::command]
pub async fn undo_job(app: AppHandle, job: JobId) -> Result<usize> {
    blocking(app, move |s| s.app.engine.undo(job)).await
}

#[derive(Serialize)]
pub struct FileEntry {
    path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<PathBuf>,
    name: String,
    dir: String,
    size: u64,
    kind: FileKind,
    ext: String,
}

fn describe(item: InputItem) -> FileEntry {
    let p = &item.path;
    let folder = p.is_dir();
    FileEntry {
        name: p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()),
        dir: p.parent().map_or_else(String::new, |d| d.display().to_string()),
        size: if folder { 0 } else { std::fs::metadata(p).map_or(0, |m| m.len()) },
        kind: if folder { FileKind::Folder } else { FileKind::detect(p) },
        ext: ext_of(p),
        base: item.base,
        path: item.path,
    }
}

/// Files behind what was dropped. With no `accepts`, folders stay folders; otherwise they are searched.
#[tauri::command]
pub async fn list_files(app: AppHandle, paths: Vec<PathBuf>, accepts: Vec<FileKind>) -> Result<Vec<FileEntry>> {
    blocking(app, move |s| {
        let items: Vec<InputItem> = if accepts.is_empty() {
            paths.into_iter().filter(|p| p.exists()).map(|path| InputItem { path, base: None }).collect()
        } else {
            expand_inputs(&paths, &accepts, LIST_LIMIT)
        };
        s.open(items.iter().map(|i| i.path.clone()));
        Ok(items.into_iter().map(describe).collect())
    })
    .await
}

#[tauri::command]
pub async fn probe(app: AppHandle, paths: Vec<PathBuf>) -> Result<Vec<visual::Probe>> {
    blocking(app, move |s| Ok(paths.iter().map(|p| visual::probe(&s.app.engine.env, p).unwrap_or_default()).collect())).await
}

#[tauri::command]
pub async fn suggest(app: AppHandle, paths: Vec<PathBuf>) -> Result<Vec<Suggestion>> {
    blocking(app, move |s| Ok(xnz_engine::suggest(&s.app.engine.registry, &paths, &s.app.store.recents()))).await
}

#[tauri::command]
pub async fn preview(app: AppHandle, slot: String, tool: String, path: PathBuf, params: Map<String, Value>) -> Result<Value> {
    blocking(app, move |s| {
        s.readable(&path)?;
        s.previews.render(&s.app.engine, &slot, &tool, &path, &params)
    })
    .await
}

fn picked(paths: impl IntoIterator<Item = FilePath>) -> Vec<PathBuf> {
    paths.into_iter().filter_map(|p| p.into_path().ok()).collect()
}

#[tauri::command]
pub async fn pick_files(app: AppHandle, window: WebviewWindow, kinds: Vec<FileKind>, multiple: bool) -> Result<Vec<PathBuf>> {
    blocking(app, move |s| {
        let l = shell::lang(window.app_handle());
        let mut d = window.dialog().file().set_parent(&window);
        let exts: Vec<&str> = kinds.iter().flat_map(|k| k.extensions()).copied().collect();
        if !exts.is_empty() {
            let names: Vec<_> = kinds.iter().filter_map(|k| l.get(&format!("kind.{}", json!(k).as_str()?))).collect();
            d = d.add_filter(names.join(", "), &exts).add_filter(l.text("kind.any"), &["*"]);
        }
        let paths = if multiple { picked(d.blocking_pick_files().into_iter().flatten()) } else { picked(d.blocking_pick_file()) };
        s.open(paths.iter().cloned());
        Ok(paths)
    })
    .await
}
#[tauri::command]
pub async fn pick_folder(app: AppHandle, window: WebviewWindow) -> Result<Option<PathBuf>> {
    blocking(app, move |_| Ok(picked(window.dialog().file().set_parent(&window).blocking_pick_folder()).pop())).await
}
#[tauri::command]
pub async fn pick_save(app: AppHandle, window: WebviewWindow, name: String) -> Result<Option<PathBuf>> {
    blocking(app, move |s| {
        let name = xnz_core::names::sanitize(&name);
        let mut d = window.dialog().file().set_parent(&window).set_file_name(&name);
        let ext = ext_of(Path::new(&name));
        if !ext.is_empty() {
            d = d.add_filter(ext.to_uppercase(), &[ext.as_str()]);
        }
        let path = picked(d.blocking_save_file()).pop();
        s.saves.lock().extend(path.clone());
        Ok(path)
    })
    .await
}

#[tauri::command(async)]
pub fn save_text(state: S, path: PathBuf, text: String) -> Result<()> {
    state.writable(&path)?;
    Ok(std::fs::write(path, text)?)
}
#[tauri::command]
pub async fn read_text(app: AppHandle, path: PathBuf) -> Result<String> {
    blocking(app, move |s| {
        s.readable(&path)?;
        xnz_files::read_text(&path, TEXT_LIMIT)
    })
    .await
}
#[tauri::command(async)]
pub fn copy_text(text: String) -> Result<()> {
    xnz_system::clipboard::write_text(&text)
}

#[tauri::command(async)]
pub fn set_settings(app: AppHandle, state: S, settings: Settings) -> Result<Settings> {
    let old = state.app.store.settings();
    shell::set_shortcut(&app, &old.shortcut, &settings.shortcut)?;
    let new = state.app.store.set_settings(settings)?;
    if new.tray != old.tray || new.lang != old.lang {
        // Rebuilt on a language change so its menu follows.
        let _ = shell::set_tray(&app, false);
        shell::set_tray(&app, new.tray).map_err(|e| Error::internal(e.to_string()))?;
    }
    Ok(new)
}
#[tauri::command(async)]
pub fn set_favorites(state: S, tools: Vec<String>) -> Result<()> {
    state.app.store.set_favorites(tools)
}
#[tauri::command(async)]
pub fn touch_recent(state: S, tool: String) -> Result<Vec<String>> {
    state.app.store.touch_recent(&tool)
}
#[tauri::command(async)]
pub fn save_presets(state: S, presets: Vec<Preset>) -> Result<()> {
    state.app.store.set_presets(presets)
}
#[tauri::command(async)]
pub fn save_workflow(state: S, workflow: Workflow) -> Result<Workflow> {
    state.app.store.save_workflow(workflow)
}
#[tauri::command(async)]
pub fn delete_workflow(state: S, id: String) -> Result<()> {
    state.app.store.delete_workflow(&id)
}
#[tauri::command(async)]
pub fn import_workflow(state: S, path: PathBuf) -> Result<Workflow> {
    state.readable(&path)?;
    state.app.store.import_workflow(&path, &state.app.engine.registry)
}
#[tauri::command(async)]
pub fn export_workflow(state: S, mut workflow: Workflow, path: PathBuf) -> Result<()> {
    state.writable(&path)?;
    // The destination folder names the user and means nothing on another machine.
    workflow.output.dir = None;
    workflow.id.clear();
    xnz_core::storage::save(&path, &workflow)
}
#[tauri::command(async)]
pub fn history(state: S) -> Vec<HistoryEntry> {
    state.app.store.history()
}
#[tauri::command(async)]
pub fn clear_history(state: S) -> Result<()> {
    state.app.store.clear_history()
}
#[tauri::command(async)]
pub fn export_settings(state: S, path: PathBuf) -> Result<()> {
    state.writable(&path)?;
    state.app.store.export(&path)
}
#[tauri::command(async)]
pub fn import_settings(app: AppHandle, state: S, path: PathBuf) -> Result<()> {
    state.readable(&path)?;
    let old = state.app.store.settings();
    state.app.store.import(&path)?;
    let mut new = state.app.store.settings();
    if shell::set_shortcut(&app, &old.shortcut, &new.shortcut).is_err() {
        // Taken by another program on this machine: keep the one that works.
        new.shortcut = old.shortcut;
        state.app.store.set_settings(new.clone())?;
    }
    shell::set_tray(&app, new.tray).map_err(|e| Error::internal(e.to_string()))
}
