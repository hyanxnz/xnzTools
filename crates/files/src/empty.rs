//! Finds folders without any file in them, and files without any content.

use crate::fsx::{Entry, Kind};
use crate::walk::{Ticker, Walk, text};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use xnz_core::{CallCtx, Error, Result};

/// Empty on purpose: their existence is the message.
const MARKERS: &[&str] = &["__init__.py", "py.typed", "thumbs.db"];
const MAX_RESULTS: usize = 50_000;

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        path: PathBuf,
    }
    let a: Args = serde_json::from_value(args)?;
    if !a.path.is_absolute() {
        return Err(Error::input("not a full path"));
    }
    let ticker = Ticker::new(&*ctx.progress);
    let mut walk = Walk::new(&ctx.cancel);
    let tick = |n: usize| ticker.tick(|| json!({ "files": n }));
    // Hidden folders keep empty ones for a reason: `.git` breaks without them.
    let enter = |e: &Entry| !e.hidden();
    (walk.tick, walk.enter) = (&tick, &enter);
    let found = walk.run(&a.path)?;

    // A folder is in use because of anything in it that is not itself an empty folder: files, links,
    // hidden folders, and folders that could not be read.
    let mut used: HashSet<PathBuf> = HashSet::new();
    for e in &found.entries {
        match e.kind {
            Kind::Dir if e.hidden() => mark(&mut used, &e.path, &a.path),
            Kind::Dir => {}
            Kind::File | Kind::Link => mark(&mut used, e.path.parent().unwrap_or(&a.path), &a.path),
        }
    }
    for s in &found.skipped {
        mark(&mut used, Path::new(&s.path), &a.path);
    }

    let mut inside: HashMap<PathBuf, usize> = HashMap::new();
    let mut folders = vec![];
    for e in found.entries.iter().filter(|e| e.kind == Kind::Dir && !used.contains(&e.path)) {
        let parent = e.path.parent().unwrap_or(&a.path);
        // Parents come first, so an empty parent is already in the map; only the topmost is listed.
        if let Some(top) = parent.ancestors().find(|p| inside.contains_key(*p)).map(Path::to_path_buf) {
            *inside.entry(top).or_default() += 1;
        } else {
            inside.insert(e.path.clone(), 0);
            folders.push(e.path.clone());
        }
    }
    let marker = |e: &Entry| e.name().starts_with('.') || MARKERS.contains(&e.name().to_lowercase().as_str());
    let files = found.entries.iter().filter(|e| e.kind == Kind::File && e.size == 0 && !e.cloud_only() && !marker(e));
    let mut files: Vec<String> = files.filter_map(|e| text(&e.path)).collect();
    folders.sort();
    files.sort();
    let truncated = folders.len() > MAX_RESULTS || files.len() > MAX_RESULTS;
    folders.truncate(MAX_RESULTS);
    files.truncate(MAX_RESULTS);
    let folders: Vec<Value> = folders
        .iter()
        .filter_map(|p| Some(json!({ "path": text(p)?, "folders_inside": inside.get(p).copied().unwrap_or(0) })))
        .collect();
    Ok(json!({
        "folders": folders,
        "files": files,
        "scanned": found.entries.len(),
        "truncated": truncated,
        "skipped": found.skipped,
    }))
}

/// Adds `dir` and the folders above it, up to `root`. Stops early where that was already done.
fn mark(used: &mut HashSet<PathBuf>, dir: &Path, root: &Path) {
    for p in dir.ancestors().take_while(|p| p.starts_with(root)) {
        if !used.insert(p.into()) {
            break;
        }
    }
}
