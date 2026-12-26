use super::{encoder_param, open, tool};
use crate::encode::{Container, Engine, Target};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::StreamKind;
use crate::reencode::{Audio, Reencode, audio_args, subtitle_args};
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::{Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result};

const WITH_FILE: &[&str] = &["burn", "embed"];

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.subtitles", Produces::Same).suffix("-subtitled").params(vec![
            Param::select("mode", &["burn", "embed", "extract"], "burn"),
            Param::file("file", &[FileKind::Subtitle]).required().when("mode", WITH_FILE),
            Param::select("size", &["small", "medium", "large"], "medium").when("mode", &["burn"]),
            Param::text("language", "").when("mode", &["embed"]).advanced(),
            encoder_param().when("mode", &["burn"]),
        ]),
        subtitles,
    );
}

fn subtitles(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    match p.str("mode") {
        "extract" => extract(ctx, input),
        "embed" => embed(ctx, input, p),
        _ => burn(ctx, input, p),
    }
}

/// Largest subtitle file accepted. A feature film's is around 100 KB.
const MAX_SUBTITLE: u64 = 20 << 20;

/// Copies the subtitle into `dir` as UTF-8 under a fixed name. That settles legacy encodings, and
/// later commands can name it without escaping whatever its real path contains.
fn import(file: &str, dir: &Path) -> Result<PathBuf> {
    let bad = |e: Error| Error { param: Some("file".into()), ..e };
    let path = Path::new(file);
    let ext = ext_of(path);
    if !FileKind::Subtitle.extensions().contains(&ext.as_str()) {
        return Err(Error::param("file", "expected a .srt, .vtt, .ass or .ssa file"));
    }
    let size = std::fs::metadata(path).map_err(|e| bad(e.into()))?.len();
    if size > MAX_SUBTITLE {
        return Err(bad(Error::new(ErrorCode::TooLarge, "this subtitle file is unreasonably large")));
    }
    let bytes = std::fs::read(path).map_err(|e| bad(e.into()))?;
    let name = match ext.as_str() {
        "srt" => "source.srt",
        "vtt" => "source.vtt",
        _ => "source.ass",
    };
    let out = dir.join(name);
    std::fs::write(&out, decode(&bytes))?;
    Ok(out)
}

/// Older subtitles come in the author's Windows code page, with nothing in the file saying which.
fn decode(bytes: &[u8]) -> String {
    let encoding = encoding_rs::Encoding::for_bom(bytes).map(|(e, _)| e).unwrap_or_else(|| {
        if std::str::from_utf8(bytes).is_ok() {
            return encoding_rs::UTF_8;
        }
        let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
        detector.feed(bytes, true);
        detector.guess(None, chardetng::Utf8Detection::Allow)
    });
    encoding.decode(bytes).0.into_owned()
}

fn convert(ff: &Ff, from: &Path, to: &Path, codec: &str) -> Result<()> {
    let run = ff.run(Cmd::new().subtitle_input(from).args(["-map", "0:0", "-c:s", codec]).output(to));
    run.map_err(|e| if e.is_cancelled() { e } else { Error { param: Some("file".into()), ..e } })?;
    written(to.into()).map(drop)
}

fn burn(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let temp = ctx.temp()?;
    let source = import(p.str("file"), temp.path())?;
    let ass = temp.path().join("burn.ass");
    convert(&ff, &source, &ass, "ass")?;
    let text = std::fs::read_to_string(&ass)?;
    if !text.lines().any(|l| l.starts_with("Dialogue:")) {
        return Err(Error::param("file", "there are no subtitles in this file"));
    }
    if ext_of(&source) != "ass" {
        std::fs::write(&ass, restyle(&text, info.need_video()?.display_size(), p.str("size")))?;
    }
    let mut job = Reencode::like_source(input, &info, length, Engine::from(p))?;
    job.filters.push("subtitles=burn.ass".into());
    job.cwd = Some(temp.path());
    // White text would be painfully bright on HDR, and existing tracks would show on top of these.
    job.force_sdr = true;
    job.subtitles = false;
    let out = ctx.output(&job.target.ext);
    Ok(Outcome::file(job.run(&ff, out)?.0))
}

/// Gives plain subtitles a style proportional to the shorter side of the picture. FFmpeg's default
/// is meant for 4:3 and becomes enormous on vertical videos.
fn restyle(ass: &str, (w, h): (u32, u32), size: &str) -> String {
    let share = match size {
        "small" => 0.045,
        "large" => 0.075,
        _ => 0.058,
    };
    let font = f64::from(w.min(h)) * share;
    let (outline, side, below) = (font / 14.0, w / 20, h / 18);
    let mut out = String::with_capacity(ass.len());
    for line in ass.lines() {
        if line.starts_with("PlayResX:") {
            out += &format!("PlayResX: {w}");
        } else if line.starts_with("PlayResY:") {
            out += &format!("PlayResY: {h}");
        } else if line.starts_with("Style: Default,") {
            out += &format!(
                "Style: Default,Arial,{font:.1},&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,{outline:.1},0,2,{side},{side},{below},1"
            );
        } else {
            out += line;
        }
        out.push('\n');
    }
    out
}

fn embed(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let language = p.opt_str("language").map(str::to_lowercase);
    if language.as_ref().is_some_and(|l| l.len() > 35 || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
        return Err(Error::param("language", "expected a code such as en or pt-BR"));
    }
    let temp = ctx.temp()?;
    let source = import(p.str("file"), temp.path())?;
    let like = Target::like(input);
    let target = if like.container.holds_video(&video.codec) { like } else { Target::new(Container::Mkv) };
    let codec = match target.container {
        Container::Mp4 | Container::Mov => "mov_text",
        Container::Webm => "webvtt",
        _ if ext_of(&source) == "ass" => "ass",
        _ => "subrip",
    };
    // Converting on its own first reports a bad subtitle file as such.
    let checked = temp.path().join("checked.ass");
    convert(&ff, &source, &checked, "ass")?;

    let existing = subtitle_args(&info, target.container);
    let n = existing.iter().filter(|a| a.starts_with("-c:s:")).count();
    let mut cmd = Cmd::new().input(input).subtitle_input(&source);
    cmd = cmd.args(["-map", &format!("0:{}", video.index), "-c:v", "copy"]);
    cmd = cmd.args(audio_args(&info, target.container, &Audio::Keep)).args(existing);
    cmd = cmd.args(["-map", "1:0", &format!("-c:s:{n}"), codec, &format!("-disposition:s:{n}"), "default"]);
    if let Some(l) = language {
        cmd = cmd.args([format!("-metadata:s:s:{n}"), format!("language={l}")]);
    }
    let out = ctx.output(&target.ext);
    ff.run(cmd.args(target.container.mux_args()).output(&out).duration(Some(length)))?;
    Ok(Outcome::file(written(out)?))
}

fn extract(ctx: &Ctx, input: &Path) -> Result<Outcome> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    let tracks: Vec<_> = info.of(StreamKind::Subtitle).collect();
    let text: Vec<_> = tracks.iter().filter(|s| s.is_text_subtitle()).collect();
    if tracks.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "this video has no subtitle tracks"));
    }
    if text.is_empty() {
        return Err(Error::unsupported("the subtitles of this video are pictures, not text"));
    }
    let mut outputs: Vec<PathBuf> = vec![];
    let mut cmd = Cmd::new().input(input).duration(info.duration);
    for (i, s) in text.iter().enumerate() {
        let mut out = ctx.output("srt");
        if text.len() > 1 {
            let label = s.language.clone().unwrap_or_else(|| (i + 1).to_string());
            out = ctx.output_named(&format!("{}.{label}.srt", ctx.name()));
            if outputs.contains(&out) {
                out = ctx.output_named(&format!("{}.{label}-{}.srt", ctx.name(), i + 1));
            }
        }
        cmd = cmd.args(["-map", &format!("0:{}", s.index), "-c:s", "subrip"]).output(&out);
        outputs.push(out);
    }
    ff.run(cmd)?;
    // A track can exist and hold nothing.
    outputs.retain(|o| std::fs::metadata(o).is_ok_and(|m| m.len() > 0));
    if outputs.is_empty() {
        Err(Error::new(ErrorCode::NothingToDo, "the subtitle track is empty"))
    } else {
        Ok(Outcome::files(outputs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_encodings() {
        assert_eq!(decode("Ação".as_bytes()), "Ação");
        assert_eq!(decode(b"\xef\xbb\xbfA\xc3\xa7"), "Aç");
        assert_eq!(decode(b"\xff\xfeA\x00\xe7\x00"), "Aç");
        let text = "Você não sabe o que é paixão? Então, amanhã à noite, conversaremos lá.";
        assert_eq!(decode(&encoding_rs::WINDOWS_1252.encode(text).0), text);
    }

    #[test]
    fn restyles_only_the_default_style() {
        let ass = "PlayResX: 384\nPlayResY: 288\nStyle: Default,Arial,16\nDialogue: 0,a";
        let out = restyle(ass, (1080, 1920), "medium");
        assert!(out.contains("PlayResX: 1080\nPlayResY: 1920\nStyle: Default,Arial,62.6"), "{out}");
        assert!(out.ends_with("Dialogue: 0,a\n"));
    }
}
