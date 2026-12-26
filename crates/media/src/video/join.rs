use super::encoder_param;
use crate::encode::{self, Codec, Engine, Quality, Target};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::{MediaInfo, Stream};
use crate::reencode::{EVEN, deinterlace, secs};
use std::path::{Path, PathBuf};
use xnz_core::{Category, Component, Cost, Ctx, Error, FileKind, Note, Outcome, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    r.collect(
        ToolSpec::collect("video.join", Category::Video, &[FileKind::Video], Produces::Same)
            .requires(Component::Ffmpeg)
            .cost(Cost::Heavy)
            .min_inputs(2)
            .suffix("-joined")
            .params(vec![encoder_param()]),
        join,
    );
}

struct Clip<'a> {
    path: &'a Path,
    info: MediaInfo,
    length: f64,
}

fn join(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    if inputs.len() < 2 {
        return Err(Error::input("choose at least two videos"));
    }
    let ff = Ff::new(ctx)?;
    let mut clips = vec![];
    for path in inputs {
        let named = |e: Error| Error { detail: format!("{}: {}", path.display(), e.detail), ..e };
        let info = ff.probe(path).map_err(named)?;
        info.need_video().map_err(named)?;
        let length = ff.length(path, &info).map_err(named)?;
        clips.push(Clip { path, info, length });
    }
    let target = Target::like(clips[0].path);
    let out = ctx.output(&target.ext);

    if let Some(done) = copy_together(ctx, &ff, &clips, &target, &out)? {
        return Ok(Outcome::file(done).with_note(Note::new("remuxed")));
    }
    let engine = Engine::from(p);
    let done = match encode_together(ctx, &ff, &clips, &target, engine, &out) {
        Err(e) if engine == Engine::Auto && !e.is_cancelled() => encode_together(ctx, &ff, &clips, &target, Engine::Cpu, &out)?,
        other => other?,
    };
    Ok(Outcome::file(done))
}

/// Clips from the same camera or encoder can be joined without touching the video at all.
fn copy_together(ctx: &Ctx, ff: &Ff, clips: &[Clip], target: &Target, out: &Path) -> Result<Option<PathBuf>> {
    let first = &clips[0].info;
    let twin = |a: Option<&Stream>, b: Option<&Stream>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let video = (a.width, a.height, a.sar, a.rotation, &a.pix_fmt) == (b.width, b.height, b.sar, b.rotation, &b.pix_fmt);
            let audio = (a.sample_rate, a.channels) == (b.sample_rate, b.channels);
            // Equal setup data means one decoder configuration serves every clip.
            video && audio && a.codec == b.codec && a.setup_hash.is_some() && a.setup_hash == b.setup_hash
        }
        _ => false,
    };
    let same =
        |c: &Clip| c.info.format == first.format && twin(c.info.video(), first.video()) && twin(c.info.audio(), first.audio());
    let fits = first.video().is_some_and(|v| target.container.plays_video(&v.codec))
        && first.audio().is_none_or(|a| target.container.plays_audio(&a.codec));
    if !fits || !clips.iter().all(same) || clips.iter().any(|c| c.path.to_string_lossy().contains(['\n', '\r'])) {
        return Ok(None);
    }
    let temp = ctx.temp()?;
    let list = temp.path().join("list.txt");
    std::fs::write(&list, clips.iter().map(|c| list_line(c.path)).collect::<String>())?;
    let total: f64 = clips.iter().map(|c| c.length).sum();
    let cmd = Cmd::new().list_input(&list).args(["-map", "0:V:0", "-map", "0:a:0?", "-c", "copy"]);
    match ff.run(cmd.args(target.container.mux_args()).output(out).duration(Some(total))) {
        Err(e) if e.is_cancelled() => return Err(e),
        Err(_) => return Ok(None),
        Ok(_) => {}
    }
    // Trust, but verify: a gap or a dropped clip shows up in the duration.
    let joined = ff.probe(out).ok().and_then(|i| i.duration).unwrap_or(0.0);
    let slack = 0.1 + 0.05 * clips.len() as f64;
    if (joined - total).abs() <= slack { written(out.into()).map(Some) } else { Ok(None) }
}

/// One `file` line for the concat demuxer, whose quoting works like a shell's.
fn list_line(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    format!("file 'file:{}'\n", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Brings every clip to the first one's size, frame rate and sound layout, one at a time, and then
/// joins the results. Memory use does not grow with the number of clips.
fn encode_together(ctx: &Ctx, ff: &Ff, clips: &[Clip], target: &Target, engine: Engine, out: &Path) -> Result<PathBuf> {
    let first = clips[0].info.need_video()?;
    let (w, h) = first.display_size();
    let (w, h) = ((w & !1).max(2), (h & !1).max(2));
    let fps = first.fps.unwrap_or(30.0).clamp(1.0, 120.0);
    let total: f64 = clips.iter().map(|c| c.length).sum();
    let codec = Codec::like(target.container, first);
    // One encoder for all: mixing two would leave clips that need different decoder setups.
    let encoder = encode::pick(ff, codec, engine, f64::from(w) * f64::from(h) * fps * total / 1e6, false)?;
    let has_audio = clips.iter().any(|c| c.info.audio().is_some());
    let channels = clips.iter().find_map(|c| c.info.audio()).map_or(2, |a| a.channels.clamp(1, 2));
    let layout = if channels == 1 { "mono" } else { "stereo" };

    let temp = ctx.temp()?;
    let mut list = String::new();
    let mut done = 0.0;
    for (i, clip) in clips.iter().enumerate() {
        let video = clip.info.need_video()?;
        let mut chain: Vec<String> = deinterlace(video).into_iter().collect();
        chain.extend(encode::tone_map(ff, video));
        chain.push(format!("scale=trunc(iw*sar/2)*2:ih,setsar=1,scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos:out_color_matrix=bt709:out_range=limited"));
        chain.push(format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps}"));
        chain.push("setparams=range=limited:colorspace=bt709:color_primaries=bt709:color_trc=bt709".into());
        chain.push(EVEN.into());

        let mut cmd = Cmd::new().input(clip.path);
        if has_audio && clip.info.audio().is_none() {
            cmd = cmd.generated_input(&format!("anullsrc=r=48000:cl={layout}"));
        }
        cmd = cmd.args(["-map", &format!("0:{}", video.index), "-vf", &chain.join(",")]);
        cmd = cmd.args(["-c:v", encoder]).args(encode::quality_args(encoder, Quality::High));
        cmd = cmd.args(encode::format_args(encoder, encode::Container::Mkv, false));
        if has_audio {
            let source = clip.info.audio().map_or("1:a".into(), |a| format!("0:{}", a.index));
            // Padding then cutting makes sound and picture end together, so later clips stay in sync.
            let fit = format!("aresample=48000:async=1:first_pts=0,aformat=channel_layouts={layout},apad");
            // PCM needs no per-clip decoder setup, which joining would take from the first clip only.
            cmd = cmd.args(["-map", &source, "-af", &fit, "-c:a", "pcm_s16le"]);
        }
        let name = format!("clip_{i:04}.mkv");
        let part = temp.path().join(&name);
        let cmd = cmd.args(["-map_metadata", "-1", "-map_chapters", "-1", "-t", &secs(clip.length)]).output(&part);
        let next = done + clip.length / total * 0.95;
        ff.run(cmd.duration(Some(clip.length)).span(done as f32, next as f32))?;
        written(part)?;
        done = next;
        list += &format!("file '{name}'\n");
    }
    let list_path = temp.path().join("list.txt");
    std::fs::write(&list_path, list)?;
    let mut cmd = Cmd::new().list_input(&list_path).args(["-map", "0:v", "-c:v", "copy"]);
    if encoder == "libx265" || encoder.starts_with("hevc_") {
        cmd = cmd.args(["-tag:v", "hvc1"]);
    }
    if has_audio {
        let stereo = clips.iter().find_map(|c| c.info.audio()).cloned();
        let stereo = stereo.map(|a| Stream { channels, ..a }).ok_or_else(|| Error::internal("audio went missing"))?;
        cmd = cmd.args(["-map", "0:a"]).args(target.container.audio_args(0, &stereo, None));
    }
    let cmd = cmd.args(target.container.mux_args()).output(out).duration(Some(total));
    let reached = ff.run(cmd.span(0.95, 1.0))?.reached;
    if reached < total * 0.98 - 0.5 {
        return Err(Error::internal(format!("only {reached:.1} of {total:.1} seconds were joined")));
    }
    written(out.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_quoting() {
        let line = list_line(Path::new(if cfg!(windows) { r"C:\it's\a b.mp4" } else { "/it's/a b.mp4" }));
        assert!(line.starts_with("file 'file:") && line.contains(r"it'\''s") && line.ends_with("a b.mp4'\n"), "{line}");
    }
}
