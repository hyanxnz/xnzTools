//! Still pictures out of video: single frames, series, contact sheets and thumbnails.

use super::{open, selected_part, tool};
use crate::ffmpeg::{Cmd, Ff, file_url, written};
use crate::probe::{MediaInfo, Stream, StreamKind};
use crate::reencode::{picture_filters, secs};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use xnz_core::{Ctx, Env, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result};

const SERIES: &[&str] = &["count", "interval", "all"];
/// A guard against filling a disk by accident: an hour of video has over 100,000 frames.
const MAX_FRAMES: f64 = 20_000.0;

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.frames", Produces::Kind(FileKind::Image)).params(vec![
            Param::select("mode", &["count", "interval", "all", "single"], "count"),
            Param::int("count", 1, 1000, 10).when("mode", &["count"]),
            Param::float("every", 0.1, 3600.0, 0.5, 5.0).unit("s").when("mode", &["interval"]),
            Param::time("time", "0").when("mode", &["single"]),
            Param::select("format", &["png", "jpg"], "png"),
            Param::time("start", "").when("mode", SERIES).advanced(),
            Param::time("end", "").when("mode", SERIES).advanced(),
        ]),
        frames,
    );
    r.each(
        tool("video.sheet", Produces::Kind(FileKind::Image)).suffix("-sheet").params(vec![
            Param::int("columns", 1, 10, 4),
            Param::int("rows", 1, 20, 4),
            Param::int("width", 320, 8000, 1600).unit("px"),
            Param::bool("timestamps", true),
            Param::color("background", "#16161a"),
            Param::select("format", &["jpg", "png"], "jpg").advanced(),
        ]),
        sheet,
    );
}

fn picture_args(ext: &str) -> &'static [&'static str] {
    if ext == "jpg" { &["-c:v", "mjpeg", "-q:v", "2"] } else { &["-c:v", "png"] }
}

/// Writes the frame at `time`, or the closest one before it when the file ends earlier than it claims.
fn grab(ff: &Ff, input: &Path, video: &Stream, time: f64, chain: &str, ext: &str, out: &Path) -> Result<()> {
    for back in [0.0, 0.2, 1.0, 5.0] {
        let at = (time - back).max(0.0);
        let cmd = Cmd::new().args(["-ss", &secs(at)]).input(input).args(["-map", &format!("0:{}", video.index)]);
        let cmd = cmd.args(["-frames:v", "1", "-vf", chain, "-update", "1", "-f", "image2"]).args(picture_args(ext));
        ff.run(cmd.output(out))?;
        if written(out.into()).is_ok() {
            return Ok(());
        }
        if at == 0.0 {
            break;
        }
    }
    Err(Error::corrupt("no frame could be decoded at this position"))
}

fn chain_for(ff: &Ff, video: &Stream) -> String {
    let chain = picture_filters(ff, video);
    if chain.is_empty() { "null".into() } else { chain.join(",") }
}

fn frames(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let ext = p.str("format");
    let chain = chain_for(&ff, video);
    if p.str("mode") == "single" {
        let time = p.seconds("time").unwrap_or(0.0);
        if time > length {
            return Err(Error::param("time", format!("the video ends at {length:.2} s")));
        }
        let out = ctx.output(ext);
        grab(&ff, input, video, time, &chain, ext, &out)?;
        return Ok(Outcome::file(out));
    }

    let (start, kept) = selected_part(p, length)?;
    let (first, step, count) = match p.str("mode") {
        "all" => {
            let total = kept * video.fps.unwrap_or(30.0);
            if total > MAX_FRAMES {
                return Err(Error::param("mode", format!("this would write about {total:.0} pictures; choose a shorter part")));
            }
            (0.0, 0.0, 0)
        }
        "interval" => {
            let every = p.f64("every");
            let count = (kept / every).ceil().max(1.0);
            if count > MAX_FRAMES {
                return Err(Error::param("every", format!("this would write about {count:.0} pictures")));
            }
            (0.0, every, count as usize)
        }
        // From the middle of equal slices: first and last frames are often black.
        _ => {
            let count = p.u32("count").max(1);
            let step = kept / f64::from(count);
            (step / 2.0, step, count as usize)
        }
    };
    let dir = ctx.output_dir("-frames")?;

    // Jumping to each position beats decoding everything in between once they are far apart.
    if count > 0 && step >= 4.0 {
        let mut files = vec![];
        for i in 0..count {
            ctx.step(i, count)?;
            let out = dir.join(format!("frame_{:04}.{ext}", i + 1));
            grab(&ff, input, video, start + first + step * i as f64, &chain, ext, &out)?;
            files.push(out);
        }
        return Ok(Outcome::files(files));
    }

    let select = match count {
        0 => chain,
        _ => format!("select='gte(t,{first:.6}+selected_n*{step:.6}-0.0005)',{chain}"),
    };
    let cmd = Cmd::new().args(["-ss", &secs(start), "-t", &secs(kept)]).input(input);
    let mut cmd = cmd.args(["-map", &format!("0:{}", video.index), "-vf", &select, "-fps_mode", "passthrough"]);
    if count > 0 {
        cmd = cmd.args(["-frames:v", &count.to_string()]);
    }
    let cmd = cmd.args(["-f", "image2"]).args(picture_args(ext));
    ff.run(cmd.arg(numbered(&dir, ext)).duration(Some(kept)))?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?.map(|e| Ok(e?.path())).collect::<std::io::Result<_>>()?;
    files.sort();
    if files.is_empty() { Err(Error::corrupt("no frame could be decoded")) } else { Ok(Outcome::files(files)) }
}

/// `dir/frame_%04d.ext`, where a `%` in the folder's own name must not be taken for a pattern.
fn numbered(dir: &Path, ext: &str) -> OsString {
    let url = file_url(dir);
    let mut out = match url.to_str() {
        Some(s) => OsString::from(s.replace('%', "%%")),
        None => url,
    };
    out.push(format!("{}frame_%04d.{ext}", std::path::MAIN_SEPARATOR));
    out
}

fn sheet(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    let (columns, rows, width) = (p.u32("columns"), p.u32("rows"), p.u32("width"));
    let gap = (width / 200).max(2);
    let (w, h) = video.display_size();
    let cell_w = (width.saturating_sub(gap * (columns + 1)) / columns) & !1;
    if cell_w < 16 {
        return Err(Error::param("columns", "too many for this width"));
    }
    let cell_h = ((f64::from(cell_w) * f64::from(h) / f64::from(w) / 2.0).round() as u32 * 2).max(2);
    let height = u64::from(rows) * u64::from(cell_h + gap) + u64::from(gap);
    if height > 32_000 {
        return Err(Error::param("rows", format!("the sheet would be {height} pixels tall")));
    }

    let temp = ctx.temp()?;
    let mut chain = picture_filters(&ff, video);
    chain.push(format!("scale={cell_w}:{cell_h}:flags=area,setsar=1,format=rgb24"));
    let chain = chain.join(",");
    let count = (columns * rows) as usize;
    let mut stamps = String::new();
    for i in 0..count {
        ctx.step(i, count + 1)?;
        let time = length * (i as f64 + 0.5) / count as f64;
        grab(&ff, input, video, time, &chain, "png", &temp.path().join(format!("cell_{:03}.png", i + 1)))?;
        let (column, row) = (i as u32 % columns, i as u32 / columns);
        let x = gap + column * (cell_w + gap) + cell_w - gap;
        let y = gap + row * (cell_h + gap) + cell_h - gap;
        stamps += &format!("Dialogue: 0,0:00:00.00,9:00:00.00,S,,0,0,0,,{{\\an3\\pos({x},{y})}}{}\n", clock(time));
    }

    let [r, g, b, _] = p.rgba("background");
    let mut tile = format!("tile={columns}x{rows}:padding={gap}:margin={gap}:color=0x{r:02x}{g:02x}{b:02x}");
    if p.bool("timestamps") && cell_w >= 60 {
        let sheet_w = columns * (cell_w + gap) + gap;
        std::fs::write(temp.path().join("stamps.ass"), stamp_file(sheet_w, height as u32, cell_w, &stamps))?;
        tile += ",subtitles=stamps.ass";
    }
    let out = ctx.output(p.str("format"));
    let cmd = Cmd::new().args(["-framerate", "1", "-i", "cell_%03d.png", "-vf", &tile, "-frames:v", "1", "-update", "1"]);
    ff.run(cmd.args(["-f", "image2"]).args(picture_args(p.str("format"))).output(&out).cwd(temp.path()))?;
    Ok(Outcome::file(written(out)?))
}

/// Labels as subtitles: positioned text without depending on where the system keeps its fonts.
fn stamp_file(w: u32, h: u32, cell_w: u32, events: &str) -> String {
    let size = (cell_w / 14).clamp(9, 40);
    format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, OutlineColour, BackColour, Bold, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: S,Segoe UI,{size},&H00FFFFFF,&H00000000,&H80000000,-1,1,{outline:.1},0,3,0,0,0,1\n\n[Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n{events}",
        outline = f64::from(size) / 10.0,
    )
}

/// `1:02:03` or `2:03`.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// JPEG of a frame near 10% of the video, or of the cover art of an audio file.
/// `at` is a moment in seconds; without it, a frame from the first tenth, past any opening black.
pub fn video_thumbnail(env: &Env, path: &Path, max_px: u32, at: Option<f64>) -> Result<Vec<u8>> {
    let ff = Ff::detached(env, Duration::from_secs(20))?;
    let info: MediaInfo = ff.probe(path)?;
    let picture = info.video().or_else(|| info.of(StreamKind::Cover).next());
    let picture = picture.ok_or_else(|| Error::new(ErrorCode::NothingToDo, "this file has no picture"))?;
    let max = max_px.clamp(16, 4096);
    let mut chain = picture_filters(&ff, picture);
    chain.push(format!("scale='min({max},iw)':'min({max},ih)':force_original_aspect_ratio=decrease"));
    let chain = chain.join(",");
    let length = info.duration.unwrap_or(0.0);
    let wanted = match at {
        _ if picture.kind != StreamKind::Video => 0.0,
        // The very last frame can't be reached by seeking to the end.
        Some(t) => t.clamp(0.0, (length - 0.1).max(0.0)),
        None => length * 0.1,
    };
    for time in [wanted, 0.0] {
        let cmd = Cmd::new().args(["-ss", &secs(time)]).input(path).args(["-map", &format!("0:{}", picture.index)]);
        let cmd = cmd.args(["-frames:v", "1", "-vf", &chain, "-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe", "pipe:1"]);
        let jpeg = ff.capture(cmd, 32 << 20)?;
        if !jpeg.is_empty() {
            return Ok(jpeg);
        }
    }
    Err(Error::corrupt("no frame could be decoded"))
}

/// The loudness of the first sound track over time, as a white drawing on a transparent PNG.
pub fn waveform(env: &Env, path: &Path, width: u32, height: u32) -> Result<Vec<u8>> {
    let ff = Ff::detached(env, Duration::from_secs(60))?;
    let info: MediaInfo = ff.probe(path)?;
    let audio = info.of(StreamKind::Audio).next().ok_or_else(|| Error::new(ErrorCode::NothingToDo, "this file has no sound"))?;
    let (w, h) = (width.clamp(16, 4096), height.clamp(16, 1024));
    // 8 kHz is plenty for a drawing and makes long recordings several times faster.
    let graph = format!(
        "[0:{}]aresample=8000,aformat=channel_layouts=mono,showwavespic=s={w}x{h}:colors=white:scale=sqrt[v]",
        audio.index
    );
    let cmd = Cmd::new().input(path).args(["-filter_complex", &graph, "-map", "[v]", "-frames:v", "1"]);
    let png = ff.capture(cmd.args(["-c:v", "png", "-f", "image2pipe", "pipe:1"]), 32 << 20)?;
    if png.is_empty() { Err(Error::corrupt("the sound could not be decoded")) } else { Ok(png) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        assert_eq!((clock(0.4), clock(83.0), clock(3723.9)), ("0:00".into(), "1:23".into(), "1:02:03".into()));
    }

    #[test]
    fn percent_signs_in_folders_are_not_patterns() {
        let s = numbered(Path::new("/x/100%d done"), "png");
        assert!(s.to_string_lossy().contains("100%%d done") && s.to_string_lossy().ends_with("frame_%04d.png"));
    }
}
