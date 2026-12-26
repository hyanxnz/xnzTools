//! Runs tools through the registry, the way the engine does, and checks what is inside the results.

mod compose;
mod convert;
mod design;
mod geometry;
mod locales;
mod metadata;
mod shell;

use crate::anim::{AnimSettings, AnimWriter};
use crate::decode::Source;
use crate::format::Format;
use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::Value;
use std::path::{Path, PathBuf};
use xnz_core::registry::Runner;
use xnz_core::*;

pub struct Lab {
    pub dir: tempfile::TempDir,
    env: Env,
    registry: Registry,
}

impl Lab {
    pub fn new() -> Self {
        let mut registry = Registry::default();
        crate::register(&mut registry);
        // Spaces, accents and emoji in every path of every test.
        let dir = tempfile::Builder::new().prefix("xnz ação 🎨 ").tempdir().unwrap();
        std::fs::create_dir(dir.path().join("out")).unwrap();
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
    pub fn save(&self, name: &str, img: &DynamicImage) -> PathBuf {
        let p = self.path(name);
        img.save(&p).unwrap();
        p
    }
    pub fn try_run(&self, tool: &str, inputs: &[&Path], params: Value) -> Result<Outcome> {
        let def = self.registry.get(tool)?;
        let params = Params::resolve(&def.spec.params, params.as_object().unwrap())?;
        let ctx = Ctx::standalone(&self.env, &self.path("out"), "saída");
        match def.runner {
            Runner::Each(f) => f(&ctx, inputs[0], &params),
            Runner::Collect(f) => f(&ctx, &inputs.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>(), &params),
            _ => panic!("{tool} does not run on files"),
        }
    }
    /// Runs a tool expected to give exactly one file and returns its path and bytes.
    pub fn run(&self, tool: &str, input: &Path, params: Value) -> (PathBuf, Vec<u8>, Option<&'static str>) {
        let out = self.try_run(tool, &[input], params).unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(out.outputs.len(), 1);
        let bytes = std::fs::read(&out.outputs[0]).unwrap();
        (out.outputs[0].clone(), bytes, out.note.map(|n| n.code))
    }
    pub fn call(&self, name: &str, args: Value) -> Result<Value> {
        self.registry.get_call(name)?(&CallCtx::standalone(&self.env), args)
    }
    pub fn fails(&self, tool: &str, input: &Path, params: Value) -> Error {
        self.try_run(tool, &[input], params).expect_err(tool)
    }
}

pub fn noise(x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

/// Smooth light, some texture and a few hard edges: compresses roughly like a photograph.
pub fn photo(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let wave = ((fx * 9.0).sin() * (fy * 7.0).cos() + 1.0) * 60.0;
        let grain = (noise(x, y) % 13) as f32;
        let edge = if ((x * 8 / w) + (y * 6 / h)) % 5 == 0 { 45.0 } else { 0.0 };
        let c = |k: f32| (wave * k + edge + grain + 40.0 * fx + 20.0 * fy).clamp(0.0, 255.0) as u8;
        Rgb([c(1.2), c(0.9), c(0.6)])
    })
}

/// A soft-edged disc on transparency.
pub fn sticker(size: u32) -> RgbaImage {
    let c = size as f32 / 2.0;
    RgbaImage::from_fn(size, size, |x, y| {
        let d = (x as f32 + 0.5 - c).hypot(y as f32 + 0.5 - c);
        let a = ((c * 0.8 - d) / (c * 0.1)).clamp(0.0, 1.0);
        Rgba([(x * 255 / size) as u8, (y * 255 / size) as u8, 160, (a * 255.0) as u8])
    })
}

pub fn open(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory(bytes).unwrap()
}

/// Mean absolute difference per channel.
pub fn difference(a: &DynamicImage, b: &DynamicImage) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let (a, b) = (a.to_rgba8(), b.to_rgba8());
    let sum: u64 = a.as_raw().iter().zip(b.as_raw()).map(|(x, y)| u64::from(x.abs_diff(*y))).sum();
    sum as f64 / a.as_raw().len() as f64
}

pub fn jpeg(img: RgbImage) -> Vec<u8> {
    crate::encode::encode(img.into(), Format::Jpeg, 92).unwrap()
}

pub fn png(img: impl Into<DynamicImage>) -> Vec<u8> {
    crate::encode::fast_png(&img.into()).unwrap()
}

/// Four quadrants of clearly different colors, starting top left and going clockwise.
pub fn quadrants(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| match (x * 2 < w, y * 2 < h) {
        (true, true) => Rgb([220, 20, 20]),
        (false, true) => Rgb([20, 200, 20]),
        (false, false) => Rgb([20, 20, 220]),
        (true, false) => Rgb([230, 220, 20]),
    })
}

/// Name of the quadrant color at a corner region of `img`: r, g, b or y.
pub fn corner(img: &DynamicImage, right: bool, bottom: bool) -> char {
    let at = |far: bool, len: u32| if far { len - len / 4 } else { len / 4 };
    let p = img.to_rgb8().get_pixel(at(right, img.width()), at(bottom, img.height())).0;
    match p.map(|v| v > 120) {
        [true, false, false] => 'r',
        [false, true, false] => 'g',
        [false, false, true] => 'b',
        [true, true, false] => 'y',
        _ => panic!("unexpected color {p:?}"),
    }
}

/// Corners clockwise from the top left.
pub fn corners(img: &DynamicImage) -> String {
    [(false, false), (true, false), (true, true), (false, true)].iter().map(|(r, b)| corner(img, *r, *b)).collect()
}

/// EXIF block with an orientation, a camera, a serial number and a place.
pub fn exif(orientation: u16) -> Vec<u8> {
    use ::exif::{Field, In, Rational, Tag, Value, experimental::Writer};
    let f = |tag, value| Field { tag, ifd_num: In::PRIMARY, value };
    let ascii = |s: &str| Value::Ascii(vec![s.as_bytes().to_vec()]);
    let r = |n: u32, d: u32| Rational { num: n, denom: d };
    let fields = [
        f(Tag::Orientation, Value::Short(vec![orientation])),
        f(Tag::Make, ascii("Câmera")),
        f(Tag::Model, ascii("Model X")),
        f(Tag::BodySerialNumber, ascii("SN-998877")),
        f(Tag::ExposureTime, Value::Rational(vec![r(1, 250)])),
        f(Tag::FNumber, Value::Rational(vec![r(28, 10)])),
        f(Tag::GPSLatitudeRef, ascii("S")),
        f(Tag::GPSLatitude, Value::Rational(vec![r(23, 1), r(33, 1), r(0, 1)])),
        f(Tag::GPSLongitudeRef, ascii("W")),
        f(Tag::GPSLongitude, Value::Rational(vec![r(46, 1), r(38, 1), r(0, 1)])),
    ];
    let mut w = Writer::new();
    fields.iter().for_each(|x| w.push_field(x));
    let mut out = std::io::Cursor::new(vec![]);
    w.write(&mut out, false).unwrap();
    out.into_inner()
}

/// Adds EXIF and an ICC profile to an encoded JPEG, PNG or WebP.
pub fn tag(bytes: Vec<u8>, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Vec<u8> {
    use img_parts::{DynImage, ImageEXIF, ImageICC};
    let mut img = DynImage::from_bytes(bytes.into()).unwrap().unwrap();
    img.set_exif(exif.map(Into::into));
    img.set_icc_profile(icc.map(Into::into));
    img.encoder().bytes().to_vec()
}

pub fn display_p3() -> Vec<u8> {
    moxcms::ColorProfile::new_display_p3().encode().unwrap()
}

/// Frames of an animation with their durations.
pub fn frames(path: &Path) -> Vec<(RgbaImage, u32)> {
    let src = Source::read(path).unwrap();
    let mut clip = crate::anim::Clip::open(&src).unwrap().expect("animated");
    let mut out = vec![];
    while let Some(f) = clip.next_frame().unwrap() {
        out.push(f);
    }
    out
}

/// A square moving over a colored background.
pub fn movie(format: Format, durations: &[u32]) -> Vec<u8> {
    let mut w = AnimWriter::new(format, 0, durations.len(), AnimSettings { lossless: true, ..AnimSettings::high() });
    for (i, ms) in durations.iter().enumerate() {
        w.push(movie_frame(i as u32), *ms).unwrap();
    }
    w.finish().unwrap()
}

pub fn movie_frame(i: u32) -> RgbaImage {
    RgbaImage::from_fn(96, 64, |x, y| {
        let inside = (i * 10..i * 10 + 20).contains(&x) && (20..40).contains(&y);
        if inside { Rgba([250, 240, 30, 255]) } else { Rgba([30, 60, 120, 255]) }
    })
}

/// Files that claim to be images and are not, or not entirely.
pub fn broken(lab: &Lab) -> Vec<PathBuf> {
    let good = jpeg(photo(64, 64));
    let mut huge = png(photo(8, 8));
    huge[16..24].copy_from_slice(&[0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff]);
    let crc = {
        let mut c = flate2::Crc::new();
        c.update(&huge[12..29]);
        c.sum().to_be_bytes()
    };
    huge[29..33].copy_from_slice(&crc);
    vec![
        lab.file("vazio.png", b""),
        lab.file("texto.jpg", b"this is not a picture"),
        lab.file("so cabecalho.jpg", &good[..30]),
        lab.file("gigante.png", huge),
        lab.file("curto.gif", b"GIF89a\xff\xff\xff\xff\x80\0\0"),
        lab.file("curto.webp", b"RIFF\xff\xff\xff\xffWEBPVP8X\x0a\0\0\0\x02\0\0\0\xff\xff\xff\xff\xff\xff"),
        lab.file("curto.heic", b"\0\0\0\x18ftypheic\0\0\0\0heicmif1\0\0\0\x08meta"),
        lab.file("curto.tif", b"II*\0\x08\0\0\0\xff\xff\0\0"),
        lab.file("curto.ico", b"\0\0\x01\0\xff\xff\0\0"),
    ]
}

/// Not part of the suite: `cargo test -p xnz-image speed -- --ignored --nocapture`, with optimizations on.
#[test]
#[ignore = "benchmark"]
fn speed() {
    use serde_json::json;
    let lab = Lab::new();
    let src = lab.file("12mp.jpg", jpeg(photo(4000, 3000)));
    println!("source: {} KB", std::fs::metadata(&src).unwrap().len() / 1000);
    let t = std::time::Instant::now();
    crate::decode::decode_path(&src).unwrap();
    println!("decode only: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    crate::thumbnail(&src, 256).unwrap();
    println!("thumbnail: {:?}", t.elapsed());
    for (tool, params) in [
        ("image.convert", json!({"format": "webp"})),
        ("image.convert", json!({"format": "jpg"})),
        ("image.convert", json!({"format": "png"})),
        ("image.convert", json!({"format": "avif"})),
        ("image.convert", json!({"format": "gif"})),
        ("image.compress", json!({})),
        ("image.compress", json!({"mode": "max_size", "max_size": "1MB"})),
        ("image.compress", json!({"mode": "max_size", "max_size": "300KB", "format": "webp"})),
        ("image.resize", json!({})),
        ("image.rotate", json!({"angle": 5})),
        ("image.colorblind", json!({})),
        ("image.adjust", json!({"contrast": 20, "sharpness": 30})),
        ("image.watermark", json!({"text": "Olá"})),
        ("image.strip", json!({})),
        ("image.canvas", json!({})),
    ] {
        let t = std::time::Instant::now();
        let (_, bytes, note) = lab.run(tool, &src, params.clone());
        println!("{tool} {params}: {:?}, {} KB {note:?}", t.elapsed(), bytes.len() / 1000);
    }
}
