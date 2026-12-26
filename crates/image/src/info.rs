//! What the desktop shell asks about files: facts, thumbnails, plain pixels.

use crate::anim::{is_animated, riff_chunks};
use crate::decode::{self, Picture, Source, check_size, image_error};
use crate::encode;
use crate::format::Format;
use crate::{resize, svg};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage, RgbaImage};
use serde::Serialize;
use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use xnz_core::{Error, FileKind, Result};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImageInfo {
    /// As displayed, after applying the camera's orientation.
    pub width: u32,
    pub height: u32,
    pub format: &'static str,
    /// Also true for a TIFF with several pages.
    pub animated: bool,
    pub has_alpha: bool,
}

const HEAD: u64 = 512 * 1024;

/// Size and kind of an image. Reads the start of the file and only falls back to all of it when the header
/// does not fit there.
pub fn probe(path: &Path) -> Result<ImageInfo> {
    if FileKind::detect(path) == FileKind::Svg {
        let tree = svg::load(path)?;
        let (width, height) = svg::natural_size(&tree);
        return Ok(ImageInfo { width, height, format: "SVG", animated: false, has_alpha: true });
    }
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = vec![];
    file.take(HEAD).read_to_end(&mut head)?;
    let format = Format::detect(&head, path);
    // GIF and TIFF spread what we need over the whole file.
    let partial_ok = matches!(format, Some(Format::Jpeg | Format::Png | Format::WebP | Format::Bmp | Format::Qoi | Format::Tga));
    if len > HEAD
        && partial_ok
        && let Some(format) = format
        && let Ok(info) = probe_source(&Source { bytes: head, format })
    {
        return Ok(info);
    }
    probe_source(&Source::read(path)?)
}

pub fn probe_source(src: &Source) -> Result<ImageInfo> {
    let format = src.format.label();
    let Some(native) = src.format.native() else { return probe_system(src) };
    let decoder = ImageReader::with_format(Cursor::new(&src.bytes[..]), native).into_decoder();
    let mut decoder = match decoder.map_err(image_error) {
        Ok(d) => d,
        Err(e) => return probe_system(src).map_err(|_| e),
    };
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    let has_alpha = decoder.color_type().has_alpha();
    let turned = decoder.orientation().is_ok_and(swaps_sides);
    let (width, height) = if turned { (h, w) } else { (w, h) };
    // Flags in the header are enough here, and still there when only the start of the file was read.
    let animated = match src.format {
        Format::WebP => {
            riff_chunks(&src.bytes).next().is_some_and(|(id, d)| id == b"VP8X" && d.first().is_some_and(|f| f & 2 != 0))
        }
        Format::Png => crate::anim::png_chunks(&src.bytes)
            .take_while(|(id, _)| *id != b"IDAT")
            .any(|(id, d)| id == b"acTL" && d.get(..4).is_some_and(|n| n != [0, 0, 0, 0] && n != [0, 0, 0, 1])),
        _ => is_animated(src),
    };
    Ok(ImageInfo { width, height, format, animated, has_alpha })
}

pub fn swaps_sides(o: Orientation) -> bool {
    matches!(o, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH)
}

#[cfg(windows)]
fn probe_system(src: &Source) -> Result<ImageInfo> {
    let (width, height) = crate::wic::dimensions(src)?;
    let has_alpha = matches!(src.format, Format::Avif | Format::Heic) && crate::heif::alpha_as_main(&src.bytes).is_some();
    Ok(ImageInfo { width, height, format: src.format.label(), animated: false, has_alpha })
}

#[cfg(not(windows))]
fn probe_system(src: &Source) -> Result<ImageInfo> {
    Err(Error::unsupported(format!("{} images cannot be opened on this system", src.format.label())))
}

pub fn color_depth(src: &Source) -> Option<String> {
    let decoder = ImageReader::with_format(Cursor::new(&src.bytes[..]), src.format.native()?).into_decoder().ok()?;
    let c = decoder.color_type();
    let channels = match (c.has_color(), c.has_alpha()) {
        (true, true) => "RGBA",
        (true, false) => "RGB",
        (false, true) => "Gray + alpha",
        (false, false) => "Gray",
    };
    Some(format!("{channels}, {} bit", u32::from(c.bytes_per_pixel()) * 8 / u32::from(c.channel_count().max(1))))
}

pub fn profile_name(src: &Source) -> Option<String> {
    let mut decoder = ImageReader::with_format(Cursor::new(&src.bytes[..]), src.format.native()?).into_decoder().ok()?;
    let icc = decoder.icc_profile().ok()??;
    let name = match moxcms::ColorProfile::new_from_slice(&icc).ok()?.description? {
        moxcms::ProfileText::PlainString(s) => s,
        moxcms::ProfileText::Localizable(v) => v.into_iter().next()?.value,
        moxcms::ProfileText::Description(d) => d.ascii_string,
    };
    Some(name.trim_matches(['\0', ' ']).to_string()).filter(|n| !n.is_empty())
}

/// Preview as WebP, `size` pixels at most on the longest side. Decoder panics become errors.
pub fn thumbnail(path: &Path, size: u32) -> Result<Vec<u8>> {
    let max = size.clamp(16, 4096);
    let run = || {
        let img = small(path, max, "bilinear")?;
        // Extreme proportions can still end up with an SVG side past the limit by rounding.
        let (w, h) = resize::fit_dims(img.width(), img.height(), max.min(img.width()), max.min(img.height()));
        encode::fast_webp(resize::with(&img, w, h, resize::algorithm("bilinear"))?)
    };
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(Error::corrupt("the decoder crashed on this file")))
}

/// sRGB pixels no larger than `max` on the longest side, skipping decoding work where the format allows.
/// Raster images are never enlarged; SVG is drawn at exactly that size.
pub fn small(path: &Path, max: u32, filter: &str) -> Result<DynamicImage> {
    if FileKind::detect(path) == FileKind::Svg {
        let tree = svg::load(path)?;
        let (w, h) = svg::natural_size(&tree);
        let (w, h) = resize::scaled(w, h, f64::from(max) / f64::from(w.max(h)));
        return Ok(svg::render(&tree, w, h)?.into());
    }
    let src = Source::read(path)?;
    let pic = match src.format {
        Format::Jpeg => jpeg_scaled(&src, max).map_or_else(|| decode::decode_source(&src), Ok)?,
        f if f.native().is_none() => decode::system_decode(&src, Some(max))?,
        _ => decode::decode_source(&src)?,
    };
    // Shrink first: converting colors is then almost free.
    let (w, h) = resize::fit_dims(pic.img.width(), pic.img.height(), max, max);
    let img = if w < pic.img.width() || h < pic.img.height() {
        resize::with(&pic.img, w, h, resize::algorithm(filter))?
    } else {
        pic.img
    };
    Ok(Picture { img, icc: pic.icc, exif: None }.into_srgb())
}

/// JPEG can be decoded straight to 1/8, 1/4 or 1/2 size, skipping most of the work.
fn jpeg_scaled(src: &Source, max: u32) -> Option<Picture> {
    let mut header = ImageReader::with_format(Cursor::new(&src.bytes[..]), image::ImageFormat::Jpeg).into_decoder().ok()?;
    let (w, h) = header.dimensions();
    check_size(w, h).ok()?;
    let long = w.max(h);
    let eighths = [1u8, 2, 4].into_iter().find(|n| long * u32::from(*n) / 8 >= max)?;
    let icc = header.icc_profile().ok().flatten();
    let orientation = header.orientation().ok()?;
    let img = catch_unwind(AssertUnwindSafe(|| -> Option<RgbImage> {
        let mut d = mozjpeg::Decompress::new_mem(&src.bytes).ok()?;
        d.scale(eighths);
        let mut d = d.rgb().ok()?;
        let (w, h) = (d.width() as u32, d.height() as u32);
        let data = d.read_scanlines::<[u8; 3]>().ok()?.into_flattened();
        let _ = d.finish();
        RgbImage::from_raw(w, h, data)
    }))
    .ok()??;
    let mut img = DynamicImage::from(img);
    img.apply_orientation(orientation);
    Some(Picture { img, icc: crate::color::useful_icc(icc), exif: None })
}

/// Upright sRGB pixels of any supported image, for text recognition and the like.
pub fn decode_rgba(path: &Path) -> Result<RgbaImage> {
    let run = || {
        if FileKind::detect(path) == FileKind::Svg {
            let tree = svg::load(path)?;
            let (w, h) = svg::natural_size(&tree);
            return svg::render(&tree, w, h);
        }
        Ok(decode::decode_path(path)?.into_srgb().into_rgba8())
    };
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(Error::corrupt("the decoder crashed on this file")))
}
