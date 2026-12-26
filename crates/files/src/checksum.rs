//! Checksums: compute, save in the format `sha256sum` uses, and verify.

use crate::encoding::decode;
use crate::fsx::{self, Entry, Kind, name_of};
use crate::hashing::{Algorithm, hash_file, hash_one};
use crate::walk::{Skipped, Ticker, Walk, io_pool, roots};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use xnz_core::kind::ext_of;
use xnz_core::output::collect_name;
use xnz_core::{
    CallCtx, CancelToken, Category, Cost, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry,
    Result, ToolSpec,
};

const SUMS_LIMIT: u64 = 64 << 20;
const MAX_FILES: usize = 100_000;
const SUFFIX: &str = "-checksums";

pub fn register(r: &mut Registry) {
    let kinds = &[FileKind::Any, FileKind::Folder];
    let spec = ToolSpec::collect("files.checksum_file", Category::Files, kinds, Produces::Kind(FileKind::Any));
    let params = vec![Param::select("algorithm", &["sha256", "sha512", "sha1", "md5", "blake3"], "sha256")];
    r.collect(spec.suffix(SUFFIX).cost(Cost::Io).params(params), save);
}

/// Every regular file in `paths`, folders included, in natural order.
fn gather(paths: &[PathBuf], cancel: &CancelToken) -> Result<(Vec<Entry>, Vec<Skipped>)> {
    let (mut files, mut skipped) = (vec![], vec![]);
    for p in paths {
        // Follows a link given directly; the ones inside folders are left alone.
        let meta = std::fs::metadata(fsx::exact(p)).map_err(|e| fsx::at(p, e))?;
        if meta.is_dir() {
            let mut w = Walk::new(cancel).run(p)?;
            w.entries.retain(|e| e.kind == Kind::File);
            w.entries.sort_by(|a, b| natord::compare_ignore_case(&a.path.to_string_lossy(), &b.path.to_string_lossy()));
            files.append(&mut w.entries);
            skipped.append(&mut w.skipped);
        } else {
            files.push(Entry::new(p.clone(), &meta));
        }
        if files.len() > MAX_FILES {
            return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_FILES} files")));
        }
    }
    Ok((files, skipped))
}

pub fn call_hash(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        paths: Vec<PathBuf>,
        algorithms: Vec<Algorithm>,
    }
    let mut a: Args = serde_json::from_value(args)?;
    let mut seen = std::collections::HashSet::new();
    a.algorithms.retain(|x| seen.insert(*x));
    if a.algorithms.is_empty() {
        return Err(Error::param("algorithms", "choose at least one"));
    }
    let (files, skipped) = gather(&roots(&a.paths)?, &ctx.cancel)?;
    let total: u64 = files.iter().map(|f| f.size).sum();
    let done = AtomicU64::new(0);
    let ticker = Ticker::new(&*ctx.progress);
    let one = |e: &Entry| -> Result<Value> {
        let on = |n: u64| {
            let d = done.fetch_add(n, Ordering::Relaxed) + n;
            ticker.tick(|| json!({ "done": d, "total": total }));
            ctx.cancel.check()
        };
        let path = e.path.to_string_lossy();
        match hash_file(&e.path, &a.algorithms, on) {
            Ok((size, hashes)) => {
                let map: Map<String, Value> = a.algorithms.iter().zip(hashes).map(|(a, h)| (a.name().into(), h.into())).collect();
                Ok(json!({ "path": path, "size": size, "hashes": map }))
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => Ok(json!({ "path": path, "size": e.size, "hashes": {}, "error": err })),
        }
    };
    let files: Vec<Value> = io_pool()?.install(|| files.par_iter().map(one).collect::<Result<_>>())?;
    Ok(json!({ "files": files, "skipped": skipped }))
}

/// One entry of a checksum file.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub hash: String,
    pub name: String,
    pub algorithm: Algorithm,
}

/// Understands `sha256sum` output, BSD `SHA256 (name) = hash`, `.sfv`, and a file holding a lone hash.
pub fn parse_sums(path: &Path) -> Result<Vec<Line>> {
    let size = fsx::lstat(path).map_err(|e| fsx::at(path, e))?.len();
    if size > SUMS_LIMIT {
        return Err(Error::new(ErrorCode::TooLarge, "this is too big to be a checksum file"));
    }
    // PowerShell's `>` writes UTF-16, and old tools write whatever the system uses.
    let (text, _) = decode(&std::fs::read(fsx::exact(path))?, "auto")?;
    let ext = ext_of(path);
    let own_name = name_of(path);
    let subject =
        own_name.strip_suffix(&format!(".{}", path.extension().unwrap_or_default().to_string_lossy())).unwrap_or(&own_name);
    let lines: Vec<Line> = text.lines().filter_map(|l| parse_line(l.trim(), &ext, subject)).collect();
    if lines.is_empty() { Err(Error::input("no checksums found in this file")) } else { Ok(lines) }
}

fn parse_line(line: &str, ext: &str, subject: &str) -> Option<Line> {
    if line.is_empty() || line.starts_with([';', '#']) {
        return None;
    }
    let is_hash = |s: &str| matches!(s.len(), 8 | 32 | 40 | 64 | 128) && s.bytes().all(|b| b.is_ascii_hexdigit());
    let guess = |hash: &str| match hash.len() {
        8 => Algorithm::Crc32,
        32 => Algorithm::Md5,
        40 => Algorithm::Sha1,
        128 => Algorithm::Sha512,
        _ if matches!(ext, "b3" | "blake3") => Algorithm::Blake3,
        _ => Algorithm::Sha256,
    };
    let make = |hash: &str, name: &str, algorithm| {
        let name = name.trim();
        (!name.is_empty()).then(|| Line { hash: hash.to_ascii_lowercase(), name: name.into(), algorithm })
    };
    // GNU marks names with escaped characters by a leading backslash.
    let (line, escaped) = line.strip_prefix('\\').map_or((line, false), |l| (l, true));
    if let Some((head, hash)) = line.rsplit_once(") = ")
        && let Some((algorithm, name)) = head.split_once(" (")
        && is_hash(hash.trim())
    {
        return make(hash.trim(), name, Algorithm::by_name(algorithm)?);
    }
    if is_hash(line) {
        return make(line, subject, guess(line));
    }
    if let Some((hash, name)) = line.split_once(char::is_whitespace)
        && is_hash(hash)
        && (hash.len() != 8 || ext != "sfv")
    {
        let name = name.strip_prefix([' ', '*']).unwrap_or(name);
        let name = if escaped { name.replace("\\n", "\n").replace("\\\\", "\\") } else { name.into() };
        return make(hash, &name, guess(hash));
    }
    let (name, hash) = line.rsplit_once(char::is_whitespace)?;
    if is_hash(hash) && ext == "sfv" { make(hash, name, guess(hash)) } else { None }
}

/// `name` below `folder`. `None` if it points anywhere else: a checksum file from the internet has
/// no business making us open network shares.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let rel = Path::new(&name);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    (plain && !name.contains(':')).then(|| folder.join(rel))
}

#[derive(Serialize)]
struct Checked {
    name: String,
    algorithm: &'static str,
    /// `ok`, `mismatch`, `missing`, `unreadable`, or `unsafe` for names outside the folder.
    status: &'static str,
    expected: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    actual: Option<String>,
}

pub fn call_verify(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        path: PathBuf,
    }
    let a: Args = serde_json::from_value(args)?;
    let lines = parse_sums(&a.path)?;
    let folder = a.path.parent().unwrap_or(Path::new("."));
    let targets: Vec<Option<PathBuf>> = lines.iter().map(|l| inside(folder, &l.name)).collect();
    let total: u64 = targets.iter().flatten().filter_map(|p| fsx::lstat(p).ok()).map(|m| m.len()).sum();
    let done = AtomicU64::new(0);
    let ticker = Ticker::new(&*ctx.progress);
    let check = |(l, target): (&Line, &Option<PathBuf>)| -> Result<Checked> {
        let out = |status, actual| Checked {
            name: l.name.clone(),
            algorithm: l.algorithm.name(),
            status,
            expected: l.hash.clone(),
            actual,
        };
        let Some(path) = target else { return Ok(out("unsafe", None)) };
        let on = |n: u64| {
            let d = done.fetch_add(n, Ordering::Relaxed) + n;
            ticker.tick(|| json!({ "done": d, "total": total }));
            ctx.cancel.check()
        };
        Ok(match hash_one(path, l.algorithm, on) {
            Ok((_, h)) if h == l.hash => out("ok", None),
            Ok((_, h)) => out("mismatch", Some(h)),
            Err(e) if e.is_cancelled() => return Err(e),
            Err(e) if e.code == ErrorCode::NotFound => out("missing", None),
            Err(_) => out("unreadable", None),
        })
    };
    let entries: Vec<Checked> = io_pool()?.install(|| lines.par_iter().zip(&targets).map(check).collect::<Result<_>>())?;
    let count = |s: &str| entries.iter().filter(|e| e.status == s).count();
    let counts = json!({
        "ok": count("ok"), "mismatch": count("mismatch"), "missing": count("missing"),
        "unreadable": count("unreadable"), "unsafe": count("unsafe"),
    });
    Ok(json!({ "entries": entries, "counts": counts }))
}

fn save(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let algorithm = Algorithm::by_name(p.str("algorithm")).ok_or_else(|| Error::param("algorithm", "unknown"))?;
    let inputs: Vec<PathBuf> = inputs.iter().map(std::path::absolute).collect::<Result<_, _>>()?;
    let (files, skipped) = gather(&inputs, &ctx.cancel)?;
    if let Some(s) = skipped.first() {
        // A list that silently lacks files would later "verify" fine.
        return Err(Error::new(ErrorCode::PermissionDenied, format!("could not read `{}`", s.path)));
    }
    if files.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no files"));
    }
    // Names are relative to where the list lands by default: beside the first input.
    let beside = inputs[0].parent().unwrap_or(&inputs[0]);
    let base = beside.ancestors().find(|b| files.iter().all(|f| f.path.starts_with(b)));
    let base = base.ok_or_else(|| Error::input("the files are on different drives"))?;

    let total: u64 = files.iter().map(|f| f.size).sum::<u64>().max(1);
    let done = AtomicU64::new(0);
    let line = |e: &Entry| -> Result<String> {
        let (_, h) = hash_one(&e.path, algorithm, |n| {
            ctx.progress((done.fetch_add(n, Ordering::Relaxed) + n) as f32 / total as f32);
            ctx.check()
        })?;
        let rel = e.path.strip_prefix(base).unwrap_or(&e.path);
        let rel = rel.to_str().ok_or_else(|| Error::input(format!("`{}` has an invalid name", e.path.display())))?;
        Ok(format!("{h}  {}\n", if cfg!(windows) { rel.replace('\\', "/") } else { rel.into() }))
    };
    let lines: Vec<String> = io_pool()?.install(|| files.par_iter().map(line).collect::<Result<_>>())?;
    let ext = if algorithm == Algorithm::Blake3 { "b3" } else { algorithm.name() };
    let name = if ctx.name() != collect_name(&inputs[0], SUFFIX) {
        ctx.name().to_string()
    } else if let [one] = &inputs[..] {
        name_of(one)
    } else {
        "checksums".into()
    };
    let out = ctx.output_named(&format!("{name}.{ext}"));
    std::fs::write(&out, lines.concat())?;
    let done = Outcome::file(out);
    let elsewhere = base != beside;
    Ok(if elsewhere { done.with_note(Note::new("checksums_relative_to").arg("folder", base.display())) } else { done })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_common_format() {
        let h = "a".repeat(64);
        let line = |l: &str, ext: &str| parse_line(l, ext, "foto.png").map(|l| (l.name, l.algorithm));
        assert_eq!(line(&format!("{h}  São João.txt"), "sha256"), Some(("São João.txt".into(), Algorithm::Sha256)));
        assert_eq!(line(&format!("{h} *a b.bin"), ""), Some(("a b.bin".into(), Algorithm::Sha256)));
        assert_eq!(line(&format!("SHA256 (a (1).bin) = {h}"), ""), Some(("a (1).bin".into(), Algorithm::Sha256)));
        assert_eq!(line(&h, "sha256"), Some(("foto.png".into(), Algorithm::Sha256)));
        assert_eq!(line(&h, "b3"), Some(("foto.png".into(), Algorithm::Blake3)));
        assert_eq!(line("my file.bin DEADBEEF", "sfv"), Some(("my file.bin".into(), Algorithm::Crc32)));
        assert_eq!(line(&format!("\\{h}  a\\\\b"), ""), Some(("a\\b".into(), Algorithm::Sha256)));
        for bad in ["; comment", "", "hello world", &h[..10], "zz  a"] {
            assert_eq!(line(bad, ""), None, "{bad}");
        }
    }

    #[test]
    fn names_stay_inside_the_folder() {
        let f = Path::new("base");
        assert!(inside(f, "a/b.txt").is_some() && inside(f, "./a").is_some() && inside(f, "a\\b").is_some());
        for bad in ["../x", "a/../../x", "/etc/passwd", "C:/x", "C:x", "\\\\server\\share\\x", "x:stream"] {
            assert_eq!(inside(f, bad), None, "{bad}");
        }
    }
}
