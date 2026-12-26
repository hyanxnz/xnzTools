//! Builds a new document out of pages taken from others, copying only what those pages use.

use crate::doc::{
    MAX_DEPTH, Pdf, as_dict, catalog, deref, get, get_array, get_dict, get_name, get_text, in_page_tree, map_err, set_page_tree,
};
use crate::geometry::page_rect;
use crate::outline::{self, Bookmark, Targets, destination, name_tree};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet};
use xnz_core::{Error, Result};

/// A document to take pages from, with its links and bookmarks already understood.
pub struct Source {
    pub pdf: Pdf,
    targets: Targets,
    pub bookmarks: Vec<Bookmark>,
}

impl Source {
    pub fn new(pdf: Pdf) -> Self {
        let targets = Targets::new(&pdf.doc, &pdf.pages);
        let bookmarks = outline::read(&pdf.doc, &targets);
        Self { pdf, targets, bookmarks }
    }
}

pub struct Builder {
    pub doc: Document,
    pub pages: Vec<ObjectId>,
    pub bookmarks: Vec<Bookmark>,
    root: ObjectId,
    fields: Vec<Object>,
    field_names: HashSet<String>,
    /// Interactive form settings shared by all fields.
    form: Dictionary,
    layers: Vec<Object>,
    layer_config: Dictionary,
    attachments: Vec<(Vec<u8>, Object)>,
}

impl Default for Builder {
    fn default() -> Self {
        let mut doc = Document::with_version("1.7");
        let root = doc.new_object_id();
        Self {
            doc,
            root,
            pages: vec![],
            bookmarks: vec![],
            fields: vec![],
            field_names: HashSet::new(),
            form: Dictionary::new(),
            layers: vec![],
            layer_config: Dictionary::new(),
            attachments: vec![],
        }
    }
}

impl Builder {
    /// Copies pages, in the given order; a page listed twice becomes two pages. Returns where the
    /// copied pages start.
    pub fn append(&mut self, source: &Source, wanted: &[usize]) -> Result<usize> {
        let (src, start) = (&source.pdf.doc, self.pages.len());
        // Every page of the source is known upfront: links to pages left behind become null instead
        // of dragging the whole document along.
        let mut map: HashMap<ObjectId, Object> = source.pdf.pages.iter().map(|id| (*id, Object::Null)).collect();
        let mut first_copy: HashMap<usize, ObjectId> = HashMap::new();
        for &index in wanted {
            let old = *source.pdf.pages.get(index).ok_or_else(|| Error::internal("page index out of range"))?;
            first_copy.entry(index).or_insert_with(|| {
                let new = self.doc.new_object_id();
                map.insert(old, new.into());
                new
            });
        }

        let (roots, kept_fields) = form_fields(source, first_copy.keys().copied());
        let mut copier = Copier { src, dst: &mut self.doc, map, queue: vec![], kept_fields };
        let mut indexes: Vec<usize> = first_copy.keys().copied().collect();
        indexes.sort_unstable();
        for index in indexes {
            let page = source.pdf.page(index)?;
            let mut copy = Dictionary::new();
            for (key, value) in page.iter() {
                // Article threads and the tag tree span the document and do not survive the move.
                if !matches!(key.as_slice(), b"Parent" | b"B" | b"StructParents" | b"Annots") {
                    let value = copier.copy(value);
                    copy.set(key.clone(), value);
                }
            }
            let annots = get_array(src, page, b"Annots").unwrap_or_default();
            let annots: Vec<Object> = annots.iter().filter_map(|a| copier.annotation(source, a, &first_copy)).collect();
            if !annots.is_empty() {
                copy.set("Annots", annots);
            }
            copy.set("Parent", self.root);
            copier.dst.objects.insert(first_copy[&index], copy.into());
        }
        let fields: Vec<Object> = roots.into_iter().map(|id| copier.reference(id)).collect();
        let form = catalog(src).and_then(|c| get_dict(src, c, b"AcroForm")).filter(|_| !fields.is_empty());
        let form = form.map(|f| {
            let mut settings = Dictionary::new();
            for key in [&b"DR"[..], b"DA", b"Q", b"NeedAppearances"] {
                if let Some(value) = get(src, f, key) {
                    settings.set(key, copier.copy(value));
                }
            }
            settings
        });
        let layers = catalog(src).and_then(|c| get_dict(src, c, b"OCProperties"));
        let layers = layers.map(|l| {
            let groups = get(src, l, b"OCGs").map(|g| copier.copy(g));
            (groups, get_dict(src, l, b"D").map(|d| copier.copy_dict(d)))
        });
        copier.run();

        if let Some(settings) = form {
            self.add_fields(fields, settings);
        }
        if let Some((groups, config)) = layers {
            self.add_layers(groups, config.unwrap_or_default());
        }
        let mut used = HashSet::new();
        for index in wanted {
            let id = first_copy[index];
            if used.insert(id) {
                self.pages.push(id);
            } else {
                let copy = self.doc.get_dictionary(id).cloned().unwrap_or_default();
                let copy = self.doc.add_object(copy);
                self.pages.push(copy);
            }
        }
        Ok(start)
    }

    pub fn blank(&mut self, width: f64, height: f64) {
        let mut page = Dictionary::new();
        page.set("Type", "Page");
        page.set("Parent", self.root);
        page.set("MediaBox", page_rect(width, height));
        page.set("Resources", Dictionary::new());
        let id = self.doc.add_object(page);
        self.pages.push(id);
    }

    /// Adds a page made from scratch.
    pub fn draw(&mut self, width: f64, height: f64, resources: Dictionary, content: Stream) {
        self.blank(width, height);
        let content = self.doc.add_object(content);
        if let Some(page) = self.pages.last().and_then(|id| self.doc.get_dictionary_mut(*id).ok()) {
            page.set("Resources", resources);
            page.set("Contents", content);
        }
    }

    /// Bookmarks of the source that lead to pages just appended from it, starting at `start`.
    pub fn keep_bookmarks(&mut self, source: &Source, wanted: &[usize], start: usize) {
        let mut position = HashMap::new();
        for (i, index) in wanted.iter().enumerate() {
            position.entry(*index).or_insert(start + i);
        }
        self.bookmarks.extend(outline::remap(source.bookmarks.clone(), &|page| position.get(&page).copied()));
    }

    /// Carries over what belongs to the document as a whole: properties, language, attachments.
    pub fn describe_like(&mut self, source: &Source, attachments: bool) {
        let src = &source.pdf.doc;
        let map = source.pdf.pages.iter().map(|id| (*id, Object::Null)).collect();
        let mut copier = Copier { src, dst: &mut self.doc, map, queue: vec![], kept_fields: HashSet::new() };
        if let Some(info) = get_dict(src, &src.trailer, b"Info") {
            let info = copier.copy_dict(info);
            let id = copier.dst.add_object(info);
            copier.dst.trailer.set("Info", id);
        }
        let mut kept = Dictionary::new();
        for key in [&b"Lang"[..], b"ViewerPreferences", b"PageLayout", b"OutputIntents", b"Metadata"] {
            if let Some(value) = catalog(src).and_then(|c| c.get(key).ok()) {
                kept.set(key, copier.copy(value));
            }
        }
        if attachments {
            self.attachments.extend(copier.attachments());
        }
        copier.run();
        kept.set("Type", "Catalog");
        let id = self.doc.add_object(kept);
        self.doc.trailer.set("Root", id);
    }

    pub fn add_attachments(&mut self, source: &Source) {
        let src = &source.pdf.doc;
        let map = source.pdf.pages.iter().map(|id| (*id, Object::Null)).collect();
        let mut copier = Copier { src, dst: &mut self.doc, map, queue: vec![], kept_fields: HashSet::new() };
        self.attachments.extend(copier.attachments());
        copier.run();
    }

    fn add_fields(&mut self, fields: Vec<Object>, settings: Dictionary) {
        for field in &fields {
            // Fields with the same name share one value, which would tie unrelated files together.
            let Ok(id) = field.as_reference() else { continue };
            let Some(name) = self.doc.get_dictionary(id).ok().and_then(|f| get_text(&self.doc, f, b"T")) else { continue };
            let unique = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name}_{n}") });
            let unique = unique.take(1_000_000).find(|n| !self.field_names.contains(n)).unwrap_or_default();
            if unique != name
                && let Ok(field) = self.doc.get_dictionary_mut(id)
            {
                field.set("T", lopdf::text_string(&unique));
            }
            self.field_names.insert(unique);
        }
        self.fields.extend(fields);
        for (key, value) in settings {
            match (key.as_slice(), value) {
                // Font names are usually the same few; on a clash the first file wins.
                (b"DR", Object::Dictionary(new)) => {
                    let mut all = self.form.get(b"DR").and_then(Object::as_dict).cloned().unwrap_or_default();
                    for (kind, entries) in new {
                        let mut merged = as_dict(deref(&self.doc, &entries)).cloned().unwrap_or_default();
                        for (name, old) in get_dict(&self.doc, &all, &kind).into_iter().flatten() {
                            merged.set(name.clone(), old.clone());
                        }
                        all.set(kind, merged);
                    }
                    self.form.set("DR", all);
                }
                (b"NeedAppearances", Object::Boolean(false)) => {}
                (b"NeedAppearances", value) => self.form.set("NeedAppearances", value),
                (_, value) if !self.form.has(&key) => self.form.set(key, value),
                _ => {}
            }
        }
    }

    fn add_layers(&mut self, groups: Option<Object>, config: Dictionary) {
        if let Some(Object::Array(groups)) = groups {
            self.layers.extend(groups);
        }
        for (key, value) in config {
            let merged = match (self.layer_config.get(&key), value) {
                (Ok(Object::Array(old)), Object::Array(new)) => Object::Array([old.clone(), new].concat()),
                (Ok(_), _) => continue,
                (Err(_), value) => value,
            };
            self.layer_config.set(key, merged);
        }
    }

    pub fn finish(mut self) -> Result<Document> {
        set_page_tree(&mut self.doc, self.root, &self.pages)?;
        let outlines = outline::write(&mut self.doc, &self.bookmarks, &self.pages);
        let mut extra = Dictionary::new();
        if let Some(id) = outlines {
            extra.set("Outlines", id);
        }
        if !self.fields.is_empty() {
            self.form.set("Fields", self.fields);
            extra.set("AcroForm", self.doc.add_object(self.form));
        }
        if !self.layers.is_empty() {
            let mut layers = Dictionary::new();
            layers.set("OCGs", self.layers);
            layers.set("D", self.layer_config);
            extra.set("OCProperties", layers);
        }
        if !self.attachments.is_empty() {
            // Name trees must be sorted; files with the same name need different keys.
            self.attachments.sort_by(|a, b| a.0.cmp(&b.0));
            let mut names: Vec<Object> = vec![];
            let mut previous = vec![];
            for (n, (mut key, file)) in self.attachments.into_iter().enumerate() {
                if key == previous {
                    key.extend(format!("\0{n:06}").bytes());
                } else {
                    previous.clone_from(&key);
                }
                names.push(Object::string_literal(key));
                names.push(file);
            }
            let (mut tree, mut all) = (Dictionary::new(), Dictionary::new());
            tree.set("Names", names);
            all.set("EmbeddedFiles", tree);
            extra.set("Names", all);
        }
        let catalog = self.doc.catalog_mut().map_err(map_err)?;
        for (key, value) in extra {
            catalog.set(key, value);
        }
        Ok(self.doc)
    }
}

/// The top-level form fields behind the widgets of the given pages, and every field that leads to
/// one of those widgets. Forms often hang all fields of all pages under a single root.
fn form_fields(source: &Source, pages: impl Iterator<Item = usize>) -> (Vec<ObjectId>, HashSet<ObjectId>) {
    let doc = &source.pdf.doc;
    let (mut roots, mut kept, mut seen) = (vec![], HashSet::new(), HashSet::new());
    if catalog(doc).is_none_or(|c| get_dict(doc, c, b"AcroForm").is_none()) {
        return (roots, kept);
    }
    let mut pages: Vec<usize> = pages.collect();
    pages.sort_unstable();
    for page in pages.into_iter().filter_map(|i| source.pdf.page(i).ok()) {
        for annot in get_array(doc, page, b"Annots").unwrap_or_default() {
            let Ok(mut id) = annot.as_reference() else { continue };
            let Ok(mut field) = doc.get_dictionary(id) else { continue };
            if get_name(doc, field, b"Subtype") != Some(b"Widget") {
                continue;
            }
            for _ in 0..MAX_DEPTH {
                kept.insert(id);
                let Ok(parent) = field.get(b"Parent").and_then(Object::as_reference) else { break };
                let Ok(dict) = doc.get_dictionary(parent) else { break };
                (id, field) = (parent, dict);
            }
            if seen.insert(id) {
                roots.push(id);
            }
        }
    }
    (roots, kept)
}

/// Copies objects between documents, following references without recursion.
struct Copier<'a> {
    src: &'a Document,
    dst: &'a mut Document,
    /// What each source object became.
    map: HashMap<ObjectId, Object>,
    queue: Vec<(ObjectId, ObjectId)>,
    kept_fields: HashSet<ObjectId>,
}

impl Copier<'_> {
    fn reference(&mut self, id: ObjectId) -> Object {
        if let Some(done) = self.map.get(&id) {
            return done.clone();
        }
        let copy = match self.src.dereference(&Object::Reference(id)) {
            Ok((Some(last), _)) if last != id => self.reference(last),
            // Pages are all in the map already; these would pull in the rest of the document.
            Ok((_, Object::Dictionary(d))) if in_page_tree(d) => Object::Null,
            Ok((_, target)) if !target.is_null() => {
                let new = self.dst.new_object_id();
                self.queue.push((id, new));
                new.into()
            }
            _ => Object::Null,
        };
        self.map.insert(id, copy.clone());
        copy
    }

    /// Nesting is bounded by the parser.
    fn copy(&mut self, obj: &Object) -> Object {
        match obj {
            Object::Reference(id) => self.reference(*id),
            Object::Array(a) => Object::Array(a.iter().map(|o| self.copy(o)).collect()),
            Object::Dictionary(d) => Object::Dictionary(self.copy_dict(d)),
            Object::Stream(s) => {
                let dict = self.copy_dict(&s.dict);
                let mut copy = Stream::new(dict, s.content.clone());
                copy.allows_compression = s.allows_compression;
                Object::Stream(copy)
            }
            other => other.clone(),
        }
    }

    fn copy_dict(&mut self, dict: &Dictionary) -> Dictionary {
        let mut copy = Dictionary::new();
        for (key, value) in dict.iter() {
            copy.set(key.clone(), self.copy(value));
        }
        copy
    }

    /// `None` for links to pages that are not part of the result.
    fn annotation(&mut self, source: &Source, annot: &Object, pages: &HashMap<usize, ObjectId>) -> Option<Object> {
        let dict = as_dict(deref(self.src, annot))?;
        if get_name(self.src, dict, b"Subtype") != Some(b"Link") {
            return Some(self.copy(annot));
        }
        let Some(target) = source.targets.of_action(self.src, dict) else { return Some(self.copy(annot)) };
        let target = target?;
        let page = *pages.get(&target.page)?;
        // Named destinations are spelled out, so the result needs no name table and names used by
        // two merged files cannot clash.
        let mut link = dict.clone();
        link.remove(b"A");
        link.remove(b"Dest");
        link.remove(b"StructParent");
        let mut link = self.copy_dict(&link);
        link.set("Dest", destination(page, &target.view));
        Some(self.dst.add_object(link).into())
    }

    fn attachments(&mut self) -> Vec<(Vec<u8>, Object)> {
        let names = catalog(self.src).and_then(|c| get_dict(self.src, c, b"Names"));
        let files = names.and_then(|n| get_dict(self.src, n, b"EmbeddedFiles"));
        let files = files.map(|f| name_tree(self.src, f)).unwrap_or_default();
        files.into_iter().map(|(name, file)| (name, self.copy(&file))).collect()
    }

    /// Copies everything referenced so far, and what that references in turn.
    fn run(&mut self) {
        while let Some((old, new)) = self.queue.pop() {
            let Ok(object) = self.src.get_object(old) else { continue };
            let copy = match object {
                Object::Dictionary(field) if self.kept_fields.contains(&old) && field.has(b"Kids") => {
                    let kids = get_array(self.src, field, b"Kids").unwrap_or_default();
                    let kept = |k: &&Object| k.as_reference().is_ok_and(|id| self.kept_fields.contains(&id));
                    let mut field = field.clone();
                    field.set("Kids", kids.iter().filter(kept).cloned().collect::<Vec<_>>());
                    self.copy(&Object::Dictionary(field))
                }
                other => self.copy(other),
            };
            self.dst.objects.insert(new, copy);
        }
    }
}
