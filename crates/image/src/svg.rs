//! Loading and rendering SVG, plus the tool that turns it into pixels.

use crate::decode::{Picture, check_size, too_large};
use crate::encode;
use crate::format::Format;
use image::RgbaImage;
use resvg::{tiny_skia, usvg};
use std::path::{Component, Path};
use std::sync::{Arc, LazyLock};
use xnz_core::*;

const MAX_BYTES: u64 = 64 << 20;
/// Deeper nesting than any drawing program produces; keeps the recursive renderer off the end of the stack.
const MAX_DEPTH: u32 = 256;

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("svg.render", Category::Design, &[FileKind::Svg], Produces::Kind(FileKind::Image)).live_preview().params(
            vec![
                Param::select("format", &["png", "jpg", "webp"], "png"),
                Param::select("mode", &["width", "scale"], "width"),
                Param::int("width", 1, 20_000, 1024).unit("px").when("mode", &["width"]),
                Param::float("scale", 0.1, 100.0, 0.5, 2.0).unit("x").when("mode", &["scale"]),
                Param::bool("transparent", true).when("format", &["png", "webp"]),
                Param::color("background", "#ffffff"),
                Param::int("quality", 1, 100, 90).when("format", &["jpg", "webp"]).advanced(),
            ],
        ),
        render_tool,
    );
}

/// System fonts, scanned the first time an SVG actually contains text.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

/// SVG source as text, unpacking `.svgz` and converting the older encodings some editors still write.
pub fn read_text(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut bytes = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut plain = vec![];
        flate2::read::GzDecoder::new(&bytes[..]).take(MAX_BYTES + 1).read_to_end(&mut plain).map_err(Error::corrupt)?;
        bytes = plain;
    }
    if bytes.len() as u64 > MAX_BYTES {
        return Err(too_large(format!("SVG files are limited to {} MB", MAX_BYTES >> 20)));
    }
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| f(*c)).collect::<Vec<_>>())
    };
    match bytes.as_slice() {
        [0xef, 0xbb, 0xbf, ..] => bytes = bytes.split_off(3),
        [0xff, 0xfe, rest @ ..] => return Ok(wide(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => return Ok(wide(rest, u16::from_be_bytes)),
        _ => {}
    }
    let latin = bytes[..bytes.len().min(200)].to_ascii_lowercase().windows(9).any(|w| w == b"iso-8859-" || w == b"windows-1");
    match String::from_utf8(bytes) {
        Ok(s) => Ok(s),
        Err(e) if latin => Ok(e.into_bytes().into_iter().map(char::from).collect()),
        Err(e) => Err(Error::corrupt(e)),
    }
}

pub fn load(path: &Path) -> Result<usvg::Tree> {
    parse(&read_text(path)?, path.parent())
}

/// `dir` is where linked pictures may be read from.
pub fn parse(text: &str, dir: Option<&Path>) -> Result<usvg::Tree> {
    let options = usvg::Options { resources_dir: dir.map(Path::to_path_buf), max_depth: MAX_DEPTH, ..Default::default() };
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_string: Box::new(|href, opt, _| linked_image(href, opt)),
            ..Default::default()
        },
        font: &*FONTS,
    };
    usvg::Tree::from_str(text, &options, &resolvers).map_err(|e| Error::corrupt(format!("not a valid SVG: {e}")))
}

/// Only pictures beside the SVG or below it. An SVG from the internet must not read other files, nor touch
/// `\\server\share` paths, which would hand the user's Windows credentials to that server.
fn linked_image(href: &str, options: &usvg::Options) -> Option<usvg::ImageKind> {
    let relative = Path::new(href);
    if href.contains(':') || !relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let path = options.resources_dir.as_ref()?.join(relative);
    if std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len() > MAX_BYTES {
        return None;
    }
    let data = std::fs::read(&path).ok()?;
    Some(match Format::detect(&data, &path)? {
        Format::Png => usvg::ImageKind::PNG(Arc::new(data)),
        Format::Jpeg => usvg::ImageKind::JPEG(Arc::new(data)),
        Format::WebP => usvg::ImageKind::WEBP(Arc::new(data)),
        Format::Gif => usvg::ImageKind::GIF(Arc::new(data)),
        _ => return None,
    })
}

pub fn natural_size(tree: &usvg::Tree) -> (u32, u32) {
    let side = |v: f32| v.ceil().clamp(1.0, 16_384.0) as u32;
    (side(tree.size().width()), side(tree.size().height()))
}

/// Draws the whole document stretched to `w` x `h`, on transparency.
pub fn render(tree: &usvg::Tree, w: u32, h: u32) -> Result<RgbaImage> {
    let (sx, sy) = (w as f32 / tree.size().width(), h as f32 / tree.size().height());
    render_with(tree, w, h, tiny_skia::Transform::from_scale(sx, sy))
}

pub fn render_with(tree: &usvg::Tree, w: u32, h: u32, t: tiny_skia::Transform) -> Result<RgbaImage> {
    check_size(w, h)?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| too_large(format!("cannot draw at {w}x{h}")))?;
    resvg::render(tree, t, &mut pixmap.as_mut());
    RgbaImage::from_raw(w, h, pixmap.take_demultiplied()).ok_or_else(|| Error::internal("drawing buffer has the wrong size"))
}

fn render_tool(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let tree = load(input)?;
    ctx.step(1, 3)?;
    let (w, h) = (f64::from(tree.size().width()), f64::from(tree.size().height()));
    let scale = if p.str("mode") == "scale" { p.f64("scale") } else { f64::from(p.u32("width")) / w };
    let side = |v: f64| (v * scale).round().max(1.0);
    if side(w) * side(h) > crate::decode::MAX_PIXELS as f64 {
        return Err(too_large(format!("the result would be {}x{}", side(w), side(h))));
    }
    let (w, h) = (side(w) as u32, side(h) as u32);
    let _mem = ctx.reserve(u64::from(w) * u64::from(h) * 12);
    let img = render(&tree, w, h)?.into();
    ctx.step(2, 3)?;
    let format = Format::from_ext(p.str("format")).unwrap_or(Format::Png);
    let img = if p.bool("transparent") && format.supports_alpha() { img } else { encode::flatten(img, p.rgba("background")) };
    let bytes = encode::prepare(Picture::new(img), format, p.rgba("background"), false)?.encode(p.int("quality") as u8, false)?;
    let out = ctx.output(format.ext());
    std::fs::write(&out, bytes)?;
    Ok(Outcome::file(out))
}

pub struct TextStyle {
    pub color: [u8; 4],
    /// Thin contrasting contour, so the text reads on any background.
    pub outline: bool,
}

const FONT_STACK: &str = "Segoe UI, Arial, DejaVu Sans, Noto Sans, Liberation Sans, sans-serif";

/// Draws one line of text as large as fits in `max_w` x `max_h`, tightly cropped. Goes through the SVG
/// engine, which brings shaping, right-to-left scripts, emoji and font fallback along.
pub fn text_image(text: &str, max_w: u32, max_h: u32, style: &TextStyle) -> Result<RgbaImage> {
    let [r, g, b, a] = style.color;
    let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 140.0;
    let contour = if style.outline {
        let c = if light { "#000" } else { "#fff" };
        format!(r#" stroke="{c}" stroke-opacity="0.5" stroke-width="7" stroke-linejoin="round" paint-order="stroke""#)
    } else {
        String::new()
    };
    let words = escape(&text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>());
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><text x="0" y="0" xml:space="preserve" font-family="{FONT_STACK}" font-weight="600" font-size="100" fill="#{r:02x}{g:02x}{b:02x}" fill-opacity="{}"{contour}>{words}</text></svg>"##,
        f32::from(a) / 255.0
    );
    let tree = parse(&svg, None)?;
    let bounds = tree.root().abs_stroke_bounding_box().filter(|b| b.width() > 0.0 && b.height() > 0.0);
    let bounds = bounds.ok_or_else(|| Error::param("text", "no installed font can draw this text"))?;
    let scale = (max_w as f32 / bounds.width()).min(max_h as f32 / bounds.height());
    let size = |v: f32| (v * scale).ceil().max(1.0) as u32 + 2;
    let t = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, 1.0 - bounds.x() * scale, 1.0 - bounds.y() * scale);
    render_with(&tree, size(bounds.width()), size(bounds.height()), t)
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether two renderings are the same to the eye: no visible patch differs, only anti-aliasing noise.
pub fn looks_same(a: &RgbaImage, b: &RgbaImage) -> bool {
    if a.dimensions() != b.dimensions() {
        return false;
    }
    let (mut visible, mut total) = (0u64, 0u64);
    for (p, q) in a.pixels().zip(b.pixels()) {
        // Comparing covered color ignores the color of transparent pixels.
        let on = |p: &image::Rgba<u8>, i: usize| u32::from(p.0[i]) * u32::from(p.0[3]) / 255;
        let d = (0..3).map(|i| on(p, i).abs_diff(on(q, i))).max().unwrap_or(0).max(u32::from(p.0[3].abs_diff(q.0[3])));
        visible += u64::from(d > 40);
        total += u64::from(d);
    }
    let n = u64::from(a.width()) * u64::from(a.height());
    visible * 2000 <= n && total * 4 <= n
}

/// Renders at a size that shows detail without costing much.
pub fn proof(tree: &usvg::Tree) -> Result<RgbaImage> {
    let (w, h) = (tree.size().width(), tree.size().height());
    let scale = 512.0 / w.max(h);
    render(tree, ((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1))
}
