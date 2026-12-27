//! Delivers results to the user's folder without ever leaving half-written files or touching an
//! original by accident.

use crate::error::{Error, ErrorCode, Result};
use crate::input::InputItem;
use crate::names::{next_free, path_key, same_path, sanitize, stem_of};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const STAGE_PREFIX: &str = ".xnz-stage-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    /// `photo (2).png`
    #[default]
    Rename,
    /// The existing file goes to the recycle bin first.
    Overwrite,
    Skip,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputOptions {
    /// Destination. `None` means next to each source file.
    pub dir: Option<PathBuf>,
    /// Created inside the destination.
    pub subfolder: Option<String>,
    /// Name pattern with `{name}` and `{n}` / `{n:3}` (padded). Blank means `{name}`.
    pub pattern: String,
    pub conflict: Conflict,
    /// Put the result in the original's place, sending the original to the recycle bin.
    pub replace_original: bool,
}

pub struct Delivered {
    pub files: Vec<PathBuf>,
    /// Originals or overwritten files now in the recycle bin, by their former path.
    pub trashed: Vec<PathBuf>,
    pub skipped: bool,
}

/// One per job. Serializes the final move so parallel items can't race for the same name.
pub struct Committer {
    opts: OutputOptions,
    tag: String,
    /// Everything this job already delivered: two inputs with the same stem must not clobber each other.
    produced: Mutex<HashSet<String>>,
    stages: Mutex<HashSet<PathBuf>>,
}

impl Committer {
    pub fn new(opts: OutputOptions, tag: String) -> Self {
        Self { opts, tag, produced: Mutex::default(), stages: Mutex::default() }
    }

    pub fn dest_dir(&self, input: &InputItem) -> Result<PathBuf> {
        let source_dir = input.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        if self.opts.replace_original {
            return Ok(source_dir);
        }
        let mut dir = match &self.opts.dir {
            None => source_dir,
            Some(d) => {
                let rel = input.base.as_ref().and_then(|b| source_dir.strip_prefix(b).ok().map(Path::to_path_buf));
                match rel {
                    Some(rel) if !rel.as_os_str().is_empty() => d.join(rel),
                    _ => d.clone(),
                }
            }
        };
        if let Some(sub) = self.opts.subfolder.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            dir.push(sanitize(sub));
        }
        Ok(dir)
    }

    pub fn name_for(&self, stem: &str, index: usize) -> String {
        apply_pattern(&self.opts.pattern, stem, index + 1)
    }

    /// Creates the staging folder on the destination's own volume, so delivery is a rename.
    pub fn stage(&self, dest: &Path, index: usize) -> Result<PathBuf> {
        let root = dest.join(format!("{STAGE_PREFIX}{}", self.tag));
        {
            let mut stages = self.stages.lock();
            if !stages.contains(&root) {
                std::fs::create_dir_all(&root)?;
                hide(&root);
                remove_stale(dest);
                stages.insert(root.clone());
            }
        }
        let dir = root.join(index.to_string());
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Moves `outputs` from `stage` into `dest`. `source` is the file they came from.
    pub fn deliver(&self, stage: &Path, dest: &Path, outputs: &[PathBuf], source: &Path, suffix: &str) -> Result<Delivered> {
        let mut done = Delivered { files: vec![], trashed: vec![], skipped: false };
        // Outputs may sit in a folder made by `Ctx::output_dir`; the unit of delivery is the top entry.
        let mut units: Vec<PathBuf> = vec![];
        for o in outputs {
            let rel = o.strip_prefix(stage).map_err(|_| Error::internal("tool wrote outside its staging area"))?;
            let top = stage.join(rel.components().next().ok_or_else(|| Error::internal("empty output path"))?);
            if !top.exists() {
                return Err(Error::internal(format!("tool reported a missing output: {}", rel.display())));
            }
            if !units.contains(&top) {
                units.push(top);
            }
        }

        let mut produced = self.produced.lock();
        let replace = self.opts.replace_original && units.len() == 1 && units[0].is_file();
        for unit in units {
            let file_name = unit.file_name().unwrap_or_default();
            let mut target = dest.join(file_name);
            let ours = |p: &Path| produced.contains(&path_key(p));
            let taken = |p: &Path| p.exists() || ours(p);

            if replace {
                let ext = target.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                target = dest.join(format!("{}{ext}", source.file_stem().unwrap_or_default().to_string_lossy()));
                if !same_path(&target, source) && taken(&target) {
                    target = next_free(&target, taken);
                }
                let known_as = long_path(source);
                to_trash(source)?;
                done.trashed.push(known_as);
            } else {
                if same_path(&target, source) {
                    target = with_suffix(&target, suffix);
                }
                if ours(&target) {
                    target = next_free(&target, taken);
                } else if target.exists() {
                    match self.opts.conflict {
                        Conflict::Rename => target = next_free(&target, taken),
                        Conflict::Overwrite => {
                            let known_as = long_path(&target);
                            to_trash(&target)?;
                            done.trashed.push(known_as);
                        }
                        Conflict::Skip => {
                            done.skipped = true;
                            continue;
                        }
                    }
                }
            }
            std::fs::rename(&unit, &target)?;
            produced.insert(path_key(&target));
            let moved = outputs
                .iter()
                .filter_map(|o| o.strip_prefix(&unit).ok())
                .map(|rel| if rel.as_os_str().is_empty() { target.clone() } else { target.join(rel) });
            done.files.extend(moved);
        }
        done.skipped &= done.files.is_empty();
        Ok(done)
    }
}

impl Drop for Committer {
    fn drop(&mut self) {
        for s in self.stages.lock().drain() {
            let _ = std::fs::remove_dir_all(s);
        }
    }
}

pub fn to_trash(path: &Path) -> Result<()> {
    trash::delete(path).map_err(|e| {
        Error::new(ErrorCode::PermissionDenied, format!("could not move to the recycle bin: {}: {e}", path.display()))
    })
}

/// The recycle bin lists files by their full names, even those deleted through an abbreviated path such
/// as `C:\Users\RUNNER~1`. Only works while the file exists; otherwise returns `path` as it came.
#[cfg(windows)]
fn long_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::{Win32::Storage::FileSystem::GetLongPathNameW, core::PCWSTR};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 32_768]; // The longest path Windows allows.
    // SAFETY: `wide` is NUL-terminated and both buffers outlive the call.
    let n = unsafe { GetLongPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() { path.into() } else { std::ffi::OsString::from_wide(&buf[..n]).into() }
}

#[cfg(not(windows))]
fn long_path(path: &Path) -> PathBuf {
    path.into()
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    p.with_file_name(format!("{}{suffix}{ext}", p.file_stem().unwrap_or_default().to_string_lossy()))
}

/// Expands `{name}`, `{n}` and `{n:width}`. Anything else in braces is kept literally.
pub fn apply_pattern(pattern: &str, stem: &str, n: usize) -> String {
    let pattern = if pattern.trim().is_empty() { "{name}" } else { pattern };
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}').map(|c| open + c) else { break };
        let token = &rest[open + 1..close];
        match token.split_once(':') {
            None if token == "name" => out.push_str(stem),
            None if token == "n" => out.push_str(&n.to_string()),
            Some(("n", w)) => out.push_str(&format!("{n:0width$}", width = w.parse::<usize>().unwrap_or(0).min(12))),
            _ => out.push_str(&rest[open..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    sanitize(&out)
}

/// Leftovers from a run that was killed. Only folders with our own prefix, untouched for a day.
fn remove_stale(dir: &Path) {
    let day = Duration::from_secs(24 * 3600);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = e.file_name().to_string_lossy().starts_with(STAGE_PREFIX);
        let age = || e.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
        if ours && age().is_some_and(|a| a > day) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(windows)]
fn hide(p: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call. Failure only means the folder stays visible.
    let _ = unsafe { SetFileAttributesW(windows::core::PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_HIDDEN) };
}

#[cfg(not(windows))]
fn hide(_: &Path) {}

/// Default name for a `Collect` result: first input plus the tool's suffix.
pub fn collect_name(first: &Path, suffix: &str) -> String {
    format!("{}{suffix}", stem_of(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert_eq!(apply_pattern("", "a", 1), "a");
        assert_eq!(apply_pattern("{name}-web", "a", 1), "a-web");
        assert_eq!(apply_pattern("img-{n:3}", "a", 7), "img-007");
        assert_eq!(apply_pattern("{x}{name", "a", 1), "{x}{name");
        assert_eq!(apply_pattern("../{name}", "a", 1), ".._a");
    }
}
