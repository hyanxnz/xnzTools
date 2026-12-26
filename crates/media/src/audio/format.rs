//! Audio file formats: which encoder writes them, and what else they can carry.

use crate::probe::{MediaInfo, Stream, StreamKind};
use std::path::Path;
use xnz_core::kind::ext_of;

/// Kilobits per second.
pub const BITRATES: &[&str] = &["96", "128", "192", "256", "320"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub ext: &'static str,
    pub encoder: &'static str,
    pub lossless: bool,
    /// Can hold cover art written by FFmpeg.
    pub cover: bool,
}

const fn format(ext: &'static str, encoder: &'static str, lossless: bool, cover: bool) -> AudioFormat {
    AudioFormat { ext, encoder, lossless, cover }
}

const MP3: AudioFormat = format("mp3", "libmp3lame", false, true);
const M4A: AudioFormat = format("m4a", "aac", false, true);
const ALAC: AudioFormat = format("m4a", "alac", true, true);
const OPUS: AudioFormat = format("opus", "libopus", false, false);
const OGG: AudioFormat = format("ogg", "libvorbis", false, false);
const FLAC: AudioFormat = format("flac", "flac", true, true);
const WAV: AudioFormat = format("wav", "pcm", true, false);
const AIFF: AudioFormat = format("aiff", "pcm", true, false);
const AC3: AudioFormat = format("ac3", "ac3", false, false);

impl AudioFormat {
    pub fn named(name: &str) -> Self {
        match name {
            "m4a" => M4A,
            "opus" => OPUS,
            "ogg" => OGG,
            "flac" => FLAC,
            "wav" => WAV,
            _ => MP3,
        }
    }

    /// The source's own format, or the closest one worth writing today.
    pub fn like(path: &Path, audio: &Stream) -> Self {
        match audio.codec.as_str() {
            "aac" => M4A,
            "alac" => ALAC,
            "opus" => OPUS,
            "vorbis" => OGG,
            "flac" => FLAC,
            "ac3" | "eac3" => AC3,
            c if c.starts_with("pcm_") => match ext_of(path).as_str() {
                "aif" | "aiff" => AIFF,
                _ => WAV,
            },
            "ape" | "wavpack" | "tta" | "tak" | "wmalossless" => FLAC,
            _ if audio.channels > 2 => M4A,
            _ => MP3,
        }
    }

    /// Encoder options for the single audio stream of an output.
    pub fn encode_args(self, source: &Stream, kbps: Option<u32>) -> Vec<String> {
        let channels = source.channels.clamp(1, 8);
        let deep = source.bit_depth > 16;
        let encoder = match (self.encoder, self.ext) {
            ("pcm", "aiff") if deep => "pcm_s24be",
            ("pcm", "aiff") => "pcm_s16be",
            ("pcm", _) if deep => "pcm_s24le",
            ("pcm", _) => "pcm_s16le",
            (e, _) => e,
        };
        let mut args: Vec<String> = vec!["-c:a".into(), encoder.into()];
        let mut add = |a: &str, b: String| args.extend([a.to_string(), b]);
        let kbps = kbps.unwrap_or_else(|| self.matching_bitrate(source));
        match encoder {
            // Vorbis rejects some bitrates outright; its quality scale always works.
            "libvorbis" => add("-q:a", ((f64::from(kbps) - 64.0) / 32.0 + 2.0).clamp(0.0, 10.0).to_string()),
            "libopus" => add("-b:a", format!("{}k", kbps.min(256 * channels))),
            "libmp3lame" | "aac" => add("-b:a", format!("{kbps}k")),
            "ac3" => add("-b:a", format!("{}k", if channels > 2 { 448 } else { kbps })),
            // Lossy sources decode to floating point, which these would store as 24 bits of noise.
            "flac" => add("-sample_fmt", if deep { "s32" } else { "s16" }.into()),
            "alac" => add("-sample_fmt", if deep { "s32p" } else { "s16p" }.into()),
            _ => {}
        }
        match encoder {
            "libmp3lame" if channels > 2 => add("-ac", "2".into()),
            // Also turns "5.1(side)" into the plain 5.1 that Opus insists on.
            "libopus" | "ac3" if channels > 2 => add("-ac", channels.min(if encoder == "ac3" { 6 } else { 8 }).to_string()),
            _ => {}
        }
        args
    }

    /// At least the source's bitrate, so a second lossy generation loses as little as possible.
    fn matching_bitrate(self, source: &Stream) -> u32 {
        let kbps = source.bitrate.map_or(192, |b| (b / 1000) as u32);
        [128, 160, 192, 224, 256, 320].into_iter().find(|k| *k + 8 >= kbps).unwrap_or(320)
    }
}

/// Extension for a stream copied as it is.
pub fn ext_for_codec(codec: &str) -> &'static str {
    match codec {
        "mp3" => "mp3",
        "aac" | "alac" => "m4a",
        "opus" => "opus",
        "vorbis" => "ogg",
        "flac" => "flac",
        "ac3" => "ac3",
        "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "pcm_f32le" | "pcm_u8" => "wav",
        _ => "mka",
    }
}

/// Options that carry tags and cover art over to a new audio file.
pub fn carry_over(info: &MediaInfo, audio: &Stream, to: AudioFormat) -> Vec<String> {
    let mut args = vec![];
    // Ogg keeps tags in the stream; everything else keeps them in the file.
    let in_file = ["title", "artist", "album"].iter().any(|k| info.tags.contains_key(*k));
    if !in_file && ["title", "artist", "album"].iter().any(|k| audio.tags.contains_key(*k)) {
        args.extend(["-map_metadata".into(), format!("0:s:{}", audio.index)]);
    }
    let cover = info.of(StreamKind::Cover).find(|s| matches!(s.codec.as_str(), "mjpeg" | "png"));
    if let Some(c) = cover.filter(|_| to.cover) {
        args.extend(["-map".into(), format!("0:{}", c.index), "-c:v".into(), "copy".into()]);
        args.extend(["-disposition:v:0".into(), "attached_pic".into()]);
    }
    if to.ext == "mp3" {
        // The tag version Windows Explorer understands.
        args.extend(["-id3v2_version".into(), "3".into()]);
    }
    args
}
