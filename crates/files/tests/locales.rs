//! Every tool, parameter, option, note and reason has text in both languages.

use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use xnz_core::{ParamKind, Registry};

/// Formats and algorithms, shown in capitals as they are.
const RAW_OPTIONS: &[&str] =
    &["zip", "7z", "tar.gz", "tar.zst", "tar.xz", "txt", "csv", "md", "sha256", "sha512", "sha1", "md5", "blake3"];

fn load(lang: &str, file: &str) -> Map<String, Value> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales").join(lang).join(file);
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

/// Codes passed to `start(…"code"` anywhere in the sources.
fn codes(dir: &Path, start: &str, out: &mut BTreeSet<String>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            codes(&p, start, out);
            continue;
        }
        for part in fs::read_to_string(p).unwrap().split(start).skip(1) {
            let call = part.split(')').next().unwrap_or("");
            out.extend(call.split('"').skip(1).step_by(2).map(String::from));
        }
    }
}

#[test]
fn everything_has_text() {
    let mut r = Registry::default();
    xnz_files::register(&mut r);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut notes, mut reasons) = (BTreeSet::new(), BTreeSet::new());
    codes(&src, "Note::new(", &mut notes);
    codes(&src, "Skipped::new(", &mut reasons);
    codes(&src, ".flag(", &mut reasons);
    assert!(notes.contains("joined_unverified") && reasons.contains("program_folder"));

    for lang in ["en", "pt-BR"] {
        let (own, common) = (load(lang, "files.json"), load(lang, "common.json"));
        let has = |k: &str| own.get(k).or(common.get(k)).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
        let mut missing = vec![];
        let mut need = |keys: &[String]| {
            if !keys.iter().any(|k| has(k)) {
                missing.push(keys[0].clone());
            }
        };
        for t in r.tools() {
            let id = t.spec.id;
            ["name", "desc", "keywords"].iter().for_each(|k| need(&[format!("{id}.{k}")]));
            for p in &t.spec.params {
                need(&[format!("{id}.p.{}", p.key), format!("p.{}", p.key)]);
                if let ParamKind::Select { options } = &p.kind {
                    for o in options.iter().filter(|o| !RAW_OPTIONS.contains(o)) {
                        need(&[format!("{id}.o.{}.{o}", p.key), format!("o.{o}")]);
                    }
                }
            }
        }
        notes.iter().for_each(|n| need(&[format!("note.{n}")]));
        reasons.iter().for_each(|n| need(&[format!("files.reason.{n}")]));
        assert!(missing.is_empty(), "{lang}: {missing:?}");
        assert!(own.keys().all(|k| !common.contains_key(k)));
    }
    let keys = |l| load(l, "files.json").keys().cloned().collect::<BTreeSet<_>>();
    assert_eq!(keys("en"), keys("pt-BR"));
}
