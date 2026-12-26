//! Every tool, parameter, option and code this crate can produce has words in both languages.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use xnz_core::{Params, Registry, Runner};

/// Everything a screen may have to translate besides the declared tools.
const CODES: &[(&str, &[&str])] = &[
    ("net.diagnose.r.step_", &["adapter", "address", "gateway", "dns", "internet", "https", "clock"]),
    (
        "net.diagnose.r.conclusion_",
        &[
            "ok",
            "ok_with_warnings",
            "no_adapter",
            "no_address",
            "router_unreachable",
            "no_internet",
            "dns_broken",
            "captive_portal",
            "https_blocked",
            "clock_wrong",
        ],
    ),
    (
        "net.diagnose.r.",
        &[
            "adapter_ok",
            "adapter_none",
            "address_ok",
            "address_self_assigned",
            "address_none",
            "gateway_ok",
            "gateway_silent",
            "gateway_none",
            "dns_ok",
            "dns_failed",
            "internet_ok",
            "internet_failed",
            "https_ok",
            "https_portal",
            "https_failed",
            "clock_ok",
            "clock_ahead",
            "clock_behind",
            "not_checked",
        ],
    ),
    ("net.ping.r.status_", &["ok", "timeout", "unreachable", "ttl_expired", "error"]),
    ("net.port.r.", &["open", "closed", "filtered"]),
    ("net.http.r.failure_", &["dns", "connect", "tls", "http"]),
    ("net.status.r.kind_", &["ethernet", "wifi", "cellular", "bluetooth", "vpn", "virtual", "other"]),
    ("net.status.r.scope_", &["public", "private", "link_local", "loopback", "carrier_nat"]),
    ("audio.record.r.ended_", &["device_lost", "size_limit", "write_failed"]),
];

fn texts(lang: &str, file: &str) -> BTreeMap<String, String> {
    let path = format!("{}/../../locales/{lang}/{file}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn everything_has_words_in_both_languages() {
    let mut r = Registry::default();
    xnz_system::register(&mut r);
    let mut facts = BTreeSet::new();
    let cidr = r.get("net.cidr").unwrap();
    let Runner::Text(run) = cidr.runner else { panic!("net.cidr is a text tool") };
    for (input, split) in [
        ("10.0.0.0/8", 9),
        ("8.8.8.8", 0),
        ("100.64.0.0/10", 0),
        ("127.0.0.1", 0),
        ("169.254.0.0/16", 0),
        ("224.0.0.1", 0),
        ("240.0.0.1", 0),
        ("192.0.2.1", 0),
        ("::1/64", 0),
        ("2001:db8::/32", 0),
    ] {
        let given = serde_json::json!({ "split": split });
        let p = Params::resolve(&cidr.spec.params, given.as_object().unwrap()).unwrap();
        facts.extend(run(input, &p).unwrap().facts.iter().map(|f| f.key));
    }
    let mut missing = vec![];
    for lang in ["en", "pt-BR"] {
        let (own, common) = (texts(lang, "system"), texts(lang, "common"));
        let mut need = |keys: &[String]| {
            if !keys.iter().any(|k| own.contains_key(k) || common.contains_key(k)) {
                missing.push(format!("{lang}: {}", keys[0]));
            }
        };
        for def in r.tools() {
            let id = def.spec.id;
            for part in ["name", "desc", "keywords"] {
                need(&[format!("{id}.{part}")]);
            }
            for param in &def.spec.params {
                need(&[format!("{id}.p.{}", param.key), format!("p.{}", param.key)]);
                let kind = serde_json::to_value(param).unwrap();
                for option in kind["options"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    need(&[format!("{id}.o.{}.{option}", param.key), format!("o.{option}")]);
                }
            }
        }
        for fact in &facts {
            need(&[format!("fact.{fact}")]);
        }
        for (prefix, codes) in CODES {
            for code in *codes {
                need(&[format!("{prefix}{code}")]);
            }
        }
        assert!(own.values().all(|v| !v.trim().is_empty()));
        assert!(own.keys().all(|k| !common.contains_key(k)), "repeats common.json");
        for def in r.tools() {
            let n = own[&format!("{}.keywords", def.spec.id)].split(',').count();
            assert!((6..=15).contains(&n), "{}: {n} keywords", def.spec.id);
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    let (en, pt) = (texts("en", "system"), texts("pt-BR", "system"));
    assert!(en.keys().eq(pt.keys()));
    let marks = |s: &str| s.matches(['{', '}']).count();
    assert!(en.iter().all(|(k, v)| marks(v) == marks(&pt[k])), "placeholders differ");
}
