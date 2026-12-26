use super::format::{AudioFormat, BITRATES, carry_over};
use super::tool;
use crate::encode::copy_mux_args;
use crate::ffmpeg::{Cmd, Ff, written};
use crate::reencode::secs;
use crate::video::selected_part;
use std::path::Path;
use xnz_core::{Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("audio.convert", &[FileKind::Audio, FileKind::Video], Produces::Kind(FileKind::Audio)).suffix("-converted").params(
            vec![
                Param::select("format", &["mp3", "m4a", "opus", "ogg", "flac", "wav"], "mp3"),
                Param::select("bitrate", BITRATES, "192").when("format", &["mp3", "m4a", "opus", "ogg"]),
                Param::select("sample_rate", &["original", "48000", "44100", "32000", "22050", "16000"], "original").advanced(),
                Param::select("channels", &["original", "stereo", "mono"], "original").advanced(),
            ],
        ),
        convert,
    );
    r.each(
        tool("audio.trim", &[FileKind::Audio], Produces::Same).own_screen().suffix("-trimmed").params(vec![
            Param::time("start", ""),
            Param::time("end", ""),
            Param::float("fade_in", 0.0, 60.0, 0.5, 0.0).unit("s"),
            Param::float("fade_out", 0.0, 60.0, 0.5, 0.0).unit("s"),
        ]),
        trim,
    );
}

fn convert(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    let mut audio = info.need_audio()?.clone();
    let format = AudioFormat::named(p.str("format"));
    let mut cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", audio.index)]);
    match p.str("channels") {
        "mono" => audio.channels = 1,
        "stereo" => audio.channels = 2,
        _ => {}
    }
    cmd = cmd.args(format.encode_args(&audio, Some(p.str("bitrate").parse().unwrap_or(192))));
    if p.str("channels") != "original" {
        cmd = cmd.args(["-ac", &audio.channels.to_string()]);
    }
    if let Ok(rate) = p.str("sample_rate").parse::<u32>() {
        // Opus only knows a few rates; the closest higher one keeps everything that was asked for.
        let opus = |r: u32| [16_000, 24_000, 48_000].into_iter().find(|o| *o >= r).unwrap_or(48_000);
        cmd = cmd.args(["-ar", &if format.ext == "opus" { opus(rate) } else { rate }.to_string()]);
    }
    let out = ctx.output(format.ext);
    cmd = cmd.args(carry_over(&info, &audio, format));
    ff.run(cmd.output(&out).duration(info.duration))?;
    Ok(Outcome::file(written(out)?))
}

fn trim(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (fade_in, fade_out) = (p.f64("fade_in"), p.f64("fade_out"));
    let whole = p.seconds("start").unwrap_or(0.0) == 0.0 && p.seconds("end").is_none();
    if whole && fade_in == 0.0 && fade_out == 0.0 {
        return Err(Error::new(ErrorCode::NothingToDo, "choose where to start or end, or add a fade"));
    }
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    let audio = info.need_audio()?;
    let (start, kept) = selected_part(p, ff.length(input, &info)?)?;
    if fade_in + fade_out > kept + 1e-3 {
        return Err(Error::param(if fade_in > fade_out { "fade_in" } else { "fade_out" }, "longer than the selection"));
    }

    let format = AudioFormat::like(input, audio);
    let out = ctx.output(format.ext);
    let mut cmd = Cmd::new().args(["-ss", &secs(start)]).input(input).args(["-t", &secs(kept)]);
    cmd = cmd.args(["-map", &format!("0:{}", audio.index)]);
    // MP3, AAC and Opus are cut without loss, to the nearest 20 ms or so. The rest is lossless to
    // re-encode, which makes the cut exact.
    let copyable = super::format::ext_for_codec(&audio.codec) == format.ext && !format.lossless;
    if copyable && fade_in == 0.0 && fade_out == 0.0 {
        cmd = cmd.args(["-c:a", "copy"]);
    } else {
        let mut fades = vec![];
        if fade_in > 0.0 {
            fades.push(format!("afade=t=in:d={}", secs(fade_in)));
        }
        if fade_out > 0.0 {
            fades.push(format!("afade=t=out:st={}:d={}", secs(kept - fade_out), secs(fade_out)));
        }
        if !fades.is_empty() {
            cmd = cmd.args(["-af", &fades.join(",")]);
        }
        cmd = cmd.args(format.encode_args(audio, None));
    }
    cmd = cmd.args(carry_over(&info, audio, format)).args(copy_mux_args(format.ext));
    ff.run(cmd.output(&out).duration(Some(kept)))?;
    Ok(Outcome::file(written(out)?))
}
