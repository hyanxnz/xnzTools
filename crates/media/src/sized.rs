//! Encoding to a size limit: pick a resolution the bitrate can carry, encode in two passes, and
//! correct until the result fits.

use crate::encode::{self, Codec, Container, Engine, Quality, Target};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::{MediaInfo, Stream};
use crate::reencode::{EVEN, deinterlace};
use std::path::{Path, PathBuf};
use xnz_core::{Ctx, Error, ErrorCode, Result};

pub struct Goal {
    /// Bytes.
    pub limit: u64,
    pub target: Target,
    pub codec: Codec,
    pub engine: Engine,
    /// Cap for the shorter side: `720` means "at most 720p", in either orientation.
    pub max_short: Option<u32>,
    pub max_fps: f64,
}

pub struct Fitted {
    pub path: PathBuf,
    /// Shorter side of the result, when it had to shrink.
    pub reduced_to: Option<u32>,
}

/// How one attempt will be encoded.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    size: (u32, u32),
    fps: Option<f64>,
    video_rate: u64,
    audio_rate: u64,
}

const LADDER: &[u32] = &[2160, 1440, 1080, 720, 540, 480, 360, 240, 144];
const ATTEMPTS: i32 = 7;

pub fn fit(ff: &Ff, ctx: &Ctx, input: &Path, info: &MediaInfo, goal: &Goal) -> Result<Fitted> {
    let video = info.need_video()?;
    let length = ff.length(input, info)?;
    let deep = video.bit_depth > 8 && matches!(goal.codec, Codec::H265 | Codec::Av1);
    // Two CPU passes hit a target far more precisely than a GPU's single one, so `auto` never uses the GPU here.
    let engine = if goal.engine == Engine::Auto { Engine::Cpu } else { goal.engine };
    let encoder = encode::pick(ff, goal.codec, engine, 0.0, deep)?;
    let temp = ctx.temp()?;
    let out = ctx.output(&goal.target.ext);
    let job = Job { ff, input, info, video, goal, encoder, deep, length, dir: temp.path(), out: &out };

    let (w, h) = video.display_size();
    let source_short = w.min(h);
    let mut max_short = goal.max_short.unwrap_or(u32::MAX).min(source_short);
    let mut budget = goal.limit as f64;
    let mut analyzed: Option<Plan> = None;
    for attempt in 0..ATTEMPTS {
        let plan = plan(video, info.audio(), goal, length, budget, max_short)?;
        let shape = |p: &Plan| (p.size, p.fps);
        let done = 1.0 - 0.4f32.powi(attempt);
        let span = (done, 1.0 - 0.4f32.powi(attempt + 1));
        // With room to spare, constant quality looks as good and wastes nothing.
        let roomy = bits_per_pixel(&plan, video) > 0.12;
        if attempt == 0 && roomy && job.constant_quality(&plan, span)? {
            return finish(out, goal, &plan, source_short);
        }
        if job.two_passes() && analyzed.as_ref().is_none_or(|a| shape(a) != shape(&plan)) {
            job.first_pass(&plan, (span.0, span.0 + (span.1 - span.0) * 0.4))?;
            analyzed = Some(plan.clone());
            job.final_pass(&plan, (span.0 + (span.1 - span.0) * 0.4, span.1))?;
        } else {
            job.final_pass(&plan, span)?;
        }
        let size = std::fs::metadata(&out)?.len();
        if size > 0 && size <= goal.limit {
            return finish(out, goal, &plan, source_short);
        }
        budget *= (goal.limit as f64 / size.max(1) as f64).min(1.0) * 0.97;
        if attempt >= 2 {
            // The encoder is at its worst quality already; only fewer pixels can help.
            let short = plan.size.0.min(plan.size.1);
            max_short = LADDER.iter().copied().find(|s| *s < short).ok_or_else(|| unreachable(goal))?;
        }
    }
    Err(unreachable(goal))
}

fn finish(out: PathBuf, goal: &Goal, plan: &Plan, source_short: u32) -> Result<Fitted> {
    let path = written(out)?;
    debug_assert!(std::fs::metadata(&path).is_ok_and(|m| m.len() <= goal.limit));
    let short = plan.size.0.min(plan.size.1);
    Ok(Fitted { path, reduced_to: (short + 1 < source_short).then_some(short) })
}

fn unreachable(goal: &Goal) -> Error {
    Error::new(ErrorCode::Unreachable, format!("this video cannot fit in {} bytes, even at the lowest quality", goal.limit))
}

fn bits_per_pixel(p: &Plan, video: &Stream) -> f64 {
    let fps = p.fps.or(video.fps).unwrap_or(30.0);
    p.video_rate as f64 / (f64::from(p.size.0) * f64::from(p.size.1) * fps)
}

/// Splits `budget` bytes between video and audio and picks the largest picture that still looks fine.
fn plan(video: &Stream, audio: Option<&Stream>, goal: &Goal, length: f64, budget: f64, max_short: u32) -> Result<Plan> {
    let source_fps = video.fps.unwrap_or(30.0);
    let fps = source_fps.min(goal.max_fps);
    // Index entries per frame, plus headers.
    let overhead = 4000.0 + length * (fps * 14.0 + if audio.is_some() { 400.0 } else { 0.0 });
    let total = (budget - overhead) * 8.0 / length.max(0.04) * 0.99;
    let audio_rate = audio.map_or(0.0, |a| {
        let source = a.bitrate.map_or(f64::MAX, |b| b as f64);
        (total * 0.12).min(source).clamp(24_000.0, 128_000.0)
    });
    let rate = total - audio_rate;
    // Bits per pixel below which a smaller picture looks better than a blocky one.
    let (good, bearable) = if goal.codec == Codec::H264 { (0.05, 0.02) } else { (0.033, 0.013) };

    let (w, h) = video.display_size();
    let short = w.min(h);
    let mut sizes = vec![max_short.min(short)];
    sizes.extend(LADDER.iter().copied().filter(|s| *s < max_short.min(short)));
    let smallest = sizes.last().copied().unwrap_or(short);
    for s in sizes {
        let size = scaled((w, h), s);
        let pixels = f64::from(size.0) * f64::from(size.1);
        let mut rates = vec![fps];
        rates.extend([30.0].into_iter().filter(|r| *r < fps - 1.0));
        rates.extend([15.0].into_iter().filter(|r| s == smallest && *r < fps - 1.0));
        for f in rates {
            let wanted = if s == smallest { bearable } else { good };
            if rate / (pixels * f) >= wanted {
                let changed = (f < source_fps - 0.01).then_some(f);
                return Ok(Plan { size, fps: changed, video_rate: rate as u64, audio_rate: audio_rate as u64 });
            }
        }
    }
    Err(unreachable(goal))
}

/// Resizes so the shorter side becomes `short`, with even dimensions. Never enlarges.
pub fn scaled((w, h): (u32, u32), short: u32) -> (u32, u32) {
    let factor = (f64::from(short) / f64::from(w.min(h).max(1))).min(1.0);
    let even = |v: u32| (((f64::from(v) * factor / 2.0).round() as u32) * 2).max(2);
    (even(w), even(h))
}

struct Job<'a> {
    ff: &'a Ff<'a>,
    input: &'a Path,
    info: &'a MediaInfo,
    video: &'a Stream,
    goal: &'a Goal,
    encoder: &'static str,
    deep: bool,
    length: f64,
    dir: &'a Path,
    out: &'a Path,
}

impl Job<'_> {
    fn two_passes(&self) -> bool {
        matches!(self.encoder, "libx264" | "libx265" | "libvpx-vp9" | "libaom-av1")
    }

    fn base(&self, plan: &Plan, span: (f32, f32)) -> Cmd {
        let mut chain: Vec<String> = deinterlace(self.video).into_iter().collect();
        chain.extend(plan.fps.map(|f| format!("fps={f}")));
        chain.push(format!("scale={}:{}:flags=lanczos,setsar=1", plan.size.0, plan.size.1));
        chain.extend(if self.deep { None } else { encode::tone_map(self.ff, self.video) });
        chain.push(EVEN.into());
        Cmd::new()
            .input(self.input)
            .args(["-map", &format!("0:{}", self.video.index), "-vf", &chain.join(","), "-c:v", self.encoder])
            .cwd(self.dir)
            .duration(Some(self.length))
            .span(span.0, span.1)
    }

    fn finish(&self, cmd: Cmd, plan: &Plan) -> Cmd {
        let container = self.goal.target.container;
        let mut cmd = cmd.args(encode::format_args(self.encoder, container, self.deep));
        if let Some(a) = self.info.audio() {
            cmd = cmd.args(["-map", &format!("0:{}", a.index)]).args(container.audio_args(0, a, Some(plan.audio_rate)));
            // Few bits sound better spent on one channel at a lower sampling rate.
            cmd = cmd.args(["-ac:a:0", if plan.audio_rate < 48_000 || a.channels < 2 { "1" } else { "2" }]);
            if plan.audio_rate < 40_000 && container != Container::Webm {
                cmd = cmd.args(["-ar", "24000"]);
            }
        }
        cmd
    }

    /// `false` when it would not fit.
    fn constant_quality(&self, plan: &Plan, span: (f32, f32)) -> Result<bool> {
        let cmd = self.base(plan, span).args(encode::quality_args(self.encoder, Quality::High));
        let cmd = self.finish(cmd, plan).stop_above(self.goal.limit);
        let report = self.ff.run(cmd.args(self.goal.target.container.mux_args()).output(self.out))?;
        Ok(!report.too_big && std::fs::metadata(self.out)?.len() <= self.goal.limit)
    }

    fn first_pass(&self, plan: &Plan, span: (f32, f32)) -> Result<()> {
        let cmd = self.base(plan, span).args(self.rate_args(plan));
        let cmd = cmd.args(encode::format_args(self.encoder, self.goal.target.container, self.deep));
        self.ff.run(self.pass(cmd, 1).args(["-an", "-f", "null", "-"])).map(drop)
    }

    fn final_pass(&self, plan: &Plan, span: (f32, f32)) -> Result<()> {
        let cmd = self.finish(self.base(plan, span).args(self.rate_args(plan)), plan);
        let cmd = if self.two_passes() { self.pass(cmd, 2) } else { cmd };
        self.ff.run(cmd.args(self.goal.target.container.mux_args()).output(self.out)).map(drop)
    }

    fn rate_args(&self, plan: &Plan) -> Vec<String> {
        let mut args = encode::preset_args(self.encoder);
        args.extend(["-b:v".into(), plan.video_rate.to_string()]);
        if encode::is_gpu(self.encoder) {
            let rate = |f: f64| (plan.video_rate as f64 * f).to_string();
            args.extend(["-maxrate".into(), rate(1.5), "-bufsize".into(), rate(2.0)]);
        }
        if self.encoder.ends_with("_nvenc") {
            args.extend(["-multipass".into(), "fullres".into()]);
        }
        args
    }

    /// The statistics file is named relative to the working directory; x265 cannot take a path with a colon.
    fn pass(&self, cmd: Cmd, n: u8) -> Cmd {
        if self.encoder == "libx265" {
            cmd.args(["-x265-params", &format!("log-level=error:pass={n}:stats=x265.log")])
        } else {
            cmd.args(["-pass", &n.to_string(), "-passlogfile", "pass"])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe;

    fn hd(fps: u32) -> Stream {
        let json = format!(
            r#"{{"streams":[{{"index":0,"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"{fps}/1"}}]}}"#
        );
        probe::parse(json.as_bytes(), 1).unwrap().streams.remove(0)
    }
    fn goal(limit: u64) -> Goal {
        let target = Target::new(Container::Mp4);
        Goal { limit, target, codec: Codec::H264, engine: Engine::Auto, max_short: None, max_fps: 60.0 }
    }

    #[test]
    fn shrinks_the_picture_as_the_budget_tightens() {
        let at = |mb: f64| plan(&hd(30), None, &goal((mb * 1e6) as u64), 60.0, mb * 1e6, u32::MAX).map(|p| p.size.1);
        assert_eq!(at(50.0).unwrap(), 1080);
        assert_eq!(at(12.0).unwrap(), 720);
        assert!(at(2.0).unwrap() <= 360);
        assert_eq!(at(0.05).unwrap_err().code, ErrorCode::Unreachable);
    }

    #[test]
    fn drops_to_30_fps_before_dropping_resolution() {
        let p = plan(&hd(60), None, &goal(0), 60.0, 30e6, u32::MAX).unwrap();
        assert_eq!((p.size.1, p.fps), (1080, Some(30.0)));
    }

    #[test]
    fn scaling_keeps_the_ratio_in_both_orientations() {
        assert_eq!(scaled((1920, 1080), 720), (1280, 720));
        assert_eq!(scaled((1080, 1920), 720), (720, 1280));
        assert_eq!(scaled((320, 180), 720), (320, 180));
    }
}
