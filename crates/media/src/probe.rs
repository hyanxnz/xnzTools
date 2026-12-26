//! What a media file contains, as reported by ffprobe.

use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use xnz_core::{Error, ErrorCode, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Video,
    /// Album art and thumbnails, which FFmpeg presents as video.
    Cover,
    Audio,
    Subtitle,
    Attachment,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hdr {
    /// PQ transfer: HDR10, HDR10+ and most Dolby Vision.
    Pq,
    Hlg,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stream {
    /// Position in the file, as in `-map 0:<index>`.
    pub index: usize,
    pub kind: StreamKind,
    pub codec: String,
    pub profile: Option<String>,
    /// As stored, before rotation.
    pub width: u32,
    pub height: u32,
    /// Clockwise turn players apply: 0, 90, 180 or 270.
    pub rotation: u32,
    /// Shape of a pixel; `(1, 1)` for square ones.
    pub sar: (u32, u32),
    pub fps: Option<f64>,
    pub pix_fmt: Option<String>,
    pub bit_depth: u32,
    pub color_space: Option<String>,
    pub hdr: Option<Hdr>,
    pub dolby_vision: bool,
    pub interlaced: bool,
    pub channels: u32,
    pub channel_layout: Option<String>,
    pub sample_rate: u32,
    pub bitrate: Option<u64>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub start: f64,
    pub duration: Option<f64>,
    /// Fingerprint of the codec's setup data; equal ones can be concatenated without re-encoding.
    pub setup_hash: Option<String>,
    pub tags: BTreeMap<String, String>,
}

impl Stream {
    /// Size as seen on screen: rotated and with square pixels.
    pub fn display_size(&self) -> (u32, u32) {
        let w = (u64::from(self.width) * u64::from(self.sar.0) / u64::from(self.sar.1.max(1))).clamp(1, 1 << 20) as u32;
        if self.rotation % 180 == 0 { (w, self.height) } else { (self.height, w) }
    }
    pub fn has_alpha(&self) -> bool {
        let named = |f: &String| f.starts_with("yuva") || f.contains("rgba") || f.contains("bgra") || f.contains("argb");
        self.pix_fmt.as_ref().is_some_and(named) || self.tags.get("alpha_mode").is_some_and(|v| v == "1")
    }
    /// Text subtitles can change format; picture ones (DVD, Blu-ray) can only be copied.
    pub fn is_text_subtitle(&self) -> bool {
        const TEXT: &[&str] = &["subrip", "ass", "ssa", "webvtt", "mov_text", "text", "srt", "subviewer", "microdvd", "sami"];
        self.kind == StreamKind::Subtitle && TEXT.contains(&self.codec.as_str())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    /// Demuxer names, such as `mov,mp4,m4a,3gp,3g2,mj2`.
    pub format: String,
    pub format_name: String,
    pub duration: Option<f64>,
    pub size: u64,
    pub bitrate: Option<u64>,
    pub chapters: usize,
    pub tags: BTreeMap<String, String>,
    pub streams: Vec<Stream>,
}

impl MediaInfo {
    pub fn of(&self, kind: StreamKind) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(move |s| s.kind == kind)
    }
    pub fn video(&self) -> Option<&Stream> {
        self.of(StreamKind::Video).next()
    }
    pub fn audio(&self) -> Option<&Stream> {
        self.of(StreamKind::Audio).next()
    }
    pub fn need_video(&self) -> Result<&Stream> {
        self.video().ok_or_else(|| Error::new(ErrorCode::InvalidInput, "this file has no video"))
    }
    pub fn need_audio(&self) -> Result<&Stream> {
        self.audio().ok_or_else(|| Error::new(ErrorCode::NothingToDo, "this file has no audio"))
    }
}

pub fn parse(json: &[u8], size: u64) -> Result<MediaInfo> {
    let v: Value = serde_json::from_slice(json).map_err(|e| Error::internal(format!("ffprobe: {e}")))?;
    let f = &v["format"];
    let streams: Vec<Stream> = v["streams"].as_array().into_iter().flatten().filter_map(stream).collect();
    if streams.is_empty() {
        return Err(Error::corrupt("no audio or video found in this file"));
    }
    let positive = |d: &f64| *d > 0.0;
    let longest = || streams.iter().filter_map(|s| s.duration).reduce(f64::max);
    Ok(MediaInfo {
        format: text(f, "format_name").unwrap_or_default(),
        format_name: text(f, "format_long_name").unwrap_or_default(),
        duration: number(f, "duration").filter(positive).or_else(longest),
        size,
        bitrate: number(f, "bit_rate").map(|b| b as u64),
        chapters: v["chapters"].as_array().map_or(0, Vec::len),
        tags: tags(f),
        streams,
    })
}

fn stream(s: &Value) -> Option<Stream> {
    let is = |flag: &str| s["disposition"][flag].as_i64() == Some(1);
    let kind = match s["codec_type"].as_str()? {
        "video" if is("attached_pic") || is("timed_thumbnails") => StreamKind::Cover,
        "video" => StreamKind::Video,
        "audio" => StreamKind::Audio,
        "subtitle" => StreamKind::Subtitle,
        "attachment" => StreamKind::Attachment,
        _ => StreamKind::Other,
    };
    let tags = tags(s);
    let side = |name: &str| {
        let list = s["side_data_list"].as_array();
        list.into_iter().flatten().find(|d| d["side_data_type"].as_str().is_some_and(|t| t.contains(name)))
    };
    // FFmpeg counts the display matrix counterclockwise.
    let turn = side("Display Matrix").and_then(|d| number(d, "rotation")).unwrap_or(0.0);
    let rotation = ((-turn / 90.0).round() as i64).rem_euclid(4) as u32 * 90;
    let hdr = match s["color_transfer"].as_str() {
        Some("smpte2084") => Some(Hdr::Pq),
        Some("arib-std-b67") => Some(Hdr::Hlg),
        _ => None,
    };
    let int = |key: &str| number(s, key).unwrap_or(0.0).max(0.0) as u32;
    let pix_fmt = text(s, "pix_fmt");
    let depth = [text(s, "bits_per_raw_sample"), text(s, "bits_per_sample")]
        .into_iter()
        .flatten()
        .find_map(|b| b.parse().ok().filter(|b| *b > 0));
    let depth = depth.or_else(|| pix_fmt.as_deref().map(pixel_depth)).unwrap_or(0);
    let known = |t: &String| t != "und" && t != "unknown";
    Some(Stream {
        index: s["index"].as_u64()? as usize,
        kind,
        codec: text(s, "codec_name").unwrap_or_else(|| "unknown".into()),
        profile: text(s, "profile").filter(known),
        width: int("width"),
        height: int("height"),
        rotation,
        sar: ratio(s, "sample_aspect_ratio", ':').unwrap_or((1, 1)),
        fps: fps(s),
        bit_depth: depth,
        pix_fmt,
        color_space: text(s, "color_space").filter(known),
        hdr,
        dolby_vision: side("DOVI").is_some(),
        interlaced: matches!(s["field_order"].as_str(), Some("tt" | "bb" | "tb" | "bt")),
        channels: int("channels"),
        channel_layout: text(s, "channel_layout").filter(known),
        sample_rate: int("sample_rate"),
        bitrate: number(s, "bit_rate").or_else(|| tags.get("BPS")?.parse().ok()).filter(|b| *b > 0.0).map(|b| b as u64),
        language: tags.get("language").cloned().filter(known),
        title: tags.get("title").cloned(),
        start: number(s, "start_time").unwrap_or(0.0),
        duration: number(s, "duration").filter(|d| *d > 0.0),
        setup_hash: text(s, "extradata_hash"),
        tags,
    })
}

/// ffprobe writes some numbers as numbers and others as strings.
fn number(v: &Value, key: &str) -> Option<f64> {
    match &v[key] {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|s| !s.is_empty() && *s != "N/A").map(Into::into)
}

fn ratio(v: &Value, key: &str, sep: char) -> Option<(u32, u32)> {
    let (a, b) = v[key].as_str()?.split_once(sep)?;
    let pair = (a.parse().ok()?, b.parse().ok()?);
    (pair.0 > 0 && pair.1 > 0).then_some(pair)
}

fn fps(s: &Value) -> Option<f64> {
    let rate = |key| ratio(s, key, '/').map(|(a, b)| f64::from(a) / f64::from(b));
    // Containers without a real rate report their clock (90000 or 1000 per second) as `r_frame_rate`.
    let plausible = |r: &f64| (0.01..=480.0).contains(r);
    rate("avg_frame_rate").filter(plausible).or_else(|| rate("r_frame_rate").filter(plausible))
}

/// `yuv420p10le` → 10.
fn pixel_depth(fmt: &str) -> u32 {
    let fmt = fmt.trim_end_matches("le").trim_end_matches("be");
    match fmt {
        "p010" => 10,
        "p012" => 12,
        "p016" => 16,
        _ => fmt.rsplit_once('p').and_then(|(_, d)| d.parse().ok()).filter(|d| (9..=16).contains(d)).unwrap_or(8),
    }
}

fn tags(v: &Value) -> BTreeMap<String, String> {
    let map = v["tags"].as_object();
    // Case varies by container: `TITLE` in Matroska, `title` in MP4.
    let key = |k: &String| if k == "BPS" { k.clone() } else { k.to_lowercase() };
    map.into_iter().flatten().filter_map(|(k, v)| Some((key(k), v.as_str()?.to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(stream: Value) -> Stream {
        let v = json!({"streams": [stream], "format": {"duration": "2.5"}});
        parse(v.to_string().as_bytes(), 1).unwrap().streams.remove(0)
    }

    #[test]
    fn phone_video_in_portrait() {
        let s = one(json!({
            "index": 0, "codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080, "pix_fmt": "yuv420p10le",
            "avg_frame_rate": "30000/1001", "color_transfer": "arib-std-b67",
            "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}],
        }));
        assert_eq!((s.rotation, s.display_size(), s.bit_depth, s.hdr), (90, (1080, 1920), 10, Some(Hdr::Hlg)));
        assert!((s.fps.unwrap() - 29.97).abs() < 0.01);
    }

    #[test]
    fn survives_nonsense() {
        let s = one(json!({
            "index": 0, "codec_type": "video", "width": -5, "height": "abc", "sample_aspect_ratio": "0:1",
            "avg_frame_rate": "0/0", "r_frame_rate": "90000/1", "pix_fmt": "p",
        }));
        assert_eq!((s.width, s.height, s.sar, s.fps, s.codec.as_str()), (0, 0, (1, 1), None, "unknown"));
        assert!(parse(b"not json", 0).is_err());
        assert_eq!(parse(b"{}", 0).unwrap_err().code, ErrorCode::Corrupt);
    }

    #[test]
    fn covers_are_not_video() {
        let s = one(json!({"index": 1, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}}));
        assert_eq!(s.kind, StreamKind::Cover);
    }
}
