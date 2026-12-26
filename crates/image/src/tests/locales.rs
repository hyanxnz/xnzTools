use serde_json::{Map, Value};
use std::collections::BTreeSet;

use xnz_core::*;

/// Shown exactly as written, in any language.
const RAW_OPTIONS: &[&str] = &[
    "webp", "jpg", "png", "avif", "gif", "bmp", "tiff", "ico", "qoi", "tga", "apng", "0", "90", "180", "270", "1:1", "4:5",
    "3:4", "4:3", "3:2", "2:3", "16:9", "9:16", "21:9",
];

fn load(lang: &str, file: &str) -> Map<String, Value> {
    let path = format!("{}/../../locales/{lang}/{file}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap()
}

fn tools() -> Vec<ToolDef> {
    let mut r = Registry::default();
    crate::register(&mut r);
    r.tools().to_vec()
}

#[test]
fn everything_shown_is_translated() {
    for lang in ["en", "pt-BR"] {
        let (own, common) = (load(lang, "image"), load(lang, "common"));
        let has = |k: &str| own.get(k).or(common.get(k)).and_then(Value::as_str).is_some_and(|v| !v.trim().is_empty());
        for t in tools() {
            let id = t.spec.id;
            for part in ["name", "desc", "keywords"] {
                assert!(has(&format!("{id}.{part}")), "{lang}: {id}.{part}");
            }
            let words = own[&format!("{id}.keywords")].as_str().unwrap().split(',').count();
            assert!((6..=15).contains(&words), "{lang}: {id} has {words} keywords");
            for p in &t.spec.params {
                assert!(has(&format!("{id}.p.{}", p.key)) || has(&format!("p.{}", p.key)), "{lang}: {id}.p.{}", p.key);
                let ParamKind::Select { options } = &p.kind else { continue };
                for o in options {
                    let found = has(&format!("{id}.o.{}.{o}", p.key)) || has(&format!("o.{o}")) || RAW_OPTIONS.contains(o);
                    assert!(found, "{lang}: {id}.o.{}.{o}", p.key);
                }
            }
        }
    }
}

#[test]
fn languages_match_and_nothing_is_left_over() {
    let (en, pt, common) = (load("en", "image"), load("pt-BR", "image"), load("en", "common"));
    let keys = |m: &Map<String, Value>| m.keys().cloned().collect::<BTreeSet<_>>();
    assert_eq!(keys(&en), keys(&pt));
    let tools = tools();
    for key in en.keys() {
        assert!(!common.contains_key(key), "{key} repeats common.json");
        let holes = |m: &Map<String, Value>| m[key].as_str().unwrap().matches('{').count();
        assert_eq!(holes(&en), holes(&pt), "{key}");
        if key.starts_with("note.") {
            continue;
        }
        let t =
            tools.iter().find(|t| key.starts_with(&format!("{}.", t.spec.id))).unwrap_or_else(|| panic!("{key}: no such tool"));
        let parts: Vec<&str> = key[t.spec.id.len() + 1..].split('.').collect();
        let param = |k: &str| t.spec.params.iter().any(|p| p.key == k);
        let known = match parts[..] {
            ["name" | "desc" | "keywords"] | ["r", _] => true,
            ["p" | "h", p] | ["o", p, _] => param(p),
            _ => false,
        };
        assert!(known, "{key} is not used");
    }
}

/// Codes are written as literals in the sources, so the sources tell which ones exist.
#[test]
fn notes_are_translated() {
    let en = load("en", "image");
    let mut seen = 0;
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let path = f.unwrap().path();
        if path.is_dir() {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for code in text.split("Note::new(\"").skip(1).filter_map(|s| s.split('"').next()) {
            assert!(en.contains_key(&format!("note.{code}")), "note.{code}");
            seen += 1;
        }
    }
    assert!(seen > 10);
}
