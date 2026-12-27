//! The one way images get into memory: size limits, memory reservation, orientation and color handled here.

use crate::color;
use crate::format::Format;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageReader, Limits};
use std::io::{Cursor, Read};
use std::path::Path;
use xnz_core::memory::MemoryGuard;
use xnz_core::{Ctx, Error, ErrorCode, Result};

pub const MAX_PIXELS: u64 = 400_000_000;
const MAX_FILE: u64 = 2 << 30;

/// An image file in memory, not decoded yet.
pub struct Source {
    pub bytes: Vec<u8>,
    pub format: Format,
}

impl Source {
    pub fn read(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        if len > MAX_FILE {
            return Err(too_large(format!("the file has {len} bytes; images are limited to {MAX_FILE}")));
        }
        let mut bytes = Vec::with_capacity(len as usize);
        file.take(MAX_FILE).read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            return Err(Error::corrupt("the file is empty"));
        }
        let format = Format::detect(&bytes, path).ok_or_else(|| Error::unsupported("not a known image format"))?;
        Ok(Self { bytes, format })
    }
}

/// Decoded pixels, already upright.
#[derive(Clone)]
pub struct Picture {
    pub img: DynamicImage,
    /// Only present when it changes how the pixels look.
    pub icc: Option<Vec<u8>>,
    /// Raw EXIF block as found; the orientation in it no longer applies.
    pub exif: Option<Vec<u8>>,
}

impl Picture {
    pub fn new(img: DynamicImage) -> Self {
        Self { img, icc: None, exif: None }
    }
    /// Pixels in plain sRGB, for tools that measure or mix colors.
    pub fn into_srgb(self) -> DynamicImage {
        match &self.icc {
            Some(icc) => color::to_srgb(self.img, icc),
            None => self.img,
        }
    }
}

pub fn too_large(detail: impl Into<String>) -> Error {
    Error::new(ErrorCode::TooLarge, detail)
}

pub fn check_size(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(Error::corrupt("the image has no pixels"));
    }
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(too_large(format!("{w}x{h} is over the limit of {} megapixels", MAX_PIXELS / 1_000_000)));
    }
    Ok(())
}

pub fn image_error(e: ImageError) -> Error {
    match e {
        ImageError::Unsupported(e) => Error::unsupported(e.to_string()),
        ImageError::Limits(e) => too_large(e.to_string()),
        ImageError::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => e.into(),
        e => Error::corrupt(e),
    }
}

/// Waits for memory to hold the source, the result and the encoder's buffers for one image. Call it once
/// per run: two runs each holding one reservation and waiting for a second would never finish.
pub fn reserve(ctx: &Ctx, src: &Source) -> MemoryGuard {
    let (w, h) = dimensions(src).unwrap_or((4000, 3000));
    ctx.reserve(u64::from(w) * u64::from(h) * 12)
}

/// Reads and decodes one image within the job's memory budget.
pub fn decode(ctx: &Ctx, path: &Path) -> Result<(Picture, Source, MemoryGuard)> {
    let src = Source::read(path)?;
    let guard = reserve(ctx, &src);
    ctx.check()?;
    let pic = decode_source(&src)?;
    ctx.check()?;
    Ok((pic, src, guard))
}

pub fn decode_path(path: &Path) -> Result<Picture> {
    decode_source(&Source::read(path)?)
}

/// Decodes the first frame.
pub fn decode_source(src: &Source) -> Result<Picture> {
    match src.format.native() {
        Some(f) => match native(src, f) {
            // Rare variants (JPEG-compressed TIFF, odd BMPs) that the system codec may still know.
            Err(e) if e.code == ErrorCode::Unsupported => system_decode(src, None).map_err(|_| e),
            r => r,
        },
        None => system_decode(src, None),
    }
}

/// Width and height as stored, without decoding pixels or applying orientation.
fn dimensions(src: &Source) -> Option<(u32, u32)> {
    let f = src.format.native()?;
    ImageReader::with_format(Cursor::new(&src.bytes[..]), f).into_dimensions().ok()
}

fn native(src: &Source, format: image::ImageFormat) -> Result<Picture> {
    let mut reader = ImageReader::with_format(Cursor::new(&src.bytes[..]), format);
    let mut limits = Limits::default();
    // 16-bit RGBA at the pixel limit would not fit; formats that deep are never that large in practice.
    limits.max_alloc = Some(MAX_PIXELS * 5);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    // `from_decoder` asks for the memory before the decoder looks at its limits.
    limits.reserve(decoder.total_bytes()).map_err(image_error)?;
    let icc = decoder.icc_profile().unwrap_or_default();
    let exif = decoder.exif_metadata().unwrap_or_default();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    if src.format == Format::Hdr {
        img = tone_map(img);
    }
    img.apply_orientation(orientation);
    Ok(Picture { img, icc: color::useful_icc(icc), exif })
}

/// Radiance files hold linear light; screens expect sRGB. Highlights above 1.0 are rolled off, not clipped.
fn tone_map(img: DynamicImage) -> DynamicImage {
    let hdr = img.into_rgb32f();
    let (w, h) = hdr.dimensions();
    let mut out = image::RgbImage::new(w, h);
    for (o, i) in out.pixels_mut().zip(hdr.pixels()) {
        let peak = i.0.iter().copied().fold(0.0f32, f32::max);
        let scale = if peak > 0.8 { (0.8 + 0.2 * (1.0 - (-(peak - 0.8)).exp())) / peak } else { 1.0 };
        o.0 = i.0.map(|c| color::linear_to_srgb(c * scale));
    }
    out.into()
}

#[cfg(windows)]
pub fn system_decode(src: &Source, thumbnail: Option<u32>) -> Result<Picture> {
    crate::wic::decode(src, thumbnail)
}

#[cfg(not(windows))]
pub fn system_decode(src: &Source, _: Option<u32>) -> Result<Picture> {
    Err(Error::unsupported(format!("{} images cannot be opened on this system", src.format.label())))
}
