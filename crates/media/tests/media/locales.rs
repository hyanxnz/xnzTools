//! Every tool, parameter, option, note and report label must have a name in both languages.

use serde_json::{Map, Value};
use xnz_core::{ParamKind, Registry};

/// Proper names shown as they are, in uppercase.
const RAW_OPTIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "opus", "ogg", "flac", "wav", "gif", "webp", "png", "jpg", "h264", "h265",
    "av1", "vp9", "96", "128", "192", "256", "320", "60", "30", "24", "15", "9:16", "1:1", "4:5", "16:9", "4:3", "21:9",
];

const NOTES: &[&str] = &[
    "remuxed",
    "already_fits",
    "already_optimal",
    "video_resolution_reduced",
    "already_small_enough",
    "already_this_shape",
    "cut_to",
    "loudness",
    "already_normalized",
    "no_silence",
    "silence_removed",
];

fn texts(lang: &str) -> (Map<String, Value>, Map<String, Value>) {
    let load = |name: &str| {
        let path = format!("{}/../../locales/{lang}/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        serde_json::from_str::<Map<String, Value>>(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
    };
    (load("media"), load("common"))
}

#[test]
fn everything_has_a_name() {
    let mut registry = Registry::default();
    xnz_media::register(&mut registry);
    let mut missing = vec![];
    for lang in ["en", "pt-BR"] {
        let (own, common) = texts(lang);
        let has =
            |k: &str| [&own, &common].iter().any(|m| m.get(k).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()));
        let mut need = |keys: &[String]| {
            if !keys.iter().any(|k| has(k)) {
                missing.push(format!("{lang}: {}", keys.join(" or ")));
            }
        };
        for def in registry.tools() {
            let id = def.spec.id;
            for part in ["name", "desc", "keywords"] {
                need(&[format!("{id}.{part}")]);
            }
            for p in &def.spec.params {
                need(&[format!("{id}.p.{}", p.key), format!("p.{}", p.key)]);
                if let ParamKind::Select { options } = &p.kind {
                    for o in options.iter().filter(|o| !RAW_OPTIONS.contains(o)) {
                        need(&[format!("{id}.o.{}.{o}", p.key), format!("o.{o}")]);
                    }
                }
            }
        }
        for n in NOTES {
            need(&[format!("note.{n}")]);
        }
        for l in xnz_media::INFO_LABELS {
            need(&[format!("media.info.r.{l}")]);
        }
    }
    assert!(missing.is_empty(), "missing texts:\n{}", missing.join("\n"));
}

#[test]
fn languages_match_and_nothing_is_left_over() {
    let ((en, common), (pt, _)) = (texts("en"), texts("pt-BR"));
    let keys = |m: &Map<String, Value>| {
        let mut k: Vec<String> = m.keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&en), keys(&pt));
    let repeated: Vec<_> = en.keys().filter(|k| common.contains_key(*k)).collect();
    assert!(repeated.is_empty(), "already in common.json: {repeated:?}");
    for (k, v) in &en {
        let holes = |s: &str| s.matches('{').count();
        assert_eq!(holes(v.as_str().unwrap()), holes(pt[k].as_str().unwrap()), "{k}");
        assert!(!k.ends_with(".keywords") || (6..=15).contains(&v.as_str().unwrap().split(',').count()), "{k}");
    }

    let mut registry = Registry::default();
    xnz_media::register(&mut registry);
    for k in en.keys().filter(|k| !k.starts_with("note.") && !k.starts_with("p.") && !k.starts_with("o.")) {
        let known = registry.tools().iter().any(|d| {
            let Some(rest) = k.strip_prefix(d.spec.id).and_then(|r| r.strip_prefix('.')) else { return false };
            let param = |name: &str| d.spec.params.iter().find(|p| p.key == name);
            match rest.split_once('.') {
                None => matches!(rest, "name" | "desc" | "keywords"),
                Some(("p" | "h", name)) => param(name).is_some(),
                Some(("r", label)) => xnz_media::INFO_LABELS.contains(&label),
                Some(("o", rest)) => rest.split_once('.').is_some_and(|(name, option)| {
                    param(name).is_some_and(|p| matches!(&p.kind, ParamKind::Select { options } if options.contains(&option)))
                }),
                _ => false,
            }
        });
        assert!(known, "`{k}` names nothing that exists");
    }
}
