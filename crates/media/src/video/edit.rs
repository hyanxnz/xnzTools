//! Edits that change the picture or its timing.

use super::{encoder_param, open, tool, unchanged};
use crate::audio::effects::tempo_chain;
use crate::encode::Engine;
use crate::reencode::{Audio, Reencode, SQUARE};
use crate::sized::scaled;
use std::path::Path;
use xnz_core::{Ctx, Error, ErrorCode, Note, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.speed", Produces::Same).suffix("-speed").params(vec![
            Param::float("speed", 0.25, 4.0, 0.05, 2.0).unit("x"),
            Param::select("audio", &["keep_pitch", "shift_pitch", "drop"], "keep_pitch"),
            encoder_param(),
        ]),
        speed,
    );
    r.each(
        tool("video.resize", Produces::Same).suffix("-resized").params(vec![
            Param::select("resolution", &["original", "2160", "1440", "1080", "720", "480", "360", "custom"], "720"),
            Param::int("width", 16, 7680, 1280).unit("px").when("resolution", &["custom"]),
            Param::select("fps", &["original", "60", "30", "24", "15"], "original"),
            Param::bool("upscale", false).advanced(),
            encoder_param(),
        ]),
        resize,
    );
    r.each(
        tool("video.crop", Produces::Same).suffix("-cropped").params(vec![
            Param::select("ratio", &["9:16", "1:1", "4:5", "16:9", "4:3", "21:9", "custom"], "9:16"),
            Param::select("position", &["center", "top", "bottom", "left", "right"], "center").when("ratio", RATIOS),
            Param::int("x", 0, 16384, 0).unit("px").when("ratio", &["custom"]),
            Param::int("y", 0, 16384, 0).unit("px").when("ratio", &["custom"]),
            Param::int("width", 16, 16384, 640).unit("px").when("ratio", &["custom"]),
            Param::int("height", 16, 16384, 640).unit("px").when("ratio", &["custom"]),
            encoder_param(),
        ]),
        crop,
    );
    r.each(
        tool("video.rotate", Produces::Same).suffix("-rotated").params(vec![
            Param::select("angle", &["90", "180", "270", "0"], "90"),
            Param::select("flip", &["none", "horizontal", "vertical"], "none"),
            encoder_param(),
        ]),
        rotate,
    );
}

const RATIOS: &[&str] = &["9:16", "1:1", "4:5", "16:9", "4:3", "21:9"];

fn finish(ctx: &Ctx, ff: &crate::ffmpeg::Ff, job: Reencode) -> Result<Outcome> {
    let out = ctx.output(&job.target.ext);
    Ok(Outcome::file(job.run(ff, out)?.0))
}

fn speed(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let speed = p.f64("speed");
    if (speed - 1.0).abs() < 1e-3 {
        return Err(Error::new(ErrorCode::NothingToDo, "the speed is already 1x"));
    }
    let (ff, info, length) = open(ctx, input)?;
    let mut job = Reencode::like_source(input, &info, length / speed, Engine::from(p))?;
    job = job.filter(format!("setpts=PTS/{speed}"));
    if speed > 1.0 {
        // Otherwise a 2x video would carry twice the frames per second.
        job = job.filter(format!("fps={}", info.need_video()?.fps.unwrap_or(30.0)));
    }
    let per_track = |f: &dyn Fn(u32) -> String| {
        Audio::Filters(info.of(crate::probe::StreamKind::Audio).map(|s| f(s.sample_rate.max(8000))).collect())
    };
    job.audio = match p.str("audio") {
        "drop" => Audio::Drop,
        "shift_pitch" => per_track(&|rate| format!("asetrate={},aresample={rate}", (f64::from(rate) * speed).round())),
        _ => per_track(&|_| tempo_chain(speed)),
    };
    job.subtitles = false;
    job.chapters = false;
    finish(ctx, &ff, job)
}

fn resize(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let (w, h) = video.display_size();
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    let wanted = match p.str("resolution") {
        "original" => None,
        "custom" => {
            let width = p.f64("width");
            Some((even(width), even(width * f64::from(h) / f64::from(w))))
        }
        // "1080p" names the shorter side, so vertical videos get 1080x1920.
        preset => {
            let short: u32 = preset.parse().map_err(Error::internal)?;
            let factor = f64::from(short) / f64::from(w.min(h).max(1));
            let grown = (even(f64::from(w) * factor), even(f64::from(h) * factor));
            Some(if factor <= 1.0 { scaled((w, h), short) } else { grown })
        }
    };
    let enlarges = |(nw, nh): (u32, u32)| nw > w + 1 || nh > h + 1;
    let size = wanted.filter(|s| p.bool("upscale") || !enlarges(*s)).filter(|s| *s != (w, h));
    let fps = p.str("fps").parse::<f64>().ok().filter(|f| video.fps.is_none_or(|v| *f < v - 0.01));
    if size.is_none() && fps.is_none() {
        if wanted.is_none() && p.str("fps") == "original" {
            return Err(Error::new(ErrorCode::NothingToDo, "choose a new resolution or frame rate"));
        }
        // In a batch with mixed sizes, the ones already small enough go through as they are.
        return Ok(unchanged(ctx, input)?.with_note(Note::new("already_small_enough")));
    }
    let mut job = Reencode::like_source(input, &info, length, Engine::from(p))?;
    if let Some(f) = fps {
        job = job.filter(format!("fps={f}"));
    }
    if let Some((w, h)) = size {
        job = job.filter(format!("scale={w}:{h}:flags=lanczos,setsar=1"));
    }
    finish(ctx, &ff, job)
}

fn crop(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let (w, h) = video.display_size();
    let (cw, ch, x, y) = if p.str("ratio") == "custom" {
        let area = (p.u32("width"), p.u32("height"), p.u32("x"), p.u32("y"));
        for (key, start, len, max) in [("width", area.2, area.0, w), ("height", area.3, area.1, h)] {
            if u64::from(start) + u64::from(len) > u64::from(max) {
                return Err(Error::param(key, format!("the area leaves the picture, which is {w}x{h}")));
            }
        }
        area
    } else {
        ratio_area((w, h), p.str("ratio"), p.str("position"))?
    };
    if (cw, ch) == (w, h) {
        return Ok(unchanged(ctx, input)?.with_note(Note::new("already_this_shape")));
    }
    let mut job = Reencode::like_source(input, &info, length, Engine::from(p))?;
    if video.sar.0 != video.sar.1 {
        job = job.filter(SQUARE);
    }
    finish(ctx, &ff, job.filter(format!("crop={cw}:{ch}:{x}:{y}")))
}

/// Largest area with the given shape, pushed towards `position`.
fn ratio_area((w, h): (u32, u32), ratio: &str, position: &str) -> Result<(u32, u32, u32, u32)> {
    let parsed = ratio.split_once(':').and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)));
    let (a, b) = parsed.ok_or_else(|| Error::param("ratio", "not a ratio"))?;
    let even = |v: f64, max: u32| ((v / 2.0).round() as u32 * 2).clamp(2, max.max(2));
    let cw = even(f64::from(h) * a / b, w);
    let ch = even(f64::from(w) * b / a, h);
    let (cw, ch) = if cw < w.saturating_sub(1) { (cw, h) } else { (w, ch) };
    let (free_x, free_y) = (w.saturating_sub(cw), h.saturating_sub(ch));
    let x = match position {
        "left" => 0,
        "right" => free_x,
        _ => free_x / 2,
    };
    let y = match position {
        "top" => 0,
        "bottom" => free_y,
        _ => free_y / 2,
    };
    Ok((cw, ch, x, y))
}

fn rotate(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let turn = match p.str("angle") {
        "90" => Some("transpose=clock"),
        "180" => Some("hflip,vflip"),
        "270" => Some("transpose=cclock"),
        _ => None,
    };
    let flip = match p.str("flip") {
        "horizontal" => Some("hflip"),
        "vertical" => Some("vflip"),
        _ => None,
    };
    if turn.is_none() && flip.is_none() {
        return Err(Error::new(ErrorCode::NothingToDo, "choose an angle or a flip"));
    }
    let (ff, info, length) = open(ctx, input)?;
    let mut job = Reencode::like_source(input, &info, length, Engine::from(p))?;
    job.filters.extend(turn.into_iter().chain(flip).map(Into::into));
    finish(ctx, &ff, job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_to_a_shape() {
        assert_eq!(ratio_area((1920, 1080), "9:16", "center").unwrap(), (608, 1080, 656, 0));
        assert_eq!(ratio_area((1920, 1080), "1:1", "right").unwrap(), (1080, 1080, 840, 0));
        assert_eq!(ratio_area((1080, 1920), "16:9", "bottom").unwrap(), (1080, 608, 0, 1312));
        assert_eq!(ratio_area((1920, 1080), "16:9", "center").unwrap(), (1920, 1080, 0, 0));
    }
}
