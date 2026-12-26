//! Packs files and folders. Everything is streamed; links are never followed.

use super::ARCHIVE_SUFFIX;
use crate::fsx::{self, Entry, Kind, name_of};
use crate::walk::Walk;
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, NtTime, Password, SourceReader};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use xnz_core::kind::ext_of;
use xnz_core::names::{path_key, stem_of};
use xnz_core::output::collect_name;
use xnz_core::{Ctx, Error, ErrorCode, Note, Outcome, Params, Result};
use zip::write::{FullFileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipWriter};

/// Left behind by our own engine while it works; never part of the user's data.
const STAGE_PREFIX: &str = ".xnz-stage-";
/// Files are compressed together in blocks of this size, a balance between ratio and the cost of
/// getting one file out.
const SOLID_BLOCK: u64 = 64 << 20;

struct Item {
    path: PathBuf,
    /// Path inside the archive, with `/`.
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Fast,
    Balanced,
    Best,
}

pub fn run(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let format = p.str("format");
    let password = p.str("password");
    if !password.is_empty() && !matches!(format, "zip" | "7z") {
        return Err(Error::param("password", format!("{format} has no encryption; use zip or 7z")));
    }
    let level = match p.str("level") {
        "fast" => Level::Fast,
        "best" => Level::Best,
        _ => Level::Balanced,
    };
    let mut plan = collect(ctx, inputs, p.bool("skip_unreadable"))?;
    if plan.items.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "nothing to archive"));
    }
    if p.bool("skip_unreadable") {
        let before = plan.items.len();
        plan.items.retain(|i| i.is_dir || fsx::open(&i.path).is_ok());
        plan.unreadable += before - plan.items.len();
    }
    let out = ctx.output_named(&format!("{}.{format}", default_name(ctx, inputs, format)));
    let feed = Feed { ctx, done: AtomicU64::new(0), total: plan.items.iter().map(|i| i.size).sum::<u64>().max(1) };
    let w = BufWriter::with_capacity(1 << 20, File::create(&out)?);
    let result = match format {
        "zip" => zip(&feed, &plan.items, w, level, password),
        "7z" => seven(&feed, &plan.items, w, level, password),
        _ => compressed_tar(&feed, &plan.items, w, level, format),
    };
    // The packers wrap whatever stopped them in their own errors; a cancellation is still a cancellation.
    result.map_err(|e| if ctx.cancel.is_cancelled() { Error::cancelled() } else { e })?;
    let out = Outcome::file(out);
    Ok(if plan.unreadable > 0 {
        out.with_note(Note::new("files_unreadable").arg("count", plan.unreadable))
    } else if plan.links > 0 {
        out.with_note(Note::new("links_skipped").arg("count", plan.links))
    } else {
        out
    })
}

/// `Photos` for a folder, the parent's name for several files, never the name of an input.
fn default_name(ctx: &Ctx, inputs: &[PathBuf], format: &str) -> String {
    if inputs.first().is_none_or(|f| ctx.name() != collect_name(f, ARCHIVE_SUFFIX)) {
        return ctx.name().into();
    }
    let first = &inputs[0];
    let parent = first.parent().map(name_of).filter(|n| !n.is_empty());
    let name = match inputs {
        [one] if one.is_dir() => name_of(one),
        [one] => stem_of(one),
        _ => parent.unwrap_or_else(|| stem_of(first)),
    };
    let clash = inputs.iter().any(|i| name_of(i).to_lowercase() == format!("{name}.{format}").to_lowercase());
    if clash || name.is_empty() { ctx.name().into() } else { name }
}

#[derive(Default)]
struct Plan {
    items: Vec<Item>,
    links: usize,
    unreadable: usize,
}

fn collect(ctx: &Ctx, inputs: &[PathBuf], lenient: bool) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut tops: HashSet<String> = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    for input in inputs {
        let input = std::path::absolute(input)?;
        if !seen.insert(path_key(&input)) {
            continue;
        }
        let meta = std::fs::metadata(fsx::exact(&input)).map_err(|e| fsx::at(&input, e))?;
        let top = unique(&input, &mut tops);
        let root = Entry::new(input.clone(), &meta);
        plan.add(&root, top.clone())?;
        if root.kind != Kind::Dir {
            continue;
        }
        let mut walk = Walk::new(&ctx.cancel);
        let enter = |e: &Entry| !e.name().starts_with(STAGE_PREFIX);
        walk.enter = &enter;
        let mut found = walk.run(&input)?;
        if let Some(s) = found.skipped.first().filter(|_| !lenient) {
            return Err(Error::new(ErrorCode::PermissionDenied, format!("could not read `{}`", s.path)));
        }
        plan.unreadable += found.skipped.len();
        found.entries.sort_by(|a, b| a.path.cmp(&b.path));
        for e in &found.entries {
            let rel = e.path.strip_prefix(&input).map_err(Error::internal)?;
            if rel.iter().any(|c| c.to_string_lossy().starts_with(STAGE_PREFIX)) {
                continue;
            }
            let parts: Option<Vec<&str>> = rel.iter().map(|c| c.to_str()).collect();
            let parts = parts.ok_or_else(|| Error::input(format!("`{}` has an invalid name", e.path.display())))?;
            plan.add(e, format!("{top}/{}", parts.join("/")))?;
        }
    }
    Ok(plan)
}

impl Plan {
    fn add(&mut self, e: &Entry, name: String) -> Result<()> {
        if e.kind == Kind::Link {
            self.links += 1;
            return Ok(());
        }
        // The zip and 7z formats count this in 16 bits; deeper paths could not be extracted anyway.
        if name.len() > 32_000 {
            return Err(Error::new(ErrorCode::TooLarge, format!("path too long: `{}`", e.path.display())));
        }
        self.items.push(Item { path: e.path.clone(), name, is_dir: e.kind == Kind::Dir, size: e.size, modified: e.modified });
        Ok(())
    }
}

/// Top-level name for an input; two inputs called the same get `name (2).ext`.
fn unique(input: &Path, taken: &mut HashSet<String>) -> String {
    let name = Some(name_of(input)).filter(|n| !n.is_empty()).unwrap_or_else(|| "drive".into());
    let taken_name = |p: &Path| taken.contains(&path_key(p));
    let free = xnz_core::names::next_free(Path::new(&name), taken_name);
    taken.insert(path_key(&free));
    free.to_string_lossy().into_owned()
}

struct Feed<'a> {
    ctx: &'a Ctx<'a>,
    done: AtomicU64,
    total: u64,
}

/// Opens its file on first use (a solid 7z block lists thousands), reports progress, and insists on
/// delivering exactly the size announced in the archive's headers.
struct Source<'a> {
    feed: &'a Feed<'a>,
    path: &'a Path,
    file: Option<BufReader<File>>,
    left: u64,
}

impl<'a> Source<'a> {
    fn new(feed: &'a Feed<'a>, item: &'a Item) -> Self {
        Self { feed, path: &item.path, file: None, left: item.size }
    }
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.feed.ctx.check().map_err(io::Error::other)?;
        if self.left == 0 {
            self.file = None;
            return Ok(0);
        }
        let named = |e: io::Error| {
            let e = fsx::at(self.path, e);
            io::Error::other(e)
        };
        let file = match &mut self.file {
            Some(f) => f,
            None => self.file.insert(BufReader::with_capacity(1 << 18, fsx::open(self.path).map_err(named)?)),
        };
        let room = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = file.read(&mut buf[..room]).map_err(named)?;
        if n == 0 && room > 0 {
            return Err(io::Error::other(Error::input(format!("`{}` changed while it was being read", self.path.display()))));
        }
        self.left -= n as u64;
        let done = self.feed.done.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        self.feed.ctx.progress(done as f32 / self.feed.total as f32);
        Ok(n)
    }
}

/// Digs our own error out of the layers a packer put around it.
fn unwrap_io(e: io::Error) -> Error {
    if e.get_ref().is_some_and(|i| i.is::<Error>()) {
        return e.into_inner().and_then(|i| i.downcast::<Error>().ok()).map_or_else(|| Error::internal("i/o"), |e| *e);
    }
    e.into()
}

fn zip_error(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) => unwrap_io(e),
        e => Error::internal(e),
    }
}

/// Media and archives are already compressed; trying again only costs time.
fn is_dense(path: &Path) -> bool {
    const DENSE: &[&str] = &[
        "jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "jxl", "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "mp3",
        "m4a", "aac", "ogg", "opus", "flac", "wma", "zip", "7z", "rar", "gz", "tgz", "bz2", "xz", "zst", "docx", "xlsx", "pptx",
        "epub", "jar", "apk", "woff", "woff2", "age",
    ];
    DENSE.contains(&ext_of(path).as_str())
}

fn zip(feed: &Feed, items: &[Item], w: BufWriter<File>, level: Level, password: &str) -> Result<()> {
    let mut z = ZipWriter::new(w);
    for item in items {
        feed.ctx.check()?;
        let mut o = SimpleFileOptions::default().large_file(item.size >= u32::MAX.into()).into_full_options();
        if let Some(t) = item.modified {
            o = stamp(o, t)?;
        }
        if item.is_dir {
            z.add_directory(format!("{}/", item.name), o).map_err(zip_error)?;
            continue;
        }
        o = if item.size == 0 || (level != Level::Best && is_dense(&item.path)) {
            o.compression_method(CompressionMethod::Stored)
        } else {
            let n = match level {
                Level::Fast => 1,
                Level::Balanced => 6,
                Level::Best => 9,
            };
            o.compression_method(CompressionMethod::Deflated).compression_level(Some(n))
        };
        if !password.is_empty() {
            o = o.with_aes_encryption(AesMode::Aes256, password);
        }
        z.start_file(item.name.as_str(), o).map_err(zip_error)?;
        io::copy(&mut Source::new(feed, item), &mut z).map_err(unwrap_io)?;
    }
    z.finish().map_err(zip_error)?.flush()?;
    Ok(())
}

/// The classic zip date is local time in steps of two seconds, so the exact one goes along as well.
fn stamp<'a, 'b>(mut o: FullFileOptions<'a, 'b>, t: SystemTime) -> Result<FullFileOptions<'a, 'b>> {
    if let Some(z) = fsx::local(t) {
        let part = |n: i8| u8::try_from(n).unwrap_or(0);
        let year = u16::try_from(z.year()).unwrap_or(0);
        let dos = zip::DateTime::from_date_and_time(
            year,
            part(z.month()),
            part(z.day()),
            part(z.hour()),
            part(z.minute()),
            part(z.second()),
        );
        o = o.last_modified_time(dos.unwrap_or_default());
    }
    match t.duration_since(UNIX_EPOCH).ok().and_then(|d| u32::try_from(d.as_secs()).ok()) {
        // Read as signed by everyone else, so it stops at 2038.
        Some(secs) if secs <= i32::MAX as u32 => o.with_extended_timestamp(Some(secs), None, None).map_err(zip_error),
        _ => Ok(o),
    }
}

fn seven_error(e: sevenz_rust2::Error) -> Error {
    match e {
        sevenz_rust2::Error::Io(e, _) | sevenz_rust2::Error::FileOpen(e, _) => unwrap_io(e),
        e => Error::internal(e),
    }
}

fn seven(feed: &Feed, items: &[Item], w: BufWriter<File>, level: Level, password: &str) -> Result<()> {
    let threads = std::thread::available_parallelism().map_or(2, usize::from).clamp(1, 4) as u32;
    // Dictionary in MB for each preset; an encoder thread needs about eleven times that.
    let (preset, dictionary, threads) = match level {
        Level::Fast => (1, 1, threads),
        Level::Balanced => (5, 8, threads),
        Level::Best => (9, 64, 1),
    };
    let _room = feed.ctx.reserve(u64::from(threads) * dictionary * (12 << 20));
    let mut a = ArchiveWriter::new(w).map_err(seven_error)?;
    let lzma = if threads > 1 {
        Lzma2Options::from_level_mt(preset, threads, dictionary << 21)
    } else {
        Lzma2Options::from_level(preset)
    };
    let mut methods = vec![lzma.into()];
    if !password.is_empty() {
        methods.insert(0, AesEncoderOptions::new(Password::from(password)).into());
    }
    a.set_content_methods(methods);
    a.set_encrypt_header(true);

    let entry = |i: &Item| {
        let mut e = if i.is_dir { ArchiveEntry::new_directory(&i.name) } else { ArchiveEntry::new_file(&i.name) };
        if let Some(t) = i.modified.and_then(fsx::to_ntfs) {
            (e.last_modified_date, e.has_last_modified_date) = (NtTime::new(t), true);
        }
        e
    };
    // Similar files side by side compress better.
    let mut files: Vec<&Item> = items.iter().filter(|i| i.size > 0).collect();
    files.sort_by_cached_key(|i| ext_of(&i.path));
    let mut start = 0;
    while start < files.len() {
        let mut size = 0;
        let mut end = start;
        while end < files.len() && (end == start || size + files[end].size <= SOLID_BLOCK) {
            size += files[end].size;
            end += 1;
        }
        let block = &files[start..end];
        let sources = block.iter().map(|i| SourceReader::new(Source::new(feed, i))).collect();
        a.push_archive_entries(block.iter().map(|i| entry(i)).collect(), sources).map_err(seven_error)?;
        start = end;
    }
    for i in items.iter().filter(|i| i.is_dir || i.size == 0) {
        a.push_archive_entry::<&[u8]>(entry(i), None).map_err(seven_error)?;
    }
    a.finish()?.flush()?;
    Ok(())
}

fn compressed_tar(feed: &Feed, items: &[Item], w: BufWriter<File>, level: Level, format: &str) -> Result<()> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from).clamp(1, 4) as u32;
    let pick = |fast: u32, balanced: u32, best: u32| match level {
        Level::Fast => fast,
        Level::Balanced => balanced,
        Level::Best => best,
    };
    match format {
        "tar.gz" => {
            let gz = flate2::write::GzEncoder::new(w, flate2::Compression::new(pick(1, 6, 9)));
            tar(feed, items, gz)?.finish()?.flush()?;
        }
        "tar.zst" => {
            let _room = feed.ctx.reserve(u64::from(pick(64, 256, 1024)) << 20);
            let mut z = zstd::Encoder::new(w, pick(1, 6, 19) as i32)?;
            z.multithread(threads)?;
            z.include_checksum(true)?;
            tar(feed, items, z)?.finish()?.flush()?;
        }
        _ => {
            let preset = pick(1, 6, 9);
            let threads = if level == Level::Best { 1 } else { threads };
            let _room = feed.ctx.reserve((u64::from(threads) * u64::from(pick(10, 100, 700))) << 20);
            let stream = liblzma::stream::MtStreamBuilder::new()
                .threads(threads)
                .preset(preset)
                .check(liblzma::stream::Check::Crc64)
                .encoder()
                .map_err(Error::internal)?;
            tar(feed, items, liblzma::write::XzEncoder::new_stream(w, stream))?.finish()?.flush()?;
        }
    }
    Ok(())
}

fn tar<W: Write>(feed: &Feed, items: &[Item], w: W) -> Result<W> {
    let mut b = tar::Builder::new(w);
    for item in items {
        feed.ctx.check()?;
        let mut h = tar::Header::new_ustar();
        let secs = item.modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        h.set_mtime(secs);
        h.set_size(if item.is_dir { 0 } else { item.size });
        h.set_mode(if item.is_dir { 0o755 } else { 0o644 });
        h.set_entry_type(if item.is_dir { tar::EntryType::Directory } else { tar::EntryType::Regular });
        let name = if item.is_dir { format!("{}/", item.name) } else { item.name.clone() };
        if !name.is_ascii() || name.len() > 100 {
            pax_name(&mut b, &name, secs).map_err(unwrap_io)?;
        }
        // Programs that ignore the record above still get a recognizable name.
        let short: String = name.chars().map(|c| if c.is_ascii() { c } else { '_' }).take(100).collect();
        h.set_path(if item.is_dir { &short } else { short.trim_end_matches('/') }).map_err(unwrap_io)?;
        h.set_cksum();
        if item.is_dir {
            b.append(&h, io::empty()).map_err(unwrap_io)?;
        } else {
            b.append(&h, Source::new(feed, item)).map_err(unwrap_io)?;
        }
    }
    b.into_inner().map_err(unwrap_io)
}

/// Announces the real name of the next entry. Only this record is defined to be UTF-8: names in
/// plain headers, long ones included, are read by Windows in the system's old code page.
fn pax_name<W: Write>(b: &mut tar::Builder<W>, name: &str, mtime: u64) -> io::Result<()> {
    let rest = format!(" path={name}\n");
    // The record starts with its own length, whose digits count as well.
    let mut len = rest.len();
    while len != rest.len() + len.to_string().len() {
        len = rest.len() + len.to_string().len();
    }
    let record = format!("{len}{rest}");
    let mut h = tar::Header::new_ustar();
    h.set_entry_type(tar::EntryType::XHeader);
    h.set_path("PaxHeaders/name")?;
    h.set_mode(0o644);
    h.set_mtime(mtime);
    h.set_size(record.len() as u64);
    h.set_cksum();
    b.append(&h, record.as_bytes())
}
