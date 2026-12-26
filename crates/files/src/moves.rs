//! Journaled moves: the only way this crate changes where the user's files are.
//!
//! A journal is written before the first file moves and lists everything needed to put it back,
//! including after a crash. Moves never replace an existing file.

use crate::fsx::{self, FileId, id_of, move_new, occupied};
use crate::walk::Skipped;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;
use xnz_core::names::path_key;
use xnz_core::{CallCtx, CancelToken, Env, Error, ErrorCode, Result, storage};

const KEEP: usize = 300;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Lets recovery after a crash tell a finished swap from one that never started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<FileId>,
}

impl Move {
    pub fn new(from: PathBuf, to: PathBuf) -> Self {
        Self { from, to, id: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum State {
    #[default]
    Applying,
    Applied,
    Undoing,
    Undone,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Journal {
    id: String,
    kind: String,
    created: i64,
    state: State,
    /// Applied in order. Within a batch no path contains another, so its moves are independent.
    batches: Vec<Vec<Move>>,
    created_dirs: Vec<PathBuf>,
}

/// One set of moves at a time: two interleaved undos could trade places for each other's files.
static LOCK: Mutex<()> = Mutex::new(());

fn dir(env: &Env) -> PathBuf {
    env.data_dir.join("journals")
}

fn file(env: &Env, id: &str) -> PathBuf {
    dir(env).join(format!("{id}.json"))
}

fn new_id() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let ms = fsx::millis(Some(SystemTime::now())).unwrap_or(0);
    format!("{ms:013}-{:x}-{:x}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// Where a file waits while the name it wants is still taken by another one in the same batch.
fn parked(journal: &str, batch: usize, index: usize, beside: &Path) -> PathBuf {
    beside.with_file_name(format!(".xnz-{journal}-{batch}-{index}"))
}

/// Applies `batches` in order, creating `dirs` first (parents before children). All or nothing:
/// on failure or cancellation everything goes back.
pub fn apply(env: &Env, kind: &str, mut batches: Vec<Vec<Move>>, dirs: Vec<PathBuf>, cancel: &CancelToken) -> Result<String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    batches.retain(|b| !b.is_empty());
    if batches.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "nothing to move"));
    }
    for m in batches.iter_mut().flatten() {
        m.id = id_of(&m.from);
    }
    let mut j = Journal {
        id: new_id(),
        kind: kind.into(),
        created: fsx::millis(Some(SystemTime::now())).unwrap_or(0),
        state: State::Applying,
        batches,
        created_dirs: dirs.into_iter().filter(|d| !occupied(d)).collect(),
    };
    storage::save(&file(env, &j.id), &j)?;

    let mut result = make_dirs(&j.created_dirs);
    let mut done = 0;
    while result.is_ok() && done < j.batches.len() {
        result = run_batch(&j.id, done, &j.batches[done], cancel);
        done += usize::from(result.is_ok());
    }
    if let Err(mut e) = result {
        let never = CancelToken::default();
        let mut stuck = None;
        for (i, b) in j.batches[..done].iter().enumerate().rev() {
            let back: Vec<Move> = b.iter().map(|m| Move::new(m.to.clone(), m.from.clone())).collect();
            if let Err(e) = run_batch(&j.id, i, &back, &never) {
                stuck = Some(e);
                break;
            }
        }
        remove_empty(&j.created_dirs);
        match stuck {
            None => drop(std::fs::remove_file(file(env, &j.id))),
            Some(s) => e.detail = format!("{}; putting files back also failed ({}), undo id {}", e.detail, s.detail, j.id),
        }
        return Err(e);
    }
    j.state = State::Applied;
    // The files are in place and the journal on disk is already enough to undo; a stale state is not worth failing for.
    let _ = storage::save(&file(env, &j.id), &j);
    prune(env);
    Ok(j.id)
}

fn make_dirs(dirs: &[PathBuf]) -> Result<()> {
    dirs.iter().try_for_each(|d| std::fs::create_dir(fsx::exact(d)).map_err(|e| fsx::at(d, e)))
}

/// Only removes folders that are empty; that is all `remove_dir` can do.
fn remove_empty(dirs: &[PathBuf]) {
    for d in dirs.iter().rev() {
        let _ = std::fs::remove_dir(fsx::exact(d));
    }
}

/// Runs moves whose sources and targets may overlap (`a→b, b→a`). Undoes its own steps on failure.
fn run_batch(journal: &str, batch: usize, moves: &[Move], cancel: &CancelToken) -> Result<()> {
    let wanted: HashSet<String> =
        moves.iter().filter(|m| path_key(&m.from) != path_key(&m.to)).map(|m| path_key(&m.to)).collect();
    let mut steps: Vec<(PathBuf, PathBuf)> = vec![];
    let mut last: Vec<(PathBuf, PathBuf)> = vec![];
    for (i, m) in moves.iter().enumerate() {
        if wanted.contains(&path_key(&m.from)) {
            let tmp = parked(journal, batch, i, &m.from);
            steps.push((m.from.clone(), tmp.clone()));
            last.push((tmp, m.to.clone()));
        } else {
            last.push((m.from.clone(), m.to.clone()));
        }
    }
    steps.append(&mut last);
    for (i, (from, to)) in steps.iter().enumerate() {
        let r = cancel.check().and_then(|()| move_new(from, to).map_err(|e| fsx::at(from, e)));
        let Err(mut e) = r else { continue };
        for (from, to) in steps[..i].iter().rev() {
            if let Err(back) = move_new(to, from) {
                e.detail = format!("{}; `{}` was left as `{}` ({back})", e.detail, from.display(), to.display());
            }
        }
        return Err(e);
    }
    Ok(())
}

/// Finds where a moved file is now. After a crash it may be at any of the places it passes through.
fn locate(j: &Journal, batch: usize, index: usize, m: &Move) -> Option<PathBuf> {
    if j.state == State::Applied {
        return occupied(&m.to).then(|| m.to.clone());
    }
    let places = [parked(&j.id, batch, index, &m.from), parked(&j.id, batch, index, &m.to), m.to.clone()];
    let ours = |p: &PathBuf| occupied(p) && (m.id.is_none() || id_of(p) == m.id);
    places.into_iter().find(ours)
}

#[derive(Debug, Serialize)]
pub struct Undone {
    pub restored: usize,
    pub skipped: Vec<Skipped>,
}

/// Puts files back where they were. Files that were since deleted, or whose old name was taken by
/// something else, are left alone, reported, and stay in the journal for another try.
pub fn undo(env: &Env, id: &str, cancel: &CancelToken) -> Result<Undone> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err(Error::input("not a journal id"));
    }
    let path = file(env, id);
    let mut j: Journal = storage::load(&path);
    if j.id != id {
        return Err(Error::new(ErrorCode::NotFound, format!("no journal `{id}`")));
    }
    if j.state == State::Undone {
        return Err(Error::new(ErrorCode::NothingToDo, "already undone"));
    }
    let crashed = j.state != State::Applied;
    let mut out = Undone { restored: 0, skipped: vec![] };
    let mut left: Vec<Vec<Move>> = vec![];
    while let Some(batch) = j.batches.last() {
        let n = j.batches.len() - 1;
        let mut back: Vec<(usize, PathBuf)> = vec![];
        let mut keep: Vec<Move> = vec![];
        for (i, m) in batch.iter().enumerate() {
            match locate(&j, n, i, m) {
                Some(now) => back.push((i, now)),
                // In a crashed run this one simply never left.
                None if crashed && occupied(&m.from) => {}
                None => {
                    out.skipped.push(Skipped::new(&m.to, "missing"));
                    keep.push(m.clone());
                }
            }
        }
        // Dropping one move leaves its file in place, which may block another, so repeat until stable.
        loop {
            let leaving: HashSet<String> = back.iter().map(|(_, now)| path_key(now)).collect();
            let free = |i: usize| !occupied(&batch[i].from) || leaving.contains(&path_key(&batch[i].from));
            let Some(at) = back.iter().position(|(i, _)| !free(*i)) else { break };
            let (i, now) = back.remove(at);
            out.skipped.push(Skipped::new(&now, "occupied"));
            keep.push(batch[i].clone());
        }
        let moves: Vec<Move> = back.into_iter().map(|(i, now)| Move::new(now, batch[i].from.clone())).collect();
        if !moves.is_empty() {
            if j.state == State::Applied {
                j.state = State::Undoing;
                storage::save(&path, &j)?;
            }
            if let Err(e) = run_batch(id, n, &moves, cancel) {
                left.reverse();
                j.batches.append(&mut left);
                if !crashed {
                    j.state = State::Applied;
                }
                let _ = storage::save(&path, &j);
                return Err(e);
            }
            out.restored += moves.len();
        }
        j.batches.pop();
        if !keep.is_empty() {
            left.push(keep);
        }
        if j.batches.len() % 16 == 0 {
            let _ = storage::save(&path, &j);
        }
    }
    remove_empty(&j.created_dirs);
    left.reverse();
    j.state = if left.is_empty() { State::Undone } else { State::Applied };
    j.batches = left;
    storage::save(&path, &j)?;
    Ok(out)
}

fn journals(env: &Env) -> Vec<PathBuf> {
    let found = std::fs::read_dir(dir(env)).into_iter().flatten().flatten().map(|e| e.path());
    let mut v: Vec<PathBuf> = found.filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    v.sort();
    v
}

/// Drops the oldest journals. Ids start with the time, so name order is age order.
fn prune(env: &Env) {
    let all = journals(env);
    for old in &all[..all.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_file(old);
    }
}

pub fn call_undo(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Args {
        journal_id: String,
    }
    let a: Args = serde_json::from_value(args)?;
    Ok(serde_json::to_value(undo(ctx.env, &a.journal_id, &ctx.cancel)?)?)
}

/// Recent operations, newest first, so they can be undone later or after a crash.
pub fn call_journals(ctx: &CallCtx, _: Value) -> Result<Value> {
    let mut items = vec![];
    for p in journals(ctx.env).iter().rev().take(50) {
        let j: Journal = storage::load(p);
        if j.id.is_empty() {
            continue;
        }
        let first = j.batches.iter().flatten().next().and_then(|m| m.from.parent());
        items.push(json!({
            "journal_id": j.id,
            "kind": j.kind,
            "created": j.created,
            "count": j.batches.iter().map(Vec::len).sum::<usize>(),
            "folder": first.map(|p| p.to_string_lossy()),
            "can_undo": j.state != State::Undone,
            "interrupted": matches!(j.state, State::Applying | State::Undoing),
        }));
    }
    Ok(json!({ "items": items }))
}

/// Groups moves so that whatever lies deepest moves first: a folder's children before the folder.
pub fn by_depth(moves: Vec<Move>) -> Vec<Vec<Move>> {
    let mut levels: HashMap<usize, Vec<Move>> = HashMap::new();
    for m in moves {
        levels.entry(m.from.components().count()).or_default().push(m);
    }
    let mut keys: Vec<usize> = levels.keys().copied().collect();
    keys.sort_unstable_by(|a, b| b.cmp(a));
    keys.into_iter().filter_map(|k| levels.remove(&k)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct T {
        env: Env,
        d: tempfile::TempDir,
    }
    impl T {
        fn new(files: &[&str]) -> Self {
            let d = tempfile::tempdir().unwrap();
            let t = Self { env: Env::at(d.path().join("data")), d };
            fs::create_dir(t.p("")).unwrap();
            files.iter().for_each(|f| fs::write(t.p(f), f).unwrap());
            t
        }
        fn p(&self, n: &str) -> PathBuf {
            self.d.path().join("w").join(n)
        }
        fn mv(&self, a: &str, b: &str) -> Move {
            Move::new(self.p(a), self.p(b))
        }
        /// `name=content` for every file.
        fn state(&self) -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(self.p(""))
                .unwrap()
                .map(|e| e.unwrap())
                .map(|e| format!("{}={}", e.file_name().to_string_lossy(), fs::read_to_string(e.path()).unwrap_or_default()))
                .collect();
            v.sort();
            v
        }
        fn journal(&self) -> (PathBuf, Journal) {
            let p = journals(&self.env).pop().unwrap();
            let j = storage::load(&p);
            (p, j)
        }
    }
    fn go() -> CancelToken {
        CancelToken::default()
    }

    #[test]
    fn swaps_and_chains_round_trip() {
        let t = T::new(&["a", "b", "c", "d"]);
        let before = t.state();
        let m = vec![t.mv("a", "b"), t.mv("b", "a"), t.mv("c", "d"), t.mv("d", "e")];
        let id = apply(&t.env, "rename", vec![m], vec![], &go()).unwrap();
        assert_eq!(t.state(), ["a=b", "b=a", "d=c", "e=d"]);
        assert_eq!(undo(&t.env, &id, &go()).unwrap().restored, 4);
        assert_eq!(t.state(), before);
        assert_eq!(undo(&t.env, &id, &go()).unwrap_err().code, ErrorCode::NothingToDo);
    }

    #[test]
    fn failure_midway_puts_everything_back() {
        let t = T::new(&["a", "b", "c", "taken"]);
        let before = t.state();
        let batches = vec![vec![t.mv("c", "x")], vec![t.mv("a", "b"), t.mv("b", "a"), t.mv("x", "taken")]];
        let e = apply(&t.env, "rename", batches, vec![t.p("new"), t.p("new/sub")], &go()).unwrap_err();
        assert!(e.detail.contains('x'), "{e}");
        assert_eq!(t.state(), before);
        assert!(journals(&t.env).is_empty());
    }

    #[test]
    fn undo_leaves_newer_files_alone_and_can_be_retried() {
        let t = T::new(&["a", "b", "c"]);
        let m = vec![t.mv("a", "a2"), t.mv("b", "b2"), t.mv("c", "c2")];
        let id = apply(&t.env, "rename", vec![m], vec![], &go()).unwrap();
        fs::write(t.p("a"), "newer").unwrap();
        fs::remove_file(t.p("b2")).unwrap();
        let u = undo(&t.env, &id, &go()).unwrap();
        assert_eq!(u.restored, 1);
        let mut why: Vec<_> = u.skipped.iter().map(|s| s.reason).collect();
        why.sort_unstable();
        assert_eq!(why, ["missing", "occupied"]);
        assert_eq!(t.state(), ["a2=a", "a=newer", "c=c"]);
        fs::remove_file(t.p("a")).unwrap();
        assert_eq!(undo(&t.env, &id, &go()).unwrap().restored, 1);
        assert_eq!(t.state(), ["a=a", "c=c"]);
    }

    /// Rebuilds the state a crash would leave after each step of a swap, then recovers from it.
    #[test]
    fn recovers_from_a_crash_at_any_step() {
        for crash_after in 0..=4 {
            let t = T::new(&["a", "b"]);
            let before = t.state();
            let id = apply(&t.env, "rename", vec![vec![t.mv("a", "b"), t.mv("b", "a")]], vec![], &go()).unwrap();
            undo(&t.env, &id, &go()).unwrap();
            let (path, mut j) = t.journal();
            j.state = State::Applying;
            j.batches = vec![vec![t.mv("a", "b"), t.mv("b", "a")]];
            j.batches[0].iter_mut().for_each(|m| m.id = id_of(&m.from));
            storage::save(&path, &j).unwrap();
            let (pa, pb) = (parked(&id, 0, 0, &t.p("a")), parked(&id, 0, 1, &t.p("b")));
            let steps = [(t.p("a"), pa.clone()), (t.p("b"), pb.clone()), (pa, t.p("b")), (pb, t.p("a"))];
            for (f, g) in &steps[..crash_after] {
                move_new(f, g).unwrap();
            }
            undo(&t.env, &id, &go()).unwrap();
            assert_eq!(t.state(), before, "crash after step {crash_after}");
        }
    }

    #[test]
    fn hostile_ids_are_refused() {
        let t = T::new(&[]);
        for id in ["", "..\\x", "../../etc", "nope", "123"] {
            assert!(undo(&t.env, id, &go()).is_err(), "{id}");
        }
    }
}
