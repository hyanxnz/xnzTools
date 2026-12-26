//! Dominant colors of an image.

use crate::color::oklab;
use crate::info::small;
use crate::quant::main_colors;
use quantette::deps::palette::Srgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("image.palette", Category::Design).accepting(&[FileKind::Image]));
    r.call("image.palette", |ctx, args| {
        let args: Args = serde_json::from_value(args).map_err(|e| Error::input(e.to_string()))?;
        let colors = palette(ctx, &args)?;
        serde_json::to_value(colors).map_err(Error::internal)
    });
}

#[derive(Deserialize)]
struct Args {
    path: PathBuf,
    #[serde(default = "default_count")]
    count: usize,
}

fn default_count() -> usize {
    6
}

#[derive(Serialize)]
struct Swatch {
    hex: String,
    /// Fraction of the visible pixels closest to this color.
    share: f64,
}

struct Cluster {
    rgb: [u8; 3],
    lab: [f32; 3],
    pixels: f32,
}

/// Closer than this in Oklab, two swatches look like the same color.
const DISTINCT: f32 = 0.06;

fn palette(ctx: &CallCtx, args: &Args) -> Result<Vec<Swatch>> {
    let count = args.count.clamp(1, 32);
    // Nearest-neighbor sampling keeps the exact colors of logos, where averaging would invent new ones.
    let img = small(&args.path, 512, "nearest")?.into_rgba8();
    ctx.cancel.check()?;
    let mut histogram: HashMap<[u8; 3], u32> = HashMap::new();
    let mut pixels = Vec::with_capacity(img.width() as usize * img.height() as usize);
    for p in img.pixels().filter(|p| p.0[3] >= 128) {
        let [r, g, b, _] = p.0;
        *histogram.entry([r, g, b]).or_default() += 1;
        pixels.push(Srgb::new(r, g, b));
    }
    if pixels.is_empty() {
        return Err(Error::input("every pixel is transparent"));
    }
    let start = if histogram.len() <= 64 { histogram.keys().copied().collect() } else { main_colors(&pixels, 48) };
    let colors: Vec<([u8; 3], [f32; 3], u32)> = histogram.into_iter().map(|(c, n)| (c, oklab(c), n)).collect();

    let mut clusters: Vec<Cluster> = start.into_iter().map(|rgb| Cluster { rgb, lab: oklab(rgb), pixels: 0.0 }).collect();
    for (_, lab, n) in &colors {
        if let Some(i) = closest(&clusters, lab) {
            clusters[i].pixels += *n as f32;
        }
    }
    clusters.retain(|c| c.pixels > 0.0);
    // Sorted first, so that equal inputs give equal results whatever order the hash map had.
    clusters.sort_by(|a, b| b.pixels.total_cmp(&a.pixels).then(a.rgb.cmp(&b.rgb)));
    merge(&mut clusters, count, pixels.len() as f32);

    // Final count against the surviving colors, replacing each by the exact color it mostly stands for.
    let mut members: Vec<(u32, [u8; 3], u32)> = clusters.iter().map(|c| (0, c.rgb, 0)).collect();
    for (rgb, lab, n) in &colors {
        if let Some(i) = closest(&clusters, lab) {
            let m = &mut members[i];
            m.0 += n;
            if (*n, *rgb) > (m.2, m.1) {
                (m.1, m.2) = (*rgb, *n);
            }
        }
    }
    let mut out: Vec<(u32, [u8; 3])> = members
        .iter()
        .zip(&clusters)
        .map(|((total, exact, n), c)| (*total, if n * 5 >= *total { *exact } else { c.rgb }))
        .filter(|(total, _)| *total > 0)
        .collect();
    out.sort_by(|a, b| b.cmp(a));
    let all = pixels.len() as f64;
    let swatch = |(n, [r, g, b]): (u32, [u8; 3])| Swatch {
        hex: format!("#{r:02x}{g:02x}{b:02x}"),
        share: (f64::from(n) / all * 1e4).round() / 1e4,
    };
    Ok(out.into_iter().map(swatch).collect())
}

fn distance(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt()
}

fn closest(clusters: &[Cluster], lab: &[f32; 3]) -> Option<usize> {
    let d = |c: &Cluster| distance(&c.lab, lab);
    (0..clusters.len()).min_by(|a, b| d(&clusters[*a]).total_cmp(&d(&clusters[*b])))
}

/// Joins the pair whose union is least noticeable until all are distinct and at most `count` remain. Size
/// matters less than difference, which lets a small but vivid accent survive.
fn merge(clusters: &mut Vec<Cluster>, count: usize, total: f32) {
    while clusters.len() > 1 {
        let mut best = (f32::MAX, 0.0, 0, 0);
        for i in 0..clusters.len() {
            for j in i + 1..clusters.len() {
                let d = distance(&clusters[i].lab, &clusters[j].lab);
                let share = clusters[i].pixels.min(clusters[j].pixels) / total;
                let cost = if d < DISTINCT { d * 1e-3 } else { d * d * share.sqrt() };
                if cost < best.0 {
                    best = (cost, d, i, j);
                }
            }
        }
        let (_, d, i, j) = best;
        if clusters.len() <= count && d >= DISTINCT {
            break;
        }
        let gone = clusters.remove(j);
        let kept = &mut clusters[i];
        if gone.pixels > kept.pixels {
            (kept.rgb, kept.lab) = (gone.rgb, gone.lab);
        }
        kept.pixels += gone.pixels;
    }
}
