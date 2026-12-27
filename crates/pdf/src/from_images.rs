//! Putting images on pages.

use crate::assemble::Builder;
use crate::codec::{Jpeg, Pixels, bare_jpeg};
use crate::doc::{flate, save};
use crate::geometry::{MM, Matrix, operands, paper};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use rayon::prelude::*;
use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use xnz_core::{Category, Cost, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    let paper = &["a4", "letter"];
    r.collect(
        ToolSpec::collect("pdf.from_images", Category::Pdf, &[FileKind::Image], Produces::Kind(FileKind::Pdf))
            .cost(Cost::Heavy)
            .params(vec![
                Param::select("page_size", &["fit", "a4", "letter"], "fit"),
                Param::select("orientation", &["auto", "portrait", "landscape"], "auto").when("page_size", paper),
                Param::int("margin", 0, 50, 0).unit("mm"),
                Param::select("encoding", &["auto", "lossless", "jpeg"], "auto").advanced(),
                Param::int("quality", 1, 100, 90).when("encoding", &["auto", "jpeg"]).advanced(),
            ]),
        from_images,
    );
}

/// An image ready to be stored, upright or with the turn it still needs.
struct Picture {
    width: u32,
    height: u32,
    orientation: Orientation,
    /// `DeviceRGB`, `DeviceGray` or `DeviceCMYK`.
    space: &'static str,
    channels: i64,
    icc: Option<Vec<u8>>,
    filter: &'static str,
    params: Option<Dictionary>,
    data: Vec<u8>,
    /// Compressed 8-bit opacity with its decode parameters.
    alpha: Option<(Vec<u8>, Dictionary)>,
    inverted: bool,
}

fn from_images(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    const BATCH: usize = 8;
    let mut book = Builder::default();
    let mut done = 0;
    for batch in inputs.chunks(BATCH) {
        ctx.step(done, inputs.len())?;
        // Decoded pixels, the filtered copy and the result.
        let weight = |path| image::image_dimensions(path).map_or(0, |(w, h)| u64::from(w) * u64::from(h) * 10);
        let _memory = ctx.reserve(batch.iter().map(weight).sum());
        let pictures: Vec<Vec<Picture>> = batch
            .par_iter()
            .map(|path| {
                ctx.check()?;
                prepare(path, p).map_err(|mut e| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    e.detail = format!("{name}: {}", e.detail);
                    e
                })
            })
            .collect::<Result<_>>()?;
        for picture in pictures.into_iter().flatten() {
            add_page(&mut book, picture, p);
        }
        done += batch.len();
    }
    let out = ctx.output("pdf");
    save(&mut book.finish()?, &out)?;
    Ok(Outcome::file(out))
}

fn prepare(path: &Path, p: &Params) -> Result<Vec<Picture>> {
    let data = std::fs::read(path)?;
    let format = ImageReader::new(Cursor::new(&data)).with_guessed_format()?.format();
    let format = format.filter(|f| f.reading_enabled() && f.can_read()).ok_or_else(|| {
        Error::unsupported("this image format cannot be placed in a PDF directly; convert it to JPG or PNG first")
    })?;
    if format == ImageFormat::Jpeg
        && p.str("encoding") != "lossless"
        && let Some(picture) = embed_jpeg(&data)
    {
        return Ok(vec![picture]);
    }
    if format == ImageFormat::Tiff {
        let pages = tiff_pages(&data);
        if pages.len() > 1 {
            let mut page = data;
            let read = |at: u32| {
                // The decoder reads the first page only: make each one the first in turn.
                let at = if page.starts_with(b"II") { at.to_le_bytes() } else { at.to_be_bytes() };
                page[4..8].copy_from_slice(&at);
                encode(&page, format, p)
            };
            return pages.into_iter().map(read).collect();
        }
    }
    Ok(vec![encode(&data, format, p)?])
}

fn image_error(e: image::ImageError) -> Error {
    match e {
        image::ImageError::Unsupported(e) => Error::unsupported(e.to_string()),
        image::ImageError::Limits(e) => Error::new(ErrorCode::TooLarge, e.to_string()),
        e => Error::corrupt(e),
    }
}

fn encode(data: &[u8], format: ImageFormat, p: &Params) -> Result<Picture> {
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(2 << 30);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    // `from_decoder` asks for the memory before the decoder looks at its limits.
    limits.reserve(decoder.total_bytes()).map_err(image_error)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    image.apply_orientation(orientation);

    let (width, height, color) = (image.width(), image.height(), image.color());
    let small = || Error::corrupt("the image has no pixels");
    let alpha = color.has_alpha().then(|| image.to_luma_alpha8().pixels().map(|p| p.0[1]).collect::<Vec<u8>>());
    let alpha = alpha.filter(|a| a.iter().any(|v| *v < 255));
    let pixels = if color.has_color() {
        Pixels::new(width, height, 3, image.into_rgb8().into_raw())
    } else {
        Pixels::new(width, height, 1, image.into_luma8().into_raw())
    };
    let pixels = pixels.ok_or_else(small)?;

    const LEVEL: i32 = 6;
    let quality = p.int("quality").clamp(1, 100) as u8;
    let (filter, params, data) = match p.str("encoding") {
        "jpeg" => ("DCTDecode", None, pixels.jpeg(quality)?),
        encoding => {
            let (exact, params) = pixels.flate(LEVEL);
            // Photos shrink to a small fraction as JPEG. Anything else stays exact.
            let jpeg = if encoding == "auto" { Some(pixels.jpeg(quality)?) } else { None };
            match jpeg.filter(|j| j.len() * 4 < exact.len()) {
                Some(jpeg) => ("DCTDecode", None, jpeg),
                None => ("FlateDecode", Some(params), exact),
            }
        }
    };
    let alpha = alpha.and_then(|a| Pixels::new(width, height, 1, a)).map(|a| a.flate(LEVEL));
    let (space, channels) = if pixels.channels == 1 { ("DeviceGray", 1) } else { ("DeviceRGB", 3) };
    let orientation = Orientation::NoTransforms;
    Ok(Picture { width, height, orientation, space, channels, icc, filter, params, data, alpha, inverted: false })
}

/// Offsets of the pages of a TIFF file.
fn tiff_pages(data: &[u8]) -> Vec<u32> {
    let little = data.starts_with(b"II*\0");
    if !little && !data.starts_with(b"MM\0*") {
        return vec![];
    }
    let bytes = |at: usize, n: usize| data.get(at..at.checked_add(n)?);
    let u32_at = |at| {
        let b: [u8; 4] = bytes(at, 4)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let u16_at = |at| {
        let b: [u8; 2] = bytes(at, 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let (mut out, mut seen) = (vec![], HashSet::new());
    let mut next = u32_at(4);
    while let Some(at) = next.filter(|at| *at != 0 && seen.insert(*at)) {
        let Some(count) = u16_at(at as usize) else { break };
        out.push(at);
        next = u32_at(at as usize + 2 + usize::from(count) * 12);
    }
    out
}

/// Takes a JPEG as it is. `None` for the rare kinds a PDF cannot hold.
fn embed_jpeg(data: &[u8]) -> Option<Picture> {
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(data)).ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let Jpeg { data, width, height, components, adobe } = bare_jpeg(data)?;
    let (space, channels) = match components {
        1 => ("DeviceGray", 1),
        3 => ("DeviceRGB", 3),
        4 => ("DeviceCMYK", 4),
        _ => return None,
    };
    // Adobe programs store CMYK inverted.
    let inverted = components == 4 && adobe;
    let filter = "DCTDecode";
    Some(Picture { width, height, orientation, space, channels, icc, filter, params: None, data, alpha: None, inverted })
}

fn add_image(doc: &mut Document, picture: Picture) -> ObjectId {
    let dict = |space: Object, filter: &str, params: Option<Dictionary>| {
        let mut dict = Dictionary::new();
        dict.set("Type", "XObject");
        dict.set("Subtype", "Image");
        dict.set("Width", i64::from(picture.width));
        dict.set("Height", i64::from(picture.height));
        dict.set("ColorSpace", space);
        dict.set("BitsPerComponent", 8);
        dict.set("Filter", filter);
        if let Some(params) = params {
            dict.set("DecodeParms", params);
        }
        dict
    };
    // A profile only applies when it describes the same kind of colors as the pixels.
    let kind = match picture.channels {
        1 => &b"GRAY"[..],
        3 => b"RGB ",
        _ => b"CMYK",
    };
    let space = match picture.icc {
        Some(icc) if icc.get(16..20) == Some(kind) => {
            let mut profile = Dictionary::new();
            profile.set("N", picture.channels);
            profile.set("Alternate", picture.space);
            let profile = doc.add_object(flate(profile, icc));
            Object::Array(vec!["ICCBased".into(), profile.into()])
        }
        _ => picture.space.into(),
    };
    let mut image = dict(space, picture.filter, picture.params);
    if picture.inverted {
        image.set("Decode", [1, 0, 1, 0, 1, 0, 1, 0].map(Object::Integer).to_vec());
    }
    if let Some((data, params)) = picture.alpha {
        let mask = dict("DeviceGray".into(), "FlateDecode", Some(params));
        let mask = doc.add_object(Stream::new(mask, data));
        image.set("SMask", mask);
    }
    doc.add_object(Stream::new(image, picture.data))
}

/// Maps the unit square a stored image fills to the unit square of the upright image.
fn upright(orientation: Orientation) -> Matrix {
    Matrix(match orientation.to_exif() {
        2 => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        3 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        4 => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
        5 => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
        6 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
        7 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        8 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    })
}

fn add_page(book: &mut Builder, picture: Picture, p: &Params) {
    let turned = picture.orientation.to_exif() >= 5;
    let (w, h) = (f64::from(picture.width), f64::from(picture.height));
    let (w, h) = if turned { (h, w) } else { (w, h) };
    let margin = p.f64("margin") * MM;
    let (page_w, page_h, scale) = if p.str("page_size") == "fit" {
        // At screen resolution, but never beyond a sheet of A4, so photos from different cameras
        // give pages of the same size.
        let (short, long) = paper("a4");
        let scale = (72.0 / 96.0f64).min(long / w.max(h)).min(short / w.min(h));
        // The format does not allow pages smaller than 3 points.
        let scale = scale.max(3.0 / w.min(h));
        (w * scale + 2.0 * margin, h * scale + 2.0 * margin, scale)
    } else {
        let (short, long) = paper(p.str("page_size"));
        let landscape = match p.str("orientation") {
            "portrait" => false,
            "landscape" => true,
            _ => w > h,
        };
        let (page_w, page_h) = if landscape { (long, short) } else { (short, long) };
        (page_w, page_h, ((page_w - 2.0 * margin) / w).min((page_h - 2.0 * margin) / h))
    };
    let (shown_w, shown_h) = (w * scale, h * scale);
    let place = upright(picture.orientation).then(Matrix([
        shown_w,
        0.0,
        0.0,
        shown_h,
        (page_w - shown_w) / 2.0,
        (page_h - shown_h) / 2.0,
    ]));
    let mut xobjects = Dictionary::new();
    xobjects.set("Im", add_image(&mut book.doc, picture));
    let mut resources = Dictionary::new();
    resources.set("XObject", xobjects);
    let content = format!("q {}cm /Im Do Q", operands(&place.0));
    book.draw(page_w, page_h, resources, flate(Dictionary::new(), content.into_bytes()));
}
