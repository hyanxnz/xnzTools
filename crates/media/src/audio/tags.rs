use super::tool;
use crate::encode::copy_mux_args;
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::StreamKind;
use std::io::Read;
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result};

/// Parameter and the name FFmpeg uses for it.
const FIELDS: &[(&str, &str)] = &[
    ("title", "title"),
    ("artist", "artist"),
    ("album", "album"),
    ("year", "date"),
    ("genre", "genre"),
    ("track", "track"),
    ("comment", "comment"),
];

pub fn register(r: &mut Registry) {
    let mut params: Vec<Param> = FIELDS.iter().map(|(key, _)| Param::text(key, "")).collect();
    params.push(Param::file("cover", &[FileKind::Image]));
    params.push(Param::bool("clear_all", false));
    r.each(
        tool("audio.tags", &[FileKind::Audio], Produces::Same).cost(xnz_core::Cost::Io).suffix("-tagged").params(params),
        tags,
    );
}

/// Rewrites tags without touching the sound. Blank fields keep their current value.
fn tags(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let given: Vec<_> = FIELDS.iter().filter_map(|(key, name)| Some((*name, p.opt_str(key)?))).collect();
    let clear = p.bool("clear_all");
    let picture = p.opt_str("cover").map(Path::new);
    if given.is_empty() && !clear && picture.is_none() {
        return Err(Error::new(ErrorCode::NothingToDo, "fill in at least one field"));
    }
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    let audio = info.need_audio()?;
    let ext = ext_of(input);
    let in_stream = info.format == "ogg";
    if picture.is_some() && !matches!(ext.as_str(), "mp3" | "m4a" | "flac") {
        return Err(Error::param("cover", format!("covers are supported in MP3, M4A and FLAC, not .{ext}")));
    }

    let mut cmd = Cmd::new().input(input);
    let temp = ctx.temp()?;
    if let Some(path) = picture {
        cmd = cmd.arg("-i").arg(prepare_cover(&ff, path, temp.path())?);
    }
    cmd = cmd.args(["-map", &format!("0:{}", audio.index), "-c", "copy"]);
    if picture.is_some() {
        cmd = cmd.args(["-map", "1:v", "-disposition:v:0", "attached_pic"]);
        cmd = cmd.args(["-metadata:s:v:0", "title=Cover", "-metadata:s:v:0", "comment=Cover (front)"]);
    } else if let Some(c) = info.of(StreamKind::Cover).next().filter(|_| !clear) {
        cmd = cmd.args(["-map", &format!("0:{}", c.index), "-disposition:v:0", "attached_pic"]);
    }
    if clear {
        cmd = cmd.args(["-map_metadata", "-1", "-map_chapters", "-1"]);
        if in_stream {
            cmd = cmd.args(["-map_metadata:s:a", "-1"]);
        }
    }
    let scope = if in_stream { "-metadata:s:a:0" } else { "-metadata" };
    for (name, value) in given {
        if name == "date" && !(value.len() <= 10 && value.chars().all(|c| c.is_ascii_digit() || c == '-')) {
            return Err(Error::param("year", "expected a year such as 1997"));
        }
        cmd = cmd.args([scope.to_string(), format!("{name}={value}")]);
    }
    if ext == "mp3" {
        cmd = cmd.args(["-id3v2_version", "3", "-write_id3v1", "1"]);
    }
    let out = ctx.output(&ext);
    ff.run(cmd.args(copy_mux_args(&ext)).output(&out).duration(info.duration))?;
    Ok(Outcome::file(written(out)?))
}

/// A JPEG of at most 1200 pixels: what players and car stereos handle without trouble.
fn prepare_cover(ff: &Ff, path: &Path, dir: &Path) -> Result<std::path::PathBuf> {
    let bad = |e: Error| if e.is_cancelled() { e } else { Error { param: Some("cover".into()), ..e } };
    let mut head = [0u8; 12];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).map_err(|e| bad(e.into()))?;
    // The demuxer is fixed by content: guessing by name would let FFmpeg treat `%d` in it as a sequence.
    let demuxer = match &head {
        h if h.starts_with(b"\x89PNG") => "png_pipe",
        h if h.starts_with(b"\xff\xd8\xff") => "jpeg_pipe",
        h if h.starts_with(b"BM") => "bmp_pipe",
        h if h.starts_with(b"GIF8") => "gif",
        h if h.starts_with(b"RIFF") && h.ends_with(b"WEBP") => "webp_pipe",
        _ => return Err(Error::param("cover", "expected a JPG, PNG, WebP, GIF or BMP picture")),
    };
    let out = dir.join("cover.jpg");
    let fit = "scale='min(1200,iw)':'min(1200,ih)':force_original_aspect_ratio=decrease";
    let cmd = Cmd::new().picture_input(path, demuxer).args(["-frames:v", "1", "-vf", fit, "-c:v", "mjpeg", "-q:v", "2"]);
    ff.run(cmd.args(["-update", "1", "-f", "image2"]).output(&out)).map_err(bad)?;
    written(out).map_err(bad)
}
