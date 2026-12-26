//! Checks over the whole catalogue: things no single domain can see on its own.

use std::collections::{BTreeSet, HashSet};
use xnz_core::{FileKind, ParamKind, Params, Surface};
use xnz_engine::i18n::Lang;
use xnz_engine::{presets, registry};

const LANGS: [Lang; 2] = [Lang::PtBr, Lang::En];

/// Options that are their own label: formats, ratios, sizes, numbers.
fn explains_itself(option: &str) -> bool {
    option.len() <= 5 || option.starts_with("tar.") || option.chars().any(|c| c.is_ascii_digit())
}

#[test]
fn every_tool_is_written_in_both_languages() {
    let mut missing = BTreeSet::new();
    for def in registry().tools() {
        let s = &def.spec;
        for lang in LANGS {
            for part in ["name", "desc", "keywords"] {
                let key = format!("{}.{part}", s.id);
                if lang.get(&key).is_none_or(|t| t.trim().is_empty()) {
                    missing.insert(format!("{lang:?} {key}"));
                }
            }
            for p in &s.params {
                if lang.param(s.id, p.key).is_empty() {
                    missing.insert(format!("{lang:?} {}.p.{}", s.id, p.key));
                }
                if let ParamKind::Select { options } = &p.kind {
                    for o in options.iter().filter(|o| lang.option(s.id, p.key, o).is_none() && !explains_itself(o)) {
                        missing.insert(format!("{lang:?} {}.o.{}.{o}", s.id, p.key));
                    }
                }
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn names_are_unique_and_short() {
    for lang in LANGS {
        let mut seen = HashSet::new();
        for def in registry().tools() {
            let name = lang.text(&format!("{}.name", def.spec.id)).to_string();
            assert!(name.chars().count() <= 36, "{name} is too long for a list");
            assert!(seen.insert(name.to_lowercase()), "{lang:?}: two tools are called {name}");
        }
    }
}

#[test]
fn defaults_of_every_tool_are_valid() {
    for def in registry().tools() {
        let required = def.spec.params.iter().any(|p| p.required);
        let got = Params::resolve(&def.spec.params, &serde_json::Map::new());
        assert!(required || got.is_ok(), "{}: {:?}", def.spec.id, got.err());
    }
}

#[test]
fn presets_match_their_tools() {
    let r = registry();
    for p in presets::builtin() {
        let spec = &r.get(&p.tool).unwrap().spec;
        for key in p.params.keys() {
            assert!(spec.params.iter().any(|x| x.key == key), "{}: no option {key}", p.id);
        }
        Params::resolve(&spec.params, &p.params).unwrap_or_else(|e| panic!("{}: {e}", p.id));
        for lang in LANGS {
            assert!(lang.get(&p.name).is_some(), "{lang:?} {}", p.name);
        }
    }
}

#[test]
fn workflow_templates_run_from_start_to_end() {
    let r = registry();
    for wf in presets::templates() {
        let input = match wf.id.as_str() {
            "report_pdf" => FileKind::Pdf,
            "podcast" => FileKind::Video,
            _ => FileKind::Image,
        };
        wf.validate(&r, input).unwrap_or_else(|e| panic!("{}: {e}", wf.id));
        for step in &wf.steps {
            let spec = &r.get(&step.tool).unwrap().spec;
            for key in step.params.keys() {
                assert!(spec.params.iter().any(|x| x.key == key), "{} / {}: no option {key}", wf.id, step.tool);
            }
        }
        for lang in LANGS {
            assert!(lang.get(&wf.name).is_some(), "{lang:?} {}", wf.name);
        }
    }
}

/// A tool with its own screen that nobody built would open on nothing.
#[test]
fn every_custom_tool_has_a_screen() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/tools");
    let r = registry();
    let missing: Vec<_> = r
        .tools()
        .iter()
        .filter(|d| d.spec.surface == Surface::Custom)
        .map(|d| d.spec.id)
        .filter(|id| !dir.join(format!("{id}.tsx")).exists())
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    for file in std::fs::read_dir(&dir).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        if let Some(id) = name.strip_suffix(".tsx") {
            assert!(r.find(id).is_some(), "{name} belongs to no tool");
        }
    }
}
