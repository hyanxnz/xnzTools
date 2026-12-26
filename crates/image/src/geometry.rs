//! Resize, crop, rotate, canvas and slices.

use crate::decode::{MAX_PIXELS, check_size, decode, too_large};
use crate::encode::{self, has_transparency};
use crate::resize::{self, POSITIONS, algorithm, anchor};
use crate::save::{Save, edit, output_path};
use image::{DynamicImage, Rgba, RgbaImage, imageops};
use std::path::Path;
use xnz_core::*;

const SIDE: i64 = 30_000;
const RATIOS: &[&str] = &["1:1", "4:5", "3:4", "2:3", "9:16", "4:3", "3:2", "16:9", "21:9"];

pub fn register(r: &mut Registry) {
    use {Category::Image as C, FileKind::Image as I, Produces::Same as S};
    let keep = || Param::bool("keep_metadata", true).advanced();
    r.each(
        ToolSpec::each("image.resize", C, &[I], S).suffix("-resized").live_preview().params(vec![
            Param::select("mode", &["fit", "cover", "exact", "percent"], "fit"),
            Param::int("width", 0, SIDE, 1920).unit("px").when("mode", &["fit", "cover", "exact"]),
            Param::int("height", 0, SIDE, 0).unit("px").when("mode", &["fit", "cover", "exact"]),
            Param::float("percent", 1.0, 1000.0, 1.0, 50.0).unit("%").when("mode", &["percent"]),
            Param::select("position", POSITIONS, "center").when("mode", &["cover"]),
            Param::bool("upscale", false).when("mode", &["fit"]),
            Param::select("filter", &["lanczos", "bicubic", "bilinear", "nearest"], "lanczos").advanced(),
            Param::int("quality", 1, 100, 90).advanced(),
            keep(),
        ]),
        resize_tool,
    );
    r.each(
        ToolSpec::each("image.crop", C, &[I], S).own_screen().suffix("-cropped").live_preview().params(vec![
            Param::select("mode", &["ratio", "area"], "ratio"),
            Param::select("ratio", RATIOS, "1:1").when("mode", &["ratio"]),
            Param::select("position", POSITIONS, "center").when("mode", &["ratio"]),
            Param::int("x", 0, 100_000, 0).unit("px").when("mode", &["area"]),
            Param::int("y", 0, 100_000, 0).unit("px").when("mode", &["area"]),
            Param::int("width", 0, 100_000, 0).unit("px").when("mode", &["area"]),
            Param::int("height", 0, 100_000, 0).unit("px").when("mode", &["area"]),
            keep(),
        ]),
        crop,
    );
    r.each(
        ToolSpec::each("image.rotate", C, &[I], S).suffix("-rotated").live_preview().params(vec![
            Param::select("turn", &["0", "90", "180", "270"], "90"),
            Param::bool("flip_horizontal", false),
            Param::bool("flip_vertical", false),
            Param::float("angle", -180.0, 180.0, 0.1, 0.0).unit("°"),
            Param::color("background", "#ffffff").advanced(),
            Param::bool("transparent", true).advanced(),
            keep(),
        ]),
        rotate,
    );
    r.each(
        ToolSpec::each("image.canvas", C, &[I], S).suffix("-canvas").live_preview().params(vec![
            Param::select("mode", &["ratio", "padding"], "ratio"),
            Param::select("ratio", RATIOS, "1:1").when("mode", &["ratio"]),
            Param::int("padding", 0, 10_000, 80).unit("px").when("mode", &["padding"]),
            Param::select("fill", &["color", "blur", "transparent"], "blur"),
            Param::color("color", "#ffffff").when("fill", &["color"]),
            Param::int("radius", 0, 50, 0).unit("%"),
            keep(),
        ]),
        canvas,
    );
    r.each(
        ToolSpec::each("image.slices", C, &[I], S).suffix("-slices").params(vec![
            Param::int("columns", 1, 50, 3),
            Param::int("rows", 1, 50, 1),
            Param::select("tile_ratio", &["original", "1:1", "4:5", "3:4"], "original"),
        ]),
        slices,
    );
}

/// `"16:9"` as a number.
pub fn ratio(text: &str) -> Option<f64> {
    let (a, b) = text.split_once(':')?;
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (a > 0.0 && b > 0.0).then_some(a / b)
}

fn resize_tool(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let mode = p.str("mode");
    let (w, h) = (p.u32("width"), p.u32("height"));
    if mode != "percent" && w == 0 && h == 0 {
        return Err(Error::param("width", "set a width, a height or both"));
    }
    let alg = algorithm(p.str("filter"));
    let mut untouched = false;
    let save = Save { quality: p.int("quality") as u8, keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    let out = edit(ctx, input, &save, |img| {
        let (iw, ih) = (img.width(), img.height());
        let auto = |img: DynamicImage, (w, h)| resize::with(&img, w, h, alg);
        match mode {
            "percent" => auto(img, resize::scaled(iw, ih, p.f64("percent") / 100.0)),
            // One free side has only one sensible reading: follow the proportions.
            "exact" | "cover" if w == 0 || h == 0 => auto(img, resize::fit_dims(iw, ih, w, h)),
            "exact" => auto(img, (w, h)),
            "cover" => resize::cover(&img, w, h, anchor(p.str("position")), alg),
            _ => {
                let (fw, fh) = resize::fit_dims(iw, ih, w, h);
                if fw >= iw && fh >= ih && !p.bool("upscale") {
                    untouched = true;
                    return Ok(img);
                }
                auto(img, (fw, fh))
            }
        }
    })?;
    if untouched {
        // Nothing to scale, so do not pay for another round of compression either.
        if let [path] = out.outputs.as_slice()
            && xnz_core::kind::ext_of(path) == xnz_core::kind::ext_of(input)
        {
            std::fs::copy(input, path)?;
        }
        return Ok(out.with_note(Note::new("already_small")));
    }
    Ok(out)
}

fn crop(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let save = Save { keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    edit(ctx, input, &save, |img| {
        let (iw, ih) = (img.width(), img.height());
        let (x, y, w, h) = if p.str("mode") == "area" {
            let (x, y) = (p.u32("x"), p.u32("y"));
            if x >= iw || y >= ih {
                return Err(Error::param(if x >= iw { "x" } else { "y" }, format!("outside the image, which is {iw}x{ih}")));
            }
            let side = |want: u32, room: u32| if want == 0 { room } else { want.min(room) };
            (x, y, side(p.u32("width"), iw - x), side(p.u32("height"), ih - y))
        } else {
            let want = ratio(p.str("ratio")).ok_or_else(|| Error::param("ratio", "not a ratio"))?;
            resize::crop_to_ratio(iw, ih, want, anchor(p.str("position")))
        };
        Ok(img.crop_imm(x, y, w, h))
    })
}

fn rotate(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let angle = p.f32("angle");
    let background = p.rgba("background");
    let transparent = p.bool("transparent") && angle != 0.0;
    let save = Save { background, transparent, keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    edit(ctx, input, &save, |mut img| {
        img = match p.str("turn") {
            "90" => img.rotate90(),
            "180" => img.rotate180(),
            "270" => img.rotate270(),
            _ => img,
        };
        if p.bool("flip_horizontal") {
            img = img.fliph();
        }
        if p.bool("flip_vertical") {
            img = img.flipv();
        }
        if angle == 0.0 {
            return Ok(img);
        }
        let fill = if transparent { [0; 4] } else { background };
        Ok(rotate_free(&img.into_rgba8(), angle, fill)?.into())
    })
}

/// Clockwise rotation by any angle on a canvas grown to fit, with bilinear sampling and smooth edges.
pub fn rotate_free(src: &RgbaImage, degrees: f32, background: [u8; 4]) -> Result<RgbaImage> {
    use rayon::prelude::*;
    let (w, h) = (f64::from(src.width()), f64::from(src.height()));
    let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
    // The epsilon keeps 90 degrees from gaining a pixel through rounding.
    let ow = (w * cos.abs() + h * sin.abs() - 1e-6).ceil().max(1.0) as u32;
    let oh = (w * sin.abs() + h * cos.abs() - 1e-6).ceil().max(1.0) as u32;
    check_size(ow, oh)?;
    let sample = |x: i64, y: i64| -> [f32; 4] {
        if x < 0 || y < 0 || x >= i64::from(src.width()) || y >= i64::from(src.height()) {
            return [0.0; 4];
        }
        let p = src.get_pixel(x as u32, y as u32).0;
        let a = f32::from(p[3]) / 255.0;
        [f32::from(p[0]) * a, f32::from(p[1]) * a, f32::from(p[2]) * a, a]
    };
    let bg = [f32::from(background[0]), f32::from(background[1]), f32::from(background[2]), f32::from(background[3]) / 255.0];
    let mut out = RgbaImage::new(ow, oh);
    let row = ow as usize * 4;
    out.par_chunks_mut(row).enumerate().for_each(|(y, line)| {
        let dy = y as f64 + 0.5 - f64::from(oh) / 2.0;
        for (x, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = x as f64 + 0.5 - f64::from(ow) / 2.0;
            let sx = dx * cos + dy * sin + w / 2.0 - 0.5;
            let sy = -dx * sin + dy * cos + h / 2.0 - 0.5;
            let (x0, y0) = (sx.floor(), sy.floor());
            let (fx, fy) = ((sx - x0) as f32, (sy - y0) as f32);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let (a, b, c, d) = (sample(x0, y0), sample(x0 + 1, y0), sample(x0, y0 + 1), sample(x0 + 1, y0 + 1));
            let mut v = [0.0f32; 4];
            for i in 0..4 {
                v[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
            }
            let rest = 1.0 - v[3];
            for i in 0..3 {
                v[i] += bg[i] * bg[3] * rest;
            }
            v[3] += bg[3] * rest;
            if v[3] > 0.0 {
                for i in 0..3 {
                    px[i] = (v[i] / v[3]).round().clamp(0.0, 255.0) as u8;
                }
                px[3] = (v[3] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    Ok(out)
}

fn canvas(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let fill = p.str("fill");
    let radius = p.f32("radius") / 100.0;
    let save =
        Save { transparent: fill == "transparent" || radius > 0.0, keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    edit(ctx, input, &save, |img| {
        let (iw, ih) = (img.width(), img.height());
        let (w, h) = if p.str("mode") == "padding" {
            let pad = p.u32("padding").saturating_mul(2);
            (iw.saturating_add(pad), ih.saturating_add(pad))
        } else {
            let want = ratio(p.str("ratio")).ok_or_else(|| Error::param("ratio", "not a ratio"))?;
            if f64::from(iw) / f64::from(ih) > want {
                (iw, ((f64::from(iw) / want).round() as u32).max(ih))
            } else {
                (((f64::from(ih) * want).round() as u32).max(iw), ih)
            }
        };
        check_size(w, h)?;
        let mut picture = img.into_rgba8();
        if radius > 0.0 {
            round_corners(&mut picture, radius);
        }
        let mut out = match fill {
            "blur" => blurred_backdrop(&picture, w, h)?,
            "color" => RgbaImage::from_pixel(w, h, Rgba(p.rgba("color"))),
            _ => RgbaImage::new(w, h),
        };
        imageops::overlay(&mut out, &picture, i64::from((w - iw) / 2), i64::from((h - ih) / 2));
        Ok(out.into())
    })
}

/// The picture itself, enlarged to cover the canvas and heavily blurred. Blurring a tiny copy and scaling it
/// up looks the same as blurring at full size, at a fraction of the cost.
fn blurred_backdrop(picture: &RgbaImage, w: u32, h: u32) -> Result<RgbaImage> {
    let src = encode::flatten(DynamicImage::from(picture.clone()), [128, 128, 128, 255]);
    let (sw, sh) = resize::fit_dims(w, h, 96, 96);
    let small = resize::cover(&src, sw, sh, (0.5, 0.5), algorithm("bilinear"))?;
    let soft = small.fast_blur(4.0);
    let mut big = resize::with(&soft, w, h, algorithm("bicubic"))?.into_rgba8();
    // Slightly darker than the picture, so the picture stands out.
    big.pixels_mut().for_each(|p| (0..3).for_each(|i| p.0[i] = (u16::from(p.0[i]) * 220 / 255) as u8));
    Ok(big)
}

/// Rounds the corners; `radius` is a fraction of the shorter side, 0.5 being a full circle.
pub fn round_corners(img: &mut RgbaImage, radius: f32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let r = (w.min(h) * radius.clamp(0.0, 0.5)).max(0.0);
    let (wi, hi) = img.dimensions();
    let edge = r.ceil() as u32;
    for (x, y, p) in img.enumerate_pixels_mut() {
        if (x >= edge && x < wi - edge.min(wi)) || (y >= edge && y < hi - edge.min(hi)) {
            continue;
        }
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let dx = (r - cx).max(cx - (w - r)).max(0.0);
        let dy = (r - cy).max(cy - (h - r)).max(0.0);
        let cover = (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
        p.0[3] = (f32::from(p.0[3]) * cover).round() as u8;
    }
}

fn slices(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (cols, rows) = (p.u32("columns").max(1), p.u32("rows").max(1));
    let (mut pic, src, _mem) = decode(ctx, input)?;
    if let Some(tile) = ratio(p.str("tile_ratio")) {
        let whole = tile * f64::from(cols) / f64::from(rows);
        let (x, y, w, h) = resize::crop_to_ratio(pic.img.width(), pic.img.height(), whole, (0.5, 0.5));
        pic.img = pic.img.crop_imm(x, y, w, h);
    }
    let (w, h) = (pic.img.width(), pic.img.height());
    if cols > w || rows > h {
        return Err(Error::param(if cols > w { "columns" } else { "rows" }, format!("the image is only {w}x{h}")));
    }
    let format = src.format.writable(has_transparency(&pic.img));
    let dir = ctx.output_dir("-slices")?;
    let ext = output_path(ctx, input, src.format, format).extension().unwrap_or_default().to_string_lossy().into_owned();
    // Cumulative cuts spread leftover pixels evenly and never lose or repeat one.
    let cut = |i: u32, n: u32, len: u32| (u64::from(i) * u64::from(len) / u64::from(n)) as u32;
    let total = (cols * rows) as usize;
    let mut files = Vec::with_capacity(total);
    for i in 0..total as u32 {
        ctx.step(i as usize, total)?;
        let (c, r) = (i % cols, i / cols);
        let (x0, x1, y0, y1) = (cut(c, cols, w), cut(c + 1, cols, w), cut(r, rows, h), cut(r + 1, rows, h));
        let tile = crate::decode::Picture { img: pic.img.crop_imm(x0, y0, x1 - x0, y1 - y0), icc: pic.icc.clone(), exif: None };
        let bytes = encode::prepare(tile, format, encode::WHITE, false)?
            .encode(encode::HIGH_QUALITY, crate::save::is_lossless_webp(&src))?;
        let path = dir.join(xnz_core::names::sanitize(&format!("{}-{:02}.{ext}", ctx.name(), i + 1)));
        std::fs::write(&path, bytes)?;
        files.push(path);
    }
    Ok(Outcome::files(files))
}

/// Guards sheets and other grids whose size comes from parameters.
pub fn check_grid(w: u64, h: u64) -> Result<(u32, u32)> {
    if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS {
        return Err(too_large(format!("the result would be {w}x{h}")));
    }
    Ok((w as u32, h as u32))
}
