use super::*;
use std::collections::BTreeMap;

/// Options shown as they are, in capitals.
const RAW_OPTIONS: [&str; 9] = ["png", "jpg", "webp", "a4", "90", "180", "270", "2", "4"];

fn texts(lang: &str, file: &str) -> BTreeMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales").join(lang).join(file);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn everything_has_a_name_in_both_languages() {
    let lab = Lab::new();
    let mut missing = vec![];
    for lang in ["en", "pt-BR"] {
        let (own, common) = (texts(lang, "pdf.json"), texts(lang, "common.json"));
        let mut need = |keys: &[String]| {
            if !keys.iter().any(|k| own.contains_key(k) || common.contains_key(k)) {
                missing.push(format!("{lang}: {}", keys[0]));
            }
        };
        for def in lab.registry.tools() {
            let id = def.spec.id;
            for part in ["name", "desc", "keywords"] {
                need(&[format!("{id}.{part}")]);
            }
            for param in &def.spec.params {
                let key = param.key;
                need(&[format!("{id}.p.{key}"), format!("p.{key}")]);
                let kind = serde_json::to_value(param).unwrap();
                for option in kind["options"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if !RAW_OPTIONS.contains(&option) {
                        need(&[format!("{id}.o.{key}.{option}"), format!("o.{option}")]);
                    }
                }
            }
        }
        for note in ["already_optimal", "protection_removed", "resolution_reduced", "needs_ocr"] {
            need(&[format!("note.{note}")]);
        }
        let sample = lab.save("a.pdf", rgb_book());
        for key in lab.info(&sample).as_object().unwrap().keys() {
            need(&[format!("pdf.info.r.{key}")]);
        }
        assert!(own.values().all(|v| !v.trim().is_empty()));
    }
    assert!(missing.is_empty(), "{missing:#?}");
    let keys = |lang| texts(lang, "pdf.json").into_keys().collect::<Vec<_>>();
    assert_eq!(keys("en"), keys("pt-BR"));
}
