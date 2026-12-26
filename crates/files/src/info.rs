//! Everything worth knowing about a file or folder.

use crate::fsx::{self, Entry, Kind};
use crate::hashing::{Algorithm, hash_one};
use crate::walk::Walk;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Category, Cost, Ctx, FileKind, Outcome, Params, Produces, Registry, Result, ToolSpec};

const HASH_LIMIT: u64 = 200_000_000;

pub fn register(r: &mut Registry) {
    let spec = ToolSpec::each("files.info", Category::Files, &[FileKind::Any, FileKind::Folder], Produces::Report);
    r.each(spec.cost(Cost::Io), run);
}

#[derive(Serialize)]
struct Row {
    label: &'static str,
    value: Value,
    /// How to show the value: `bytes`, `number`, `datetime` (ms since 1970), `bool`, `mono`, `code`
    /// (translate as `files.info.r.<value>`) or `text`.
    format: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    warning: bool,
}

#[derive(Default)]
struct Rows(Vec<Row>);

impl Rows {
    fn add(&mut self, label: &'static str, format: &'static str, value: impl Into<Value>) {
        self.0.push(Row { label, value: value.into(), format, warning: false });
    }
    fn warn(&mut self, label: &'static str, code: &'static str) {
        self.0.push(Row { label, value: code.into(), format: "code", warning: true });
    }
}

fn run(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let e = Entry::read(input).map_err(|err| fsx::at(input, err))?;
    let mut groups = vec![];
    let mut push = |key: &str, rows: Rows| {
        if !rows.0.is_empty() {
            groups.push(json!({ "key": key, "rows": rows.0 }));
        }
    };

    let mut general = Rows::default();
    general.add("name", "text", Some(e.name()).filter(|n| !n.is_empty()).unwrap_or_else(|| input.to_string_lossy().into_owned()));
    general.add("location", "text", input.parent().unwrap_or(input).to_string_lossy().into_owned());
    if e.kind == Kind::File {
        general.add("size", "bytes", e.size);
    }
    push("general", general);
    push("dates", dates(input, &e));
    if e.kind == Kind::Dir {
        push("content", folder(ctx, input)?);
    } else if !e.cloud_only() {
        push("type", kind(input)?);
        if e.size <= HASH_LIMIT {
            let mut done = 0;
            let (_, h) = hash_one(input, Algorithm::Sha256, |n| {
                done += n;
                ctx.progress(done as f32 / e.size.max(1) as f32);
                ctx.check()
            })?;
            let mut rows = Rows::default();
            rows.add("sha256", "mono", h);
            push("checksum", rows);
        }
    }
    push("attributes", attributes(input, &e));
    Outcome::report(json!({ "groups": groups }))
}

fn dates(input: &Path, e: &Entry) -> Rows {
    let mut rows = Rows::default();
    let accessed = fsx::lstat(input).and_then(|m| m.accessed()).ok();
    for (label, t) in [("modified", e.modified), ("created", e.created), ("accessed", accessed)] {
        if let Some(ms) = fsx::millis(t) {
            rows.add(label, "datetime", ms);
        }
    }
    rows
}

fn attributes(input: &Path, e: &Entry) -> Rows {
    let mut rows = Rows::default();
    const COMPRESSED: u32 = 0x800;
    const ENCRYPTED: u32 = 0x4000;
    for (label, bit) in [
        ("read_only", fsx::READONLY),
        ("hidden", fsx::HIDDEN),
        ("system", fsx::SYSTEM),
        ("ntfs_compressed", COMPRESSED),
        ("ntfs_encrypted", ENCRYPTED),
    ] {
        if e.attrs & bit != 0 {
            rows.add(label, "bool", true);
        }
    }
    if e.cloud_only() {
        rows.add("cloud_only", "bool", true);
    }
    if e.kind == Kind::Link {
        rows.add("link", "bool", true);
    }
    if e.kind == Kind::File && !e.cloud_only() {
        if let Some((_, links)) = fsx::open(input).ok().and_then(|f| fsx::file_id(&f)).filter(|(_, n)| *n > 1) {
            rows.add("hard_links", "number", links);
        }
        if from_internet(input) {
            rows.add("from_internet", "bool", true);
        }
    }
    rows
}

/// Browsers mark downloads with a `Zone.Identifier` stream; zone 3 is the internet.
fn from_internet(input: &Path) -> bool {
    let mut stream = fsx::exact(input).into_os_string();
    stream.push(":Zone.Identifier");
    let mut text = String::new();
    cfg!(windows)
        && std::fs::File::open(stream).and_then(|f| f.take(4096).read_to_string(&mut text)).is_ok()
        && text.lines().any(|l| matches!(l.trim(), "ZoneId=3" | "ZoneId=4"))
}

/// Extensions that are a zip file inside.
const ZIP_BASED: &[&str] = &[
    "zip", "docx", "docm", "dotx", "xlsx", "xlsm", "xltx", "pptx", "pptm", "ppsx", "odt", "ods", "odp", "odg", "epub", "jar",
    "war", "apk", "aab", "ipa", "xpi", "vsix", "whl", "nupkg", "cbz", "kmz", "3mf", "pages", "numbers", "key", "appx", "msix",
    "usdz", "sketch",
];
/// Compound files from before the zip-based formats.
const OLE_BASED: &[&str] = &["doc", "xls", "ppt", "msi", "msg", "dot", "xlt", "pps", "vsd", "mpp", "pub"];
const EXE_BASED: &[&str] = &["exe", "dll", "sys", "scr", "ocx", "cpl", "drv", "com", "efi", "mui", "ax", "node", "pyd"];
/// Different names for one format.
const ALIASES: &[&[&str]] = &[
    &["jpg", "jpeg", "jpe", "jfif"],
    &["tif", "tiff", "dng", "cr2", "nef", "arw", "orf", "rw2", "raf"],
    &["mp4", "m4v", "m4a", "mov", "3gp", "m4b", "f4v", "heic", "heif", "avif", "cr3"],
    &["mkv", "webm", "mka"],
    &["ogg", "oga", "ogv", "opus"],
    &["gz", "tgz", "svgz", "emz"],
    &["bz2", "tbz2"],
    &["xz", "txz"],
    &["zst", "tzst"],
    &["mpg", "mpeg", "vob", "mp3", "mp2"],
    &["aif", "aiff", "aifc"],
    &["html", "htm", "xhtml"],
    &["wmv", "wma", "asf"],
    &["rtf", "doc"],
    &["ps", "eps", "ai"],
    &["sqlite", "db", "sqlite3"],
    &["png", "apng"],
];

fn kind(input: &Path) -> Result<Rows> {
    let mut rows = Rows::default();
    let ext = ext_of(input);
    let mut head = vec![];
    fsx::open_named(input)?.take(64 * 1024).read_to_end(&mut head)?;
    if !ext.is_empty() {
        rows.add("extension", "mono", ext.clone());
    }
    let Some(real) = infer::get(&head) else {
        if looks_like_text(&head) {
            rows.add("real_type", "text", "text/plain");
        }
        // These always start with a signature, so its absence means the content is something else.
        let signed = ["png", "jpg", "jpeg", "gif", "pdf", "zip", "docx", "xlsx", "pptx", "7z", "exe"];
        if signed.contains(&ext.as_str()) && !head.is_empty() {
            rows.warn("type_warning", "extension_mismatch");
        }
        return Ok(rows);
    };
    rows.add("real_type", "text", real.mime_type());
    rows.add("usual_extension", "mono", real.extension());
    if head.starts_with(b"MZ") && !EXE_BASED.contains(&ext.as_str()) {
        rows.warn("type_warning", "disguised_program");
    } else if !agrees(&ext, real.extension()) {
        rows.warn("type_warning", "extension_mismatch");
    }
    Ok(rows)
}

fn looks_like_text(head: &[u8]) -> bool {
    // A character cut in half by the read limit is not an error.
    !head.is_empty() && !head.contains(&0) && std::str::from_utf8(head).map_or_else(|e| e.error_len().is_none(), |_| true)
}

/// Whether the extension is believable for the detected format. Extensions we know nothing about are.
fn agrees(ext: &str, real: &str) -> bool {
    let known = infer::is_supported(ext) || FileKind::from_ext(ext) != FileKind::Any;
    let zip = |e: &str| ZIP_BASED.contains(&e);
    let ole = |e: &str| OLE_BASED.contains(&e);
    ext.is_empty()
        || !known
        || ext == real
        || (zip(ext) && zip(real))
        || (ole(ext) && ole(real))
        || ALIASES.iter().any(|g| g.contains(&ext) && g.contains(&real))
        // HTML, XML and scripts are text; which text extension they carry is the owner's business.
        || (matches!(real, "html" | "xml" | "sh") && matches!(FileKind::from_ext(ext), FileKind::Text | FileKind::Svg | FileKind::Subtitle))
}

fn folder(ctx: &Ctx, input: &Path) -> Result<Rows> {
    let found = Walk::new(&ctx.cancel).run(input)?;
    let files: Vec<&Entry> = found.entries.iter().filter(|e| e.kind == Kind::File).collect();
    let mut rows = Rows::default();
    rows.add("total_size", "bytes", files.iter().map(|e| e.size).sum::<u64>());
    rows.add("files", "number", files.len());
    rows.add("folders", "number", found.entries.iter().filter(|e| e.kind == Kind::Dir).count());
    if let Some(e) = files.iter().max_by_key(|e| e.size) {
        rows.add("largest_file", "text", e.path.strip_prefix(input).unwrap_or(&e.path).to_string_lossy().into_owned());
        rows.add("largest_file_size", "bytes", e.size);
    }
    let mut by_ext: HashMap<String, usize> = HashMap::new();
    files.iter().for_each(|e| *by_ext.entry(ext_of(&e.path)).or_default() += 1);
    if let Some((ext, n)) =
        by_ext.into_iter().filter(|(e, _)| !e.is_empty()).max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    {
        rows.add("most_common_type", "text", format!("{ext} ({n})"));
    }
    if let Some(ms) = fsx::millis(files.iter().filter_map(|e| e.modified).max()) {
        rows.add("newest_change", "datetime", ms);
    }
    if !found.skipped.is_empty() {
        rows.add("unreadable", "number", found.skipped.len());
    }
    Ok(rows)
}
