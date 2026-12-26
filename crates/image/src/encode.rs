//! The one way images get written: picks the pixel layout each format needs and carries color profile and
//! EXIF along where the format allows it.

use crate::color;
use crate::decode::{Picture, image_error, too_large};
use crate::exifdata;
use crate::format::Format;
use crate::quant::{self, Indexed};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::tiff::TiffEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, Rgb, RgbImage, RgbaImage};
use img_parts::{ImageEXIF, ImageICC};
use rgb::FromSlice;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use xnz_core::{Error, Result};

pub const WHITE: [u8; 4] = [255; 4];
/// For tools that change pixels but were not asked about size: no visible loss, no bloat.
pub const HIGH_QUALITY: u8 = 90;

/// An image in the exact layout a format's encoder takes, so trying several qualities converts only once.
pub struct Ready {
    img: DynamicImage,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
    pub format: Format,
}

pub fn prepare(pic: Picture, format: Format, background: [u8; 4], keep_exif: bool) -> Result<Ready> {
    let (w, h) = (pic.img.width(), pic.img.height());
    if format != Format::Ico && w.max(h) > format.max_side() {
        return Err(too_large(format!("{} images can have at most {} pixels per side", format.label(), format.max_side())));
    }
    let exif = pic.exif.as_deref().filter(|_| keep_exif).and_then(exifdata::for_new_pixels);
    let (mut img, icc) = match pic.icc {
        Some(icc) if !format.embeds_icc() => (color::to_srgb(pic.img, &icc), None),
        icc => (pic.img, icc),
    };
    if img.color().has_alpha() && !(format.supports_alpha() && has_transparency(&img)) {
        img = flatten(img, background);
    }
    let deep = img.color().bytes_per_pixel() / img.color().channel_count() > 1;
    let gray = !img.color().has_color();
    let img = match format {
        Format::Png | Format::Tiff if deep && !matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)) => img,
        Format::Jpeg | Format::Png | Format::Bmp | Format::Pnm if gray && !img.color().has_alpha() => img.into_luma8().into(),
        Format::Gif | Format::Ico => img.into_rgba8().into(),
        _ if img.color().has_alpha() => img.into_rgba8().into(),
        _ => img.into_rgb8().into(),
    };
    Ok(Ready { img, icc, exif, format })
}

pub fn has_transparency(img: &DynamicImage) -> bool {
    match img {
        DynamicImage::ImageRgba8(i) => i.pixels().any(|p| p.0[3] != 255),
        DynamicImage::ImageLumaA8(i) => i.pixels().any(|p| p.0[1] != 255),
        DynamicImage::ImageRgba16(i) => i.pixels().any(|p| p.0[3] != u16::MAX),
        DynamicImage::ImageLumaA16(i) => i.pixels().any(|p| p.0[1] != u16::MAX),
        i => i.color().has_alpha(),
    }
}

/// Puts the image on a solid background.
pub fn flatten(img: DynamicImage, [r, g, b, _]: [u8; 4]) -> DynamicImage {
    let rgba = img.into_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let a = u32::from(p.0[3]);
        let mix = |c: u8, bg: u8| ((u32::from(c) * a + u32::from(bg) * (255 - a) + 127) / 255) as u8;
        *o = Rgb([mix(p.0[0], r), mix(p.0[1], g), mix(p.0[2], b)]);
    }
    out.into()
}

impl Ready {
    /// `quality` is ignored by lossless formats, and by WebP when `lossless`.
    pub fn encode(&self, quality: u8, lossless: bool) -> Result<Vec<u8>> {
        let bytes = match self.format {
            Format::Jpeg => jpeg(&self.img, quality)?,
            Format::WebP => webp(&self.img, quality, lossless)?,
            Format::Avif => return avif(&self.img, quality, self.exif.as_deref()),
            Format::Png => png(&self.img)?,
            Format::Gif => crate::anim::still_gif(&self.img.to_rgba8())?,
            Format::Ico => ico(&fit_square(&self.img, 256)?, &[16, 32, 48, 256])?,
            Format::Tiff => {
                let mut out = Cursor::new(vec![]);
                let mut enc = TiffEncoder::new(&mut out);
                if let Some(icc) = &self.icc {
                    let _ = enc.set_icc_profile(icc.clone());
                }
                self.img.write_with_encoder(enc).map_err(image_error)?;
                out.into_inner()
            }
            Format::Bmp | Format::Qoi | Format::Tga | Format::Pnm => {
                let mut out = Cursor::new(vec![]);
                let f = self.format.native().ok_or_else(|| Error::internal("no encoder"))?;
                self.img.write_to(&mut out, f).map_err(image_error)?;
                out.into_inner()
            }
            Format::Hdr | Format::Heic | Format::Jxl | Format::Raw => {
                return Err(Error::unsupported(format!("cannot write {} files", self.format.label())));
            }
        };
        attach(bytes, self.format, self.icc.as_deref(), self.exif.as_deref())
    }

    /// PNG reduced to at most `colors` colors.
    pub fn encode_palette_png(&self, colors: usize) -> Result<Vec<u8>> {
        let rgba = self.img.to_rgba8();
        let q = quant::quantize(&rgba, colors);
        attach(indexed_png(rgba.width(), rgba.height(), q)?, Format::Png, self.icc.as_deref(), self.exif.as_deref())
    }

    pub fn image(&self) -> &DynamicImage {
        &self.img
    }

    /// Same settings, different pixels of the same kind.
    pub fn with_image(&self, img: DynamicImage) -> Ready {
        Ready { img, icc: self.icc.clone(), exif: self.exif.clone(), format: self.format }
    }
}

/// Shorthand for a picture without metadata.
pub fn encode(img: DynamicImage, format: Format, quality: u8) -> Result<Vec<u8>> {
    prepare(Picture::new(img), format, WHITE, false)?.encode(quality, false)
}

fn attach(bytes: Vec<u8>, format: Format, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Result<Vec<u8>> {
    let icc = icc.map(|b| b.to_vec().into());
    // A JPEG segment holds 64 KB; a bigger block could only be written truncated.
    let exif = exif.filter(|e| e.len() < 65_000).map(|b| b.to_vec().into());
    if icc.is_none() && exif.is_none() {
        return Ok(bytes);
    }
    macro_rules! with {
        ($t:ty) => {{
            let mut f = <$t>::from_bytes(bytes.into()).map_err(Error::internal)?;
            if icc.is_some() {
                f.set_icc_profile(icc);
            }
            if exif.is_some() {
                f.set_exif(exif);
            }
            f.encoder().bytes().to_vec()
        }};
    }
    Ok(match format {
        Format::Jpeg => with!(img_parts::jpeg::Jpeg),
        Format::Png => with!(img_parts::png::Png),
        Format::WebP => with!(img_parts::webp::WebP),
        _ => bytes,
    })
}

fn jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let run = || -> std::io::Result<Vec<u8>> {
        let (space, data) = match img {
            DynamicImage::ImageLuma8(i) => (mozjpeg::ColorSpace::JCS_GRAYSCALE, i.as_raw()),
            DynamicImage::ImageRgb8(i) => (mozjpeg::ColorSpace::JCS_RGB, i.as_raw()),
            _ => return Err(std::io::Error::other("unexpected pixel layout")),
        };
        let mut c = mozjpeg::Compress::new(space);
        c.set_size(w, h);
        c.set_quality(f32::from(quality));
        // Trying every scan layout doubles the time for well under 1% of the size.
        c.set_optimize_scans(false);
        c.set_progressive_mode();
        c.set_optimize_coding(true);
        if space == mozjpeg::ColorSpace::JCS_RGB {
            // Full-resolution color above 90: that is where red text and thin lines visibly smear.
            let px = if quality >= 90 { (1, 1) } else { (2, 2) };
            c.set_chroma_sampling_pixel_sizes(px, px);
        }
        let mut c = c.start_compress(Vec::with_capacity(w * h / 4))?;
        c.write_scanlines(data)?;
        c.finish()
    };
    // libjpeg reports errors by unwinding.
    catch_unwind(AssertUnwindSafe(run)).map_err(|_| Error::internal("the JPEG encoder failed"))?.map_err(Error::internal)
}

/// Quick lossy WebP for thumbnails.
pub fn fast_webp(img: DynamicImage) -> Result<Vec<u8>> {
    let mut config = webp_config(80, false)?;
    config.method = 1;
    let img = if img.color().has_alpha() { img.into_rgba8().into() } else { img.into_rgb8().into() };
    webp_with(&img, &config)
}

fn webp(img: &DynamicImage, quality: u8, lossless: bool) -> Result<Vec<u8>> {
    webp_with(img, &webp_config(quality, lossless)?)
}

fn webp_with(img: &DynamicImage, config: &webp::WebPConfig) -> Result<Vec<u8>> {
    let enc = match img {
        DynamicImage::ImageRgb8(i) => webp::Encoder::from_rgb(i, i.width(), i.height()),
        DynamicImage::ImageRgba8(i) => webp::Encoder::from_rgba(i, i.width(), i.height()),
        _ => return Err(Error::internal("unexpected pixel layout")),
    };
    let out = enc.encode_advanced(config).map_err(|e| Error::internal(format!("WebP encoder: {e:?}")))?;
    Ok(out.to_vec())
}

pub fn webp_config(quality: u8, lossless: bool) -> Result<webp::WebPConfig> {
    let mut c = webp::WebPConfig::new().map_err(|()| Error::internal("WebP encoder version mismatch"))?;
    c.lossless = i32::from(lossless);
    c.quality = if lossless { 60.0 } else { f32::from(quality) };
    c.method = 4;
    c.thread_level = 1;
    c.alpha_quality = if quality >= 80 { 100 } else { 90 };
    Ok(c)
}

fn avif(img: &DynamicImage, quality: u8, exif: Option<&[u8]>) -> Result<Vec<u8>> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut enc =
        ravif::Encoder::new().with_quality(f32::from(quality)).with_alpha_quality(f32::from(quality.max(70))).with_speed(6);
    if let Some(e) = exif {
        enc = enc.with_exif(e);
    }
    let out = match img {
        DynamicImage::ImageRgb8(i) => enc.encode_rgb(ravif::Img::new(i.as_raw().as_rgb(), w, h)),
        DynamicImage::ImageRgba8(i) => enc.encode_rgba(ravif::Img::new(i.as_raw().as_rgba(), w, h)),
        _ => return Err(Error::internal("unexpected pixel layout")),
    };
    Ok(out.map_err(Error::internal)?.avif_file)
}

/// Above this many pixels, optimization gets a lighter preset: the gain stays, the wait does not.
const PNG_HEAVY: u32 = 3_000_000;

fn oxipng_options(pixels: u32) -> oxipng::Options {
    let mut o = oxipng::Options::from_preset(if pixels > PNG_HEAVY { 1 } else { 2 });
    if pixels > PNG_HEAVY {
        o.deflater = oxipng::Deflater::Libdeflater { compression: 7 };
    }
    o.optimize_alpha = true;
    o
}

fn png(img: &DynamicImage) -> Result<Vec<u8>> {
    use oxipng::{BitDepth, ColorType};
    let (w, h) = (img.width(), img.height());
    let gray = ColorType::Grayscale { transparent_shade: None };
    let rgb = ColorType::RGB { transparent_color: None };
    let be = |v: &[u16]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
    let (color, depth, data) = match img {
        DynamicImage::ImageLuma8(i) => (gray, BitDepth::Eight, i.as_raw().clone()),
        DynamicImage::ImageRgb8(i) => (rgb, BitDepth::Eight, i.as_raw().clone()),
        DynamicImage::ImageRgba8(i) => (ColorType::RGBA, BitDepth::Eight, i.as_raw().clone()),
        DynamicImage::ImageLuma16(i) => (gray, BitDepth::Sixteen, be(i.as_raw())),
        DynamicImage::ImageLumaA16(i) => (ColorType::GrayscaleAlpha, BitDepth::Sixteen, be(i.as_raw())),
        DynamicImage::ImageRgb16(i) => (rgb, BitDepth::Sixteen, be(i.as_raw())),
        DynamicImage::ImageRgba16(i) => (ColorType::RGBA, BitDepth::Sixteen, be(i.as_raw())),
        i => (ColorType::RGBA, BitDepth::Eight, i.to_rgba8().into_raw()),
    };
    let raw = oxipng::RawImage::new(w, h, color, depth, data).map_err(Error::internal)?;
    raw.create_optimized_png(&oxipng_options(w.saturating_mul(h))).map_err(Error::internal)
}

pub fn indexed_png(w: u32, h: u32, q: Indexed) -> Result<Vec<u8>> {
    let palette = q.palette.iter().map(|c| rgb::RGBA8::new(c[0], c[1], c[2], c[3])).collect();
    let raw = oxipng::RawImage::new(w, h, oxipng::ColorType::Indexed { palette }, oxipng::BitDepth::Eight, q.indices)
        .map_err(Error::internal)?;
    raw.create_optimized_png(&oxipng_options(w.saturating_mul(h))).map_err(Error::internal)
}

/// Rewrites a PNG file losslessly, keeping its pixels bit for bit.
pub fn optimize_png(bytes: &[u8], pixels: u32, strip: bool) -> Result<Vec<u8>> {
    let mut o = oxipng_options(pixels);
    o.optimize_alpha = false;
    o.max_decompressed_size = Some((crate::decode::MAX_PIXELS * 8) as usize);
    if strip {
        o.strip = oxipng::StripChunks::Safe;
    }
    oxipng::optimize_from_memory(bytes, &o).map_err(Error::corrupt)
}

/// Quick PNG for previews and data that is about to be thrown away.
pub fn fast_png(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = vec![];
    let enc = image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    img.write_with_encoder(enc).map_err(image_error)?;
    Ok(out)
}

/// Centers the image on a transparent square of at most `max` pixels.
pub fn fit_square(img: &DynamicImage, max: u32) -> Result<RgbaImage> {
    let side = img.width().max(img.height()).min(max);
    crate::resize::contain(img, side, side, [0; 4])
}

/// ICO with one square entry per size. Entries of 256 are PNG-compressed, as Windows expects; smaller ones
/// too, which every Windows since Vista reads.
pub fn ico(square: &RgbaImage, sizes: &[u32]) -> Result<Vec<u8>> {
    let src = DynamicImage::from(square.clone());
    let images =
        sizes.iter().map(|s| crate::resize::exact(&src, *s, *s).map(DynamicImage::into_rgba8)).collect::<Result<Vec<_>>>()?;
    ico_from(&images)
}

pub fn ico_from(images: &[RgbaImage]) -> Result<Vec<u8>> {
    let frames = images
        .iter()
        .map(|i| {
            let png = png(&DynamicImage::from(i.clone()))?;
            IcoFrame::with_encoded(png, i.width(), i.height(), ExtendedColorType::Rgba8).map_err(image_error)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut out = vec![];
    IcoEncoder::new(&mut out).encode_images(&frames).map_err(image_error)?;
    Ok(out)
}
