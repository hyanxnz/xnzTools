use super::format::{AudioFormat, carry_over};
use crate::ffmpeg::{Cmd, Ff, written};
use std::path::PathBuf;
use xnz_core::{
    Category, Component, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec,
};

pub fn register(r: &mut Registry) {
    r.collect(
        ToolSpec::collect("audio.join", Category::Audio, &[FileKind::Audio], Produces::Same)
            .requires(Component::Ffmpeg)
            .min_inputs(2)
            .suffix("-joined")
            .params(vec![
                Param::float("crossfade", 0.0, 30.0, 0.5, 0.0).unit("s"),
                Param::select("format", &["original", "mp3", "m4a", "opus", "ogg", "flac", "wav"], "original"),
            ]),
        join,
    );
}

/// All crossfades go in one command, whose length Windows limits.
const MAX_CROSSFADED: usize = 200;

fn join(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let fade = p.f64("crossfade");
    if inputs.len() < 2 {
        return Err(Error::input("choose at least two audio files"));
    }
    if fade > 0.0 && inputs.len() > MAX_CROSSFADED {
        return Err(Error::new(ErrorCode::TooLarge, format!("crossfading works with up to {MAX_CROSSFADED} files")));
    }
    let ff = Ff::new(ctx)?;
    let mut clips = vec![];
    for path in inputs {
        let named = |e: Error| Error { detail: format!("{}: {}", path.display(), e.detail), ..e };
        let info = ff.probe(path).map_err(named)?;
        info.need_audio().map_err(named)?;
        clips.push(info);
    }
    let first = clips[0].need_audio()?;
    let format = match p.str("format") {
        "original" => AudioFormat::like(&inputs[0], first),
        name => AudioFormat::named(name),
    };
    // The richest input decides, so nothing is lost by joining.
    let of = |f: fn(&crate::probe::Stream) -> u32| clips.iter().filter_map(|c| c.audio()).map(f).max().unwrap_or(0);
    let rate = of(|a| a.sample_rate).clamp(8_000, 192_000);
    let channels = of(|a| a.channels).clamp(1, 8);
    let depth = of(|a| a.bit_depth);

    // Decoding each file to a uniform copy keeps the final command simple and its paths short. Plain
    // PCM on purpose: FLAC pieces would all be decoded with the first one's header, losing frames.
    let temp = ctx.temp()?;
    let mut list = String::new();
    let mut names = vec![];
    let mut total = 0.0;
    for (i, (path, info)) in inputs.iter().zip(&clips).enumerate() {
        let name = format!("{i:04}.mka");
        let out = temp.path().join(&name);
        let share = |n: usize| n as f32 / clips.len() as f32 * 0.6;
        let cmd = Cmd::new().input(path).args(["-map", &format!("0:{}", info.need_audio()?.index), "-map_metadata", "-1"]);
        let cmd = cmd.args(["-c:a", "pcm_s24le", "-ar", &rate.to_string(), "-ac", &channels.to_string()]).output(&out);
        ff.run(cmd.duration(info.duration).span(share(i), share(i + 1)))?;
        let decoded = ff.probe(&written(out)?)?.duration.unwrap_or(0.0);
        if fade > 0.0 && decoded <= fade {
            return Err(Error::param("crossfade", format!("{} lasts only {decoded:.1} s", path.display())));
        }
        total += if i == 0 { decoded } else { decoded - fade };
        list += &format!("file '{name}'\n");
        names.push(name);
    }

    let mut cmd = Cmd::new();
    if fade > 0.0 {
        for n in &names {
            cmd = cmd.args(["-i", n]);
        }
        let mut graph = String::new();
        let mut last = "[0:a]".to_string();
        for i in 1..names.len() {
            graph += &format!("{last}[{i}:a]acrossfade=d={fade}:c1=qsin:c2=qsin[x{i}];");
            last = format!("[x{i}]");
        }
        cmd = cmd.args(["-filter_complex", graph.trim_end_matches(';'), "-map", &last]);
    } else {
        let list_path = temp.path().join("list.txt");
        std::fs::write(&list_path, list)?;
        cmd = cmd.list_input(&list_path).args(["-map", "0:a"]);
    }
    let sound = crate::probe::Stream { sample_rate: rate, channels, bit_depth: depth, ..first.clone() };
    let out = ctx.output(format.ext);
    let bare = crate::probe::MediaInfo { streams: vec![], ..clips[0].clone() };
    cmd = cmd.args(format.encode_args(&sound, None)).args(carry_over(&bare, &sound, format));
    let reached = ff.run(cmd.output(&out).cwd(temp.path()).duration(Some(total)).span(0.6, 1.0))?.reached;
    // FFmpeg shrugs off pieces it cannot read; nobody wants to find that out by listening.
    if reached < total * 0.98 - 0.5 {
        return Err(Error::internal(format!("only {reached:.1} of {total:.1} seconds were joined")));
    }
    Ok(Outcome::file(written(out)?))
}
