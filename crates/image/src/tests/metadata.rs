use super::*;
use crate::decode::decode_path;
use serde_json::json;

fn report(lab: &Lab, path: &Path) -> Value {
    lab.try_run("image.metadata", &[path], json!({})).unwrap().report.unwrap()
}

fn value<'a>(r: &'a Value, group: &str, label: &str) -> &'a str {
    let g =
        r["groups"].as_array().unwrap().iter().find(|g| g["key"] == group).unwrap_or_else(|| panic!("no group {group} in {r}"));
    let row = g["rows"].as_array().unwrap().iter().find(|x| x["label"] == label).unwrap_or_else(|| panic!("no {label} in {g}"));
    row["value"].as_str().unwrap()
}

#[test]
fn reads_what_the_camera_wrote() {
    let lab = Lab::new();
    for (name, bytes) in [("a.jpg", jpeg(photo(60, 40))), ("b.png", png(photo(60, 40)))] {
        let src = lab.file(name, tag(bytes, Some(exif(6)), Some(display_p3())));
        let r = report(&lab, &src);
        assert_eq!(value(&r, "file", "dimensions"), "40 × 60");
        assert_eq!(value(&r, "camera", "make"), "Câmera");
        assert_eq!(value(&r, "exposure", "exposure_time"), "1/250 s");
        assert_eq!(value(&r, "exposure", "aperture"), "f/2.8");
        assert!(value(&r, "file", "color_profile").contains("P3"));
        assert_eq!(r["gps"], json!({"lat": -23.55, "lon": -46.633333}));
        assert_eq!(r["warnings"], json!(["location", "serial"]));
    }
}

#[test]
fn shows_hidden_text_without_exploding() {
    let lab = Lab::new();
    let mut out = vec![];
    let mut e = ::png::Encoder::new(&mut out, 4, 4);
    e.set_color(::png::ColorType::Grayscale);
    e.add_text_chunk("parameters".into(), "a cat, masterpiece".into()).unwrap();
    e.add_ztxt_chunk("Bomb".into(), "x".repeat(20_000_000)).unwrap();
    e.add_itxt_chunk("Título".into(), "Olá, ação 日本".into()).unwrap_or(());
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[9; 16]).unwrap();
    w.finish().unwrap();
    let r = report(&lab, &lab.file("ia.png", out));
    assert_eq!(value(&r, "other", "parameters"), "a cat, masterpiece");
    assert_eq!(value(&r, "other", "Bomb").chars().count(), 4001);
    assert_eq!(r["warnings"], json!(["ai_prompt"]));
}

#[test]
fn stripping_leaves_pixels_untouched() {
    let lab = Lab::new();
    let webp = crate::encode::encode(quadrants(80, 48).into(), Format::WebP, 80).unwrap();
    for (name, bytes) in [("a.jpg", jpeg(quadrants(80, 48))), ("b.png", png(quadrants(80, 48))), ("c.webp", webp)] {
        let plain = open(&bytes);
        let src = lab.file(name, tag(bytes, Some(exif(6)), Some(display_p3())));
        let (path, clean, note) = lab.run("image.strip", &src, json!({}));
        assert_eq!(note, Some("metadata_removed_gps"), "{name}");
        // Same stored pixels, bit for bit.
        assert_eq!(difference(&open(&clean), &plain), 0.0, "{name}");
        let pic = decode_path(&path).unwrap();
        assert!(pic.icc.is_some(), "{name} lost its color profile");
        assert_eq!(corners(&pic.img), "yrgb", "{name} no longer stands upright");
        for secret in [&b"SN-998877"[..], b"Model X"] {
            assert!(!clean.windows(secret.len()).any(|w| w == secret), "{name}");
        }
        let r = report(&lab, &path);
        assert_eq!((r.get("gps"), &r["warnings"]), (None, &json!([])), "{name}");
        let (path, _, _) = lab.run("image.strip", &src, json!({"keep_profile": false}));
        assert!(decode_path(&path).unwrap().icc.is_none(), "{name}");
        // Nothing left to remove the second time.
        let again = lab.file(&format!("2{name}"), &clean);
        assert_eq!(lab.run("image.strip", &again, json!({})).2, Some("no_metadata"), "{name}");
    }
}

#[test]
fn jpeg_trailers_and_comments_go_away() {
    let lab = Lab::new();
    let bytes = jpeg(photo(64, 64));
    // A comment right after SOI, and a "motion photo" video after the end of the image.
    let mut dirty = vec![0xff, 0xd8, 0xff, 0xfe, 0, 10];
    dirty.extend_from_slice(b"SECRET!!");
    dirty.extend_from_slice(&bytes[2..]);
    dirty.extend_from_slice(b"....ftypmp42 pretend this is a video of my living room");
    let src = lab.file("motion.jpg", &dirty);
    let (_, clean, note) = lab.run("image.strip", &src, json!({}));
    assert_eq!(note, Some("metadata_removed"));
    assert!(clean.len() <= bytes.len());
    assert_eq!(&clean[clean.len() - 2..], [0xff, 0xd9]);
    assert_eq!(difference(&open(&clean), &open(&bytes)), 0.0);
}

#[test]
fn gif_comments_go_away_and_frames_stay() {
    let lab = Lab::new();
    let bytes = movie(Format::Gif, &[100, 200, 300]);
    let end = bytes.len() - 1;
    let dirty = [&bytes[..end], b"\x21\xfe\x06SECRET\x00", &bytes[end..]].concat();
    let src = lab.file("nota.gif", dirty);
    assert_eq!(value(&report(&lab, &src), "other", "Comment"), "SECRET");
    let (path, clean, note) = lab.run("image.strip", &src, json!({}));
    assert_eq!((clean, note), (bytes, Some("metadata_removed")));
    assert_eq!(frames(&path).len(), 3);
}

#[test]
fn broken_files_give_errors() {
    let lab = Lab::new();
    for path in broken(&lab) {
        lab.fails("image.metadata", &path, json!({}));
        lab.fails("image.strip", &path, json!({}));
    }
    // Cut or scrambled anywhere: an error or a result, never a crash.
    let good = tag(jpeg(photo(48, 48)), Some(exif(3)), Some(display_p3()));
    for i in 0..60 {
        let mut b = good.clone();
        let at = 2 + noise(i, 7) as usize % (b.len() - 2);
        b[at] ^= 0xff;
        if i % 2 == 0 {
            b.truncate(at + 1);
        }
        let src = lab.file("torta.jpg", b);
        let _ = lab.try_run("image.metadata", &[&src], json!({}));
        let _ = lab.try_run("image.strip", &[&src], json!({}));
    }
}
