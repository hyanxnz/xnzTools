//! QR codes and barcodes: rxing computes the modules, the drawing happens here.

use base64::Engine;
use rxing::{BarcodeFormat, EncodeHints, MultiFormatWriter, Writer};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use xnz_core::{Category, Error, Registry, Result, ToolSpec};

const MAX_SIZE: u32 = 8192;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("general.qr", Category::General));
    r.call("text.qr", |_, args| Ok(serde_json::to_value(qr(&serde_json::from_value(args)?)?)?));
    r.ui(ToolSpec::custom("general.barcode", Category::General));
    r.call("text.barcode", |_, args| Ok(serde_json::to_value(barcode(&serde_json::from_value(args)?)?)?));
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Output {
    #[default]
    Svg,
    Png,
}

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Look {
    format: Output,
    dark: String,
    /// A color, or `transparent`.
    light: String,
    /// Quiet zone in modules.
    margin: Option<u32>,
    /// Largest side of a PNG in pixels; modules always get a whole number of pixels.
    size: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self { format: Output::Svg, dark: "#000000".into(), light: "#ffffff".into(), margin: None, size: 1024 }
    }
}

#[derive(Deserialize)]
struct QrArgs {
    text: String,
    #[serde(default)]
    ecc: Option<String>,
    #[serde(flatten)]
    look: Look,
}

#[derive(Serialize)]
struct Drawn {
    svg: Option<String>,
    png_base64: Option<String>,
    width: u32,
    height: u32,
    /// `low_contrast`, `inverted`, `small_margin`: reasons why some readers may fail.
    warnings: Vec<&'static str>,
}

#[derive(Serialize)]
struct QrResult {
    #[serde(flatten)]
    drawn: Drawn,
    /// 1 to 40.
    version: u32,
    modules: u32,
}

fn qr(a: &QrArgs) -> Result<QrResult> {
    if a.text.is_empty() {
        return Err(Error::param("text", "nothing to encode"));
    }
    // Past this no QR code can hold it, whatever the content.
    if a.text.len() > 7100 {
        return Err(Error::param("text", "too long for a QR code"));
    }
    let ecc = a.ecc.as_deref().unwrap_or("M");
    if !matches!(ecc, "L" | "M" | "Q" | "H") {
        return Err(Error::param("ecc", "use L, M, Q or H"));
    }
    let hints = EncodeHints {
        ErrorCorrection: Some(ecc.into()),
        CharacterSet: (!a.text.is_ascii()).then(|| "UTF-8".into()),
        ..Default::default()
    };
    let grid = encode(&a.text, BarcodeFormat::QR_CODE, hints)
        .ok_or_else(|| Error::param("text", "too long for a QR code with this error correction"))?;
    let modules = grid.width;
    Ok(QrResult { drawn: draw(&grid, &a.look, 4, 4, None)?, version: modules.saturating_sub(17) / 4, modules })
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
enum Symbology {
    Ean13,
    Ean8,
    Upca,
    Code128,
    Code39,
    Itf,
    Codabar,
    Datamatrix,
    Pdf417,
    Aztec,
}

#[derive(Deserialize)]
struct BarcodeArgs {
    text: String,
    symbology: Symbology,
    /// Height of the bars in modules, for linear codes.
    #[serde(default)]
    bar_height: Option<u32>,
    /// Writes the content under linear codes.
    #[serde(default = "yes")]
    show_text: bool,
    #[serde(flatten)]
    look: Look,
}

fn yes() -> bool {
    true
}

#[derive(Serialize)]
struct BarcodeResult {
    #[serde(flatten)]
    drawn: Drawn,
    /// What is really encoded, with the check digit when there is one.
    text: String,
}

fn barcode(a: &BarcodeArgs) -> Result<BarcodeResult> {
    let bad = |m: String| Error::param("text", m);
    let text = prepare(a.symbology, a.text.trim()).map_err(bad)?;
    let mut hints = EncodeHints::default();
    let mut content = text.clone();
    let (format, quiet, linear) = match a.symbology {
        Symbology::Ean13 => (BarcodeFormat::EAN_13, 11, true),
        Symbology::Ean8 => (BarcodeFormat::EAN_8, 7, true),
        Symbology::Upca => (BarcodeFormat::UPC_A, 9, true),
        Symbology::Code128 => (BarcodeFormat::CODE_128, 10, true),
        Symbology::Code39 => (BarcodeFormat::CODE_39, 10, true),
        Symbology::Itf => (BarcodeFormat::ITF, 10, true),
        Symbology::Codabar => {
            if !content.starts_with(|c: char| c.is_ascii_alphabetic()) {
                content = format!("A{content}A");
            }
            (BarcodeFormat::CODABAR, 10, true)
        }
        Symbology::Datamatrix => {
            hints.DataMatrixCompact = Some(!text.is_ascii());
            (BarcodeFormat::DATA_MATRIX, 2, false)
        }
        Symbology::Pdf417 => {
            hints.Pdf417AutoEci = Some((!text.is_ascii()).to_string());
            (BarcodeFormat::PDF_417, 2, false)
        }
        Symbology::Aztec => {
            hints.CharacterSet = (!text.is_ascii()).then(|| "UTF-8".into());
            (BarcodeFormat::AZTEC, 1, false)
        }
    };
    let grid = encode(&content, format, hints).ok_or_else(|| Error::param("text", "this kind of code cannot hold the text"))?;
    let label = (linear && a.show_text).then_some(text.as_str());
    let row_height = if linear { a.bar_height.unwrap_or((grid.width / 3).clamp(30, 80)).clamp(5, 1000) } else { 1 };
    let grid = if linear {
        Grid { height: row_height, bits: grid.bits[..grid.width as usize].repeat(row_height as usize), ..grid }
    } else {
        grid
    };
    Ok(BarcodeResult { drawn: draw(&grid, &a.look, quiet, quiet.div_ceil(2), label)?, text })
}

/// Checks the content and completes check digits.
fn prepare(kind: Symbology, text: &str) -> std::result::Result<String, String> {
    if text.is_empty() {
        return Err("nothing to encode".into());
    }
    let digits = |lengths: [usize; 2]| {
        let plain: String = text.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
        if !plain.bytes().all(|b| b.is_ascii_digit()) {
            return Err("use digits only".to_owned());
        }
        if !lengths.contains(&plain.len()) {
            return Err(format!("has {} digits, but {} or {} were expected", plain.len(), lengths[0], lengths[1]));
        }
        let (body, given) = plain.split_at(lengths[0]);
        let check = gtin_check(body);
        if !given.is_empty() && given != check.to_string() {
            return Err(format!("the last digit is {given}, but {check} was expected"));
        }
        Ok(format!("{body}{check}"))
    };
    let up_to = |max: usize| if text.chars().count() > max { Err(format!("at most {max} characters fit")) } else { Ok(()) };
    let only = |allowed: &dyn Fn(char) -> bool| match text.chars().find(|c| !allowed(*c)) {
        Some(c) => Err(format!("`{c}` cannot be used in this kind of code")),
        None => Ok(()),
    };
    match kind {
        Symbology::Ean13 => digits([12, 13]),
        Symbology::Ean8 => digits([7, 8]),
        Symbology::Upca => digits([11, 12]),
        Symbology::Code128 => {
            only(&|c| (' '..='~').contains(&c))?;
            up_to(80)?;
            Ok(text.into())
        }
        Symbology::Code39 => {
            only(&|c| c.is_ascii_alphanumeric() || " -.$/+%".contains(c))?;
            up_to(80)?;
            Ok(text.to_uppercase())
        }
        Symbology::Itf => {
            only(&|c| c.is_ascii_digit())?;
            up_to(80)?;
            // Digits go in pairs. A box code (ITF-14) without its check digit gets it, others a zero in front.
            Ok(match text.len() {
                13 => format!("{text}{}", gtin_check(text)),
                n if n % 2 == 1 => format!("0{text}"),
                _ => text.into(),
            })
        }
        Symbology::Codabar => {
            let upper = text.to_uppercase();
            let guard = |c: Option<char>| c.is_some_and(|c| ('A'..='D').contains(&c));
            let guarded = upper.len() > 2 && guard(upper.chars().next()) && guard(upper.chars().next_back());
            let inner = if guarded { upper.get(1..upper.len() - 1).unwrap_or("") } else { &upper };
            if let Some(c) = inner.chars().find(|c| !(c.is_ascii_digit() || "-$:/.+".contains(*c))) {
                return Err(format!("`{c}` cannot be used in this kind of code"));
            }
            up_to(80)?;
            Ok(upper)
        }
        Symbology::Datamatrix | Symbology::Pdf417 | Symbology::Aztec => {
            up_to(1500)?;
            Ok(text.into())
        }
    }
}

/// Weights 3 and 1 alternating from the right, as in every GS1 number.
fn gtin_check(body: &str) -> u32 {
    let sum: u32 =
        body.bytes().rev().enumerate().map(|(i, b)| u32::from(b.saturating_sub(b'0')) * if i % 2 == 0 { 3 } else { 1 }).sum();
    (10 - sum % 10) % 10
}

struct Grid {
    width: u32,
    height: u32,
    bits: Vec<bool>,
}

impl Grid {
    /// Dark stretches as x, y, length.
    fn runs(&self) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        self.bits.chunks(self.width.max(1) as usize).enumerate().flat_map(|(y, row)| {
            let mut x = 0;
            let mut out = vec![];
            for part in row.chunk_by(|a, b| a == b) {
                if part[0] {
                    out.push((x, y as u32, part.len() as u32));
                }
                x += part.len() as u32;
            }
            out
        })
    }
}

/// One element per module and no margin. `None` when the text does not fit.
fn encode(text: &str, format: BarcodeFormat, mut hints: EncodeHints) -> Option<Grid> {
    hints.Margin = Some("0".into());
    // The encoders assume input they can handle; a slip there must not end the program.
    let m = catch_unwind(AssertUnwindSafe(|| MultiFormatWriter.encode_with_hints(text, &format, 0, 0, &hints))).ok()?.ok()?;
    let (width, height) = (m.getWidth(), m.getHeight());
    let bits = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| m.get(x, y)).collect();
    (width > 0 && height > 0).then_some(Grid { width, height, bits })
}

fn draw(grid: &Grid, look: &Look, default_margin: u32, needed: u32, label: Option<&str>) -> Result<Drawn> {
    let dark = color(&look.dark).ok_or_else(|| Error::param("dark", "use a color such as #000000"))?;
    let light = if look.light == "transparent" { Some([255, 255, 255, 0]) } else { color(&look.light) };
    let light = light.ok_or_else(|| Error::param("light", "use a color such as #ffffff or `transparent`"))?;
    let margin = look.margin.unwrap_or(default_margin).min(100);
    let mut warnings = vec![];
    // A see-through background is judged as white paper.
    let (d, l) = (luminance(over_white(dark)), luminance(over_white(light)));
    if (l.max(d) + 0.05) / (l.min(d) + 0.05) < 3.0 {
        warnings.push("low_contrast");
    } else if d > l {
        warnings.push("inverted");
    }
    if margin < needed {
        warnings.push("small_margin");
    }
    let text_rows = if label.is_some() { 10 } else { 0 };
    let (width, height) =
        (grid.width + 2 * margin, grid.height + 2 * margin.min(if label.is_some() { 4 } else { 100 }) + text_rows);
    let top = (height - text_rows - grid.height) / 2;
    let mut drawn = Drawn { svg: None, png_base64: None, width, height, warnings };
    match look.format {
        Output::Svg => drawn.svg = Some(svg(grid, (width, height), (margin, top), [dark, light], label)),
        Output::Png => {
            let scale = (look.size.clamp(16, MAX_SIZE) / width.max(height)).max(1);
            let (w, h) = (width * scale, height * scale);
            if w.max(h) > MAX_SIZE {
                return Err(Error::param("size", "the image would be too large"));
            }
            (drawn.width, drawn.height) = (w, h);
            let png = png(grid, (width, height), (margin, top), scale, [dark, light], label)?;
            drawn.png_base64 = Some(base64::engine::general_purpose::STANDARD.encode(png));
        }
    }
    Ok(drawn)
}

fn svg(grid: &Grid, (w, h): (u32, u32), (left, top): (u32, u32), [dark, light]: [[u8; 4]; 2], label: Option<&str>) -> String {
    let paint = |c: [u8; 4]| {
        let opacity = if c[3] == 255 { String::new() } else { format!(" fill-opacity=\"{:.3}\"", f32::from(c[3]) / 255.0) };
        format!("fill=\"#{:02x}{:02x}{:02x}\"{opacity}", c[0], c[1], c[2])
    };
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" shape-rendering=\"crispEdges\">");
    if light[3] > 0 {
        let _ = write!(out, "<rect width=\"{w}\" height=\"{h}\" {}/>", paint(light));
    }
    let _ = write!(out, "<path {} d=\"", paint(dark));
    // Equal rows below each other become one taller shape, which matters for the bars of linear codes.
    let row = |y: u32| &grid.bits[(y * grid.width) as usize..((y + 1) * grid.width) as usize];
    let mut y = 0;
    while y < grid.height {
        let tall = (y..grid.height).take_while(|n| row(*n) == row(y)).count() as u32;
        let one = Grid { width: grid.width, height: 1, bits: row(y).to_vec() };
        for (x, _, len) in one.runs() {
            let _ = write!(out, "M{} {}h{len}v{tall}h-{len}z", x + left, y + top);
        }
        y += tall;
    }
    out.push_str("\"/>");
    if let Some(text) = label {
        let fit = (f64::from(grid.width) / text.chars().count().max(1) as f64 / 0.62).min(8.0);
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" font-family=\"ui-monospace,Consolas,monospace\" font-size=\"{fit:.2}\" text-anchor=\"middle\" {}>{}</text>",
            f64::from(w) / 2.0,
            top + grid.height + 8,
            paint(dark),
            html_escape::encode_text(text)
        );
    }
    out.push_str("</svg>");
    out
}

fn png(
    grid: &Grid,
    (w, h): (u32, u32),
    (left, top): (u32, u32),
    scale: u32,
    [dark, light]: [[u8; 4]; 2],
    label: Option<&str>,
) -> Result<Vec<u8>> {
    let mut img = image::RgbaImage::from_pixel(w * scale, h * scale, image::Rgba(light));
    let mut fill = |x: u32, y: u32, w: u32, h: u32| {
        for py in y..(y + h).min(img.height()) {
            for px in x..(x + w).min(img.width()) {
                img.put_pixel(px, py, image::Rgba(dark));
            }
        }
    };
    for (x, y, len) in grid.runs() {
        fill((x + left) * scale, (y + top) * scale, len * scale, scale);
    }
    if let Some(text) = label {
        let n = text.chars().count() as u32;
        // Glyphs are 5 by 7 with one column between them. Below one pixel per dot they would be unreadable.
        let dot = (grid.width * scale / (n * 6).max(1)).min(scale);
        if dot > 0 {
            let x0 = (w * scale - (n * 6 - 1) * dot) / 2;
            let y0 = (top + grid.height) * scale + (10 * scale - 7 * dot) / 2;
            for (i, c) in text.chars().enumerate() {
                for (col, bits) in glyph(c).into_iter().enumerate() {
                    for row in (0..7).filter(|r| bits >> r & 1 == 1) {
                        fill(x0 + (i as u32 * 6 + col as u32) * dot, y0 + row * dot, dot, dot);
                    }
                }
            }
        }
    }
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).map_err(Error::internal)?;
    Ok(out.into_inner())
}

fn color(s: &str) -> Option<[u8; 4]> {
    let hex = s.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let nibble = |shift: u32| (n >> shift & 15) as u8 * 17;
    match hex.len() {
        3 => Some([nibble(8), nibble(4), nibble(0), 255]),
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]),
        8 => Some(n.to_be_bytes()),
        _ => None,
    }
}

fn over_white(c: [u8; 4]) -> [f64; 3] {
    let a = f64::from(c[3]) / 255.0;
    [c[0], c[1], c[2]].map(|v| f64::from(v) / 255.0 * a + 1.0 - a)
}

/// Relative luminance as WCAG defines it.
fn luminance(rgb: [f64; 3]) -> f64 {
    let [r, g, b] = rgb.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn glyph(c: char) -> [u8; 5] {
    (c as usize).checked_sub(32).and_then(|i| FONT.get(i)).copied().unwrap_or([0; 5])
}

/// Printable ASCII, one byte per column with the top dot lowest. The letter shapes follow the classic
/// 5x7 font of Adafruit GFX, (c) 2012 Adafruit Industries, BSD licence.
#[rustfmt::skip]
const FONT: [[u8; 5]; 95] = [
    [0, 0, 0, 0, 0], [0, 0, 0x5f, 0, 0], [0, 7, 0, 7, 0], [0x14, 0x7f, 0x14, 0x7f, 0x14], [0x24, 0x2a, 0x7f, 0x2a, 0x12],
    [0x23, 0x13, 8, 0x64, 0x62], [0x36, 0x49, 0x56, 0x20, 0x50], [0, 8, 7, 3, 0], [0, 0x1c, 0x22, 0x41, 0], [0, 0x41, 0x22, 0x1c, 0],
    [0x2a, 0x1c, 0x7f, 0x1c, 0x2a], [8, 8, 0x3e, 8, 8], [0, 0x50, 0x30, 0, 0], [8, 8, 8, 8, 8], [0, 0, 0x60, 0x60, 0],
    [0x20, 0x10, 8, 4, 2],
    [0x3e, 0x51, 0x49, 0x45, 0x3e], [0, 0x42, 0x7f, 0x40, 0], [0x72, 0x49, 0x49, 0x49, 0x46], [0x21, 0x41, 0x49, 0x4d, 0x33],
    [0x18, 0x14, 0x12, 0x7f, 0x10], [0x27, 0x45, 0x45, 0x45, 0x39], [0x3c, 0x4a, 0x49, 0x49, 0x31], [0x41, 0x21, 0x11, 9, 7],
    [0x36, 0x49, 0x49, 0x49, 0x36], [0x46, 0x49, 0x49, 0x29, 0x1e],
    [0, 0, 0x14, 0, 0], [0, 0x40, 0x34, 0, 0], [0, 8, 0x14, 0x22, 0x41], [0x14, 0x14, 0x14, 0x14, 0x14], [0, 0x41, 0x22, 0x14, 8],
    [2, 1, 0x59, 9, 6], [0x3e, 0x41, 0x5d, 0x59, 0x4e],
    [0x7c, 0x12, 0x11, 0x12, 0x7c], [0x7f, 0x49, 0x49, 0x49, 0x36], [0x3e, 0x41, 0x41, 0x41, 0x22], [0x7f, 0x41, 0x41, 0x41, 0x3e],
    [0x7f, 0x49, 0x49, 0x49, 0x41], [0x7f, 9, 9, 9, 1], [0x3e, 0x41, 0x41, 0x51, 0x73], [0x7f, 8, 8, 8, 0x7f], [0, 0x41, 0x7f, 0x41, 0],
    [0x20, 0x40, 0x41, 0x3f, 1], [0x7f, 8, 0x14, 0x22, 0x41], [0x7f, 0x40, 0x40, 0x40, 0x40], [0x7f, 2, 0x1c, 2, 0x7f],
    [0x7f, 4, 8, 0x10, 0x7f], [0x3e, 0x41, 0x41, 0x41, 0x3e], [0x7f, 9, 9, 9, 6], [0x3e, 0x41, 0x51, 0x21, 0x5e],
    [0x7f, 9, 0x19, 0x29, 0x46], [0x26, 0x49, 0x49, 0x49, 0x32], [3, 1, 0x7f, 1, 3], [0x3f, 0x40, 0x40, 0x40, 0x3f],
    [0x1f, 0x20, 0x40, 0x20, 0x1f], [0x3f, 0x40, 0x38, 0x40, 0x3f], [0x63, 0x14, 8, 0x14, 0x63], [3, 4, 0x78, 4, 3],
    [0x61, 0x59, 0x49, 0x4d, 0x43],
    [0, 0x7f, 0x41, 0x41, 0x41], [2, 4, 8, 0x10, 0x20], [0, 0x41, 0x41, 0x41, 0x7f], [4, 2, 1, 2, 4], [0x40, 0x40, 0x40, 0x40, 0x40],
    [0, 3, 7, 8, 0],
    [0x20, 0x54, 0x54, 0x78, 0x40], [0x7f, 0x28, 0x44, 0x44, 0x38], [0x38, 0x44, 0x44, 0x44, 0x28], [0x38, 0x44, 0x44, 0x28, 0x7f],
    [0x38, 0x54, 0x54, 0x54, 0x18], [0, 8, 0x7e, 9, 2], [0x0c, 0x52, 0x52, 0x52, 0x3e], [0x7f, 8, 4, 4, 0x78], [0, 0x44, 0x7d, 0x40, 0],
    [0x20, 0x40, 0x40, 0x3d, 0], [0x7f, 0x10, 0x28, 0x44, 0], [0, 0x41, 0x7f, 0x40, 0], [0x7c, 4, 0x78, 4, 0x78], [0x7c, 8, 4, 4, 0x78],
    [0x38, 0x44, 0x44, 0x44, 0x38], [0x7c, 0x14, 0x14, 0x14, 8], [8, 0x14, 0x14, 0x18, 0x7c], [0x7c, 8, 4, 4, 8],
    [0x48, 0x54, 0x54, 0x54, 0x24], [4, 4, 0x3f, 0x44, 0x24], [0x3c, 0x40, 0x40, 0x20, 0x7c], [0x1c, 0x20, 0x40, 0x20, 0x1c],
    [0x3c, 0x40, 0x30, 0x40, 0x3c], [0x44, 0x28, 0x10, 0x28, 0x44], [0x0c, 0x50, 0x50, 0x50, 0x3c], [0x44, 0x64, 0x54, 0x4c, 0x44],
    [0, 8, 0x36, 0x41, 0], [0, 0, 0x77, 0, 0], [0, 0x41, 0x36, 8, 0], [2, 1, 2, 4, 2],
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::general::scan_luma;
    use crate::testing::{call, try_call};
    use serde_json::{Value, json};

    fn pixels(r: &Value) -> image::DynamicImage {
        let png = base64::engine::general_purpose::STANDARD.decode(r["png_base64"].as_str().unwrap()).unwrap();
        image::load_from_memory(&png).unwrap()
    }

    fn read(r: &Value) -> Vec<(String, String)> {
        let img = pixels(r).to_luma8();
        assert_eq!(
            (u64::from(img.width()), u64::from(img.height())),
            (r["width"].as_u64().unwrap(), r["height"].as_u64().unwrap())
        );
        scan_luma(img.width(), img.height(), img.as_raw()).into_iter().map(|c| (c.format, c.text)).collect()
    }

    #[test]
    fn qr_codes_scan_back() {
        for (text, ecc) in
            [("https://xnz.dev/?a=1", "L"), ("Olá, mundo! 😀 日本", "M"), ("0123456789", "H"), (&"longo ".repeat(150), "Q")]
        {
            let r = call("text.qr", json!({"text": text, "ecc": ecc, "format": "png", "size": 700}));
            assert_eq!(read(&r), [("qr_code".to_owned(), text.to_owned())], "{text}");
            assert_eq!(r["modules"].as_u64().unwrap(), r["version"].as_u64().unwrap() * 4 + 17);
        }
    }

    #[test]
    fn barcodes_scan_back() {
        for (symbology, text, encoded) in [
            ("ean13", "789100031550", "7891000315507"),
            ("ean8", "9638507", "96385074"),
            ("upca", "036000291452", "036000291452"),
            ("code128", "xnz-Tools 42", "xnz-Tools 42"),
            ("code39", "abc-123", "ABC-123"),
            ("itf", "1540014128876", "15400141288763"),
            ("codabar", "12345-67", "12345-67"),
            ("datamatrix", "Olá, Data Matrix", "Olá, Data Matrix"),
            ("datamatrix", "日本 😀", "日本 😀"),
            ("pdf417", "PDF417 ação 12345", "PDF417 ação 12345"),
            ("aztec", "Aztec é legal", "Aztec é legal"),
        ] {
            let r = call("text.barcode", json!({"text": text, "symbology": symbology, "format": "png", "size": 900}));
            assert_eq!(r["text"], encoded);
            let found = read(&r);
            assert!(found.iter().any(|(_, t)| t == encoded), "{symbology}: {found:?}");
        }
    }

    #[test]
    fn check_digits_are_verified() {
        for (symbology, text) in [
            ("ean13", "7891000315508"),
            ("ean13", "12"),
            ("ean8", "abcdefg"),
            ("code128", "ação"),
            ("code39", "a*b"),
            ("itf", "12a"),
            ("codabar", "12x"),
            ("codabar", "é"),
            ("aztec", ""),
            ("pdf417", &"x".repeat(1501)),
        ] {
            let e = try_call("text.barcode", json!({"text": text, "symbology": symbology})).unwrap_err();
            assert_eq!(e.param.as_deref(), Some("text"), "{symbology} {text}");
        }
    }

    #[test]
    fn drawing_options() {
        let r = call("text.qr", json!({"text": "a", "dark": "#102030", "light": "transparent", "margin": 2}));
        let s = r["svg"].as_str().unwrap();
        assert!(s.contains("viewBox=\"0 0 25 25\"") && s.contains("#102030") && !s.contains("<rect"), "{s}");
        assert_eq!(r["warnings"], json!(["small_margin"]));
        let warn =
            |dark: &str, light: &str| call("text.qr", json!({"text": "a", "dark": dark, "light": light}))["warnings"].clone();
        assert_eq!(
            (warn("#777", "#999"), warn("#fff", "#000"), warn("#000", "#fff")),
            (json!(["low_contrast"]), json!(["inverted"]), json!([]))
        );
        for bad in [
            json!({"text": "a", "dark": "red"}),
            json!({"text": "a", "ecc": "X"}),
            json!({"text": ""}),
            json!({"text": "é".repeat(3000)}),
        ] {
            assert!(try_call("text.qr", bad).is_err());
        }
        let b = call("text.barcode", json!({"text": "A<B&C", "symbology": "code128"}));
        assert!(b["svg"].as_str().unwrap().contains(">A&lt;B&amp;C</text>"));
    }

    #[test]
    fn encoders_survive_odd_text() {
        for text in
            ["\u{0}", "\u{1d}\u{7f}", "a\u{300}", "\u{ffff}", "'\"<>&\\\r\n\t", "ÿþ", &"9".repeat(1500), &"é".repeat(1500), "👩‍👩‍👧"]
        {
            let _ = try_call("text.qr", json!({"text": text}));
            for symbology in ["code128", "code39", "itf", "codabar", "datamatrix", "pdf417", "aztec"] {
                let _ = try_call("text.barcode", json!({"text": text, "symbology": symbology}));
            }
        }
    }
}
