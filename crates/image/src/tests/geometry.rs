use super::*;
use crate::decode::decode_path;
use serde_json::json;
use xnz_core::ErrorCode;

#[test]
fn resize_modes() {
    let lab = Lab::new();
    let src = lab.file("foto.jpg", jpeg(photo(400, 200)));
    let dims = |p: Value| {
        let (_, b, note) = lab.run("image.resize", &src, p);
        let i = open(&b);
        (i.width(), i.height(), note)
    };
    assert_eq!(dims(json!({"mode": "fit", "width": 100, "height": 100})), (100, 50, None));
    assert_eq!(dims(json!({"mode": "fit", "width": 100, "height": 0})), (100, 50, None));
    assert_eq!(dims(json!({"mode": "cover", "width": 100, "height": 100})), (100, 100, None));
    assert_eq!(dims(json!({"mode": "exact", "width": 90, "height": 130})), (90, 130, None));
    assert_eq!(dims(json!({"mode": "percent", "percent": 25})), (100, 50, None));
    assert_eq!(dims(json!({"mode": "fit", "width": 800, "height": 0})), (400, 200, Some("already_small")));
    assert_eq!(dims(json!({"mode": "fit", "width": 800, "height": 0, "upscale": true})), (800, 400, None));
    assert_eq!(lab.fails("image.resize", &src, json!({"mode": "fit", "width": 0, "height": 0})).code, ErrorCode::InvalidParam);
}

#[test]
fn resizing_keeps_the_animation() {
    let lab = Lab::new();
    for f in [Format::Gif, Format::WebP, Format::Png] {
        let src = lab.file(&format!("filme.{}", f.ext()), movie(f, &[100, 200, 300]));
        let (path, _, _) = lab.run("image.resize", &src, json!({"mode": "percent", "percent": 50}));
        let got = frames(&path);
        assert_eq!(
            got.iter().map(|f| (f.0.width(), f.0.height(), f.1)).collect::<Vec<_>>(),
            [(48, 32, 100), (48, 32, 200), (48, 32, 300)]
        );
        // The yellow square sits where it should in the last frame.
        let p = got[2].0.get_pixel(15, 15).0;
        assert!(p[0] > 200 && p[2] < 90, "{f:?} {p:?}");
    }
}

#[test]
fn crop_by_ratio_and_area() {
    let lab = Lab::new();
    let src = lab.save("quatro.png", &quadrants(200, 100).into());
    let (_, b, _) = lab.run("image.crop", &src, json!({"mode": "ratio", "ratio": "1:1", "position": "right"}));
    let img = open(&b);
    assert_eq!((img.width(), img.height()), (100, 100));
    assert_eq!(corners(&img), "ggbb");
    let (_, b, _) = lab.run("image.crop", &src, json!({"mode": "area", "x": 90, "y": 40, "width": 20, "height": 20}));
    assert_eq!((open(&b).width(), corners(&open(&b)).as_str()), (20, "rgby"));
    // Larger than what is left: stops at the edge.
    let (_, b, _) = lab.run("image.crop", &src, json!({"mode": "area", "x": 150, "y": 0, "width": 500, "height": 0}));
    assert_eq!((open(&b).width(), open(&b).height()), (50, 100));
    let e = lab.fails("image.crop", &src, json!({"mode": "area", "x": 500, "y": 0, "width": 10, "height": 10}));
    assert_eq!(e.code, ErrorCode::InvalidParam);
}

#[test]
fn turns_flips_and_free_angles() {
    let lab = Lab::new();
    let src = lab.save("quatro.png", &quadrants(80, 40).into());
    let run = |p: Value| open(&lab.run("image.rotate", &src, p).1);
    assert_eq!(corners(&run(json!({"turn": "90"}))), "yrgb");
    assert_eq!(corners(&run(json!({"turn": "180"}))), "byrg");
    assert_eq!(corners(&run(json!({"turn": "270"}))), "gbyr");
    assert_eq!(corners(&run(json!({"turn": "0", "flip_horizontal": true}))), "grby".replace("grby", "gryb"));
    let free = run(json!({"turn": "0", "angle": 45}));
    // 80 and 40 at 45 degrees: 120 / sqrt(2) on both sides.
    assert!(free.width().abs_diff(85) <= 1 && free.height().abs_diff(85) <= 1, "{}x{}", free.width(), free.height());
    assert_eq!(free.to_rgba8().get_pixel(1, 1).0[3], 0);
}

#[test]
fn canvas_and_slices() {
    let lab = Lab::new();
    let src = lab.save("quatro.png", &quadrants(200, 100).into());
    let (_, b, _) = lab.run("image.canvas", &src, json!({"mode": "ratio", "ratio": "1:1", "fill": "color", "color": "#ff00ff"}));
    let img = open(&b);
    assert_eq!((img.width(), img.height()), (200, 200));
    assert_eq!(img.to_rgb8().get_pixel(100, 5).0, [255, 0, 255]);
    let (_, b, _) = lab.run("image.canvas", &src, json!({"mode": "padding", "padding": 10, "fill": "transparent", "radius": 50}));
    let img = open(&b).to_rgba8();
    assert_eq!((img.dimensions(), img.get_pixel(3, 3).0[3]), ((220, 120), 0));
    assert_eq!(lab.run("image.canvas", &src, json!({"fill": "blur"})).2, None);

    let out = lab.try_run("image.slices", &[&src], json!({"rows": 2, "columns": 3})).unwrap();
    assert_eq!(out.outputs.len(), 6);
    let tiles: Vec<_> = out.outputs.iter().map(|p| decode_path(p).unwrap().img).collect();
    assert_eq!(tiles[..3].iter().map(|t| t.width()).sum::<u32>(), 200);
    assert_eq!(tiles[0].to_rgb8().get_pixel(0, 0).0, [220, 20, 20]);
    assert_eq!(tiles[5].to_rgb8().get_pixel(5, 5).0, [20, 20, 220]);
    assert_eq!(
        lab.fails("image.slices", &lab.save("p.png", &photo(2, 2).into()), json!({"columns": 9})).code,
        ErrorCode::InvalidParam
    );
}

#[test]
fn broken_files_give_errors() {
    let lab = Lab::new();
    for path in broken(&lab) {
        for tool in
            ["image.resize", "image.crop", "image.rotate", "image.canvas", "image.slices", "image.adjust", "image.platform"]
        {
            lab.fails(tool, &path, json!({}));
        }
    }
}
