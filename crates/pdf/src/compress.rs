//! Making documents smaller: images at a sensible resolution, better compression, no duplicates.

use crate::codec::{Pixels, deflate};
use crate::doc::{
    MAX_STREAM, Pdf, as_dict, deref, get, get_array, get_dict, get_int, get_name, number, numbers, plain, read, renumber, save,
};
use crate::meta;
use crate::view::{self, Visitor, stream_id, walk};
use fast_image_resize::images::{Image as Raster, ImageRef};
use fast_image_resize::{PixelType, Resizer};
use hayro::hayro_interpret::{Image, InterpreterCache, kurbo::Affine};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use xnz_core::{Category, Cost, Ctx, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.compress", Category::Pdf, &[FileKind::Pdf], Produces::Same)
            .suffix("-compressed")
            .cost(Cost::Heavy)
            .params(vec![
                Param::select("level", &["low", "balanced", "best"], "balanced"),
                Param::bool("strip_metadata", false),
                Param::password("password").advanced(),
            ]),
        compress,
    );
}

struct Level {
    /// Images finer than this on the page are reduced to it.
    dpi: f64,
    quality: u8,
    /// Longest side for images whose size on the page is unknown.
    max_side: f64,
    /// A lossless image becomes a JPEG only if that takes less than this share of the space, which
    /// is the case for photos but not for screenshots and drawings.
    jpeg_below: f64,
}

impl Level {
    fn named(name: &str) -> Self {
        match name {
            "low" => Self { dpi: 220.0, quality: 84, max_side: 3500.0, jpeg_below: 0.35 },
            "best" => Self { dpi: 100.0, quality: 55, max_side: 1300.0, jpeg_below: 0.75 },
            _ => Self { dpi: 150.0, quality: 72, max_side: 2000.0, jpeg_below: 0.5 },
        }
    }
}

fn compress(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let bytes = read(input)?;
    let original = bytes.len() as u64;
    let _memory = ctx.reserve(4 * original);
    let mut pdf = Pdf::parse(&bytes, p.opt_str("password"))?;
    ctx.step(5, 100)?;
    let shown = sizes_on_page(ctx, bytes, p.opt_str("password"))?;
    ctx.step(15, 100)?;

    let strip = p.bool("strip_metadata");
    if strip {
        meta::clear(&mut pdf.doc);
    }
    for object in pdf.doc.objects.values_mut() {
        let dict = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        // Page previews and the private data of the program that made the file.
        dict.remove(b"PieceInfo");
        if dict.has_type(b"Page") {
            dict.remove(b"Thumb");
        }
    }
    pdf.doc.prune_objects();
    dedupe(&mut pdf.doc);
    shrink_streams(ctx, &mut pdf.doc, &shown, &Level::named(p.str("level")))?;
    dedupe(&mut pdf.doc);
    pdf.doc.prune_objects();
    renumber(&mut pdf.doc);

    let out = ctx.output("pdf");
    save(&mut pdf.doc, &out)?;
    if std::fs::metadata(&out)?.len() >= original && !strip {
        std::fs::copy(input, &out)?;
        return Ok(Outcome::file(out).with_note(Note::new("already_optimal")));
    }
    Ok(pdf.noted(Outcome::file(out)))
}

/// Largest size in points at which each image appears on a page.
fn sizes_on_page(ctx: &Ctx, bytes: Vec<u8>, password: Option<&str>) -> Result<HashMap<ObjectId, (f64, f64)>> {
    #[derive(Default)]
    struct Sizes(HashMap<ObjectId, (f64, f64)>);
    impl<'a> Visitor<'a> for Sizes {
        fn image(&mut self, image: &Image<'a, '_>, at: Affine) {
            let stream = match image {
                Image::Raster(i) => i.stream(),
                Image::Stencil(i) => i.stream(),
            };
            let Some(id) = stream_id(stream) else { return };
            // The transform maps pixels to points.
            let [a, b, c, d, _, _] = at.as_coeffs();
            let size = (a.hypot(b) * f64::from(image.width()), c.hypot(d) * f64::from(image.height()));
            let largest = self.0.entry(id).or_default();
            *largest = (largest.0.max(size.0), largest.1.max(size.1));
        }
    }
    let mut sizes = Sizes::default();
    // Without this information images are judged by their pixel count alone.
    if let Ok(pdf) = view::parse(bytes, password) {
        let cache = InterpreterCache::new();
        for page in pdf.pages().iter() {
            ctx.check()?;
            let _ = walk(page, &cache, &mut sizes);
        }
    }
    Ok(sizes.0)
}

fn shrink_streams(ctx: &Ctx, doc: &mut Document, shown: &HashMap<ObjectId, (f64, f64)>, level: &Level) -> Result<()> {
    /// Decoded data worked on at the same time.
    const BATCH: u64 = 768 << 20;
    // Transparency masks have to stay exact, or edges start to glow.
    let mut masks = HashSet::new();
    for object in doc.objects.values() {
        if let Object::Stream(s) = object {
            masks.extend([&b"SMask"[..], b"Mask"].iter().filter_map(|k| s.dict.get(k).ok()?.as_reference().ok()));
        }
    }
    let mut jobs: Vec<(ObjectId, u64)> = vec![];
    for (id, object) in &doc.objects {
        let Object::Stream(s) = object else { continue };
        let pixels = || {
            let side = |k| get_int(doc, &s.dict, k).unwrap_or(0).clamp(0, 100_000) as u64;
            side(b"Width") * side(b"Height") * 6
        };
        jobs.push((*id, (s.content.len() as u64 * 8).max(pixels()).min(MAX_STREAM as u64)));
    }

    let done = AtomicUsize::new(0);
    let total = jobs.len();
    let mut rest = &jobs[..];
    while !rest.is_empty() {
        let mut weight = 0;
        let fitting = rest.iter().take_while(|(_, w)| {
            weight += w;
            weight <= BATCH
        });
        let (batch, later) = rest.split_at(fitting.count().max(1));
        rest = later;
        let _memory = ctx.reserve(batch.iter().map(|(_, w)| w).sum());
        let source = &*doc;
        let smaller: Vec<(ObjectId, Stream)> = batch
            .par_iter()
            .map(|(id, _)| {
                let share = done.fetch_add(1, Ordering::Relaxed) as f32 / total as f32;
                ctx.progress(0.15 + 0.8 * share);
                ctx.check()?;
                let Ok(stream) = source.get_object(*id).and_then(Object::as_stream) else { return Ok(None) };
                let image = (!masks.contains(id)).then(|| shrink_image(source, stream, shown.get(id).copied(), level));
                let best = image.flatten().or_else(|| repack(source, stream));
                Ok(best.filter(|b| weight_of(b) < weight_of(stream)).map(|b| (*id, b)))
            })
            .filter_map(Result::transpose)
            .collect::<Result<_>>()?;
        for (id, stream) in smaller {
            doc.objects.insert(id, stream.into());
        }
    }
    Ok(())
}

/// Space a stream takes, counting the decode parameters that come with a better packing.
fn weight_of(stream: &Stream) -> usize {
    let extra = stream.dict.get(b"DecodeParms").map_or(0, |p| if p.is_null() { 0 } else { 50 });
    stream.content.len() + extra
}

/// Whether a filter is a general-purpose encoding, as opposed to an image format.
fn is_packing(filter: &[u8]) -> bool {
    matches!(filter, b"FlateDecode" | b"LZWDecode" | b"RunLengthDecode" | b"ASCIIHexDecode" | b"ASCII85Decode")
}

/// Data, image codec if any, and the parameters of the codec.
type Unpacked = (Vec<u8>, Option<Vec<u8>>, Option<Object>);

/// Splits off an image codec at the end of the filter chain, undoing whatever is around it.
fn unpack(doc: &Document, stream: &Stream) -> Option<Unpacked> {
    let filters: Vec<Vec<u8>> = match get(doc, &stream.dict, b"Filter") {
        None => vec![],
        Some(Object::Name(n)) => vec![n.clone()],
        Some(Object::Array(a)) => a.iter().map(|f| deref(doc, f).as_name().ok().map(<[u8]>::to_vec)).collect::<Option<_>>()?,
        Some(_) => return None,
    };
    let params: Vec<Object> = match get(doc, &stream.dict, b"DecodeParms") {
        None => vec![],
        Some(Object::Array(a)) => a.iter().map(|o| deref(doc, o).clone()).collect(),
        Some(one) => vec![one.clone()],
    };
    let packed = filters.iter().take_while(|f| is_packing(f)).count();
    if filters.len() > packed + 1 {
        return None;
    }
    let codec = filters.get(packed).cloned();
    let codec_params = params.get(packed).filter(|p| !p.is_null()).cloned();
    if packed == 0 {
        return Some((stream.content.clone(), codec, codec_params));
    }
    let mut dict = Dictionary::new();
    dict.set("Filter", filters[..packed].iter().map(|f| Object::Name(f.clone())).collect::<Vec<_>>());
    if !params.is_empty() {
        let own: Vec<Object> = (0..packed).map(|i| params.get(i).cloned().unwrap_or(Object::Null)).collect();
        dict.set("DecodeParms", own);
    }
    let data = plain(&Stream::new(dict, stream.content.clone())).ok()?;
    Some((data, codec, codec_params))
}

/// The same data, packed as tightly as possible.
fn repack(doc: &Document, stream: &Stream) -> Option<Stream> {
    // Metadata has to stay readable for programs that only scan the file for it.
    if stream.dict.has_type(b"Metadata") || stream.content.len() < 32 {
        return None;
    }
    let (data, codec, params) = unpack(doc, stream)?;
    let mut out = stream.clone();
    out.dict.remove(b"DecodeParms");
    if let Some(codec) = codec {
        // Compressing a compressed image again gains nothing; dropping a text encoding does.
        out.dict.set("Filter", Object::Name(codec));
        if let Some(params) = params {
            out.dict.set("DecodeParms", params);
        }
        out.set_content(data);
        return Some(out);
    }
    let mut packed = deflate(&data, 10);
    out.dict.set("Filter", "FlateDecode");
    if get_name(doc, &stream.dict, b"Subtype") == Some(b"Image")
        && get_int(doc, &stream.dict, b"BitsPerComponent") == Some(8)
        && let Some((channels, None)) = color_space(doc, &stream.dict)
        && let Some(pixels) = pixels(doc, &stream.dict, channels, data)
    {
        let (filtered, params) = pixels.flate(10);
        if filtered.len() < packed.len() {
            packed = filtered;
            out.dict.set("DecodeParms", params);
        }
    }
    out.set_content(packed);
    Some(out)
}

fn pixels(doc: &Document, dict: &Dictionary, channels: u8, data: Vec<u8>) -> Option<Pixels> {
    let side = |key| get_int(doc, dict, key).and_then(|v| u32::try_from(v).ok());
    Pixels::new(side(b"Width")?, side(b"Height")?, channels, data)
}

struct Palette {
    /// Color space of the entries.
    base: Object,
    entries: Vec<u8>,
}

/// Number of channels of the image's colors, and its palette when it has one. `None` for color
/// spaces whose numbers are not plain gray or RGB intensities.
fn color_space(doc: &Document, dict: &Dictionary) -> Option<(u8, Option<Palette>)> {
    let plain_space = |space: &Object| -> Option<u8> {
        match space {
            Object::Name(n) => match n.as_slice() {
                b"DeviceRGB" => Some(3),
                b"DeviceGray" => Some(1),
                _ => None,
            },
            Object::Array(a) => match deref(doc, a.first()?).as_name().ok()? {
                b"CalRGB" => Some(3),
                b"CalGray" => Some(1),
                b"ICCBased" => {
                    let profile = as_dict(deref(doc, a.get(1)?))?;
                    u8::try_from(get_int(doc, profile, b"N")?).ok().filter(|n| matches!(n, 1 | 3))
                }
                _ => None,
            },
            _ => None,
        }
    };
    let space = get(doc, dict, b"ColorSpace")?;
    if let Some(channels) = plain_space(space) {
        return Some((channels, None));
    }
    let a = space.as_array().ok()?;
    if deref(doc, a.first()?).as_name().ok()? != b"Indexed" {
        return None;
    }
    let channels = plain_space(deref(doc, a.get(1)?))?;
    let entries = match deref(doc, a.get(3)?) {
        Object::String(s, _) => s.clone(),
        Object::Stream(s) => plain(s).ok()?,
        _ => return None,
    };
    Some((channels, Some(Palette { base: a[1].clone(), entries })))
}

/// Re-encodes a photo-like image, reduced to the resolution it needs. `None` leaves it alone.
fn shrink_image(doc: &Document, stream: &Stream, shown: Option<(f64, f64)>, level: &Level) -> Option<Stream> {
    let dict = &stream.dict;
    let is_true = |key| matches!(get(doc, dict, key), Some(Object::Boolean(true)));
    if get_name(doc, dict, b"Subtype") != Some(b"Image") || is_true(b"ImageMask") || stream.content.len() < 4_096 {
        return None;
    }
    // Colors marked as transparent would no longer match exactly, and a mask with premultiplied
    // colors must keep the image's dimensions.
    let premultiplied = get_dict(doc, dict, b"SMask").is_some_and(|m| m.has(b"Matte"));
    if get_array(doc, dict, b"Mask").is_some() || premultiplied {
        return None;
    }
    let (channels, palette) = color_space(doc, dict)?;
    let (data, codec, params) = unpack(doc, stream)?;
    let was_jpeg = match codec.as_deref() {
        None => false,
        Some(b"DCTDecode") if params.is_none() && palette.is_none() => true,
        _ => return None,
    };
    let pixels = if was_jpeg {
        // The default limits of this decoder also cover images that lie about their dimensions.
        let reader = image::ImageReader::with_format(std::io::Cursor::new(&data), image::ImageFormat::Jpeg);
        let decoded = reader.decode().ok()?;
        let (width, height) = (decoded.width(), decoded.height());
        match (decoded, channels) {
            (image::DynamicImage::ImageLuma8(i), 1) => Pixels::new(width, height, 1, i.into_raw())?,
            (image::DynamicImage::ImageRgb8(i), 3) => Pixels::new(width, height, 3, i.into_raw())?,
            _ => return None,
        }
    } else {
        if get_int(doc, dict, b"BitsPerComponent") != Some(8) {
            return None;
        }
        match &palette {
            None => pixels(doc, dict, channels, data)?,
            Some(palette) => {
                let straight = get_array(doc, dict, b"Decode").is_none_or(|d| numbers(doc, d).is_some_and(|d| d == [0.0, 255.0]));
                let indexes = pixels(doc, dict, 1, data).filter(|_| straight)?;
                let n = usize::from(channels);
                let mut colors = Vec::with_capacity(indexes.data.len() * n);
                for i in &indexes.data {
                    let entry = palette.entries.get(usize::from(*i) * n..(usize::from(*i) + 1) * n);
                    colors.extend_from_slice(entry.unwrap_or(&[0; 3][..n]));
                }
                Pixels::new(indexes.width, indexes.height, channels, colors)?
            }
        }
    };

    let (w, h) = (f64::from(pixels.width), f64::from(pixels.height));
    let wanted = match shown {
        Some((sw, sh)) if sw > 0.0 && sh > 0.0 => (sw / 72.0 * level.dpi / w).max(sh / 72.0 * level.dpi / h),
        _ => level.max_side / w.max(h),
    };
    // A slight reduction costs sharpness and saves next to nothing.
    let reduced = if wanted < 0.8 { resize(&pixels, wanted) } else { None };
    let is_reduced = reduced.is_some();
    let pixels = reduced.unwrap_or(pixels);

    let jpeg = pixels.jpeg(level.quality).ok()?;
    let mut out = stream.clone();
    out.dict.remove(b"DecodeParms");
    out.dict.set("Width", i64::from(pixels.width));
    out.dict.set("Height", i64::from(pixels.height));
    out.dict.set("BitsPerComponent", 8);
    if let Some(palette) = palette {
        out.dict.set("ColorSpace", palette.base);
        out.dict.remove(b"Decode");
    }
    let content = if was_jpeg {
        // Another generation of JPEG artifacts has to buy a real reduction.
        if jpeg.len() as f64 > 0.85 * stream.content.len() as f64 {
            return None;
        }
        out.dict.set("Filter", "DCTDecode");
        jpeg
    } else {
        let (exact, params) = pixels.flate(10);
        let smallest_exact = exact.len().min(stream.content.len());
        if (jpeg.len() as f64) < level.jpeg_below * smallest_exact as f64 {
            out.dict.set("Filter", "DCTDecode");
            jpeg
        } else if is_reduced && (exact.len() as f64) < 0.85 * stream.content.len() as f64 {
            out.dict.set("Filter", "FlateDecode");
            out.dict.set("DecodeParms", params);
            exact
        } else {
            return None;
        }
    };
    out.set_content(content);
    Some(out)
}

fn resize(pixels: &Pixels, scale: f64) -> Option<Pixels> {
    let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    let (width, height) = (side(pixels.width), side(pixels.height));
    let kind = if pixels.channels == 1 { PixelType::U8 } else { PixelType::U8x3 };
    let source = ImageRef::new(pixels.width, pixels.height, &pixels.data, kind).ok()?;
    let mut target = Raster::new(width, height, kind);
    Resizer::new().resize(&source, &mut target, None).ok()?;
    Pixels::new(width, height, pixels.channels, target.into_vec())
}

/// Merges identical streams, fonts and the like into one.
pub fn dedupe(doc: &mut Document) {
    // Two fonts become equal once the font files they refer to have been merged, and so on.
    for _ in 0..4 {
        let mut known: HashMap<u64, ObjectId> = HashMap::new();
        let mut same: HashMap<ObjectId, ObjectId> = HashMap::new();
        for (id, object) in &doc.objects {
            if !can_be_shared(object) {
                continue;
            }
            let mut hasher = DefaultHasher::new();
            hash(object, &mut hasher);
            let first = *known.entry(hasher.finish()).or_insert(*id);
            if first != *id && doc.objects.get(&first) == Some(object) {
                same.insert(*id, first);
            }
        }
        if same.is_empty() {
            return;
        }
        doc.traverse_objects(|o| {
            if let Object::Reference(id) = o
                && let Some(first) = same.get(id)
            {
                *id = *first;
            }
        });
        for id in same.keys() {
            doc.objects.remove(id);
        }
    }
}

/// Only things without an identity of their own: two equal annotations are still two annotations.
fn can_be_shared(object: &Object) -> bool {
    match object {
        Object::Stream(s) => {
            let tagged = s.dict.has(b"StructParent") || s.dict.has(b"StructParents");
            !tagged && !s.dict.has_type(b"Metadata") && !s.dict.has_type(b"ObjStm") && !s.dict.has_type(b"XRef")
        }
        Object::Dictionary(d) => [&b"Font"[..], b"FontDescriptor", b"Encoding", b"ExtGState"].iter().any(|t| d.has_type(t)),
        _ => false,
    }
}

fn hash(object: &Object, state: &mut DefaultHasher) {
    match object {
        Object::Null => 0.hash(state),
        Object::Boolean(b) => b.hash(state),
        Object::Integer(i) => i.hash(state),
        Object::Real(_) => number(object).unwrap_or_default().to_bits().hash(state),
        Object::Name(n) | Object::String(n, _) => n.hash(state),
        Object::Array(a) => a.iter().for_each(|o| hash(o, state)),
        Object::Dictionary(d) => hash_dict(d, state),
        Object::Stream(s) => {
            hash_dict(&s.dict, state);
            s.content.hash(state);
        }
        Object::Reference(id) => id.hash(state),
    }
}

/// Equal dictionaries may list their entries in a different order.
fn hash_dict(dict: &Dictionary, state: &mut DefaultHasher) {
    let entries = dict.iter().map(|(key, value)| {
        let mut entry = DefaultHasher::new();
        key.hash(&mut entry);
        hash(value, &mut entry);
        entry.finish()
    });
    entries.fold(0u64, u64::wrapping_add).hash(state);
}
