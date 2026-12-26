use crate::kind::FileKind;
use crate::names::path_key;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InputItem {
    pub path: PathBuf,
    /// Folder the user dropped, when the file came from inside one. Lets the output mirror its structure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<PathBuf>,
}

impl From<PathBuf> for InputItem {
    fn from(path: PathBuf) -> Self {
        Self { path, base: None }
    }
}

/// Expands folders into the files a tool accepts, in natural order (`2.png` before `10.png`), without
/// repeats. Folders are kept as they are when the tool works on folders. Links are not followed.
pub fn expand_inputs(paths: &[PathBuf], accepts: &[FileKind], limit: usize) -> Vec<InputItem> {
    let wants = |k: FileKind| accepts.is_empty() || accepts.iter().any(|a| a.accepts(k));
    let mut seen = HashSet::new();
    let mut out: Vec<InputItem> = vec![];
    for path in paths {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        if !path.is_dir() || wants(FileKind::Folder) {
            if seen.insert(path_key(&path)) {
                out.push(path.into());
            }
            continue;
        }
        let mut found: Vec<PathBuf> = walkdir::WalkDir::new(&path)
            .into_iter()
            .filter_entry(|e| !is_hidden_dir(e.path(), &path))
            .flatten()
            .filter(|e| e.file_type().is_file() && wants(FileKind::detect(e.path())))
            .take(limit)
            .map(walkdir::DirEntry::into_path)
            .collect();
        found.sort_by(|a, b| natord::compare_ignore_case(&a.to_string_lossy(), &b.to_string_lossy()));
        for f in found {
            if out.len() >= limit {
                return out;
            }
            if seen.insert(path_key(&f)) {
                out.push(InputItem { path: f, base: Some(path.clone()) });
            }
        }
    }
    out
}

fn is_hidden_dir(p: &Path, root: &Path) -> bool {
    p != root && p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}
