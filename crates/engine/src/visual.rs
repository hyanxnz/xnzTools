//! Pictures and basic facts about any file the app can show, whichever domain it belongs to.

use serde::Serialize;
use std::path::Path;
use xnz_core::{Env, Error, FileKind, Result};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Probe {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub animated: bool,
}

pub fn probe(env: &Env, path: &Path) -> Result<Probe> {
    match FileKind::detect(path) {
        FileKind::Image | FileKind::Svg => {
            let i = xnz_image::probe(path)?;
            Ok(Probe { width: Some(i.width), height: Some(i.height), animated: i.animated, ..Default::default() })
        }
        FileKind::Video | FileKind::Audio => {
            let info = xnz_media::probe_media(env, path)?;
            let size = info.video().map(|v| v.display_size());
            Ok(Probe { width: size.map(|s| s.0), height: size.map(|s| s.1), duration: info.duration, ..Default::default() })
        }
        FileKind::Pdf => {
            let pages = xnz_pdf::page_sizes(path, None)?;
            // Matches the picture `thumbnail` draws for the preview, in points.
            let first = pages.first().map(|p| (p.0.round() as u32, p.1.round() as u32));
            Ok(Probe { width: first.map(|s| s.0), height: first.map(|s| s.1), pages: Some(pages.len()), ..Default::default() })
        }
        _ => Ok(Probe::default()),
    }
}

/// An encoded picture (PNG, JPEG or WebP) that fits in a square of `size` pixels.
pub fn thumbnail(env: &Env, path: &Path, size: u32) -> Result<Vec<u8>> {
    match FileKind::detect(path) {
        FileKind::Image | FileKind::Svg => xnz_image::thumbnail(path, size),
        FileKind::Video | FileKind::Audio => xnz_media::video_thumbnail(env, path, size, None),
        FileKind::Pdf => page(path, 0, size, ""),
        _ => Err(Error::unsupported("this kind of file has no picture")),
    }
}

/// A frame of a video at a moment, in seconds.
pub fn frame(env: &Env, path: &Path, size: u32, at: f64) -> Result<Vec<u8>> {
    xnz_media::video_thumbnail(env, path, size, Some(at))
}

/// The sound of a file drawn over time: white on transparent, `size` pixels wide.
pub fn wave(env: &Env, path: &Path, size: u32) -> Result<Vec<u8>> {
    xnz_media::waveform(env, path, size, size / 12)
}

/// One page of a PDF as PNG.
pub fn page(path: &Path, index: usize, size: u32, password: &str) -> Result<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let img = xnz_pdf::render_page(path, Some(password).filter(|p| !p.is_empty()), index, size)?;
    let mut out = vec![];
    img.write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Up))
        .map_err(|e| Error::internal(e.to_string()))?;
    Ok(out)
}
