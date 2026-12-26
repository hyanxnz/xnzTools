use super::*;
use crate::codec::Pixels;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GrayImage, ImageEncoder, Luma, Rgb, RgbImage, Rgba};

pub fn noise(x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

/// Soft light with some grain, red on the left and blue on the right.
fn photo(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let grain = (noise(x, y) % 9) as f32;
        let c = |v: f32| (v + grain + 20.0 * (fy * 9.0).sin()).clamp(0.0, 255.0) as u8;
        Rgb([c(220.0 * (1.0 - fx)), c(60.0), c(220.0 * fx)])
    })
}

fn jpeg(image: &RgbImage, quality: u8) -> Vec<u8> {
    let mut out = vec![];
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(image).unwrap();
    out
}

fn image_dict(w: u32, h: u32, space: impl Into<Object>, filter: Option<&str>) -> Dictionary {
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h),
        "ColorSpace" => space.into(), "BitsPerComponent" => 8,
    };
    if let Some(filter) = filter {
        dict.set("Filter", filter);
    }
    dict
}

/// One page per image, each drawn over the whole 200 x 300 page.
fn album(images: Vec<Stream>) -> Book {
    let mut book = Book::new();
    for image in images {
        let id = book.doc.add_object(image);
        let resources = dictionary! { "XObject" => dictionary! { "I" => id } };
        book = book.page(b"q 200 0 0 300 0 0 cm /I Do Q", dictionary! { "Resources" => resources });
    }
    book
}

fn len(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u64 = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f64 / a.as_raw().len() as f64
}

#[test]
fn compress_reduces_photos_to_what_the_page_needs() {
    let lab = Lab::new();
    let big = photo(1600, 2400);
    let a = lab.save(
        "a.pdf",
        album(vec![
            Stream::new(image_dict(1600, 2400, "DeviceRGB", Some("DCTDecode")), jpeg(&big, 95)),
            Stream::new(image_dict(800, 1200, "DeviceRGB", None), photo(800, 1200).into_raw()),
        ])
        .done(),
    );
    let mut sizes = vec![len(&a)];
    // 200 x 300 points are 2.78 x 4.17 inches.
    for (level, width) in [("low", 611), ("balanced", 417), ("best", 278)] {
        let out = lab.run("pdf.compress", &a, json!({ "level": level }));
        sizes.push(len(&out));
        let pdf = open(&out);
        let images = image_streams(&pdf);
        assert_eq!(images.len(), 2);
        for image in images {
            assert_eq!(image.filters().unwrap(), [b"DCTDecode"]);
            let decoded = image::load_from_memory(&image.content).unwrap();
            assert_eq!(decoded.width(), width, "{level}");
            assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), i64::from(width));
        }
        for page in 0..2 {
            let d = difference(&draw(&a, page), &draw(&out, page));
            assert!(d < 4.0, "{level} {page}: {d}");
        }
    }
    assert!(sizes.windows(2).all(|w| w[1] < w[0]), "{sizes:?}");
}

#[test]
fn compress_keeps_drawings_exact_and_transparency_intact() {
    let lab = Lab::new();
    // Flat areas and hard edges, already near the resolution of the page.
    let chart =
        RgbImage::from_fn(400, 600, |x, y| if (x / 40 + y / 40) % 3 == 0 { Rgb([20, 60, 200]) } else { Rgb([255, 255, 255]) });
    let palette = Object::Array(vec![
        "Indexed".into(),
        "DeviceRGB".into(),
        2.into(),
        Object::string_literal(vec![255, 0, 0, 0, 255, 0, 0, 0, 255]),
    ]);
    let indexed: Vec<u8> = (0..400 * 600).map(|i| (i / 80_000) as u8).collect();
    let mut book = album(vec![
        Stream::new(image_dict(400, 600, "DeviceRGB", None), chart.into_raw()),
        Stream::new(image_dict(400, 600, palette, None), indexed),
    ]);
    let mask = GrayImage::from_fn(700, 1000, |x, _| Luma([if x < 350 { 0 } else { 255 }]));
    let mask_id = book.doc.add_object(Stream::new(image_dict(700, 1000, "DeviceGray", None), mask.clone().into_raw()));
    let mut dict = image_dict(1000, 1500, "DeviceRGB", None);
    dict.set("SMask", mask_id);
    let id = book.doc.add_object(Stream::new(dict, photo(1000, 1500).into_raw()));
    let resources = dictionary! { "XObject" => dictionary! { "I" => id } };
    book = book.page(b"0 1 0 rg 0 0 200 300 re f q 200 0 0 300 0 0 cm /I Do Q", dictionary! { "Resources" => resources });
    let a = lab.save("a.pdf", book.done());
    let out = lab.run("pdf.compress", &a, json!({}));
    assert!(len(&out) * 10 < len(&a));
    assert_eq!(difference(&draw(&a, 0), &draw(&out, 0)), 0.0);
    assert_eq!(difference(&draw(&a, 1), &draw(&out, 1)), 0.0);
    let shown = draw(&out, 2);
    assert_eq!(at(&shown, 40, 150), GREEN, "the hidden half shows the page behind");
    assert!(difference(&draw(&a, 2), &shown) < 3.0);
    let pdf = open(&out);
    let kept = image_streams(&pdf).into_iter().find(|s| s.dict.get(b"Width").unwrap().as_i64().unwrap() == 700).unwrap();
    assert_eq!(plain(kept).unwrap(), mask.into_raw());
}

#[test]
fn compress_merges_copies_and_never_grows() {
    let lab = Lab::new();
    let logo = jpeg(&photo(300, 450), 60);
    let copies = (0..5).map(|_| Stream::new(image_dict(300, 450, "DeviceRGB", Some("DCTDecode")), logo.clone())).collect();
    let a = lab.save("a.pdf", album(copies).done());
    let out = lab.run("pdf.compress", &a, json!({ "level": "low" }));
    assert_eq!(image_streams(&open(&out)).len(), 1);
    assert!(len(&out) < len(&a) / 4);
    assert!(difference(&draw(&a, 4), &draw(&out, 4)) < 1.0);

    let again = lab.run_all("pdf.compress", &[&out], json!({ "level": "low" }));
    assert_eq!(again.note.unwrap().code, "already_optimal");
    assert_eq!(std::fs::read(&again.outputs[0]).unwrap(), std::fs::read(&out).unwrap());
}

#[test]
fn compress_leaves_unusual_images_alone() {
    let lab = Lab::new();
    let cmyk = vec![90; 800 * 800 * 4];
    let mut keyed = image_dict(800, 800, "DeviceRGB", None);
    keyed.set("Mask", vec![0.into(), 10.into(), 0.into(), 10.into(), 0.into(), 10.into()]);
    let mut stencil = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 800, "Height" => 800, "BitsPerComponent" => 1,
        "ImageMask" => true,
    };
    stencil.set("Decode", vec![1.into(), 0.into()]);
    let noisy: Vec<u8> = (0..80_000).map(|i| noise(i, 3) as u8).collect();
    let a = lab.save(
        "a.pdf",
        album(vec![
            Stream::new(image_dict(800, 800, "DeviceCMYK", None), cmyk),
            Stream::new(keyed, photo(800, 800).into_raw()),
            Stream::new(stencil, noisy),
        ])
        .done(),
    );
    let out = lab.run("pdf.compress", &a, json!({ "level": "best" }));
    for page in 0..3 {
        assert_eq!(difference(&draw(&a, page), &draw(&out, page)), 0.0, "{page}");
    }
}

#[test]
fn predictors_are_lossless() {
    for (channels, w, h) in [(1u8, 61u32, 40u32), (3, 53, 47)] {
        let data: Vec<u8> = (0..w * h * u32::from(channels)).map(|i| (i / 7 + noise(i, 1) % 5) as u8).collect();
        let (packed, params) = Pixels::new(w, h, channels, data.clone()).unwrap().flate(9);
        let dict = dictionary! { "Filter" => "FlateDecode", "DecodeParms" => params };
        assert_eq!(plain(&Stream::new(dict, packed)).unwrap(), data);
    }
}

fn with_exif_orientation(jpeg: &[u8], orientation: u8) -> Vec<u8> {
    let mut exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
    exif.extend(b"SECRET-PLACE");
    let len = (exif.len() as u16 + 2).to_be_bytes();
    [&jpeg[..2], &[0xff, 0xe1], &len, &exif, &jpeg[2..]].concat()
}

#[test]
fn photos_become_pages_without_losing_quality() {
    let lab = Lab::new();
    let photo = photo(600, 400);
    let raw = jpeg(&photo, 90);
    let a = lab.file("a.jpg", &raw);
    let turned = lab.file("virada.jpg", with_exif_orientation(&raw, 6));
    let clear = lab.path("transparente.png");
    let sticker = RgbaImage::from_fn(300, 300, |x, _| Rgba([0, 160, 0, if x < 150 { 0 } else { 255 }]));
    sticker.save(&clear).unwrap();
    let gray = lab.path("cinza.png");
    GrayImage::from_fn(96, 48, |x, _| Luma([if x < 48 { 0 } else { 200 }])).save(&gray).unwrap();

    let out = lab.run_all("pdf.from_images", &[&a, &turned, &clear, &gray], json!({})).outputs.remove(0);
    let pdf = open(&out);
    let jpegs: Vec<_> = image_streams(&pdf).into_iter().filter(|s| s.filters().unwrap() == [b"DCTDecode"]).collect();
    assert_eq!(jpegs.len(), 2);
    for stored in jpegs {
        // The same picture data, byte for byte, minus the camera's notes.
        let decoded = image::load_from_memory(&stored.content).unwrap();
        assert_eq!(decoded, image::load_from_memory(&raw).unwrap());
        assert!(!contains(&stored.content, "SECRET-PLACE"));
    }
    let pages: Vec<_> = (0..4).map(|i| draw(&out, i)).collect();
    assert_eq!(pages.iter().map(RgbaImage::dimensions).collect::<Vec<_>>(), [(450, 300), (300, 450), (225, 225), (72, 36)]);
    let reddish = |c: [u8; 3]| c[0] > 150 && c[2] < 100;
    assert!(reddish(at(&pages[0], 10, 150)) && !reddish(at(&pages[0], 440, 150)));
    // Turned clockwise, the left edge is at the top.
    assert!(reddish(at(&pages[1], 150, 10)) && !reddish(at(&pages[1], 150, 440)));
    assert_eq!([at(&pages[2], 50, 100), at(&pages[2], 200, 100)], [WHITE, [0, 160, 0]]);
    assert_eq!([at(&pages[3], 10, 10), at(&pages[3], 60, 10)], [BLACK, [200; 3]]);
}

#[test]
fn every_exif_orientation() {
    let lab = Lab::new();
    let quarters = RgbImage::from_fn(160, 80, |x, y| match (x < 80, y < 40) {
        (true, true) => Rgb(RED),
        (false, true) => Rgb(GREEN),
        (true, false) => Rgb(BLUE),
        _ => Rgb(WHITE),
    });
    let raw = jpeg(&quarters, 95);
    let files: Vec<PathBuf> = (1..=8).map(|n| lab.file(&format!("{n}.jpg"), with_exif_orientation(&raw, n))).collect();
    let inputs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let out = lab.run_all("pdf.from_images", &inputs, json!({})).outputs.remove(0);
    for (i, orientation) in (1u8..=8).enumerate() {
        let mut expected = DynamicImage::ImageRgb8(quarters.clone());
        expected.apply_orientation(image::metadata::Orientation::from_exif(orientation).unwrap());
        let (expected, page) = (expected.into_rgb8(), draw(&out, i));
        let (w, h) = page.dimensions();
        assert_eq!(w > h, expected.width() > expected.height());
        for (fx, fy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            let want = expected.get_pixel(expected.width() * fx / 4, expected.height() * fy / 4).0;
            assert!(close(at(&page, w * fx / 4, h * fy / 4), want, 30), "{orientation}");
        }
    }
}

#[test]
fn paper_margins_and_formats() {
    let lab = Lab::new();
    let a = lab.path("a.png");
    RgbImage::from_pixel(1000, 500, Rgb(RED)).save(&a).unwrap();
    let page = |params: Value| draw(&lab.run_all("pdf.from_images", &[&a], params).outputs[0], 0);
    let wide = page(json!({ "page_size": "a4", "margin": 10 }));
    assert_eq!(wide.dimensions(), (842, 595));
    assert_eq!([at(&wide, 20, 297), at(&wide, 40, 297), at(&wide, 421, 60)], [WHITE, RED, WHITE]);
    let tall = page(json!({ "page_size": "letter", "orientation": "portrait" }));
    assert_eq!(tall.dimensions(), (612, 792));
    assert_eq!([at(&tall, 5, 396), at(&tall, 306, 100)], [RED, WHITE]);

    // Two pages in one TIFF.
    let mut tiff = std::io::Cursor::new(vec![]);
    let mut encoder = tiff::encoder::TiffEncoder::new(&mut tiff).unwrap();
    for color in [GREEN, BLUE] {
        let pixels = color.repeat(80 * 80);
        encoder.write_image::<tiff::encoder::colortype::RGB8>(80, 80, &pixels).unwrap();
    }
    let scan = lab.file("scan.tiff", tiff.into_inner());
    let out = lab.run_all("pdf.from_images", &[&scan], json!({})).outputs.remove(0);
    assert_eq!((0..2).map(|i| at(&draw(&out, i), 30, 30)).collect::<Vec<_>>(), [GREEN, BLUE]);

    let odd = lab.file("foto.heic", b"\0\0\0\x18ftypheic\0\0\0\0mif1heic");
    let e = lab.try_run("pdf.from_images", &[&a, &odd], json!({})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(e.detail.contains("foto.heic"));
    let broken = lab.file("quebrada.png", &std::fs::read(&a).unwrap()[..60]);
    assert_eq!(lab.try_run("pdf.from_images", &[&broken], json!({})).unwrap_err().code, ErrorCode::Corrupt);
}

#[test]
fn photo_encodings() {
    let lab = Lab::new();
    let a = lab.path("a.png");
    photo(500, 500).save(&a).unwrap();
    let filter = |params: Value| {
        let out = lab.run_all("pdf.from_images", &[&a], params).outputs.remove(0);
        let pdf = open(&out);
        let stream = image_streams(&pdf)[0].clone();
        (stream.filters().unwrap()[0].to_vec(), stream)
    };
    let (kind, stream) = filter(json!({ "encoding": "lossless" }));
    assert_eq!((kind, plain(&stream).unwrap()), (b"FlateDecode".to_vec(), photo(500, 500).into_raw()));
    assert_eq!(filter(json!({ "encoding": "jpeg", "quality": 50 })).0, b"DCTDecode");
}

#[test]
fn pages_to_images() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let out = lab.run_all("pdf.to_images", &[&a], json!({ "dpi": 72 })).outputs;
    let names: Vec<_> = out.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["saída-1.png", "saída-2.png", "saída-3.png"]);
    for (path, color) in out.iter().zip([RED, GREEN, BLUE]) {
        let image = image::open(path).unwrap().into_rgba8();
        assert_eq!((image.dimensions(), at(&image, 50, 250), at(&image, 150, 50)), ((200, 300), color, WHITE));
    }
    for (format, dpi) in [("jpg", 144), ("webp", 144), ("png", 300)] {
        let one = lab.run("pdf.to_images", &a, json!({ "format": format, "dpi": dpi, "pages": "2" }));
        assert_eq!(one.extension().unwrap(), format);
        let image = image::open(&one).unwrap().into_rgba8();
        let scale = dpi as f64 / 72.0;
        assert_eq!(image.dimensions(), ((200.0 * scale).round() as u32, (300.0 * scale).round() as u32));
        assert!(close(at(&image, 100, image.height() - 100), GREEN, 3));
    }
    let print = std::fs::read(lab.run("pdf.to_images", &a, json!({ "dpi": 300, "pages": "1" }))).unwrap();
    // 11811 pixels per meter.
    assert!(memchr::memmem::find(&print, b"pHYs\0\0\x2e\x23\0\0\x2e\x23\x01").is_some());
    let default = image::open(lab.run("pdf.to_images", &a, json!({ "pages": "1" }))).unwrap();
    assert_eq!(default.width(), 417);
}

#[test]
fn embedded_images_come_out_untouched() {
    let lab = Lab::new();
    let raw = jpeg(&photo(320, 200), 80);
    let exact = photo(90, 70);
    let mut book = album(vec![
        Stream::new(image_dict(320, 200, "DeviceRGB", Some("DCTDecode")), raw.clone()),
        Stream::new(image_dict(90, 70, "DeviceRGB", None), exact.clone().into_raw()),
        // The first one again, as a separate object, and a dot too small to matter.
        Stream::new(image_dict(320, 200, "DeviceRGB", Some("DCTDecode")), raw.clone()),
        Stream::new(image_dict(4, 4, "DeviceRGB", None), vec![7; 48]),
    ]);
    let mask = book.doc.add_object(Stream::new(image_dict(50, 50, "DeviceGray", None), vec![128; 2_500]));
    let mut dict = image_dict(50, 50, "DeviceGray", None);
    dict.set("SMask", mask);
    let id = book.doc.add_object(Stream::new(dict, vec![40; 2_500]));
    let resources = dictionary! { "Resources" => dictionary! { "XObject" => dictionary! { "I" => id } } };
    let a = lab.save("a.pdf", book.page(b"q 100 0 0 100 0 0 cm /I Do /I Do Q", resources).done());
    let out = lab.run_all("pdf.extract_images", &[&a], json!({})).outputs;
    let names: Vec<_> = out.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["saída-001.jpg", "saída-002.png", "saída-003.png"]);
    assert_eq!(std::fs::read(&out[0]).unwrap(), raw);
    assert_eq!(image::open(&out[1]).unwrap().into_rgb8(), exact);
    let DynamicImage::ImageLumaA8(soft) = image::open(&out[2]).unwrap() else { panic!("expected gray with opacity") };
    assert_eq!(soft.get_pixel(20, 20).0, [40, 128]);

    let only_text = lab.save("b.pdf", rgb_book());
    assert_eq!(lab.fails("pdf.extract_images", &only_text, json!({})).code, ErrorCode::NothingToDo);
}

#[test]
fn a_document_survives_a_round_trip_through_images() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let pages = lab.run_all("pdf.to_images", &[&a], json!({ "dpi": 96 })).outputs;
    let inputs: Vec<&Path> = pages.iter().map(PathBuf::as_path).collect();
    let back = lab.run_all("pdf.from_images", &inputs, json!({})).outputs.remove(0);
    assert_eq!(colors(&back), [RED, GREEN, BLUE]);
    let mut out = vec![];
    image::codecs::png::PngEncoder::new(&mut out).write_image(&[0; 3], 1, 1, image::ExtendedColorType::Rgb8).unwrap();
    let dot = lab.file("ponto.png", out);
    assert_eq!(crate::page_count(&lab.run_all("pdf.from_images", &[&dot], json!({})).outputs[0], None).unwrap(), 1);
}
