//! Animated GIF, WebP and PNG: reading frame by frame and writing without holding the whole clip in memory.

use crate::decode::{Source, check_size, image_error, too_large};
use crate::encode::webp_config;
use crate::format::Format;
use crate::quant;
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, Frames, ImageDecoder, Limits, RgbaImage};
use std::io::Cursor;
use xnz_core::{Error, Result};

pub struct Clip {
    pub count: usize,
    /// 0 repeats forever.
    pub plays: u32,
    frames: Frames<'static>,
}

impl Clip {
    /// `None` when the file holds a single picture.
    pub fn open(src: &Source) -> Result<Option<Self>> {
        if !can_animate(src.format) {
            return Ok(None);
        }
        let (count, plays) = summary(src);
        if count < 2 {
            return Ok(None);
        }
        let (w, h) = canvas(src).ok_or_else(|| Error::corrupt("the animation has no size"))?;
        check_size(w, h)?;
        let data = Cursor::new(src.bytes.clone());
        let frames = match src.format {
            Format::Gif => {
                let mut decoder = GifDecoder::new(data).map_err(image_error)?;
                // Each frame states its own size, which can be far larger than the canvas checked above.
                let mut limits = Limits::default();
                limits.max_alloc = Some(u64::from(w) * u64::from(h) * 12 + (256 << 20));
                decoder.set_limits(limits).map_err(image_error)?;
                decoder.into_frames()
            }
            Format::WebP => WebPDecoder::new(data).map_err(image_error)?.into_frames(),
            Format::Png => PngDecoder::new(data).and_then(PngDecoder::apng).map_err(image_error)?.into_frames(),
            _ => return Ok(None),
        };
        Ok(Some(Self { count, plays, frames }))
    }

    /// The next full canvas and how long it stays, in milliseconds.
    pub fn next_frame(&mut self) -> Result<Option<(RgbaImage, u32)>> {
        let Some(frame) = self.frames.next() else { return Ok(None) };
        let frame = frame.map_err(image_error)?;
        let (n, d) = frame.delay().numer_denom_ms();
        Ok(Some((frame.into_buffer(), n / d.max(1))))
    }
}

/// More than one frame, or more than one page in a TIFF.
pub fn is_animated(src: &Source) -> bool {
    summary(src).0 > 1
}

pub fn frame_count(src: &Source) -> usize {
    summary(src).0
}

/// Pages of a TIFF, leaving out embedded thumbnails.
fn tiff_pages(b: &[u8]) -> usize {
    let little = b.starts_with(b"II");
    let u16_at = |at: usize| {
        b.get(at..at + 2).map(|v| if little { u16::from_le_bytes([v[0], v[1]]) } else { u16::from_be_bytes([v[0], v[1]]) })
    };
    let u32_at = |at: usize| {
        let v = [b.get(at).copied()?, b.get(at + 1).copied()?, b.get(at + 2).copied()?, b.get(at + 3).copied()?];
        Some(if little { u32::from_le_bytes(v) } else { u32::from_be_bytes(v) } as usize)
    };
    let mut pages = 0;
    let mut at = u32_at(4).unwrap_or(0);
    // The limit also ends files whose directories point at each other in a circle.
    for _ in 0..1000 {
        let Some(n) = u16_at(at).filter(|_| at != 0).map(usize::from) else { break };
        let reduced =
            (0..n).map(|i| at + 2 + i * 12).any(|e| u16_at(e) == Some(254) && u32_at(e + 8).is_some_and(|v| v & 1 == 1));
        pages += usize::from(!reduced);
        at = u32_at(at + 2 + n * 12).unwrap_or(0);
    }
    pages.max(1)
}

fn canvas(src: &Source) -> Option<(u32, u32)> {
    let f = src.format.native()?;
    image::ImageReader::with_format(Cursor::new(&src.bytes[..]), f).into_dimensions().ok()
}

/// Number of frames and plays (0 = forever), from the container alone.
fn summary(src: &Source) -> (usize, u32) {
    match src.format {
        Format::Gif => {
            let blocks = gif_blocks(&src.bytes);
            let count = blocks.iter().filter(|b| b.kind == GifBlock::Image).count();
            let repeat = blocks.iter().find(|b| b.kind == GifBlock::Loop).and_then(|b| {
                let d = src.bytes.get(b.start..b.end)?;
                Some(u32::from(u16::from_le_bytes([*d.get(16)?, *d.get(17)?])))
            });
            // The extension counts repetitions after the first play; without it the clip plays once.
            (count, repeat.map_or(1, |n| if n == 0 { 0 } else { n + 1 }))
        }
        Format::WebP => {
            let (mut count, mut plays) = (0, 0);
            for (id, data) in riff_chunks(&src.bytes) {
                match id {
                    b"ANMF" => count += 1,
                    b"ANIM" => plays = data.get(4..6).map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]]))),
                    _ => {}
                }
            }
            (count, plays)
        }
        Format::Png => {
            let (mut count, mut plays, mut animated) = (0, 0, false);
            for (id, data) in png_chunks(&src.bytes) {
                match id {
                    b"acTL" => {
                        animated = true;
                        plays = data.get(4..8).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                    }
                    b"fcTL" => count += 1,
                    _ => {}
                }
            }
            (if animated { count } else { 1 }, plays)
        }
        Format::Tiff => (tiff_pages(&src.bytes), 0),
        _ => (1, 0),
    }
}

pub fn riff_chunks(bytes: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    let mut rest = bytes.get(12..).unwrap_or_default();
    std::iter::from_fn(move || {
        let (id, tail) = rest.split_first_chunk::<4>()?;
        let (len, tail) = tail.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        let data = tail.get(..len)?;
        rest = tail.get(len + (len & 1)..).unwrap_or_default();
        Some((id, data))
    })
}

pub fn png_chunks(bytes: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    let mut rest = bytes.get(8..).unwrap_or_default();
    std::iter::from_fn(move || {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_be_bytes(*len) as usize;
        let (id, tail) = tail.split_first_chunk::<4>()?;
        let data = tail.get(..len)?;
        rest = tail.get(len + 4..).unwrap_or_default();
        Some((id, data))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifBlock {
    /// Signature, screen size and global palette.
    Header,
    Control,
    Image,
    Loop,
    /// Comments, XMP and other application data.
    Extra,
    End,
}

pub struct GifSpan {
    pub kind: GifBlock,
    pub start: usize,
    pub end: usize,
}

/// Splits a GIF into its blocks. Stops quietly at the first thing that is not one.
pub fn gif_blocks(b: &[u8]) -> Vec<GifSpan> {
    fn table(packed: u8) -> usize {
        if packed & 0x80 != 0 { 3 << ((packed & 7) + 1) } else { 0 }
    }
    fn skip_data(b: &[u8], mut at: usize) -> Option<usize> {
        loop {
            match *b.get(at)? {
                0 => return Some(at + 1),
                n => at += 1 + usize::from(n),
            }
        }
    }
    let mut out = vec![];
    let Some(packed) = b.get(10) else { return out };
    let mut at = 13 + table(*packed);
    out.push(GifSpan { kind: GifBlock::Header, start: 0, end: at.min(b.len()) });
    while let Some(intro) = b.get(at) {
        let next = match intro {
            0x21 => {
                let kind = match b.get(at + 1) {
                    Some(0xf9) => GifBlock::Control,
                    Some(0xff) if matches!(b.get(at + 3..at + 14), Some(b"NETSCAPE2.0" | b"ANIMEXTS1.0")) => GifBlock::Loop,
                    _ => GifBlock::Extra,
                };
                skip_data(b, at + 2).map(|end| (kind, end))
            }
            0x2c => b.get(at + 9).and_then(|packed| skip_data(b, at + 11 + table(*packed))).map(|end| (GifBlock::Image, end)),
            0x3b => Some((GifBlock::End, at + 1)),
            _ => None,
        };
        let Some((kind, end)) = next else { break };
        out.push(GifSpan { kind, start: at, end });
        at = end;
        if kind == GifBlock::End {
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct AnimSettings {
    pub quality: u8,
    pub lossless: bool,
    /// GIF only: palette size per frame.
    pub colors: usize,
    /// GIF only: how much a pixel may drift before it is painted again. Higher means smaller files.
    pub tolerance: u8,
}

impl AnimSettings {
    pub fn high() -> Self {
        Self { quality: crate::encode::HIGH_QUALITY, lossless: false, colors: 256, tolerance: 0 }
    }
    pub fn from_quality(quality: u8) -> Self {
        let q = usize::from(quality.clamp(1, 100));
        let colors = if q >= 90 { 256 } else { (q * 2).clamp(16, 256) };
        Self { quality, lossless: false, colors, tolerance: (100 - q as u8) / 5 }
    }
}

pub struct AnimWriter {
    format: Format,
    plays: u32,
    count: usize,
    settings: AnimSettings,
    inner: Option<Inner>,
}

enum Inner {
    Gif(Box<GifWriter>),
    WebP(WebpWriter),
    Apng(Box<ApngWriter>),
}

pub fn can_animate(f: Format) -> bool {
    matches!(f, Format::Gif | Format::WebP | Format::Png)
}

impl AnimWriter {
    /// `count` must be exact for PNG, which stores it up front.
    pub fn new(format: Format, plays: u32, count: usize, settings: AnimSettings) -> Self {
        Self { format, plays, count, settings, inner: None }
    }

    /// Adds a full canvas. All frames must have the size of the first.
    pub fn push(&mut self, frame: RgbaImage, ms: u32) -> Result<()> {
        let inner = match &mut self.inner {
            Some(i) => i,
            slot => {
                let (w, h) = frame.dimensions();
                if w.max(h) > self.format.max_side() {
                    return Err(too_large(format!(
                        "{} is limited to {} pixels per side",
                        self.format.label(),
                        self.format.max_side()
                    )));
                }
                slot.insert(match self.format {
                    Format::Gif => Inner::Gif(Box::new(GifWriter::new(w, h, self.plays, self.settings)?)),
                    Format::WebP => Inner::WebP(WebpWriter::new(w, h, self.plays, self.settings)?),
                    Format::Png => Inner::Apng(Box::new(ApngWriter::new(w, h, self.plays, self.count)?)),
                    f => return Err(Error::unsupported(format!("{} cannot be animated", f.label()))),
                })
            }
        };
        match inner {
            Inner::Gif(w) => w.push(frame, ms),
            Inner::WebP(w) => w.push(&frame, ms),
            Inner::Apng(w) => w.push(frame, ms),
        }
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        match self.inner.ok_or_else(|| Error::corrupt("the animation has no frames"))? {
            Inner::Gif(w) => w.finish(),
            Inner::WebP(w) => w.finish(),
            Inner::Apng(w) => w.finish(),
        }
    }
}

/// A one-picture GIF.
pub fn still_gif(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut w = GifWriter::new(img.width(), img.height(), 1, AnimSettings::high())?;
    w.push(img.clone(), 0)?;
    w.finish()
}

/// Paints only what changed since the previous frame, which is most of what makes a GIF small.
struct GifWriter {
    enc: gif::Encoder<Vec<u8>>,
    settings: AnimSettings,
    /// Written one frame late, because how it must be cleared depends on the frame after it.
    pending: Option<(RgbaImage, u32)>,
    /// The source color each visible pixel had when it was last painted. Comparing with this instead of the
    /// previous frame keeps small differences from adding up unnoticed.
    shown: Option<RgbaImage>,
    ms: u64,
    ticks: u64,
}

impl GifWriter {
    fn new(w: u32, h: u32, plays: u32, settings: AnimSettings) -> Result<Self> {
        let side = |v: u32| u16::try_from(v).map_err(|_| too_large("GIF is limited to 65535 pixels per side"));
        let mut enc = gif::Encoder::new(vec![], side(w)?, side(h)?, &[]).map_err(Error::internal)?;
        match plays {
            0 => enc.set_repeat(gif::Repeat::Infinite).map_err(Error::internal)?,
            1 => {}
            n => enc.set_repeat(gif::Repeat::Finite((n - 1).min(65_535) as u16)).map_err(Error::internal)?,
        }
        Ok(Self { enc, settings, pending: None, shown: None, ms: 0, ticks: 0 })
    }

    fn push(&mut self, mut frame: RgbaImage, ms: u32) -> Result<()> {
        for p in frame.pixels_mut() {
            if p.0[3] < 128 { p.0 = [0; 4] } else { p.0[3] = 255 }
        }
        if let Some((prev, prev_ms)) = self.pending.take() {
            let clear = prev.pixels().zip(frame.pixels()).any(|(a, b)| a.0[3] != 0 && b.0[3] == 0);
            self.write(prev, prev_ms, clear)?;
        }
        self.pending = Some((frame, ms));
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        if let Some((prev, ms)) = self.pending.take() {
            self.write(prev, ms, false)?;
        }
        self.enc.into_inner().map_err(Error::internal)
    }

    /// GIF counts hundredths of a second; rounding the running total keeps long clips in sync.
    fn delay(&mut self, ms: u32) -> u16 {
        self.ms += u64::from(ms);
        let ticks = (self.ms + 5) / 10 - self.ticks;
        self.ticks += ticks;
        ticks.min(65_535) as u16
    }

    fn write(&mut self, img: RgbaImage, ms: u32, clear_after: bool) -> Result<()> {
        let (w, h) = img.dimensions();
        let delay = self.delay(ms);
        let tolerance = self.settings.tolerance;
        let (rect, part) = match &mut self.shown {
            Some(shown) if !clear_after => {
                let changed =
                    |a: &[u8; 4], b: &[u8; 4]| b[3] != 0 && (a[3] == 0 || (0..3).any(|i| a[i].abs_diff(b[i]) > tolerance));
                let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
                for ((x, y, p), s) in img.enumerate_pixels().zip(shown.pixels()) {
                    if changed(&s.0, &p.0) {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
                if x0 > x1 {
                    // Nothing moved: a single invisible pixel carries the delay.
                    (x0, y0, x1, y1) = (0, 0, 0, 0);
                }
                let part = RgbaImage::from_fn(x1 - x0 + 1, y1 - y0 + 1, |x, y| {
                    let (now, was) = (img.get_pixel(x + x0, y + y0), shown.get_pixel_mut(x + x0, y + y0));
                    if changed(&was.0, &now.0) {
                        *was = *now;
                        *now
                    } else {
                        image::Rgba([0; 4])
                    }
                });
                ((x0, y0), part)
            }
            shown => {
                *shown = (!clear_after).then(|| img.clone());
                ((0, 0), img)
            }
        };
        if clear_after {
            self.shown = Some(RgbaImage::new(w, h));
        }
        let q = quant::quantize(&part, self.settings.colors);
        let frame = gif::Frame {
            delay,
            dispose: if clear_after { gif::DisposalMethod::Background } else { gif::DisposalMethod::Keep },
            transparent: q.palette.iter().position(|c| c[3] == 0).map(|i| i as u8),
            left: rect.0 as u16,
            top: rect.1 as u16,
            width: part.width() as u16,
            height: part.height() as u16,
            palette: Some(q.palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect()),
            buffer: q.indices.into(),
            ..Default::default()
        };
        self.enc.write_frame(&frame).map_err(Error::internal)
    }
}

/// libwebp's animation encoder. Used directly because the `webp` crate buffers every frame and guesses the
/// duration of the last one.
struct WebpWriter {
    enc: *mut libwebp_sys::WebPAnimEncoder,
    config: webp::WebPConfig,
    size: (u32, u32),
    clock: i32,
}

impl WebpWriter {
    fn new(w: u32, h: u32, plays: u32, s: AnimSettings) -> Result<Self> {
        use libwebp_sys as ffi;
        let mut options = std::mem::MaybeUninit::<ffi::WebPAnimEncoderOptions>::uninit();
        // SAFETY: the init function fills `options` when it returns non-zero, and the encoder copies it.
        let enc = unsafe {
            if ffi::WebPAnimEncoderOptionsInitInternal(options.as_mut_ptr(), ffi::WEBP_MUX_ABI_VERSION as i32) == 0 {
                return Err(Error::internal("WebP encoder version mismatch"));
            }
            let mut options = options.assume_init();
            options.anim_params.loop_count = plays.min(65_535) as i32;
            ffi::WebPAnimEncoderNewInternal(w as i32, h as i32, &options, ffi::WEBP_MUX_ABI_VERSION as i32)
        };
        if enc.is_null() {
            return Err(Error::internal("could not start the WebP encoder"));
        }
        Ok(Self { enc, config: webp_config(s.quality, s.lossless)?, size: (w, h), clock: 0 })
    }

    fn push(&mut self, frame: &RgbaImage, ms: u32) -> Result<()> {
        use libwebp_sys as ffi;
        if frame.dimensions() != self.size {
            return Err(Error::internal("frames of different sizes"));
        }
        let mut pic = ffi::WebPPicture::new().map_err(|()| Error::internal("WebP encoder version mismatch"))?;
        pic.use_argb = 1;
        pic.width = self.size.0 as i32;
        pic.height = self.size.1 as i32;
        // SAFETY: the buffer holds exactly width * height * 4 bytes, `pic` is freed on every path, and
        // `self.enc` is a live encoder until `drop`.
        let ok = unsafe {
            let ok = ffi::WebPPictureImportRGBA(&mut pic, frame.as_raw().as_ptr(), pic.width * 4) != 0
                && ffi::WebPAnimEncoderAdd(self.enc, &mut pic, self.clock, &self.config) != 0;
            ffi::WebPPictureFree(&mut pic);
            ok
        };
        self.clock = self.clock.saturating_add(ms.min(0x00ff_ffff) as i32);
        if ok { Ok(()) } else { Err(self.error()) }
    }

    fn finish(self) -> Result<Vec<u8>> {
        use libwebp_sys as ffi;
        let mut data = ffi::WebPData::default();
        // SAFETY: a null frame marks the end; on success `data` owns a buffer that is copied, then freed.
        unsafe {
            if ffi::WebPAnimEncoderAdd(self.enc, std::ptr::null_mut(), self.clock, std::ptr::null()) == 0
                || ffi::WebPAnimEncoderAssemble(self.enc, &mut data) == 0
                || data.bytes.is_null()
            {
                return Err(self.error());
            }
            let out = std::slice::from_raw_parts(data.bytes, data.size).to_vec();
            ffi::WebPDataClear(&mut data);
            Ok(out)
        }
    }

    fn error(&self) -> Error {
        // SAFETY: returns a NUL-terminated string owned by the encoder, or null.
        let text = unsafe {
            let p = libwebp_sys::WebPAnimEncoderGetError(self.enc);
            if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        Error::internal(format!("WebP encoder: {text}"))
    }
}

impl Drop for WebpWriter {
    fn drop(&mut self) {
        // SAFETY: created in `new`, deleted only here.
        unsafe { libwebp_sys::WebPAnimEncoderDelete(self.enc) }
    }
}

struct ApngWriter {
    out: png::Writer<SharedVec>,
    buf: SharedVec,
    prev: Option<RgbaImage>,
}

/// `png::Writer` does not give its sink back, so both sides hold it.
#[derive(Clone, Default)]
struct SharedVec(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for SharedVec {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl ApngWriter {
    fn new(w: u32, h: u32, plays: u32, count: usize) -> Result<Self> {
        let buf = SharedVec::default();
        let mut enc = png::Encoder::new(buf.clone(), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(count as u32, plays).map_err(Error::internal)?;
        Ok(Self { out: enc.write_header().map_err(Error::internal)?, buf, prev: None })
    }

    fn push(&mut self, frame: RgbaImage, ms: u32) -> Result<()> {
        let (w, h) = frame.dimensions();
        let (mut x0, mut y0, mut x1, mut y1) = (0, 0, w - 1, h - 1);
        if let Some(prev) = &self.prev {
            (x0, y0, x1, y1) = (w, h, 0, 0);
            for ((x, y, a), b) in frame.enumerate_pixels().zip(prev.pixels()) {
                if a != b {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
            if x0 > x1 {
                (x0, y0, x1, y1) = (0, 0, 0, 0);
            }
        }
        let part = image::imageops::crop_imm(&frame, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image();
        let run = |out: &mut png::Writer<SharedVec>| -> Result<(), png::EncodingError> {
            out.set_frame_position(0, 0)?;
            out.set_frame_dimension(part.width(), part.height())?;
            out.set_frame_position(x0, y0)?;
            let (n, d) = if ms > 65_535 { ((ms / 1000).min(65_535) as u16, 1) } else { (ms as u16, 1000) };
            out.set_frame_delay(n, d)?;
            out.set_blend_op(png::BlendOp::Source)?;
            out.write_image_data(&part)
        };
        run(&mut self.out).map_err(Error::internal)?;
        self.prev = Some(frame);
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>> {
        self.out.finish().map_err(Error::internal)?;
        Ok(std::mem::take(&mut *self.buf.0.borrow_mut()))
    }
}
