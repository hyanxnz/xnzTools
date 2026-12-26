//! Filesystem access that is exact about names: paths with trailing dots or beyond 260 characters
//! are valid on NTFS but silently mean something else through the ordinary Win32 rules.

use std::fs::{File, FileTimes, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use xnz_core::{Error, Result};

pub const READONLY: u32 = 0x1;
pub const HIDDEN: u32 = 0x2;
pub const SYSTEM: u32 = 0x4;
/// OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS: the content lives in the cloud and reading it downloads it.
const CLOUD_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// Symbolic link or junction. Never followed.
    Link,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub attrs: u32,
}

impl Entry {
    pub fn new(path: PathBuf, m: &Metadata) -> Self {
        let t = m.file_type();
        let kind = if t.is_symlink() {
            Kind::Link
        } else if t.is_dir() {
            Kind::Dir
        } else {
            Kind::File
        };
        let size = if kind == Kind::File { m.len() } else { 0 };
        Self { path, kind, size, modified: m.modified().ok(), created: m.created().ok(), attrs: attributes(m) }
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        Ok(Self::new(path.into(), &lstat(path)?))
    }
    pub fn name(&self) -> String {
        name_of(&self.path)
    }
    pub fn hidden(&self) -> bool {
        self.attrs & (HIDDEN | SYSTEM) != 0 || self.name().starts_with('.')
    }
    pub fn cloud_only(&self) -> bool {
        self.attrs & CLOUD_ONLY != 0
    }
}

pub fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(windows)]
pub fn attributes(m: &Metadata) -> u32 {
    std::os::windows::fs::MetadataExt::file_attributes(m)
}
#[cfg(not(windows))]
pub fn attributes(m: &Metadata) -> u32 {
    if m.permissions().readonly() { READONLY } else { 0 }
}

/// The `\\?\` form of an absolute path, which Windows takes literally.
#[cfg(windows)]
pub fn exact(p: &Path) -> PathBuf {
    use std::path::{Component, Prefix};
    let plain = |p: &Path| p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    let abs = if p.is_absolute() && !plain(p) { p.to_path_buf() } else { std::path::absolute(p).unwrap_or_else(|_| p.into()) };
    let mut parts = abs.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return abs };
    let mut out = match prefix.kind() {
        Prefix::Disk(d) => format!(r"\\?\{}:\", d as char).into(),
        Prefix::UNC(host, share) => {
            let mut s = std::ffi::OsString::from(r"\\?\UNC\");
            s.push(host);
            s.push(r"\");
            s.push(share);
            s.push(r"\");
            PathBuf::from(s)
        }
        _ => return abs,
    };
    out.extend(parts.filter(|c| matches!(c, Component::Normal(_))));
    out
}
#[cfg(not(windows))]
pub fn exact(p: &Path) -> PathBuf {
    p.into()
}

/// Metadata of the entry itself, not of what a link points to.
pub fn lstat(p: &Path) -> io::Result<Metadata> {
    std::fs::symlink_metadata(exact(p))
}

/// `true` unless the system says for sure that nothing is there.
pub fn occupied(p: &Path) -> bool {
    !matches!(lstat(p), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

pub fn open(p: &Path) -> io::Result<File> {
    File::open(exact(p))
}

/// Opens a file for reading and names it when that fails.
pub fn open_named(p: &Path) -> Result<File> {
    open(p).map_err(|e| at(p, e))
}

/// Adds the path to an I/O error.
pub fn at(p: &Path, e: io::Error) -> Error {
    let mut err = Error::from(e);
    err.detail = format!("{}: {}", p.display(), err.detail);
    err
}

/// Moves a file or folder, failing if anything already has the new name. `std::fs::rename` would
/// silently replace it.
#[cfg(windows)]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::PCWSTR;
    let wide = |p: &Path| exact(p).as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (a, b) = (wide(from), wide(to));
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(|e| {
        let code = e.code().0 as u32;
        if code >> 16 == 0x8007 { io::Error::from_raw_os_error((code & 0xffff) as i32) } else { io::Error::other(e.to_string()) }
    })
}
#[cfg(not(windows))]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let same_file = || matches!((lstat(from), lstat(to)), (Ok(_), Ok(_)) if xnz_core::names::same_path(from, to));
    if occupied(to) && !same_file() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    std::fs::rename(from, to)
}

/// What identifies a file regardless of its name: volume and index. Hard links share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileId(pub u64, pub u64);

#[cfg(windows)]
pub fn file_id(f: &File) -> Option<(FileId, u32)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for as long as `f` lives and `info` is a writable struct of the right type.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info) }.ok()?;
    let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Some((FileId(info.dwVolumeSerialNumber.into(), index), info.nNumberOfLinks))
}
#[cfg(not(windows))]
pub fn file_id(f: &File) -> Option<(FileId, u32)> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata().ok()?;
    Some((FileId(m.dev(), m.ino()), m.nlink() as u32))
}

/// Identity of a file, folder or link by path, without reading its content.
pub fn id_of(p: &Path) -> Option<FileId> {
    let mut o = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // BACKUP_SEMANTICS opens folders, OPEN_REPARSE_POINT opens a link instead of its target.
        o.access_mode(0).custom_flags(0x0200_0000 | 0x0020_0000);
    }
    #[cfg(not(windows))]
    o.read(true);
    file_id(&o.open(exact(p)).ok()?).map(|(id, _)| id)
}

/// Whether another program holds the file open in a way that would get in our way.
pub fn in_use(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let r = OpenOptions::new().read(true).share_mode(0).open(exact(p));
        matches!(r, Err(e) if matches!(e.raw_os_error(), Some(32 | 33)))
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        false
    }
}

/// Sets dates on a file or folder, read-only ones included. `created` is ignored where the system has no such thing.
pub fn set_times(p: &Path, modified: Option<SystemTime>, created: Option<SystemTime>) -> io::Result<()> {
    let mut times = FileTimes::new();
    if let Some(t) = modified {
        times = times.set_modified(t);
    }
    #[cfg(windows)]
    if let Some(t) = created {
        times = std::os::windows::fs::FileTimesExt::set_created(times, t);
    }
    #[cfg(not(windows))]
    let _ = created;
    let mut o = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES is all it takes; BACKUP_SEMANTICS lets folders be opened.
        o.access_mode(0x100).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    o.read(true);
    o.open(exact(p))?.set_times(times)
}

/// Milliseconds since 1970, the way JavaScript wants them.
pub fn millis(t: Option<SystemTime>) -> Option<i64> {
    let t = t?;
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).ok(),
        Err(e) => i64::try_from(e.duration().as_millis()).ok().map(|n| -n),
    }
}

/// Seconds since 1970, or `None` when the clock says something a date cannot hold.
pub fn from_unix(secs: i64) -> Option<SystemTime> {
    let d = std::time::Duration::from_secs(secs.unsigned_abs());
    if secs >= 0 { UNIX_EPOCH.checked_add(d) } else { UNIX_EPOCH.checked_sub(d) }
}

/// From 100 ns ticks since 1601, the way NTFS, 7z and zip's NTFS field store dates.
pub fn from_ntfs(ticks: u64) -> Option<SystemTime> {
    const EPOCH_1970: u64 = 116_444_736_000_000_000;
    if ticks == 0 || ticks >= 1 << 63 {
        return None;
    }
    let span = |t: u64| std::time::Duration::new(t / 10_000_000, (t % 10_000_000) as u32 * 100);
    if ticks >= EPOCH_1970 {
        UNIX_EPOCH.checked_add(span(ticks - EPOCH_1970))
    } else {
        UNIX_EPOCH.checked_sub(span(EPOCH_1970 - ticks))
    }
}

pub fn to_ntfs(t: SystemTime) -> Option<u64> {
    let base = UNIX_EPOCH.checked_sub(std::time::Duration::from_secs(11_644_473_600))?;
    u64::try_from(t.duration_since(base).ok()?.as_nanos() / 100).ok()
}

/// Local calendar time.
pub fn local(t: SystemTime) -> Option<jiff::ZonedDateTime> {
    let ts = jiff::Timestamp::try_from(t).ok()?;
    Some(ts.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_new_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.txt"), d.path().join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert_eq!(move_new(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
        move_new(&a, &d.path().join("A.TXT")).unwrap();
        let names: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(names.iter().any(|n| n == "A.TXT"), "{names:?}");
    }

    #[cfg(windows)]
    #[test]
    fn exact_paths() {
        let e = |s: &str| exact(Path::new(s)).to_string_lossy().into_owned();
        assert_eq!(e(r"C:\a\b. "), r"\\?\C:\a\b. ");
        assert_eq!(e("C:/a/b"), r"\\?\C:\a\b");
        assert_eq!(e(r"C:\a\..\b"), r"\\?\C:\b");
        assert_eq!(e(r"\\srv\share\x"), r"\\?\UNC\srv\share\x");
        assert_eq!(e(r"\\?\C:\a"), r"\\?\C:\a");
        assert_eq!(e(r"C:\"), r"\\?\C:\");
    }

    #[test]
    fn ntfs_dates_round_trip() {
        for secs in [-11_000_000_000, -1, 0, 1_700_000_000] {
            let t = from_unix(secs).unwrap();
            assert_eq!(from_ntfs(to_ntfs(t).unwrap()), Some(t));
        }
        assert_eq!(from_ntfs(u64::MAX), None);
    }
}
