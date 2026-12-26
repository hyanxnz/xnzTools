use crate::lab::*;
use serde_json::json;
use std::path::Path;
use xnz_core::{CancelToken, ErrorCode, Note};
use xnz_media::{Hdr, StreamKind};

fn codec(lab: &Lab, path: &Path) -> String {
    lab.info(path).video().unwrap().codec.clone()
}

#[test]
fn convert_remuxes_compatible_streams() {
    let lab = lab!();
    let src = lab.rgb("a.mkv");
    let done = lab.run("video.convert", &src, defaults()).unwrap();
    assert_eq!(done.note, Some(Note::new("remuxed")));
    let out = &done.outputs[0];
    assert_eq!(out.extension().unwrap(), "mp4");
    let (before, after) = (lab.info(&src), lab.info(out));
    assert_eq!(after.video().unwrap().codec, "h264");
    // Matroska audio is Vorbis or similar by default here, which MP4 cannot carry comfortably.
    assert_eq!(after.audio().unwrap().codec, "aac");
    close(after.duration.unwrap(), before.duration.unwrap(), 0.1);
    color(lab.pixel(out, 1.5, 0.5, 0.5), GREEN);
}

#[test]
fn convert_to_every_format() {
    let lab = lab!();
    let src = lab.rgb("São João 🎉 [1].mp4");
    for (format, video, audio) in
        [("webm", "vp9", "opus"), ("avi", "mpeg4", "mp3"), ("mov", "h264", "aac"), ("mkv", "h264", "aac")]
    {
        let out = lab.one("video.convert", &src, json!({"format": format}));
        let info = lab.info(&out);
        assert_eq!((info.video().unwrap().codec.as_str(), info.audio().unwrap().codec.as_str()), (video, audio), "{format}");
        close(info.duration.unwrap(), 3.0, 0.15);
        color(lab.pixel(&out, 0.5, 0.5, 0.5), RED);
        color(lab.pixel(&out, 2.5, 0.5, 0.5), BLUE);
        close(lab.level(&out, 1.0, 2.0), lab.level(&src, 1.0, 2.0), 1.0);
    }
}

#[test]
fn convert_with_a_chosen_codec() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    for (name, expected) in [("h265", "hevc"), ("av1", "av1")] {
        let out = lab.one("video.convert", &src, json!({"codec": name, "quality": "small"}));
        assert_eq!(codec(&lab, &out), expected);
        color(lab.pixel(&out, 1.5, 0.5, 0.5), GREEN);
    }
    let e = lab.run("video.convert", &src, json!({"codec": "h264", "format": "webm"})).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("codec"));
    let e = lab.run("video.convert", &src, json!({"codec": "copy", "format": "webm"})).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("codec"));
}

#[test]
fn convert_keeps_tracks_and_drops_what_does_not_fit() {
    let lab = lab!();
    let srt = lab.path("s.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nOlá\n").unwrap();
    let base = lab.rgb("base.mp4");
    let src = lab.make(
        "tracks.mkv",
        &[
            "-i",
            base.to_str().unwrap(),
            "-i",
            srt.to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "0:a",
            "-map",
            "0:a",
            "-map",
            "1",
            "-c",
            "copy",
            "-metadata:s:a:1",
            "language=por",
        ],
    );
    let mp4 = lab.info(&lab.one("video.convert", &src, defaults()));
    assert_eq!(mp4.of(StreamKind::Audio).count(), 2);
    assert_eq!(mp4.of(StreamKind::Audio).nth(1).unwrap().language.as_deref(), Some("por"));
    assert_eq!(mp4.of(StreamKind::Subtitle).next().unwrap().codec, "mov_text");
    let avi = lab.info(&lab.one("video.convert", &src, json!({"format": "avi"})));
    assert_eq!(avi.of(StreamKind::Subtitle).count(), 0);
}

#[test]
fn hdr_becomes_ordinary_video_with_natural_brightness() {
    let lab = lab!();
    // Middle gray encoded for HLG with BT.2020 colors, as phones record.
    let src = lab.make(
        "hdr.mov",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=gray:s=320x180:r=30:d=1,format=yuv420p10le",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error:colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc",
            "-color_trc",
            "arib-std-b67",
            "-color_primaries",
            "bt2020",
            "-colorspace",
            "bt2020nc",
        ],
    );
    let before = lab.info(&src);
    assert_eq!(before.video().unwrap().hdr, Some(Hdr::Hlg));
    // Remuxing keeps HDR as it is; asking for H.264 converts it.
    assert!(lab.info(&lab.one("video.convert", &src, defaults())).video().unwrap().hdr.is_some());
    let out = lab.one("video.convert", &src, json!({"codec": "h264"}));
    let v = lab.info(&out).video().unwrap().clone();
    assert_eq!((v.codec.as_str(), v.hdr, v.bit_depth), ("h264", None, 8));
    let [r, g, b] = lab.pixel(&out, 0.5, 0.5, 0.5);
    assert!((90..=200).contains(&g) && (r - g).abs() < 12 && (b - g).abs() < 12, "{r} {g} {b}");
    // Edits stay in HDR.
    let kept = lab.one("video.rotate", &src, defaults());
    let v = lab.info(&kept).video().unwrap().clone();
    assert_eq!((v.codec.as_str(), v.hdr, v.bit_depth), ("hevc", Some(Hdr::Hlg), 10));
}

#[test]
fn compress_shrinks_or_leaves_alone() {
    let lab = lab!();
    let heavy = lab.make(
        "heavy.mp4",
        &["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-c:v", "libx264", "-crf", "1", "-pix_fmt", "yuv420p"],
    );
    let out = lab.one("video.compress", &heavy, defaults());
    let (a, b) = (std::fs::metadata(&heavy).unwrap().len(), std::fs::metadata(&out).unwrap().len());
    assert!(b < a / 2, "{b} of {a}");
    assert_eq!(lab.info(&out).video().unwrap().display_size(), (640, 360));

    let light = lab.make(
        "light.mp4",
        &["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-c:v", "libx264", "-crf", "40", "-pix_fmt", "yuv420p"],
    );
    let done = lab.run("video.compress", &light, defaults()).unwrap();
    assert_eq!(done.note, Some(Note::new("already_optimal")));
    assert_eq!(std::fs::read(&done.outputs[0]).unwrap(), std::fs::read(&light).unwrap());
}

#[test]
fn compress_to_a_size_fits() {
    let lab = lab!();
    let noisy = "testsrc2=s=640x360:r=30:d=3,noise=alls=40:allf=t";
    let src = lab.make(
        "noisy.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            noisy,
            "-f",
            "lavfi",
            "-i",
            "sine=440:d=3",
            "-c:v",
            "libx264",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    for limit in [600_000u64, 120_000] {
        let out = lab.one("video.compress", &src, json!({"mode": "max_size", "max_size": limit}));
        let size = std::fs::metadata(&out).unwrap().len();
        assert!(size <= limit && size > limit / 3, "{size} for {limit}");
        let info = lab.info(&out);
        close(info.duration.unwrap(), 3.0, 0.15);
        assert!(info.audio().is_some());
    }
    let e = lab.run("video.compress", &src, json!({"mode": "max_size", "max_size": 5_000})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unreachable);
    let done = lab.run("video.compress", &src, json!({"mode": "max_size", "max_size": "1 GB"})).unwrap();
    assert_eq!(done.note, Some(Note::new("already_fits")));
}

#[test]
fn compress_to_a_size_with_other_codecs() {
    let lab = lab!();
    let noisy = "testsrc2=s=320x180:r=30:d=2,noise=alls=40:allf=t";
    let src = lab.make("n.mp4", &["-f", "lavfi", "-i", noisy, "-c:v", "libx264", "-crf", "10", "-pix_fmt", "yuv420p"]);
    let webm = lab.make("n.webm", &["-i", src.to_str().unwrap(), "-c:v", "libvpx", "-b:v", "4M"]);
    for (input, codec, expected) in [(&src, "h265", "hevc"), (&src, "av1", "av1"), (&webm, "auto", "vp9")] {
        let out = lab.one("video.compress", input, json!({"mode": "max_size", "max_size": 100_000, "codec": codec}));
        assert!(std::fs::metadata(&out).unwrap().len() <= 100_000);
        assert_eq!(self::codec(&lab, &out), expected);
        assert_eq!(out.extension(), input.extension());
    }
}

#[test]
fn trim_precise_and_fast() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let out = lab.one("video.trim", &src, json!({"start": "1.2", "end": "2.5"}));
    let info = lab.info(&out);
    close(info.duration.unwrap(), 1.3, 0.06);
    color(lab.pixel(&out, 0.1, 0.5, 0.5), GREEN);
    color(lab.pixel(&out, 1.1, 0.5, 0.5), BLUE);

    // A keyframe every second makes this copy land exactly on the cut.
    let keyed = lab.make("keyed.mp4", &["-i", src.to_str().unwrap(), "-c:v", "libx264", "-g", "30", "-c:a", "copy"]);
    let out = lab.one("video.trim", &keyed, json!({"start": "1", "end": "2", "precise": false}));
    close(lab.info(&out).duration.unwrap(), 1.0, 0.1);
    color(lab.pixel(&out, 0.3, 0.5, 0.5), GREEN);

    assert_eq!(lab.run("video.trim", &src, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
    assert_eq!(lab.run("video.trim", &src, json!({"start": "10"})).unwrap_err().param.as_deref(), Some("start"));
    assert_eq!(lab.run("video.trim", &src, json!({"start": "2", "end": "1"})).unwrap_err().param.as_deref(), Some("end"));
}

#[test]
fn join_copies_twins() {
    let lab = lab!();
    let clips = [lab.rgb("it's a.mp4"), lab.rgb("ção (b).mp4")];
    let done = lab.run_all("video.join", &clips, defaults(), &CancelToken::default()).unwrap();
    assert_eq!(done.note, Some(Note::new("remuxed")));
    let out = &done.outputs[0];
    close(lab.info(out).duration.unwrap(), 6.0, 0.15);
    color(lab.pixel(out, 2.5, 0.5, 0.5), BLUE);
    color(lab.pixel(out, 3.5, 0.5, 0.5), RED);
    color(lab.pixel(out, 5.5, 0.5, 0.5), BLUE);
}

#[test]
fn join_normalizes_strangers() {
    let lab = lab!();
    let first = lab.rgb("a.mp4");
    let silent = lab.make("tall.webm", &["-f", "lavfi", "-i", "color=white:s=180x320:r=24:d=1", "-c:v", "libvpx"]);
    let odd = lab.make(
        "c.mkv",
        &["-f", "lavfi", "-i", &timeline("641x361", 50), "-f", "lavfi", "-i", "sine=880:r=22050:d=3", "-pix_fmt", "yuv444p"],
    );
    let out = lab.run_all("video.join", &[first, silent, odd], defaults(), &CancelToken::default()).unwrap().outputs.remove(0);
    let info = lab.info(&out);
    let v = info.video().unwrap();
    assert_eq!((v.display_size(), v.codec.as_str(), v.fps.unwrap().round()), ((320, 180), "h264", 30.0));
    close(info.duration.unwrap(), 7.0, 0.15);
    color(lab.pixel(&out, 2.5, 0.5, 0.5), BLUE);
    color(lab.pixel(&out, 3.5, 0.5, 0.5), WHITE);
    color(lab.pixel(&out, 3.5, 0.0, 0.5), [0, 0, 0]);
    color(lab.pixel(&out, 4.5, 0.5, 0.5), RED);
    // Sound, silence for the clip without any, then the other tone, still in sync.
    let pcm = lab.pcm(&out);
    assert!(rms(&pcm, 1.0, 2.0) > -25.0 && rms(&pcm, 3.2, 3.8) < -60.0 && rms(&pcm, 5.0, 6.0) > -25.0);
    close(frequency(&pcm, 5.0, 6.0), 880.0, 5.0);
}

#[test]
fn audio_in_every_format_and_mute() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    for (format, codec) in
        [("mp3", "mp3"), ("m4a", "aac"), ("opus", "opus"), ("wav", "pcm_s16le"), ("flac", "flac"), ("original", "aac")]
    {
        let out = lab.one("video.audio", &src, json!({"format": format}));
        let info = lab.info(&out);
        assert!(info.video().is_none());
        assert_eq!(info.audio().unwrap().codec, codec);
        close(info.duration.unwrap(), 3.0, 0.1);
        close(frequency(&lab.pcm(&out), 1.0, 2.0), 440.0, 3.0);
    }
    assert_eq!(lab.run("video.audio", &src, json!({"track": 2})).unwrap_err().param.as_deref(), Some("track"));

    let mute = lab.one("video.mute", &src, defaults());
    let info = lab.info(&mute);
    assert!(info.audio().is_none());
    assert_eq!(info.video().unwrap().setup_hash, lab.info(&src).video().unwrap().setup_hash);
    assert_eq!(lab.run("video.mute", &mute, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
    assert_eq!(lab.run("video.audio", &mute, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn gif_and_webp() {
    use image::AnimationDecoder;
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let gif = lab.one("video.gif", &src, json!({"start": "0.5", "duration": 2, "width": 200, "fps": 10}));
    let decoder = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(std::fs::File::open(&gif).unwrap())).unwrap();
    let frames = decoder.into_frames().collect_frames().unwrap();
    assert_eq!(frames.len(), 20);
    let (w, h) = frames[0].buffer().dimensions();
    assert!(w == 200 && (112..=113).contains(&h), "{w}x{h}");
    let middle = |i: usize| {
        let p = frames[i].buffer().get_pixel(100, 56).0;
        [0, 1, 2].map(|c| i32::from(p[c]))
    };
    color(middle(1), RED);
    color(middle(10), GREEN);
    color(middle(18), BLUE);

    let webp = lab.one("video.gif", &src, json!({"format": "webp", "start": "0.5", "duration": 1, "width": 500}));
    let decoder = image::codecs::webp::WebPDecoder::new(std::io::BufReader::new(std::fs::File::open(&webp).unwrap())).unwrap();
    assert!(decoder.has_animation());
    let frames = decoder.into_frames().collect_frames().unwrap();
    // Never wider than the source.
    assert_eq!(frames[0].buffer().dimensions(), (320, 180));
    let last = frames[frames.len() - 1].buffer().get_pixel(160, 90).0;
    color([0, 1, 2].map(|c| i32::from(last[c])), GREEN);
}

#[test]
fn speed_changes_time_and_optionally_pitch() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let fast = lab.one("video.speed", &src, defaults());
    let info = lab.info(&fast);
    close(info.duration.unwrap(), 1.5, 0.1);
    close(info.video().unwrap().fps.unwrap(), 30.0, 0.5);
    color(lab.pixel(&fast, 0.75, 0.5, 0.5), GREEN);
    close(frequency(&lab.pcm(&fast), 0.4, 1.2), 440.0, 6.0);

    let slow = lab.one("video.speed", &src, json!({"speed": 0.5, "audio": "shift_pitch"}));
    close(lab.info(&slow).duration.unwrap(), 6.0, 0.15);
    color(lab.pixel(&slow, 3.0, 0.5, 0.5), GREEN);
    close(frequency(&lab.pcm(&slow), 1.0, 5.0), 220.0, 3.0);

    let dropped = lab.one("video.speed", &src, json!({"speed": 4, "audio": "drop"}));
    assert!(lab.info(&dropped).audio().is_none());
    assert_eq!(lab.run("video.speed", &src, json!({"speed": 1})).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn resize_uses_the_shorter_side_and_never_enlarges() {
    let lab = lab!();
    let tall = lab.make("tall.mp4", &["-f", "lavfi", "-i", "testsrc2=s=720x1280:r=60:d=1", "-pix_fmt", "yuv420p"]);
    let out = lab.info(&lab.one("video.resize", &tall, json!({"resolution": "360", "fps": "30"})));
    let v = out.video().unwrap();
    assert_eq!((v.display_size(), v.fps.unwrap().round()), ((360, 640), 30.0));

    let small = lab.corners("small.mp4");
    let done = lab.run("video.resize", &small, defaults()).unwrap();
    assert_eq!(done.note, Some(Note::new("already_small_enough")));
    let grown = lab.one("video.resize", &small, json!({"resolution": "360", "upscale": true}));
    assert_eq!(lab.info(&grown).video().unwrap().display_size(), (640, 360));
    let custom = lab.one("video.resize", &small, json!({"resolution": "custom", "width": 100}));
    assert_eq!(lab.info(&custom).video().unwrap().display_size(), (100, 56));
    color(lab.pixel(&custom, 1.0, 0.1, 0.1), RED);
}

#[test]
fn crop_by_shape_and_by_area() {
    let lab = lab!();
    let src = lab.corners("c.mp4");
    let out = lab.one("video.crop", &src, json!({"ratio": "1:1", "position": "right"}));
    assert_eq!(lab.info(&out).video().unwrap().display_size(), (180, 180));
    color(lab.pixel(&out, 1.0, 0.9, 0.1), GREEN);
    color(lab.pixel(&out, 1.0, 0.9, 0.9), WHITE);
    let area = json!({"ratio": "custom", "x": 0, "y": 90, "width": 160, "height": 90});
    let out = lab.one("video.crop", &src, area);
    assert_eq!(lab.info(&out).video().unwrap().display_size(), (160, 90));
    color(lab.pixel(&out, 1.0, 0.5, 0.5), BLUE);
    let e = lab.run("video.crop", &src, json!({"ratio": "custom", "x": 300, "width": 100})).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("width"));
}

#[test]
fn rotate_and_flip() {
    let lab = lab!();
    let src = lab.corners("c.mp4");
    let out = lab.one("video.rotate", &src, defaults());
    let v = lab.info(&out).video().unwrap().clone();
    assert_eq!((v.width, v.height, v.rotation), (180, 320, 0));
    // Clockwise: the top left corner moves to the top right.
    color(lab.pixel(&out, 1.0, 0.9, 0.1), RED);
    color(lab.pixel(&out, 1.0, 0.9, 0.9), GREEN);
    let out = lab.one("video.rotate", &src, json!({"angle": "0", "flip": "horizontal"}));
    color(lab.pixel(&out, 1.0, 0.1, 0.1), GREEN);
}

#[test]
fn rotation_flags_of_phone_videos_are_honored() {
    let lab = lab!();
    let flat = lab.corners("flat.mp4");
    let phone = lab.make("phone.mp4", &["-display_rotation", "-90", "-i", flat.to_str().unwrap(), "-c", "copy"]);
    let v = lab.info(&phone).video().unwrap().clone();
    assert_eq!((v.rotation, v.display_size()), (90, (180, 320)));
    // Cropping works on the picture as seen, and the result is upright without a flag.
    let out = lab.one("video.crop", &phone, json!({"ratio": "1:1", "position": "top"}));
    let v = lab.info(&out).video().unwrap().clone();
    assert_eq!((v.width, v.height, v.rotation), (180, 180, 0));
    color(lab.pixel(&out, 1.0, 0.9, 0.1), RED);
    // Matroska players ignore the flag, so this conversion has to turn the pixels.
    let mkv = lab.one("video.convert", &phone, json!({"format": "mkv"}));
    let v = lab.info(&mkv).video().unwrap().clone();
    assert_eq!((v.width, v.height), (180, 320));
}

#[test]
fn frames_in_every_mode() {
    let lab = lab!();
    let src = lab.rgb("100% [a].mp4");
    let pick = |params| lab.run("video.frames", &src, params).unwrap().outputs;
    let at = |p: &Path| lab.pixel(p, 0.0, 0.5, 0.5);

    let three = pick(json!({"count": 3}));
    assert_eq!(three.len(), 3);
    assert!(three[0].parent().unwrap().ends_with("100% [a]-frames"));
    for (f, c) in three.iter().zip([RED, GREEN, BLUE]) {
        color(at(f), c);
    }
    let timed = pick(json!({"mode": "interval", "every": 0.5, "format": "jpg"}));
    assert_eq!(timed.len(), 6);
    color(at(&timed[0]), RED);
    color(at(&timed[2]), GREEN);
    let all = pick(json!({"mode": "all", "start": "1", "end": "1.5"}));
    assert_eq!(all.len(), 15);
    color(at(&all[7]), GREEN);
    let single = pick(json!({"mode": "single", "time": "2.5"}));
    assert_eq!(single.len(), 1);
    color(at(&single[0]), BLUE);
    // The very end still gives the last frame.
    color(at(&pick(json!({"mode": "single", "time": "3"}))[0]), BLUE);
    assert_eq!(lab.run("video.frames", &src, json!({"mode": "single", "time": "9"})).unwrap_err().param.as_deref(), Some("time"));
}

#[test]
fn frames_far_apart_are_seeked() {
    let lab = lab!();
    let long = "color=red:s=64x64:r=5:d=10[a];color=lime:s=64x64:r=5:d=10[b];[a][b]concat=n=2";
    let src = lab.make("long.mp4", &["-f", "lavfi", "-i", long, "-pix_fmt", "yuv420p"]);
    let two = lab.run("video.frames", &src, json!({"count": 2})).unwrap().outputs;
    color(lab.pixel(&two[0], 0.0, 0.5, 0.5), RED);
    color(lab.pixel(&two[1], 0.0, 0.5, 0.5), GREEN);
}

#[test]
fn contact_sheet() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let params = json!({"columns": 3, "rows": 1, "width": 640, "format": "png", "background": "#ffffff", "timestamps": false});
    let out = lab.one("video.sheet", &src, params);
    let img = image::open(&out).unwrap().to_rgb8();
    assert!((620..=640).contains(&img.width()), "{}", img.width());
    let px = |x: f64| {
        let p = img.get_pixel((f64::from(img.width()) * x) as u32, img.height() / 2).0;
        [0, 1, 2].map(|c| i32::from(p[c]))
    };
    color(px(0.17), RED);
    color(px(0.5), GREEN);
    color(px(0.83), BLUE);
    color([0, 1, 2].map(|c| i32::from(img.get_pixel(0, 0).0[c])), WHITE);

    // Labels: white text appears near the bottom right of a red cell.
    let labeled = lab.one("video.sheet", &src, json!({"columns": 3, "rows": 1, "width": 1200, "format": "png"}));
    let img = image::open(&labeled).unwrap().to_rgb8();
    let first_cell = img.enumerate_pixels().filter(|(x, _, _)| *x < img.width() / 3);
    let white = first_cell.filter(|(_, _, p)| p.0.iter().all(|c| *c > 220)).count();
    assert!(white > 20, "no timestamp drawn");
}

#[test]
fn subtitles_with_a_hostile_path() {
    let lab = lab!();
    let video = lab.make("it's [v], 100%.mp4", &["-f", "lavfi", "-i", "color=black:s=640x360:r=30:d=3", "-pix_fmt", "yuv420p"]);
    // Windows-1252, as many Brazilian subtitles still are.
    let srt = lab.path("d'água; [x], ção = 1/legenda é.srt");
    std::fs::write(&srt, b"1\r\n00:00:01,000 --> 00:00:02,000\r\nA\xe7\xe3o e emo\xe7\xe3o: voc\xea n\xe3o est\xe1 s\xf3\r\n")
        .unwrap();
    let file = srt.to_str().unwrap();

    let burned = lab.one("video.subtitles", &video, json!({"file": file}));
    let bright = |t: &str| {
        let shot = lab.make(&format!("shot{t}.png"), &["-ss", t, "-i", burned.to_str().unwrap(), "-frames:v", "1"]);
        let img = image::open(shot).unwrap().to_luma8();
        img.enumerate_pixels().filter(|(_, y, p)| *y > 240 && p.0[0] > 200).count()
    };
    assert!(bright("1.5") > 200, "text missing");
    assert_eq!(bright("0.5"), 0);

    for (ext, codec) in [("mp4", "mov_text"), ("mkv", "subrip"), ("webm", "webvtt")] {
        let source = lab.one("video.convert", &video, json!({"format": ext}));
        let out = lab.one("video.subtitles", &source, json!({"mode": "embed", "file": file, "language": "por"}));
        let s = lab.info(&out).of(StreamKind::Subtitle).next().unwrap().clone();
        assert_eq!((s.codec.as_str(), s.language.as_deref()), (codec, Some("por")), "{ext}");
        let back = lab.one("video.subtitles", &out, json!({"mode": "extract"}));
        assert_eq!(back.extension().unwrap(), "srt");
        let text = std::fs::read_to_string(back).unwrap();
        assert!(text.contains("Ação e emoção: você não está só") && text.contains("00:00:01,000 --> 00:00:02,000"), "{text}");
    }
    assert_eq!(lab.run("video.subtitles", &video, json!({"mode": "extract"})).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn platforms() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let done = lab.run("video.platform", &src, defaults()).unwrap();
    assert_eq!(done.note, Some(Note::new("already_fits")));

    let webm = lab.make(
        "big.webm",
        &["-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=1", "-c:v", "libvpx", "-deadline", "realtime", "-b:v", "8M"],
    );
    let out = lab.one("video.platform", &webm, json!({"platform": "whatsapp"}));
    let info = lab.info(&out);
    let v = info.video().unwrap();
    assert_eq!((v.codec.as_str(), v.display_size(), v.pix_fmt.as_deref()), ("h264", (1280, 720), Some("yuv420p")));
    assert!(info.size <= 64_000_000);
}

#[test]
fn telegram_sticker_rules() {
    let lab = lab!();
    let noisy = "testsrc2=s=640x360:r=60:d=5,noise=alls=60:allf=t";
    let src = lab.make(
        "n.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            noisy,
            "-f",
            "lavfi",
            "-i",
            "sine=440:d=5",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let done = lab.run("video.platform", &src, json!({"platform": "telegram_sticker", "start": "1"})).unwrap();
    assert_eq!(done.note, Some(Note::new("cut_to").arg("seconds", 3.0)));
    let info = lab.info(&done.outputs[0]);
    let v = info.video().unwrap();
    assert_eq!((v.codec.as_str(), v.width, info.audio().is_none()), ("vp9", 512, true));
    assert!(v.height <= 512 && v.fps.unwrap() <= 30.01 && info.duration.unwrap() <= 3.0 && info.size <= 256_000, "{info:?}");
}

#[test]
fn info_report() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let report = lab.run("media.info", &src, defaults()).unwrap().report.unwrap();
    let find = |group: &str, label: &str| {
        let g = report["groups"].as_array().unwrap().iter().find(|g| g["key"] == group).unwrap();
        g["rows"].as_array().unwrap().iter().find(|r| r["label"] == label).unwrap()["value"].as_str().unwrap().to_string()
    };
    assert_eq!(find("video", "resolution"), "320 × 180");
    assert_eq!(find("video", "fps"), "30");
    assert_eq!(find("video", "range"), "SDR");
    assert!(find("container", "duration").starts_with("00:00:03.0") || find("container", "duration") == "00:00:03.000");
    assert!(find("audio", "codec").starts_with("aac"));
    for g in report["groups"].as_array().unwrap() {
        for l in std::iter::once(&g["key"]).chain(g["rows"].as_array().unwrap().iter().map(|r| &r["label"])) {
            assert!(xnz_media::INFO_LABELS.contains(&l.as_str().unwrap()), "{l} has no translation");
        }
    }
}

#[test]
fn thumbnails() {
    let lab = lab!();
    let jpeg = xnz_media::video_thumbnail(&lab.env, &lab.rgb("a.mp4"), 100, None).unwrap();
    let img = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (100, 56));
    color([0, 1, 2].map(|c| i32::from(img.get_pixel(50, 28).0[c])), RED);
    // Asking for a moment past the end gives the last picture.
    for (at, expected) in [(0.0, RED), (99.0, BLUE)] {
        let jpeg = xnz_media::video_thumbnail(&lab.env, &lab.rgb("a.mp4"), 100, Some(at)).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        color([0, 1, 2].map(|c| i32::from(img.get_pixel(50, 28).0[c])), expected);
    }
    let tone = lab.tone("t.wav", 440, 1.0);
    let wave = image::load_from_memory(&xnz_media::waveform(&lab.env, &tone, 200, 40).unwrap()).unwrap().to_rgba8();
    assert_eq!(wave.dimensions(), (200, 40));
    assert!(wave.get_pixel(100, 20).0[3] > 0, "sound is drawn");
    assert_eq!(wave.get_pixel(100, 0).0[3], 0, "the rest stays transparent");
    assert_eq!(xnz_media::video_thumbnail(&lab.env, &tone, 100, None).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn video_without_a_known_duration() {
    let lab = lab!();
    // Written to a pipe, as browsers record: the header never learns the length.
    let src = lab.path("rec.webm");
    let out = std::process::Command::new(&lab.paths.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", &timeline("320x180", 30), "-c:v", "libvpx", "-f", "webm", "-"])
        .output()
        .unwrap();
    std::fs::write(&src, out.stdout).unwrap();
    assert!(lab.info(&src).duration.is_none());
    let out = lab.one("video.trim", &src, json!({"start": "2"}));
    close(lab.info(&out).duration.unwrap(), 1.0, 0.1);
    color(lab.pixel(&out, 0.5, 0.5, 0.5), BLUE);
}

/// The encoder's own signature, which FFmpeg writes in the stream's tags.
fn encoded_by(lab: &Lab, path: &Path) -> String {
    lab.info(path).video().unwrap().tags.get("encoder").cloned().unwrap_or_default()
}

fn gpu_encoders(lab: &Lab) -> Vec<String> {
    let mut registry = xnz_core::Registry::default();
    xnz_media::register(&mut registry);
    let status = registry.get_call("media.status").unwrap()(&xnz_core::CallCtx::standalone(&lab.env), json!({})).unwrap();
    serde_json::from_value(status["gpu_encoders"].clone()).unwrap()
}

#[test]
fn graphics_card_encoding() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let gpu = gpu_encoders(&lab);
    for (name, prefix) in [("h264", "h264_"), ("h265", "hevc_"), ("av1", "av1_")] {
        let done = lab.run("video.convert", &src, json!({"codec": name, "encoder": "gpu", "format": "mkv"}));
        if gpu.iter().any(|e| e.starts_with(prefix)) {
            let out = done.unwrap().outputs.remove(0);
            color(lab.pixel(&out, 1.5, 0.5, 0.5), GREEN);
            assert!(encoded_by(&lab, &out).contains(prefix), "{}", encoded_by(&lab, &out));
        } else {
            println!("no {name} encoder on this graphics card; checking the error only");
            assert_eq!(done.unwrap_err().param.as_deref(), Some("encoder"));
        }
    }
    let small = lab.one("video.convert", &src, json!({"codec": "h264", "format": "mkv"}));
    assert!(encoded_by(&lab, &small).contains("libx264"));
}

#[test]
#[ignore = "takes a long clip; run by hand on a machine with a graphics card"]
fn long_jobs_go_to_the_graphics_card() {
    let lab = lab!();
    let long = "color=red:s=1920x1080:r=30:d=240";
    let src =
        lab.make("long.mp4", &["-f", "lavfi", "-i", long, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]);
    let out = lab.one("video.convert", &src, json!({"codec": "h265", "format": "mkv"}));
    println!("{}", encoded_by(&lab, &out));
    assert_eq!(encoded_by(&lab, &out).contains("hevc_"), gpu_encoders(&lab).iter().any(|e| e.starts_with("hevc_")));
}

#[test]
fn m4v_stays_m4v() {
    let lab = lab!();
    let mp4 = lab.rgb("a.mp4");
    let src = lab.path("a.m4v");
    std::fs::copy(&mp4, &src).unwrap();
    let hevc =
        lab.make("h.mp4", &["-i", mp4.to_str().unwrap(), "-c:v", "libx265", "-x265-params", "log-level=error", "-tag:v", "hvc1"]);
    let src2 = lab.path("h.m4v");
    std::fs::copy(&hevc, &src2).unwrap();
    for s in [&src, &src2] {
        for (tool, params) in
            [("video.mute", json!({})), ("video.trim", json!({"end": "2", "precise": false})), ("video.rotate", json!({}))]
        {
            let out = lab.one(tool, s, params);
            assert_eq!(out.extension().unwrap(), "m4v");
            assert_eq!(codec(&lab, &out), codec(&lab, s), "{tool}");
        }
    }
}
