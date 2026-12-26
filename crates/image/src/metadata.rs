//! Reading and removing what an image says about whoever took it.

use crate::anim::{GifBlock, gif_blocks, is_animated, png_chunks, riff_chunks};
use crate::decode::Source;
use crate::exifdata;
use crate::format::Format;
use crate::info;
use crate::save::{Save, edit, write};
use exif::{Exif, In, Tag, Value};
use img_parts::{Bytes, ImageEXIF, ImageICC};
use serde::Serialize;
use std::path::Path;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use {Category::Image as C, FileKind::Image as I};
    r.each(
        ToolSpec::each("image.strip", C, &[I], Produces::Same)
            .suffix("-clean")
            .cost(Cost::Io)
            .params(vec![Param::bool("keep_profile", true).advanced()]),
        strip,
    );
    r.each(ToolSpec::each("image.metadata", C, &[I], Produces::Report).cost(Cost::Io), report);
}

#[derive(Default)]
struct Removed {
    count: usize,
    gps: bool,
}

impl Removed {
    fn exif(&mut self, raw: &[u8]) {
        match exifdata::parse(raw) {
            Some(e) => {
                // An orientation tag alone is kept, so it does not count as something removed.
                self.count += e.fields().filter(|f| f.tag != Tag::Orientation).count();
                self.gps |= e.get_field(Tag::GPSLatitude, In::PRIMARY).is_some();
            }
            None => self.count += 1,
        }
    }
}

fn strip(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let keep_icc = p.bool("keep_profile");
    let src = Source::read(input)?;
    // The parts are copied blindly below, so make sure there is an image to begin with.
    info::probe_source(&src)?;
    let mut removed = Removed::default();
    let bytes = match src.format {
        Format::Jpeg => strip_jpeg(&src.bytes, keep_icc, &mut removed)?,
        Format::Png => strip_png(&src.bytes, keep_icc, &mut removed)?,
        Format::WebP => strip_webp(&src.bytes, keep_icc, &mut removed)?,
        Format::Gif => strip_gif(&src.bytes, &mut removed)?,
        // Nothing but pixels in these two.
        Format::Ico | Format::Qoi => src.bytes.clone(),
        Format::Tiff if is_animated(&src) => {
            return Err(Error::unsupported("this TIFF has several pages, and only the first would survive"));
        }
        _ => {
            let found = read_exif(&src);
            let format = if src.format == Format::Pnm { Some(Format::Pnm) } else { None };
            drop(src);
            let out = edit(ctx, input, &Save { format, keep_metadata: false, ..Default::default() }, Ok)?;
            if let Some(e) = &found {
                removed.exif(e.buf());
            }
            // `edit` may already have something more important to say, like a change of format.
            return Ok(if out.note.is_some() { out } else { out.with_note(removed_note(&removed)) });
        }
    };
    ctx.check()?;
    Ok(write(ctx, input, src.format, src.format, &bytes)?.with_note(removed_note(&removed)))
}

fn removed_note(r: &Removed) -> Note {
    match r {
        Removed { count: 0, .. } => Note::new("no_metadata"),
        Removed { count, gps: true } => Note::new("metadata_removed_gps").arg("count", count),
        Removed { count, .. } => Note::new("metadata_removed").arg("count", count),
    }
}

type Segment<'a> = (u8, &'a [u8]);

/// Header segments as (marker, content), and the offset where scan data starts.
fn jpeg_segments(b: &[u8]) -> Option<(Vec<Segment<'_>>, usize)> {
    let mut at = b.starts_with(&[0xff, 0xd8]).then_some(2)?;
    let mut out = vec![];
    loop {
        // Padding or junk between segments is legal enough to exist in the wild.
        at += b.get(at..)?.iter().position(|x| *x == 0xff)?;
        at += b.get(at..)?.iter().position(|x| *x != 0xff)?;
        let marker = b[at];
        at += 1;
        if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd8) {
            continue;
        }
        let len = usize::from(u16::from_be_bytes(*b.get(at..)?.first_chunk::<2>()?));
        out.push((marker, b.get(at + 2..at + len)?));
        at += len;
        if marker == 0xda {
            return Some((out, at));
        }
    }
}

/// Copies segment by segment, so not a single pixel changes.
fn strip_jpeg(bytes: &[u8], keep_icc: bool, removed: &mut Removed) -> Result<Vec<u8>> {
    let (segments, scan) = jpeg_segments(bytes).ok_or_else(|| Error::corrupt("the JPEG headers are damaged"))?;
    let exif = segments.iter().find_map(|(m, d)| d.strip_prefix(b"Exif\0\0".as_slice()).filter(|_| *m == 0xe1));
    let upright = exif.map_or(1, exifdata::orientation);
    let mut out = vec![0xff, 0xd8];
    let mut put = |marker: u8, data: &[u8]| {
        out.extend_from_slice(&[0xff, marker]);
        out.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(data);
    };
    let mut pending = (upright != 1).then(|| [b"Exif\0\0".as_slice(), &exifdata::only_orientation(upright)].concat());
    for (marker, data) in segments {
        let keep = match marker {
            0xe0 => data.starts_with(b"JFIF\0"),
            0xe1 if data.starts_with(b"Exif\0\0") => {
                removed.exif(data);
                false
            }
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => keep_icc,
            // Says how the color channels are stored; without it some files change color.
            0xee => data.starts_with(b"Adobe"),
            0xe1..=0xef | 0xfe => {
                removed.count += 1;
                false
            }
            _ => true,
        };
        if !keep {
            continue;
        }
        // JFIF, when present, has to stay first.
        if marker != 0xe0
            && let Some(e) = pending.take()
        {
            put(0xe1, &e);
        }
        put(marker, data);
    }
    let rest = &bytes[scan..];
    let end = jpeg_end(rest);
    out.extend_from_slice(&rest[..end]);
    // Phones append whole videos and extra pictures after the image.
    if rest.len() > end + 16 {
        removed.count += 1;
    }
    Ok(out)
}

/// Length of the scan data up to and including the end-of-image marker.
fn jpeg_end(d: &[u8]) -> usize {
    let mut i = 0;
    while i + 1 < d.len() {
        i += match (d[i], d[i + 1]) {
            (0xff, 0xd9) => return i + 2,
            (0xff, 0xff) => 1,
            (0xff, 0x00 | 0x01 | 0xd0..=0xd8) => 2,
            // Headers between progressive scans; their content may contain anything.
            (0xff, _) => 2 + d.get(i + 2..i + 4).map_or(0, |l| usize::from(u16::from_be_bytes([l[0], l[1]]))),
            _ => 1,
        };
    }
    d.len()
}

fn strip_png(bytes: &[u8], keep_icc: bool, removed: &mut Removed) -> Result<Vec<u8>> {
    const KEEP: &[&[u8; 4]] = &[
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"bKGD",
        b"pHYs", b"acTL", b"fcTL", b"fdAT",
    ];
    let mut png = img_parts::png::Png::from_bytes(Bytes::copy_from_slice(bytes)).map_err(Error::corrupt)?;
    let upright = png.exif().map_or(1, |e| exifdata::orientation(&e));
    png.chunks_mut().retain(|c| {
        let kind = c.kind();
        if KEEP.contains(&&kind) {
            return true;
        }
        match &kind {
            b"iCCP" => return keep_icc,
            b"eXIf" => removed.exif(c.contents()),
            _ => removed.count += 1,
        }
        false
    });
    if upright != 1 {
        png.set_exif(Some(exifdata::only_orientation(upright).into()));
    }
    Ok(png.encoder().bytes().to_vec())
}

fn strip_webp(bytes: &[u8], keep_icc: bool, removed: &mut Removed) -> Result<Vec<u8>> {
    let mut webp = img_parts::webp::WebP::from_bytes(Bytes::copy_from_slice(bytes)).map_err(Error::corrupt)?;
    let upright = webp.exif().map_or(1, |e| exifdata::orientation(&e));
    webp.chunks_mut().retain(|c| match &c.id() {
        b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP" => true,
        b"EXIF" => {
            removed.exif(c.content().data().map_or(&[], |d| &d[..]));
            false
        }
        _ => {
            removed.count += 1;
            false
        }
    });
    if !keep_icc {
        webp.set_icc_profile(None);
    }
    // Also refreshes the header flags that announce EXIF and XMP.
    webp.set_exif((upright != 1).then(|| exifdata::only_orientation(upright).into()));
    Ok(webp.encoder().bytes().to_vec())
}

fn strip_gif(bytes: &[u8], removed: &mut Removed) -> Result<Vec<u8>> {
    let blocks = gif_blocks(bytes);
    if !blocks.iter().any(|b| b.kind == GifBlock::Image) {
        return Err(Error::corrupt("the GIF has no image"));
    }
    let mut out = Vec::with_capacity(bytes.len());
    for b in &blocks {
        match b.kind {
            GifBlock::Extra => removed.count += 1,
            GifBlock::End => {}
            _ => out.extend_from_slice(&bytes[b.start..b.end]),
        }
    }
    out.push(0x3b);
    Ok(out)
}

fn read_exif(src: &Source) -> Option<Exif> {
    exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut std::io::Cursor::new(&src.bytes[..]))
        .or_else(|e| e.distill_partial_result(|_| ()))
        .ok()
}

#[derive(Serialize)]
struct Report {
    groups: Vec<Group>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gps: Option<Gps>,
    /// `image.metadata.r.warn_<code>`
    warnings: Vec<&'static str>,
}

#[derive(Serialize)]
struct Group {
    key: &'static str,
    rows: Vec<Row>,
}

/// `label` is a key of `image.metadata.r.*` or, in the `other` group, a standard tag name.
#[derive(Serialize)]
struct Row {
    label: String,
    value: String,
}

#[derive(Serialize, Clone, Copy)]
struct Gps {
    lat: f64,
    lon: f64,
}

const MAX_TEXT: usize = 4000;
const MAX_ROWS: usize = 300;

fn row(label: &str, value: impl Into<String>) -> Row {
    let value: String = value.into();
    let value = if value.chars().count() > MAX_TEXT { value.chars().take(MAX_TEXT).chain(['…']).collect() } else { value };
    Row { label: label.into(), value }
}

fn report(_: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let src = Source::read(input)?;
    let about = info::probe_source(&src)?;
    let mut warnings = vec![];

    let mut file = vec![
        row("format", src.format.label()),
        row("dimensions", format!("{} × {}", about.width, about.height)),
        row("megapixels", format!("{:.1}", f64::from(about.width) * f64::from(about.height) / 1e6)),
        row("file_size", human_size(src.bytes.len() as u64)),
    ];
    file.extend(info::color_depth(&src).map(|d| row("color_depth", d)));
    file.extend(info::profile_name(&src).map(|n| row("color_profile", n)));
    if about.animated {
        file.push(row("frames", crate::anim::frame_count(&src).to_string()));
    }

    let exif = read_exif(&src);
    let (mut camera, mut exposure, mut other, mut gps) = (vec![], vec![], vec![], None);
    if let Some(e) = &exif {
        gps = location(e);
        (camera, exposure, other) = exif_rows(e);
        let has = |tags: &[Tag]| tags.iter().any(|t| e.get_field(*t, In::PRIMARY).is_some_and(|f| !text_of(f, e).is_empty()));
        if gps.is_some() {
            warnings.push("location");
        }
        if has(&[Tag::BodySerialNumber, Tag::LensSerialNumber, Tag::ImageUniqueID]) {
            warnings.push("serial");
        }
        if has(&[Tag::Artist, Tag::CameraOwnerName, Tag::Copyright]) {
            warnings.push("author");
        }
        if e.fields().any(|f| f.ifd_num == In::THUMBNAIL && f.tag == Tag::JPEGInterchangeFormat) {
            warnings.push("thumbnail");
        }
    }
    let texts = embedded_text(&src);
    if texts.iter().any(|r| matches!(r.label.as_str(), "parameters" | "prompt" | "workflow")) {
        warnings.push("ai_prompt");
    } else if !texts.is_empty() {
        warnings.push("text");
    }
    other.extend(texts);
    other.truncate(MAX_ROWS);

    let groups = [("file", file), ("camera", camera), ("exposure", exposure), ("other", other)]
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(key, rows)| Group { key, rows })
        .collect();
    Outcome::report(Report { groups, gps, warnings })
}

fn human_size(bytes: u64) -> String {
    match bytes as f64 {
        b if b >= 1e6 => format!("{:.2} MB", b / 1e6),
        b if b >= 1e3 => format!("{:.1} KB", b / 1e3),
        b => format!("{b} B"),
    }
}

fn exif_rows(e: &Exif) -> (Vec<Row>, Vec<Row>, Vec<Row>) {
    const CAMERA: &[(Tag, &str)] = &[
        (Tag::Make, "make"),
        (Tag::Model, "model"),
        (Tag::LensModel, "lens"),
        (Tag::Software, "software"),
        (Tag::DateTimeOriginal, "taken"),
    ];
    const EXPOSURE: &[(Tag, &str)] = &[
        (Tag::ExposureTime, "exposure_time"),
        (Tag::FNumber, "aperture"),
        (Tag::PhotographicSensitivity, "iso"),
        (Tag::FocalLength, "focal_length"),
        (Tag::FocalLengthIn35mmFilm, "focal_length_35mm"),
        (Tag::ExposureBiasValue, "exposure_bias"),
    ];
    const HIDDEN: &[Tag] = &[
        Tag::MakerNote,
        Tag::ExifIFDPointer,
        Tag::GPSInfoIFDPointer,
        Tag::InteropIFDPointer,
        Tag::StripOffsets,
        Tag::StripByteCounts,
        Tag::TileOffsets,
        Tag::TileByteCounts,
    ];
    let pick = |list: &[(Tag, &str)]| -> Vec<Row> {
        list.iter()
            .filter_map(|(tag, label)| {
                let v = text_of(e.get_field(*tag, In::PRIMARY)?, e);
                (!v.is_empty()).then(|| row(label, v))
            })
            .collect()
    };
    let known = |t: Tag| CAMERA.iter().chain(EXPOSURE).any(|(k, _)| *k == t);
    let mut exposure = pick(EXPOSURE);
    if let Some(flash) = e.get_field(Tag::Flash, In::PRIMARY).and_then(|f| f.value.get_uint(0)) {
        exposure.push(row("flash", if flash & 1 == 1 { "✓" } else { "✗" }));
    }
    let other = e
        .fields()
        .filter(|f| f.ifd_num == In::PRIMARY && !known(f.tag) && !HIDDEN.contains(&f.tag) && f.tag != Tag::Flash)
        .filter(|f| f.tag.description().is_some())
        .filter_map(|f| {
            let v = text_of(f, e);
            (!v.is_empty()).then(|| row(&f.tag.to_string(), v))
        })
        .take(MAX_ROWS)
        .collect();
    (pick(CAMERA), exposure, other)
}

fn text_of(f: &exif::Field, e: &Exif) -> String {
    let text = match &f.value {
        Value::Ascii(parts) => parts.iter().map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join(", "),
        Value::Undefined(raw, _) if f.tag == Tag::UserComment => user_comment(raw, e.little_endian()),
        Value::Undefined(raw, _) if raw.len() > 64 => return String::new(),
        // Rational tags with a zero denominator mean "unknown".
        Value::Rational(v) if v.iter().any(|r| r.denom == 0) => return String::new(),
        _ => f.display_value().with_unit(e).to_string(),
    };
    text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).into()
}

fn user_comment(raw: &[u8], little: bool) -> String {
    let (head, body) = raw.split_at(raw.len().min(8));
    if head.starts_with(b"UNICODE") {
        let unit = |c: &[u8; 2]| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) };
        return String::from_utf16_lossy(&body.as_chunks::<2>().0.iter().map(unit).collect::<Vec<_>>());
    }
    String::from_utf8_lossy(body).into_owned()
}

fn location(e: &Exif) -> Option<Gps> {
    let read = |value: Tag, side: Tag, negative: u8, max: f64| -> Option<f64> {
        let Value::Rational(v) = &e.get_field(value, In::PRIMARY)?.value else { return None };
        let part = |i: usize| v.get(i).map_or(Some(0.0), |r| (r.denom != 0).then(|| r.to_f64()));
        let deg = part(0)? + part(1)? / 60.0 + part(2)? / 3600.0;
        let sign = match &e.get_field(side, In::PRIMARY)?.value {
            Value::Ascii(s) if s.first()?.first()?.eq_ignore_ascii_case(&negative) => -1.0,
            _ => 1.0,
        };
        (deg.is_finite() && deg <= max).then_some(sign * (deg * 1e6).round() / 1e6)
    };
    let lat = read(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S', 90.0)?;
    let lon = read(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W', 180.0)?;
    // Cameras without a fix write zeros; nobody takes pictures at that spot in the Atlantic.
    (lat != 0.0 || lon != 0.0).then_some(Gps { lat, lon })
}

/// Text stored outside EXIF: PNG text chunks (where image generators keep their prompts), JPEG and GIF
/// comments, XMP.
fn embedded_text(src: &Source) -> Vec<Row> {
    let lossy = |b: &[u8]| String::from_utf8_lossy(b).trim_matches(['\0', ' ', '\n', '\r']).to_string();
    let mut out = vec![];
    match src.format {
        Format::Png => {
            for (id, data) in png_chunks(&src.bytes) {
                let Some(split) = data.iter().position(|b| *b == 0) else { continue };
                let (key, rest) = (lossy(&data[..split]), &data[split + 1..]);
                let value = match id {
                    b"tEXt" => rest.iter().map(|b| char::from(*b)).collect(),
                    b"zTXt" => rest.get(1..).map(inflate).unwrap_or_default(),
                    b"iTXt" => itxt(rest),
                    _ => continue,
                };
                out.push(row(&key, value));
            }
        }
        Format::Jpeg => {
            for (marker, data) in jpeg_segments(&src.bytes).map(|s| s.0).unwrap_or_default() {
                match (marker, data.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0".as_slice())) {
                    (0xfe, _) => out.push(row("Comment", lossy(data))),
                    (0xe1, Some(xmp)) => out.push(row("XMP", lossy(xmp))),
                    _ => {}
                }
            }
        }
        Format::WebP => {
            out.extend(riff_chunks(&src.bytes).filter(|(id, _)| *id == b"XMP ").map(|(_, d)| row("XMP", lossy(d))));
        }
        Format::Gif => {
            for b in gif_blocks(&src.bytes) {
                let d = &src.bytes[b.start..b.end];
                if b.kind == GifBlock::Extra && d.get(1) == Some(&0xfe) {
                    let mut text = vec![];
                    let mut rest = &d[2..];
                    while let Some((n, tail)) = rest.split_first().filter(|(n, _)| **n > 0) {
                        text.extend_from_slice(tail.get(..usize::from(*n)).unwrap_or(tail));
                        rest = tail.get(usize::from(*n)..).unwrap_or_default();
                    }
                    out.push(row("Comment", lossy(&text)));
                }
            }
        }
        _ => {}
    }
    out.retain(|r| !r.value.is_empty());
    out
}

fn itxt(rest: &[u8]) -> String {
    let Some((&[packed, _method], tail)) = rest.split_first_chunk::<2>() else { return String::new() };
    // Language tag and translated keyword, both NUL-terminated, come before the text.
    let mut parts = tail.splitn(3, |b| *b == 0).skip(2);
    match parts.next() {
        Some(body) if packed == 1 => inflate(body),
        Some(body) => String::from_utf8_lossy(body).into_owned(),
        None => String::new(),
    }
}

fn inflate(data: &[u8]) -> String {
    use std::io::Read;
    let mut out = vec![];
    // The report shows a few thousand characters, so a decompression bomb gets no further than that.
    let _ = flate2::read::ZlibDecoder::new(data).take(MAX_TEXT as u64 * 4 + 1).read_to_end(&mut out);
    String::from_utf8_lossy(&out).into_owned()
}
