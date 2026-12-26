//! Which codecs go in which container, and how each encoder is asked for a given quality.

use crate::ffmpeg::Ff;
use crate::probe::{Hdr, Stream};
use std::path::Path;
use xnz_core::{Error, Params, Result, kind::ext_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    Webm,
    Avi,
}

/// A container plus the extension to write, so `.m4v` stays `.m4v`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub container: Container,
    pub ext: String,
}

impl Target {
    pub fn new(container: Container) -> Self {
        Self { container, ext: container.ext().into() }
    }

    /// Keeps the source's container when we can write it well; legacy ones become MP4.
    pub fn like(path: &Path) -> Self {
        let ext = ext_of(path);
        match ext.as_str() {
            "mp4" | "m4v" => Self { container: Container::Mp4, ext },
            "mov" | "mkv" | "webm" => Self { container: Container::named(&ext), ext },
            _ => Self::new(Container::Mp4),
        }
    }
}

impl Container {
    pub fn named(name: &str) -> Self {
        match name {
            "mov" => Self::Mov,
            "mkv" => Self::Mkv,
            "webm" => Self::Webm,
            "avi" => Self::Avi,
            _ => Self::Mp4,
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Avi => "avi",
        }
    }
    /// Muxer options. The muxer is named because `.m4v` would select a restricted iPod variant.
    pub fn mux_args(self) -> &'static [&'static str] {
        match self {
            // faststart moves the index to the front, so playback can begin before a full download.
            Self::Mp4 => &["-f", "mp4", "-movflags", "+faststart"],
            Self::Mov => &["-f", "mov", "-movflags", "+faststart"],
            Self::Mkv => &["-f", "matroska"],
            Self::Webm => &["-f", "webm"],
            Self::Avi => &["-f", "avi"],
        }
    }

    /// Video that ordinary players expect in this container.
    pub fn plays_video(self, codec: &str) -> bool {
        match self {
            Self::Mp4 => matches!(codec, "h264" | "hevc" | "av1" | "mpeg4"),
            Self::Mov => matches!(codec, "h264" | "hevc" | "prores" | "mpeg4" | "mjpeg" | "dnxhd"),
            Self::Mkv => codec != "unknown",
            Self::Webm => matches!(codec, "vp8" | "vp9" | "av1"),
            Self::Avi => matches!(codec, "mpeg4" | "msmpeg4v2" | "msmpeg4v3" | "mjpeg"),
        }
    }
    /// Video that may be stored here when copying was explicitly requested.
    pub fn holds_video(self, codec: &str) -> bool {
        self.plays_video(codec)
            || match self {
                Self::Mp4 => matches!(codec, "vp9" | "mpeg2video" | "vvc"),
                Self::Mov => codec == "mpeg2video",
                Self::Avi => codec == "h264",
                Self::Mkv | Self::Webm => false,
            }
    }
    pub fn plays_audio(self, codec: &str) -> bool {
        match self {
            Self::Mp4 => matches!(codec, "aac" | "mp3" | "ac3" | "eac3" | "alac"),
            Self::Mov => matches!(codec, "aac" | "mp3" | "ac3" | "eac3" | "alac") || codec.starts_with("pcm_s"),
            Self::Mkv => codec != "unknown",
            Self::Webm => matches!(codec, "opus" | "vorbis"),
            Self::Avi => matches!(codec, "mp3" | "ac3" | "pcm_s16le"),
        }
    }
    fn audio_encoder(self) -> &'static str {
        match self {
            Self::Webm => "libopus",
            Self::Avi => "libmp3lame",
            _ => "aac",
        }
    }
    /// Codec for a subtitle stream, or `None` when it cannot be stored here.
    pub fn subtitle_codec(self, s: &Stream) -> Option<&'static str> {
        match self {
            Self::Mp4 | Self::Mov => s.is_text_subtitle().then_some("mov_text"),
            Self::Webm => s.is_text_subtitle().then_some("webvtt"),
            Self::Mkv if s.codec == "mov_text" => Some("subrip"),
            Self::Mkv => (s.codec != "unknown" && s.codec != "eia_608").then_some("copy"),
            Self::Avi => None,
        }
    }

    /// Options encoding output audio track `n` for this container.
    pub fn audio_args(self, n: usize, source: &Stream, bitrate: Option<u64>) -> Vec<String> {
        let encoder = self.audio_encoder();
        let channels = if self == Self::Avi { source.channels.min(2) } else { source.channels.min(8) }.max(1);
        let per_channel = if self == Self::Webm { 64_000 } else { 96_000 };
        // Five channels share a lot, so surround gets less per channel.
        let default = if channels > 2 { per_channel * 2 * u64::from(channels) / 3 } else { per_channel * u64::from(channels) };
        let rate = bitrate.unwrap_or(default);
        let mut args = vec![format!("-c:a:{n}"), encoder.into(), format!("-b:a:{n}"), rate.to_string()];
        args.extend([format!("-ac:a:{n}"), channels.to_string()]);
        args
    }
}

/// For copying into a file with the source's own extension, whatever it is.
pub fn copy_mux_args(ext: &str) -> &'static [&'static str] {
    match ext {
        "mp4" | "m4v" => Container::Mp4.mux_args(),
        "mov" => Container::Mov.mux_args(),
        _ => &[],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
    Av1,
    Vp9,
    /// Only for AVI, where newer codecs do not belong.
    Mpeg4,
}

impl Codec {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "h264" => Self::H264,
            "h265" => Self::H265,
            "av1" => Self::Av1,
            "vp9" => Self::Vp9,
            _ => return None,
        })
    }

    /// For edits: stays in the source's codec family, so a 10-bit HDR phone video stays one.
    pub fn like(container: Container, video: &Stream) -> Self {
        match container {
            Container::Webm if video.codec == "av1" => Self::Av1,
            Container::Webm => Self::Vp9,
            Container::Avi => Self::Mpeg4,
            _ if video.codec == "av1" => Self::Av1,
            _ if video.codec == "hevc" || video.hdr.is_some() => Self::H265,
            _ => Self::H264,
        }
    }

    pub fn check_container(self, c: Container) -> Result<()> {
        let ok = match c {
            Container::Mp4 | Container::Mkv => true,
            Container::Mov => matches!(self, Self::H264 | Self::H265),
            Container::Webm => matches!(self, Self::Vp9 | Self::Av1),
            Container::Avi => matches!(self, Self::H264 | Self::Mpeg4),
        };
        if ok { Ok(()) } else { Err(Error::param("codec", format!("{self:?} video cannot go in a .{} file", c.ext()))) }
    }

    fn cpu_encoders(self) -> &'static [&'static str] {
        match self {
            Self::H264 => &["libx264"],
            Self::H265 => &["libx265"],
            Self::Av1 => &["libsvtav1", "libaom-av1"],
            Self::Vp9 => &["libvpx-vp9"],
            Self::Mpeg4 => &["mpeg4"],
        }
    }
    fn gpu_prefix(self) -> Option<&'static str> {
        match self {
            Self::H264 => Some("h264_"),
            Self::H265 => Some("hevc_"),
            Self::Av1 => Some("av1_"),
            Self::Vp9 | Self::Mpeg4 => None,
        }
    }
    /// Megapixels per second an 8-core desktop encodes with the presets below.
    fn cpu_speed(self) -> f64 {
        match self {
            Self::H264 | Self::Mpeg4 => 350.0,
            Self::Av1 => 150.0,
            Self::H265 | Self::Vp9 => 80.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Auto,
    Cpu,
    Gpu,
}

impl Engine {
    pub fn from(p: &Params) -> Self {
        match p.str("encoder") {
            "cpu" => Self::Cpu,
            "gpu" => Self::Gpu,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    High,
    Balanced,
    Small,
}

impl Quality {
    pub fn named(name: &str) -> Self {
        match name {
            "high" => Self::High,
            "small" => Self::Small,
            _ => Self::Balanced,
        }
    }
}

/// With `auto`, the GPU takes over once the CPU would need about this long. GPU encoders make
/// larger files for the same quality, which is a fair trade only when it saves a real wait.
const PATIENCE_SECS: f64 = 45.0;

/// Chooses an FFmpeg encoder. `megapixels` is the amount of video to encode.
pub fn pick(ff: &Ff, codec: Codec, engine: Engine, megapixels: f64, deep_color: bool) -> Result<&'static str> {
    let cpu = codec.cpu_encoders().iter().copied().find(|e| ff.caps.has_encoder(e));
    let gpu = || {
        let prefix = codec.gpu_prefix()?;
        let works = |e: &&&str| e.starts_with(prefix) && !(deep_color && (e.ends_with("_amf") || codec == Codec::H264));
        ff.caps.gpu_encoders(&ff.paths).iter().find(works).copied()
    };
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()) as f64;
    let slow = megapixels / (codec.cpu_speed() * (cores / 16.0).clamp(0.2, 2.0)) > PATIENCE_SECS;
    let choice = match engine {
        Engine::Cpu => cpu,
        Engine::Gpu => {
            return gpu()
                .ok_or_else(|| Error::param("encoder", "no graphics card encoder for this codec works on this computer"));
        }
        Engine::Auto if slow || cpu.is_none() => gpu().or(cpu),
        Engine::Auto => cpu,
    };
    choice.ok_or_else(|| Error::unsupported(format!("this FFmpeg build cannot encode {codec:?}")))
}

pub fn is_gpu(encoder: &str) -> bool {
    ["_nvenc", "_qsv", "_amf"].iter().any(|s| encoder.ends_with(s))
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// Speed presets, common to constant-quality and target-bitrate encoding.
pub fn preset_args(encoder: &str) -> Vec<String> {
    strings(match encoder {
        "libx264" => &["-preset", "medium"],
        "libx265" => &["-preset", "medium"],
        "libsvtav1" => &["-preset", "8"],
        "libaom-av1" => &["-cpu-used", "6", "-row-mt", "1"],
        "libvpx-vp9" => &["-deadline", "good", "-cpu-used", "4", "-row-mt", "1", "-tile-columns", "2"],
        "mpeg4" => &["-vtag", "xvid"],
        e if e.ends_with("_nvenc") => &["-preset", "p5", "-tune", "hq", "-rc", "vbr"],
        e if e.ends_with("_qsv") => &["-preset", "medium"],
        e if e.ends_with("_amf") => &["-quality", "quality"],
        _ => &[],
    })
}

/// Constant quality. Values are matched by eye across encoders; the scales are not comparable.
pub fn quality_args(encoder: &str, q: Quality) -> Vec<String> {
    let level = |high: u32, balanced: u32, small: u32| {
        match q {
            Quality::High => high,
            Quality::Balanced => balanced,
            Quality::Small => small,
        }
        .to_string()
    };
    let mut args = preset_args(encoder);
    let rate = match encoder {
        "libx264" => vec!["-crf".into(), level(18, 23, 28)],
        "libx265" => vec!["-crf".into(), level(20, 25, 30)],
        "libsvtav1" => vec!["-crf".into(), level(24, 32, 42)],
        "libaom-av1" => vec!["-crf".into(), level(22, 30, 40), "-b:v".into(), "0".into()],
        "libvpx-vp9" => vec!["-crf".into(), level(24, 32, 40), "-b:v".into(), "0".into()],
        "mpeg4" => vec!["-q:v".into(), level(2, 4, 8)],
        "h264_nvenc" => vec!["-cq".into(), level(19, 25, 31), "-b:v".into(), "0".into()],
        "hevc_nvenc" => vec!["-cq".into(), level(21, 27, 33), "-b:v".into(), "0".into()],
        "av1_nvenc" => vec!["-cq".into(), level(26, 33, 42), "-b:v".into(), "0".into()],
        e if e.ends_with("_qsv") => vec!["-global_quality".into(), level(19, 25, 31)],
        _ => {
            let qp = level(19, 24, 30);
            vec!["-rc".into(), "cqp".into(), "-qp_i".into(), qp.clone(), "-qp_p".into(), qp]
        }
    };
    args.extend(rate);
    args
}

/// Pixel format and tagging. Ten-bit sources stay ten-bit where the codec is commonly decoded so.
pub fn format_args(encoder: &str, container: Container, deep_color: bool) -> Vec<String> {
    let mut args = vec!["-pix_fmt".into(), pixel_format(encoder, deep_color).into()];
    let hevc = encoder == "libx265" || encoder.starts_with("hevc_");
    if hevc && matches!(container, Container::Mp4 | Container::Mov) {
        // Apple players only recognize HEVC under this tag.
        args.extend(strings(&["-tag:v", "hvc1"]));
    }
    if encoder == "libx265" {
        args.extend(strings(&["-x265-params", "log-level=error"]));
    }
    if container == Container::Avi && encoder == "libx264" {
        args.extend(strings(&["-bf", "0"]));
    }
    args
}

pub fn pixel_format(encoder: &str, deep_color: bool) -> &'static str {
    match (deep_color, is_gpu(encoder)) {
        (true, true) => "p010le",
        (true, false) => "yuv420p10le",
        (false, _) => "yuv420p",
    }
}

/// Converts HDR to ordinary video. Without it colors come out gray and washed out.
pub fn tone_map(ff: &Ff, video: &Stream) -> Option<String> {
    let transfer = match video.hdr? {
        Hdr::Pq => "smpte2084",
        Hdr::Hlg => "arib-std-b67",
    };
    // 203 nits is the reference white of HDR video, so ordinary brightness keeps its level.
    (ff.caps.has_filter("zscale") && ff.caps.has_filter("tonemap")).then(|| {
        format!(
            "zscale=tin={transfer}:min=2020_ncl:pin=2020:rin=limited:t=linear:npl=203,format=gbrpf32le,zscale=p=709,\
             tonemap=mobius:desat=0,zscale=t=709:m=709:r=limited,format=yuv420p"
        )
    })
}
