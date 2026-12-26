//! Text recognition with the engine built into Windows. Offline; languages come from the language
//! packs installed on the computer.

use image::RgbaImage;
use serde::Serialize;
use serde_json::{Value, json};
use xnz_core::{CallCtx, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrLanguage {
    /// BCP 47, such as `pt-BR`.
    pub tag: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct OcrPage {
    pub language: String,
    /// Clockwise tilt of the text in degrees, when the engine noticed one.
    pub angle: Option<f32>,
    pub lines: Vec<OcrLine>,
}

impl OcrPage {
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrLine {
    pub text: String,
    pub words: Vec<OcrWord>,
}

/// Position in pixels of the image given to [`ocr`].
#[derive(Debug, Clone, Serialize)]
pub struct OcrWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn call_languages(_: &CallCtx, _: Value) -> Result<Value> {
    Ok(json!({ "languages": ocr_languages() }))
}

/// Installed recognition languages, the user's preferred one first. Empty where there is no engine.
pub fn ocr_languages() -> Vec<OcrLanguage> {
    sys::languages()
}

/// Recognizes the text of an image. `language` is a tag from [`ocr_languages`]; `None` uses the
/// languages of the user's profile.
pub fn ocr(image: &RgbaImage, language: Option<&str>) -> Result<OcrPage> {
    sys::ocr(image, language)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::win::{error, in_mta};
    use image::GrayImage;
    use image::imageops::{self, FilterType};
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::core::HSTRING;
    use xnz_core::Error;

    /// Rows shared by neighboring tiles, so every line of text is whole in at least one of them.
    const OVERLAP: u32 = 200;
    /// The engine misses letters shorter than this.
    const COMFORTABLE_HEIGHT: f32 = 22.0;

    pub fn languages() -> Vec<OcrLanguage> {
        in_mta(|| {
            let preferred =
                OcrEngine::TryCreateFromUserProfileLanguages().and_then(|e| e.RecognizerLanguage()?.LanguageTag()).ok();
            let mut list: Vec<OcrLanguage> = OcrEngine::AvailableRecognizerLanguages()
                .map_err(error)?
                .into_iter()
                .filter_map(|l| {
                    Some(OcrLanguage {
                        tag: l.LanguageTag().ok()?.to_string_lossy(),
                        name: l.NativeName().ok()?.to_string_lossy(),
                    })
                })
                .collect();
            list.sort_by_key(|l| (preferred.as_ref().is_none_or(|p| l.tag != p.to_string_lossy()), l.tag.clone()));
            Ok(list)
        })
        .unwrap_or_default()
    }

    pub fn ocr(image: &RgbaImage, language: Option<&str>) -> Result<OcrPage> {
        if image.width() == 0 || image.height() == 0 {
            return Err(Error::input("the image is empty"));
        }
        in_mta(|| {
            let engine = engine(language)?;
            let tag = engine.RecognizerLanguage().and_then(|l| l.LanguageTag()).map_err(error)?.to_string_lossy();
            let limit = OcrEngine::MaxImageDimension().map_err(error)?.max(OVERLAP * 4);
            let page = recognize(&engine, &tag, image, 1.0, limit)?;
            // Small text, as in most screenshots, reads better enlarged.
            let Some(scale) = enlargement(&page, image, limit) else { return Ok(page) };
            let larger = recognize(&engine, &tag, image, scale, limit)?;
            Ok(if letters(&larger) >= letters(&page) { larger } else { page })
        })
    }

    fn engine(language: Option<&str>) -> Result<OcrEngine> {
        let missing = |what: &str| {
            let detail = format!(
                "Windows has no text recognition for {what}. Add the language in Settings > Time & language > Language & region, \
                 including its optional \"Optical character recognition\" feature."
            );
            Error::unsupported(detail)
        };
        let Some(tag) = language.map(str::trim).filter(|t| !t.is_empty()) else {
            return OcrEngine::TryCreateFromUserProfileLanguages()
                .or_else(|_| {
                    // The profile has none with recognition, but some other language may be installed.
                    let first = OcrEngine::AvailableRecognizerLanguages()?.GetAt(0)?;
                    OcrEngine::TryCreateFromLanguage(&first)
                })
                .map_err(|_| missing("the languages of this account"));
        };
        let wanted = Language::CreateLanguage(&HSTRING::from(tag))
            .map_err(|_| Error::param("language", format!("`{tag}` is not a language tag")))?;
        // Returns no engine, rather than failing, when the pack is missing.
        OcrEngine::TryCreateFromLanguage(&wanted).map_err(|_| missing(&format!("`{tag}`")))
    }

    fn letters(p: &OcrPage) -> usize {
        p.lines.iter().flat_map(|l| l.text.chars()).filter(|c| c.is_alphanumeric()).count()
    }

    /// How much to enlarge for a second look, if a second look is worth it.
    fn enlargement(page: &OcrPage, image: &RgbaImage, limit: u32) -> Option<f32> {
        let mut heights: Vec<f32> = page.lines.iter().flat_map(|l| &l.words).map(|w| w.h).collect();
        heights.sort_by(f32::total_cmp);
        let typical = heights.get(heights.len() / 2).copied().unwrap_or(COMFORTABLE_HEIGHT / 2.0);
        let room = (limit as f32 / image.width().max(image.height()) as f32)
            .min((40_000_000.0 / (image.width() as f32 * image.height() as f32)).sqrt());
        let scale = (COMFORTABLE_HEIGHT * 1.5 / typical).clamp(1.0, 4.0).min(room);
        (typical < COMFORTABLE_HEIGHT && scale >= 1.3).then_some(scale)
    }

    fn recognize(engine: &OcrEngine, tag: &str, image: &RgbaImage, scale: f32, limit: u32) -> Result<OcrPage> {
        let scale = scale.min(limit as f32 / image.width() as f32);
        let gray = on_white(image);
        let gray = if (scale - 1.0).abs() < 0.001 {
            gray
        } else {
            let size = |v: u32| ((v as f32 * scale).round() as u32).max(1);
            imageops::resize(&gray, size(image.width()).min(limit), size(image.height()), FilterType::CatmullRom)
        };
        let mut page = OcrPage { language: tag.into(), ..Default::default() };
        for t in tiles(gray.height(), limit) {
            let part = tile(engine, tag, &gray, &t)?;
            page.angle = page.angle.or(part.angle);
            page.lines.extend(part.lines);
        }
        // Back to the pixels of the caller's image.
        for w in page.lines.iter_mut().flat_map(|l| &mut l.words) {
            for v in [&mut w.x, &mut w.y, &mut w.w, &mut w.h] {
                *v /= scale;
            }
        }
        Ok(page)
    }

    #[derive(Debug, PartialEq)]
    pub(super) struct Tile {
        top: u32,
        height: u32,
        /// Lines centered here belong to this tile; its neighbors see the rest better.
        own: std::ops::Range<u32>,
    }

    pub(super) fn tiles(height: u32, limit: u32) -> Vec<Tile> {
        if height <= limit {
            return vec![Tile { top: 0, height, own: 0..u32::MAX }];
        }
        let step = limit - OVERLAP;
        let mut out = vec![];
        let mut top = 0;
        loop {
            let last = top + limit >= height;
            let from = if top == 0 { 0 } else { top + OVERLAP / 2 };
            let to = if last { u32::MAX } else { top + step + OVERLAP / 2 };
            out.push(Tile { top, height: limit.min(height - top), own: from..to });
            if last {
                return out;
            }
            top += step;
        }
    }

    /// Transparent areas would otherwise count as black, hiding dark text.
    fn on_white(image: &RgbaImage) -> GrayImage {
        GrayImage::from_fn(image.width(), image.height(), |x, y| {
            let [r, g, b, a] = image.get_pixel(x, y).0.map(u32::from);
            let luma = (r * 299 + g * 587 + b * 114) / 1000;
            image::Luma([((luma * a + 255 * (255 - a)) / 255) as u8])
        })
    }

    fn tile(engine: &OcrEngine, tag: &str, gray: &GrayImage, t: &Tile) -> Result<OcrPage> {
        let width = gray.width();
        let row = width as usize;
        let pixels = &gray.as_raw()[t.top as usize * row..(t.top + t.height) as usize * row];
        // Very small images are refused, so they get a margin.
        let (w, h) = (width.max(40), t.height.max(40));
        let padded;
        let pixels = if (w, h) == (width, t.height) {
            pixels
        } else {
            let mut canvas = GrayImage::from_pixel(w, h, *gray.get_pixel(0, t.top));
            let part = imageops::crop_imm(gray, 0, t.top, width, t.height).to_image();
            imageops::replace(&mut canvas, &part, 0, 0);
            padded = canvas.into_raw();
            &padded
        };
        let result = (|| {
            let writer = DataWriter::new()?;
            writer.WriteBytes(pixels)?;
            let bitmap =
                SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, w as i32, h as i32)?;
            engine.RecognizeAsync(&bitmap)?.join()
        })()
        .map_err(error)?;
        let angle = result.TextAngle().and_then(|a| a.Value()).ok().map(|a| a as f32).filter(|a| a.abs() > 0.01);
        // Boxes come in the frame of the straightened text; turn them back around the center.
        let (sin, cos) = angle.unwrap_or(0.0).to_radians().sin_cos();
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let mut page = OcrPage { language: tag.into(), angle, lines: vec![] };
        for line in result.Lines().map_err(error)? {
            let mut words = vec![];
            for word in line.Words().map_err(error)? {
                let r = word.BoundingRect().map_err(error)?;
                let (dx, dy) = (r.X + r.Width / 2.0 - cx, r.Y + r.Height / 2.0 - cy);
                let (x, y) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos + t.top as f32);
                let (bw, bh) = (r.Width * cos.abs() + r.Height * sin.abs(), r.Width * sin.abs() + r.Height * cos.abs());
                words.push(OcrWord {
                    text: word.Text().map_err(error)?.to_string_lossy(),
                    x: x - bw / 2.0,
                    y: y - bh / 2.0,
                    w: bw,
                    h: bh,
                });
            }
            let middle = words.iter().map(|w| w.y + w.h / 2.0).sum::<f32>() / words.len().max(1) as f32;
            if !words.is_empty() && t.own.contains(&(middle.max(0.0) as u32)) {
                page.lines.push(OcrLine { text: join(&words, tag), words });
            }
        }
        Ok(page)
    }

    /// Chinese and Japanese are written without spaces, yet the engine returns one "word" per character.
    fn join(words: &[OcrWord], tag: &str) -> String {
        let spaceless = tag.starts_with("zh") || tag.starts_with("ja");
        let mut out = String::new();
        for w in words {
            let glue = spaceless && !(out.ends_with(|c: char| c.is_ascii()) && w.text.starts_with(|c: char| c.is_ascii()));
            if !out.is_empty() && !glue {
                out.push(' ');
            }
            out.push_str(&w.text);
        }
        out
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    pub fn languages() -> Vec<OcrLanguage> {
        vec![]
    }
    pub fn ocr(_: &RgbaImage, _: Option<&str>) -> Result<OcrPage> {
        Err(xnz_core::Error::unsupported("text recognition is only available on Windows for now"))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use ab_glyph::{Font, FontRef, ScaleFont, point};
    use image::Rgba;
    use xnz_core::ErrorCode;

    /// Draws black text on white, one string per line, returning where each line starts.
    fn draw(img: &mut RgbaImage, lines: &[&str], px: f32, left: f32, top: f32) {
        let data = std::fs::read(r"C:\Windows\Fonts\arial.ttf").unwrap();
        let font = FontRef::try_from_slice(&data).unwrap();
        let scaled = font.as_scaled(px);
        let mut baseline = top + scaled.ascent();
        for line in lines {
            let mut x = left;
            for c in line.chars() {
                let glyph = scaled.scaled_glyph(c);
                let id = glyph.id;
                let mut glyph = glyph;
                glyph.position = point(x, baseline);
                if let Some(o) = font.outline_glyph(glyph) {
                    let b = o.px_bounds();
                    o.draw(|gx, gy, cover| {
                        let (px, py) = (b.min.x as i64 + i64::from(gx), b.min.y as i64 + i64::from(gy));
                        if px >= 0 && py >= 0 && px < i64::from(img.width()) && py < i64::from(img.height()) {
                            let p = img.get_pixel_mut(px as u32, py as u32);
                            let v = (f32::from(p.0[0]) * (1.0 - cover)) as u8;
                            *p = Rgba([v, v, v, 255]);
                        }
                    });
                }
                x += scaled.h_advance(id);
            }
            baseline += px * 1.4;
        }
    }

    fn white(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255; 4]))
    }

    fn available() -> bool {
        let any = !ocr_languages().is_empty();
        if !any {
            eprintln!("skipped: Windows has no OCR language installed");
        }
        any
    }

    #[test]
    fn reads_text_and_says_where_it_is() {
        if !available() {
            return;
        }
        let mut img = white(900, 300);
        draw(&mut img, &["Hello xnzTools 2026", "Second line here"], 40.0, 60.0, 80.0);
        let page = ocr(&img, None).unwrap();
        assert_eq!(page.text(), "Hello xnzTools 2026\nSecond line here");
        let first = &page.lines[0].words[0];
        assert!((first.x - 63.0).abs() < 8.0 && first.y > 75.0 && first.y + first.h < 130.0, "{first:?}");
        assert!(page.lines[1].words[0].y > first.y + 40.0);
    }

    #[test]
    fn small_text_and_transparency() {
        if !available() {
            return;
        }
        let mut img = white(400, 60);
        draw(&mut img, &["The quick brown fox jumps over"], 11.0, 10.0, 20.0);
        // The same drawing as black on transparent.
        for p in img.pixels_mut() {
            *p = Rgba([0, 0, 0, 255 - p.0[0]]);
        }
        let page = ocr(&img, None).unwrap();
        assert_eq!(page.text(), "The quick brown fox jumps over");
        let last = page.lines[0].words.last().unwrap();
        assert!(last.x + last.w < 200.0 && last.h < 20.0, "coordinates must be in the original scale: {last:?}");
    }

    #[test]
    fn tall_images_are_read_in_tiles_without_repeats() {
        use sys::tiles;
        let t = tiles(25_000, 10_000);
        assert_eq!(t.len(), 3);
        assert_eq!(tiles(10_000, 10_000).len(), 1);
        if !available() {
            return;
        }
        let mut img = white(500, 24_000);
        let tops: Vec<f32> = (0..24).map(|i| 300.0 + i as f32 * 980.0).collect();
        for (i, top) in tops.iter().enumerate() {
            draw(&mut img, &[&format!("Line number {}", 100 + i)], 36.0, 40.0, *top);
        }
        let page = ocr(&img, None).unwrap();
        let want: Vec<String> = (0..24).map(|i| format!("Line number {}", 100 + i)).collect();
        assert_eq!(page.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>(), want);
        for (l, top) in page.lines.iter().zip(&tops) {
            assert!((l.words[0].y - top).abs() < 20.0, "{} at {}", l.text, l.words[0].y);
        }
    }

    #[test]
    fn edge_cases_are_typed() {
        assert_eq!(ocr(&RgbaImage::new(0, 5), None).unwrap_err().code, ErrorCode::InvalidInput);
        assert_eq!(ocr(&white(50, 50), Some("not a tag!")).unwrap_err().param.as_deref(), Some("language"));
        let e = ocr(&white(50, 50), Some("tlh")).unwrap_err();
        assert!(e.code == ErrorCode::Unsupported && e.detail.contains("Settings"), "{e}");
        if available() {
            assert!(ocr(&white(1, 1), None).unwrap().lines.is_empty());
        }
    }
}
