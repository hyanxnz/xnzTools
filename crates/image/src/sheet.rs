//! Several images into one: contact and sprite sheets, animations.

use crate::anim::{AnimSettings, AnimWriter};
use crate::encode::encode;
use crate::format::Format;
use crate::geometry::check_grid;
use crate::info::{probe, small};
use crate::{encode as enc, resize};
use image::{Rgba, RgbaImage, imageops};
use serde_json::{Map, json};
use std::path::{Path, PathBuf};
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use {Category::Image as C, FileKind::Image as I, FileKind::Svg};
    r.collect(
        ToolSpec::collect("image.sheet", C, &[I, Svg], Produces::Kind(I)).suffix("-sheet").params(vec![
            Param::select("mode", &["contact", "sprite"], "contact"),
            Param::int("columns", 0, 200, 0),
            Param::int("cell", 16, 4096, 320).unit("px").when("mode", &["contact"]),
            Param::int("gap", 0, 500, 16).unit("px"),
            Param::bool("transparent", false),
            Param::color("background", "#ffffff"),
            Param::bool("json", true).when("mode", &["sprite"]),
            Param::select("format", &["png", "jpg", "webp"], "png").advanced(),
        ]),
        sheet,
    );
    r.collect(
        ToolSpec::collect("image.animate", C, &[I, Svg], Produces::Kind(I)).suffix("-animation").min_inputs(2).params(vec![
            Param::select("format", &["gif", "webp", "apng"], "gif"),
            Param::int("duration", 20, 60_000, 500).unit("ms"),
            Param::bool("loop", true),
            Param::int("max_width", 0, 8000, 800).unit("px"),
            Param::int("quality", 1, 100, 80).when("format", &["gif", "webp"]).advanced(),
        ]),
        animate,
    );
}

fn sheet(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let sprite = p.str("mode") == "sprite";
    let sizes =
        inputs.iter().map(|i| probe(i).map(|s| (s.width, s.height)).map_err(|e| e.about(i))).collect::<Result<Vec<_>>>()?;
    let n = inputs.len() as u64;
    let columns = match p.u64("columns") {
        0 => (n as f64).sqrt().ceil() as u64,
        c => c.min(n),
    }
    .max(1);
    let rows = n.div_ceil(columns);
    let cell = p.u32("cell");
    let (cw, ch) = if sprite {
        (sizes.iter().map(|s| s.0).max().unwrap_or(1), sizes.iter().map(|s| s.1).max().unwrap_or(1))
    } else {
        // Cells as tall as the tallest picture needs, so landscape photos do not float in empty squares.
        let fitted = |s: &(u32, u32)| resize::fit_dims(s.0, s.1, cell, cell).1.min(s.1);
        (cell, sizes.iter().map(fitted).max().unwrap_or(cell))
    };
    let gap = p.u64("gap");
    let side = |count: u64, len: u32| count.saturating_mul(u64::from(len) + gap) + gap;
    let (w, h) = check_grid(side(columns, cw), side(rows, ch))?;
    let format = Format::from_ext(p.str("format")).unwrap_or(Format::Png);
    if w.max(h) > format.max_side() {
        return Err(crate::decode::too_large(format!(
            "{} images can have at most {} pixels per side",
            format.label(),
            format.max_side()
        )));
    }
    let _mem = ctx.reserve(u64::from(w) * u64::from(h) * 12);

    let background = p.rgba("background");
    let clear = p.bool("transparent") && format.supports_alpha();
    let mut canvas = RgbaImage::from_pixel(w, h, Rgba(if clear { [0; 4] } else { background }));
    let mut frames = Map::new();
    for (i, input) in inputs.iter().enumerate() {
        ctx.step(i, inputs.len() + 1)?;
        let (sw, sh) = sizes[i];
        let (iw, ih) = if sprite { (sw, sh) } else { resize::fit_dims(sw, sh, cell.min(sw), cell.min(sh)) };
        let img = resize::exact(&small(input, iw.max(ih), "lanczos").map_err(|e| e.about(input))?, iw, ih)?.into_rgba8();
        let at = |slot: u64, len: u32| (gap + slot * (u64::from(len) + gap)) as i64;
        let (mut x, mut y) = (at(i as u64 % columns, cw), at(i as u64 / columns, ch));
        if !sprite {
            x += i64::from(cw - iw.min(cw)) / 2;
            y += i64::from(ch - ih.min(ch)) / 2;
        }
        imageops::overlay(&mut canvas, &img, x, y);
        let frame = json!({"x": x, "y": y, "w": iw, "h": ih});
        let size = json!({"w": iw, "h": ih});
        // The layout of TexturePacker's "JSON hash", which game engines already read.
        let entry = json!({
            "frame": frame, "rotated": false, "trimmed": false,
            "spriteSourceSize": {"x": 0, "y": 0, "w": iw, "h": ih}, "sourceSize": size
        });
        frames.insert(free_name(&frames, input), entry);
    }
    let out = ctx.output(format.ext());
    std::fs::write(&out, encode(canvas.into(), format, enc::HIGH_QUALITY)?)?;
    if !(sprite && p.bool("json")) {
        return Ok(Outcome::file(out));
    }
    let image = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let map = json!({
        "frames": frames,
        "meta": {"app": "xnzTools", "image": image, "format": "RGBA8888", "size": {"w": w, "h": h}, "scale": "1"}
    });
    let json = ctx.output("json");
    std::fs::write(&json, format!("{map:#}\n"))?;
    Ok(Outcome::files(vec![out, json]))
}

/// File name, numbered when files from different folders share one.
fn free_name(taken: &Map<String, serde_json::Value>, path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut candidate = name.clone();
    let mut n = 2;
    while taken.contains_key(&candidate) {
        candidate = format!("{name} ({n})");
        n += 1;
    }
    candidate
}

fn animate(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let Some(first) = inputs.first() else { return Err(Error::input("no images")) };
    let first = probe(first)?;
    let max = p.u32("max_width");
    let (w, h) = resize::fit_dims(first.width, first.height, if max == 0 { 0 } else { max.min(first.width) }, 0);
    crate::decode::check_size(w, h)?;
    let _mem = ctx.reserve(u64::from(w) * u64::from(h) * 24);
    let format = match p.str("format") {
        "webp" => Format::WebP,
        "apng" => Format::Png,
        _ => Format::Gif,
    };
    let settings = AnimSettings::from_quality(p.int("quality") as u8);
    let mut out = AnimWriter::new(format, u32::from(!p.bool("loop")), inputs.len(), settings);
    for (i, input) in inputs.iter().enumerate() {
        ctx.step(i, inputs.len() + 1)?;
        // Pictures with other proportions are centered on transparency.
        let img = small(input, w.max(h), "lanczos").map_err(|e| e.about(input))?;
        out.push(resize::contain(&img, w, h, [0; 4])?, p.u32("duration"))?;
    }
    let path = ctx.output(format.ext());
    std::fs::write(&path, out.finish()?)?;
    Ok(Outcome::file(path))
}
