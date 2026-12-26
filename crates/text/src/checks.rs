//! Checks over every tool of the crate.

use crate::testing::registry;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use xnz_core::{ParamKind, Registry, Surface, ToolSpec};

/// Names of formats and documents, shown in capitals.
const RAW_OPTIONS: &[&str] = &["json", "yaml", "toml", "csv", "xml", "sql", "cpf", "cnpj", "cnh", "cep", "ulid"];

fn specs(r: &Registry) -> Vec<&ToolSpec> {
    r.tools().iter().map(|t| &t.spec).collect()
}

fn locale(lang: &str) -> BTreeMap<String, String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales").join(lang);
    let read = |name: &str| -> BTreeMap<String, String> {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap_or_else(|e| panic!("{lang}/{name}: {e}"))
    };
    let mut all = read("common.json");
    let own = read("text.json");
    let twice: Vec<_> = own.keys().filter(|k| all.contains_key(*k)).cloned().collect();
    assert!(twice.is_empty(), "already in common.json: {twice:?}");
    all.extend(own);
    all
}

#[test]
fn everything_has_a_name_in_both_languages() {
    let r = registry();
    let (en, pt) = (locale("en"), locale("pt-BR"));
    let mut missing = vec![];
    for (lang, words) in [("en", &en), ("pt-BR", &pt)] {
        let mut need = |keys: &[String]| {
            if !keys.iter().any(|k| words.get(k).is_some_and(|v| !v.trim().is_empty())) {
                missing.push(format!("{lang} {}", keys[0]));
            }
        };
        for spec in specs(&r) {
            for part in ["name", "desc", "keywords"] {
                need(&[format!("{}.{part}", spec.id)]);
            }
            for p in &spec.params {
                need(&[format!("{}.p.{}", spec.id, p.key), format!("p.{}", p.key)]);
                if let ParamKind::Select { options } = &p.kind {
                    for o in options.iter().filter(|o| !RAW_OPTIONS.contains(*o)) {
                        need(&[format!("{}.o.{}.{o}", spec.id, p.key), format!("o.{o}")]);
                    }
                }
            }
        }
        for fact in facts_in_source() {
            need(&[format!("fact.{fact}")]);
        }
    }
    assert!(missing.is_empty(), "{} missing:\n{}", missing.len(), missing.join("\n"));
    let only = |a: &BTreeMap<String, String>, b: &BTreeMap<String, String>| {
        a.keys().filter(|k| !b.contains_key(*k)).cloned().collect::<Vec<_>>()
    };
    assert_eq!((only(&en, &pt), only(&pt, &en)), (vec![], vec![]));
    let options: Vec<String> = specs(&r).into_iter().map(|s| s.id.to_string()).collect();
    let unknown: Vec<_> = en
        .keys()
        .filter(|k| {
            ["dev.", "text.", "general.", "br."].iter().any(|p| k.starts_with(p))
                && !options.iter().any(|id| k.starts_with(&format!("{id}.")))
        })
        .collect();
    assert!(unknown.is_empty(), "no such tool: {unknown:?}");
}

/// Every key given to `.fact("...")` and the constants next to them.
fn facts_in_source() -> Vec<String> {
    fn visit(dir: &std::path::Path, re: &regex::Regex, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, re, out);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("checks.rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                let code = source.split("#[cfg(test)]").next().unwrap();
                out.extend(re.captures_iter(code).filter_map(|c| c.get(1).or(c.get(2))).map(|m| m.as_str().to_owned()));
            }
        }
    }
    let re = regex::Regex::new(r#"\.fact\(\s*"([a-z0-9_]+)"|"(lossy_[a-z_]+)""#).unwrap();
    let mut out = vec![];
    visit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &re, &mut out);
    out.sort();
    out.dedup();
    out
}

const NASTY: &[&str] = &[
    "",
    " ",
    "\n",
    "\r\n\r\n",
    "\0",
    "é",
    "😀",
    "\u{feff}{\"a\": 1}",
    "{{{{[[[[((((",
    "}}]]))>>",
    "\"\\",
    "'",
    "<a b='",
    "<!--",
    "&#x110000;&#xD800;&",
    "%E9%zz%",
    "\\u{110000}\\uD800\\x",
    "a: &a [*a, *a]\nb: !!x |\n  é",
    "[a]\n[a]\nx = 1e999",
    "a,b\n\"c",
    "-",
    "-9223372036854775808",
    "1e400",
    "99999999999999999999999999999999999999999999",
    "0x",
    "* * * * *",
    "@é",
    "\u{202e}\u{200d}\u{301}",
    "👩‍👩‍👧\u{fe0f}\t\u{a0}",
    "﷽",
    "SELECT $é$ '",
    "https://[::1",
    "http://é@\u{0}:99999/%?&=&#",
    ".../ --",
    "MMMMM",
];

/// No text tool may panic, whatever is typed, with any option of any list.
#[test]
fn nothing_panics() {
    let r = registry();
    let long = "aé \"{<&,\n".repeat(400);
    let mut runs = 0;
    for spec in specs(&r).into_iter().filter(|s| matches!(s.surface, Surface::Text)) {
        let mut variants: Vec<Map<String, Value>> = vec![Map::new()];
        for p in &spec.params {
            let values: Vec<Value> = match &p.kind {
                ParamKind::Select { options } => options.iter().map(|o| json!(o)).collect(),
                ParamKind::Bool => vec![json!(true), json!(false)],
                ParamKind::Text { .. } => vec![json!("é"), json!("\\"), json!("(")],
                _ => vec![],
            };
            variants.extend(values.into_iter().map(|v| Map::from_iter([(p.key.to_string(), v)])));
        }
        for params in &variants {
            for input in NASTY.iter().copied().chain([long.as_str()]) {
                if !spec.takes_input && !input.is_empty() {
                    continue;
                }
                // An error is a fine answer; reaching the next line is what counts.
                let _ = r.run_text(spec.id, input, params);
                runs += 1;
            }
        }
    }
    assert!(runs > 3000, "{runs}");
}

#[test]
fn empty_input_is_quiet() {
    let r = registry();
    for spec in specs(&r).into_iter().filter(|s| matches!(s.surface, Surface::Text) && s.takes_input && s.id != "br.documents") {
        let out = r.run_text(spec.id, "", &Map::new()).unwrap_or_else(|e| panic!("{}: {e}", spec.id));
        assert!(out.text.is_empty() && out.diagnostics.is_empty(), "{}", spec.id);
    }
}
