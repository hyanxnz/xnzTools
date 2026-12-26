//! Tools of the Video category.

mod compress;
mod convert;
mod edit;
mod extract;
pub mod frames;
mod gif;
mod join;
pub mod platform;
mod subtitles;
mod trim;

use crate::ffmpeg::Ff;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::{Category, Component, Cost, Ctx, Error, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    convert::register(r);
    compress::register(r);
    trim::register(r);
    join::register(r);
    extract::register(r);
    gif::register(r);
    edit::register(r);
    frames::register(r);
    subtitles::register(r);
    platform::register(r);
}

fn tool(id: &'static str, produces: Produces) -> ToolSpec {
    ToolSpec::each(id, Category::Video, &[FileKind::Video], produces).requires(Component::Ffmpeg).cost(Cost::Heavy)
}

fn encoder_param() -> Param {
    Param::select("encoder", &["auto", "cpu", "gpu"], "auto").advanced()
}

/// Hands back the source unchanged, for when any processing would only make it worse.
fn unchanged(ctx: &Ctx, input: &Path) -> Result<Outcome> {
    Ok(Outcome::file(copy(ctx, input)?))
}

fn copy(ctx: &Ctx, input: &Path) -> Result<PathBuf> {
    let out = ctx.output(&ext_of(input));
    let mut from = std::fs::File::open(input)?;
    let mut to = std::fs::File::create(&out)?;
    let total = from.metadata()?.len().max(1);
    let mut buf = vec![0; 4 << 20];
    let mut done = 0;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        to.write_all(&buf[..n])?;
        done += n as u64;
        ctx.check()?;
        ctx.progress(done as f32 / total as f32);
    }
}

/// `start` and `end` parameters as start and length, checked against the file.
pub fn selected_part(p: &Params, length: f64) -> Result<(f64, f64)> {
    let start = p.seconds("start").unwrap_or(0.0);
    let end = p.seconds("end").unwrap_or(length).min(length);
    if start >= length {
        return Err(Error::param("start", format!("the file ends at {length:.2} s")));
    }
    if end <= start {
        return Err(Error::param("end", "must come after the start"));
    }
    Ok((start, end - start))
}

/// Opens a job on a file that must have video.
fn open<'a>(ctx: &'a Ctx, input: &Path) -> Result<(Ff<'a>, crate::probe::MediaInfo, f64)> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    info.need_video()?;
    let length = ff.length(input, &info)?;
    Ok((ff, info, length))
}
