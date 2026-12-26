//! Parallel folder traversal. Goes level by level, so depth costs no stack, and never follows links.

use crate::fsx::{Entry, Kind, exact};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use xnz_core::names::path_key;
use xnz_core::{CancelToken, Error, ErrorCode, Result};

/// More than this many entries and lists stop being useful, and memory starts to hurt.
pub const MAX_ENTRIES: usize = 5_000_000;

/// Something left out of a result, and why. `reason` is a stable code for the UI to translate.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Skipped {
    pub path: String,
    pub reason: &'static str,
    /// Technical explanation, untranslated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Skipped {
    pub fn new(path: &Path, reason: &'static str) -> Self {
        Self { path: path.to_string_lossy().into_owned(), reason, detail: None }
    }
    pub fn io(path: &Path, e: &io::Error) -> Self {
        Self::new(path, reason_of(e))
    }
}

pub fn reason_of(e: &io::Error) -> &'static str {
    match Error::from(io::Error::new(e.kind(), "")).code {
        _ if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) => "in_use",
        ErrorCode::NotFound => "missing",
        ErrorCode::PermissionDenied => "denied",
        _ => "unreadable",
    }
}

/// Content of one folder, unordered. The outer error means the folder itself could not be read.
pub fn list(dir: &Path) -> io::Result<(Vec<Entry>, Vec<Skipped>)> {
    let (mut entries, mut errors) = (vec![], vec![]);
    for e in std::fs::read_dir(exact(dir))? {
        // On Windows the listing already carries the metadata, so this costs nothing extra.
        match e.and_then(|e| Ok((e.file_name(), e.metadata()?))) {
            Ok((name, meta)) => entries.push(Entry::new(dir.join(name), &meta)),
            Err(e) => errors.push(Skipped::io(dir, &e)),
        }
    }
    Ok((entries, errors))
}

type Filter<'a> = &'a (dyn Fn(&Entry) -> bool + Sync);

pub struct Walk<'a> {
    pub cancel: &'a CancelToken,
    /// Folders for which this returns `false` are listed but not entered.
    pub enter: Filter<'a>,
    /// Levels below the root to visit; 1 means only its direct children.
    pub depth: usize,
    /// Called now and then with the number of entries found so far.
    pub tick: &'a (dyn Fn(usize) + Sync),
}

#[derive(Default)]
pub struct Walked {
    /// Everything below the root, parents before children.
    pub entries: Vec<Entry>,
    pub skipped: Vec<Skipped>,
}

impl<'a> Walk<'a> {
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self { cancel, enter: &|_| true, depth: usize::MAX, tick: &|_| {} }
    }

    pub fn run(&self, root: &Path) -> Result<Walked> {
        let mut out = Walked::default();
        let mut level = vec![root.to_path_buf()];
        let mut depth = 0;
        while !level.is_empty() && depth < self.depth {
            let listed: Vec<_> = level.par_iter().map(|d| (!self.cancel.is_cancelled()).then(|| list(d))).collect();
            self.cancel.check()?;
            let mut next = vec![];
            for (dir, result) in level.iter().zip(listed) {
                match result {
                    Some(Ok((entries, errors))) => {
                        next.extend(entries.iter().filter(|e| e.kind == Kind::Dir && (self.enter)(e)).map(|e| e.path.clone()));
                        out.entries.extend(entries);
                        out.skipped.extend(errors);
                    }
                    Some(Err(e)) if dir == root => return Err(crate::fsx::at(root, e)),
                    Some(Err(e)) => out.skipped.push(Skipped::io(dir, &e)),
                    None => {}
                }
                if out.entries.len() > MAX_ENTRIES {
                    return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_ENTRIES} files and folders")));
                }
            }
            (self.tick)(out.entries.len());
            level = next;
            depth += 1;
        }
        Ok(out)
    }
}

/// `*.jpg; foto*` → matcher for names and relative paths, ignoring case.
pub struct Patterns(GlobSet);

impl Patterns {
    pub fn parse<S: AsRef<str>>(patterns: &[S], param: &str) -> Result<Self> {
        let mut set = GlobSetBuilder::new();
        for p in patterns.iter().flat_map(|p| p.as_ref().split([';', '\n'])).map(str::trim).filter(|p| !p.is_empty()) {
            // globset only folds ASCII, so both sides are lowercased here instead.
            let lower = p.replace('\\', "/").to_lowercase();
            let glob = GlobBuilder::new(&lower).backslash_escape(false).build();
            set.add(glob.map_err(|e| Error::param(param, format!("`{p}`: {}", e.kind())))?);
        }
        Ok(Self(set.build().map_err(|e| Error::param(param, e.to_string()))?))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Whether any pattern matches the name, the path relative to `root`, or a folder on the way.
    pub fn matches(&self, path: &Path, root: &Path) -> bool {
        if self.is_empty() {
            return false;
        }
        let rel = path.strip_prefix(root).unwrap_or(path);
        let mut whole = String::new();
        for part in rel.iter() {
            let part = part.to_string_lossy().to_lowercase();
            if !whole.is_empty() {
                whole.push('/');
            }
            whole.push_str(&part);
            if self.0.is_match(&part) || self.0.is_match(&whole) {
                return true;
            }
        }
        false
    }
}

/// Progress events for `CallCtx`, at most one every 80 ms.
pub struct Ticker<'a> {
    send: &'a (dyn Fn(Value) + Send + Sync),
    start: Instant,
    last: AtomicU64,
}

impl<'a> Ticker<'a> {
    pub fn new(send: &'a (dyn Fn(Value) + Send + Sync)) -> Self {
        Self { send, start: Instant::now(), last: AtomicU64::new(0) }
    }
    pub fn tick(&self, make: impl FnOnce() -> Value) {
        let now = self.start.elapsed().as_millis() as u64 + 80;
        let last = self.last.load(Ordering::Relaxed);
        if now >= last + 80 && self.last.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            (self.send)(make());
        }
    }
}

/// Makes paths absolute and drops repeats. Blank or relative input is refused: what it would point
/// to depends on where the app was started.
pub fn roots(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    if paths.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no files"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for p in paths {
        if !p.is_absolute() {
            return Err(Error::input(format!("not a full path: `{}`", p.display())));
        }
        if seen.insert(path_key(p)) {
            out.push(p.clone());
        }
    }
    Ok(out)
}

/// `path` as text, unless it holds something JSON cannot carry back unchanged.
pub fn text(path: &Path) -> Option<String> {
    path.to_str().map(Into::into)
}

/// Reading from many files at once helps on SSDs up to a point and hurts beyond it.
pub fn io_pool() -> Result<rayon::ThreadPool> {
    let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(2, 8);
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(Error::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_names_paths_and_parents() {
        let root = Path::new("r");
        let m = |pat: &str, path: &str| Patterns::parse(&[pat], "p").unwrap().matches(&root.join(path), root);
        assert!(m("*.JPG", "a/b.jpg"));
        assert!(m("*ção*", "SEÇÃO.txt"));
        assert!(m("node_modules", "x/node_modules/y.js"));
        assert!(m("a\\*.txt", "a/b.txt"));
        assert!(m("*.png; *.txt", "b.txt"));
        assert!(!m("*.jpg", "a.jpeg"));
        assert!(!m("", "a"));
        assert_eq!(Patterns::parse(&["[z"], "p").err().unwrap().param.as_deref(), Some("p"));
    }
}
