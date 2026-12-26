use super::*;

fn blank_book() -> Document {
    // A cropped page, a turned one, and one that leaves its graphics state changed and open.
    let crop = dictionary! { "CropBox" => vec![50.into(), 100.into(), 200.into(), 300.into()] };
    let messy = b"q 0.1 0 0 0.1 500 500 cm 1 0 0 rg q";
    Book::new().page(b"", crop).page(b"", dictionary! { "Rotate" => 90 }).page(messy, Dictionary::new()).done()
}

/// Center of the dark pixels.
fn center(image: &RgbaImage) -> (f64, f64) {
    let dark: Vec<_> =
        image.enumerate_pixels().filter(|(_, _, p)| p.0[0] < 160).map(|(x, y, _)| (f64::from(x), f64::from(y))).collect();
    let sum = dark.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
    (sum.0 / dark.len() as f64, sum.1 / dark.len() as f64)
}

#[test]
fn watermark_is_centered_on_every_kind_of_page() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", blank_book());
    let out = lab.run("pdf.watermark", &a, json!({ "text": "Não copiar", "opacity": 100, "color": "#000000", "angle": 30 }));
    for (page, size) in [(150, 200), (300, 200), (200, 300)].into_iter().enumerate() {
        let image = draw(&out, page);
        assert_eq!(image.dimensions(), size);
        let (x, y) = center(&image);
        let (w, h) = (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
        assert!((x - w).abs() < 6.0 && (y - h).abs() < 6.0, "page {page}: {x} {y}");
        assert!(ink(&image) > 300);
    }
    assert_eq!(lab.text(&out).matches("Não copiar").count(), 3);
}

#[test]
fn watermark_options() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let marked = |params: Value| {
        let mut all = json!({ "text": "XXXXXXXX", "color": "#000000", "angle": 0, "opacity": 100 });
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        draw(&lab.run("pdf.watermark", &a, all), 0)
    };
    let plain = ink(&draw(&a, 0));
    let over = marked(json!({ "position": "tile" }));
    let behind = marked(json!({ "position": "tile", "layer": "behind" }));
    let dark_in_swatch =
        |i: &RgbaImage| (0..100).flat_map(|x| (150..300).map(move |y| (x, y))).filter(|(x, y)| at(i, *x, *y)[0] < 100).count();
    assert!(dark_in_swatch(&over) > 200);
    assert_eq!(dark_in_swatch(&behind), 0, "the page content covers it");
    assert!(ink(&behind) > plain + 200, "but it shows on empty areas");

    let corners = marked(json!({ "position": "corners" }));
    let has_ink = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
        x.flat_map(|x| y.clone().map(move |y| (x, y))).any(|(x, y)| at(&corners, x, y)[0] < 100)
    };
    assert!(has_ink(0..60, 0..40) && has_ink(140..200, 0..40) && has_ink(0..60, 260..300) && has_ink(140..200, 260..300));

    // Half transparent black over white and red.
    let half = marked(json!({ "opacity": 50, "size": 300, "position": "center", "text": "I" }));
    assert!(half.pixels().any(|p| close([p.0[0], p.0[1], p.0[2]], [127, 127, 127], 3)));
    assert!(half.pixels().any(|p| close([p.0[0], p.0[1], p.0[2]], [127, 0, 0], 3)));

    let some = lab.run("pdf.watermark", &a, json!({ "text": "Só aqui", "pages": "2" }));
    assert_eq!(lab.text(&some).matches("Só aqui").count(), 1);
    let e = lab.fails("pdf.watermark", &a, json!({ "text": "秘密" }));
    assert_eq!(e.param.as_deref(), Some("text"));
    assert_eq!(lab.fails("pdf.watermark", &a, json!({ "text": "  " })).param.as_deref(), Some("text"));
}

#[test]
fn page_numbers() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let pages = |path: &Path| {
        let text = std::fs::read_to_string(lab.run("pdf.text", path, json!({ "page_break": "form_feed" }))).unwrap();
        text.split('\u{c}').map(|p| p.lines().last().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let out = lab.run("pdf.page_numbers", &a, json!({ "format": "Pág. {n} / {total}" }));
    assert_eq!(pages(&out), ["Pág. 1 / 3", "Pág. 2 / 3", "Pág. 3 / 3"]);
    let out = lab.run("pdf.page_numbers", &a, json!({ "first_number": 5, "skip_first": true }));
    assert_eq!(pages(&out), ["Página 1", "6", "7"]);
    assert_eq!(lab.fails("pdf.page_numbers", &a, json!({ "format": "x" })).param.as_deref(), Some("format"));

    let b = lab.save("b.pdf", blank_book());
    for (position, x, y) in [("top_right", 0.9, 0.1), ("bottom_left", 0.1, 0.9), ("bottom", 0.5, 0.9)] {
        let out = lab.run("pdf.page_numbers", &b, json!({ "position": position, "size": 20, "margin": 3 }));
        for page in 0..3 {
            let image = draw(&out, page);
            let (cx, cy) = center(&image);
            let (cx, cy) = (cx / f64::from(image.width()), cy / f64::from(image.height()));
            assert!((cx - x).abs() < 0.1 && (cy - y).abs() < 0.1, "{position} {page}: {cx} {cy}");
        }
    }
}
