//! Reading documents with `hayro`: rendering, and walking what each page draws.

use crate::doc::{MAX_STREAM, map_err, read, too_large};
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings,
    SoftMask, interpret_page,
};
use hayro::hayro_syntax::object::{Object, Stream};
use hayro::hayro_syntax::page::{Page, Rotation};
use hayro::hayro_syntax::{DecryptionError, Filter, LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Rect};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use image::RgbaImage;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use xnz_core::{Error, ErrorCode, Result};

/// Images above this many pixels are refused: a few bytes can claim any dimensions.
const MAX_IMAGE_PIXELS: u64 = 400_000_000;
/// Nothing compresses better than about 1000:1 (Flate) or 2700:1 (LZW), so anything shorter than
/// this cannot expand past [`MAX_STREAM`] in one step.
const SUSPICIOUS: usize = MAX_STREAM / 2_800;

/// Runs code that walks untrusted structures inside a parser we do not control.
pub fn shielded<T>(f: impl FnOnce() -> T) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| Error::corrupt("the PDF could not be interpreted"))
}

pub fn load(path: &Path, password: Option<&str>) -> Result<Pdf> {
    parse(read(path)?, password)
}

pub fn parse(bytes: Vec<u8>, password: Option<&str>) -> Result<Pdf> {
    check_object_streams(&bytes)?;
    let password = password.unwrap_or_default();
    let pdf = shielded(|| Pdf::new_with_password(bytes, password))?.map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) if password.is_empty() => {
            Error::new(ErrorCode::PasswordRequired, "this PDF needs a password to be opened")
        }
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Error::new(ErrorCode::WrongPassword, "wrong password"),
        LoadPdfError::Decryption(DecryptionError::UnsupportedAlgorithm) => Error::unsupported("encryption method"),
        LoadPdfError::Decryption(DecryptionError::InvalidEncryption) => Error::corrupt("invalid encryption settings"),
        LoadPdfError::Invalid => Error::corrupt("not a readable PDF"),
    })?;
    shielded(|| check_objects(&pdf))??;
    if shielded(|| pdf.pages().is_empty())? {
        return Err(Error::corrupt("the PDF has no pages"));
    }
    Ok(pdf)
}

/// `hayro` decodes streams without a size limit, so oversized ones have to be found beforehand.
/// Streams that hold other objects are decoded as soon as the file is opened: look at the raw bytes.
fn check_object_streams(bytes: &[u8]) -> Result<()> {
    use memchr::memmem::{Finder, find, rfind};
    let end = Finder::new("endstream");
    for at in memchr::memmem::find_iter(bytes, "stream") {
        let before = &bytes[at.saturating_sub(1024)..at];
        let dict = &before[rfind(before, b"obj").unwrap_or(0)..];
        if find(dict, b"/ObjStm").is_none() && find(dict, b"/XRef").is_none() {
            continue;
        }
        let data = &bytes[at + 6..];
        let data = &data[data.iter().position(|b| !matches!(b, b'\r' | b'\n')).unwrap_or(0)..];
        let len = end.find(data).unwrap_or(data.len());
        check_expansion(&data[..len], &["FlateDecode"])?;
    }
    Ok(())
}

fn check_objects(pdf: &Pdf) -> Result<()> {
    for object in pdf.objects() {
        let Object::Stream(stream) = object else { continue };
        let dict = stream.dict();
        let side = |long: &str, short: &str| dict.get::<u32>(long).or_else(|| dict.get::<u32>(short)).map_or(0, u64::from);
        if side("Width", "W") * side("Height", "H") > MAX_IMAGE_PIXELS {
            return Err(too_large("an image"));
        }
        let names: Vec<&str> = stream
            .filters()
            .iter()
            .map_while(|f| match f {
                Filter::AsciiHexDecode => Some("ASCIIHexDecode"),
                Filter::Ascii85Decode => Some("ASCII85Decode"),
                Filter::LzwDecode => Some("LZWDecode"),
                Filter::FlateDecode => Some("FlateDecode"),
                Filter::RunLengthDecode => Some("RunLengthDecode"),
                _ => None,
            })
            .collect();
        let expanding = names.iter().filter(|n| !n.starts_with("ASCII")).count();
        if expanding > 0 {
            let data = stream.raw_data();
            if expanding > 1 || data.len() >= SUSPICIOUS {
                check_expansion(&data, &names)?;
            }
        }
    }
    Ok(())
}

fn check_expansion(data: &[u8], filters: &[&str]) -> Result<()> {
    if data.len() < SUSPICIOUS && filters.len() < 2 {
        return Ok(());
    }
    let mut dict = lopdf::Dictionary::new();
    dict.set("Filter", filters.iter().map(|f| lopdf::Object::from(*f)).collect::<Vec<_>>());
    match lopdf::Stream::new(dict, data.to_vec()).decompressed_content_with_limit(MAX_STREAM) {
        Err(e @ lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. })) => Err(map_err(e)),
        // Damaged data is the reader's problem; only the size matters here.
        _ => Ok(()),
    }
}

#[derive(PartialEq)]
struct Key {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    password: String,
}

/// The documents looked at most recently, so that drawing a hundred thumbnails parses once.
static RECENT: Mutex<Vec<(Key, Arc<Pdf>)>> = Mutex::new(vec![]);
const MAX_RECENT: usize = 3;
/// Larger files are parsed every time rather than kept in memory after their screen is closed.
const MAX_RECENT_BYTES: u64 = 256 << 20;

fn load_cached(path: &Path, password: Option<&str>) -> Result<Arc<Pdf>> {
    let meta = std::fs::metadata(path)?;
    let password_text = password.unwrap_or_default().to_owned();
    let key = Key { path: path.into(), modified: meta.modified().ok(), len: meta.len(), password: password_text };
    let recent = || RECENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    {
        let mut recent = recent();
        if let Some(at) = recent.iter().position(|(k, _)| *k == key) {
            let hit = recent.remove(at);
            let pdf = hit.1.clone();
            recent.push(hit);
            return Ok(pdf);
        }
    }
    let pdf = Arc::new(load(path, password)?);
    if key.len <= MAX_RECENT_BYTES {
        let mut recent = recent();
        recent.retain(|(k, _)| k.path != key.path);
        if recent.len() >= MAX_RECENT {
            recent.remove(0);
        }
        recent.push((key, pdf.clone()));
    }
    Ok(pdf)
}

pub fn page_count(path: &Path, password: Option<&str>) -> Result<usize> {
    Ok(load_cached(path, password)?.pages().len())
}

/// Width and height in points as displayed, and the rotation already included in them.
pub fn page_sizes(path: &Path, password: Option<&str>) -> Result<Vec<(f32, f32, i32)>> {
    let pdf = load_cached(path, password)?;
    let measure = |page: &Page| {
        let (w, h) = page.render_dimensions();
        let turned = match page.rotation() {
            Rotation::None => 0,
            Rotation::Horizontal => 90,
            Rotation::Flipped => 180,
            Rotation::FlippedHorizontal => 270,
        };
        (w, h, turned)
    };
    Ok(pdf.pages().iter().map(measure).collect())
}

/// Draws a page on white, as displayed, with its longer side `max_px` pixels long.
pub fn render_page(path: &Path, password: Option<&str>, index: usize, max_px: u32) -> Result<RgbaImage> {
    let pdf = load_cached(path, password)?;
    let page = page(&pdf, index)?;
    let (w, h) = page.render_dimensions();
    render(page, &RenderCache::new(), max_px.clamp(1, MAX_SIDE) as f32 / w.max(h))
}

pub fn page<'a>(pdf: &'a Pdf, index: usize) -> Result<&'a Page<'a>> {
    pdf.pages().get(index).ok_or_else(|| Error::input(format!("page {} does not exist", index + 1)))
}

/// Longest side the renderer is asked for.
pub const MAX_SIDE: u32 = 20_000;

/// Size in pixels at `scale` pixels per point.
pub fn pixel_size(page: &Page, scale: f32) -> (u32, u32) {
    let (w, h) = page.render_dimensions();
    let side = |v: f32| ((v * scale).round() as u32).clamp(1, MAX_SIDE);
    (side(w), side(h))
}

pub fn render<'a>(page: &'a Page<'a>, cache: &RenderCache<'a>, scale: f32) -> Result<RgbaImage> {
    let (w, h) = page.render_dimensions();
    let (width, height) = pixel_size(page, scale);
    // The renderer truncates; aim for the middle of the wanted pixel.
    let settings = PixmapSettings { x_scale: (width as f32 + 0.5) / w, y_scale: (height as f32 + 0.5) / h, bg_color: WHITE };
    let draw = || hayro::render(page, cache, &InterpreterSettings::default(), &RenderSettings::default(), &settings);
    let pixmap = shielded(draw)?;
    let (w, h) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    // Opaque background: premultiplied and straight alpha are the same.
    RgbaImage::from_raw(w, h, pixmap.data_as_u8_slice().to_vec()).ok_or_else(|| Error::internal("unexpected pixmap size"))
}

/// Receives what a page draws. Coordinates have their origin at the top left of the displayed page.
pub trait Visitor<'a> {
    fn glyphs(&mut self, _run: &GlyphRun<'_, 'a>, _at: Affine) {}
    fn image(&mut self, _image: &Image<'a, '_>, _at: Affine) {}
}

struct Walker<'v, V>(&'v mut V);

impl<'a, V: Visitor<'a>> Device<'a> for Walker<'_, V> {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        self.0.glyphs(run, props.transform);
    }
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.0.image(&image, props.transform);
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

pub fn walk<'a>(page: &'a Page<'a>, cache: &InterpreterCache<'a>, visitor: &mut impl Visitor<'a>) -> Result<()> {
    let (w, h) = page.render_dimensions();
    let area = Rect::new(0.0, 0.0, f64::from(w), f64::from(h));
    let to_display = Affine::new(page.initial_transform(true).as_coeffs());
    shielded(|| {
        let mut context = Context::new(to_display, area, cache, page.xref(), InterpreterSettings::default());
        interpret_page(page, &mut context, &mut Walker(visitor));
    })
}

/// Number `lopdf` knows a stream by; inline images have none.
pub fn stream_id(stream: &Stream) -> Option<lopdf::ObjectId> {
    let id = stream.obj_id();
    (id.obj_number > 0).then_some((id.obj_number, id.gen_number as u16))
}

const _: () = {
    const fn shared_between_threads<T: Send + Sync>() {}
    shared_between_threads::<Pdf>();
};
