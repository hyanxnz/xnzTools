use super::{open, tool};
use crate::ffmpeg::{Cmd, written};
use crate::reencode::{picture_filters, secs};
use std::path::Path;
use xnz_core::{Ctx, Error, FileKind, Outcome, Param, Params, Produces, Registry, Result};

pub fn register(r: &mut Registry) {
    r.each(
        tool("video.gif", Produces::Kind(FileKind::Image)).params(vec![
            Param::select("format", &["gif", "webp"], "gif"),
            Param::time("start", ""),
            Param::float("duration", 0.1, 60.0, 0.5, 6.0).unit("s"),
            Param::int("width", 32, 1920, 480).unit("px"),
            Param::int("fps", 1, 50, 15).unit("fps"),
            Param::bool("loop", true).advanced(),
        ]),
        gif,
    );
}

fn gif(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (ff, info, total) = open(ctx, input)?;
    let video = info.need_video()?;
    let start = p.seconds("start").unwrap_or(0.0);
    if start >= total {
        return Err(Error::param("start", format!("the video ends at {total:.2} s")));
    }
    let length = p.f64("duration").min(total - start);
    let width = p.u32("width").min(video.display_size().0);
    let fps = f64::from(p.u32("fps")).min(video.fps.unwrap_or(f64::MAX));

    let mut chain = vec![format!("fps={fps}")];
    chain.extend(picture_filters(&ff, video));
    chain.push(format!("scale={width}:-1:flags=lanczos"));
    let chain = chain.join(",");
    let part = ["-ss".to_string(), secs(start), "-t".into(), secs(length)];
    let source = || Cmd::new().args(part.clone()).input(input).duration(Some(length));
    let map = format!("[0:{}]", video.index);

    if p.str("format") == "webp" {
        let out = ctx.output("webp");
        let cmd = source().args(["-filter_complex", &format!("{map}{chain}[v]"), "-map", "[v]", "-c:v", "libwebp_anim"]);
        let cmd = cmd.args(["-quality", "75", "-compression_level", "4", "-loop", if p.bool("loop") { "0" } else { "1" }]);
        ff.run(cmd.output(&out))?;
        return Ok(Outcome::file(written(out)?));
    }
    // Two runs instead of one graph with `split`, which would hold every frame in memory.
    let temp = ctx.temp()?;
    let palette = temp.path().join("palette.png");
    // Not `stats_mode=diff`: it can miss the colors of the last scene altogether.
    let graph = format!("{map}{chain},palettegen=stats_mode=full[p]");
    ff.run(source().args(["-filter_complex", &graph, "-map", "[p]", "-update", "1"]).output(&palette).span(0.0, 0.4))?;
    let palette = written(palette)?;

    let out = ctx.output("gif");
    let graph = format!("{map}{chain}[v];[v][1:v]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[o]");
    let cmd = source().picture_input(&palette, "png_pipe").args(["-filter_complex", &graph, "-map", "[o]"]);
    ff.run(cmd.args(["-loop", if p.bool("loop") { "0" } else { "-1" }]).output(&out).span(0.4, 1.0))?;
    Ok(Outcome::file(written(out)?))
}
