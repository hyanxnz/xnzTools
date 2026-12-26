//! Shared life of an "edit this image" tool: decode, change the pixels, write in the right format. Animated
//! files go through frame by frame, so every tool built on this keeps animations without extra work.

use crate::anim::{AnimSettings, AnimWriter, Clip, can_animate, is_animated, riff_chunks};
use crate::decode::{Picture, Source, decode_source, reserve};
use crate::encode::{self, HIGH_QUALITY, WHITE, has_transparency};
use crate::format::Format;
use image::DynamicImage;
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::{Ctx, Note, Outcome, Result};

pub struct Save {
    /// `None` keeps the input's format.
    pub format: Option<Format>,
    pub quality: u8,
    /// `None` stays lossless only if the input was a lossless WebP.
    pub lossless: Option<bool>,
    /// Shows through where the output cannot be transparent.
    pub background: [u8; 4],
    pub keep_metadata: bool,
    /// The edit may add transparency: use PNG when the format has none, instead of filling it.
    pub transparent: bool,
    /// Convert to plain sRGB first, for edits whose math depends on what the numbers mean.
    pub srgb: bool,
}

impl Default for Save {
    fn default() -> Self {
        Self {
            format: None,
            quality: HIGH_QUALITY,
            lossless: None,
            background: WHITE,
            keep_metadata: true,
            transparent: false,
            srgb: false,
        }
    }
}

/// Applies `edit` to the image, or to each frame, and writes the result.
pub fn edit(ctx: &Ctx, input: &Path, save: &Save, mut edit: impl FnMut(DynamicImage) -> Result<DynamicImage>) -> Result<Outcome> {
    let src = Source::read(input)?;
    let _mem = reserve(ctx, &src);
    ctx.check()?;
    if let Some(mut clip) = Clip::open(&src)? {
        let format = save.format.unwrap_or(src.format);
        if can_animate(format) {
            let settings =
                AnimSettings { lossless: save.lossless.unwrap_or_else(|| is_lossless_webp(&src)), ..AnimSettings::high() };
            let settings = AnimSettings { quality: save.quality, ..settings };
            let mut out = AnimWriter::new(format, clip.plays, clip.count, settings);
            let mut done = 0;
            while let Some((frame, ms)) = clip.next_frame()? {
                ctx.step(done, clip.count)?;
                out.push(edit(frame.into())?.into_rgba8(), ms)?;
                done += 1;
            }
            return write(ctx, input, src.format, format, &out.finish()?);
        }
    }
    let mut pic = decode_source(&src)?;
    if save.srgb {
        let exif = pic.exif.take();
        pic = Picture { img: pic.into_srgb(), icc: None, exif };
    }
    ctx.step(1, 3)?;
    let pic = Picture { img: edit(pic.img)?, ..pic };
    ctx.step(2, 3)?;
    let mut format = save.format.unwrap_or_else(|| src.format.writable(has_transparency(&pic.img)));
    if save.transparent && !format.supports_alpha() && has_transparency(&pic.img) {
        format = Format::Png;
    }
    let lossless = save.lossless.unwrap_or_else(|| is_lossless_webp(&src));
    let bytes = encode::prepare(pic, format, save.background, save.keep_metadata)?.encode(save.quality, lossless)?;
    ctx.check()?;
    let out = write(ctx, input, src.format, format, &bytes)?;
    Ok(match () {
        () if is_animated(&src) => out.with_note(Note::new("first_frame_only")),
        () if save.format.is_none() && format != src.format => out.with_note(format_changed(format)),
        () => out,
    })
}

pub fn format_changed(to: Format) -> Note {
    Note::new("format_changed").arg("format", to.label())
}

/// Whether the main picture is VP8L, WebP's lossless codec.
pub fn is_lossless_webp(src: &Source) -> bool {
    src.format == Format::WebP
        && riff_chunks(&src.bytes)
            .find_map(|(id, data)| match id {
                b"VP8L" => Some(true),
                b"VP8 " | b"ALPH" => Some(false),
                b"ANMF" => Some(data.get(16..20) == Some(b"VP8L".as_slice())),
                _ => None,
            })
            .unwrap_or(false)
}

/// Keeps `.jpeg` as `.jpeg`; otherwise the extension states what is really inside.
pub fn output_path(ctx: &Ctx, input: &Path, from: Format, to: Format) -> PathBuf {
    let ext = ext_of(input);
    if from == to && Format::from_ext(&ext) == Some(to) { ctx.output(&ext) } else { ctx.output(to.ext()) }
}

pub fn write(ctx: &Ctx, input: &Path, from: Format, to: Format, bytes: &[u8]) -> Result<Outcome> {
    let out = output_path(ctx, input, from, to);
    std::fs::write(&out, bytes)?;
    Ok(Outcome::file(out))
}
