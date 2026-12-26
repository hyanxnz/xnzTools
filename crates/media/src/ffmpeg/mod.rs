//! FFmpeg as a tool the rest of the crate can use: build a [`Cmd`], hand it to [`Ff::run`].

mod errors;
pub mod locate;
mod process;

use crate::probe::{self, MediaInfo};
use locate::{Capabilities, FfmpegPaths};
use process::{Run, Stdout};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use xnz_core::{CancelToken, Ctx, Env, Error, ErrorCode, Result};

/// Demuxers for actual media. Playlists and scripts (`hls`, `concat`, `dash`, `image2` patterns,
/// `avisynth`...) are absent on purpose: they make FFmpeg open *other* files or URLs, and FFmpeg
/// picks a demuxer by content, so a playlist renamed to `.mp4` would otherwise be followed.
const MEDIA_FORMATS: &str = "mov,matroska,avi,asf,flv,live_flv,mpeg,mpegts,mpegvideo,h264,hevc,m4v,av1,obu,ivf,vc1,h263,ogg,\
wav,w64,mp3,flac,aac,loas,ac3,eac3,dts,dtshd,truehd,mlp,amr,amrnb,amrwb,aiff,caf,au,ape,wv,tta,tak,mpc,mpc8,xwma,dv,mxf,gxf,\
nut,rm,wtv,yuv4mpegpipe,gif,apng,webp_anim";
const SUBTITLE_FORMATS: &str = "srt,webvtt,ass";
const PROTOCOLS: &str = "file,pipe";

/// One FFmpeg invocation, always as an argument vector.
#[derive(Default)]
pub struct Cmd {
    args: Vec<OsString>,
    cwd: Option<PathBuf>,
    /// Length of the output in seconds, to turn timestamps into progress.
    duration: Option<f64>,
    span: Option<(f32, f32)>,
    stop_above: Option<u64>,
    info_log: bool,
}

impl Cmd {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn arg(mut self, a: impl Into<OsString>) -> Self {
        self.args.push(a.into());
        self
    }
    pub fn args<S: Into<OsString>>(mut self, a: impl IntoIterator<Item = S>) -> Self {
        self.args.extend(a.into_iter().map(Into::into));
        self
    }
    fn guarded_input(self, formats: &str, path: &Path) -> Self {
        self.args(["-protocol_whitelist", PROTOCOLS, "-format_whitelist", formats, "-i"]).arg(file_url(path))
    }
    /// An untrusted media file. Options for this input go right before the call.
    pub fn input(self, path: &Path) -> Self {
        self.guarded_input(MEDIA_FORMATS, path)
    }
    pub fn subtitle_input(self, path: &Path) -> Self {
        self.guarded_input(SUBTITLE_FORMATS, path)
    }
    /// A still picture whose type was already identified by its magic bytes.
    pub fn picture_input(self, path: &Path, demuxer: &str) -> Self {
        self.args(["-f", demuxer]).guarded_input(demuxer, path)
    }
    /// A list of intermediate files written by us, for the concat demuxer.
    pub fn list_input(self, list: &Path) -> Self {
        let formats = format!("concat,{MEDIA_FORMATS}");
        self.args(["-f", "concat", "-safe", "0"]).guarded_input(&formats, list)
    }
    /// A synthetic source such as `anullsrc`.
    pub fn generated_input(self, graph: &str) -> Self {
        self.args(["-f", "lavfi", "-i", graph])
    }
    pub fn output(self, path: &Path) -> Self {
        self.arg(file_url(path))
    }
    /// Folder for relative names inside filters and options, which spares us their fragile escaping.
    pub fn cwd(mut self, dir: &Path) -> Self {
        self.cwd = Some(dir.into());
        self
    }
    pub fn duration(mut self, secs: Option<f64>) -> Self {
        self.duration = secs;
        self
    }
    /// Which part of the whole job this command stands for.
    pub fn span(mut self, from: f32, to: f32) -> Self {
        self.span = Some((from, to));
        self
    }
    /// Gives up as soon as the output outgrows `bytes`; see [`Run::too_big`].
    pub fn stop_above(mut self, bytes: u64) -> Self {
        self.stop_above = Some(bytes);
        self
    }
    /// Keeps a long log at `info` level, for filters that report measurements there.
    pub fn with_log(mut self) -> Self {
        self.info_log = true;
        self
    }
}

/// `file:` keeps names like `a:b.mp4` or `-x.mp4` from being read as a protocol or an option.
pub fn file_url(path: &Path) -> OsString {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut url = OsString::from("file:");
    url.push(path);
    url
}

pub struct Report {
    pub log: String,
    /// Stopped by [`Cmd::stop_above`]; the output is incomplete.
    pub too_big: bool,
    /// Timestamp reached by the output, in seconds.
    pub reached: f64,
}

/// A located FFmpeg bound to one run's cancellation and progress.
pub struct Ff<'a> {
    pub paths: FfmpegPaths,
    pub caps: Arc<Capabilities>,
    cancel: CancelToken,
    progress: Box<dyn Fn(f32) + 'a>,
    /// Limit for each process. Only for callers without a cancel button.
    timeout: Option<Duration>,
}

impl<'a> Ff<'a> {
    pub fn new(ctx: &'a Ctx) -> Result<Self> {
        let (paths, caps) = locate::require(ctx.env)?;
        Ok(Self { paths, caps, cancel: ctx.cancel.clone(), progress: Box::new(|f| ctx.progress(f)), timeout: None })
    }

    /// For quick questions outside of a job.
    pub fn detached(env: &Env, timeout: Duration) -> Result<Ff<'static>> {
        let (paths, caps) = locate::require(env)?;
        let progress = Box::new(|_| {});
        Ok(Ff { paths, caps, cancel: CancelToken::default(), progress, timeout: Some(timeout) })
    }

    pub fn progress(&self, fraction: f32) {
        (self.progress)(fraction);
    }

    pub fn probe(&self, path: &Path) -> Result<MediaInfo> {
        let mut args: Vec<OsString> = ["-hide_banner", "-v", "error", "-protocol_whitelist", PROTOCOLS].map(Into::into).into();
        args.extend(["-format_whitelist", MEDIA_FORMATS, "-show_format", "-show_streams", "-show_chapters"].map(Into::into));
        args.extend(["-show_data_hash", "crc32", "-of", "json", "-i"].map(Into::into));
        args.push(file_url(path));
        // Metadata of a sane file takes milliseconds; a hostile one could stall forever.
        let timeout = Some(self.timeout.unwrap_or(Duration::from_secs(120)));
        let exe = self.paths.ffprobe.as_path();
        let run = Run { exe, args: &args, cwd: None, cancel: &self.cancel, timeout, log_limit: 16 * 1024 };
        // FFmpeg reports a missing file and a locked one alike; the system knows better.
        let size = std::fs::File::open(path)?.metadata()?.len();
        let done = run.exec(Stdout::Capture(32 << 20))?;
        if !done.success {
            return Err(errors::classify(&done.log));
        }
        probe::parse(&done.stdout, size)
    }

    pub fn run(&self, cmd: Cmd) -> Result<Report> {
        let level = if cmd.info_log { "info" } else { "error" };
        let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-nostats", "-loglevel", level].map(Into::into).into();
        args.extend(["-progress", "pipe:1", "-stats_period", "0.2"].map(Into::into));
        args.extend(cmd.args);
        let (from, to) = cmd.span.unwrap_or((0.0, 1.0));
        let mut reached = 0f64;
        let mut too_big = false;
        let mut on_line = |line: &str| {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                reached = reached.max(us / 1e6);
                if let Some(d) = cmd.duration.filter(|d| *d > 0.0) {
                    self.progress(from + (to - from) * (reached / d).clamp(0.0, 1.0) as f32);
                }
            }
            if let Some(size) = line.strip_prefix("total_size=").and_then(|v| v.parse::<u64>().ok()) {
                too_big |= cmd.stop_above.is_some_and(|max| size > max);
            }
            !too_big
        };
        let run = Run {
            exe: &self.paths.ffmpeg,
            args: &args,
            cwd: cmd.cwd.as_deref(),
            cancel: &self.cancel,
            timeout: self.timeout,
            log_limit: if cmd.info_log { 8 << 20 } else { 16 * 1024 },
        };
        let done = run.exec(Stdout::Lines(&mut on_line))?;
        if !done.success && !done.stopped {
            return Err(errors::classify(&done.log));
        }
        Ok(Report { log: done.log, too_big, reached })
    }

    /// Runs a command that writes its result to `pipe:1`.
    pub fn capture(&self, cmd: Cmd, max: usize) -> Result<Vec<u8>> {
        let mut args: Vec<OsString> = ["-hide_banner", "-nostdin", "-nostats", "-loglevel", "error"].map(Into::into).into();
        args.extend(cmd.args);
        let run = Run {
            exe: &self.paths.ffmpeg,
            args: &args,
            cwd: cmd.cwd.as_deref(),
            cancel: &self.cancel,
            timeout: self.timeout,
            log_limit: 16 * 1024,
        };
        let done = run.exec(Stdout::Capture(max))?;
        if done.success { Ok(done.stdout) } else { Err(errors::classify(&done.log)) }
    }

    /// Length in seconds. Recordings made by browsers often lack it, so it is measured when missing.
    pub fn length(&self, path: &Path, info: &MediaInfo) -> Result<f64> {
        if let Some(d) = info.duration {
            return Ok(d);
        }
        let done = self.run(Cmd::new().input(path).args(["-map", "0:V?", "-map", "0:a?", "-c", "copy", "-f", "null", "-"]))?;
        if done.reached > 0.0 { Ok(done.reached) } else { Err(Error::corrupt("the file has no playable content")) }
    }
}

/// FFmpeg exits successfully even when nothing was left to write, such as when seeking past the end.
pub fn written(path: PathBuf) -> Result<PathBuf> {
    match std::fs::metadata(&path) {
        Ok(m) if m.len() > 0 => Ok(path),
        _ => Err(Error::new(ErrorCode::Corrupt, "ffmpeg could not get any content out of this file")),
    }
}
