//! Hostile input, cancellation and process hygiene.

use crate::lab::*;
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use xnz_core::{CancelToken, Env, ErrorCode};

#[test]
fn missing_ffmpeg_is_a_typed_error() {
    // Runs without FFmpeg too, as long as the machine has none; otherwise PATH finds it.
    let env = Env::at("does-not-exist");
    match xnz_media::probe_media(&env, "x.mp4".as_ref()) {
        Err(e) if xnz_media::locate(&env).is_none() => {
            assert_eq!((e.code, e.detail.as_str()), (ErrorCode::MissingComponent, "ffmpeg"));
        }
        other => assert_eq!(other.unwrap_err().code, ErrorCode::NotFound),
    }
}

/// Files that try to make FFmpeg open something else, dressed up as media.
#[test]
fn playlists_in_disguise_are_refused() {
    let lab = lab!();
    let secret = lab.rgb("secret.mp4");
    let url = secret.to_string_lossy().replace('\\', "/");
    let hls = "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3.0,\n";
    let traps = [
        ("concat.mp4", "ffconcat version 1.0\nfile secret.mp4\n".to_string()),
        ("concat-absolute.mkv", format!("ffconcat version 1.0\nfile 'file:{url}'\n")),
        ("list.mp4", format!("{hls}secret.mp4\n#EXT-X-ENDLIST\n")),
        ("list.ts", format!("{hls}file:///{url}\n#EXT-X-ENDLIST\n")),
        ("remote.mp4", format!("{hls}http://127.0.0.1:9/x.ts\n#EXT-X-ENDLIST\n")),
        ("list.mp3", format!("{hls}secret.mp4\n#EXT-X-ENDLIST\n")),
        (
            "dash.mp4",
            format!(
                "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\"><Period><BaseURL>{url}</BaseURL></Period></MPD>"
            ),
        ),
        ("script.avi", format!("AviSource(\"{url}\")")),
        ("sdp.mp4", "v=0\no=- 0 0 IN IP4 127.0.0.1\ns=x\nc=IN IP4 127.0.0.1\nt=0 0\nm=video 5004 RTP/AVP 96\n".to_string()),
    ];
    for (name, body) in traps {
        let trap = lab.path(name);
        std::fs::write(&trap, body).unwrap();
        let started = Instant::now();
        for (tool, params) in [("media.info", json!({})), ("video.convert", json!({})), ("audio.convert", json!({}))] {
            let e = lab.run(tool, &trap, params).unwrap_err();
            assert!(matches!(e.code, ErrorCode::Unsupported | ErrorCode::Corrupt), "{name}: {e}");
        }
        assert!(xnz_media::video_thumbnail(&lab.env, &trap, 100, None).is_err());
        assert!(started.elapsed() < Duration::from_secs(20), "{name} made ffmpeg wait for something");
    }
}

#[test]
fn a_playlist_is_not_a_subtitle() {
    let lab = lab!();
    let video = lab.corners("v.mp4");
    for (name, body) in [
        ("a.srt", "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3.0,\nhttp://127.0.0.1:9/x.vtt\n#EXT-X-ENDLIST\n"),
        ("b.srt", "ffconcat version 1.0\nfile secret.srt\n"),
        ("c.srt", "just some text"),
        ("d.srt", ""),
    ] {
        let file = lab.path(name);
        std::fs::write(&file, body).unwrap();
        for mode in ["burn", "embed"] {
            let e = lab.run("video.subtitles", &video, json!({"mode": mode, "file": file.to_str().unwrap()})).unwrap_err();
            assert!(e.param.as_deref() == Some("file"), "{name} {mode}: {e:?}");
        }
    }
}

#[test]
fn broken_files_are_reported_as_broken() {
    let lab = lab!();
    let good = std::fs::read(lab.rgb("good.mp4")).unwrap();
    let junk: Vec<u8> = (0..50_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    for (name, bytes) in
        [("cut.mp4", &good[..good.len() / 2]), ("junk.mp4", &junk[..]), ("empty.mp4", &[][..]), ("é.mp3", &junk[..200])]
    {
        let path = lab.path(name);
        std::fs::write(&path, bytes).unwrap();
        for tool in ["video.convert", "video.compress", "video.mute", "audio.convert", "media.info"] {
            let e = lab.run(tool, &path, defaults()).unwrap_err();
            assert_eq!(e.code, ErrorCode::Corrupt, "{tool} {name}: {e}");
        }
    }
    assert_eq!(lab.run("media.info", &lab.path("nothing.mp4"), defaults()).unwrap_err().code, ErrorCode::NotFound);
    let tone = lab.tone("t.mp3", 440, 1.0);
    assert_eq!(lab.run("video.convert", &tone, defaults()).unwrap_err().code, ErrorCode::InvalidInput);
}

#[test]
fn damaged_but_playable_files_still_convert() {
    let lab = lab!();
    let mut bytes = std::fs::read(lab.rgb("a.mkv")).unwrap();
    bytes.truncate(bytes.len() * 2 / 3);
    let cut = lab.path("cut.mkv");
    std::fs::write(&cut, bytes).unwrap();
    let out = lab.one("video.convert", &cut, json!({"codec": "h264"}));
    color(lab.pixel(&out, 0.5, 0.5, 0.5), RED);
}

#[test]
fn cancelling_is_prompt() {
    let lab = lab!();
    // Cheap to generate, slow to encode.
    let src = lab.make(
        "big.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1920x1080:r=60:d=20",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "30",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    for (tool, params) in [
        ("video.convert", json!({"codec": "h265", "encoder": "cpu"})),
        ("video.compress", json!({"mode": "max_size", "max_size": 200_000})),
    ] {
        let cancel = CancelToken::default();
        let started = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(1200));
                cancel.cancel();
            });
            let e = lab.run_all(tool, std::slice::from_ref(&src), params, &cancel).unwrap_err();
            assert!(e.is_cancelled(), "{e}");
        });
        assert!(started.elapsed() < Duration::from_millis(2500), "took {:?}", started.elapsed());
    }
}

/// Plays the part of the app in the test below: starts a long encode and never returns.
#[test]
#[ignore = "helper process for `ffmpeg_dies_with_the_app`"]
fn helper_long_encode() {
    let Some(dir) = std::env::var_os("XNZ_TEST_HELPER_DIR").map(PathBuf::from) else { return };
    let lab = lab!();
    let src = dir.join("src.mp4");
    let mut registry = xnz_core::Registry::default();
    xnz_media::register(&mut registry);
    let def = registry.get("video.convert").unwrap();
    let given = json!({"codec": "h265", "encoder": "cpu"});
    let params = xnz_core::Params::resolve(&def.spec.params, given.as_object().unwrap()).unwrap();
    let ctx = xnz_core::Ctx::standalone(&lab.env, &dir, "result");
    if let xnz_core::Runner::Each(run) = def.runner {
        let _ = run(&ctx, &src, &params);
    }
}

#[cfg(windows)]
#[test]
fn ffmpeg_dies_with_the_app() {
    let lab = lab!();
    let src = lab.make(
        "job/src.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1920x1080:r=60:d=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "30",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let dir = src.parent().unwrap();
    let mut app = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "safety::helper_long_encode", "--ignored"])
        .env("XNZ_TEST_HELPER_DIR", dir)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let out = dir.join("result.mp4");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !out.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(out.exists(), "the encode never started");
    std::thread::sleep(Duration::from_millis(200));
    // Terminates without unwinding, like a crash.
    app.kill().unwrap();
    app.wait().unwrap();
    // While ffmpeg lives it keeps the file open, and Windows refuses exclusive access.
    use std::os::windows::fs::OpenOptionsExt;
    let exclusive = || std::fs::OpenOptions::new().write(true).share_mode(0).open(&out);
    let deadline = Instant::now() + Duration::from_secs(3);
    while exclusive().is_err() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    exclusive().expect("ffmpeg outlived the app");
}

#[test]
fn status_and_platform_calls() {
    let env = Env::at("nowhere");
    let mut registry = xnz_core::Registry::default();
    xnz_media::register(&mut registry);
    let ctx = xnz_core::CallCtx::standalone(&env);
    let status = registry.get_call("media.status").unwrap()(&ctx, json!({})).unwrap();
    assert_eq!(status["installed"], xnz_media::locate(&env).is_some());
    if status["installed"] == true {
        assert_eq!(status["source"], "path");
        assert!(std::path::Path::new(status["path"].as_str().unwrap()).is_file());
        assert!(!status["version"].as_str().unwrap().is_empty());
        println!("media.status: {status}");
    }
    let table = registry.get_call("media.platforms").unwrap()(&ctx, json!({})).unwrap();
    let rows = table.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r["source"].as_str().unwrap().starts_with("https://") && r["verified"] == "2026-12-26"));
}
