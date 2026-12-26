//! Sorts the files of one folder into subfolders of that same folder.

use crate::fsx::{self, Entry, Kind};
use crate::moves::{self, Move};
use crate::rules::{date, problem};
use crate::walk::{Patterns, Skipped, Walk, text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};
use xnz_core::kind::ext_of;
use xnz_core::names::{next_free, path_key, sanitize};
use xnz_core::{CallCtx, Env, Error, ErrorCode, FileKind, Result};

const MAX_MOVES: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scheme {
    ByType,
    ByDate,
    ByExtension,
    Rules,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum DateFolders {
    Year,
    #[default]
    Month,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Match {
    exts: Vec<String>,
    pattern: String,
    min_size: Option<u64>,
    max_size: Option<u64>,
    older_days: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleArg {
    #[serde(rename = "match")]
    when: Match,
    dest: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    folder: PathBuf,
    scheme: Scheme,
    #[serde(default)]
    rules: Vec<RuleArg>,
    #[serde(default)]
    recursive: bool,
    #[serde(default)]
    date_folders: DateFolders,
    /// Folder names for `by_type`, so they can be in the user's language.
    #[serde(default)]
    labels: HashMap<String, String>,
    /// Apply only: the planned sources the user left checked. Missing means all.
    #[serde(default)]
    only: Option<Vec<PathBuf>>,
}

#[derive(Debug, Serialize)]
struct Planned {
    from: PathBuf,
    to: PathBuf,
    size: u64,
    /// The name was numbered because the destination already has a file called that.
    numbered: bool,
}

#[derive(Debug, Default, Serialize)]
struct Plan {
    moves: Vec<Planned>,
    skipped: Vec<Skipped>,
    /// Folders that will be created, relative to the chosen one.
    new_folders: Vec<String>,
}

struct Rule {
    exts: Vec<String>,
    pattern: Patterns,
    when: Match,
    dest: PathBuf,
}

impl Rule {
    fn parse(r: RuleArg) -> Result<Self> {
        let exts: Vec<String> =
            r.when.exts.iter().map(|e| e.trim().trim_start_matches("*.").trim_start_matches('.').to_lowercase()).collect();
        let pattern = Patterns::parse(&[&r.when.pattern], "pattern")?;
        let m = &r.when;
        if exts.is_empty() && pattern.is_empty() && m.min_size.is_none() && m.max_size.is_none() && m.older_days.is_none() {
            return Err(Error::param("rules", "a rule without conditions would move everything"));
        }
        Ok(Self { exts, pattern, dest: subfolder(&r.dest)?, when: r.when })
    }
    /// The file was singled out by what it is, not just by size or age.
    fn names(&self, e: &Entry, root: &Path) -> bool {
        self.exts.contains(&ext_of(&e.path)) || self.pattern.matches(&e.path, root)
    }
    fn matches(&self, e: &Entry, root: &Path, now: SystemTime) -> bool {
        let m = &self.when;
        let age = || e.modified.and_then(|t| now.duration_since(t).ok()).unwrap_or_default();
        (self.exts.is_empty() || self.exts.contains(&ext_of(&e.path)))
            && (self.pattern.is_empty() || self.pattern.matches(&e.path, root))
            && m.min_size.is_none_or(|n| e.size >= n)
            && m.max_size.is_none_or(|n| e.size <= n)
            && m.older_days.is_none_or(|d| age() >= Duration::from_secs(d.saturating_mul(86_400)))
    }
}

/// A destination typed by the user. Must stay inside the folder being organized.
fn subfolder(dest: &str) -> Result<PathBuf> {
    let bad = |why: &str| Error::param("dest", format!("`{dest}`: {why}"));
    let mut out = PathBuf::new();
    for c in Path::new(dest.trim()).components() {
        match c {
            Component::Normal(n) => {
                let n = n.to_string_lossy();
                if let Some(why) = problem(&n) {
                    return Err(bad(why));
                }
                out.push(n.as_ref());
            }
            Component::CurDir => {}
            _ => return Err(bad("must be a subfolder of the chosen folder")),
        }
    }
    if out.as_os_str().is_empty() { Err(bad("empty")) } else { Ok(out) }
}

const DOCUMENTS: &[&str] = &[
    "doc", "docx", "docm", "dot", "dotx", "odt", "rtf", "pages", "xls", "xlsx", "xlsm", "xlsb", "ods", "csv", "tsv", "numbers",
    "ppt", "pptx", "pptm", "pps", "ppsx", "odp", "key", "txt", "md", "epub", "mobi", "azw3", "djvu", "xps",
];
/// Programs and their parts, and shortcuts. Moving these breaks things.
const PROGRAMS: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "appx",
    "msixbundle",
    "appxbundle",
    "dll",
    "sys",
    "ocx",
    "com",
    "scr",
    "cpl",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "reg",
    "jar",
    "lnk",
    "url",
    "appref-ms",
    "pif",
    "ini",
    "inf",
    "drv",
    "manifest",
];
const UNFINISHED: &[&str] = &["crdownload", "part", "partial", "tmp", "temp", "download", "opdownload", "!ut", "aria2"];

fn type_folder(path: &Path) -> &'static str {
    let ext = ext_of(path);
    if DOCUMENTS.contains(&ext.as_str()) {
        return "documents";
    }
    match FileKind::from_ext(&ext) {
        FileKind::Image | FileKind::Svg => "images",
        FileKind::Video | FileKind::Subtitle => "videos",
        FileKind::Audio => "audio",
        FileKind::Pdf => "documents",
        FileKind::Archive => "archives",
        FileKind::Font => "fonts",
        FileKind::Text => "code",
        FileKind::Folder | FileKind::Any if matches!(ext.as_str(), "rar" | "iso" | "cab" | "arj" | "lzh" | "img") => "archives",
        FileKind::Folder | FileKind::Any if matches!(ext.as_str(), "psd" | "ai" | "xcf" | "indd" | "sketch" | "fig") => "images",
        FileKind::Folder | FileKind::Any => "others",
    }
}

fn default_label(key: &str) -> &'static str {
    match key {
        "documents" => "Documents",
        "images" => "Images",
        "videos" => "Videos",
        "audio" => "Audio",
        "archives" => "Archives",
        "fonts" => "Fonts",
        "code" => "Code",
        _ => "Others",
    }
}

/// Refuses folders whose layout belongs to Windows or to installed programs.
fn guard(folder: &Path, recursive: bool) -> Result<()> {
    if !folder.is_absolute() {
        return Err(Error::input("not a full path"));
    }
    let real = std::fs::canonicalize(folder).map_err(|e| fsx::at(folder, e))?;
    if !real.is_dir() {
        return Err(Error::input("not a folder"));
    }
    let refuse = |why: &str| Err(Error::input(format!("`{}` {why}", folder.display())));
    if real.parent().is_none() {
        return refuse("is a whole drive");
    }
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).and_then(|v| std::fs::canonicalize(v).ok());
    let temp = std::fs::canonicalize(std::env::temp_dir()).ok();
    let in_temp = temp.is_some_and(|t| real.starts_with(t));
    for k in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "APPDATA", "LOCALAPPDATA"] {
        if !in_temp && var(k).is_some_and(|d| real.starts_with(d)) {
            return refuse("belongs to Windows or to installed programs");
        }
    }
    if recursive && var("USERPROFILE").is_some_and(|d| d == real) {
        return refuse("holds all your personal folders; choose one of them");
    }
    Ok(())
}

/// Folders whose files only work together: programs, repositories, projects.
fn is_unit(dir: &Path) -> bool {
    const MARKERS: &[&str] = &[
        "package.json",
        "cargo.toml",
        "pyproject.toml",
        "go.mod",
        "pom.xml",
        "makefile",
        "cmakelists.txt",
        ".git",
        ".hg",
        ".svn",
    ];
    let Ok(entries) = std::fs::read_dir(fsx::exact(dir)) else { return true };
    entries.flatten().any(|e| {
        let name = PathBuf::from(e.file_name());
        let ext = ext_of(&name);
        MARKERS.contains(&name.to_string_lossy().to_lowercase().as_str())
            || matches!(ext.as_str(), "exe" | "dll" | "sln" | "csproj" | "vcxproj")
    })
}

fn plan(ctx: &CallCtx, a: Args) -> Result<Plan> {
    guard(&a.folder, a.recursive)?;
    let root = a.folder;
    let rules = a.rules.into_iter().map(Rule::parse).collect::<Result<Vec<_>>>()?;
    if a.scheme == Scheme::Rules && rules.is_empty() {
        return Err(Error::param("rules", "no rules"));
    }
    let label = |key: &str| match a.labels.get(key).map(|l| l.trim()).filter(|l| !l.is_empty()) {
        Some(l) => sanitize(l),
        None => default_label(key).into(),
    };
    let now = SystemTime::now();
    let mut out = Plan::default();
    let units = std::sync::Mutex::new(vec![]);
    let enter = |e: &Entry| {
        if e.hidden() {
            return false;
        }
        let unit = is_unit(&e.path);
        if unit {
            units.lock().unwrap_or_else(|e| e.into_inner()).push(Skipped::new(&e.path, "program_folder"));
        }
        !unit
    };
    let mut walk = Walk::new(&ctx.cancel);
    walk.enter = &enter;
    walk.depth = if a.recursive { usize::MAX } else { 1 };
    let mut found = walk.run(&root)?;
    out.skipped.append(&mut found.skipped);
    out.skipped.append(&mut units.into_inner().unwrap_or_else(|e| e.into_inner()));
    found.entries.sort_by(|a, b| natord::compare_ignore_case(&a.path.to_string_lossy(), &b.path.to_string_lossy()));

    let only: Option<HashSet<String>> = a.only.map(|v| v.iter().map(|p| path_key(p)).collect());
    let mut taken: HashSet<String> = HashSet::new();
    let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
    for e in found.entries.iter().filter(|e| e.kind != Kind::Dir) {
        ctx.cancel.check()?;
        let ext = ext_of(&e.path);
        let rule = rules.iter().find(|r| a.scheme == Scheme::Rules && r.matches(e, &root, now));
        let explicit = rule.is_some_and(|r| r.names(e, &root));
        let dest = match a.scheme {
            Scheme::Rules => match rule {
                Some(r) => r.dest.clone(),
                None => continue,
            },
            Scheme::ByType => label(type_folder(&e.path)).into(),
            Scheme::ByExtension if ext.is_empty() => label("others").into(),
            Scheme::ByExtension => sanitize(&ext.to_uppercase()).into(),
            Scheme::ByDate => {
                let year = date(e.modified, "YYYY");
                match a.date_folders {
                    _ if year.is_empty() => label("others").into(),
                    DateFolders::Year => year.into(),
                    DateFolders::Month => Path::new(&year).join(date(e.modified, "YYYY-MM")),
                }
            }
        };
        let dir = root.join(&dest);
        let home = path_key(&dir);
        if e.path.ancestors().skip(1).any(|p| path_key(p) == home) {
            continue;
        }
        let skip = if e.kind == Kind::Link {
            Some("link")
        } else if e.hidden() {
            Some("hidden")
        } else if !explicit && PROGRAMS.contains(&ext.as_str()) {
            Some("program")
        } else if !explicit && UNFINISHED.contains(&ext.as_str()) {
            Some("unfinished_download")
        } else if text(&e.path).is_none() {
            Some("unsupported_name")
        } else if fsx::in_use(&e.path) {
            Some("in_use")
        } else if blocked(&root, &dest) {
            Some("name_taken_by_file")
        } else {
            None
        };
        if let Some(why) = skip {
            out.skipped.push(Skipped::new(&e.path, why));
            continue;
        }
        if only.as_ref().is_some_and(|o| !o.contains(&path_key(&e.path))) {
            continue;
        }
        let wanted = dir.join(e.path.file_name().unwrap_or_default());
        let to = next_free(&wanted, |p| taken.contains(&path_key(p)) || fsx::occupied(p));
        taken.insert(path_key(&to));
        for part in dest.ancestors().filter(|p| !p.as_os_str().is_empty() && !fsx::occupied(&root.join(p))) {
            folders.insert(part.into());
        }
        out.moves.push(Planned { from: e.path.clone(), numbered: to != wanted, to, size: e.size });
        if out.moves.len() > MAX_MOVES {
            return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_MOVES} files to move")));
        }
    }
    // Sorted, so a parent always comes before its children.
    out.new_folders = folders.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    Ok(out)
}

/// A file sits where a destination folder would have to be.
fn blocked(root: &Path, dest: &Path) -> bool {
    let parts = dest.ancestors().filter(|p| !p.as_os_str().is_empty());
    parts.map(|p| root.join(p)).any(|p| fsx::lstat(&p).is_ok_and(|m| !m.is_dir()))
}

pub fn call_plan(ctx: &CallCtx, args: Value) -> Result<Value> {
    Ok(serde_json::to_value(plan(ctx, serde_json::from_value(args)?)?)?)
}

pub fn call_apply(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let folder = a.folder.clone();
    let p = plan(ctx, a)?;
    let (id, moved) = apply(ctx.env, &folder, &p, ctx)?;
    Ok(json!({ "journal_id": id, "moved": moved, "skipped": p.skipped }))
}

fn apply(env: &Env, folder: &Path, p: &Plan, ctx: &CallCtx) -> Result<(String, usize)> {
    let list: Vec<Move> = p.moves.iter().map(|m| Move::new(m.from.clone(), m.to.clone())).collect();
    let dirs = p.new_folders.iter().map(|d| folder.join(d)).collect();
    let n = list.len();
    Ok((moves::apply(env, "organize", vec![list], dirs, &ctx.cancel)?, n))
}
