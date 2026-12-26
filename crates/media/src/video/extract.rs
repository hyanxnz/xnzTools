//! Taking the audio out of a video, in both senses.

use super::tool;
use crate::audio::format::{self, AudioFormat};
use crate::encode::copy_mux_args;
use crate::ffmpeg::{Cmd, Ff, written};
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Cost, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.audio", Produces::Kind(FileKind::Audio)).cost(Cost::Cpu).suffix("-audio").params(vec![
            Param::select("format", &["mp3", "m4a", "opus", "wav", "flac", "original"], "mp3"),
            Param::select("bitrate", format::BITRATES, "192").when("format", &["mp3", "m4a", "opus"]),
            Param::int("track", 1, 64, 1).advanced(),
        ]),
        extract,
    );
    r.each(tool("video.mute", Produces::Same).cost(Cost::Io).suffix("-muted"), mute);
}

fn extract(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    info.need_audio()?;
    let track = p.int("track").max(1) as usize - 1;
    let stream = info.of(crate::probe::StreamKind::Audio).nth(track);
    let stream = stream.ok_or_else(|| Error::param("track", "this video does not have that many audio tracks"))?;

    let mut cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", stream.index)]);
    let ext = if p.str("format") == "original" {
        cmd = cmd.args(["-c:a", "copy"]);
        format::ext_for_codec(&stream.codec)
    } else {
        let f = AudioFormat::named(p.str("format"));
        cmd = cmd.args(f.encode_args(stream, Some(p.str("bitrate").parse().unwrap_or(192))));
        f.ext
    };
    let out = ctx.output(ext);
    ff.run(cmd.output(&out).duration(info.duration))?;
    Ok(Outcome::file(written(out)?))
}

fn mute(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    info.need_video()?;
    if info.audio().is_none() {
        return Err(Error::new(ErrorCode::NothingToDo, "this video has no sound already"));
    }
    let out = ctx.output(&ext_of(input));
    let cmd = Cmd::new().input(input).args(["-map", "0:V", "-map", "0:s?", "-c", "copy", "-an"]);
    ff.run(cmd.args(copy_mux_args(&ext_of(input))).output(&out).duration(info.duration))?;
    Ok(Outcome::file(written(out)?))
}
