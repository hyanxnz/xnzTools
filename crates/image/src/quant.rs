//! Reduces images to a palette, for GIF and small PNGs.

use image::RgbaImage;
use quantette::deps::palette::{Srgb, cast::ComponentsAs};
use quantette::dither::FloydSteinberg;
use quantette::{ImageRef, PaletteSize, Pipeline, QuantizeMethod};
use rayon::prelude::*;
use std::collections::HashMap;

pub struct Indexed {
    pub palette: Vec<[u8; 4]>,
    pub indices: Vec<u8>,
}

/// The image's own colors, if there are at most `max` of them.
pub fn exact(img: &RgbaImage, max: usize) -> Option<Indexed> {
    let mut seen: HashMap<[u8; 4], u8> = HashMap::with_capacity(256);
    let mut palette = vec![];
    let mut indices = Vec::with_capacity(img.width() as usize * img.height() as usize);
    let mut last = None;
    for p in img.pixels() {
        // Fully transparent pixels look alike whatever color they hide.
        let c = if p.0[3] == 0 { [0; 4] } else { p.0 };
        let i = match last {
            Some((k, i)) if k == c => i,
            _ => match seen.get(&c) {
                Some(i) => *i,
                None if palette.len() >= max.min(256) => return None,
                None => {
                    let i = palette.len() as u8;
                    palette.push(c);
                    seen.insert(c, i);
                    i
                }
            },
        };
        last = Some((c, i));
        indices.push(i);
    }
    Some(Indexed { palette, indices })
}

/// Best `colors`-entry version of the image, dithered. Exact when it already has few enough colors.
pub fn quantize(img: &RgbaImage, colors: usize) -> Indexed {
    let colors = colors.clamp(2, 256);
    if let Some(e) = exact(img, colors) {
        return e;
    }
    let soft = img.as_raw().par_chunks_exact(4).any(|p| p[3] != 0 && p[3] != 255);
    let holes = !soft && img.as_raw().par_chunks_exact(4).any(|p| p[3] == 0);
    match () {
        () if soft => quantize_rgba(img, colors),
        () if holes => quantize_cutout(img, colors),
        () => quantize_rgb(img, colors),
    }
}

/// Up to `n` colors that represent these pixels best.
pub fn main_colors(pixels: &[Srgb<u8>], n: usize) -> Vec<[u8; 3]> {
    let pipeline = Pipeline::new().palette_size(PaletteSize::from_usize_clamped(n)).quantize_method(QuantizeMethod::kmeans());
    let Ok(input) = pipeline.input_slice(pixels) else { return vec![] };
    input.output_srgb8_palette().into_iter().map(|c| [c.red, c.green, c.blue]).collect()
}

/// Every pixel fully visible or fully transparent, as in GIF.
fn quantize_cutout(img: &RgbaImage, colors: usize) -> Indexed {
    let visible: Vec<Srgb<u8>> =
        img.as_raw().par_chunks_exact(4).filter(|p| p[3] != 0).map(|p| Srgb::new(p[0], p[1], p[2])).collect();
    let mut palette = vec![[0; 4]];
    palette.extend(main_colors(&visible, colors - 1).into_iter().map(|[r, g, b]| [r, g, b, 255]));
    let space: Vec<[f32; 4]> = palette.iter().map(|p| to_space(*p)).collect();
    Indexed { indices: dither(img, &space), palette }
}

fn quantize_rgb(img: &RgbaImage, colors: usize) -> Indexed {
    let rgb: Vec<u8> = img.as_raw().par_chunks_exact(4).flat_map_iter(|p| [p[0], p[1], p[2]]).collect();
    let pixels: &[Srgb<u8>] = rgb.components_as();
    let Ok(view) = ImageRef::new(img.width(), img.height(), pixels) else { return quantize_rgba(img, colors) };
    let out = Pipeline::new()
        .palette_size(PaletteSize::from_usize_clamped(colors))
        .quantize_method(QuantizeMethod::kmeans())
        .ditherer(FloydSteinberg::with_error_diffusion(0.8))
        .parallel(true)
        .input_image(view)
        .output_srgb8_indexed_image();
    let (palette, indices) = out.into_parts();
    // It cannot separate colors that share a cell of its histogram, which leaves subtle images with far fewer
    // colors than they may have.
    if palette.len() * 4 < colors * 3 {
        return quantize_rgba(img, colors);
    }
    Indexed { palette: palette.into_iter().map(|c| [c.red, c.green, c.blue, 255]).collect(), indices }
}

/// Colors weighted by coverage plus alpha itself, so nearly invisible pixels do not steal palette entries
/// and soft shadows keep their gradient. `quantette` only handles opaque colors.
fn to_space(p: [u8; 4]) -> [f32; 4] {
    let a = f32::from(p[3]) / 255.0;
    [f32::from(p[0]) * a * 0.8, f32::from(p[1]) * a, f32::from(p[2]) * a * 0.6, f32::from(p[3])]
}

fn from_space(v: [f32; 4]) -> [u8; 4] {
    let a = (v[3] / 255.0).clamp(0.0, 1.0);
    if a < 1.0 / 512.0 {
        return [0; 4];
    }
    let c = |x: f32| (x / a).round().clamp(0.0, 255.0) as u8;
    [c(v[0] / 0.8), c(v[1]), c(v[2] / 0.6), v[3].round().clamp(0.0, 255.0) as u8]
}

fn dist(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

fn nearest(palette: &[[f32; 4]], v: &[f32; 4]) -> usize {
    let mut best = (f32::MAX, 0);
    for (i, p) in palette.iter().enumerate() {
        let d = dist(p, v);
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

fn quantize_rgba(img: &RgbaImage, colors: usize) -> Indexed {
    let palette = build_palette(img, colors);
    let space: Vec<[f32; 4]> = palette.iter().map(|p| to_space(*p)).collect();
    Indexed { indices: dither(img, &space), palette }
}

/// Median cut over a coarse histogram, refined with a few rounds of k-means.
fn build_palette(img: &RgbaImage, colors: usize) -> Vec<[u8; 4]> {
    let mut hist: HashMap<u32, ([f32; 4], f32)> = HashMap::new();
    let mut transparent = false;
    // Sampling a grid is plenty for the palette and keeps huge images quick.
    let step = ((img.len() / 4) / 2_000_000).max(1);
    for p in img.pixels().step_by(step) {
        if p.0[3] == 0 {
            transparent = true;
            continue;
        }
        let key = p.0.iter().fold(0u32, |k, c| (k << 6) | u32::from(c >> 2));
        let e = hist.entry(key).or_insert(([0.0; 4], 0.0));
        let v = to_space(p.0);
        e.0.iter_mut().zip(v).for_each(|(a, b)| *a += b);
        e.1 += 1.0;
    }
    let mut hist: Vec<_> = hist.into_iter().collect();
    // Hash order changes from run to run, and with it the rounding of every sum below.
    hist.sort_unstable_by_key(|(key, _)| *key);
    let points: Vec<([f32; 4], f32)> = hist.into_iter().map(|(_, (s, n))| (s.map(|x| x / n), n)).collect();
    let mut palette = if transparent { vec![[0; 4]] } else { vec![] };
    if points.is_empty() {
        palette.resize(palette.len().max(1), [0; 4]);
        return palette;
    }
    let mut centers = median_cut(points.clone(), colors - palette.len());
    for _ in 0..4 {
        let assigned: Vec<usize> = points.par_iter().map(|(v, _)| nearest(&centers, v)).collect();
        let mut sums = vec![([0.0f32; 4], 0.0f32); centers.len()];
        for ((v, n), i) in points.iter().zip(assigned) {
            sums[i].0.iter_mut().zip(v).for_each(|(s, x)| *s += x * n);
            sums[i].1 += n;
        }
        for (c, (s, n)) in centers.iter_mut().zip(sums) {
            if n > 0.0 {
                *c = s.map(|x| x / n);
            }
        }
    }
    palette.extend(centers.into_iter().map(from_space));
    palette
}

fn median_cut(points: Vec<([f32; 4], f32)>, colors: usize) -> Vec<[f32; 4]> {
    struct Cluster {
        points: Vec<([f32; 4], f32)>,
        mean: [f32; 4],
        axis: usize,
        score: f32,
    }
    fn cluster(points: Vec<([f32; 4], f32)>) -> Cluster {
        let total: f32 = points.iter().map(|p| p.1).sum();
        let mut mean = [0.0; 4];
        for (v, n) in &points {
            mean.iter_mut().zip(v).for_each(|(m, x)| *m += x * n / total);
        }
        let mut var = [0.0f32; 4];
        for (v, n) in &points {
            for i in 0..4 {
                var[i] += (v[i] - mean[i]).powi(2) * n;
            }
        }
        let axis = (0..4).max_by(|a, b| var[*a].total_cmp(&var[*b])).unwrap_or(0);
        let score = if points.len() > 1 { var[axis] } else { 0.0 };
        Cluster { points, mean, axis, score }
    }
    let mut boxes = vec![cluster(points)];
    while boxes.len() < colors.max(1) {
        let Some(i) = (0..boxes.len()).max_by(|a, b| boxes[*a].score.total_cmp(&boxes[*b].score)) else { break };
        if boxes[i].score <= 0.0 {
            break;
        }
        let Cluster { points, mean, axis, .. } = boxes.swap_remove(i);
        let (low, high): (Vec<_>, Vec<_>) = points.into_iter().partition(|(v, _)| v[axis] <= mean[axis]);
        if low.is_empty() || high.is_empty() {
            boxes.push(Cluster { score: 0.0, ..cluster(if low.is_empty() { high } else { low }) });
            continue;
        }
        boxes.push(cluster(low));
        boxes.push(cluster(high));
    }
    boxes.into_iter().map(|b| b.mean).collect()
}

/// Floyd-Steinberg over all four channels. Nearest-color lookups are cached by rounded color.
fn dither(img: &RgbaImage, palette: &[[f32; 4]]) -> Vec<u8> {
    let w = img.width() as usize;
    // One slot per hash, newest wins: a hash map would cost more than the searches it saves.
    let mut cache = vec![(u32::MAX, 0u8); 1 << 16];
    let mut out = Vec::with_capacity(w * img.height() as usize);
    let mut below = vec![[0.0f32; 4]; w + 2];
    for row in img.rows() {
        let mut current = std::mem::replace(&mut below, vec![[0.0; 4]; w + 2]);
        for (x, p) in row.enumerate() {
            let exact = to_space(p.0);
            let mut v = exact;
            // Never spread error into fully transparent areas: it would show up as speckles.
            if p.0[3] != 0 {
                v.iter_mut().zip(current[x + 1]).for_each(|(a, e)| *a += e.clamp(-24.0, 24.0));
            }
            let key = v.iter().fold(0u32, |k, c| (k << 7) | (c.clamp(0.0, 255.0) as u32 >> 1));
            let slot = &mut cache[(key.wrapping_mul(0x9E37_79B1) >> 16) as usize];
            if slot.0 != key {
                *slot = (key, nearest(palette, &v) as u8);
            }
            let i = slot.1;
            out.push(i);
            if p.0[3] == 0 {
                continue;
            }
            let c = palette.get(usize::from(i)).copied().unwrap_or(v);
            for ch in 0..4 {
                let e = (v[ch] - c[ch]) * 0.7;
                current[x + 2][ch] += e * 7.0 / 16.0;
                below[x][ch] += e * 3.0 / 16.0;
                below[x + 1][ch] += e * 5.0 / 16.0;
                below[x + 2][ch] += e * 1.0 / 16.0;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn mean_error(img: &RgbaImage, q: &Indexed) -> f64 {
        let sum: u64 = img
            .pixels()
            .zip(&q.indices)
            .map(|(p, i)| {
                let (a, b) = (to_space(p.0), to_space(q.palette[usize::from(*i)]));
                a.iter().zip(b).map(|(x, y)| (x - y).abs() as u64).sum::<u64>()
            })
            .sum();
        sum as f64 / q.indices.len() as f64
    }

    #[test]
    fn few_colors_stay_exact() {
        let img =
            RgbaImage::from_fn(40, 40, |x, y| Rgba([(x / 10 * 60) as u8, (y / 10 * 60) as u8, 7, if x < 5 { 0 } else { 255 }]));
        let q = quantize(&img, 64);
        assert!(q.palette.len() <= 17);
        for (p, i) in img.pixels().zip(&q.indices) {
            let got = q.palette[usize::from(*i)];
            assert!(got == p.0 || (got[3] == 0 && p.0[3] == 0));
        }
    }

    #[test]
    fn gradients_stay_close_with_and_without_alpha() {
        for alpha in [false, true] {
            let img = RgbaImage::from_fn(128, 128, |x, y| {
                Rgba([(x * 2) as u8, (y * 2) as u8, 128, if alpha { ((x + y) % 256) as u8 } else { 255 }])
            });
            let q = quantize(&img, 256);
            assert!(q.palette.len() <= 256 && q.indices.len() == 128 * 128);
            assert!(mean_error(&img, &q) < 24.0, "alpha {alpha}: {}", mean_error(&img, &q));
        }
    }
}
