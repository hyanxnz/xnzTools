//! A readable report about a media file. Labels are translated; values are universal.

use crate::ffmpeg::Ff;
use crate::probe::{Hdr, MediaInfo, Stream, StreamKind};
use serde_json::{Value, json};
use std::path::Path;
use xnz_core::{Category, Component, Cost, Ctx, FileKind, Outcome, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("media.info", Category::Video, &[FileKind::Video, FileKind::Audio], Produces::Report)
            .requires(Component::Ffmpeg)
            .cost(Cost::Io),
        info,
    );
}

fn info(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let info = Ff::new(ctx)?.probe(input)?;
    Outcome::report(report(&info))
}

/// Every label [`report`] can produce, for the translation test.
pub const LABELS: &[&str] = &[
    "container",
    "video",
    "audio",
    "subtitle",
    "cover",
    "tags",
    "format",
    "duration",
    "size",
    "bitrate",
    "chapters",
    "codec",
    "resolution",
    "fps",
    "rotation",
    "scan",
    "pixel_format",
    "range",
    "channels",
    "sample_rate",
    "bit_depth",
    "language",
    "title",
    "artist",
    "album",
    "album_artist",
    "date",
    "genre",
    "track",
    "comment",
    "encoder",
    "creation_time",
];
const TAGS: &[&str] =
    &["title", "artist", "album", "album_artist", "date", "genre", "track", "comment", "encoder", "creation_time"];

#[derive(Default)]
struct Rows(Vec<Value>);

impl Rows {
    fn add(&mut self, label: &str, value: Option<impl ToString>) {
        if let Some(v) = value {
            self.0.push(json!({"label": label, "value": v.to_string()}));
        }
    }
    fn group(self, key: &str) -> Value {
        json!({"key": key, "rows": self.0})
    }
}

pub fn report(info: &MediaInfo) -> Value {
    let mut groups = vec![];
    let mut rows = Rows::default();
    rows.add("format", Some(if info.format_name.is_empty() { &info.format } else { &info.format_name }));
    rows.add("duration", info.duration.map(timestamp));
    rows.add("size", Some(bytes(info.size)));
    rows.add("bitrate", info.bitrate.map(bitrate));
    rows.add("chapters", Some(info.chapters).filter(|c| *c > 0));
    groups.push(rows.group("container"));

    for s in &info.streams {
        let (key, mut rows) = match s.kind {
            StreamKind::Video => ("video", video_rows(s)),
            StreamKind::Audio => ("audio", audio_rows(s)),
            StreamKind::Subtitle => ("subtitle", Rows::default()),
            StreamKind::Cover => ("cover", Rows::default()),
            StreamKind::Attachment | StreamKind::Other => continue,
        };
        if matches!(s.kind, StreamKind::Subtitle | StreamKind::Cover) {
            rows.add("codec", Some(&s.codec));
        }
        if s.kind == StreamKind::Cover {
            rows.add("resolution", Some(format!("{} × {}", s.width, s.height)));
        } else {
            rows.add("language", s.language.as_ref());
            rows.add("title", s.title.as_ref());
        }
        groups.push(rows.group(key));
    }

    // Ogg files keep their tags in the audio stream.
    let tag = |k: &str| info.tags.get(k).or_else(|| info.audio()?.tags.get(k)).filter(|v| !v.trim().is_empty());
    let mut rows = Rows::default();
    for k in TAGS {
        rows.add(k, tag(k).map(|v| v.chars().take(500).collect::<String>()));
    }
    if !rows.0.is_empty() {
        groups.push(rows.group("tags"));
    }
    json!({ "groups": groups })
}

fn codec(s: &Stream) -> String {
    match &s.profile {
        Some(p) => format!("{} ({p})", s.codec),
        None => s.codec.clone(),
    }
}

fn video_rows(s: &Stream) -> Rows {
    let mut rows = Rows::default();
    let (w, h) = s.display_size();
    rows.add("codec", Some(codec(s)));
    rows.add("resolution", Some(format!("{w} × {h}")));
    rows.add("fps", s.fps.map(|f| trim_zeros(format!("{f:.3}"))));
    rows.add("bitrate", s.bitrate.map(bitrate));
    rows.add("rotation", (s.rotation != 0).then(|| format!("{}°", s.rotation)));
    rows.add("scan", s.interlaced.then_some("interlaced"));
    rows.add("pixel_format", s.pix_fmt.as_ref().map(|f| format!("{f}, {} bit", s.bit_depth)));
    rows.add(
        "range",
        Some(match (s.dolby_vision, s.hdr) {
            (true, _) => "HDR (Dolby Vision)",
            (_, Some(Hdr::Pq)) => "HDR10 (PQ)",
            (_, Some(Hdr::Hlg)) => "HDR (HLG)",
            _ => "SDR",
        }),
    );
    rows
}

fn audio_rows(s: &Stream) -> Rows {
    let mut rows = Rows::default();
    rows.add("codec", Some(codec(s)));
    rows.add(
        "channels",
        Some(match &s.channel_layout {
            Some(l) => format!("{} ({l})", s.channels),
            None => s.channels.to_string(),
        }),
    );
    rows.add("sample_rate", Some(format!("{} Hz", s.sample_rate)));
    rows.add("bit_depth", (s.bit_depth > 0).then(|| format!("{} bit", s.bit_depth)));
    rows.add("bitrate", s.bitrate.map(bitrate));
    rows
}

fn trim_zeros(s: String) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

fn timestamp(secs: f64) -> String {
    let ms = (secs * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn bitrate(bps: u64) -> String {
    if bps >= 1_000_000 { format!("{:.2} Mbps", bps as f64 / 1e6) } else { format!("{} kbps", (bps + 500) / 1000) }
}

fn bytes(n: u64) -> String {
    let (unit, div) = match n {
        0..1_000 => return format!("{n} B"),
        1_000..1_000_000 => ("KB", 1e3),
        1_000_000..1_000_000_000 => ("MB", 1e6),
        _ => ("GB", 1e9),
    };
    format!("{} {unit}", trim_zeros(format!("{:.2}", n as f64 / div)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_values() {
        assert_eq!(timestamp(3723.5), "01:02:03.500");
        assert_eq!((bitrate(8_123_000), bitrate(127_600)), ("8.12 Mbps".into(), "128 kbps".into()));
        assert_eq!((bytes(999), bytes(1_500_000), bytes(2_000_000_000)), ("999 B".into(), "1.5 MB".into(), "2 GB".into()));
        assert_eq!((trim_zeros("30.000".into()), trim_zeros("29.970".into())), ("30".into(), "29.97".into()));
    }
}
