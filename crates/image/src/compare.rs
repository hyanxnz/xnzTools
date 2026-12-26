//! How different two images are, and where.

use crate::encode::fast_png;
use crate::info::decode_rgba;
use crate::resize;
use base64::Engine;
use image::{RgbImage, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("image.compare", Category::Image).accepting(&[FileKind::Image]));
    r.call("image.compare", |ctx, args| {
        let args: Args = serde_json::from_value(args).map_err(|e| Error::input(e.to_string()))?;
        serde_json::to_value(compare(ctx, &args)?).map_err(Error::internal)
    });
}

#[derive(Deserialize)]
struct Args {
    a: PathBuf,
    b: PathBuf,
    /// Differences up to this many levels (0 to 255) do not count as changed.
    #[serde(default)]
    tolerance: u8,
}

#[derive(Serialize)]
struct Size {
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct Comparison {
    a: Size,
    b: Size,
    same_size: bool,
    /// Same size and every visible pixel equal.
    identical: bool,
    /// The larger image was scaled down to the other's size before measuring.
    scaled: bool,
    #[serde(flatten)]
    measures: Option<Measures>,
}

#[derive(Serialize)]
struct Measures {
    /// Decibels; `null` when there is no difference at all.
    psnr: Option<f64>,
    ssim: f64,
    changed_pixels: u64,
    changed_ratio: f64,
    diff_png_base64: String,
}

const DIFF_SIDE: u32 = 1600;

fn compare(ctx: &CallCtx, args: &Args) -> Result<Comparison> {
    let mut a = decode_rgba(&args.a)?;
    ctx.cancel.check()?;
    (ctx.progress)(json!(0.3));
    let mut b = decode_rgba(&args.b)?;
    ctx.cancel.check()?;
    (ctx.progress)(json!(0.6));
    let size = |i: &RgbaImage| Size { width: i.width(), height: i.height() };
    let mut out = Comparison { a: size(&a), b: size(&b), same_size: false, identical: false, scaled: false, measures: None };
    out.same_size = a.dimensions() == b.dimensions();
    if !out.same_size {
        let ratio = |i: &RgbaImage| f64::from(i.width()) / f64::from(i.height());
        // Different proportions: lining the pixels up would measure the distortion, not the pictures.
        if (ratio(&a) / ratio(&b)).ln().abs() > 0.02 {
            return Ok(out);
        }
        out.scaled = true;
        let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
        a = resize::rgba(&a, w, h)?;
        b = resize::rgba(&b, w, h)?;
    }
    let (a, b) = (over_white(a), over_white(b));
    ctx.cancel.check()?;
    let measures = measure(&a, &b, args.tolerance)?;
    out.identical = out.same_size && measures.psnr.is_none();
    out.measures = Some(measures);
    Ok(out)
}

/// Transparent areas look like the page behind them, so hidden colors do not count.
fn over_white(img: RgbaImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let flat = img.as_raw().par_chunks_exact(4).flat_map_iter(|p| {
        let a = u32::from(p[3]);
        [p[0], p[1], p[2]].map(|c| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8)
    });
    RgbImage::from_raw(w, h, flat.collect()).unwrap_or_default()
}

fn luma(p: &[u8]) -> f64 {
    0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])
}

fn distance(p: &[u8], q: &[u8]) -> u8 {
    p.iter().zip(q).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

fn measure(a: &RgbImage, b: &RgbImage, tolerance: u8) -> Result<Measures> {
    let (pa, pb) = (a.as_raw(), b.as_raw());
    let pixels = u64::from(a.width()) * u64::from(a.height());
    let squares: u64 = pa.par_iter().zip(pb).with_min_len(1 << 16).map(|(x, y)| u64::from(x.abs_diff(*y)).pow(2)).sum();
    let changed = pa.par_chunks_exact(3).zip(pb.par_chunks_exact(3)).filter(|(p, q)| distance(p, q) > tolerance).count() as u64;
    let mse = squares as f64 / (pixels * 3) as f64;
    let digits = |v: f64, k: f64| (v * k).round() / k;
    Ok(Measures {
        psnr: (squares > 0).then(|| digits(10.0 * (255.0 * 255.0 / mse).log10(), 1e2)),
        ssim: if squares == 0 { 1.0 } else { digits(ssim(a, b), 1e5).min(0.99999) },
        changed_pixels: changed,
        changed_ratio: digits(changed as f64 / pixels as f64, 1e6),
        diff_png_base64: base64::engine::general_purpose::STANDARD.encode(diff_png(a, b, tolerance)?),
    })
}

/// Mean structural similarity of brightness over overlapping 8x8 windows (Wang et al., 2004).
fn ssim(a: &RgbImage, b: &RgbImage) -> f64 {
    let (w, h) = (a.width() as usize, a.height() as usize);
    let (ww, wh) = (w.min(8), h.min(8));
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let rows: Vec<usize> = (0..=h - wh).step_by(4).collect();
    let (sum, n) = rows
        .par_iter()
        .map(|&y| {
            let mut acc = (0.0, 0usize);
            for x in (0..=w - ww).step_by(4) {
                let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for row in y..y + wh {
                    let span = (row * w + x) * 3..(row * w + x + ww) * 3;
                    for (p, q) in a.as_raw()[span.clone()].as_chunks::<3>().0.iter().zip(b.as_raw()[span].as_chunks::<3>().0) {
                        let (p, q) = (luma(p), luma(q));
                        sa += p;
                        sb += q;
                        saa += p * p;
                        sbb += q * q;
                        sab += p * q;
                    }
                }
                let n = (ww * wh) as f64;
                let (ma, mb) = (sa / n, sb / n);
                let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
                acc.0 += (2.0 * ma * mb + c1) * (2.0 * cov + c2) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
                acc.1 += 1;
            }
            acc
        })
        .reduce(|| (0.0, 0), |x, y| (x.0 + y.0, x.1 + y.1));
    sum / n.max(1) as f64
}

/// Faded copy of the first image with changes in red. When it has to shrink, each pixel shows the largest
/// change of its block, so even a single changed pixel stays visible.
fn diff_png(a: &RgbImage, b: &RgbImage, tolerance: u8) -> Result<Vec<u8>> {
    let step = a.width().max(a.height()).div_ceil(DIFF_SIDE);
    let (w, h) = (a.width().div_ceil(step), a.height().div_ceil(step));
    let mut out = RgbImage::new(w, h);
    out.par_chunks_exact_mut(w as usize * 3).enumerate().for_each(|(oy, line)| {
        let y0 = oy as u32 * step;
        for (ox, px) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let x0 = ox as u32 * step;
            let (mut light, mut n, mut worst) = (0.0, 0.0, 0u8);
            for y in y0..(y0 + step).min(a.height()) {
                for x in x0..(x0 + step).min(a.width()) {
                    let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
                    light += luma(&p);
                    n += 1.0;
                    worst = worst.max(distance(&p, &q));
                }
            }
            let faded = 255.0 - (255.0 - light / f64::max(n, 1.0)) * 0.35;
            let mark = if worst > tolerance { 0.45 + 0.55 * (f64::from(worst) / 64.0).min(1.0) } else { 0.0 };
            for (c, target) in px.iter_mut().zip([225.0, 29.0, 72.0]) {
                *c = (faded + (target - faded) * mark).round() as u8;
            }
        }
    });
    fast_png(&out.into())
}
