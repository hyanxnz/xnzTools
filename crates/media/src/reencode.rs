//! The common shape of a video edit: filter and re-encode the picture, carry everything else over.

use crate::encode::{self, Codec, Container, Engine, Quality, Target};
use crate::ffmpeg::{Cmd, Ff, Report, written};
use crate::probe::{MediaInfo, Stream, StreamKind};
use std::path::{Path, PathBuf};
use xnz_core::Result;

pub enum Audio {
    /// Copied when the container takes it, converted otherwise.
    Keep,
    /// Always converted, optionally at a given bitrate.
    Encode(Option<u64>),
    /// One filter chain per audio track, in file order.
    Filters(Vec<String>),
    Drop,
}

pub struct Reencode<'a> {
    pub input: &'a Path,
    pub info: &'a MediaInfo,
    pub video: &'a Stream,
    pub target: Target,
    pub codec: Codec,
    pub quality: Quality,
    pub engine: Engine,
    /// Start and length of the part to keep, in seconds.
    pub part: Option<(f64, f64)>,
    pub filters: Vec<String>,
    pub audio: Audio,
    pub subtitles: bool,
    /// Off when the edit changes the timeline in a way FFmpeg does not apply to chapters.
    pub chapters: bool,
    /// Turns HDR into ordinary video even if the codec could keep it.
    pub force_sdr: bool,
    /// Length of the result, for progress.
    pub length: f64,
    pub stop_above: Option<u64>,
    /// Where relative names used by `filters` live.
    pub cwd: Option<&'a Path>,
}

impl<'a> Reencode<'a> {
    /// An edit that should look like its source: same container and codec family, high quality.
    pub fn like_source(input: &'a Path, info: &'a MediaInfo, length: f64, engine: Engine) -> Result<Self> {
        let video = info.need_video()?;
        let target = Target::like(input);
        Ok(Self {
            input,
            info,
            video,
            codec: Codec::like(target.container, video),
            target,
            quality: Quality::High,
            engine,
            part: None,
            filters: vec![],
            audio: Audio::Keep,
            subtitles: true,
            chapters: true,
            force_sdr: false,
            length,
            stop_above: None,
            cwd: None,
        })
    }

    pub fn filter(mut self, f: impl Into<String>) -> Self {
        self.filters.push(f.into());
        self
    }

    pub fn run(&self, ff: &Ff, out: PathBuf) -> Result<(PathBuf, Report)> {
        let deep = self.keeps_deep_color();
        let (w, h) = self.video.display_size();
        let megapixels = f64::from(w) * f64::from(h) * self.video.fps.unwrap_or(30.0) * self.length / 1e6;
        let encoder = encode::pick(ff, self.codec, self.engine, megapixels, deep)?;
        let report = match ff.run(self.command(ff, encoder, deep, &out)) {
            // Sessions run out and drivers misbehave; the CPU always works.
            Err(e) if encode::is_gpu(encoder) && self.engine == Engine::Auto && !e.is_cancelled() => {
                let encoder = encode::pick(ff, self.codec, Engine::Cpu, 0.0, deep)?;
                ff.run(self.command(ff, encoder, deep, &out))?
            }
            other => other?,
        };
        Ok((written(out)?, report))
    }

    fn keeps_deep_color(&self) -> bool {
        self.video.bit_depth > 8 && matches!(self.codec, Codec::H265 | Codec::Av1) && !self.force_sdr
    }

    fn command(&self, ff: &Ff, encoder: &str, deep: bool, out: &Path) -> Cmd {
        let container = self.target.container;
        let mut cmd = Cmd::new();
        if let Some((start, _)) = self.part {
            cmd = cmd.args(["-ss", &secs(start)]);
        }
        cmd = cmd.input(self.input);
        if let Some((_, length)) = self.part {
            cmd = cmd.args(["-t", &secs(length)]);
        }
        cmd = cmd.args(["-map", &format!("0:{}", self.video.index)]);
        cmd = cmd.args(["-vf", &self.filter_chain(ff, deep)]).args(["-c:v", encoder]);
        cmd = cmd.args(encode::quality_args(encoder, self.quality)).args(encode::format_args(encoder, container, deep));
        cmd = cmd.args(audio_args(self.info, container, &self.audio));
        if self.subtitles {
            cmd = cmd.args(subtitle_args(self.info, container));
        }
        if !self.chapters {
            cmd = cmd.args(["-map_chapters", "-1"]);
        }
        if let Some(limit) = self.stop_above {
            cmd = cmd.stop_above(limit);
        }
        if let Some(dir) = self.cwd {
            cmd = cmd.cwd(dir);
        }
        cmd.args(container.mux_args()).output(out).duration(Some(self.length))
    }

    fn filter_chain(&self, ff: &Ff, deep: bool) -> String {
        let mut chain: Vec<String> = deinterlace(self.video).into_iter().collect();
        let tone_map = if deep { None } else { encode::tone_map(ff, self.video) };
        if self.force_sdr {
            chain.extend(tone_map);
            chain.extend(self.filters.iter().cloned());
        } else {
            // After the filters, which often leave fewer pixels to convert.
            chain.extend(self.filters.iter().cloned());
            chain.extend(tone_map);
        }
        chain.push(EVEN.into());
        chain.join(",")
    }
}

/// The usual 4:2:0 color layout cannot store odd sizes.
pub const EVEN: &str = "crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0";

pub fn deinterlace(video: &Stream) -> Option<String> {
    video.interlaced.then(|| "bwdif=mode=send_frame:deint=interlaced".into())
}

/// Filters that make decoded frames look right as pictures: square pixels, ordinary brightness and
/// the color matrix players assume.
pub fn picture_filters(ff: &Ff, video: &Stream) -> Vec<String> {
    let mut chain: Vec<String> = deinterlace(video).into_iter().collect();
    if video.sar.0 != video.sar.1 {
        chain.push(SQUARE.into());
    }
    if let Some(f) = encode::tone_map(ff, video) {
        chain.push(f);
    } else if video.color_space.is_none() && video.width.min(video.height) >= 720 {
        // Untagged HD video is BT.709 by convention, but FFmpeg would assume the SD matrix.
        chain.push("setparams=colorspace=bt709".into());
    }
    chain
}

/// Turns non-square pixels into square ones, as seen on screen.
pub const SQUARE: &str = "scale=trunc(iw*sar/2)*2:ih,setsar=1";

/// Seconds with a precision that never lands on scientific notation.
pub fn secs(t: f64) -> String {
    format!("{t:.6}")
}

pub fn audio_args(info: &MediaInfo, container: Container, plan: &Audio) -> Vec<String> {
    let mut args = vec![];
    if matches!(plan, Audio::Drop) {
        return args;
    }
    for (n, s) in info.of(StreamKind::Audio).filter(|s| s.codec != "unknown").enumerate() {
        args.extend(["-map".into(), format!("0:{}", s.index)]);
        match plan {
            Audio::Keep if container.plays_audio(&s.codec) => args.extend([format!("-c:a:{n}"), "copy".into()]),
            Audio::Keep | Audio::Drop => args.extend(container.audio_args(n, s, None)),
            Audio::Encode(rate) => args.extend(container.audio_args(n, s, *rate)),
            Audio::Filters(chains) => {
                args.extend(chains.get(n).into_iter().flat_map(|c| [format!("-filter:a:{n}"), c.clone()]));
                args.extend(container.audio_args(n, s, None));
            }
        }
    }
    args
}

pub fn subtitle_args(info: &MediaInfo, container: Container) -> Vec<String> {
    let mut args = vec![];
    let kept = info.of(StreamKind::Subtitle).filter_map(|s| Some((s, container.subtitle_codec(s)?)));
    for (n, (s, codec)) in kept.enumerate() {
        args.extend(["-map".into(), format!("0:{}", s.index), format!("-c:s:{n}"), codec.into()]);
    }
    if container == Container::Mkv {
        // Fonts that styled subtitles refer to.
        for s in info.of(StreamKind::Attachment) {
            args.extend(["-map".into(), format!("0:{}", s.index), "-c:t".into(), "copy".into()]);
        }
    }
    args
}

/// Moves the streams to another container untouched.
pub fn remux(input: &Path, info: &MediaInfo, video: &Stream, container: Container, audio: &Audio, out: &Path) -> Cmd {
    let mut cmd = Cmd::new().args(["-fflags", "+genpts"]).input(input);
    cmd = cmd.args(["-map", &format!("0:{}", video.index), "-c:v", "copy"]);
    if video.codec == "hevc" && matches!(container, Container::Mp4 | Container::Mov) {
        cmd = cmd.args(["-tag:v", "hvc1"]);
    }
    cmd = cmd.args(audio_args(info, container, audio)).args(subtitle_args(info, container));
    cmd.args(container.mux_args()).output(out).duration(info.duration)
}
