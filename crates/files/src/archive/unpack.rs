//! Where extracted data meets the disk. Whatever an archive claims, nothing leaves the destination
//! folder, nothing overwrites anything, and nothing grows without limit.

use crate::fsx;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use xnz_core::names::{next_free, path_key, sanitize};
use xnz_core::{Ctx, Error, ErrorCode, Result};

/// Protection against archives made to fill the disk.
#[derive(Clone, Copy)]
pub struct Limits {
    pub total: u64,
    pub entries: usize,
    /// Output allowed per byte of archive, enforced once the output passes `ratio_from`.
    pub ratio: u64,
    pub ratio_from: u64,
}

pub const LIMITS: Limits = Limits { total: 2 << 40, entries: 1_000_000, ratio: 500, ratio_from: 1 << 30 };

const MAX_DEPTH: usize = 128;

/// What went wrong while copying one file out: the archive's side or ours.
pub enum CopyError {
    Read(std::io::Error),
    Other(Error),
}

pub struct Unpacker<'a> {
    pub ctx: &'a Ctx<'a>,
    pub root: PathBuf,
    limits: Limits,
    archive_size: u64,
    written: u64,
    entries: usize,
    /// Folders by their path in the archive, since names may have been changed on the way to the disk.
    dirs: HashMap<String, PathBuf>,
    /// Files by their path in the archive, for hard links.
    files: HashMap<String, PathBuf>,
    dates: Vec<(PathBuf, SystemTime)>,
    pub links: usize,
    pub renamed: usize,
}

impl<'a> Unpacker<'a> {
    pub fn new(ctx: &'a Ctx<'a>, root: PathBuf, archive_size: u64, limits: Limits) -> Self {
        Self {
            ctx,
            root,
            limits,
            archive_size: archive_size.max(1),
            written: 0,
            entries: 0,
            dirs: HashMap::new(),
            files: HashMap::new(),
            dates: vec![],
            links: 0,
            renamed: 0,
        }
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Lets formats that announce sizes fail before writing gigabytes.
    pub fn announce(&self, entries: usize, bytes: u64) -> Result<()> {
        self.fits(entries, bytes)
    }

    fn fits(&self, entries: usize, bytes: u64) -> Result<()> {
        let l = self.limits;
        let too = |why: String| Err(Error::new(ErrorCode::TooLarge, why));
        if entries > l.entries {
            too(format!("more than {} entries", l.entries))
        } else if bytes > l.total {
            too(format!("would extract more than {} GB", l.total >> 30))
        } else if bytes > l.ratio_from && bytes / self.archive_size > l.ratio {
            too("expands so much that it looks like a decompression bomb".into())
        } else {
            Ok(())
        }
    }

    fn count(&mut self) -> Result<()> {
        self.ctx.check()?;
        self.entries += 1;
        self.fits(self.entries, self.written)
    }

    pub fn dir(&mut self, name: &str, modified: Option<SystemTime>) -> Result<()> {
        self.count()?;
        let parts = split(name)?;
        let path = self.folder(&parts)?;
        if let Some(t) = modified.filter(|_| !parts.is_empty()) {
            self.dates.push((path, t));
        }
        Ok(())
    }

    /// Creates the folder for these path parts, reusing what is there.
    fn folder(&mut self, parts: &[&str]) -> Result<PathBuf> {
        let mut key = String::new();
        let mut at = self.root.clone();
        for part in parts {
            key.push('/');
            key.push_str(&path_key(Path::new(part)));
            if let Some(known) = self.dirs.get(&key) {
                at = known.clone();
                continue;
            }
            let wanted = at.join(self.clean(part));
            let is_dir = |p: &Path| fsx::lstat(p).is_ok_and(|m| m.is_dir());
            let path = if is_dir(&wanted) { wanted } else { self.free(&wanted) };
            if !is_dir(&path) {
                std::fs::create_dir(fsx::exact(&path)).map_err(|e| fsx::at(&path, e))?;
            }
            self.dirs.insert(key.clone(), path.clone());
            at = path;
        }
        Ok(at)
    }

    fn clean(&mut self, part: &str) -> String {
        let safe = sanitize(part);
        self.renamed += usize::from(safe != part);
        safe
    }

    fn free(&mut self, wanted: &Path) -> PathBuf {
        let path = next_free(wanted, fsx::occupied);
        self.renamed += usize::from(path != *wanted);
        path
    }

    pub fn file(&mut self, name: &str, data: &mut dyn Read, modified: Option<SystemTime>) -> Result<(), CopyError> {
        let result = self.create(name).map_err(CopyError::Other)?;
        let (path, file) = result;
        let mut w = BufWriter::with_capacity(1 << 18, file);
        let mut buf = vec![0; 1 << 17];
        loop {
            let n = match data.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(CopyError::Read(e)),
            };
            self.written += n as u64;
            self.ctx.check().and_then(|()| self.fits(self.entries, self.written)).map_err(CopyError::Other)?;
            w.write_all(&buf[..n]).map_err(|e| CopyError::Other(fsx::at(&path, e)))?;
        }
        w.flush().map_err(|e| CopyError::Other(fsx::at(&path, e)))?;
        drop(w);
        if let Some(t) = modified {
            // A date the file system cannot hold is no reason to lose the file.
            let _ = fsx::set_times(&path, Some(t), None);
        }
        Ok(())
    }

    fn create(&mut self, name: &str) -> Result<(PathBuf, File)> {
        self.count()?;
        let parts = split(name)?;
        let Some((last, folders)) = parts.split_last() else {
            return Err(Error::corrupt("an entry without a name"));
        };
        let dir = self.folder(folders)?;
        let wanted = dir.join(self.clean(last));
        let path = self.free(&wanted);
        // `create_new` is the last line of defense: no existing file or link can be written through.
        let f = OpenOptions::new().write(true).create_new(true).open(fsx::exact(&path)).map_err(|e| fsx::at(&path, e))?;
        self.files.insert(parts.join("/"), path.clone());
        Ok((path, f))
    }

    /// A hard link becomes a copy of the file it names, if that one was already extracted.
    pub fn hard_link(&mut self, name: &str, target: &str, modified: Option<SystemTime>) -> Result<(), CopyError> {
        let key = split(target).map_err(CopyError::Other)?.join("/");
        let Some(source) = self.files.get(&key).cloned() else {
            self.links += 1;
            return Ok(());
        };
        let mut f = fsx::open_named(&source).map_err(CopyError::Other)?;
        self.file(name, &mut f, modified)
    }

    /// Applies folder dates, which adding files would have changed, and drops a pointless outer folder:
    /// `photos.zip` holding only `photos/` should not end up as `photos/photos/`.
    pub fn finish(self) -> Result<PathBuf> {
        for (dir, t) in self.dates.iter().rev() {
            let _ = fsx::set_times(dir, Some(*t), None);
        }
        let entries: Vec<_> = std::fs::read_dir(fsx::exact(&self.root))?.take(2).collect::<Result<_, _>>()?;
        if let [only] = &entries[..] {
            let inner = self.root.join(only.file_name());
            let same = path_key(Path::new(&only.file_name())) == path_key(Path::new(&fsx::name_of(&self.root)));
            if same && only.file_type()?.is_dir() {
                let aside = next_free(&self.root.with_file_name(".unnested"), fsx::occupied);
                fsx::move_new(&inner, &aside)?;
                std::fs::remove_dir(fsx::exact(&self.root))?;
                fsx::move_new(&aside, &self.root)?;
            }
        }
        Ok(self.root)
    }
}

/// Splits an archive path in parts. Leading slashes are dropped, the way every unpacker does, but a
/// path that climbs out of the archive has no honest explanation.
fn split(name: &str) -> Result<Vec<&str>> {
    let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    // Windows ignores trailing dots and spaces, so `.. ` is `..` as well.
    if parts.iter().any(|p| p.trim_end_matches(['.', ' ']).is_empty() && p.starts_with("..")) {
        return Err(Error::corrupt(format!("unsafe path in the archive: `{name}`")));
    }
    if parts.len() > MAX_DEPTH {
        return Err(Error::new(ErrorCode::TooLarge, "folders nested too deeply"));
    }
    Ok(parts)
}
