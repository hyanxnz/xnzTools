use super::{encoder_param, open, selected_part, tool};
use crate::encode::{Engine, copy_mux_args};
use crate::ffmpeg::{Cmd, written};
use crate::reencode::{Audio, Reencode, secs};
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Ctx, Error, ErrorCode, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.trim", Produces::Same).own_screen().suffix("-trimmed").params(vec![
            Param::time("start", ""),
            Param::time("end", ""),
            Param::bool("precise", true),
            encoder_param().when_on("precise"),
        ]),
        trim,
    );
}

fn trim(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    if p.seconds("start").unwrap_or(0.0) == 0.0 && p.seconds("end").is_none() {
        return Err(Error::new(ErrorCode::NothingToDo, "choose where to start or end"));
    }
    let (ff, info, length) = open(ctx, input)?;
    let (start, kept) = selected_part(p, length)?;
    if p.bool("precise") {
        let job = Reencode::like_source(input, &info, kept, Engine::from(p))?;
        let out = ctx.output(&job.target.ext);
        let job = Reencode { part: Some((start, kept)), audio: Audio::Encode(None), ..job };
        return Ok(Outcome::file(job.run(&ff, out)?.0));
    }
    // Copying can only begin at a keyframe. MP4 and MOV then hide the extra lead-in with an edit
    // list; other containers show it.
    let out = ctx.output(&ext_of(input));
    let cmd = Cmd::new().args(["-ss", &secs(start)]).input(input).args(["-t", &secs(kept)]);
    let cmd = cmd.args(["-map", "0:V", "-map", "0:a?", "-map", "0:s?", "-c", "copy"]).args(copy_mux_args(&ext_of(input)));
    ff.run(cmd.output(&out).duration(Some(kept)))?;
    Ok(Outcome::file(written(out)?))
}
