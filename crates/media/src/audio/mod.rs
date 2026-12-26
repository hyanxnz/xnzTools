//! Tools of the Audio category.

mod convert;
pub mod effects;
pub mod format;
mod join;
mod tags;

use crate::encode::{Container, Target};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::{MediaInfo, StreamKind};
use crate::reencode::{Audio, remux};
use format::{AudioFormat, carry_over};
use std::path::{Path, PathBuf};
use xnz_core::{Category, Component, Ctx, FileKind, Outcome, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    convert::register(r);
    join::register(r);
    effects::register(r);
    tags::register(r);
}

fn tool(id: &'static str, accepts: &[FileKind], produces: Produces) -> ToolSpec {
    ToolSpec::each(id, Category::Audio, accepts, produces).requires(Component::Ffmpeg)
}

/// Filters the sound of a file and writes it back in the source's format. Videos keep their picture
/// untouched. `chains` has one filter chain per audio track; audio files use the first.
fn apply(ctx: &Ctx, ff: &Ff, input: &Path, info: &MediaInfo, chains: Vec<String>, length: Option<f64>) -> Result<Outcome> {
    let audio = info.need_audio()?;
    if let Some(video) = info.video() {
        let like = Target::like(input);
        let target = if like.container.holds_video(&video.codec) { like } else { Target::new(Container::Mkv) };
        let out = ctx.output(&target.ext);
        ff.run(remux(input, info, video, target.container, &Audio::Filters(chains), &out))?;
        return Ok(Outcome::file(written(out)?));
    }
    let format = AudioFormat::like(input, audio);
    let out = ctx.output(format.ext);
    let mut cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", audio.index)]);
    if let Some(chain) = chains.first().filter(|c| !c.is_empty()) {
        cmd = cmd.args(["-af", chain]);
    }
    cmd = cmd.args(format.encode_args(audio, None)).args(carry_over(info, audio, format));
    ff.run(cmd.output(&out).duration(length.or(info.duration)))?;
    Ok(Outcome::file(written(out)?))
}

/// The same chain for every audio track.
fn for_all(info: &MediaInfo, chain: &str) -> Vec<String> {
    info.of(StreamKind::Audio).map(|_| chain.to_string()).collect()
}

/// Hands back the source unchanged when there is nothing to improve.
fn unchanged(ctx: &Ctx, input: &Path) -> Result<Outcome> {
    let out: PathBuf = ctx.output(&xnz_core::kind::ext_of(input));
    std::fs::copy(input, &out)?;
    Ok(Outcome::file(out))
}
