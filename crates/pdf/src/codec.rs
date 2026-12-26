//! Compressing pixels and bytes for storage inside a PDF.

use lopdf::Dictionary;
use std::panic::{AssertUnwindSafe, catch_unwind};
use xnz_core::{Error, Result};

/// 8-bit samples, one (gray) or three (RGB) per pixel, without padding.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub data: Vec<u8>,
}

impl Pixels {
    /// `None` when there is less data than the dimensions call for.
    pub fn new(width: u32, height: u32, channels: u8, mut data: Vec<u8>) -> Option<Self> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(usize::from(channels))?;
        if len == 0 || data.len() < len {
            return None;
        }
        data.truncate(len);
        Some(Self { width, height, channels, data })
    }

    pub fn jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        let run = || -> std::io::Result<Vec<u8>> {
            let gray = self.channels == 1;
            let space = if gray { mozjpeg::ColorSpace::JCS_GRAYSCALE } else { mozjpeg::ColorSpace::JCS_RGB };
            let mut c = mozjpeg::Compress::new(space);
            c.set_size(self.width as usize, self.height as usize);
            c.set_quality(f32::from(quality));
            // Trying every scan layout doubles the time for well under 1% of the size.
            c.set_optimize_scans(false);
            c.set_optimize_coding(true);
            if !gray {
                let px = if quality >= 90 { (1, 1) } else { (2, 2) };
                c.set_chroma_sampling_pixel_sizes(px, px);
            }
            let mut c = c.start_compress(Vec::with_capacity(self.data.len() / 8))?;
            c.write_scanlines(&self.data)?;
            c.finish()
        };
        // libjpeg reports errors by unwinding.
        let done = catch_unwind(AssertUnwindSafe(run)).map_err(|_| Error::internal("the JPEG encoder failed"))?;
        done.map_err(Error::internal)
    }

    /// Lossless data for a FlateDecode stream using the returned decode parameters.
    pub fn flate(&self, level: i32) -> (Vec<u8>, Dictionary) {
        let (stride, bpp) = (self.width as usize * usize::from(self.channels), usize::from(self.channels));
        let mut rows = Vec::with_capacity((stride + 1) * self.height as usize);
        let zero = vec![0; stride];
        let mut above = &zero[..];
        let mut best = Vec::with_capacity(stride);
        let mut attempt = Vec::with_capacity(stride);
        for row in self.data.chunks_exact(stride) {
            let (mut kind, mut lowest) = (0, u64::MAX);
            for filter in 0..5u8 {
                attempt.clear();
                attempt.extend(row.iter().enumerate().map(|(i, v)| {
                    let (left, corner) = if i >= bpp { (row[i - bpp], above[i - bpp]) } else { (0, 0) };
                    v.wrapping_sub(predict(filter, left, above[i], corner))
                }));
                // PNG's own heuristic: small differences compress best.
                let score = attempt.iter().map(|b| u64::from((*b as i8).unsigned_abs())).sum();
                if score < lowest {
                    (kind, lowest) = (filter, score);
                    std::mem::swap(&mut best, &mut attempt);
                }
            }
            rows.push(kind);
            rows.extend_from_slice(&best);
            above = row;
        }
        let mut params = Dictionary::new();
        params.set("Predictor", 15);
        params.set("Colors", i64::from(self.channels));
        params.set("Columns", i64::from(self.width));
        (deflate(&rows, level), params)
    }
}

fn predict(filter: u8, left: u8, up: u8, corner: u8) -> u8 {
    match filter {
        1 => left,
        2 => up,
        3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
        4 => {
            let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
            let (da, db, dc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
            if da <= db && da <= dc {
                left
            } else if db <= dc {
                up
            } else {
                corner
            }
        }
        _ => 0,
    }
}

/// zlib compression; levels go from 1 to 12.
pub fn deflate(data: &[u8], level: i32) -> Vec<u8> {
    let mut c = libdeflater::Compressor::new(libdeflater::CompressionLvl::new(level).unwrap_or_default());
    let mut out = vec![0; c.zlib_compress_bound(data.len())];
    // The buffer has the size the library asked for, so this cannot run out of space.
    let len = c.zlib_compress(data, &mut out).unwrap_or(0);
    out.truncate(len);
    out
}

/// Records the resolution in a PNG, so that it prints at the size of the original page.
pub fn set_png_dpi(png: &mut Vec<u8>, dpi: f64) {
    // Signature and IHDR take 33 bytes, and pHYs has to come before the pixel data.
    if png.len() < 33 {
        return;
    }
    let per_meter = ((dpi / 0.0254).round() as u32).to_be_bytes();
    let body = [b"pHYs", &per_meter[..], &per_meter[..], &[1]].concat();
    let crc = libdeflater::crc32(&body);
    let chunk = [&9u32.to_be_bytes()[..], &body, &crc.to_be_bytes()].concat();
    png.splice(33..33, chunk);
}

pub struct Jpeg {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub components: u8,
    /// Written by a program that follows Adobe's conventions.
    pub adobe: bool,
}

/// A JPEG without the parts that are not needed to show it: camera data, location, comments,
/// thumbnails and videos attached by phones. `None` for damaged files and for kinds a PDF cannot
/// hold (lossless, arithmetic, 12 bits).
pub fn bare_jpeg(data: &[u8]) -> Option<Jpeg> {
    if !data.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut out = vec![0xff, 0xd8];
    let (mut frame, mut adobe) = (None, false);
    let mut at = 2;
    loop {
        if *data.get(at)? != 0xff {
            return None;
        }
        let marker = *data.get(at + 1)?;
        if marker == 0xff {
            at += 1;
            continue;
        }
        if marker == 0xd9 {
            out.extend([0xff, 0xd9]);
            break;
        }
        let len = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        let mut end = at + 2 + len.max(2);
        let segment = data.get(at..end)?;
        match marker {
            // Baseline, extended and progressive, 8 bits per sample.
            0xc0..=0xc2 if *segment.get(4)? == 8 => {
                let side = |i: usize| Some(u32::from(u16::from_be_bytes([*segment.get(i)?, *segment.get(i + 1)?])));
                frame = Some((side(7)?, side(5)?, *segment.get(9)?));
            }
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
            0xee => adobe = segment.get(4..9) == Some(b"Adobe"),
            _ => {}
        }
        if marker == 0xda {
            // Compressed data follows, up to the next real marker.
            loop {
                match (*data.get(end)?, *data.get(end + 1)?) {
                    (0xff, 0x00 | 0xd0..=0xd7) => end += 2,
                    (0xff, _) => break,
                    _ => end += 1,
                }
            }
        }
        if !matches!(marker, 0xe1..=0xed | 0xef | 0xfe) {
            out.extend_from_slice(data.get(at..end)?);
        }
        at = end;
    }
    let (width, height, components) = frame.filter(|(w, h, _)| *w > 0 && *h > 0)?;
    Some(Jpeg { data: out, width, height, components, adobe })
}
