//! Compares two files, or two folders.

use crate::fsx::{self, Entry, Kind};
use crate::hashing::{Algorithm, Hasher};
use crate::walk::{Patterns, Skipped, Ticker, Walk, io_pool, reason_of};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use xnz_core::names::{path_key, same_path};
use xnz_core::{CallCtx, Error, Result};

const BLOCK: usize = 1 << 20;
const CONTEXT: usize = 96;
const MAX_ENTRIES: usize = 100_000;

/// Fills `buf` as far as the file goes, so both sides stay aligned.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

pub fn call_files(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        a: PathBuf,
        b: PathBuf,
    }
    let Args { a, b } = serde_json::from_value(args)?;
    let mut files = [fsx::open_named(&a)?, fsx::open_named(&b)?];
    let ids = files.each_ref().map(|f| fsx::file_id(f).map(|(id, _)| id));
    let sizes = [files[0].metadata()?.len(), files[1].metadata()?.len()];
    let ticker = Ticker::new(&*ctx.progress);
    let total = sizes[0].max(sizes[1]);

    let mut hashers = [Hasher::new(Algorithm::Sha256), Hasher::new(Algorithm::Sha256)];
    let mut bufs = [vec![0u8; BLOCK], vec![0u8; BLOCK]];
    let mut offset = 0u64;
    let mut first: Option<u64> = None;
    loop {
        ctx.cancel.check()?;
        let [fa, fb] = &mut files;
        let [ba, bb] = &mut bufs;
        let (na, nb) = (fill(fa, ba).map_err(|e| fsx::at(&a, e))?, fill(fb, bb).map_err(|e| fsx::at(&b, e))?);
        if na == 0 && nb == 0 {
            break;
        }
        let (xa, xb) = (&ba[..na], &bb[..nb]);
        let [ha, hb] = &mut hashers;
        rayon::join(|| ha.update(xa), || hb.update(xb));
        if first.is_none() && xa != xb {
            let at = xa.iter().zip(xb).position(|(x, y)| x != y).unwrap_or(na.min(nb));
            first = Some(offset + at as u64);
        }
        offset += na.max(nb) as u64;
        ticker.tick(|| json!({ "done": offset, "total": total }));
    }
    let context = first.map(|at| -> Result<Value> {
        let start = (at & !15).saturating_sub(32);
        let mut dump = [String::new(), String::new()];
        for (f, out) in files.iter_mut().zip(&mut dump) {
            let mut buf = [0; CONTEXT];
            f.seek(SeekFrom::Start(start))?;
            let n = fill(f, &mut buf)?;
            *out = crate::hashing::hex(&buf[..n]);
        }
        Ok(json!({ "offset": start, "a": dump[0], "b": dump[1] }))
    });
    let [ha, hb] = hashers;
    Ok(json!({
        "identical": first.is_none(),
        "same_file": ids[0].is_some() && ids[0] == ids[1],
        "size_a": sizes[0],
        "size_b": sizes[1],
        "sha256_a": ha.finish(),
        "sha256_b": hb.finish(),
        "first_difference": first,
        "context": context.transpose()?,
    }))
}

#[derive(Clone, Copy, PartialEq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum By {
    #[default]
    SizeDate,
    Content,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
enum Status {
    Different,
    OnlyA,
    OnlyB,
    Same,
}

#[derive(Serialize)]
struct Row {
    rel: String,
    status: Status,
    size_a: Option<u64>,
    size_b: Option<u64>,
    modified_a: Option<i64>,
    modified_b: Option<i64>,
}

pub fn call_folders(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        a: PathBuf,
        b: PathBuf,
        #[serde(default)]
        by: By,
        #[serde(default)]
        exclude_patterns: Vec<String>,
    }
    let args: Args = serde_json::from_value(args)?;
    if same_path(&args.a, &args.b) || fsx::id_of(&args.a).is_some_and(|i| fsx::id_of(&args.b) == Some(i)) {
        return Err(Error::input("both sides are the same folder"));
    }
    let exclude = Patterns::parse(&args.exclude_patterns, "exclude_patterns")?;
    let ticker = Ticker::new(&*ctx.progress);
    let mut skipped: Vec<Skipped> = vec![];
    // Keyed by comparable path; the map keeps the output sorted.
    let mut pairs: BTreeMap<String, [Option<Entry>; 2]> = BTreeMap::new();
    let mut found = 0;
    for (side, root) in [&args.a, &args.b].into_iter().enumerate() {
        let mut walk = Walk::new(&ctx.cancel);
        let enter = |e: &Entry| !exclude.matches(&e.path, root);
        let tick = |n: usize| ticker.tick(|| json!({ "phase": "scan", "files": found + n }));
        (walk.enter, walk.tick) = (&enter, &tick);
        let w = walk.run(root)?;
        skipped.extend(w.skipped);
        found += w.entries.len();
        for e in w.entries.into_iter().filter(|e| e.kind == Kind::File && !exclude.matches(&e.path, root)) {
            let rel = e.path.strip_prefix(root).unwrap_or(&e.path).to_path_buf();
            pairs.entry(path_key(&rel)).or_default()[side] = Some(e);
        }
    }

    let total: u64 = pairs.values().filter_map(|p| both(p).filter(|(a, b)| a.size == b.size).map(|(a, _)| a.size)).sum();
    let done = AtomicU64::new(0);
    let compare = |pair: &[Option<Entry>; 2]| -> Result<(Status, Option<Skipped>)> {
        let Some((a, b)) = both(pair) else {
            return Ok((if pair[0].is_some() { Status::OnlyA } else { Status::OnlyB }, None));
        };
        if a.size != b.size {
            return Ok((Status::Different, None));
        }
        if args.by == By::SizeDate {
            return Ok((if same_time(a, b) { Status::Same } else { Status::Different }, None));
        }
        let on = |n: u64| {
            let d = done.fetch_add(n, Ordering::Relaxed) + n;
            ticker.tick(|| json!({ "phase": "compare", "done": d, "total": total }));
            ctx.cancel.check()
        };
        if let Some(e) = [a, b].into_iter().find(|e| e.cloud_only()) {
            return Ok((Status::Different, Some(Skipped::new(&e.path, "cloud_only"))));
        }
        match same_content(&a.path, &b.path, on)? {
            Ok(same) => Ok((if same { Status::Same } else { Status::Different }, None)),
            Err(s) => Ok((Status::Different, Some(s))),
        }
    };
    let list: Vec<[Option<Entry>; 2]> = pairs.into_values().collect();
    let results: Vec<_> = io_pool()?.install(|| list.par_iter().map(compare).collect::<Result<_>>())?;

    let mut counts = [0usize; 4];
    let mut rows = vec![];
    for (pair, (status, skip)) in list.iter().zip(results) {
        counts[status as usize] += 1;
        skipped.extend(skip);
        let [a, b] = pair;
        let (root, e) = match (a, b) {
            (Some(e), _) => (&args.a, e),
            (None, Some(e)) => (&args.b, e),
            (None, None) => continue,
        };
        let rel = e.path.strip_prefix(root).unwrap_or(&e.path).to_string_lossy().into_owned();
        let (size, date) =
            (|e: &Option<Entry>| e.as_ref().map(|e| e.size), |e: &Option<Entry>| fsx::millis(e.as_ref()?.modified));
        rows.push(Row { rel, status, size_a: size(a), size_b: size(b), modified_a: date(a), modified_b: date(b) });
    }
    let truncated = rows.len() > MAX_ENTRIES;
    if truncated {
        // Differences are what people look for; equal files go first when something has to.
        rows.sort_by_key(|r| r.status);
        rows.truncate(MAX_ENTRIES);
        rows.sort_by(|a, b| a.rel.cmp(&b.rel));
    }
    Ok(json!({
        "entries": rows,
        "counts": {
            "different": counts[0], "only_a": counts[1], "only_b": counts[2], "same": counts[3],
        },
        "truncated": truncated,
        "skipped": skipped,
    }))
}

fn both(p: &[Option<Entry>; 2]) -> Option<(&Entry, &Entry)> {
    p[0].as_ref().zip(p[1].as_ref())
}

/// FAT and zip store dates in steps of two seconds, so copies are often off by that much.
fn same_time(a: &Entry, b: &Entry) -> bool {
    match (fsx::millis(a.modified), fsx::millis(b.modified)) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 2000,
        (a, b) => a == b,
    }
}

fn same_content(a: &Path, b: &Path, on: impl Fn(u64) -> Result<()>) -> Result<Result<bool, Skipped>> {
    let open = |p: &Path| fsx::open(p).map_err(|e| Skipped::new(p, reason_of(&e)));
    let (mut fa, mut fb) = match (open(a), open(b)) {
        (Ok(x), Ok(y)) => (x, y),
        (Err(s), _) | (_, Err(s)) => return Ok(Err(s)),
    };
    let (mut ba, mut bb) = (vec![0; BLOCK], vec![0; BLOCK]);
    loop {
        let na = match fill(&mut fa, &mut ba) {
            Ok(n) => n,
            Err(e) => return Ok(Err(Skipped::io(a, &e))),
        };
        let nb = match fill(&mut fb, &mut bb) {
            Ok(n) => n,
            Err(e) => return Ok(Err(Skipped::io(b, &e))),
        };
        if ba[..na] != bb[..nb] {
            return Ok(Ok(false));
        }
        if na == 0 {
            return Ok(Ok(true));
        }
        on(na as u64)?;
    }
}
