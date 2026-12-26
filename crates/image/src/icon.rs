//! Windows icons and website icon sets.

use crate::decode::{Source, decode_source, reserve};
use crate::encode::{self, encode, ico_from};
use crate::format::Format;
use crate::{resize, svg};
use image::{DynamicImage, RgbaImage};
use resvg::tiny_skia::Transform;
use std::path::Path;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use FileKind::{Image as I, Svg};
    r.each(
        ToolSpec::each("image.icon", Category::Image, &[I, Svg], Produces::Kind(I)).params(vec![
            Param::select("mode", &["ico", "web"], "ico"),
            Param::text("sizes", "16, 24, 32, 48, 64, 128, 256").when("mode", &["ico"]).advanced(),
            Param::text("site_name", "").when("mode", &["web"]),
            Param::color("background", "#ffffff").when("mode", &["web"]),
        ]),
        icon,
    );
}

enum Artwork {
    Pixels(DynamicImage),
    Drawing(Box<resvg::usvg::Tree>),
}

impl Artwork {
    /// Centered on a transparent square. Drawings are rendered at each size, so small ones stay crisp.
    fn at(&self, size: u32) -> Result<RgbaImage> {
        match self {
            Self::Pixels(img) => resize::contain(img, size, size, [0; 4]),
            Self::Drawing(tree) => {
                let (w, h) = (tree.size().width(), tree.size().height());
                let side = size as f32;
                let scale = side / w.max(h);
                let t = Transform::from_row(scale, 0.0, 0.0, scale, (side - w * scale) / 2.0, (side - h * scale) / 2.0);
                svg::render_with(tree, size, size, t)
            }
        }
    }
}

fn parse_sizes(text: &str) -> Result<Vec<u32>> {
    let bad = |s: &str| Error::param("sizes", format!("`{s}` is not a size from 8 to 256"));
    let parts = text.split([',', ';', ' ']).map(str::trim).filter(|s| !s.is_empty());
    let mut sizes =
        parts.map(|s| s.parse().ok().filter(|n| (8..=256).contains(n)).ok_or_else(|| bad(s))).collect::<Result<Vec<u32>>>()?;
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() { Err(bad(text)) } else { Ok(sizes) }
}

fn icon(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let web = p.str("mode") == "web";
    let sizes = if web { vec![] } else { parse_sizes(p.str("sizes"))? };
    let largest = if web { 512 } else { sizes.iter().copied().max().unwrap_or(256) };
    let mut native = u32::MAX;
    let mut _mem = None;
    let art = if FileKind::detect(input) == FileKind::Svg {
        Artwork::Drawing(Box::new(svg::load(input)?))
    } else {
        let src = Source::read(input)?;
        _mem = Some(reserve(ctx, &src));
        let img = decode_source(&src)?.into_srgb();
        native = img.width().max(img.height());
        // Working from a moderate size makes every later step cheap without costing detail.
        let (w, h) = resize::fit_dims(img.width(), img.height(), 1024.min(native), 1024.min(native));
        Artwork::Pixels(resize::exact(&img, w, h)?.into_rgba8().into())
    };
    ctx.step(1, 4)?;
    let out = if web {
        web_set(ctx, input, &art, p)?
    } else {
        let images = sizes.iter().map(|s| art.at(*s)).collect::<Result<Vec<_>>>()?;
        let path = ctx.output("ico");
        std::fs::write(&path, ico_from(&images)?)?;
        Outcome::file(path)
    };
    let small = native < largest;
    Ok(if small { out.with_note(Note::new("icon_source_small").arg("size", native).arg("wanted", largest)) } else { out })
}

fn web_set(ctx: &Ctx, input: &Path, art: &Artwork, p: &Params) -> Result<Outcome> {
    let background = p.rgba("background");
    let dir = ctx.output_dir("-icons")?;
    let mut files = vec![];
    let mut put = |name: &str, bytes: &[u8]| -> Result<()> {
        let path = dir.join(name);
        std::fs::write(&path, bytes)?;
        files.push(path);
        Ok(())
    };
    put("favicon.ico", &ico_from(&[art.at(16)?, art.at(32)?, art.at(48)?])?)?;
    let drawing = matches!(art, Artwork::Drawing(_));
    if drawing {
        put("icon.svg", svg::read_text(input)?.as_bytes())?;
    }
    let pngs = [
        ("favicon-16x16.png", 16),
        ("favicon-32x32.png", 32),
        ("apple-touch-icon.png", 180),
        ("icon-192.png", 192),
        ("icon-512.png", 512),
    ];
    for (i, (name, size)) in pngs.into_iter().enumerate() {
        ctx.step(i + 1, pngs.len() + 2)?;
        let mut img = DynamicImage::from(art.at(size)?);
        if size == 180 {
            // iOS paints transparent areas black.
            img = encode::flatten(img, background);
        }
        put(name, &encode(img, Format::Png, 100)?)?;
    }
    let typed = p.str("site_name").trim();
    let name = if typed.is_empty() { ctx.name() } else { typed };
    let [r, g, b, _] = background;
    let theme = format!("#{r:02x}{g:02x}{b:02x}");
    let manifest = serde_json::json!({
        "name": name,
        "short_name": name.chars().take(12).collect::<String>().trim_end(),
        "icons": [
            { "src": "/icon-192.png", "sizes": "192x192", "type": "image/png" },
            { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png" }
        ],
        "theme_color": theme,
        "background_color": theme,
        "display": "standalone"
    });
    put("site.webmanifest", format!("{manifest:#}\n").as_bytes())?;
    let svg_link = if drawing { "<link rel=\"icon\" href=\"/icon.svg\" type=\"image/svg+xml\">\n" } else { "" };
    let snippet = format!(
        "<!-- Copy the icons to the root of the site and these lines into <head>. -->\n\
         <link rel=\"icon\" href=\"/favicon.ico\" sizes=\"32x32\">\n\
         {svg_link}\
         <link rel=\"icon\" href=\"/favicon-32x32.png\" type=\"image/png\" sizes=\"32x32\">\n\
         <link rel=\"icon\" href=\"/favicon-16x16.png\" type=\"image/png\" sizes=\"16x16\">\n\
         <link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\n\
         <link rel=\"manifest\" href=\"/site.webmanifest\">\n\
         <meta name=\"theme-color\" content=\"{theme}\">\n"
    );
    put("head.html", snippet.as_bytes())?;
    Ok(Outcome::files(files))
}
