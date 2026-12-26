use crate::decode::check_size;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, RgbaImage, imageops};
use xnz_core::{Error, Result};

/// Scales to exactly `w` x `h` with Lanczos.
pub fn exact(img: &DynamicImage, w: u32, h: u32) -> Result<DynamicImage> {
    with(img, w, h, ResizeAlg::Convolution(FilterType::Lanczos3))
}

pub fn algorithm(name: &str) -> ResizeAlg {
    match name {
        "nearest" => ResizeAlg::Nearest,
        "bilinear" => ResizeAlg::Convolution(FilterType::Bilinear),
        "bicubic" => ResizeAlg::Convolution(FilterType::CatmullRom),
        _ => ResizeAlg::Convolution(FilterType::Lanczos3),
    }
}

pub fn with(img: &DynamicImage, w: u32, h: u32, alg: ResizeAlg) -> Result<DynamicImage> {
    let (w, h) = (w.max(1), h.max(1));
    if (img.width(), img.height()) == (w, h) {
        return Ok(img.clone());
    }
    check_size(w, h)?;
    let mut out = DynamicImage::new(w, h, img.color());
    Resizer::new().resize(img, &mut out, &ResizeOptions::new().resize_alg(alg)).map_err(Error::internal)?;
    Ok(out)
}

/// Largest size with the same proportions inside `w` x `h`; zero means "no limit on this side".
pub fn fit_dims(iw: u32, ih: u32, w: u32, h: u32) -> (u32, u32) {
    let ratio = |limit: u32, side: u32| if limit == 0 { f64::INFINITY } else { f64::from(limit) / f64::from(side.max(1)) };
    let scale = ratio(w, iw).min(ratio(h, ih));
    if scale.is_infinite() { (iw, ih) } else { scaled(iw, ih, scale) }
}

pub fn scaled(iw: u32, ih: u32, scale: f64) -> (u32, u32) {
    let s = |v: u32| (f64::from(v) * scale).round().clamp(1.0, f64::from(u32::MAX)) as u32;
    (s(iw), s(ih))
}

/// Whole image centered on a `w` x `h` canvas.
pub fn contain(img: &DynamicImage, w: u32, h: u32, background: [u8; 4]) -> Result<RgbaImage> {
    check_size(w, h)?;
    let (fw, fh) = fit_dims(img.width(), img.height(), w, h);
    let scaled = exact(img, fw, fh)?.into_rgba8();
    if (fw, fh) == (w, h) && background[3] == 0 {
        return Ok(scaled);
    }
    let mut canvas = RgbaImage::from_pixel(w, h, image::Rgba(background));
    imageops::overlay(&mut canvas, &scaled, i64::from((w - fw) / 2), i64::from((h - fh) / 2));
    Ok(canvas)
}

/// Fills `w` x `h` completely, cutting off what does not fit around `anchor` (0..1 on each axis).
pub fn cover(img: &DynamicImage, w: u32, h: u32, anchor: (f64, f64), alg: ResizeAlg) -> Result<DynamicImage> {
    let (x, y, cw, ch) = crop_to_ratio(img.width(), img.height(), f64::from(w) / f64::from(h.max(1)), anchor);
    with(&img.crop_imm(x, y, cw, ch), w, h, alg)
}

/// Largest rectangle with the given width/height ratio inside an image, placed by `anchor`.
pub fn crop_to_ratio(iw: u32, ih: u32, ratio: f64, anchor: (f64, f64)) -> (u32, u32, u32, u32) {
    let (w, h) = if f64::from(iw) / f64::from(ih.max(1)) > ratio {
        (((f64::from(ih) * ratio).round() as u32).clamp(1, iw.max(1)), ih)
    } else {
        (iw, ((f64::from(iw) / ratio).round() as u32).clamp(1, ih.max(1)))
    };
    let place = |room: u32, a: f64| (f64::from(room) * a.clamp(0.0, 1.0)).round() as u32;
    (place(iw - w, anchor.0), place(ih - h, anchor.1), w, h)
}

/// Where a position option sits, as fractions of the free space.
pub fn anchor(position: &str) -> (f64, f64) {
    let x = if position.ends_with("left") {
        0.0
    } else if position.ends_with("right") {
        1.0
    } else {
        0.5
    };
    let y = if position.starts_with("top") {
        0.0
    } else if position.starts_with("bottom") {
        1.0
    } else {
        0.5
    };
    (x, y)
}

pub const POSITIONS: &[&str] =
    &["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];

/// Straight-alpha RGBA resize for buffers that are not a `DynamicImage` yet.
pub fn rgba(img: &RgbaImage, w: u32, h: u32) -> Result<RgbaImage> {
    let (w, h) = (w.max(1), h.max(1));
    if img.dimensions() == (w, h) {
        return Ok(img.clone());
    }
    check_size(w, h)?;
    let src = fast_image_resize::images::ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x4)
        .map_err(Error::internal)?;
    let mut dst = Image::new(w, h, PixelType::U8x4);
    Resizer::new().resize(&src, &mut dst, &ResizeOptions::new()).map_err(Error::internal)?;
    RgbaImage::from_raw(w, h, dst.into_vec()).ok_or_else(|| Error::internal("resized buffer has the wrong size"))
}
