use super::*;
use crate::decode::decode_path;
use serde_json::json;
use xnz_core::ErrorCode;

/// Decodes a result with the crate itself, or `None` when Windows lacks the codec for it.
fn read_back(path: &Path) -> Option<DynamicImage> {
    match decode_path(path) {
        Ok(p) => Some(p.into_srgb()),
        Err(e) if e.code == ErrorCode::Unsupported => None,
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

#[test]
fn every_format_keeps_the_picture() {
    let lab = Lab::new();
    let original = DynamicImage::from(photo(240, 160));
    let src = lab.save("foto.png", &original);
    for (format, limit) in [
        ("webp", 6.0),
        ("jpg", 6.0),
        ("png", 0.0),
        ("avif", 6.0),
        ("gif", 9.0),
        ("bmp", 0.0),
        ("tiff", 0.0),
        ("qoi", 0.0),
        ("tga", 0.0),
    ] {
        let (path, bytes, _) = lab.run("image.convert", &src, json!({ "format": format }));
        assert_eq!(path.extension().unwrap(), format);
        assert_eq!(Format::detect(&bytes, Path::new("x")).or(Format::from_ext(format)), Format::from_ext(format));
        let Some(back) = read_back(&path) else { continue };
        let d = difference(&original, &back);
        assert!(d <= limit, "{format}: {d}");
    }
    let (path, _, _) = lab.run("image.convert", &src, json!({"format": "webp", "lossless": true}));
    assert_eq!(difference(&original, &read_back(&path).unwrap()), 0.0);
}

#[test]
fn icons_hold_all_sizes() {
    let lab = Lab::new();
    let src = lab.save("logo.png", &sticker(300).into());
    let (_, bytes, _) = lab.run("image.convert", &src, json!({"format": "ico"}));
    assert_eq!(ico_sizes(&bytes), [16, 32, 48, 256]);
    assert_eq!(open(&bytes).width(), 256);
}

pub fn ico_sizes(b: &[u8]) -> Vec<u32> {
    let n = u16::from_le_bytes([b[4], b[5]]) as usize;
    (0..n).map(|i| if b[6 + i * 16] == 0 { 256 } else { u32::from(b[6 + i * 16]) }).collect()
}

#[test]
fn transparency_survives_or_gets_the_background() {
    let lab = Lab::new();
    let art = sticker(120);
    let src = lab.save("adesivo.png", &art.clone().into());
    let (_, jpg, _) = lab.run("image.convert", &src, json!({"format": "jpg", "background": "#00ff00"}));
    let p = open(&jpg).to_rgb8().get_pixel(1, 1).0;
    assert!(p[0] < 12 && p[1] > 243 && p[2] < 12, "{p:?}");
    for format in ["webp", "png", "tiff", "qoi", "tga", "gif", "avif"] {
        let (path, _, _) = lab.run("image.convert", &src, json!({ "format": format }));
        let Some(back) = read_back(&path) else { continue };
        let back = back.to_rgba8();
        assert!(back.get_pixel(1, 1).0[3] < 8, "{format}");
        assert!(back.get_pixel(60, 60).0[3] > 247, "{format}");
    }
}

#[test]
fn orientation_is_applied_once() {
    let lab = Lab::new();
    // Orientation 6: stored lying on its side, must be turned 90 degrees clockwise to display.
    let src = lab.file("deitada.jpg", tag(jpeg(quadrants(120, 80)), Some(exif(6)), None));
    for format in ["jpg", "png", "webp", "bmp"] {
        let (path, bytes, _) = lab.run("image.convert", &src, json!({ "format": format }));
        let back = decode_path(&path).unwrap();
        assert_eq!((back.img.width(), back.img.height()), (80, 120), "{format}");
        assert_eq!(corners(&back.img), "yrgb", "{format}");
        // Decoding without our orientation handling must show the same: the tag is gone, the camera stays.
        assert_eq!(corners(&open(&bytes)), "yrgb", "{format}");
        if format != "bmp" {
            let e = crate::exifdata::parse(&back.exif.unwrap()).unwrap();
            assert!(e.get_field(::exif::Tag::Model, ::exif::In::PRIMARY).is_some(), "{format}");
        }
        let (path, _, _) = lab.run("image.convert", &src, json!({"format": format, "keep_metadata": false}));
        assert!(decode_path(&path).unwrap().exif.is_none(), "{format}");
    }
}

#[test]
fn color_profiles_are_kept_or_applied() {
    let lab = Lab::new();
    let red = RgbImage::from_pixel(64, 64, Rgb([200, 60, 40]));
    let src = lab.file("p3.png", tag(png(red), None, Some(display_p3())));
    for format in ["jpg", "webp", "png"] {
        let (path, _, _) = lab.run("image.convert", &src, json!({ "format": format }));
        assert!(decode_path(&path).unwrap().icc.is_some(), "{format} lost the profile");
    }
    // BMP cannot carry one, so the numbers themselves must change: this red is more vivid in sRGB terms.
    let (_, bmp, _) = lab.run("image.convert", &src, json!({"format": "bmp"}));
    let p = open(&bmp).to_rgb8().get_pixel(5, 5).0;
    assert!(p[0] > 210 && p[1] < 55, "{p:?}");
}

#[test]
fn animations_convert_with_their_timing() {
    let lab = Lab::new();
    let durations = [100, 250, 40, 1000];
    for (from, to) in
        [(Format::Gif, "webp"), (Format::WebP, "gif"), (Format::Png, "gif"), (Format::Gif, "png"), (Format::WebP, "png")]
    {
        let src = lab.file(&format!("filme.{}", from.ext()), movie(from, &durations));
        let (path, _, note) = lab.run("image.convert", &src, json!({"format": to}));
        assert_eq!(note, None);
        let got = frames(&path);
        assert_eq!(got.iter().map(|f| f.1).collect::<Vec<_>>(), durations, "{from:?} to {to}");
        for (i, (f, _)) in got.iter().enumerate() {
            let d = difference(&f.clone().into(), &movie_frame(i as u32).into());
            assert!(d < 4.0, "{from:?} to {to}, frame {i}: {d}");
        }
    }
    let src = lab.file("filme.gif", movie(Format::Gif, &durations));
    let (_, bytes, note) = lab.run("image.convert", &src, json!({"format": "jpg"}));
    assert_eq!((note, open(&bytes).width()), (Some("first_frame_only"), 96));
}

#[test]
fn compressing_never_grows_a_file() {
    let lab = Lab::new();
    let big = lab.file("grande.jpg", jpeg(photo(600, 400)));
    let (_, small, note) = lab.run("image.compress", &big, json!({}));
    assert!(small.len() < std::fs::metadata(&big).unwrap().len() as usize && note.is_none());
    assert!(difference(&open(&small), &DynamicImage::from(photo(600, 400))) < 7.0);

    // Already compressed harder than the tool would.
    let tight = crate::encode::encode(photo(600, 400).into(), Format::Jpeg, 20).unwrap();
    let src = lab.file("apertada.jpg", &tight);
    let (_, same, note) = lab.run("image.compress", &src, json!({}));
    assert_eq!((same == tight, note), (true, Some("already_optimal")));

    // Metadata goes away by default, and the picture still stands upright.
    let src = lab.file("deitada.jpg", tag(jpeg(quadrants(240, 160)), Some(exif(8)), None));
    let (path, _, _) = lab.run("image.compress", &src, json!({}));
    let back = decode_path(&path).unwrap();
    assert_eq!((back.img.width(), back.exif), (160, None));
}

#[test]
fn png_is_reduced_to_a_palette_or_repacked() {
    let lab = Lab::new();
    let original = photo(300, 200);
    let src = lab.save("foto.png", &original.clone().into());
    let before = std::fs::metadata(&src).unwrap().len() as usize;
    let (path, lossy, _) = lab.run("image.compress", &src, json!({}));
    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(lossy[25], 3, "indexed color");
    assert!(lossy.len() * 2 < before, "{} of {before}", lossy.len());
    assert!(difference(&open(&lossy), &original.clone().into()) < 6.0);

    let sloppy = lab.file("frouxa.png", crate::encode::fast_png(&original.clone().into()).unwrap());
    let (_, exact, _) = lab.run("image.compress", &sloppy, json!({"png_lossless": true}));
    assert_eq!(difference(&open(&exact), &original.into()), 0.0);
}

#[test]
fn target_size_is_respected() {
    let lab = Lab::new();
    let src = lab.file("foto.jpg", jpeg(photo(1200, 800)));
    for (format, max) in [("original", 60_000), ("webp", 40_000), ("jpg", 20_000), ("original", 6_000)] {
        let (path, bytes, _) = lab.run("image.compress", &src, json!({"mode": "max_size", "max_size": max, "format": format}));
        assert!(bytes.len() <= max, "{format}: {} > {max}", bytes.len());
        assert!(bytes.len() * 2 > max, "{format}: {} wastes most of {max}", bytes.len());
        assert!(decode_path(&path).is_ok());
    }
    let png_src = lab.save("foto.png", &photo(500, 400).into());
    let (_, bytes, note) = lab.run("image.compress", &png_src, json!({"mode": "max_size", "max_size": 30_000}));
    assert!(bytes.len() <= 30_000 && note == Some("resized_to_fit"));
    let e = lab.fails("image.compress", &src, json!({"mode": "max_size", "max_size": 3000, "allow_resize": false}));
    assert_eq!(e.code, ErrorCode::Unreachable);
    let e = lab.fails("image.compress", &src, json!({"mode": "max_size", "max_size": 20}));
    assert_eq!(e.code, ErrorCode::Unreachable);
    let (_, bytes, note) = lab.run("image.compress", &src, json!({"mode": "max_size", "max_size": 50_000_000}));
    assert_eq!((bytes == std::fs::read(&src).unwrap(), note), (true, Some("already_fits")));
}

#[test]
fn animated_gif_shrinks_with_all_frames() {
    let lab = Lab::new();
    let mut w = AnimWriter::new(Format::Gif, 0, 6, AnimSettings::high());
    for i in 0..6 {
        let mut f = DynamicImage::from(photo(200, 120)).into_rgba8();
        image::imageops::overlay(&mut f, &movie_frame(i), i64::from(i) * 10, 30);
        w.push(f, 80).unwrap();
    }
    let src = lab.file("festa.gif", w.finish().unwrap());
    let before = std::fs::metadata(&src).unwrap().len();
    let (path, bytes, _) = lab.run("image.compress", &src, json!({"quality": 40}));
    assert!((bytes.len() as u64) < before * 8 / 10, "{} of {before}", bytes.len());
    assert_eq!(frames(&path).len(), 6);
    let (path, bytes, _) = lab.run("image.compress", &src, json!({"mode": "max_size", "max_size": before / 3}));
    assert!(bytes.len() as u64 <= before / 3);
    assert_eq!(frames(&path).len(), 6);
}

/// Adds a "turn 90 degrees clockwise" property to a single-image AVIF, the way phones mark theirs.
#[cfg(windows)]
fn with_irot(avif: &[u8]) -> Vec<u8> {
    let at = |b: &[u8], name: &[u8]| b.windows(4).position(|w| w == name).unwrap() - 4;
    let get = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    let mut b = avif.to_vec();
    let grow = |b: &mut Vec<u8>, i: usize, n: u32| {
        let v = get(b, i) + n;
        b[i..i + 4].copy_from_slice(&v.to_be_bytes());
    };
    let (ipco, ipma, mdat) = (at(&b, b"ipco"), at(&b, b"ipma"), at(&b, b"mdat"));
    let index = 0x80 | (b[ipma + 18] + 1);
    b[ipma + 18] += 1;
    b.insert(ipma + get(&b, ipma) as usize, index);
    grow(&mut b, ipma, 1);
    b.splice(ipma..ipma, *b"\0\0\0\x09irot\x03");
    grow(&mut b, ipco, 9);
    for name in [b"iprp", b"meta"] {
        let i = at(&b, name);
        grow(&mut b, i, 10);
    }
    let offset = b.windows(4).position(|w| w == (mdat as u32 + 8).to_be_bytes()).unwrap();
    grow(&mut b, offset, 10);
    b
}

#[test]
#[cfg(windows)]
fn phone_formats_stand_upright() {
    let lab = Lab::new();
    let plain = crate::encode::encode(quadrants(120, 80).into(), Format::Avif, 80).unwrap();
    let src = lab.file("foto.avif", with_irot(&plain));
    let Some(img) = read_back(&src) else { return };
    assert_eq!((img.width(), img.height(), corners(&img).as_str()), (80, 120, "yrgb"));
    let info = crate::probe(&src).unwrap();
    assert_eq!((info.width, info.height, info.has_alpha), (80, 120, false));
    let (path, bytes, note) = lab.run("image.convert", &src, json!({"format": "jpg"}));
    assert_eq!((path.extension().unwrap().to_str(), corners(&open(&bytes)).as_str(), note), (Some("jpg"), "yrgb", None));

    // Damage in the container never crashes the parser.
    let good = crate::encode::encode(sticker(40).into(), Format::Avif, 80).unwrap();
    assert!(crate::heif::alpha_as_main(&good).is_some());
    for i in 0..3000 {
        let mut b = good.clone();
        b[noise(i, 1) as usize % 380] = noise(i, 2) as u8;
        let _ = crate::heif::alpha_as_main(&b);
        let _ = crate::heif::alpha_as_main(&b[..noise(i, 3) as usize % 380]);
    }
}

#[test]
fn broken_files_give_errors() {
    let lab = Lab::new();
    for path in broken(&lab) {
        for tool in ["image.convert", "image.compress"] {
            let e = lab.fails(tool, &path, json!({}));
            assert!(
                matches!(e.code, ErrorCode::Corrupt | ErrorCode::Unsupported | ErrorCode::TooLarge),
                "{tool} {}: {e}",
                path.display()
            );
        }
    }
    let e = lab.fails("image.convert", &lab.path("nada.png"), json!({}));
    assert_eq!(e.code, ErrorCode::NotFound);
}
