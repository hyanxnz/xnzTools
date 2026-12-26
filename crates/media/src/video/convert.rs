use super::{encoder_param, open, tool};
use crate::encode::{Codec, Container, Engine, Quality, Target};
use crate::ffmpeg::written;
use crate::reencode::{Audio, Reencode, remux};
use std::path::Path;
use xnz_core::{Ctx, Error, Note, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.convert", Produces::Same).suffix("-converted").params(vec![
            Param::select("format", &["mp4", "mkv", "webm", "mov", "avi"], "mp4"),
            Param::select("quality", &["high", "balanced", "small"], "balanced"),
            Param::select("codec", &["auto", "h264", "h265", "av1", "vp9", "copy"], "auto").advanced(),
            encoder_param(),
        ]),
        convert,
    );
}

fn convert(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let container = Container::named(p.str("format"));
    let chosen = Codec::named(p.str("codec"));
    if let Some(codec) = chosen {
        codec.check_container(container)?;
    }
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let out = ctx.output(container.ext());

    let must_copy = p.str("codec") == "copy";
    if must_copy && !container.holds_video(&video.codec) {
        return Err(Error::param("codec", format!("{} video cannot be copied into a .{} file", video.codec, container.ext())));
    }
    // Only MP4 and MOV reliably carry the "play this rotated" flag of phone videos.
    let keeps_rotation = video.rotation == 0 || matches!(container, Container::Mp4 | Container::Mov);
    if must_copy || (chosen.is_none() && container.plays_video(&video.codec) && keeps_rotation) {
        match ff.run(remux(input, &info, video, container, &Audio::Keep, &out)) {
            Ok(_) => return Ok(Outcome::file(written(out)?).with_note(Note::new("remuxed"))),
            Err(e) if must_copy || e.is_cancelled() => return Err(e),
            // Odd timestamps or damaged packets can make copying impossible while decoding works.
            Err(_) => {}
        }
    }

    let automatic = match container {
        Container::Webm => Codec::Vp9,
        Container::Avi => Codec::Mpeg4,
        _ => Codec::H264,
    };
    let job = Reencode {
        target: Target::new(container),
        codec: chosen.unwrap_or(automatic),
        quality: Quality::named(p.str("quality")),
        ..Reencode::like_source(input, &info, length, Engine::from(p))?
    };
    Ok(Outcome::file(job.run(&ff, out)?.0))
}
