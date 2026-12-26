//! Runs tools through the registry, the way the engine does, then opens the results with `lopdf`
//! and draws them with `hayro` to check what is inside.

mod content;
mod hostile;
mod images;
mod locales;
mod marks;
mod pages;
mod protection;

use crate::doc::{Pdf, plain};
use image::RgbaImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use xnz_core::registry::Runner;
use xnz_core::*;

pub struct Lab {
    pub dir: tempfile::TempDir,
    env: Env,
    pub registry: Registry,
}

impl Lab {
    pub fn new() -> Self {
        let mut registry = Registry::default();
        crate::register(&mut registry);
        // Spaces, accents and emoji in every path of every test.
        let dir = tempfile::Builder::new().prefix("xnz ação 📄 ").tempdir().unwrap();
        Self { env: Env::at(dir.path()), dir, registry }
    }
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    pub fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let p = self.path(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
    pub fn save(&self, name: &str, mut doc: Document) -> PathBuf {
        let mut bytes = vec![];
        doc.save_to(&mut bytes).unwrap();
        self.file(name, bytes)
    }
    pub fn try_run(&self, tool: &str, inputs: &[&Path], params: Value) -> Result<Outcome> {
        let def = self.registry.get(tool)?;
        let params = Params::resolve(&def.spec.params, params.as_object().unwrap())?;
        // A folder per run, so that a result can be the input of the next one.
        let out = tempfile::Builder::new().prefix("saída ").tempdir_in(self.dir.path()).unwrap().keep();
        let ctx = Ctx::standalone(&self.env, &out, "saída");
        match def.runner {
            Runner::Each(f) => f(&ctx, inputs[0], &params),
            Runner::Collect(f) => f(&ctx, &inputs.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>(), &params),
            _ => panic!("{tool} does not run on files"),
        }
    }
    pub fn run_all(&self, tool: &str, inputs: &[&Path], params: Value) -> Outcome {
        self.try_run(tool, inputs, params).unwrap_or_else(|e| panic!("{tool}: {e}"))
    }
    /// Runs a tool expected to give exactly one file.
    pub fn run(&self, tool: &str, input: &Path, params: Value) -> PathBuf {
        let [path] = <[PathBuf; 1]>::try_from(self.run_all(tool, &[input], params).outputs).unwrap();
        path
    }
    pub fn fails(&self, tool: &str, input: &Path, params: Value) -> Error {
        self.try_run(tool, &[input], params).expect_err(tool)
    }
    pub fn info(&self, input: &Path) -> Value {
        self.run_all("pdf.info", &[input], json!({})).report.unwrap()
    }
    pub fn text(&self, input: &Path) -> String {
        std::fs::read_to_string(self.run("pdf.text", input, json!({}))).unwrap()
    }
}

pub const RED: [u8; 3] = [255, 0, 0];
pub const GREEN: [u8; 3] = [0, 255, 0];
pub const BLUE: [u8; 3] = [0, 0, 255];
pub const WHITE: [u8; 3] = [255, 255, 255];
pub const BLACK: [u8; 3] = [0, 0, 0];

/// A document whose pages inherit everything they can: 200 x 300 points, Helvetica as `/F`.
pub struct Book {
    pub doc: Document,
    pub root: ObjectId,
    pub pages: Vec<ObjectId>,
}

impl Book {
    pub fn new() -> Self {
        let mut doc = Document::with_version("1.5");
        let root = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
        });
        let node = dictionary! {
            "Type" => "Pages",
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 300.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F" => font } },
        };
        doc.objects.insert(root, node.into());
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
        doc.trailer.set("Root", catalog);
        Self { doc, root, pages: vec![] }
    }
    pub fn page(mut self, content: &[u8], extra: Dictionary) -> Self {
        let content = self.doc.add_object(Stream::new(Dictionary::new(), content.to_vec()));
        let mut page = dictionary! { "Type" => "Page", "Parent" => self.root, "Contents" => content };
        for (key, value) in extra {
            page.set(key, value);
        }
        self.pages.push(self.doc.add_object(page));
        self
    }
    /// A page with a colored lower left quarter and a line of Latin-1 text above the middle.
    pub fn colored(self, color: [u8; 3], text: &str) -> Self {
        self.page(&swatch(color, text), Dictionary::new())
    }
    pub fn catalog(&mut self, key: &str, value: impl Into<Object>) {
        self.doc.catalog_mut().unwrap().set(key, value);
    }
    pub fn done(mut self) -> Document {
        let kids: Vec<Object> = self.pages.iter().map(|id| Object::Reference(*id)).collect();
        let root = self.doc.get_dictionary_mut(self.root).unwrap();
        root.set("Count", kids.len() as i64);
        root.set("Kids", kids);
        self.doc
    }
}

pub fn swatch(color: [u8; 3], text: &str) -> Vec<u8> {
    let [r, g, b] = color.map(|c| f64::from(c) / 255.0);
    let mut out = format!("{r} {g} {b} rg 0 0 100 150 re f 0 g BT /F 12 Tf 20 200 Td (").into_bytes();
    out.extend(crate::font::win_ansi(text).unwrap());
    out.extend(b") Tj ET");
    out
}

/// Red, green and blue pages with the texts "Página 1" to "Página 3".
pub fn rgb_book() -> Document {
    Book::new().colored(RED, "Página 1").colored(GREEN, "Página 2").colored(BLUE, "Página 3").done()
}

/// Renders a page so that one pixel is one point.
pub fn draw(path: &Path, page: usize) -> RgbaImage {
    let pdf = crate::view::load(path, None).unwrap();
    crate::view::render(crate::view::page(&pdf, page).unwrap(), &hayro::RenderCache::new(), 1.0).unwrap()
}

pub fn at(image: &RgbaImage, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.get_pixel(x, y).0;
    [r, g, b]
}

pub fn close(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

/// Color of the quarter that [`Book::colored`] paints, for every page of an unrotated document.
pub fn colors(path: &Path) -> Vec<[u8; 3]> {
    let count = crate::page_count(path, None).unwrap();
    (0..count).map(|i| draw(path, i)).map(|p| at(&p, 50, p.height() - 50)).collect()
}

/// Pixels darker than mid gray.
pub fn ink(image: &RgbaImage) -> usize {
    image.pixels().filter(|p| p.0[..3].iter().all(|c| *c < 128)).count()
}

pub fn open(path: &Path) -> Pdf {
    Pdf::open(path, None).unwrap()
}

/// Every image stream of a document.
pub fn image_streams(pdf: &Pdf) -> Vec<&Stream> {
    let streams = pdf.doc.objects.values().filter_map(|o| o.as_stream().ok());
    streams.filter(|s| s.dict.get(b"Subtype").is_ok_and(|t| t.as_name().is_ok_and(|n| n == b"Image"))).collect()
}

/// All decoded bytes of a file: objects with their streams, to search for leftovers.
pub fn everything(path: &Path) -> Vec<u8> {
    let pdf = open(path);
    let mut out = std::fs::read(path).unwrap();
    for object in pdf.doc.objects.values() {
        out.extend(format!("{object:?}").into_bytes());
        if let Object::Stream(s) = object {
            out.extend(plain(s).unwrap_or_default());
        }
    }
    out
}

pub fn contains(haystack: &[u8], needle: &str) -> bool {
    memchr::memmem::find(haystack, needle.as_bytes()).is_some()
}
