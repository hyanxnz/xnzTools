//! Audio and video tools for xnzTools, driven by FFmpeg as a separate process.
//!
//! FFmpeg is never linked: see `docs/adr/0003-ffmpeg.md`. Every command is an argument vector, and
//! every untrusted input is opened with a whitelist of protocols and demuxers.

mod audio;
mod encode;
mod ffmpeg;
mod info;
mod probe;
mod reencode;
mod sized;
mod video;

pub use ffmpeg::locate::{FfmpegPaths, Source, locate};
pub use info::LABELS as INFO_LABELS;
pub use probe::{Hdr, MediaInfo, Stream, StreamKind};
pub use video::frames::{video_thumbnail, waveform};
pub use video::platform::{PLATFORMS, Platform};

use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use xnz_core::{CallCtx, Env, ErrorCode, Registry, Result};

pub fn register(r: &mut Registry) {
    video::register(r);
    audio::register(r);
    info::register(r);
    r.call("media.status", status);
    r.call("media.platforms", |_, _| Ok(serde_json::to_value(PLATFORMS)?));
}

/// What is inside a media file. Gives up after 20 seconds.
pub fn probe_media(env: &Env, path: &Path) -> Result<MediaInfo> {
    ffmpeg::Ff::detached(env, Duration::from_secs(20))?.probe(path)
}

/// Not having FFmpeg is an answer here, not an error.
fn status(ctx: &CallCtx, _: Value) -> Result<Value> {
    let missing = json!({"installed": false, "version": null, "path": null, "source": null, "gpu_encoders": []});
    Ok(match ffmpeg::locate::require(ctx.env) {
        Ok((paths, caps)) => json!({
            "installed": true,
            "version": caps.version,
            "path": paths.ffmpeg,
            "source": paths.source,
            "gpu_encoders": caps.gpu_encoders(&paths),
        }),
        Err(e) if e.code == ErrorCode::MissingComponent => missing,
        Err(e) => return Err(e),
    })
}
