//! What the desktop shell calls directly.

use super::*;
use crate::{decode_rgba, probe, thumbnail};

const SVG: &str =
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150"><path fill="#f60" d="M0 0h300v150H0z"/></svg>"##;

#[test]
fn probing_and_thumbnails() {
    let lab = Lab::new();
    let turned = lab.file("deitada.jpg", tag(jpeg(quadrants(1200, 800)), Some(exif(6)), None));
    let info = probe(&turned).unwrap();
    assert_eq!((info.width, info.height, info.format, info.animated, info.has_alpha), (800, 1200, "JPEG", false, false));
    let bytes = thumbnail(&turned, 200).unwrap();
    let img = open(&bytes);
    assert_eq!((img.width(), img.height()), (133, 200));
    assert_eq!(corners(&img), "yrgb");
    assert_eq!(corners(&decode_rgba(&turned).unwrap().into()), "yrgb");

    for f in [Format::Gif, Format::WebP, Format::Png] {
        let info = probe(&lab.file(&format!("filme.{}", f.ext()), movie(f, &[50, 50]))).unwrap();
        assert!(info.animated && (info.width, info.height) == (96, 64), "{f:?} {info:?}");
    }
    let bytes = thumbnail(&lab.save("a.png", &sticker(500).into()), 64).unwrap();
    assert_eq!((open(&bytes).width(), open(&bytes).to_rgba8().get_pixel(0, 0).0[3]), (64, 0));
    let svg = lab.file("a.svg", SVG);
    assert_eq!((probe(&svg).unwrap().width, probe(&svg).unwrap().format), (300, "SVG"));
    assert_eq!(open(&thumbnail(&svg, 100).unwrap()).height(), 50);
    assert_eq!(decode_rgba(&svg).unwrap().dimensions(), (300, 150));
    // Small pictures are not blown up.
    assert_eq!(open(&thumbnail(&lab.save("m.png", &photo(20, 10).into()), 256).unwrap()).width(), 20);
    for path in broken(&lab) {
        assert!(thumbnail(&path, 100).is_err() && decode_rgba(&path).is_err(), "{}", path.display());
        let _ = probe(&path);
    }
}

#[test]
fn large_files_are_probed_from_their_start() {
    let lab = Lab::new();
    let mut big = jpeg(photo(300, 200));
    big.resize(3 << 20, 0);
    let info = probe(&lab.file("grande.jpg", big)).unwrap();
    assert_eq!((info.width, info.height), (300, 200));
}

#[test]
#[cfg(windows)]
fn heic_photos_open() {
    let Some(heic) = crate::wic::encode_heic(&quadrants(640, 480)) else { return };
    let lab = Lab::new();
    // The wrong extension on purpose: content decides.
    let src = lab.file("IMG_0001.jpg", &heic);
    let info = probe(&src).unwrap();
    assert_eq!((info.width, info.height, info.format), (640, 480, "HEIC"));
    let small = open(&thumbnail(&src, 128).unwrap());
    assert_eq!((small.width(), small.height(), corners(&small).as_str()), (128, 96, "rgby"));
    assert_eq!(corners(&decode_rgba(&src).unwrap().into()), "rgby");
    let (_, jpg, _) = lab.run("image.convert", &src, serde_json::json!({"format": "jpg"}));
    assert_eq!(corners(&open(&jpg)), "rgby");
    println!("HEIC verified, {} bytes", heic.len());
}
