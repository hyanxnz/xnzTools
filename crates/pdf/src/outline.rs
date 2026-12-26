//! Destinations inside a document and the bookmark tree built from them.

use crate::doc::{MAX_DEPTH, as_dict, catalog, deref, get, get_array, get_dict, get_int};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};

const MAX_ENTRIES: usize = 100_000;

/// A page of the document and the view to show there (`/XYZ x y zoom`, `/Fit`, ...).
#[derive(Debug, Clone)]
pub struct Target {
    pub page: usize,
    pub view: Vec<Object>,
}

/// Everything needed to resolve destinations, gathered once per document.
pub struct Targets {
    named: HashMap<Vec<u8>, Object>,
    index: HashMap<ObjectId, usize>,
}

impl Targets {
    pub fn new(doc: &Document, pages: &[ObjectId]) -> Self {
        let mut named = HashMap::new();
        if let Some(catalog) = catalog(doc) {
            if let Some(old) = get_dict(doc, catalog, b"Dests") {
                named.extend(old.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            if let Some(tree) = get_dict(doc, catalog, b"Names").and_then(|n| get_dict(doc, n, b"Dests")) {
                named.extend(name_tree(doc, tree));
            }
        }
        Self { named, index: pages.iter().enumerate().map(|(i, id)| (*id, i)).collect() }
    }

    pub fn resolve(&self, doc: &Document, dest: &Object) -> Option<Target> {
        let mut dest = deref(doc, dest);
        for _ in 0..4 {
            match dest {
                Object::Array(a) => {
                    let page = match a.first()? {
                        Object::Reference(id) => *self.index.get(id)?,
                        other => usize::try_from(other.as_i64().ok()?).ok().filter(|p| *p < self.index.len())?,
                    };
                    let view = a[1..].iter().map(|o| deref(doc, o).clone()).collect();
                    return Some(Target { page, view });
                }
                Object::Name(n) | Object::String(n, _) => dest = deref(doc, self.named.get(n)?),
                Object::Dictionary(d) => dest = get(doc, d, b"D")?,
                _ => return None,
            }
        }
        None
    }

    /// Where a link or bookmark leads when it leads somewhere inside the document. The outer
    /// `None` means it does something else, such as opening a web page.
    pub fn of_action(&self, doc: &Document, dict: &Dictionary) -> Option<Option<Target>> {
        if let Some(dest) = get(doc, dict, b"Dest") {
            return Some(self.resolve(doc, dest));
        }
        let action = get_dict(doc, dict, b"A")?;
        if get(doc, action, b"S")?.as_name().ok()? != b"GoTo" {
            return None;
        }
        Some(get(doc, action, b"D").and_then(|d| self.resolve(doc, d)))
    }
}

/// All entries of a name tree.
pub fn name_tree(doc: &Document, root: &Dictionary) -> Vec<(Vec<u8>, Object)> {
    let mut out = vec![];
    let mut visited = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        for pair in get_array(doc, node, b"Names").unwrap_or_default().as_chunks::<2>().0 {
            if let Ok(key) = deref(doc, &pair[0]).as_str() {
                out.push((key.to_vec(), pair[1].clone()));
            }
        }
        if out.len() > MAX_ENTRIES {
            break;
        }
        for kid in get_array(doc, node, b"Kids").unwrap_or_default().iter().rev() {
            if let Ok(id) = kid.as_reference()
                && visited.insert(id)
                && let Some(kid) = as_dict(deref(doc, kid))
            {
                stack.push(kid);
            }
        }
    }
    out
}

/// A bookmark, detached from the document it came from.
#[derive(Debug, Clone)]
pub struct Bookmark {
    pub title: Object,
    pub target: Option<Target>,
    pub open: bool,
    /// Color (`C`) and style (`F`).
    pub look: Vec<(&'static str, Object)>,
    pub children: Vec<Bookmark>,
}

pub fn read(doc: &Document, targets: &Targets) -> Vec<Bookmark> {
    let Some(root) = catalog(doc).and_then(|c| get_dict(doc, c, b"Outlines")) else { return vec![] };
    level(doc, targets, root, &mut HashSet::new(), 0)
}

fn level(doc: &Document, targets: &Targets, parent: &Dictionary, seen: &mut HashSet<ObjectId>, depth: usize) -> Vec<Bookmark> {
    let mut out = vec![];
    let mut next = parent.get(b"First").ok();
    while let Some(Ok(id)) = next.map(Object::as_reference) {
        if depth > MAX_DEPTH || seen.len() > MAX_ENTRIES || !seen.insert(id) {
            break;
        }
        let Ok(item) = doc.get_dictionary(id) else { break };
        let look = ["C", "F"].into_iter().filter_map(|k| Some((k, get(doc, item, k.as_bytes())?.clone())));
        out.push(Bookmark {
            title: get(doc, item, b"Title").filter(|t| t.as_str().is_ok()).cloned().unwrap_or_else(|| lopdf::text_string("")),
            target: targets.of_action(doc, item).flatten(),
            open: get_int(doc, item, b"Count").unwrap_or(0) > 0,
            look: look.collect(),
            children: level(doc, targets, item, seen, depth + 1),
        });
        next = item.get(b"Next").ok();
    }
    out
}

/// Keeps the bookmarks whose page is in `map`, plus the parents needed to reach them.
pub fn remap(bookmarks: Vec<Bookmark>, map: &dyn Fn(usize) -> Option<usize>) -> Vec<Bookmark> {
    let keep = |mut b: Bookmark| {
        b.children = remap(b.children, map);
        b.target = b.target.and_then(|t| Some(Target { page: map(t.page)?, view: t.view }));
        (b.target.is_some() || !b.children.is_empty()).then_some(b)
    };
    bookmarks.into_iter().filter_map(keep).collect()
}

/// Adds the bookmark tree to a document whose pages are `pages`.
pub fn write(doc: &mut Document, bookmarks: &[Bookmark], pages: &[ObjectId]) -> Option<ObjectId> {
    let root = doc.new_object_id();
    let (first, last, shown) = write_level(doc, bookmarks, pages, root)?;
    let mut dict = Dictionary::new();
    dict.set("Type", "Outlines");
    dict.set("First", first);
    dict.set("Last", last);
    dict.set("Count", shown);
    doc.objects.insert(root, dict.into());
    Some(root)
}

fn write_level(
    doc: &mut Document,
    bookmarks: &[Bookmark],
    pages: &[ObjectId],
    parent: ObjectId,
) -> Option<(ObjectId, ObjectId, i64)> {
    let ids: Vec<ObjectId> = bookmarks.iter().map(|_| doc.new_object_id()).collect();
    let mut shown = 0;
    for (i, bookmark) in bookmarks.iter().enumerate() {
        let mut dict = Dictionary::new();
        dict.set("Title", bookmark.title.clone());
        dict.set("Parent", parent);
        if let Some(target) = &bookmark.target
            && let Some(page) = pages.get(target.page)
        {
            dict.set("Dest", destination(*page, &target.view));
        }
        for (key, value) in &bookmark.look {
            dict.set(*key, value.clone());
        }
        if i > 0 {
            dict.set("Prev", ids[i - 1]);
        }
        if let Some(next) = ids.get(i + 1) {
            dict.set("Next", *next);
        }
        shown += 1;
        if let Some((first, last, inside)) = write_level(doc, &bookmark.children, pages, ids[i]) {
            dict.set("First", first);
            dict.set("Last", last);
            // Negative: how many would appear if it were open.
            dict.set("Count", if bookmark.open { inside } else { -inside });
            shown += if bookmark.open { inside } else { 0 };
        }
        doc.objects.insert(ids[i], dict.into());
    }
    Some((*ids.first()?, *ids.last()?, shown))
}

pub fn destination(page: ObjectId, view: &[Object]) -> Object {
    let mut dest = vec![Object::Reference(page)];
    dest.extend_from_slice(view);
    if view.is_empty() {
        dest.push("Fit".into());
    }
    Object::Array(dest)
}
