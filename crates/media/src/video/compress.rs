use super::{encoder_param, open, tool, unchanged};
use crate::encode::{Codec, Engine, Quality, Target};
use crate::reencode::{Audio, Reencode};
use crate::sized::{self, Goal};
use std::path::Path;
use xnz_core::{Ctx, Note, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.compress", Produces::Same).suffix("-small").params(vec![
            Param::select("mode", &["quality", "max_size"], "quality"),
            Param::select("level", &["high", "balanced", "small"], "balanced").when("mode", &["quality"]),
            Param::size("max_size", 20_000_000).when("mode", &["max_size"]),
            Param::select("codec", &["auto", "h264", "h265", "av1"], "auto").advanced(),
            encoder_param(),
        ]),
        compress,
    );
}

/// Savings smaller than this are not worth a second lossy encode.
const WORTHWHILE: f64 = 0.97;

fn compress(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let target = Target::like(input);
    let codec = Codec::named(p.str("codec")).unwrap_or_else(|| Codec::like(target.container, video));
    codec.check_container(target.container)?;

    if p.str("mode") == "max_size" {
        let limit = p.u64("max_size");
        if info.size <= limit {
            return Ok(unchanged(ctx, input)?.with_note(Note::new("already_fits")));
        }
        let goal = Goal { limit, target, codec, engine: Engine::from(p), max_short: None, max_fps: f64::MAX };
        let done = sized::fit(&ff, ctx, input, &info, &goal)?;
        let outcome = Outcome::file(done.path);
        return Ok(match done.reduced_to {
            Some(height) => outcome.with_note(Note::new("video_resolution_reduced").arg("height", height)),
            None => outcome,
        });
    }

    let quality = Quality::named(p.str("level"));
    let audio_limit = match quality {
        Quality::High => 192_000,
        Quality::Balanced => 128_000,
        Quality::Small => 96_000,
    };
    let modest = info.audio().is_none_or(|a| a.bitrate.is_some_and(|b| b <= audio_limit * 5 / 4));
    let limit = (info.size as f64 * WORTHWHILE) as u64;
    let out = ctx.output(&target.ext);
    let job = Reencode {
        target,
        codec,
        quality,
        audio: if modest { Audio::Keep } else { Audio::Encode(Some(audio_limit)) },
        stop_above: Some(limit),
        ..Reencode::like_source(input, &info, length, engine_for_quality(p))?
    };
    let (path, report) = job.run(&ff, out)?;
    if report.too_big || std::fs::metadata(&path)?.len() > limit {
        std::fs::remove_file(&path)?;
        return Ok(unchanged(ctx, input)?.with_note(Note::new("already_optimal")));
    }
    Ok(Outcome::file(path))
}

/// Small files are the whole point here, and the CPU encoders make them smaller, so `auto` always
/// means CPU.
fn engine_for_quality(p: &Params) -> Engine {
    match Engine::from(p) {
        Engine::Auto => Engine::Cpu,
        e => e,
    }
}
