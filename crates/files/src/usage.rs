//! Where the space went: a size tree of a folder or drive.

use crate::fsx::{Entry, Kind};
use crate::walk::{Skipped, Ticker, list};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use xnz_core::kind::ext_of;
use xnz_core::{CallCtx, Error, ErrorCode, Result};

const LARGEST: usize = 100;
/// Shown per folder; the rest is added up.
const PER_LEVEL: usize = 40;
const EXTENSIONS: usize = 200;
const MAX_DEPTH: usize = 8;
const MAX_DIRS: usize = 10_000_000;
/// Folders smaller than 1/1000 of the total are not opened up, which bounds the size of the answer.
const DETAIL: u64 = 1000;

struct Dir {
    name: String,
    parent: usize,
    size: u64,
    files: u64,
    dirs: u64,
    children: Vec<usize>,
}

#[derive(Default)]
struct Listing {
    subdirs: Vec<PathBuf>,
    size: u64,
    files: u64,
    largest: BinaryHeap<Reverse<(u64, PathBuf)>>,
    by_ext: HashMap<String, (u64, u64)>,
    links: u64,
    cloud: (u64, u64),
    denied: Vec<Skipped>,
}

impl Listing {
    fn read(dir: &Path) -> Self {
        let mut l = Self::default();
        let entries = match list(dir) {
            Ok((entries, errors)) => {
                l.denied.extend(errors);
                entries
            }
            Err(e) => {
                l.denied.push(Skipped::io(dir, &e));
                return l;
            }
        };
        for e in entries {
            match e.kind {
                Kind::Dir => l.subdirs.push(e.path),
                Kind::Link => l.links += 1,
                // Takes no room on this disk.
                Kind::File if e.cloud_only() => l.cloud = (l.cloud.0 + 1, l.cloud.1 + e.size),
                Kind::File => l.add(e),
            }
        }
        l
    }
    fn add(&mut self, e: Entry) {
        self.size += e.size;
        self.files += 1;
        let t = self.by_ext.entry(ext_of(&e.path)).or_default();
        *t = (t.0 + 1, t.1 + e.size);
        push_largest(&mut self.largest, (e.size, e.path));
    }
}

fn push_largest(heap: &mut BinaryHeap<Reverse<(u64, PathBuf)>>, item: (u64, PathBuf)) {
    if heap.len() < LARGEST {
        heap.push(Reverse(item));
    } else if heap.peek().is_some_and(|Reverse((s, _))| *s < item.0) {
        heap.pop();
        heap.push(Reverse(item));
    }
}

#[derive(Serialize)]
struct Node {
    name: String,
    path: String,
    size: u64,
    files: u64,
    dirs: u64,
    is_file: bool,
    /// Largest first. Missing when the folder was not opened up.
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<Node>>,
    /// What `children` leaves out.
    #[serde(skip_serializing_if = "Option::is_none")]
    rest: Option<Rest>,
}

#[derive(Serialize)]
struct Rest {
    items: u64,
    size: u64,
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        path: PathBuf,
        #[serde(default = "three")]
        depth: usize,
    }
    fn three() -> usize {
        3
    }
    let a: Args = serde_json::from_value(args)?;
    if !a.path.is_absolute() {
        return Err(Error::input("not a full path"));
    }
    list(&a.path).map_err(|e| crate::fsx::at(&a.path, e))?;
    let ticker = Ticker::new(&*ctx.progress);
    let (files, bytes) = (AtomicU64::new(0), AtomicU64::new(0));

    // Every folder once, parents before children, so sizes can be added up in one backwards pass.
    let root = Dir { name: a.path.to_string_lossy().into_owned(), parent: 0, size: 0, files: 0, dirs: 0, children: vec![] };
    let mut dirs = vec![root];
    let mut all = Listing::default();
    let mut level: Vec<(usize, PathBuf)> = vec![(0, a.path.clone())];
    while !level.is_empty() {
        let read = |(_, dir): &(usize, PathBuf)| {
            if ctx.cancel.is_cancelled() {
                return Listing::default();
            }
            let l = Listing::read(dir);
            let f = files.fetch_add(l.files, Ordering::Relaxed) + l.files;
            let b = bytes.fetch_add(l.size, Ordering::Relaxed) + l.size;
            ticker.tick(|| json!({ "files": f, "bytes": b, "path": dir.to_string_lossy() }));
            l
        };
        let listed: Vec<Listing> = level.par_iter().map(read).collect();
        ctx.cancel.check()?;
        let mut next = vec![];
        for ((id, _), l) in level.iter().zip(listed) {
            (dirs[*id].size, dirs[*id].files) = (l.size, l.files);
            for path in l.subdirs {
                next.push((dirs.len(), path.clone()));
                let child = dirs.len();
                dirs[*id].children.push(child);
                dirs.push(Dir { name: crate::fsx::name_of(&path), parent: *id, size: 0, files: 0, dirs: 0, children: vec![] });
            }
            l.largest.into_iter().for_each(|Reverse(item)| push_largest(&mut all.largest, item));
            for (ext, (n, size)) in l.by_ext {
                let t = all.by_ext.entry(ext).or_default();
                *t = (t.0 + n, t.1 + size);
            }
            all.links += l.links;
            all.cloud = (all.cloud.0 + l.cloud.0, all.cloud.1 + l.cloud.1);
            all.denied.extend(l.denied);
        }
        if dirs.len() > MAX_DIRS {
            return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_DIRS} folders")));
        }
        level = next;
    }
    for i in (1..dirs.len()).rev() {
        let (size, files, inner, parent) = (dirs[i].size, dirs[i].files, dirs[i].dirs, dirs[i].parent);
        let p = &mut dirs[parent];
        (p.size, p.files, p.dirs) = (p.size + size, p.files + files, p.dirs + inner + 1);
    }

    let tree = node(&dirs, 0, &a.path, a.depth.clamp(1, MAX_DEPTH), dirs[0].size / DETAIL);
    let mut largest: Vec<(u64, PathBuf)> = all.largest.into_iter().map(|Reverse(x)| x).collect();
    largest.sort_by(|a, b| b.cmp(a));
    let mut by_ext: Vec<(String, (u64, u64))> = all.by_ext.into_iter().collect();
    by_ext.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(&b.0)));
    let rest = by_ext.split_off(by_ext.len().min(EXTENSIONS));
    let ext = |(e, (n, s)): (String, (u64, u64))| json!({ "ext": e, "files": n, "size": s });
    let denied = all.denied.len();
    all.denied.truncate(100);
    Ok(json!({
        "tree": tree,
        "largest_files": largest.into_iter().map(|(size, p)| json!({ "path": p.to_string_lossy(), "size": size })).collect::<Vec<_>>(),
        "by_extension": by_ext.into_iter().map(ext).collect::<Vec<_>>(),
        "other_extensions": { "files": rest.iter().map(|r| r.1.0).sum::<u64>(), "size": rest.iter().map(|r| r.1.1).sum::<u64>() },
        "cloud_only": { "files": all.cloud.0, "size": all.cloud.1 },
        "links": all.links,
        "unreadable": denied,
        "skipped": all.denied,
    }))
}

fn node(dirs: &[Dir], id: usize, path: &Path, depth: usize, detail: u64) -> Node {
    let d = &dirs[id];
    let mut n = Node {
        name: d.name.clone(),
        path: path.to_string_lossy().into_owned(),
        size: d.size,
        files: d.files,
        dirs: d.dirs,
        is_file: false,
        children: None,
        rest: None,
    };
    if depth == 0 || (id != 0 && d.size < detail.max(1)) {
        return n;
    }
    // Files of shown folders are listed again: keeping every file of a whole drive in memory is not worth it.
    let files = list(path).map(|(v, _)| v).unwrap_or_default();
    let files: Vec<Entry> = files.into_iter().filter(|e| e.kind == Kind::File && !e.cloud_only()).collect();
    enum Item<'a> {
        Dir(usize),
        File(&'a Entry),
    }
    let mut items: Vec<(u64, Item)> = d.children.iter().map(|&c| (dirs[c].size, Item::Dir(c))).collect();
    items.extend(files.iter().map(|f| (f.size, Item::File(f))));
    items.sort_by_key(|i| Reverse(i.0));
    let total = items.len();
    items.truncate(PER_LEVEL);
    let shown: u64 = items.iter().map(|i| i.0).sum();
    let children: Vec<Node> = items
        .iter()
        .map(|(size, item)| match item {
            Item::Dir(c) => node(dirs, *c, &path.join(&dirs[*c].name), depth - 1, detail),
            Item::File(f) => Node {
                name: f.name(),
                path: f.path.to_string_lossy().into_owned(),
                size: *size,
                files: 1,
                dirs: 0,
                is_file: true,
                children: None,
                rest: None,
            },
        })
        .collect();
    if total > children.len() {
        n.rest = Some(Rest { items: (total - children.len()) as u64, size: d.size.saturating_sub(shown) });
    }
    n.children = Some(children);
    n
}
