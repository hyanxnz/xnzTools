//! Opening, walking and saving documents with `lopdf`.

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, Stream};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use xnz_core::{Ctx, Error, ErrorCode, Note, Outcome, Params, Result};

/// `lopdf` keeps byte offsets in 32 bits and the whole file in memory.
const MAX_FILE: u64 = 2 << 30;
/// Largest decoded stream any tool is willing to hold.
pub const MAX_STREAM: usize = 512 << 20;
/// How far chains of references, parents and nested names are followed.
pub const MAX_DEPTH: usize = 32;

/// An opened document whose page tree was flattened: every page is an indirect object that spells
/// out the attributes it used to inherit, so pages can be reordered and moved freely.
pub struct Pdf {
    pub doc: Document,
    pub pages: Vec<ObjectId>,
}

impl Pdf {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self> {
        Self::parse(&read(path)?, password)
    }

    pub fn parse(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        let password = password.filter(|p| !p.is_empty()).map(str::to_owned);
        let options = LoadOptions { password, max_decompressed_size: Some(MAX_STREAM), ..Default::default() };
        let mut doc = Document::load_mem_with_options(bytes, options).map_err(map_err)?;
        match doc.trailer.get(b"Encrypt") {
            Ok(Object::Dictionary(_)) => return Err(Error::unsupported("inline encryption dictionary")),
            Ok(_) => return Err(Error::new(ErrorCode::PasswordRequired, "this PDF needs a password to be opened")),
            Err(_) => {}
        }
        let pages = flatten_pages(&mut doc)?;
        Ok(Self { doc, pages })
    }

    /// Opens a tool's input using its `password` parameter.
    pub fn input(ctx: &Ctx, path: &Path, p: &Params) -> Result<Self> {
        let pdf = Self::open(path, p.opt_str("password"))?;
        ctx.check()?;
        Ok(pdf)
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        save(&mut self.doc, path)
    }

    /// Delivers the document as the tool's single result.
    pub fn deliver(mut self, ctx: &Ctx) -> Result<Outcome> {
        let out = ctx.output("pdf");
        self.save(&out)?;
        Ok(self.noted(Outcome::file(out)))
    }

    pub fn noted(&self, outcome: Outcome) -> Outcome {
        note_decrypted(outcome, self.doc.was_encrypted())
    }

    pub fn page(&self, index: usize) -> Result<&Dictionary> {
        let id = self.pages.get(index).ok_or_else(|| Error::input(format!("page {} does not exist", index + 1)))?;
        self.doc.get_dictionary(*id).map_err(map_err)
    }

    pub fn page_mut(&mut self, index: usize) -> Result<&mut Dictionary> {
        let id = self.pages.get(index).ok_or_else(|| Error::input(format!("page {} does not exist", index + 1)))?;
        self.doc.get_dictionary_mut(*id).map_err(map_err)
    }

    /// The decoded content of a page, its streams joined by line breaks.
    pub fn content(&self, index: usize) -> Result<Vec<u8>> {
        let mut out = vec![];
        for id in content_ids(&self.doc, self.page(index)?) {
            if let Ok(stream) = self.doc.get_object(id).and_then(Object::as_stream) {
                out.extend(plain(stream)?);
                out.push(b'\n');
            }
            if out.len() > MAX_STREAM {
                return Err(too_large("page content"));
            }
        }
        Ok(out)
    }
}

/// Results are written without encryption; say so when the source had it.
pub fn note_decrypted(outcome: Outcome, was_encrypted: bool) -> Outcome {
    if was_encrypted { outcome.with_note(Note::new("protection_removed")) } else { outcome }
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    let len = std::fs::metadata(path)?.len();
    if len > MAX_FILE {
        return Err(too_large("file"));
    }
    let bytes = std::fs::read(path)?;
    if memchr::memmem::find(&bytes, b"%PDF-").is_none() {
        return Err(Error::corrupt("not a PDF file"));
    }
    Ok(bytes)
}

pub fn too_large(what: &str) -> Error {
    Error::new(ErrorCode::TooLarge, format!("{what} is too large"))
}

pub fn map_err(e: lopdf::Error) -> Error {
    use lopdf::encryption::DecryptionError as D;
    use lopdf::{DecompressError, Error as E};
    match e {
        E::InvalidPassword | E::Decryption(D::IncorrectPassword) => Error::new(ErrorCode::WrongPassword, "wrong password"),
        E::Decryption(D::UnsupportedEncryption | D::UnsupportedVersion | D::UnsupportedRevision)
        | E::UnsupportedSecurityHandler(_) => Error::unsupported("encryption method"),
        E::Decompress(DecompressError::MemoryLimitExceeded { .. }) => too_large("a compressed stream"),
        E::IO(e) => e.into(),
        e => Error::corrupt(e),
    }
}

/// Decoded bytes of a stream, within [`MAX_STREAM`].
pub fn plain(stream: &Stream) -> Result<Vec<u8>> {
    stream.get_plain_content_with_limit(MAX_STREAM).map_err(map_err)
}

/// Follows references; dangling ones and cycles read as null.
pub fn deref<'a>(doc: &'a Document, obj: &'a Object) -> &'a Object {
    static NULL: Object = Object::Null;
    doc.dereference(obj).map_or(&NULL, |(_, o)| o)
}

pub fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    dict.get(key).ok().map(|o| deref(doc, o)).filter(|o| !o.is_null())
}

/// A dictionary value; streams count as their dictionary.
pub fn get_dict<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    get(doc, dict, key).and_then(as_dict)
}

pub fn as_dict(obj: &Object) -> Option<&Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub fn get_array<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a [Object]> {
    get(doc, dict, key)?.as_array().ok().map(Vec::as_slice)
}

pub fn get_name<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    get(doc, dict, key)?.as_name().ok()
}

pub fn get_f64(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<f64> {
    number(get(doc, dict, key)?)
}

pub fn get_int(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<i64> {
    get_f64(doc, dict, key).map(|v| v as i64)
}

pub fn get_text(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<String> {
    let text = lopdf::decode_text_string(get(doc, dict, key)?).ok()?;
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn number(obj: &Object) -> Option<f64> {
    obj.as_float_f64().ok().filter(|v| v.is_finite())
}

pub fn numbers(doc: &Document, objects: &[Object]) -> Option<Vec<f64>> {
    objects.iter().map(|o| number(deref(doc, o))).collect()
}

pub fn catalog(doc: &Document) -> Option<&Dictionary> {
    get_dict(doc, &doc.trailer, b"Root")
}

/// Whether an object is a page or one of the nodes above pages.
pub fn in_page_tree(dict: &Dictionary) -> bool {
    dict.has_type(b"Page") || dict.has_type(b"Pages") || dict.has_type(b"Catalog")
}

/// Streams that make up a page's content, in order.
pub fn content_ids(doc: &Document, page: &Dictionary) -> Vec<ObjectId> {
    match page.get(b"Contents") {
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            Ok(Object::Stream(_)) => vec![*id],
            _ => vec![],
        },
        Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
        _ => vec![],
    }
}

/// Normalized `[x0, y0, x1, y1]`, or `None` when it is malformed or has no area.
pub fn rect(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<[f64; 4]> {
    let v = numbers(doc, get_array(doc, dict, key)?)?;
    let [a, b, c, d] = v[..] else { return None };
    let r = [a.min(c), b.min(d), a.max(c), b.max(d)];
    (r[2] - r[0] >= 1.0 && r[3] - r[1] >= 1.0 && r.iter().all(|v| v.abs() < 1e7)).then_some(r)
}

pub fn rect_object(r: [f64; 4]) -> Object {
    Object::Array(r.iter().map(|v| real(*v)).collect())
}

/// Integers stay integers and reals keep four decimals: enough for print, and compact.
pub fn real(v: f64) -> Object {
    let v = (v * 1e4).round() / 1e4;
    if v.fract() == 0.0 && v.abs() < 1e15 { Object::Integer(v as i64) } else { Object::Real(v) }
}

const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
pub const A4: [f64; 4] = [0.0, 0.0, 595.276, 841.89];

/// Rewrites the page tree as a single node. Follows the same leniency rules as `hayro`, which
/// renders the thumbnails, so both agree on which page is number N.
fn flatten_pages(doc: &mut Document) -> Result<Vec<ObjectId>> {
    enum Kid {
        Id(ObjectId),
        Direct(Dictionary),
    }
    let mut found: Vec<(Kid, [Option<Object>; 4])> = vec![];
    let root = catalog(doc).and_then(|c| c.get(b"Pages").ok());
    if let Some(root) = root.and_then(|r| as_dict(deref(doc, r))) {
        let mut visited = HashSet::new();
        let inherit = |node: &Dictionary, from: &[Option<Object>; 4]| {
            std::array::from_fn(|i| node.get(INHERITED[i]).ok().cloned().or_else(|| from[i].clone()))
        };
        let kids = |node: &Dictionary| get_array(doc, node, b"Kids").map(|k| k.iter().rev().cloned().collect::<Vec<_>>());
        let none = [None, None, None, None];
        let mut stack: Vec<(Vec<Object>, [Option<Object>; 4])> = vec![(kids(root).unwrap_or_default(), inherit(root, &none))];
        while let Some((pending, inherited)) = stack.last_mut() {
            let Some(kid) = pending.pop() else {
                stack.pop();
                continue;
            };
            if let Object::Reference(id) = kid
                && !visited.insert(id)
            {
                continue;
            }
            let Some(node) = deref(doc, &kid).as_dict().ok() else { continue };
            let attributes = inherit(node, inherited);
            if get_name(doc, node, b"Type") == Some(b"Pages") {
                if let Some(kids) = kids(node) {
                    stack.push((kids, attributes));
                }
            } else {
                let kid = kid.as_reference().map_or_else(|_| Kid::Direct(node.clone()), Kid::Id);
                found.push((kid, attributes));
            }
        }
    }
    if found.is_empty() {
        // A damaged tree, but the pages may still be there.
        let is_page = |o: &Object| o.as_dict().is_ok_and(|d| d.has_type(b"Page") && d.has(b"Contents"));
        found.extend(doc.objects.iter().filter(|(_, o)| is_page(o)).map(|(id, _)| (Kid::Id(*id), [const { None }; 4])));
    }
    if found.is_empty() {
        return Err(Error::corrupt("the PDF has no pages"));
    }

    let root_id = doc.new_object_id();
    let mut ids = Vec::with_capacity(found.len());
    for (kid, attributes) in found {
        let (id, mut page) = match kid {
            // An alias (a reference to a reference) becomes a page of its own.
            Kid::Id(id) => match doc.get_object(id) {
                Ok(Object::Dictionary(d)) => (id, d.clone()),
                Ok(other) => {
                    let page = deref(doc, other).as_dict().cloned().unwrap_or_default();
                    (doc.new_object_id(), page)
                }
                Err(_) => continue,
            },
            Kid::Direct(d) => (doc.new_object_id(), d),
        };
        for (key, value) in INHERITED.iter().zip(attributes) {
            if let Some(value) = value {
                page.set(*key, value);
            }
        }
        if rect(doc, &page, b"MediaBox").is_none() {
            page.set("MediaBox", rect_object(A4));
        }
        if !page.has(b"Resources") {
            page.set("Resources", Dictionary::new());
        }
        page.set("Type", "Page");
        page.set("Parent", root_id);
        doc.objects.insert(id, page.into());
        ids.push(id);
    }
    set_page_tree(doc, root_id, &ids)?;
    Ok(ids)
}

/// Points the catalog at a flat page tree made of `pages`.
pub fn set_page_tree(doc: &mut Document, root_id: ObjectId, pages: &[ObjectId]) -> Result<()> {
    let mut root = Dictionary::new();
    root.set("Type", "Pages");
    root.set("Count", pages.len() as i64);
    root.set("Kids", pages.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>());
    doc.objects.insert(root_id, root.into());
    if doc.catalog().is_err() {
        let mut catalog = Dictionary::new();
        catalog.set("Type", "Catalog");
        let id = doc.add_object(catalog);
        doc.trailer.set("Root", id);
    }
    doc.catalog_mut().map_err(map_err)?.set("Pages", root_id);
    Ok(())
}

/// The document information dictionary, created when missing.
pub fn info_mut(doc: &mut Document) -> Result<&mut Dictionary> {
    let current = get_dict(doc, &doc.trailer, b"Info").cloned().unwrap_or_default();
    // Always a fresh object: /Info may be missing, direct, or shared with something else.
    let id = doc.add_object(current);
    doc.trailer.set("Info", id);
    doc.get_dictionary_mut(id).map_err(map_err)
}

/// Writes the document compactly, leaving out everything unreachable.
pub fn save(doc: &mut Document, path: &Path) -> Result<()> {
    let mut trailer = Dictionary::new();
    for key in [&b"Root"[..], b"Info", b"ID", b"Encrypt"] {
        if let Ok(v) = doc.trailer.get(key) {
            trailer.set(key, v.clone());
        }
    }
    doc.trailer = trailer;
    // The catalog may override the version in the header; keep only the higher of the two.
    if let Some(Object::Name(v)) = doc.catalog_mut().ok().and_then(|c| c.remove(b"Version"))
        && let Ok(v) = String::from_utf8(v)
        && v.len() == 3
        && v > doc.version
    {
        doc.version = v;
    }
    doc.prune_objects();
    let options = SaveOptions::builder().use_object_streams(true).use_xref_streams(true).compression_level(6).build();
    let mut file = BufWriter::new(File::create(path)?);
    doc.save_with_options(&mut file, options)?;
    file.flush()?;
    Ok(())
}

/// Gives objects consecutive numbers. Call on a pruned document; dangling references become null
/// so that they cannot end up pointing at an unrelated object.
pub fn renumber(doc: &mut Document) {
    let old = std::mem::take(&mut doc.objects);
    let map: HashMap<ObjectId, ObjectId> = old.keys().zip(1u32..).map(|(id, n)| (*id, (n, 0))).collect();
    doc.max_id = map.len() as u32;
    doc.objects = old.into_values().zip(1u32..).map(|(o, n)| ((n, 0), o)).collect();
    doc.traverse_objects(|o| {
        if let Object::Reference(id) = o {
            match map.get(id) {
                Some(new) => *id = *new,
                None => *o = Object::Null,
            }
        }
    });
}

/// A Flate-compressed stream, or a plain one when compression does not pay.
pub fn flate(dict: Dictionary, content: Vec<u8>) -> Stream {
    let mut stream = Stream::new(dict, content);
    // Failing to compress leaves the stream as it was, which is still valid.
    let _ = stream.compress();
    stream
}

/// Drops camera data and the like from embedded JPEGs.
pub fn shorten_jpeg_streams(doc: &mut Document) {
    for object in doc.objects.values_mut() {
        if let Object::Stream(s) = object
            && s.filters().is_ok_and(|f| f == [b"DCTDecode"])
            && let Some(jpeg) = crate::codec::bare_jpeg(&s.content)
        {
            s.set_content(jpeg.data);
        }
    }
}
