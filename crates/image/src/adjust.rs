//! Light, color, sharpness and color-vision simulation.

use crate::color::{linear_to_srgb, srgb_to_linear};
use crate::save::{Save, edit};
use image::{DynamicImage, RgbaImage};
use rayon::prelude::*;
use std::path::Path;
use xnz_core::*;

pub fn register(r: &mut Registry) {
    use {Category as C, FileKind::Image as I};
    r.each(
        ToolSpec::each("image.adjust", C::Image, &[I], Produces::Same).suffix("-adjusted").live_preview().params(vec![
            Param::int("brightness", -100, 100, 0),
            Param::int("contrast", -100, 100, 0),
            Param::int("saturation", -100, 100, 0),
            Param::int("sharpness", 0, 100, 0),
            Param::int("blur", 0, 100, 0),
            Param::select("effect", &["none", "grayscale", "sepia", "invert"], "none"),
            Param::float("gamma", 0.1, 5.0, 0.05, 1.0).advanced(),
            Param::bool("keep_metadata", true).advanced(),
        ]),
        adjust,
    );
    r.each(
        ToolSpec::each("image.colorblind", C::Design, &[I], Produces::Same).suffix("-colorblind").live_preview().params(vec![
            Param::select("vision", &["deuteranopia", "protanopia", "tritanopia", "achromatopsia"], "deuteranopia"),
        ]),
        colorblind,
    );
}

fn adjust(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let v = |key: &str| p.f32(key) / 100.0;
    let (brightness, contrast, saturation, sharpness, blur) =
        (v("brightness"), v("contrast"), v("saturation"), v("sharpness"), v("blur"));
    let gamma = p.f32("gamma").max(0.01);
    let effect = p.str("effect");

    // Full contrast stops just short of a two-color image.
    let slope = ((contrast * 0.95 + 1.0) * std::f32::consts::FRAC_PI_4).tan();
    let tone: Vec<f32> = (0..256)
        .map(|i| {
            let x = (i as f32 / 255.0).powf(1.0 / gamma);
            ((x - 0.5) * slope + 0.5 + brightness * 0.5) * 255.0
        })
        .collect();
    let colors = multiply(&effect_matrix(effect), &saturation_matrix(1.0 + saturation));
    let recolor = brightness != 0.0 || contrast != 0.0 || saturation != 0.0 || gamma != 1.0 || effect != "none";
    if !recolor && sharpness == 0.0 && blur == 0.0 {
        crate::info::probe(input)?;
        let out = ctx.output(&xnz_core::kind::ext_of(input));
        std::fs::copy(input, &out)?;
        return Ok(Outcome::file(out).with_note(Note::new("no_changes")));
    }

    let save = Save { keep_metadata: p.bool("keep_metadata"), ..Default::default() };
    edit(ctx, input, &save, |img| {
        let mut img = img.into_rgba8();
        if recolor {
            each_pixel(&mut img, |[r, g, b]| {
                let t = [tone[usize::from(r)], tone[usize::from(g)], tone[usize::from(b)]].map(|v| v.clamp(0.0, 255.0));
                let mut out = apply(&colors, t);
                if effect == "invert" {
                    out = out.map(|v| 255.0 - v);
                }
                out.map(|v| v.round().clamp(0.0, 255.0) as u8)
            });
        }
        // Relative to the image, so a preview and the full-size result look alike.
        let long = img.width().max(img.height()) as f32;
        if blur > 0.0 {
            img = soften(img, (long * 0.03 * blur * blur).max(0.3));
        }
        if sharpness > 0.0 {
            let soft = soften(img.clone(), (long / 1800.0).clamp(0.6, 4.0));
            let amount = sharpness * 1.8;
            img.as_mut().par_chunks_exact_mut(4).zip(soft.as_raw().par_chunks_exact(4)).for_each(|(p, s)| {
                for i in 0..3 {
                    let (v, s) = (f32::from(p[i]), f32::from(s[i]));
                    p[i] = (v + (v - s) * amount).round().clamp(0.0, 255.0) as u8;
                }
            });
        }
        Ok(img.into())
    })
}

/// Gaussian-like blur in which transparent pixels do not bleed their hidden color.
fn soften(img: RgbaImage, sigma: f32) -> RgbaImage {
    if img.as_raw().par_chunks_exact(4).all(|p| p[3] == 255) {
        return DynamicImage::from(img).fast_blur(sigma).into_rgba8();
    }
    let mut img = img;
    img.as_mut().par_chunks_exact_mut(4).for_each(|p| {
        let a = u16::from(p[3]);
        p[..3].iter_mut().for_each(|c| *c = ((u16::from(*c) * a + 127) / 255) as u8);
    });
    let mut out = DynamicImage::from(img).fast_blur(sigma).into_rgba8();
    out.as_mut().par_chunks_exact_mut(4).for_each(|p| {
        let a = u32::from(p[3]).max(1);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8);
    });
    out
}

type Matrix = [[f32; 3]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const LUMA: [f32; 3] = [0.299, 0.587, 0.114];

fn saturation_matrix(s: f32) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| LUMA[c] * (1.0 - s) + if r == c { s } else { 0.0 }))
}

fn effect_matrix(effect: &str) -> Matrix {
    match effect {
        "grayscale" => [LUMA; 3],
        "sepia" => [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]],
        _ => IDENTITY,
    }
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: &Matrix, [r, g, b]: [f32; 3]) -> [f32; 3] {
    m.map(|k| k[0] * r + k[1] * g + k[2] * b)
}

fn each_pixel(img: &mut RgbaImage, f: impl Fn([u8; 3]) -> [u8; 3] + Sync) {
    img.as_mut().par_chunks_mut(4 * 1024).for_each(|run| {
        // Neighbors often repeat; screenshots and logos skip nearly all the math.
        let mut last = ([0u8; 3], f([0; 3]));
        for p in run.as_chunks_mut::<4>().0 {
            let c = [p[0], p[1], p[2]];
            if c != last.0 {
                last = (c, f(c));
            }
            p[..3].copy_from_slice(&last.1);
        }
    });
}

/// Machado, Oliveira & Fernandes, "A Physiologically-based Model for Simulation of Color Vision Deficiency"
/// (2009), complete absence of one cone type. Defined on linear RGB.
fn vision_matrix(vision: &str) -> Matrix {
    match vision {
        "protanopia" => [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
        "tritanopia" => [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
        "achromatopsia" => [[0.2126, 0.7152, 0.0722]; 3],
        _ => [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    }
}

fn colorblind(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let m = vision_matrix(p.str("vision"));
    let linear: Vec<f32> = (0..=255).map(srgb_to_linear).collect();
    edit(ctx, input, &Save { srgb: true, ..Default::default() }, |img| {
        let mut img = img.into_rgba8();
        each_pixel(&mut img, |c| apply(&m, c.map(|v| linear[usize::from(v)])).map(linear_to_srgb));
        Ok(img.into())
    })
}
