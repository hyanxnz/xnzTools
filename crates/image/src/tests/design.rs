//! Adjustments, color tools, comparison and SVG.

use super::*;
use crate::svg::{looks_same, parse, proof};
use base64::Engine;
use serde_json::json;
use std::io::Write;
use xnz_core::ErrorCode;

fn pixel(bytes: &[u8]) -> [u8; 3] {
    open(bytes).to_rgb8().get_pixel(4, 4).0
}

#[test]
fn adjustments_do_what_they_say() {
    let lab = Lab::new();
    let src = lab.save("cor.png", &RgbImage::from_pixel(16, 16, Rgb([200, 100, 50])).into());
    let run = |p: Value| pixel(&lab.run("image.adjust", &src, p).1);
    assert_eq!(run(json!({"effect": "invert"})), [55, 155, 205]);
    assert_eq!(run(json!({"effect": "grayscale"})), [124; 3]);
    assert_eq!(run(json!({"saturation": -100})), [124; 3]);
    assert_eq!(run(json!({"brightness": 20})), [226, 126, 75]);
    let c = run(json!({"contrast": 50}));
    assert!(c[0] > 220 && c[2] < 20, "{c:?}");
    assert!(run(json!({"gamma": 2.0}))[2] > 100);
    let s = run(json!({"effect": "sepia"}));
    assert!(s[0] > s[1] && s[1] > s[2]);
    assert_eq!(lab.run("image.adjust", &src, json!({})).2, Some("no_changes"));

    let edge = RgbaImage::from_fn(64, 64, |x, _| if x < 32 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 255, 0, 0]) });
    let src = lab.save("borda.png", &edge.into());
    let soft = open(&lab.run("image.adjust", &src, json!({"blur": 100})).1).to_rgba8();
    let mid = soft.get_pixel(31, 30).0;
    // Alpha softens, but the invisible green next door does not leak in.
    assert!((40..=220).contains(&mid[3]) && mid[0] > 240 && mid[1] < 12, "{mid:?}");
    let src = lab.save("degrau.png", &RgbImage::from_fn(64, 64, |x, _| Rgb([if x < 32 { 80 } else { 170 }; 3])).into());
    let sharp = open(&lab.run("image.adjust", &src, json!({"sharpness": 100})).1).to_rgb8();
    assert!(sharp.get_pixel(31, 30).0[0] < 80 && sharp.get_pixel(32, 30).0[0] > 170);
}

#[test]
fn color_vision_simulation() {
    let lab = Lab::new();
    let save = |name: &str, c| lab.save(name, &RgbImage::from_pixel(16, 16, Rgb(c)).into());
    let (red, green, gray) = (save("r.png", [200, 60, 40]), save("g.png", [90, 130, 40]), save("c.png", [128; 3]));
    let see = |p: &Path, v: &str| pixel(&lab.run("image.colorblind", p, json!({"vision": v})).1);
    let apart = |a: [u8; 3], b: [u8; 3]| {
        let (a, b) = (crate::color::oklab(a), crate::color::oklab(b));
        (a[1] - b[1]).hypot(a[2] - b[2])
    };
    for v in ["protanopia", "deuteranopia"] {
        // Hue separates red from green for most people, and hardly at all here.
        assert!(apart(see(&red, v), see(&green, v)) < apart([200, 60, 40], [90, 130, 40]) * 0.4, "{v}");
    }
    let mono = see(&red, "achromatopsia");
    assert!(mono[0] == mono[1] && mono[1] == mono[2]);
    for v in ["protanopia", "deuteranopia", "tritanopia", "achromatopsia"] {
        assert!(see(&gray, v).iter().all(|c| c.abs_diff(128) <= 1), "{v} tints gray");
    }
}

#[test]
fn palette_finds_exact_brand_colors() {
    let lab = Lab::new();
    let logo = RgbaImage::from_fn(900, 600, |x, y| match (x, y) {
        (0..100, _) => Rgba([0, 0, 0, 0]),
        (_, 0..60) => Rgba([0xff, 0x66, 0x00, 255]),
        (500.., 300..) => Rgba([0x12, 0x34, 0x56, 255]),
        _ => Rgba([0xfa, 0xfa, 0xfa, 255]),
    });
    let src = lab.save("logo.png", &logo.into());
    let out = lab.call("image.palette", json!({"path": src, "count": 5})).unwrap();
    let hex: Vec<&str> = out.as_array().unwrap().iter().map(|c| c["hex"].as_str().unwrap()).collect();
    assert_eq!(hex, ["#fafafa", "#123456", "#ff6600"]);
    let shares: Vec<f64> = out.as_array().unwrap().iter().map(|c| c["share"].as_f64().unwrap()).collect();
    assert!((shares[1] - 0.25).abs() < 0.01 && (shares.iter().sum::<f64>() - 1.0).abs() < 0.001, "{shares:?}");

    let src = lab.file("foto.jpg", jpeg(photo(500, 400)));
    let out = lab.call("image.palette", json!({"path": src, "count": 4})).unwrap();
    assert!((2..=4).contains(&out.as_array().unwrap().len()));
    assert_eq!(out, lab.call("image.palette", json!({"path": src, "count": 4})).unwrap(), "must be repeatable");
    assert_eq!(lab.call("image.palette", json!({"count": 4})).unwrap_err().code, ErrorCode::InvalidInput);
    let empty = lab.save("nada.png", &RgbaImage::new(8, 8).into());
    assert!(lab.call("image.palette", json!({"path": empty})).is_err());
}

#[test]
fn comparison_measures_and_marks() {
    let lab = Lab::new();
    let a = photo(320, 200);
    let mut b = a.clone();
    (100..120).for_each(|x| (50..60).for_each(|y| b.put_pixel(x, y, Rgb([255, 0, 255]))));
    let (pa, pb) = (lab.save("a.png", &a.clone().into()), lab.save("b.png", &b.into()));
    let same = lab.call("image.compare", json!({"a": pa, "b": pa})).unwrap();
    assert_eq!(
        (&same["identical"], &same["psnr"], &same["ssim"], &same["changed_pixels"]),
        (&json!(true), &json!(null), &json!(1.0), &json!(0))
    );
    let r = lab.call("image.compare", json!({"a": pa, "b": pb})).unwrap();
    assert_eq!((&r["identical"], &r["changed_pixels"], &r["changed_ratio"]), (&json!(false), &json!(200), &json!(0.003125)));
    assert!(r["ssim"].as_f64().unwrap() < 0.9999 && r["psnr"].as_f64().unwrap() > 20.0);
    let diff = base64::engine::general_purpose::STANDARD.decode(r["diff_png_base64"].as_str().unwrap()).unwrap();
    let diff = open(&diff).to_rgb8();
    assert_eq!(diff.dimensions(), (320, 200));
    let (hit, miss) = (diff.get_pixel(110, 55).0, diff.get_pixel(10, 10).0);
    assert!(red(&hit) && miss[0] == miss[1], "{hit:?} {miss:?}");

    // One changed pixel in a large image is still visible in the reduced picture.
    let big = RgbImage::from_pixel(5000, 40, Rgb([90; 3]));
    let mut dot = big.clone();
    dot.put_pixel(4321, 20, Rgb([255; 3]));
    let r = lab.call("image.compare", json!({"a": lab.save("c.png", &big.into()), "b": lab.save("d.png", &dot.into())})).unwrap();
    let diff = open(&base64::engine::general_purpose::STANDARD.decode(r["diff_png_base64"].as_str().unwrap()).unwrap()).to_rgb8();
    assert!(diff.width() <= 1600 && diff.pixels().filter(|p| red(&p.0)).count() == 1);

    let half = lab.save("e.png", &resize_to(&a, 160, 100));
    let r = lab.call("image.compare", json!({"a": pa, "b": half})).unwrap();
    assert_eq!((&r["same_size"], &r["scaled"], &r["identical"]), (&json!(false), &json!(true), &json!(false)));
    assert!(r["ssim"].as_f64().unwrap() > 0.9);
    let other = lab.save("f.png", &photo(100, 300).into());
    let r = lab.call("image.compare", json!({"a": pa, "b": other})).unwrap();
    assert_eq!((&r["same_size"], r.get("ssim")), (&json!(false), None));
    assert!(lab.call("image.compare", json!({"a": pa, "b": lab.file("x.png", b"zzz")})).is_err());
}

fn red(p: &[u8; 3]) -> bool {
    p[0].saturating_sub(p[1]) > 60
}

fn resize_to(img: &RgbImage, w: u32, h: u32) -> DynamicImage {
    crate::resize::exact(&img.clone().into(), w, h).unwrap()
}

const EDITOR_SVG: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!-- Created with Inkscape -->
<!DOCTYPE svg [<!ENTITY tone "#ff6600">]>
<svg xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
   xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
   xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"
   width="200" height="120" viewBox="0 0 200 120" version="1.1" inkscape:version="1.2">
  <title>Gráfico &amp; ação</title>
  <metadata><rdf:RDF><dc:creator>Somebody Private</dc:creator></rdf:RDF></metadata>
  <sodipodi:namedview pagecolor="#ffffff" inkscape:zoom="2.8"/>
  <defs>
    <linearGradient id="g1"><stop offset="0.00000" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient>
    <linearGradient id="g2" xlink:href="#g1" x1="0" x2="200" gradientUnits="userSpaceOnUse"/>
    <style>
      /* note */
      .a { fill: #112233; }
    </style>
  </defs>
  <g transform="translate(10.000000, 5.0000000) rotate(0.0)" inkscape:label="Layer 1">
    <path style="fill:url(#g2);stroke:#000000;-inkscape-stroke:none" d="M 10.123456,10.123456 L 90.987654,10.123456 C 100.111111,30.222222 100.333333,50.444444 90.555555,70.666666 L 10.777777,70.888888 Z"/>
    <path class="a" d="m 120.1234567,20.7654321 c 5.111111,5.222222 10.333333,5.444444 15.555555,0.666666 a 25.12345,25.12345 0 0 1 10.98765,40.12345 h -30.00001 z"/>
    <use xlink:href="#dot" x="60" y="60"/>
    <circle id="dot" cx="5.000001" cy="5.0" r="4.9999999" fill="&tone;"/>
  </g>
  <text x="20" y="110" font-family="Arial" font-size="14.0000px">Olá  <tspan font-weight="bold">mundo</tspan> &lt;3</text>
</svg>"##;

#[test]
fn optimized_svg_draws_the_same() {
    let lab = Lab::new();
    let src = lab.file("desenho ç.svg", EDITOR_SVG);
    let (path, small, note) = lab.run("svg.optimize", &src, json!({}));
    let small = String::from_utf8(small).unwrap();
    assert_eq!((note, path.extension().unwrap().to_str()), (None, Some("svg")));
    assert!(small.len() * 10 < EDITOR_SVG.len() * 6, "{small}");
    for gone in ["inkscape", "sodipodi", "Private", "<!--", "note", "\n  "] {
        assert!(!small.contains(gone), "{gone:?} is still in {small}");
    }
    assert!(small.contains("<title>Gráfico &amp; ação</title>") && small.contains(r##"xlink:href="#g1""##), "{small}");
    let (a, b) = (parse(EDITOR_SVG, None).unwrap(), parse(&small, None).unwrap());
    assert!(looks_same(&proof(&a).unwrap(), &proof(&b).unwrap()));
    // Optimizing twice changes nothing more.
    let again = lab.file("de novo.svg", &small);
    let (_, twice, note) = lab.run("svg.optimize", &again, json!({}));
    assert_eq!((String::from_utf8(twice).unwrap(), note), (small, Some("already_optimal")));
}

#[test]
fn rounding_backs_off_when_it_would_show() {
    let lab = Lab::new();
    // Meaningful detail in thousandths, with no viewBox hint a tool could use to notice.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g transform="scale(1000)"><path d="M0.012345 0.012345L0.081234 0.024321L0.054321 0.087654z"/></g></svg>"##;
    let src = lab.file("mini.svg", svg);
    let (_, out, _) = lab.run("svg.optimize", &src, json!({"precision": 1}));
    let (a, b) = (parse(svg, None).unwrap(), parse(std::str::from_utf8(&out).unwrap(), None).unwrap());
    assert!(looks_same(&proof(&a).unwrap(), &proof(&b).unwrap()));
}

#[test]
fn svg_becomes_pixels() {
    let lab = Lab::new();
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><path fill="#f60" d="M0 0h20v20H0z"/></svg>"##;
    let src = lab.file("a.svg", svg);
    let img = open(&lab.run("svg.render", &src, json!({"width": 400})).1).to_rgba8();
    assert_eq!(img.dimensions(), (400, 200));
    assert_eq!((img.get_pixel(100, 100).0, img.get_pixel(300, 100).0[3]), ([255, 0x66, 0, 255], 0));
    let img =
        open(&lab.run("svg.render", &src, json!({"mode": "scale", "scale": 3, "format": "jpg", "background": "#0000ff"})).1)
            .to_rgb8();
    let p = img.get_pixel(100, 30).0;
    assert!(img.dimensions() == (120, 60) && p[2] > 245 && p[0] < 10, "{p:?}");
    let e = lab.fails(
        "svg.render",
        &lab.file("alto.svg", r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="90000"/>"#),
        json!({"width": 20000}),
    );
    assert_eq!(e.code, ErrorCode::TooLarge);

    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(svg.as_bytes()).unwrap();
    let src = lab.file("a.svgz", gz.finish().unwrap());
    assert_eq!(open(&lab.run("svg.render", &src, json!({"width": 80})).1).height(), 40);
}

#[test]
fn hostile_svg_is_contained() {
    let lab = Lab::new();
    let secret = lab.save("secret.png", &RgbImage::from_pixel(10, 10, Rgb([255, 0, 0])).into());
    std::fs::create_dir(lab.path("sub")).unwrap();
    let inside = lab.save("sub/perto.png", &RgbImage::from_pixel(10, 10, Rgb([0, 255, 0])).into());
    let head = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#;
    let absolute = secret.display().to_string();
    for href in [
        "../secret.png",
        absolute.as_str(),
        &format!("file:///{absolute}"),
        r"\\127.0.0.1\share\x.png",
        "//127.0.0.1/share/x.png",
    ] {
        let src = lab.file("sub/espia.svg", format!(r#"{head}<image href="{href}" width="10" height="10"/></svg>"#));
        let img = open(&lab.run("svg.render", &src, json!({"width": 10})).1).to_rgba8();
        assert!(img.pixels().all(|p| p.0[3] == 0), "{href} was read");
    }
    let src = lab.file("sub/ok.svg", format!(r#"{head}<image href="perto.png" width="10" height="10"/></svg>"#));
    assert_eq!(open(&lab.run("svg.render", &src, json!({"width": 10})).1).to_rgb8().get_pixel(5, 5).0, [0, 255, 0], "{inside:?}");

    let lol: String = (1..12).map(|i| format!("<!ENTITY l{i} \"{}\">", format!("&l{};", i - 1).repeat(10))).collect();
    let bombs = [
        format!("<!DOCTYPE svg [<!ENTITY l0 \"lol\">{lol}]>{head}<text>&l11;</text></svg>"),
        format!("{head}{}{}</svg>", "<g>".repeat(100_000), "</g>".repeat(100_000)),
        format!(r##"{head}<g id="a"><use href="#a"/><use href="#a"/></g></svg>"##),
        "<svg".into(),
        String::new(),
        "<html></html>".into(),
    ];
    for (i, b) in bombs.iter().enumerate() {
        let src = lab.file("bomba.svg", b);
        for tool in ["svg.render", "svg.optimize", "image.icon"] {
            let r = lab.try_run(tool, &[&src], json!({}));
            // The self-referencing group may legally draw as nothing.
            assert!(r.is_err() || i == 2, "{tool} accepted bomb {i}");
        }
    }
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(&vec![b' '; 80 << 20]).unwrap();
    let src = lab.file("bomba.svgz", gz.finish().unwrap());
    assert_eq!(lab.fails("svg.render", &src, json!({})).code, ErrorCode::TooLarge);
}
