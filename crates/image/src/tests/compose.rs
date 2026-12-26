//! Watermark, sheet, animation, icon and platform sizes.

use super::convert::ico_sizes;
use super::*;
use crate::platform::PLATFORMS;
use serde_json::json;
use xnz_core::ErrorCode;

#[test]
fn watermark_lands_where_asked() {
    let lab = Lab::new();
    let base = RgbImage::from_pixel(400, 300, Rgb([40, 90, 160]));
    let src = lab.save("céu.png", &base.clone().into());
    let changed = |p: Value| -> Vec<(u32, u32)> {
        let img = open(&lab.run("image.watermark", &src, p).1).to_rgb8();
        assert_eq!(img.dimensions(), (400, 300));
        img.enumerate_pixels().filter(|(_, _, p)| p.0 != [40, 90, 160]).map(|(x, y, _)| (x, y)).collect()
    };
    let br = changed(json!({"text": "© João Ação"}));
    assert!(br.len() > 100 && br.iter().all(|(x, y)| *x > 250 && *y > 230), "{:?}", br.first());
    let tl = changed(json!({"text": "Olá", "position": "top_left"}));
    assert!(!tl.is_empty() && tl.iter().all(|(x, y)| *x < 150 && *y < 150));
    let tiled = changed(json!({"text": "Olá", "position": "tile"}));
    for (qx, qy) in [(0, 0), (200, 0), (0, 150), (200, 150)] {
        assert!(tiled.iter().any(|(x, y)| (qx..qx + 200).contains(x) && (qy..qy + 150).contains(y)));
    }

    let logo = lab.save("logo.png", &RgbImage::from_pixel(50, 50, Rgb([255, 0, 0])).into());
    let p = json!({"kind": "image", "image": logo, "position": "center", "size": 25, "opacity": 100});
    let img = open(&lab.run("image.watermark", &src, p).1).to_rgb8();
    assert_eq!((img.get_pixel(200, 150).0, img.get_pixel(140, 150).0), ([255, 0, 0], [40, 90, 160]));
    let drawing = lab.file(
        "logo.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><path fill="#0f0" d="M0 0h10v10H0z"/></svg>"##,
    );
    let p = json!({"kind": "image", "image": drawing, "position": "center", "opacity": 50});
    let img = open(&lab.run("image.watermark", &src, p).1).to_rgb8();
    let mid = img.get_pixel(200, 150).0;
    assert!(mid[0].abs_diff(20) < 3 && mid[1].abs_diff(172) < 3, "{mid:?}");

    assert_eq!(lab.fails("image.watermark", &src, json!({})).code, ErrorCode::InvalidParam);
    lab.fails("image.watermark", &src, json!({"kind": "image", "image": lab.file("x.png", b"no")}));
}

#[test]
fn icons_for_windows_and_the_web() {
    let lab = Lab::new();
    let src = lab.save("marca.png", &sticker(512).into());
    let (_, ico, note) = lab.run("image.icon", &src, json!({}));
    assert_eq!((ico_sizes(&ico), note), (vec![16, 24, 32, 48, 64, 128, 256], None));
    let (_, ico, _) = lab.run("image.icon", &src, json!({"sizes": "32; 16 32"}));
    assert_eq!(ico_sizes(&ico), [16, 32]);
    assert_eq!(lab.fails("image.icon", &src, json!({"sizes": "16, 999"})).code, ErrorCode::InvalidParam);
    let tiny = lab.save("mini.png", &sticker(40).into());
    assert_eq!(lab.run("image.icon", &tiny, json!({})).2, Some("icon_source_small"));

    let svg = lab.file(
        "marca.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><circle cx="10" cy="5" r="5" fill="#f60"/></svg>"##,
    );
    for (src, extra) in [(&src, 0), (&svg, 1)] {
        let out = lab
            .try_run("image.icon", &[src], json!({"mode": "web", "site_name": "Ação \"X\"", "background": "#102030"}))
            .unwrap();
        assert_eq!(out.outputs.len(), 8 + extra);
        let read = |name: &str| std::fs::read(out.outputs.iter().find(|p| p.ends_with(name)).unwrap()).unwrap();
        for (name, size) in [("favicon-16x16.png", 16), ("favicon-32x32.png", 32), ("icon-192.png", 192), ("icon-512.png", 512)] {
            let img = open(&read(name)).to_rgba8();
            assert_eq!((img.dimensions(), img.get_pixel(0, 0).0[3]), ((size, size), 0), "{name}");
            assert!(img.get_pixel(size / 2, size / 2).0[3] == 255);
        }
        let apple = open(&read("apple-touch-icon.png")).to_rgba8();
        assert_eq!((apple.dimensions(), apple.get_pixel(0, 0).0), ((180, 180), [0x10, 0x20, 0x30, 255]));
        assert_eq!(ico_sizes(&read("favicon.ico")), [16, 32, 48]);
        let manifest: Value = serde_json::from_slice(&read("site.webmanifest")).unwrap();
        assert_eq!((&manifest["name"], &manifest["theme_color"]), (&json!("Ação \"X\""), &json!("#102030")));
        assert!(String::from_utf8(read("head.html")).unwrap().contains("rel=\"manifest\""));
    }
}

#[test]
fn platform_requirements_are_met() {
    let lab = Lab::new();
    // Noise is the worst case for the size limits.
    let hard = RgbImage::from_fn(1500, 1000, |x, y| Rgb([noise(x, y) as u8, noise(y, x + 9) as u8, noise(x + 3, y) as u8]));
    let sources = [
        lab.file("ruido.jpg", jpeg(hard)),
        lab.save("adesivo.png", &sticker(300).into()),
        lab.save("faixa.png", &photo(700, 90).into()),
    ];
    for p in PLATFORMS {
        for src in &sources {
            for fit in ["cover", "contain"] {
                let (path, bytes, _) = lab.run("image.platform", src, json!({"platform": p.id, "fit": fit}));
                let what = format!("{} {fit} {}", p.id, src.display());
                assert!(p.max_bytes.is_none_or(|m| bytes.len() as u64 <= m), "{what}: {} bytes", bytes.len());
                let format = Format::detect(&bytes, &path).unwrap();
                assert!(p.formats.contains(&format), "{what}: {format:?}");
                let img = open(&bytes);
                let (w, h) = (img.width(), img.height());
                if p.flexible {
                    assert!(w.max(h) == p.width && w.min(h) <= p.height, "{what}: {w}x{h}");
                } else {
                    assert_eq!((w, h), (p.width, p.height), "{what}");
                }
            }
        }
    }
    let (_, bytes, _) = lab.run("image.platform", &sources[2], json!({"platform": "whatsapp_sticker", "fit": "contain"}));
    assert_eq!(open(&bytes).to_rgba8().get_pixel(5, 5).0[3], 0);

    let list = lab.call("image.platforms", json!({})).unwrap();
    assert_eq!(list.as_array().unwrap().len(), PLATFORMS.len());
    assert_eq!(list[0]["formats"], json!(["JPEG"]));
    assert!(list.as_array().unwrap().iter().all(|p| p["source"].as_str().unwrap().starts_with("https://")));
}

#[test]
fn sheets_place_every_picture() {
    let lab = Lab::new();
    let solid = |name: &str, w, h, c| lab.save(name, &RgbImage::from_pixel(w, h, Rgb(c)).into());
    let a = solid("a.png", 40, 20, [255, 0, 0]);
    let b = solid("ß.png", 30, 50, [0, 255, 0]);
    let c = solid("c.png", 10, 10, [0, 0, 255]);
    let inputs = [a.as_path(), &b, &c, &a];
    let out =
        lab.try_run("image.sheet", &inputs, json!({"mode": "sprite", "columns": 3, "gap": 5, "transparent": true})).unwrap();
    let img = open(&std::fs::read(&out.outputs[0]).unwrap()).to_rgba8();
    assert_eq!(img.dimensions(), (5 + 3 * 45, 5 + 2 * 55));
    let map: Value = serde_json::from_slice(&std::fs::read(&out.outputs[1]).unwrap()).unwrap();
    assert_eq!(map["meta"]["size"], json!({"w": 140, "h": 115}));
    for (name, color, w) in [
        ("a.png", [255, 0, 0, 255], 40),
        ("ß.png", [0, 255, 0, 255], 30),
        ("c.png", [0, 0, 255, 255], 10),
        ("a.png (2)", [255, 0, 0, 255], 40),
    ] {
        let f = &map["frames"][name]["frame"];
        let n = |k: &str| f[k].as_u64().unwrap() as u32;
        assert_eq!(n("w"), w);
        assert_eq!(img.get_pixel(n("x"), n("y")).0, color);
        assert_eq!(img.get_pixel(n("x") + n("w") - 1, n("y") + n("h") - 1).0, color);
        assert_eq!(img.get_pixel(n("x") + n("w"), n("y")).0[3], 0);
    }
    let big = lab.file("grande.jpg", jpeg(photo(900, 600)));
    let out = lab.try_run("image.sheet", &[&big, &a, &big], json!({"cell": 100, "gap": 10})).unwrap();
    let img = open(&std::fs::read(&out.outputs[0]).unwrap());
    // Two columns; rows as tall as the tallest picture (100x67).
    assert_eq!((out.outputs.len(), img.width(), img.height()), (1, 230, 164));
    let e = lab.try_run("image.sheet", &vec![big.as_path(); 9000], json!({"cell": 4096})).unwrap_err();
    assert_eq!(e.code, ErrorCode::TooLarge);
}

#[test]
fn frames_become_an_animation() {
    let lab = Lab::new();
    let paths: Vec<_> = (0..3).map(|i| lab.save(&format!("q{i}.png"), &movie_frame(i).into())).collect();
    let tall = lab.save("alta.png", &photo(50, 200).into());
    let inputs: Vec<&Path> = paths.iter().chain([&tall]).map(PathBuf::as_path).collect();
    for format in ["gif", "webp", "apng"] {
        let out = lab.try_run("image.animate", &inputs, json!({"format": format, "duration": 120, "max_width": 48})).unwrap();
        let got = frames(&out.outputs[0]);
        assert_eq!(got.len(), 4, "{format}");
        assert!(got.iter().all(|(f, ms)| f.dimensions() == (48, 32) && *ms == 120), "{format}");
        let p = got[1].0.get_pixel(10, 15).0;
        assert!(p[0] > 200 && p[2] < 90, "{format} {p:?}");
        // The tall picture sits in the middle of a transparent frame.
        assert_eq!((got[3].0.get_pixel(2, 16).0[3], got[3].0.get_pixel(24, 16).0[3]), (0, 255), "{format}");
        let once = lab.try_run("image.animate", &inputs, json!({"format": format, "loop": false})).unwrap();
        let src = Source::read(&once.outputs[0]).unwrap();
        assert_eq!(crate::anim::Clip::open(&src).unwrap().unwrap().plays, 1, "{format}");
    }
    let bad = lab.file("ruim.png", b"nope");
    assert!(lab.try_run("image.animate", &[&paths[0], &bad], json!({})).is_err());
}
