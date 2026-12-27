//! Finds QR codes and barcodes in pictures.

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use rxing::common::{GlobalHistogramBinarizer, HybridBinarizer};
use rxing::multi::qrcode::QRCodeMultiReader;
use rxing::multi::{GenericMultipleBarcodeReader, MultipleBarcodeReader};
use rxing::{BinaryBitmap, DecodeHints, Luma8LuminanceSource, MultiUseMultiFormatReader, RXingResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use xnz_core::{CallCtx, Category, Error, ErrorCode, FileKind, Registry, Result, ToolSpec};

const MAX_SIDE: u32 = 30_000;
const MAX_ALLOC: u64 = 1 << 30;
/// Larger pictures are reduced to this first; that is plenty for a code one can point a phone at.
const WORKING_PIXELS: u64 = 4_000_000;
/// White border added around the picture, for codes that were cropped too tight.
const BORDER: u32 = 24;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("general.scan", Category::General).accepting(&[FileKind::Image]));
    r.call("text.scan", scan);
}

/// A code found in a picture.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Code {
    /// `qr_code`, `ean_13`, `code_128`, `data_matrix`, ...
    pub format: String,
    pub text: String,
    /// Corners or ends in pixels of the picture, in the order the reader found them.
    pub points: Vec<[f32; 2]>,
}

/// Looks for codes in a grayscale picture, one byte per pixel, row by row.
/// Tries it as given, then with colors swapped, turned, reduced and enlarged, and stops when something is found.
/// Returns nothing when `luma` is shorter than `width * height`.
pub fn scan_luma(width: u32, height: u32, luma: &[u8]) -> Vec<Code> {
    search(width, height, luma, &|| false)
}

fn search(width: u32, height: u32, luma: &[u8], stop: &dyn Fn() -> bool) -> Vec<Code> {
    let size = width as usize * height as usize;
    let Some(luma) = luma.get(..size).filter(|_| size > 0 && width.max(height) <= MAX_SIDE) else { return vec![] };
    let Some(img) = image::GrayImage::from_raw(width, height, luma.to_vec()) else { return vec![] };
    let pixels = u64::from(width) * u64::from(height);
    let resized = |factor: f64| {
        let side = |n: u32| ((f64::from(n) * factor) as u32).max(1);
        image::imageops::resize(&img, side(width), side(height), image::imageops::FilterType::Triangle)
    };
    let to_pixels = |n: u64| (n as f64 / pixels as f64).sqrt();
    let mut attempts = vec![];
    if pixels > WORKING_PIXELS {
        attempts.extend([to_pixels(WORKING_PIXELS), to_pixels(300_000)]);
        if pixels <= WORKING_PIXELS * 6 {
            attempts.push(1.0);
        }
    } else {
        attempts.push(1.0);
        if pixels > 500_000 {
            attempts.push(to_pixels(300_000));
        } else if pixels < 400_000 {
            attempts.push(2.0);
        }
    }
    for scale in attempts {
        let mut view = if scale == 1.0 { img.clone() } else { resized(scale) };
        let factor = view.width() as f32 / width as f32;
        // Full size is only for a tiny code in a huge picture; the other tries already covered the rest.
        let quick = scale == 1.0 && pixels > WORKING_PIXELS;
        for inverted in [false, true] {
            if stop() || inverted && quick {
                break;
            }
            if inverted {
                image::imageops::invert(&mut view);
            }
            let found = read_all(&view, factor, quick);
            if !found.is_empty() {
                return found;
            }
        }
    }
    vec![]
}

fn read_all(view: &image::GrayImage, factor: f32, quick: bool) -> Vec<Code> {
    let (w, h) = (view.width() + 2 * BORDER, view.height() + 2 * BORDER);
    let mut framed = image::GrayImage::from_pixel(w, h, image::Luma([255]));
    image::imageops::replace(&mut framed, view, i64::from(BORDER), i64::from(BORDER));
    let hints = DecodeHints { TryHarder: Some(true), ..Default::default() };
    let mut out: Vec<Code> = vec![];
    for is_turned in [false, true] {
        if is_turned {
            if quick {
                break;
            }
            framed = image::imageops::rotate90(&framed);
        }
        let picture = &framed;
        let mut add = |results: Vec<RXingResult>| {
            for r in results {
                let place = |p: &rxing::Point| {
                    // Undoes the turn: a point (x, y) came from (y, height - 1 - x).
                    let (x, y) = if is_turned { (p.y, h as f32 - 1.0 - p.x) } else { (p.x, p.y) };
                    let inside = |v: f32, max: u32| ((v - BORDER as f32) / factor).clamp(0.0, max as f32 / factor);
                    [inside(x, view.width()), inside(y, view.height())]
                };
                let code = Code {
                    format: format!("{:?}", r.getBarcodeFormat()).to_lowercase(),
                    text: r.getText().to_owned(),
                    points: r.getPoints().iter().map(place).collect(),
                };
                if !out.iter().any(|o| same_code(o, &code)) {
                    out.push(code);
                }
            }
        };
        let source = || Luma8LuminanceSource::new(picture.as_raw().clone(), picture.width(), picture.height()).ok();
        // Damaged codes can trip the decoders; that only means there is nothing readable.
        let guarded = |f: &mut dyn FnMut() -> Option<Vec<RXingResult>>| {
            catch_unwind(AssertUnwindSafe(f)).ok().flatten().unwrap_or_default()
        };
        add(guarded(&mut || {
            let mut map = BinaryBitmap::new(HybridBinarizer::new(source()?));
            QRCodeMultiReader::new().decode_multiple_with_hints(&mut map, &hints).ok()
        }));
        add(guarded(&mut || {
            let mut map = BinaryBitmap::new(HybridBinarizer::new(source()?));
            GenericMultipleBarcodeReader::new(MultiUseMultiFormatReader::default())
                .decode_multiple_with_hints(&mut map, &hints)
                .ok()
        }));
        add(guarded(&mut || {
            let mut map = BinaryBitmap::new(GlobalHistogramBinarizer::new(source()?));
            GenericMultipleBarcodeReader::new(MultiUseMultiFormatReader::default())
                .decode_multiple_with_hints(&mut map, &hints)
                .ok()
        }));
    }
    out
}

/// The same content twice in one place is one code; in another place it is another sticker.
fn same_code(a: &Code, b: &Code) -> bool {
    let bounds = |c: &Code| {
        c.points.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
            [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
        })
    };
    let (x, y) = (bounds(a), bounds(b));
    let reach = (x[2] - x[0]).max(x[3] - x[1]).max(20.0) / 2.0;
    let apart = x[0] > y[2] + reach || y[0] > x[2] + reach || x[1] > y[3] + reach || y[1] > x[3] + reach;
    a.format == b.format && a.text == b.text && (a.points.is_empty() || b.points.is_empty() || !apart)
}

#[derive(Deserialize)]
struct Args {
    path: PathBuf,
}

#[derive(Serialize)]
struct Report {
    width: u32,
    height: u32,
    codes: Vec<Found>,
}

#[derive(Serialize)]
struct Found {
    #[serde(flatten)]
    code: Code,
    /// `url`, `wifi`, `vcard`, `pix`, `email`, `phone`, `sms`, `geo`, `event` or `text`.
    content: &'static str,
    /// The parts of a Wi-Fi or Pix code.
    details: BTreeMap<&'static str, String>,
}

fn scan(ctx: &CallCtx, args: serde_json::Value) -> Result<serde_json::Value> {
    let a: Args = serde_json::from_value(args)?;
    let img = open(&a.path)?;
    ctx.cancel.check()?;
    let (width, height) = (img.width(), img.height());
    let luma = on_white(&img);
    drop(img);
    let codes = search(width, height, luma.as_raw(), &|| ctx.cancel.is_cancelled());
    ctx.cancel.check()?;
    let codes = codes.into_iter().map(|code| {
        let (content, details) = understand(&code.text);
        Found { code, content, details }
    });
    Ok(serde_json::to_value(Report { width, height, codes: codes.collect() })?)
}

fn open(path: &std::path::Path) -> Result<DynamicImage> {
    let explain = |e: image::ImageError| match e {
        image::ImageError::Limits(_) => Error::new(ErrorCode::TooLarge, "the picture is too large"),
        image::ImageError::Unsupported(_) => Error::unsupported("this picture format cannot be read"),
        image::ImageError::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => e.into(),
        e => Error::corrupt(e.to_string()),
    };
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(MAX_SIDE), Some(MAX_SIDE), Some(MAX_ALLOC));
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(explain)?;
    // `from_decoder` asks for the memory before the decoder looks at its limits.
    limits.reserve(decoder.total_bytes()).map_err(explain)?;
    let orientation = decoder.orientation().map_err(explain)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(explain)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Black codes on a see-through background would otherwise vanish into black.
fn on_white(img: &DynamicImage) -> image::GrayImage {
    if !img.color().has_alpha() {
        return img.to_luma8();
    }
    let gray = img.to_luma_alpha8();
    image::GrayImage::from_fn(gray.width(), gray.height(), |x, y| {
        let [l, a] = gray.get_pixel(x, y).0.map(u32::from);
        image::Luma([((l * a + 255 * (255 - a)) / 255) as u8])
    })
}

fn understand(text: &str) -> (&'static str, BTreeMap<&'static str, String>) {
    let lower: String = text.trim_start().chars().take(20).collect::<String>().to_lowercase();
    if lower.starts_with("wifi:") {
        return ("wifi", wifi(text));
    }
    if lower.starts_with("000201") && text.to_lowercase().contains("br.gov.bcb.pix") {
        return ("pix", pix(text));
    }
    const PREFIXES: [(&str, &str); 12] = [
        ("http://", "url"),
        ("https://", "url"),
        ("www.", "url"),
        ("begin:vcard", "vcard"),
        ("mecard:", "vcard"),
        ("mailto:", "email"),
        ("matmsg:", "email"),
        ("tel:", "phone"),
        ("smsto:", "sms"),
        ("sms:", "sms"),
        ("geo:", "geo"),
        ("begin:vevent", "event"),
    ];
    let kind = PREFIXES.iter().find(|(p, _)| lower.starts_with(p)).map(|(_, k)| *k);
    let calendar = lower.starts_with("begin:vcalendar").then_some("event");
    (kind.or(calendar).unwrap_or("text"), BTreeMap::new())
}

/// `WIFI:T:WPA;S:name;P:secret;H:true;;`, where a backslash protects the next character.
fn wifi(text: &str) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    let mut fields = vec![String::new()];
    let mut it = text.get(5..).unwrap_or_default().chars();
    while let Some(c) = it.next() {
        match (c, fields.last_mut()) {
            (';', _) => fields.push(String::new()),
            ('\\', Some(f)) => f.extend(it.next()),
            (c, Some(f)) => f.push(c),
            _ => {}
        }
    }
    for f in fields {
        let Some((key, value)) = f.split_once(':') else { continue };
        let key = match key {
            "S" => "ssid",
            "T" => "security",
            "P" => "password",
            "H" => "hidden",
            _ => continue,
        };
        out.insert(key, value.to_owned());
    }
    out
}

fn pix(text: &str) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    for (id, value) in fields(text) {
        let key = match id {
            "54" => "amount",
            "59" => "name",
            "60" => "city",
            "26" => {
                for (id, value) in fields(value) {
                    let key = match id {
                        "01" => "key",
                        "02" => "description",
                        "25" => "url",
                        _ => continue,
                    };
                    out.insert(key, value.to_owned());
                }
                continue;
            }
            _ => continue,
        };
        out.insert(key, value.to_owned());
    }
    out
}

/// EMV fields: two digits of id, two of length, value. Stops at the first that makes no sense.
fn fields(mut s: &str) -> Vec<(&str, &str)> {
    let mut out = vec![];
    while let (Some(id), Some(len)) = (s.get(..2), s.get(2..4).and_then(|n| n.parse::<usize>().ok())) {
        // Lengths count characters, and some apps write accents.
        let end = s[4..].char_indices().nth(len).map_or(s.len(), |(i, _)| i + 4);
        out.push((id, &s[4..end]));
        s = &s[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{call, run, try_call};
    use base64::Engine;
    use image::{GrayImage, Luma, imageops};
    use serde_json::{Value, json};

    fn code(call_name: &str, mut args: Value, size: u32) -> GrayImage {
        args["format"] = json!("png");
        args["size"] = json!(size);
        let r = call(call_name, args);
        let png = base64::engine::general_purpose::STANDARD.decode(r["png_base64"].as_str().unwrap()).unwrap();
        image::load_from_memory(&png).unwrap().to_luma8()
    }

    fn qr(text: &str, size: u32) -> GrayImage {
        code("text.qr", json!({ "text": text }), size)
    }

    #[test]
    fn a_header_that_lies_is_refused_before_asking_for_memory() {
        let mut bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
        for side in [MAX_SIDE, MAX_SIDE] {
            bmp.extend(side.to_le_bytes());
        }
        bmp.extend(b"\x01\0\x20\0");
        bmp.resize(200, 0);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.bmp");
        std::fs::write(&file, bmp).unwrap();
        assert_eq!(open(&file).unwrap_err().code, ErrorCode::TooLarge);
    }

    fn texts(img: &GrayImage) -> Vec<String> {
        let mut t: Vec<String> = scan_luma(img.width(), img.height(), img.as_raw()).into_iter().map(|c| c.text).collect();
        t.sort();
        t
    }

    #[test]
    fn several_codes_in_one_picture() {
        let mut sheet = GrayImage::from_pixel(1200, 900, Luma([230]));
        for (i, t) in ["um", "dois", "três", "quatro"].iter().enumerate() {
            imageops::replace(&mut sheet, &qr(t, 300), 40 + (i as i64 % 2) * 600, 40 + (i as i64 / 2) * 430);
        }
        assert_eq!(texts(&sheet), ["dois", "quatro", "três", "um"]);
        let mut mixed = GrayImage::from_pixel(1000, 900, Luma([255]));
        imageops::replace(&mut mixed, &qr("código", 300), 20, 20);
        imageops::replace(
            &mut mixed,
            &code("text.barcode", json!({"text": "789100031550", "symbology": "ean13"}), 500),
            400,
            500,
        );
        assert_eq!(texts(&mixed), ["7891000315507", "código"]);
    }

    #[test]
    fn turned_inverted_cropped_and_small() {
        let q = qr("teste de leitura", 400);
        let ean = code("text.barcode", json!({"text": "789100031550", "symbology": "ean13"}), 500);
        for (img, want) in [(&q, "teste de leitura"), (&ean, "7891000315507")] {
            for view in [imageops::rotate90(img), imageops::rotate180(img), imageops::rotate270(img)] {
                assert_eq!(texts(&view), [want]);
            }
            let mut dark = img.clone();
            imageops::invert(&mut dark);
            assert_eq!(texts(&dark), [want]);
        }
        let tight = code("text.qr", json!({"text": "sem margem", "margin": 0}), 210);
        assert_eq!(texts(&tight), ["sem margem"]);
        assert_eq!(texts(&code("text.qr", json!({"text": "mini"}), 58)), ["mini"]);
    }

    #[test]
    fn points_are_in_the_picture() {
        let mut big = GrayImage::from_pixel(3000, 2400, Luma([255]));
        imageops::replace(&mut big, &qr("onde", 600), 2000, 1500);
        let found = scan_luma(3000, 2400, big.as_raw());
        assert_eq!(found.len(), 1);
        assert!(
            found[0].points.len() >= 3
                && found[0].points.iter().all(|p| (2000.0..2600.0).contains(&p[0]) && (1500.0..2100.0).contains(&p[1])),
            "{found:?}"
        );
    }

    #[test]
    fn nothing_to_find_and_bad_buffers() {
        let mut n = 7u32;
        let noise = GrayImage::from_fn(500, 400, |_, _| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Luma([(n >> 24) as u8])
        });
        assert!(texts(&noise).is_empty());
        assert!(scan_luma(100, 100, &[0; 50]).is_empty() && scan_luma(0, 0, &[]).is_empty() && scan_luma(1, 1, &[0]).is_empty());
        assert!(scan_luma(u32::MAX, u32::MAX, &[0; 9]).is_empty());
    }

    #[test]
    fn reads_files_with_unicode_paths_and_transparency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("código é 日本.png");
        let args = json!({"text": "WIFI:T:WPA;S:Casa\\;1;P:a\\\\b:c;;", "light": "transparent", "format": "png"});
        let png = call("text.qr", args)["png_base64"].as_str().unwrap().to_owned();
        std::fs::write(&path, base64::engine::general_purpose::STANDARD.decode(png).unwrap()).unwrap();
        let r = call("text.scan", json!({ "path": path }));
        assert_eq!(r["codes"][0]["content"], "wifi");
        assert_eq!(r["codes"][0]["details"], json!({"ssid": "Casa;1", "security": "WPA", "password": "a\\b:c"}));
        std::fs::write(&path, b"not a picture").unwrap();
        assert_eq!(try_call("text.scan", json!({ "path": path })).unwrap_err().code, ErrorCode::Corrupt);
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert!(try_call("text.scan", json!({ "path": path })).is_err());
        assert!(try_call("text.scan", json!({"path": dir.path().join("nada.png")})).is_err());
    }

    #[test]
    fn understands_contents() {
        for (text, kind) in [
            ("HTTPS://x.y", "url"),
            ("BEGIN:VCARD\nN:Zé", "vcard"),
            ("mailto:a@b.c", "email"),
            ("tel:123", "phone"),
            ("BEGIN:VCALENDAR", "event"),
            ("olá", "text"),
            ("", "text"),
        ] {
            assert_eq!(understand(text).0, kind);
        }
        let pix =
            run("br.pix", "", json!({"key": "a@b.com", "name": "Ana", "city": "Recife", "amount": "5", "description": "cafe"}))
                .text;
        let (kind, d) = understand(&pix);
        assert_eq!(kind, "pix");
        assert_eq!(json!(d), json!({"key": "a@b.com", "name": "Ana", "city": "Recife", "amount": "5.00", "description": "cafe"}));
        for hostile in ["000201br.gov.bcb.pix", "0002019999é", "WIFI:", "wifi:\\", "WIFI:é"] {
            understand(hostile);
        }
    }
}
