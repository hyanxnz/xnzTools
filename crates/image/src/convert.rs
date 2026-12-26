//! Convert and compress.

use crate::anim::{AnimSettings, AnimWriter, Clip, can_animate};
use crate::decode::{Picture, Source, decode_source, reserve};
use crate::encode::{self, Ready, WHITE, has_transparency};
use crate::format::Format;
use crate::resize;
use crate::save::{Save, edit, format_changed, write};
use std::path::Path;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use {Category::Image as C, FileKind::Image as I};
    r.each(
        ToolSpec::each("image.convert", C, &[I], Produces::Kind(I)).suffix("-converted").live_preview().params(vec![
            Param::select("format", &["webp", "jpg", "png", "avif", "gif", "bmp", "tiff", "ico", "qoi", "tga"], "webp"),
            Param::int("quality", 1, 100, 85).when("format", &["webp", "jpg", "avif"]),
            Param::bool("lossless", false).when("format", &["webp"]),
            Param::color("background", "#ffffff").when("format", &["jpg", "bmp"]).advanced(),
            Param::bool("keep_metadata", true).when("format", &["webp", "jpg", "png", "avif"]).advanced(),
        ]),
        convert,
    );
    r.each(
        ToolSpec::each("image.compress", C, &[I], Produces::Kind(I)).suffix("-compressed").live_preview().params(vec![
            Param::select("mode", &["quality", "max_size"], "quality"),
            Param::int("quality", 1, 100, 75).when("mode", &["quality"]),
            Param::size("max_size", 1_000_000).when("mode", &["max_size"]),
            Param::bool("allow_resize", true).when("mode", &["max_size"]),
            Param::select("format", &["original", "webp", "jpg", "avif"], "original"),
            Param::bool("png_lossless", false).when("format", &["original"]).advanced(),
            Param::bool("keep_metadata", false).advanced(),
        ]),
        compress,
    );
}

fn convert(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let format = Format::from_ext(p.str("format")).ok_or_else(|| Error::param("format", "unknown format"))?;
    let save = Save {
        format: Some(format),
        quality: p.int("quality") as u8,
        lossless: Some(p.bool("lossless") && format == Format::WebP),
        background: p.rgba("background"),
        keep_metadata: p.bool("keep_metadata"),
        ..Default::default()
    };
    edit(ctx, input, &save, Ok)
}

struct Goal {
    max: Option<u64>,
    quality: u8,
    allow_resize: bool,
    keep_metadata: bool,
    png_lossless: bool,
}

/// What a search ended with: the file and, if it had to shrink, its new dimensions.
struct Fit {
    bytes: Vec<u8>,
    resized: Option<(u32, u32)>,
}

fn compress(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let goal = Goal {
        max: (p.str("mode") == "max_size").then(|| p.u64("max_size")),
        quality: p.int("quality") as u8,
        allow_resize: p.bool("allow_resize"),
        keep_metadata: p.bool("keep_metadata"),
        png_lossless: p.bool("png_lossless"),
    };
    if goal.max == Some(0) {
        return Err(Error::param("max_size", "must be more than zero"));
    }
    let src = Source::read(input)?;
    let same_format = p.str("format") == "original" || Format::from_ext(p.str("format")) == Some(src.format);
    let original = src.bytes.len() as u64;
    if same_format && goal.max.is_some_and(|m| original <= m) {
        return keep_original(ctx, input, &src, "already_fits");
    }
    let _mem = reserve(ctx, &src);
    ctx.check()?;

    if let Some(clip) = Clip::open(&src)? {
        let format = if p.str("format") == "webp" { Format::WebP } else { src.format };
        if same_format && can_animate(format) || p.str("format") == "webp" {
            let fit = compress_clip(ctx, &src, clip, format, &goal)?;
            return deliver(ctx, input, &src, format, fit, &goal, None);
        }
    }
    let still = crate::anim::is_animated(&src).then(|| Note::new("first_frame_only"));
    let pic = decode_source(&src)?;
    let format = match Format::from_ext(p.str("format")) {
        Some(f) => f,
        None => compact(src.format, has_transparency(&pic.img)),
    };
    ctx.step(1, 4)?;
    let fit = match (format, goal.max) {
        (Format::Png, max) => compress_png(ctx, &src, pic, max, &goal)?,
        (_, Some(max)) => fit_lossy(ctx, pic, format, max, &goal)?,
        (_, None) => {
            Fit { bytes: encode::prepare(pic, format, WHITE, goal.keep_metadata)?.encode(goal.quality, false)?, resized: None }
        }
    };
    let changed = (p.str("format") == "original" && format != src.format).then(|| format_changed(format));
    deliver(ctx, input, &src, format, fit, &goal, still.or(changed))
}

/// "Same as original" for formats that cannot get smaller: the common format closest in spirit.
fn compact(f: Format, transparent: bool) -> Format {
    match f {
        Format::Jpeg | Format::Png | Format::WebP | Format::Avif | Format::Gif => f,
        _ if transparent => Format::Png,
        _ => Format::Jpeg,
    }
}

fn keep_original(ctx: &Ctx, input: &Path, src: &Source, note: &'static str) -> Result<Outcome> {
    Ok(write(ctx, input, src.format, src.format, &src.bytes)?.with_note(Note::new(note)))
}

fn deliver(ctx: &Ctx, input: &Path, src: &Source, format: Format, fit: Fit, goal: &Goal, note: Option<Note>) -> Result<Outcome> {
    // Another lossy pass has to earn its keep: under 2% saved, the untouched original is the better file.
    let worth_it = fit.bytes.len() as u64 * 100 <= src.bytes.len() as u64 * 98;
    if goal.max.is_none() && !worth_it {
        return keep_original(ctx, input, src, "already_optimal");
    }
    let out = write(ctx, input, src.format, format, &fit.bytes)?;
    let resized = fit.resized.map(|(w, h)| Note::new("resized_to_fit").arg("width", w).arg("height", h));
    Ok(match note.or(resized) {
        Some(n) => out.with_note(n),
        None => out,
    })
}

fn unreachable(max: u64, best: usize) -> Error {
    Error::new(ErrorCode::Unreachable, format!("the smallest result has {best} bytes; the limit is {max}"))
}

fn palette_size(quality: u8) -> usize {
    if quality >= 70 { 256 } else { (usize::from(quality) * 256 / 70).max(8) }
}

fn compress_png(ctx: &Ctx, src: &Source, pic: Picture, max: Option<u64>, goal: &Goal) -> Result<Fit> {
    let pixels = pic.img.width().saturating_mul(pic.img.height());
    let fits = |b: &[u8]| max.is_some_and(|m| b.len() as u64 <= m);
    // Repacking the file itself is exact, whatever its bit depth or color type.
    let lossless = if src.format == Format::Png && (goal.png_lossless || max.is_some()) {
        encode::optimize_png(&src.bytes, pixels, !goal.keep_metadata).ok()
    } else {
        None
    };
    if let Some(b) = &lossless
        && (fits(b) || (goal.png_lossless && max.is_none()))
    {
        return Ok(Fit { bytes: b.clone(), resized: None });
    }
    ctx.step(2, 4)?;
    let ready = encode::prepare(pic, Format::Png, WHITE, goal.keep_metadata)?;
    let Some(max) = max else {
        let bytes =
            if goal.png_lossless { ready.encode(100, true)? } else { ready.encode_palette_png(palette_size(goal.quality))? };
        return Ok(Fit { bytes, resized: None });
    };
    let mut smallest = usize::MAX;
    if !goal.png_lossless {
        for colors in [256, 128, 64, 32, 16] {
            ctx.check()?;
            let b = ready.encode_palette_png(colors)?;
            if fits(&b) {
                return Ok(Fit { bytes: b, resized: None });
            }
            smallest = smallest.min(b.len());
            // Fewer than 64 colors looks worse than fewer pixels.
            if goal.allow_resize && colors == 64 {
                break;
            }
        }
    }
    if let Some(b) = lossless {
        smallest = smallest.min(b.len());
    }
    if !goal.allow_resize {
        return Err(unreachable(max, smallest));
    }
    let lossless = goal.png_lossless;
    shrink(ctx, &ready, max, smallest, |r| if lossless { r.encode(100, true) } else { r.encode_palette_png(128) })
}

/// Lowest quality worth trying before giving up pixels instead.
fn quality_floor(format: Format, allow_resize: bool) -> u8 {
    match format {
        _ if !allow_resize => 1,
        Format::Avif => 35,
        _ => 45,
    }
}

fn fit_lossy(ctx: &Ctx, pic: Picture, format: Format, max: u64, goal: &Goal) -> Result<Fit> {
    let ready = encode::prepare(pic, format, WHITE, goal.keep_metadata)?;
    let floor = quality_floor(format, goal.allow_resize);
    match best_quality(ctx, &ready, max, floor, 95)? {
        Ok(bytes) => Ok(Fit { bytes, resized: None }),
        Err(smallest) if !goal.allow_resize => Err(unreachable(max, smallest)),
        Err(smallest) => shrink(ctx, &ready, max, smallest, |r| r.encode(floor + 10, false)),
    }
}

/// Highest quality in `floor..=ceiling` whose file fits, or the size at `floor` when none does. File size
/// grows roughly exponentially with quality, so interpolating its logarithm lands close in three or four
/// tries where plain bisection takes seven.
pub fn best_quality(ctx: &Ctx, ready: &Ready, max: u64, floor: u8, ceiling: u8) -> Result<Result<Vec<u8>, usize>> {
    let target = (max.max(1) as f64).ln();
    let (mut lo, mut hi) = (i32::from(floor) - 1, i32::from(ceiling) + 1);
    let mut best: Option<Vec<u8>> = None;
    let mut below: Option<(f64, f64)> = None;
    let mut above: Option<(f64, f64)> = None;
    let mut smallest = usize::MAX;
    let mut next = 78.clamp(lo + 1, hi - 1);
    let mut tries = 0;
    while hi - lo > 1 {
        ctx.check()?;
        tries += 1;
        ctx.progress(0.25 + 0.6 * (1.0 - 1.0 / (1.0 + tries as f32 * 0.5)));
        let bytes = ready.encode(next as u8, false)?;
        let point = (f64::from(next), (bytes.len().max(1) as f64).ln());
        smallest = smallest.min(bytes.len());
        if bytes.len() as u64 <= max {
            // Within 3% of the limit nobody can see what another round would gain.
            let close = bytes.len() as f64 >= max as f64 * 0.97;
            (lo, below, best) = (next, Some(point), Some(bytes));
            if close {
                break;
            }
        } else {
            (hi, above) = (next, Some(point));
        }
        let guess = match (below, above) {
            (Some((q0, s0)), Some((q1, s1))) if s1 > s0 => q0 + (q1 - q0) * (target - s0) / (s1 - s0),
            // A single sample: assume 2.5% more bytes per step of quality, and overshoot a little so the
            // next sample is likely to fall on the other side.
            _ => point.0 + (target - point.1) / 0.025 + if point.1 > target { -3.0 } else { 3.0 },
        };
        let (min, max) = (lo + 1, hi - 1);
        if min > max {
            break;
        }
        // Interpolation can stall against one end; every few tries, halve the range instead.
        next = if tries % 4 == 0 { (lo + hi) / 2 } else { guess as i32 }.clamp(min, max);
    }
    Ok(best.ok_or(smallest))
}

/// Scales down step by step until `encode` produces something that fits.
fn shrink(ctx: &Ctx, ready: &Ready, max: u64, start: usize, encode: impl Fn(&Ready) -> Result<Vec<u8>>) -> Result<Fit> {
    let (w, h) = (ready.image().width(), ready.image().height());
    let mut scale = 1.0f64;
    let mut size = start.max(1) as f64;
    let mut smallest = start;
    for i in 0..12 {
        ctx.step(i + 2, 14)?;
        // Bytes follow area; aim slightly under so that one or two rounds are enough.
        scale *= ((max as f64 / size).sqrt() * 0.96).clamp(0.1, 0.95);
        let (nw, nh) = resize::scaled(w, h, scale);
        if nw.min(nh) < 16 && nw.max(nh) < 64 {
            break;
        }
        let bytes = encode(&ready.resized(nw, nh)?)?;
        if bytes.len() as u64 <= max {
            return Ok(Fit { bytes, resized: Some((nw, nh)) });
        }
        smallest = smallest.min(bytes.len());
        size = bytes.len() as f64;
    }
    Err(unreachable(max, smallest))
}

fn compress_clip(ctx: &Ctx, src: &Source, first: Clip, format: Format, goal: &Goal) -> Result<Fit> {
    let mut clip = Some(first);
    let mut run = |settings: AnimSettings, scale: f64| -> Result<(Vec<u8>, (u32, u32))> {
        let mut c = match clip.take() {
            Some(c) => c,
            None => Clip::open(src)?.ok_or_else(|| Error::internal("animation vanished"))?,
        };
        let mut out = AnimWriter::new(format, c.plays, c.count, settings);
        let (mut done, mut dims) = (0, (0, 0));
        while let Some((frame, ms)) = c.next_frame()? {
            ctx.step(done, c.count)?;
            dims = resize::scaled(frame.width(), frame.height(), scale);
            let frame = if scale < 1.0 { resize::rgba(&frame, dims.0, dims.1)? } else { frame };
            out.push(frame, ms)?;
            done += 1;
        }
        Ok((out.finish()?, dims))
    };
    let Some(max) = goal.max else {
        return Ok(Fit { bytes: run(AnimSettings::from_quality(goal.quality), 1.0)?.0, resized: None });
    };
    let mut smallest = usize::MAX;
    for quality in [80, 60, 40] {
        let (bytes, _) = run(AnimSettings::from_quality(quality), 1.0)?;
        if bytes.len() as u64 <= max {
            return Ok(Fit { bytes, resized: None });
        }
        smallest = smallest.min(bytes.len());
        // Far off: go straight to fewer pixels instead of ruining the colors first.
        if goal.allow_resize && bytes.len() as u64 > max * 2 {
            break;
        }
    }
    let mut scale = 1.0;
    let mut size = smallest as f64;
    for _ in 0..if goal.allow_resize { 8 } else { 0 } {
        scale *= ((max as f64 / size).sqrt() * 0.95).clamp(0.1, 0.92);
        let (bytes, dims) = run(AnimSettings::from_quality(60), scale)?;
        if bytes.len() as u64 <= max {
            return Ok(Fit { bytes, resized: Some(dims) });
        }
        smallest = smallest.min(bytes.len());
        size = bytes.len() as f64;
        if dims.0.max(dims.1) < 32 {
            break;
        }
    }
    Err(unreachable(max, smallest))
}

impl Ready {
    pub fn resized(&self, w: u32, h: u32) -> Result<Ready> {
        Ok(self.with_image(resize::exact(self.image(), w, h)?))
    }
}
