//! Ready-to-send presets. Limits change over time, so each row says where and when it was checked.

use super::{open, tool, unchanged};
use crate::encode::{Codec, Container, Engine, Target};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::{MediaInfo, Stream};
use crate::reencode::{Audio, deinterlace, remux, secs};
use crate::sized::{self, Goal};
use serde::Serialize;
use std::path::Path;
use xnz_core::{Ctx, Error, Note, Outcome, Param, Params, Produces, Registry, Result};

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Platform {
    pub id: &'static str,
    pub max_bytes: u64,
    /// Limit for the shorter side of the picture, in pixels.
    pub max_short_side: Option<u32>,
    pub max_seconds: Option<f64>,
    pub max_fps: Option<f64>,
    pub container: &'static str,
    pub video_codec: &'static str,
    pub audio: bool,
    pub source: &'static str,
    pub verified: &'static str,
}

pub const PLATFORMS: &[Platform] = &[
    Platform {
        id: "discord_free",
        max_bytes: 20_000_000,
        max_short_side: None,
        max_seconds: None,
        max_fps: None,
        container: "mp4",
        video_codec: "h264",
        audio: true,
        source: "https://www.dexerto.com/entertainment/discord-raises-free-upload-limit-to-20mb-after-lowering-it-two-years-ago-3398251/",
        verified: "2026-12-26",
    },
    Platform {
        id: "whatsapp",
        max_bytes: 64_000_000,
        max_short_side: Some(720),
        max_seconds: None,
        max_fps: None,
        container: "mp4",
        video_codec: "h264",
        audio: true,
        source: "https://faq.whatsapp.com/823886715479103/",
        verified: "2026-12-26",
    },
    Platform {
        id: "github_free",
        max_bytes: 10_000_000,
        max_short_side: None,
        max_seconds: None,
        max_fps: None,
        container: "mp4",
        video_codec: "h264",
        audio: true,
        source: "https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files",
        verified: "2026-12-26",
    },
    Platform {
        id: "telegram_sticker",
        max_bytes: 256_000,
        max_short_side: None,
        max_seconds: Some(3.0),
        max_fps: Some(30.0),
        container: "webm",
        video_codec: "vp9",
        audio: false,
        source: "https://core.telegram.org/stickers",
        verified: "2026-12-26",
    },
];

pub fn register(r: &mut Registry) {
    let ids: Vec<&'static str> = PLATFORMS.iter().map(|p| p.id).collect();
    r.each(
        tool("video.platform", Produces::Same).suffix("-ready").params(vec![
            Param::select("platform", &ids, "discord_free"),
            Param::time("start", "").when("platform", &["telegram_sticker"]),
        ]),
        prepare,
    );
}

fn prepare(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let platform = PLATFORMS.iter().find(|x| x.id == p.str("platform"));
    let platform = platform.ok_or_else(|| Error::param("platform", "unknown platform"))?;
    let (ff, info, length) = open(ctx, input)?;
    let video = info.need_video()?;
    if platform.id == "telegram_sticker" {
        return sticker(ctx, &ff, input, video, length, p.seconds("start").unwrap_or(0.0), platform);
    }

    if already_good(&info, video, platform) {
        let is_mp4 = info.format.starts_with("mov") && xnz_core::kind::ext_of(input) == "mp4";
        if is_mp4 && info.size <= platform.max_bytes {
            return Ok(unchanged(ctx, input)?.with_note(Note::new("already_fits")));
        }
        let out = ctx.output("mp4");
        let copied = ff.run(remux(input, &info, video, Container::Mp4, &Audio::Keep, &out));
        match copied {
            Err(e) if e.is_cancelled() => return Err(e),
            Ok(_) if std::fs::metadata(&out)?.len() <= platform.max_bytes => {
                return Ok(Outcome::file(written(out)?).with_note(Note::new("remuxed")));
            }
            _ => {}
        }
    }
    let goal = Goal {
        limit: platform.max_bytes,
        target: Target::new(Container::Mp4),
        codec: Codec::H264,
        engine: Engine::Cpu,
        max_short: platform.max_short_side,
        max_fps: platform.max_fps.unwrap_or(60.0),
    };
    let done = sized::fit(&ff, ctx, input, &info, &goal)?;
    let outcome = Outcome::file(done.path);
    Ok(match done.reduced_to {
        Some(height) => outcome.with_note(Note::new("video_resolution_reduced").arg("height", height)),
        None => outcome,
    })
}

/// Whether the streams can be sent as they are, in an MP4 file.
fn already_good(info: &MediaInfo, video: &Stream, platform: &Platform) -> bool {
    let (w, h) = video.display_size();
    let picture = video.codec == "h264" && video.pix_fmt.as_deref().is_some_and(|f| f == "yuv420p" || f == "yuvj420p");
    let sound = info.audio().is_none_or(|a| a.codec == "aac");
    picture && sound && video.hdr.is_none() && platform.max_short_side.is_none_or(|s| w.min(h) <= s)
        // Copying barely changes the size, so there is no point in trying with something far larger.
        && info.size <= platform.max_bytes / 100 * 102
}

fn sticker(ctx: &Ctx, ff: &Ff, input: &Path, video: &Stream, length: f64, start: f64, platform: &Platform) -> Result<Outcome> {
    if start >= length {
        return Err(Error::param("start", format!("the video ends at {length:.2} s")));
    }
    let max_seconds = platform.max_seconds.unwrap_or(3.0);
    let max_fps = platform.max_fps.unwrap_or(30.0);
    let kept = max_seconds.min(length - start);
    let fps = video.fps.unwrap_or(max_fps).min(max_fps);
    // Counting frames instead of cutting by time: at 29.97 fps, 90 frames would run 3 ms over.
    let frames = ((kept * fps + 1e-6).floor() as u64).max(1);

    let (w, h) = video.display_size();
    let size = if w >= h { "512:-2" } else { "-2:512" };
    let alpha = video.has_alpha();
    let mut chain: Vec<String> = deinterlace(video).into_iter().collect();
    chain.extend(crate::encode::tone_map(ff, video));
    chain.push(format!("scale=trunc(iw*sar/2)*2:ih,setsar=1,fps={fps},scale={size}:flags=lanczos"));
    let chain = chain.join(",");
    let temp = ctx.temp()?;
    let out = ctx.output("webm");
    // Aim below the limit and correct; the size of so short a clip is hard to predict.
    let mut rate = platform.max_bytes as f64 * 8.0 * 0.9 / kept.max(0.5);
    for attempt in 0..6 {
        let pass = |n: u8, span: (f32, f32)| {
            let mut cmd = Cmd::new().args(["-ss", &secs(start)]);
            if alpha && matches!(video.codec.as_str(), "vp8" | "vp9") {
                // FFmpeg's own decoder ignores transparency.
                cmd = cmd.args(["-c:v", if video.codec == "vp9" { "libvpx-vp9" } else { "libvpx" }]);
            }
            let cmd = cmd.input(input).args(["-map", &format!("0:{}", video.index), "-vf", &chain]);
            let cmd = cmd.args(["-frames:v", &frames.to_string(), "-c:v", "libvpx-vp9", "-deadline", "good", "-cpu-used", "2"]);
            let cmd = cmd.args(["-b:v", &format!("{rate:.0}"), "-pix_fmt", if alpha { "yuva420p" } else { "yuv420p" }]);
            let cmd =
                cmd.args(["-an", "-map_metadata", "-1", "-map_chapters", "-1", "-pass", &n.to_string(), "-passlogfile", "pass"]);
            cmd.cwd(temp.path()).duration(Some(kept)).span(span.0, span.1)
        };
        let done = 1.0 - 0.4f32.powi(attempt);
        ff.run(pass(1, (done, done + 0.1 * 0.4f32.powi(attempt))).args(["-f", "null", "-"]))?;
        ff.run(pass(2, (done + 0.1 * 0.4f32.powi(attempt), 1.0 - 0.4f32.powi(attempt + 1))).args(["-f", "webm"]).output(&out))?;
        let size = std::fs::metadata(&out)?.len();
        if size > 0 && size <= platform.max_bytes {
            let outcome = Outcome::file(out);
            let cut = length - start > max_seconds + 0.05;
            return Ok(if cut { outcome.with_note(Note::new("cut_to").arg("seconds", max_seconds)) } else { outcome });
        }
        rate *= platform.max_bytes as f64 / size.max(1) as f64 * 0.9;
    }
    Err(Error::new(xnz_core::ErrorCode::Unreachable, "this clip is too complex to fit in a sticker"))
}
