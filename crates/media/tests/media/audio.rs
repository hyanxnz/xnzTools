use crate::lab::*;
use serde_json::json;
use std::path::PathBuf;
use xnz_core::{CancelToken, ErrorCode, Note};
use xnz_media::StreamKind;

/// A tagged MP3 with cover art.
fn song(lab: &Lab) -> PathBuf {
    let cover = lab.make("cover.png", &["-f", "lavfi", "-i", "color=orange:s=300x300", "-frames:v", "1"]);
    lab.make(
        "Canção.mp3",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=440:d=3",
            "-i",
            cover.to_str().unwrap(),
            "-map",
            "0",
            "-map",
            "1",
            "-disposition:v",
            "attached_pic",
            "-metadata",
            "title=Título",
            "-metadata",
            "artist=Artista",
            "-b:a",
            "192k",
        ],
    )
}

#[test]
fn convert_keeps_tags_and_cover() {
    let lab = lab!();
    let src = song(&lab);
    for (format, codec, cover) in [
        ("m4a", "aac", 1),
        ("flac", "flac", 1),
        ("opus", "opus", 0),
        ("ogg", "vorbis", 0),
        ("wav", "pcm_s16le", 0),
        ("mp3", "mp3", 1),
    ] {
        let out = lab.one("audio.convert", &src, json!({"format": format}));
        let info = lab.info(&out);
        let audio = info.audio().unwrap();
        assert_eq!((audio.codec.as_str(), info.of(StreamKind::Cover).count()), (codec, cover), "{format}");
        let title = info.tags.get("title").or_else(|| audio.tags.get("title"));
        assert_eq!(title.map(String::as_str), Some("Título"), "{format}");
        close(info.duration.unwrap(), 3.0, 0.1);
        let pcm = lab.pcm(&out);
        close(frequency(&pcm, 1.0, 2.0), 440.0, 3.0);
        close(rms(&pcm, 1.0, 2.0), lab.level(&src, 1.0, 2.0), 0.7);
    }
}

#[test]
fn convert_from_ogg_keeps_tags_and_honors_options() {
    let lab = lab!();
    let ogg =
        lab.make("a.ogg", &["-f", "lavfi", "-i", "sine=440:d=2", "-ac", "2", "-c:a", "libvorbis", "-metadata", "title=Olá"]);
    let out = lab.one("audio.convert", &ogg, json!({"bitrate": "96", "channels": "mono", "sample_rate": "22050"}));
    let info = lab.info(&out);
    let a = info.audio().unwrap();
    assert_eq!((a.channels, a.sample_rate, info.tags.get("title").map(String::as_str)), (1, 22050, Some("Olá")));
    // Also straight from video, with an awkward surround layout.
    let surround = "anoisesrc=d=1:a=0.1,aformat=channel_layouts=mono,pan=5.1(side)|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0";
    let mkv = lab.make("s.mkv", &["-f", "lavfi", "-i", "color=red:s=64x64:d=1", "-f", "lavfi", "-i", surround, "-c:a", "ac3"]);
    for format in ["opus", "mp3", "m4a", "ogg"] {
        let channels = lab.info(&lab.one("audio.convert", &mkv, json!({"format": format}))).audio().unwrap().channels;
        assert_eq!(channels, if format == "mp3" { 2 } else { 6 }, "{format}");
    }
}

#[test]
fn trim_copies_or_fades() {
    let lab = lab!();
    let src = song(&lab);
    let out = lab.one("audio.trim", &src, json!({"start": "1", "end": "2.5"}));
    let info = lab.info(&out);
    close(info.duration.unwrap(), 1.5, 0.06);
    assert_eq!((info.of(StreamKind::Cover).count(), info.tags["title"].as_str()), (1, "Título"));

    let wav = lab.tone("t.wav", 440, 3.0);
    let out = lab.one("audio.trim", &wav, json!({"end": "2", "fade_in": 0.5, "fade_out": 1}));
    let pcm = lab.pcm(&out);
    close(pcm.len() as f64 / 48_000.0, 2.0, 0.005);
    let middle = rms(&pcm, 0.6, 0.9);
    assert!(rms(&pcm, 0.0, 0.05) < middle - 15.0 && rms(&pcm, 1.9, 2.0) < middle - 15.0);
    assert_eq!(lab.run("audio.trim", &wav, json!({"end": "1", "fade_out": 2})).unwrap_err().param.as_deref(), Some("fade_out"));
    assert_eq!(lab.run("audio.trim", &wav, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn join_with_and_without_crossfade() {
    let lab = lab!();
    let clips = [lab.tone("it's.mp3", 440, 2.0), lab.tone("b [2].wav", 880, 2.0), lab.tone("c.flac", 440, 2.0)];
    let run = |params| lab.run_all("audio.join", &clips, params, &CancelToken::default()).unwrap().outputs.remove(0);
    let plain = run(defaults());
    assert_eq!(plain.extension().unwrap(), "mp3");
    let pcm = lab.pcm(&plain);
    close(pcm.len() as f64 / 48_000.0, 6.0, 0.15);
    close(frequency(&pcm, 2.5, 3.5), 880.0, 5.0);
    close(frequency(&pcm, 4.5, 5.5), 440.0, 5.0);
    let faded = lab.pcm(&run(json!({"crossfade": 1, "format": "flac"})));
    close(faded.len() as f64 / 48_000.0, 4.0, 0.1);
    close(frequency(&faded, 0.2, 0.9), 440.0, 5.0);
    let e = lab.run_all("audio.join", &clips, json!({"crossfade": 5}), &CancelToken::default()).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("crossfade"));
}

#[test]
fn normalize_reaches_the_target() {
    let lab = lab!();
    let quiet = lab.make("quiet.wav", &["-f", "lavfi", "-i", "sine=1000:d=5,volume=-20dB", "-ac", "2"]);
    let note = lab.run("audio.normalize", &quiet, defaults()).unwrap();
    assert_eq!(note.note.as_ref().unwrap().code, "loudness");
    let out = &note.outputs[0];
    // Measuring the result again finds nothing left to do.
    let again = lab.run("audio.normalize", out, defaults()).unwrap();
    assert_eq!(again.note.unwrap().code, "already_normalized");
    let info = lab.info(out);
    assert_eq!((info.audio().unwrap().sample_rate, info.audio().unwrap().codec.as_str()), (44100, "pcm_s16le"));
    let podcast = lab.one("audio.normalize", &quiet, json!({"target": "podcast"}));
    close(lab.level(&podcast, 1.0, 4.0), lab.level(out, 1.0, 4.0) - 2.0, 0.3);

    let silent = lab.make("silent.wav", &["-f", "lavfi", "-i", "anullsrc=d=2"]);
    assert_eq!(lab.run("audio.normalize", &silent, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn sound_tools_keep_the_picture_of_videos() {
    let lab = lab!();
    let src = lab.rgb("a.mp4");
    let out = lab.one("audio.volume", &src, json!({"gain": -10}));
    let info = lab.info(&out);
    assert_eq!(info.video().unwrap().setup_hash, lab.info(&src).video().unwrap().setup_hash);
    close(lab.level(&out, 1.0, 2.0), lab.level(&src, 1.0, 2.0) - 10.0, 0.6);
    color(lab.pixel(&out, 1.5, 0.5, 0.5), GREEN);
}

#[test]
fn volume_does_not_clip() {
    let lab = lab!();
    let src = lab.tone("t.wav", 440, 2.0);
    let peak = |p: &PathBuf| lab.pcm(p).iter().fold(0f32, |m, s| m.max(s.abs()));
    let up = lab.one("audio.volume", &src, json!({"gain": 6}));
    close(lab.level(&up, 0.5, 1.5), lab.level(&src, 0.5, 1.5) + 6.0, 0.2);
    let loud = lab.one("audio.volume", &src, json!({"gain": 30}));
    assert!(peak(&loud) <= 0.96, "{}", peak(&loud));
    let clipped = lab.one("audio.volume", &src, json!({"gain": 30, "limiter": false}));
    assert!(peak(&clipped) > 0.99);
}

#[test]
fn reverse_short_and_sliced() {
    let lab = lab!();
    let two = "sine=440:d=1:r=48000[a];sine=880:d=1:r=48000[b];[a][b]concat=n=2:v=0:a=1";
    let src = lab.make("t.flac", &["-f", "lavfi", "-i", two]);
    let (before, after) = (lab.pcm(&src), lab.pcm(&lab.one("audio.reverse", &src, defaults())));
    assert_eq!(before.len(), after.len());
    assert!(before.iter().rev().zip(&after).all(|(a, b)| (a - b).abs() < 1e-3));

    // Longer than one slice: every sample must still land in its mirrored place.
    let sweep = "aevalsrc=0.4*sin(2*PI*(200+t/2)*t):s=48000:d=620.5";
    let long = lab.make("long.flac", &["-f", "lavfi", "-i", sweep, "-metadata", "title=Longa"]);
    let out = lab.one("audio.reverse", &long, defaults());
    let (before, after) = (lab.pcm(&long), lab.pcm(&out));
    assert_eq!(before.len(), after.len());
    let worst = before.iter().rev().zip(&after).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-3, "{worst}");
    assert_eq!(lab.info(&out).tags["title"], "Longa");
}

#[test]
fn speed_and_pitch_are_independent() {
    let lab = lab!();
    let src = lab.tone("t.wav", 440, 4.0);
    let faster = lab.pcm(&lab.one("audio.speed", &src, json!({"tempo": 200})));
    close(faster.len() as f64 / 48_000.0, 2.0, 0.1);
    close(frequency(&faster, 0.5, 1.5), 440.0, 5.0);
    let higher = lab.pcm(&lab.one("audio.speed", &src, json!({"tempo": 100, "pitch": 12})));
    close(higher.len() as f64 / 48_000.0, 4.0, 0.1);
    close(frequency(&higher, 1.0, 3.0), 880.0, 8.0);
    assert_eq!(lab.run("audio.speed", &src, json!({"tempo": 100})).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn silence_everywhere_or_at_the_edges() {
    let lab = lab!();
    // 1 s silence, 1 s tone, 2 s silence, 1 s tone, 1 s silence.
    let graph = "sine=440:d=6:r=48000,volume='if(between(t,1,2)+between(t,4,5),1,0)':eval=frame";
    let src = lab.make("gaps.wav", &["-f", "lavfi", "-i", graph]);
    let done = lab.run("audio.silence", &src, defaults()).unwrap();
    assert_eq!(done.note.as_ref().unwrap().code, "silence_removed");
    // Two tones, 0.2 s kept at each side and in the gap.
    let pcm = lab.pcm(&done.outputs[0]);
    close(pcm.len() as f64 / 48_000.0, 2.6, 0.25);
    let edges = lab.pcm(&lab.one("audio.silence", &src, json!({"where": "edges"})));
    close(edges.len() as f64 / 48_000.0, 4.4, 0.1);
    assert!(rms(&edges, 1.6, 2.6) < -60.0, "the gap in the middle must stay");

    let tone = lab.tone("t.wav", 440, 2.0);
    assert_eq!(lab.run("audio.silence", &tone, defaults()).unwrap().note, Some(Note::new("no_silence")));
    let silent = lab.make("silent.wav", &["-f", "lavfi", "-i", "anullsrc=d=2"]);
    assert_eq!(lab.run("audio.silence", &silent, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn denoise_lowers_noise_and_keeps_the_signal() {
    let lab = lab!();
    // Two seconds of hiss alone, then hiss with a tone.
    let graph = "anoisesrc=d=6:a=0.01:r=48000:seed=1[n];sine=440:d=6:r=48000,volume='if(gte(t,3),2,0)':eval=frame[s];[n][s]amix=normalize=0";
    let src = lab.make("noisy.wav", &["-f", "lavfi", "-i", graph]);
    let mut last = lab.level(&src, 1.5, 2.8);
    let signal = lab.level(&src, 4.0, 5.5);
    for strength in ["low", "medium", "high"] {
        let out = lab.one("audio.denoise", &src, json!({"strength": strength}));
        let noise = lab.level(&out, 1.5, 2.8);
        assert!(noise < last - 2.0, "{strength}: {noise} after {last}");
        close(lab.level(&out, 4.0, 5.5), signal, 1.5);
        last = noise;
    }
}

#[test]
fn tags_are_edited_without_touching_the_sound() {
    let lab = lab!();
    let src = song(&lab);
    let out = lab.one("audio.tags", &src, json!({"title": "Novo título é", "year": "1997", "track": "3"}));
    let info = lab.info(&out);
    let tag = |k: &str| info.tags.get(k).map(String::as_str);
    assert_eq!(
        (tag("title"), tag("artist"), tag("date"), tag("track")),
        (Some("Novo título é"), Some("Artista"), Some("1997"), Some("3"))
    );
    assert_eq!(info.of(StreamKind::Cover).count(), 1);
    assert_eq!(lab.pcm(&src), lab.pcm(&out));

    let cleared = lab.info(&lab.one("audio.tags", &src, json!({"clear_all": true, "album": "Só"})));
    assert!(!cleared.tags.contains_key("title") && !cleared.tags.contains_key("artist"));
    assert_eq!((cleared.tags["album"].as_str(), cleared.of(StreamKind::Cover).count()), ("Só", 0));
    assert_eq!(lab.run("audio.tags", &src, defaults()).unwrap_err().code, ErrorCode::NothingToDo);
    assert_eq!(lab.run("audio.tags", &src, json!({"year": "soon"})).unwrap_err().param.as_deref(), Some("year"));
}

#[test]
fn tags_in_every_format() {
    let lab = lab!();
    let png = lab.make("capa é.png", &["-f", "lavfi", "-i", "color=blue:s=2000x1000", "-frames:v", "1"]);
    for ext in ["mp3", "m4a", "flac", "ogg", "opus", "wav"] {
        let src = lab.make(
            &format!("s.{ext}"),
            &["-f", "lavfi", "-i", "sine=440:d=1:r=48000", "-metadata", "title=Old", "-metadata", "artist=A"],
        );
        let covers = matches!(ext, "mp3" | "m4a" | "flac");
        let mut params = json!({"title": "Nova"});
        if covers {
            params["cover"] = json!(png.to_str().unwrap());
        }
        let out = lab.one("audio.tags", &src, params);
        let info = lab.info(&out);
        let tag = |k: &str| info.tags.get(k).or_else(|| info.audio()?.tags.get(k)).cloned();
        assert_eq!((tag("title").as_deref(), tag("artist").as_deref()), (Some("Nova"), Some("A")), "{ext}");
        assert_eq!(info.audio().unwrap().codec, lab.info(&src).audio().unwrap().codec);
        if covers {
            let c = info.of(StreamKind::Cover).next().unwrap().clone();
            assert_eq!((c.codec.as_str(), c.width, c.height), ("mjpeg", 1200, 600));
        }
        let cleared = lab.info(&lab.one("audio.tags", &src, json!({"clear_all": true})));
        let left = |k: &str| cleared.tags.get(k).or_else(|| cleared.audio()?.tags.get(k)).cloned();
        assert_eq!(left("title"), None, "{ext}");
    }
    let ogg = lab.path("s.ogg");
    let e = lab.run("audio.tags", &ogg, json!({"cover": png.to_str().unwrap()})).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("cover"));
}
