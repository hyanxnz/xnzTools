//! Text or logo over an image.

use crate::decode::decode_path;
use crate::geometry::rotate_free;
use crate::resize::{POSITIONS, anchor, fit_dims};
use crate::save::{Save, edit};
use crate::{resize, svg};
use image::{DynamicImage, RgbaImage, imageops};
use std::path::Path;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use {Category::Image as C, FileKind::Image as I};
    let mut positions = POSITIONS.to_vec();
    positions.push("tile");
    r.each(
        ToolSpec::each("image.watermark", C, &[I], Produces::Same).suffix("-watermark").live_preview().params(vec![
            Param::select("kind", &["text", "image"], "text"),
            Param::text("text", "").when("kind", &["text"]).required(),
            Param::file("image", &[I, FileKind::Svg]).when("kind", &["image"]).required(),
            Param::select("position", &positions, "bottom_right"),
            Param::int("size", 2, 100, 25).unit("%"),
            Param::int("opacity", 1, 100, 60).unit("%"),
            Param::int("margin", 0, 40, 3).unit("%").when("position", POSITIONS),
            Param::color("color", "#ffffff").when("kind", &["text"]),
            Param::bool("outline", true).when("kind", &["text"]).advanced(),
            Param::int("angle", -90, 90, -30).unit("°").when("position", &["tile"]).advanced(),
            Param::bool("keep_metadata", true).advanced(),
        ]),
        watermark,
    );
}

/// The mark before it is scaled to an image.
enum Mark {
    Text { text: String, style: svg::TextStyle },
    Picture(DynamicImage),
    Drawing(Box<resvg::usvg::Tree>),
}

impl Mark {
    fn from_params(p: &Params) -> Result<Self> {
        if p.str("kind") == "text" {
            let style = svg::TextStyle { color: p.rgba("color"), outline: p.bool("outline") };
            return Ok(Self::Text { text: p.str("text").trim().chars().take(500).collect(), style });
        }
        let path = Path::new(p.str("image"));
        if FileKind::detect(path) == FileKind::Svg {
            return Ok(Self::Drawing(Box::new(svg::load(path)?)));
        }
        Ok(Self::Picture(decode_path(path)?.into_srgb()))
    }

    fn draw(&self, max_w: u32, max_h: u32) -> Result<RgbaImage> {
        match self {
            Self::Text { text, style } => svg::text_image(text, max_w, max_h, style),
            Self::Picture(img) => {
                let (w, h) = fit_dims(img.width(), img.height(), max_w, max_h);
                Ok(resize::exact(img, w, h)?.into_rgba8())
            }
            Self::Drawing(tree) => {
                let (w, h) = svg::natural_size(tree);
                let (w, h) = fit_dims(w, h, max_w, max_h);
                svg::render(tree, w, h)
            }
        }
    }
}

fn watermark(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let mark = Mark::from_params(p)?;
    let tile = p.str("position") == "tile";
    let mut drawn: Option<RgbaImage> = None;
    let save = Save { keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    edit(ctx, input, &save, |img| {
        let mut img = img.into_rgba8();
        let (w, h) = img.dimensions();
        // Every frame of an animation has the same size, so one drawing serves all.
        if drawn.is_none() {
            let part = |side: u32, percent: f64| (f64::from(side) * percent / 100.0).round().max(1.0) as u32;
            let mut m = mark.draw(part(w, p.f64("size")), part(h, 90.0))?;
            if tile && p.int("angle") != 0 {
                m = rotate_free(&m, p.f32("angle"), [0; 4])?;
            }
            let opacity = p.int("opacity") as u16;
            m.pixels_mut().for_each(|px| px.0[3] = (u16::from(px.0[3]) * opacity / 100) as u8);
            drawn = Some(m);
        }
        let Some(mark) = &drawn else { return Ok(img.into()) };
        let (mw, mh) = (i64::from(mark.width()), i64::from(mark.height()));
        let (w, h) = (i64::from(w), i64::from(h));
        if !tile {
            let margin = (w.min(h) as f64 * p.f64("margin") / 100.0).round() as i64;
            let (ax, ay) = anchor(p.str("position"));
            let place = |side: i64, mark: i64, a: f64| margin + ((side - mark - 2 * margin) as f64 * a).round() as i64;
            imageops::overlay(&mut img, mark, place(w, mw, ax), place(h, mh, ay));
            return Ok(img.into());
        }
        // Generous gaps, with every other row shifted by half a step.
        let (dx, dy) = (mw + mw / 3 + 8, mh + mh / 3 + 8);
        for (row, y) in (-dy / 2..h).step_by(dy as usize).enumerate() {
            ctx.check()?;
            let shift = if row % 2 == 1 { dx / 2 } else { 0 };
            for x in (shift - dx..w).step_by(dx as usize) {
                imageops::overlay(&mut img, mark, x, y);
            }
        }
        Ok(img.into())
    })
}
