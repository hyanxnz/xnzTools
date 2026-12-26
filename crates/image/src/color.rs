//! ICC profiles: keep them where the output format can carry them, convert to sRGB where it cannot.

use image::DynamicImage;
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

/// Drops profiles that cannot apply to decoded RGB data (CMYK, gray, damaged) and those that only restate
/// sRGB, which is what every viewer assumes anyway.
pub fn useful_icc(icc: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let icc = icc?;
    let profile = parse(&icc)?;
    (!is_srgb(&profile)).then_some(icc)
}

fn parse(icc: &[u8]) -> Option<ColorProfile> {
    // Colour space signature lives at a fixed offset; checking it first avoids parsing CMYK tables.
    if icc.get(16..20) != Some(b"RGB ".as_slice()) {
        return None;
    }
    ColorProfile::new_from_slice(icc).ok().filter(|p| p.color_space == DataColorSpace::Rgb)
}

fn is_srgb(p: &ColorProfile) -> bool {
    const STEPS: [u8; 5] = [0, 64, 128, 192, 255];
    let probe: Vec<u8> =
        STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.map(|b| [*r, *g, b]))).flatten().collect();
    let mut out = vec![0; probe.len()];
    p.create_transform_8bit(Layout::Rgb, &ColorProfile::new_srgb(), Layout::Rgb, TransformOptions::default())
        .and_then(|t| t.transform(&probe, &mut out))
        .is_ok_and(|()| probe.iter().zip(&out).all(|(a, b)| a.abs_diff(*b) <= 2))
}

/// Converts pixels to sRGB. An unusable profile leaves the pixels as they are.
pub fn to_srgb(img: DynamicImage, icc: &[u8]) -> DynamicImage {
    let Some(profile) = parse(icc) else { return img };
    let srgb = ColorProfile::new_srgb();
    let alpha = img.color().has_alpha();
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    let Ok(t) = profile.create_transform_8bit(layout, &srgb, layout, TransformOptions::default()) else { return img };
    let row_len = |w: u32| w as usize * layout.channels();
    let run = |raw: &[u8], w: u32| -> Option<Vec<u8>> {
        use rayon::prelude::*;
        let mut out = vec![0; raw.len()];
        let row = row_len(w).max(1);
        out.par_chunks_mut(row * 64).zip(raw.par_chunks(row * 64)).try_for_each(|(o, i)| t.transform(i, o)).ok()?;
        Some(out)
    };
    if alpha {
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        match run(&rgba, w).and_then(|v| image::RgbaImage::from_raw(w, h, v)) {
            Some(out) => out.into(),
            None => rgba.into(),
        }
    } else {
        let rgb = img.into_rgb8();
        let (w, h) = rgb.dimensions();
        match run(&rgb, w).and_then(|v| image::RgbImage::from_raw(w, h, v)) {
            Some(out) => out.into(),
            None => rgb.into(),
        }
    }
}

pub fn srgb_to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round() as u8
}

/// Oklab, for judging how different two colors look.
pub fn oklab([r, g, b]: [u8; 3]) -> [f32; 3] {
    let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}
