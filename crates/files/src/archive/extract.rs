//! Reads zip, 7z, tar and single compressed files. The format comes from the content, not the name.

use super::unpack::{CopyError, LIMITS, Limits, Unpacker};
use crate::fsx::{self, from_ntfs, from_unix};
use crate::legacy::{NameEncoding, to_cp850};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;
use xnz_core::{Ctx, Error, ErrorCode, Note, Outcome, Params, Result};
use zip::ExtraField;
use zip::result::ZipError;
use zip::{ZipArchive, ZipReadOptions};

/// Dictionaries larger than this are refused rather than allocated.
const MEMORY: u64 = 1 << 30;

pub fn run(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    extract(ctx, input, p.str("password"), LIMITS)
}

pub fn extract(ctx: &Ctx, input: &Path, password: &str, limits: Limits) -> Result<Outcome> {
    let mut f = fsx::open_named(input)?;
    let size = f.metadata()?.len();
    let mut head = vec![];
    (&mut f).take(512).read_to_end(&mut head)?;
    f.seek(SeekFrom::Start(0))?;
    let starts = |m: &[u8]| head.starts_with(m);
    let source = Counted { inner: f, read: Arc::new(AtomicU64::new(0)) };

    // Self-extracting and prefixed zips do not start with the signature, but the end record is there.
    let zip_like =
        starts(b"PK\x03\x04") || starts(b"PK\x05\x06") || starts(b"PK\x07\x08") || xnz_core::kind::ext_of(input) == "zip";
    if zip_like {
        let mut u = open(ctx, size, limits)?;
        zip(&mut u, source, password)?;
        return done(u);
    }
    if starts(b"7z\xbc\xaf\x27\x1c") {
        let mut u = open(ctx, size, limits)?;
        seven(&mut u, source, password)?;
        return done(u);
    }
    if starts(b"Rar!") {
        return Err(Error::unsupported("RAR archives cannot be opened: the format is proprietary"));
    }
    if is_tar(&head) || (xnz_core::kind::ext_of(input) == "tar" && head.len() == 512 && head.iter().all(|b| *b == 0)) {
        let mut u = open(ctx, size, limits)?;
        tar(&mut u, &mut progress(ctx, source, size))?;
        return done(u);
    }
    let r = BufReader::with_capacity(1 << 18, progress(ctx, source, size));
    let mut r: Box<dyn Read> = if starts(b"\x1f\x8b") {
        Box::new(flate2::bufread::MultiGzDecoder::new(r))
    } else if starts(b"\xfd7zXZ\0") {
        let stream =
            liblzma::stream::Stream::new_stream_decoder(MEMORY, liblzma::stream::CONCATENATED).map_err(Error::internal)?;
        Box::new(liblzma::bufread::XzDecoder::new_stream(r, stream))
    } else if starts(b"\x28\xb5\x2f\xfd") || head.get(1..4) == Some(b"\x2a\x4d\x18") {
        let mut z = zstd::Decoder::with_buffer(r)?;
        z.window_log_max(29)?;
        Box::new(z)
    } else if starts(b"BZh") {
        Box::new(bzip2::bufread::MultiBzDecoder::new(r))
    } else {
        return Err(Error::unsupported("not an archive this app can open"));
    };

    // A compressed file may or may not have a tar inside; its first block tells.
    let mut first = vec![];
    (&mut r).take(512).read_to_end(&mut first).map_err(data_error)?;
    // Two empty blocks are an empty tar, but also what a compressed disk image starts with.
    let named_tar = matches!(xnz_core::kind::ext_of(input).as_str(), "tgz" | "txz" | "tbz2" | "tbz" | "tzst")
        || input.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().ends_with(".tar"));
    let tarred = is_tar(&first) || (named_tar && first.iter().all(|b| *b == 0));
    let mut r = io::Cursor::new(first).chain(r);
    if tarred {
        let mut u = open(ctx, size, limits)?;
        tar(&mut u, &mut r)?;
        return done(u);
    }
    // `notes.txt.gz` arrives here as `notes.txt`; no folder needed for one file.
    let mut u = Unpacker::new(ctx, ctx.output_dir(".unpacking")?, size, limits);
    u.file(ctx.name(), &mut r, None).map_err(|e| flat(e, data_error))?;
    let from = u.root.join(xnz_core::names::sanitize(ctx.name()));
    let to = ctx.output_named(ctx.name());
    fsx::move_new(&from, &to)?;
    std::fs::remove_dir(&u.root)?;
    if let Some(t) = fsx::lstat(input).ok().and_then(|m| m.modified().ok()) {
        let _ = fsx::set_times(&to, Some(t), None);
    }
    Ok(Outcome::file(to))
}

fn open<'a>(ctx: &'a Ctx<'a>, size: u64, limits: Limits) -> Result<Unpacker<'a>> {
    Ok(Unpacker::new(ctx, ctx.output_dir("")?, size, limits))
}

fn done(u: Unpacker) -> Result<Outcome> {
    let (files, links, renamed) = (u.file_count(), u.links, u.renamed);
    let note = if links > 0 {
        Note::new("extracted_without_links").arg("files", files).arg("links", links)
    } else if renamed > 0 {
        Note::new("extracted_renamed").arg("files", files).arg("renamed", renamed)
    } else {
        Note::new("extracted").arg("files", files)
    };
    Ok(Outcome::file(u.finish()?).with_note(note))
}

/// Counts what is read from the archive file, which is the only honest measure of progress.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}
impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}
impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

struct Progress<'a, R> {
    ctx: &'a Ctx<'a>,
    source: Counted<R>,
    size: u64,
}
impl<R: Read> Read for Progress<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read(buf)?;
        self.ctx.progress(self.source.read.load(Ordering::Relaxed) as f32 / self.size.max(1) as f32);
        Ok(n)
    }
}
fn progress<'a, R>(ctx: &'a Ctx<'a>, source: Counted<R>, size: u64) -> Progress<'a, R> {
    Progress { ctx, source, size }
}

/// Failures while decoding are about the archive, except the few that are about the machine.
fn data_error(e: io::Error) -> Error {
    let text = e.to_string();
    match Error::from(e) {
        e if matches!(e.code, ErrorCode::PermissionDenied | ErrorCode::DiskFull | ErrorCode::NotFound) => e,
        _ if text.contains("memory") || text.contains("Frame requires too much") => {
            Error::new(ErrorCode::TooLarge, format!("needs more memory than allowed: {text}"))
        }
        _ => Error::corrupt(text),
    }
}

fn flat(e: CopyError, read: impl FnOnce(io::Error) -> Error) -> Error {
    match e {
        CopyError::Read(e) => read(e),
        CopyError::Other(e) => e,
    }
}

fn wrong_password(detail: &str) -> Error {
    Error::new(ErrorCode::WrongPassword, detail)
}
fn password_required() -> Error {
    Error::new(ErrorCode::PasswordRequired, "this archive has a password")
}

fn zip_error(e: ZipError) -> Error {
    match e {
        ZipError::Io(e) => data_error(e),
        ZipError::InvalidPassword => wrong_password("wrong password"),
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => password_required(),
        ZipError::UnsupportedArchive(why) => Error::unsupported(why),
        ZipError::CompressionMethodNotSupported(n) => Error::unsupported(format!("compression method {n}")),
        e => Error::corrupt(e),
    }
}

fn zip(u: &mut Unpacker, source: Counted<File>, password: &str) -> Result<()> {
    let read = source.read.clone();
    let total = source.inner.metadata()?.len().max(1);
    let mut a = ZipArchive::new(BufReader::new(source)).map_err(zip_error)?;
    let mut announced = 0u64;
    let mut old_names: Vec<Vec<u8>> = vec![];
    for i in 0..a.len() {
        let e = a.by_index_data(i).map_err(zip_error)?;
        announced = announced.saturating_add(e.size());
        if e.encrypted() && password.is_empty() {
            return Err(password_required());
        }
        if std::str::from_utf8(e.name_raw()).is_err() {
            old_names.push(e.name_raw().to_vec());
        }
    }
    u.announce(a.len(), announced)?;
    let names = NameEncoding::detect(&old_names.iter().map(Vec::as_slice).collect::<Vec<_>>());

    let passwords = spellings(password);
    // Index of the spelling that opened the first encrypted entry.
    let mut proven: Option<usize> = None;
    for i in 0..a.len() {
        let e = a.by_index_data(i).map_err(zip_error)?;
        let name = names.decode(e.name_raw());
        let (is_dir, is_link, encrypted) = (e.is_dir(), e.is_symlink(), e.encrypted());
        let dos = e.last_modified();
        if is_link {
            u.links += 1;
            continue;
        }
        if is_dir {
            let exact = a.by_index_raw(i).ok().and_then(|e| exact_date(&e));
            u.dir(&name, exact.or_else(|| dos.and_then(local_date)))?;
            continue;
        }
        let mut key = proven.unwrap_or(0);
        if encrypted && proven.is_none() {
            // The check byte is only a hint, so the choice is confirmed by reading the entry below.
            let opens = |a: &mut ZipArchive<_>, k: &Vec<u8>| {
                !matches!(a.by_index_with_options(i, ZipReadOptions::new().password(Some(k))), Err(ZipError::InvalidPassword))
            };
            key = passwords.iter().position(|k| opens(&mut a, k)).ok_or_else(|| wrong_password("wrong password"))?;
        }
        let options = ZipReadOptions::new().password(passwords.get(key).filter(|_| encrypted).map(Vec::as_slice));
        let mut entry = a.by_index_with_options(i, options).map_err(zip_error)?;
        let modified = exact_date(&entry).or_else(|| dos.and_then(local_date));
        u.file(&name, &mut entry, modified).map_err(|e| {
            flat(e, |e| match data_error(e) {
                e if encrypted && proven.is_none() && e.code == ErrorCode::Corrupt => {
                    wrong_password("wrong password, or damaged data")
                }
                e => e,
            })
        })?;
        if encrypted {
            proven = Some(key);
        }
        u.ctx.progress(read.load(Ordering::Relaxed) as f32 / total as f32);
    }
    Ok(())
}

/// The date from the optional fields, which unlike the classic one knows about time zones.
fn exact_date<R: Read>(entry: &zip::read::ZipFile<R>) -> Option<SystemTime> {
    entry.extra_data_fields().find_map(|f| match f {
        ExtraField::Ntfs(n) => from_ntfs(n.mtime()),
        ExtraField::ExtendedTimestamp(t) => t.mod_time().and_then(|s| from_unix(i64::from(s as i32))),
        _ => None,
    })
}

/// Zip never said how passwords turn into bytes. Old programs used the system's code page.
fn spellings(password: &str) -> Vec<Vec<u8>> {
    let mut v = vec![password.as_bytes().to_vec()];
    if !password.is_ascii() {
        let (windows, _, lossy) = encoding_rs::WINDOWS_1252.encode(password);
        v.extend((!lossy).then(|| windows.into_owned()));
        v.extend(to_cp850(password));
    }
    v
}

fn local_date(d: zip::DateTime) -> Option<SystemTime> {
    let small = |n: u8| i8::try_from(n).ok();
    let (y, h, min, s) = (i16::try_from(d.year()).ok()?, small(d.hour())?, small(d.minute())?, small(d.second())?);
    let dt = jiff::civil::DateTime::new(y, small(d.month())?, small(d.day())?, h, min, s, 0).ok()?;
    SystemTime::try_from(dt.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?).ok()
}

fn seven(u: &mut Unpacker, source: Counted<File>, password: &str) -> Result<()> {
    use sevenz_rust2::{ArchiveReader, Error as E, Password};
    let read = source.read.clone();
    let total = source.inner.metadata()?.len().max(1);
    let has_password = !password.is_empty();
    let secret = if has_password { Password::from(password) } else { Password::empty() };
    let typed = |e: E, encrypted: bool, proven: bool| {
        let detail = e.to_string();
        match e {
            E::PasswordRequired => password_required(),
            E::MaybeBadPassword(_) if !has_password => password_required(),
            E::MaybeBadPassword(_) => wrong_password("wrong password, or damaged data"),
            _ if encrypted && !has_password => password_required(),
            _ if encrypted && !proven => wrong_password("wrong password, or damaged data"),
            E::MaxMemLimited { .. } => Error::new(ErrorCode::TooLarge, "needs more memory than allowed"),
            E::EntryLimitExceeded { .. } | E::TotalSizeLimitExceeded { .. } => Error::new(ErrorCode::TooLarge, detail),
            E::Unsupported(_) | E::UnsupportedCompressionMethod(_) | E::UnsupportedVersion { .. } | E::ExternalUnsupported => {
                Error::unsupported(detail)
            }
            E::Io(e, _) | E::FileOpen(e, _) => data_error(e),
            _ => Error::corrupt(detail),
        }
    };
    // With a password the header itself may be what fails to decode.
    let mut a = ArchiveReader::new_with_memory_limit(source, secret, (MEMORY >> 10) as usize).map_err(|e| {
        let damaged = matches!(e, E::ChecksumVerificationFailed | E::NextHeaderCrcMismatch | E::Io(..) | E::Other(_));
        typed(e, has_password && damaged, false)
    })?;
    let files = &a.archive().files;
    let encrypted = (0..files.len()).any(|i| a.archive().is_file_encrypted(i));
    if encrypted && !has_password {
        return Err(password_required());
    }
    u.announce(files.len(), files.iter().fold(0u64, |n, f| n.saturating_add(f.size())))?;

    let mut stopped: Option<Error> = None;
    let mut proven = false;
    let result = a.for_each_entries(|e, data| {
        let mut step = || -> Result<()> {
            let modified = from_ntfs(u64::from(e.last_modified_date())).filter(|_| e.has_last_modified_date);
            if e.is_anti_item() {
                return Ok(());
            }
            if is_link(e.windows_attributes()) {
                u.links += 1;
                return Ok(());
            }
            if e.is_directory() {
                return u.dir(e.name(), modified);
            }
            u.file(e.name(), data, modified).map_err(|err| {
                flat(err, |err| match data_error(err) {
                    e if encrypted && !proven && e.code == ErrorCode::Corrupt => {
                        wrong_password("wrong password, or damaged data")
                    }
                    e => e,
                })
            })?;
            u.ctx.progress(read.load(Ordering::Relaxed) as f32 / total as f32);
            Ok(())
        };
        match step() {
            Ok(()) => {
                proven |= e.has_stream();
                Ok(true)
            }
            Err(e) => {
                stopped = Some(e);
                Err(E::Other("stopped".into()))
            }
        }
    });
    match (stopped, result) {
        (Some(e), _) => Err(e),
        (None, Err(e)) => Err(typed(e, encrypted, proven)),
        (None, Ok(())) => Ok(()),
    }
}

/// Unix mode in the high half (flagged by 0x8000) saying "symbolic link", or a Windows reparse point.
fn is_link(attributes: u32) -> bool {
    (attributes & 0x8000 != 0 && (attributes >> 16) & 0xf000 == 0xa000) || attributes & 0x400 != 0
}

/// Every tar header carries a checksum of itself.
fn is_tar(block: &[u8]) -> bool {
    if block.len() < 512 {
        return false;
    }
    let sum: u32 = block[..512].iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u32::from(*b) }).sum();
    let field = std::str::from_utf8(&block[148..156]).unwrap_or("");
    let stored = u32::from_str_radix(field.trim_matches(['\0', ' ']), 8);
    stored == Ok(sum)
}

fn tar(u: &mut Unpacker, r: &mut dyn Read) -> Result<()> {
    let mut a = tar::Archive::new(r);
    let raw = |b: &[u8]| NameEncoding::detect(&[b]).decode(b);
    for e in a.entries().map_err(data_error)? {
        let mut e = e.map_err(data_error)?;
        let name = raw(&e.path_bytes());
        let modified = e.header().mtime().ok().and_then(|s| i64::try_from(s).ok()).and_then(from_unix);
        use tar::EntryType as T;
        match e.header().entry_type() {
            T::Directory => u.dir(&name, modified)?,
            T::Regular | T::Continuous | T::GNUSparse => u.file(&name, &mut e, modified).map_err(|e| flat(e, data_error))?,
            T::Link => {
                let target = e.link_name_bytes().map(|b| raw(&b)).unwrap_or_default();
                u.hard_link(&name, &target, modified).map_err(|e| flat(e, data_error))?;
            }
            // Symbolic links could point anywhere; devices and pipes mean nothing here.
            _ => u.links += 1,
        }
    }
    Ok(())
}
