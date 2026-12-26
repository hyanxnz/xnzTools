//! Finds files with identical content: same size, then same ends, then same full hash.

use crate::fsx::{self, Entry, FileId, Kind};
use crate::hashing::{Algorithm, hash_one};
use crate::walk::{Patterns, Skipped, Ticker, Walk, io_pool, roots, text};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use xnz_core::names::path_key;
use xnz_core::{CallCtx, CancelToken, Error, Result};

/// Read from each end before committing to a full read.
const PROBE: u64 = 16 * 1024;
const MAX_GROUPS: usize = 10_000;
const MAX_SKIPPED: usize = 1_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    paths: Vec<PathBuf>,
    #[serde(default)]
    min_size: u64,
    #[serde(default)]
    include_patterns: Vec<String>,
    #[serde(default)]
    exclude_patterns: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Copy {
    path: String,
    modified: Option<i64>,
}

#[derive(Debug, Serialize)]
struct Group {
    size: u64,
    hash: String,
    files: Vec<Copy>,
}

/// A candidate after its ends were read.
struct Probed {
    entry: Entry,
    id: Option<FileId>,
    ends: blake3::Hash,
    /// Set when the ends were the whole file.
    whole: bool,
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let include = Patterns::parse(&a.include_patterns, "include_patterns")?;
    let exclude = Patterns::parse(&a.exclude_patterns, "exclude_patterns")?;
    let ticker = Ticker::new(&*ctx.progress);
    let min = a.min_size.max(1);

    let mut skipped: Vec<Skipped> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let mut by_size: HashMap<u64, Vec<Entry>> = HashMap::new();
    let mut scanned = 0usize;
    for root in roots(&a.paths)? {
        let entries = match Entry::read(&root).map_err(|e| fsx::at(&root, e))? {
            e if e.kind == Kind::File => vec![e],
            _ => {
                let mut walk = Walk::new(&ctx.cancel);
                let base = scanned;
                let tick = |n: usize| ticker.tick(|| json!({ "phase": "scan", "files": base + n }));
                walk.tick = &tick;
                let enter = |e: &Entry| !exclude.matches(&e.path, &root);
                walk.enter = &enter;
                let found = walk.run(&root)?;
                skipped.extend(found.skipped);
                found.entries
            }
        };
        for e in entries.into_iter().filter(|e| e.kind == Kind::File) {
            scanned += 1;
            let wanted = (include.is_empty() || include.matches(&e.path, &root)) && !exclude.matches(&e.path, &root);
            if e.size < min || !wanted || !seen.insert(path_key(&e.path)) {
                continue;
            }
            if e.cloud_only() {
                skipped.push(Skipped::new(&e.path, "cloud_only"));
            } else if text(&e.path).is_none() {
                skipped.push(Skipped::new(&e.path, "unsupported_name"));
            } else {
                by_size.entry(e.size).or_default().push(e);
            }
        }
    }

    let candidates: Vec<Entry> = by_size.into_values().filter(|v| v.len() > 1).flatten().collect();
    let pool = io_pool()?;
    let (done, total) = (AtomicUsize::new(0), candidates.len());
    let probed: Vec<Result<Probed, Skipped>> = pool.install(|| {
        candidates
            .into_par_iter()
            .take_any_while(|_| !ctx.cancel.is_cancelled())
            .map(|e| {
                let n = done.fetch_add(1, Ordering::Relaxed);
                ticker.tick(|| json!({ "phase": "probe", "done": n, "total": total }));
                probe(e)
            })
            .collect()
    });
    ctx.cancel.check()?;

    let mut alike: HashMap<(u64, blake3::Hash), Vec<Probed>> = HashMap::new();
    for p in probed {
        match p {
            Ok(p) => alike.entry((p.entry.size, p.ends)).or_default().push(p),
            Err(s) => skipped.push(s),
        }
    }
    // Two names for one file on disk waste nothing, and removing either would free nothing.
    for g in alike.values_mut() {
        let mut ids = HashSet::new();
        g.sort_by(|a, b| a.entry.path.cmp(&b.entry.path));
        g.retain(|p| p.id.is_none_or(|id| ids.insert(id)));
    }
    alike.retain(|_, g| g.len() > 1);

    let mut groups: HashMap<(u64, String), Vec<Entry>> = HashMap::new();
    let mut to_read: Vec<Entry> = vec![];
    for ((size, ends), g) in alike {
        for p in g {
            if p.whole {
                groups.entry((size, ends.to_hex().to_string())).or_default().push(p.entry);
            } else {
                to_read.push(p.entry);
            }
        }
    }
    let bytes: u64 = to_read.iter().map(|e| e.size).sum();
    let read = AtomicU64::new(0);
    let hashed: Vec<(Entry, Result<String>)> = pool.install(|| {
        to_read
            .into_par_iter()
            .map(|e| {
                let on = |n| {
                    let done = read.fetch_add(n, Ordering::Relaxed) + n;
                    ticker.tick(|| json!({ "phase": "hash", "done": done, "total": bytes }));
                    ctx.cancel.check()
                };
                match hash_one(&e.path, Algorithm::Blake3, on) {
                    Ok((n, h)) if n == e.size => (e, Ok(h)),
                    Ok(_) => (e, Err(Error::input("changed"))),
                    Err(err) => (e, Err(err)),
                }
            })
            .collect()
    });
    ctx.cancel.check()?;
    for h in hashed {
        match h {
            (e, Ok(hash)) => groups.entry((e.size, hash)).or_default().push(e),
            (e, Err(err)) => skipped.push(Skipped::new(&e.path, reason(&err))),
        }
    }

    let mut groups: Vec<Group> = groups
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|((size, hash), mut v)| {
            v.sort_by(|a, b| natord::compare_ignore_case(&a.path.to_string_lossy(), &b.path.to_string_lossy()));
            let files = v.iter().filter_map(|e| Some(Copy { path: text(&e.path)?, modified: fsx::millis(e.modified) })).collect();
            Group { size, hash, files }
        })
        .collect();
    let wasted = |g: &Group| g.size.saturating_mul(g.files.len() as u64 - 1);
    groups.sort_by(|a, b| wasted(b).cmp(&wasted(a)).then_with(|| a.hash.cmp(&b.hash)));
    let wasted_bytes: u64 = groups.iter().map(wasted).sum();
    let total_groups = groups.len();
    groups.truncate(MAX_GROUPS);
    let skipped_count = skipped.len();
    skipped.truncate(MAX_SKIPPED);
    Ok(json!({
        "groups": groups,
        "total_groups": total_groups,
        "wasted_bytes": wasted_bytes,
        "scanned": scanned,
        "skipped": skipped,
        "skipped_count": skipped_count,
    }))
}

fn reason(e: &Error) -> &'static str {
    match e.code {
        xnz_core::ErrorCode::NotFound => "missing",
        xnz_core::ErrorCode::PermissionDenied => "denied",
        xnz_core::ErrorCode::InvalidInput => "changed",
        _ => "unreadable",
    }
}

fn probe(entry: Entry) -> Result<Probed, Skipped> {
    let read = || -> std::io::Result<_> {
        let mut f = fsx::open(&entry.path)?;
        let id = fsx::file_id(&f).map(|(id, _)| id);
        let mut buf = vec![];
        let whole = entry.size <= PROBE * 2;
        if whole {
            (&mut f).take(PROBE * 2 + 1).read_to_end(&mut buf)?;
        } else {
            (&mut f).take(PROBE).read_to_end(&mut buf)?;
            f.seek(SeekFrom::End(-(PROBE as i64)))?;
            (&mut f).take(PROBE).read_to_end(&mut buf)?;
        }
        let complete = buf.len() as u64 == entry.size.min(PROBE * 2);
        Ok((id, blake3::hash(&buf), whole, complete))
    };
    match read() {
        Ok((id, ends, whole, true)) => Ok(Probed { entry, id, ends, whole }),
        Ok(_) => Err(Skipped::new(&entry.path, "changed")),
        Err(e) => Err(Skipped::io(&entry.path, &e)),
    }
}

/// Moves files to the recycle bin after making sure nothing unique goes with them.
pub mod trash {
    use super::*;
    use std::path::Path;
    use xnz_core::ErrorCode;
    use xnz_core::output::to_trash;

    /// Accepts both plain paths and the file objects that `files.duplicates` returns.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum FileRef {
        Path(PathBuf),
        File { path: PathBuf },
    }

    #[derive(Deserialize)]
    struct Kept {
        files: Vec<FileRef>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        paths: Vec<PathBuf>,
        keep_check: Option<Vec<Kept>>,
        #[serde(default)]
        only_if_empty: bool,
    }

    pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
        call_with(ctx, args, &to_trash)
    }

    /// `discard` is the recycle bin, or a stand-in so that tests leave the real one alone.
    fn call_with(ctx: &CallCtx, args: Value, discard: &dyn Fn(&Path) -> Result<()>) -> Result<Value> {
        let a: Args = serde_json::from_value(args)?;
        let victims = roots(&a.paths)?;
        for v in &victims {
            if v.file_name().is_none() {
                return Err(Error::input(format!("refusing to delete `{}`", v.display())));
            }
        }
        let keepers = a.keep_check.as_ref().map(|g| keepers(&victims, g)).transpose()?;
        let (mut trashed, mut skipped, mut freed) = (vec![], vec![], 0u64);
        let mut proofs: HashMap<usize, Proof> = HashMap::new();
        let total = victims.len();
        for (i, v) in victims.iter().enumerate() {
            (ctx.progress)(json!({ "done": i, "total": total }));
            let entry = match Entry::read(v) {
                Ok(e) => e,
                Err(e) => {
                    skipped.push(Skipped::io(v, &e));
                    continue;
                }
            };
            let refused = if let Some(k) = &keepers {
                verify(v, &k[i], &mut proofs, &ctx.cancel)
            } else if a.only_if_empty && !is_empty(&entry, &ctx.cancel) {
                Some("not_empty")
            } else {
                None
            };
            if ctx.cancel.is_cancelled() {
                // Not an error: what is already in the recycle bin must still be reported.
                break;
            }
            if let Some(why) = refused {
                skipped.push(Skipped::new(v, why));
            } else if let Err(e) = discard(v) {
                skipped.push(Skipped { detail: Some(e.detail), ..Skipped::new(v, "recycle_bin") });
            } else {
                freed += entry.size;
                trashed.push(v.to_string_lossy().into_owned());
            }
        }
        Ok(json!({ "trashed": trashed, "skipped": skipped, "freed_bytes": freed }))
    }

    /// For each victim, its group and the copies that stay. Fails unless every group keeps one.
    fn keepers(victims: &[PathBuf], groups: &[Kept]) -> Result<Vec<(usize, Vec<PathBuf>)>> {
        let real = |p: &Path| std::fs::canonicalize(p).map_or_else(|_| path_key(p), |p| path_key(&p));
        let going: HashSet<String> = victims.iter().flat_map(|v| [path_key(v), real(v)]).collect();
        let mut group_of: HashMap<String, usize> = HashMap::new();
        let mut stay: Vec<Vec<PathBuf>> = vec![];
        for (n, g) in groups.iter().enumerate() {
            let files: Vec<&PathBuf> = g.files.iter().map(|(FileRef::Path(p) | FileRef::File { path: p })| p).collect();
            group_of.extend(files.iter().map(|f| (path_key(f), n)));
            // Compared by real location too: the same file spelled two ways is still one file.
            let kept = files.iter().filter(|f| !going.contains(&path_key(f)) && !going.contains(&real(f)));
            stay.push(kept.filter(|f| fsx::lstat(f).is_ok_and(|m| m.is_file())).map(|f| (*f).clone()).collect());
        }
        let find = |v: &PathBuf| {
            let n = *group_of
                .get(&path_key(v))
                .ok_or_else(|| Error::input(format!("`{}` is not in any of the groups given", v.display())))?;
            if stay[n].is_empty() {
                let msg = format!("this would remove every copy of `{}`", v.display());
                return Err(Error::new(ErrorCode::InvalidInput, msg));
            }
            Ok((n, stay[n].clone()))
        };
        victims.iter().map(find).collect()
    }

    /// A kept copy that was read during this call, and what it looked like then.
    struct Proof {
        copy: PathBuf,
        hash: String,
        seen: (u64, Option<std::time::SystemTime>),
    }

    fn look(p: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
        let e = Entry::read(p).ok()?;
        (e.kind == Kind::File).then_some((e.size, e.modified))
    }

    /// Reads the victim and a kept copy again right before the move: either may have changed since
    /// the search. The kept copy is read once per group, as long as it stays untouched.
    fn verify(
        victim: &Path,
        (group, kept): &(usize, Vec<PathBuf>),
        proofs: &mut HashMap<usize, Proof>,
        cancel: &CancelToken,
    ) -> Option<&'static str> {
        let hash = |p: &Path| hash_one(p, Algorithm::Blake3, |_| cancel.check()).ok().map(|(_, h)| h);
        let Some(mine) = hash(victim) else { return Some("unreadable") };
        if proofs.get(group).is_some_and(|p| p.hash == mine && look(&p.copy) == Some(p.seen)) {
            return None;
        }
        let proof = kept.iter().find_map(|k| {
            let seen = look(k)?;
            let hash = hash(k).filter(|h| *h == mine)?;
            Some(Proof { copy: k.clone(), hash, seen })
        });
        match proof {
            Some(p) => {
                proofs.insert(*group, p);
                None
            }
            None => Some("changed"),
        }
    }

    fn is_empty(e: &Entry, cancel: &CancelToken) -> bool {
        match e.kind {
            Kind::File => e.size == 0,
            Kind::Link => false,
            Kind::Dir => Walk::new(cancel)
                .run(&e.path)
                .is_ok_and(|w| w.skipped.is_empty() && w.entries.iter().all(|e| e.kind == Kind::Dir)),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::cell::RefCell;
        use std::fs;
        use xnz_core::Env;

        /// Stands in for the recycle bin: things are moved into a folder of the test's own.
        struct Lab {
            dir: tempfile::TempDir,
            env: Env,
            binned: RefCell<Vec<PathBuf>>,
        }

        impl Lab {
            fn new() -> Self {
                let dir = tempfile::tempdir().unwrap();
                fs::create_dir(dir.path().join("bin")).unwrap();
                Self { env: Env::at(dir.path().join("data")), binned: RefCell::default(), dir }
            }
            fn at(&self, name: &str) -> String {
                self.dir.path().join(name).to_str().unwrap().into()
            }
            fn write(&self, name: &str, data: impl AsRef<[u8]>) -> String {
                fs::write(self.at(name), data).unwrap();
                self.at(name)
            }
            fn trash(&self, args: Value) -> Result<Value> {
                call_with(&CallCtx::standalone(&self.env), args, &|p| {
                    let n = self.binned.borrow().len();
                    fs::rename(p, self.dir.path().join("bin").join(n.to_string()))?;
                    self.binned.borrow_mut().push(p.into());
                    Ok(())
                })
            }
            fn exists(&self, name: &str) -> bool {
                fs::exists(self.at(name)).unwrap()
            }
        }

        #[test]
        fn one_copy_always_stays() {
            let lab = Lab::new();
            let all = ["a.bin", "cópia.bin", "c.bin"].map(|n| lab.write(n, vec![7; 50_000]));
            let group = json!([{ "files": all }]);
            let e = lab.trash(json!({ "paths": all, "keep_check": group })).unwrap_err();
            assert_eq!(e.code, ErrorCode::InvalidInput);
            // Spelling a kept file differently does not make it another copy.
            let twice = json!([{ "files": [all[0], lab.at("./A.BIN")] }]);
            if cfg!(windows) {
                assert!(lab.trash(json!({ "paths": [all[0]], "keep_check": twice })).is_err());
            }
            let stranger = lab.write("other.txt", "x");
            assert!(lab.trash(json!({ "paths": [stranger], "keep_check": group })).is_err());
            assert!(lab.binned.borrow().is_empty());

            // The file changed after the search: it is no longer a copy of anything.
            fs::write(&all[1], "edited").unwrap();
            let r = lab.trash(json!({ "paths": [all[1]], "keep_check": group })).unwrap();
            assert_eq!((&r["trashed"], &r["skipped"][0]["reason"]), (&json!([]), &json!("changed")));
            assert_eq!(fs::read(&all[1]).unwrap(), b"edited");

            let r = lab.trash(json!({ "paths": [all[2]], "keep_check": group })).unwrap();
            assert_eq!((&r["trashed"], &r["freed_bytes"]), (&json!([all[2]]), &json!(50_000)));
            assert!(lab.exists("a.bin") && !lab.exists("c.bin"));
        }

        #[test]
        fn a_kept_copy_that_changed_protects_nothing() {
            let lab = Lab::new();
            let all = ["a", "b"].map(|n| lab.write(n, vec![1; 1000]));
            fs::write(&all[0], vec![2; 1000]).unwrap();
            let r = lab.trash(json!({ "paths": [all[1]], "keep_check": [{ "files": all }] })).unwrap();
            assert_eq!((&r["trashed"], &r["skipped"][0]["reason"]), (&json!([]), &json!("changed")));
            assert!(lab.exists("b"));
        }

        #[test]
        fn only_empty_things_when_asked() {
            let lab = Lab::new();
            fs::create_dir_all(lab.at("vazia/dentro")).unwrap();
            fs::create_dir_all(lab.at("usada/dentro")).unwrap();
            lab.write("usada/dentro/novo.txt", "arrived after the search");
            let zero = lab.write("zero", "");
            let paths = [lab.at("vazia"), lab.at("usada"), zero];
            let r = lab.trash(json!({ "paths": paths, "only_if_empty": true })).unwrap();
            assert_eq!(r["trashed"], json!([paths[0], paths[2]]));
            assert_eq!(r["skipped"][0]["reason"], "not_empty");
            assert!(lab.exists("usada/dentro/novo.txt"));
        }

        #[test]
        fn refuses_drives_and_relative_paths() {
            let env = Env::at(std::env::temp_dir());
            let root = if cfg!(windows) { "Q:\\" } else { "/" };
            for p in [root, "relative.txt"] {
                let never = |_: &Path| panic!("nothing may reach the recycle bin here");
                assert!(call_with(&CallCtx::standalone(&env), json!({ "paths": [p] }), &never).is_err(), "{p}");
            }
        }
    }
}
