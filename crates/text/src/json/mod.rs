pub mod query;
pub mod types;
pub mod value;

use crate::util::{diagnostic, mark};
use value::{Json, Parsed, parse};
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub const INDENTS: &[&str] = &["2", "4", "tab"];

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.json", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["format", "minify", "validate"], "format"),
            Param::select("indent", INDENTS, "2").when("mode", &["format"]),
            Param::bool("sort_keys", false).when("mode", &["format", "minify"]),
            Param::bool("tolerant", true).when("mode", &["format", "minify"]).advanced(),
        ]),
        run,
    );
    query::register(r);
    types::register(r);
}

pub fn indent_of(p: &Params) -> &'static str {
    match p.str("indent") {
        "4" => "    ",
        "tab" => "\t",
        _ => "  ",
    }
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let mut parsed = parse(input);
    if parsed.roots.is_empty() && parsed.fatal.is_none() {
        return Ok(TextOut::default());
    }
    let mode = p.str("mode");
    let mut out = TextOut::default().lang("json");
    out.diagnostics = parsed.issues.iter().chain(&parsed.fatal).map(|i| diagnostic(input, i.at, &*i.message)).collect();
    let strict_failure = !out.diagnostics.is_empty() && (mode == "validate" || !p.bool("tolerant"));
    if mode == "validate" {
        out = out.fact("valid", mark(!strict_failure));
    }
    if parsed.fatal.is_some() || strict_failure {
        return Ok(out);
    }
    if mode == "validate" {
        return Ok(describe(out, &parsed));
    }
    if p.bool("sort_keys") {
        parsed.roots.iter_mut().for_each(Json::sort_keys);
    }
    let indent = (mode == "format").then(|| indent_of(p));
    for (i, root) in parsed.roots.iter().enumerate() {
        if i > 0 {
            out.text.push('\n');
        }
        root.write(&mut out.text, indent, 0);
    }
    if !parsed.issues.is_empty() {
        out = out.fact("repaired", parsed.issues.len());
    }
    if parsed.roots.len() > 1 {
        out = out.fact("documents", parsed.roots.len());
    }
    if !parsed.repeated_keys.is_empty() {
        out = out.fact("repeated_keys", parsed.repeated_keys.join(", "));
    }
    let (from, to) = (input.len(), out.text.len());
    Ok(out.fact("size_change", format!("{from} → {to} B")))
}

fn describe(out: TextOut, parsed: &Parsed) -> TextOut {
    #[derive(Default)]
    struct Count {
        objects: usize,
        arrays: usize,
        keys: usize,
        depth: usize,
    }
    fn walk(v: &Json, depth: usize, c: &mut Count) {
        if !v.is_scalar() {
            c.depth = c.depth.max(depth);
        }
        match v {
            Json::Arr(a) => {
                c.arrays += 1;
                a.iter().for_each(|x| walk(x, depth + 1, c));
            }
            Json::Obj(o) => {
                c.objects += 1;
                c.keys += o.len();
                o.iter().for_each(|(_, x)| walk(x, depth + 1, c));
            }
            _ => {}
        }
    }
    let mut c = Count::default();
    parsed.roots.iter().for_each(|r| walk(r, 1, &mut c));
    let mut out = out.fact("objects", c.objects).fact("arrays", c.arrays).fact("keys", c.keys).fact("depth", c.depth);
    if parsed.roots.len() > 1 {
        out = out.fact("documents", parsed.roots.len());
    }
    if !parsed.repeated_keys.is_empty() {
        out = out.fact("repeated_keys", parsed.repeated_keys.join(", "));
    }
    out
}

/// The single value in `input`, or the reason there is none. JSON Lines become one array.
pub fn parse_one(input: &str) -> std::result::Result<Json<'_>, TextOut> {
    let mut parsed = parse(input);
    if let Some(f) = parsed.fatal {
        return Err(crate::util::invalid_at(input, f.at, f.message));
    }
    match parsed.roots.len() {
        0 => Err(TextOut::default()),
        1 => Ok(parsed.roots.remove(0)),
        _ => Ok(Json::Arr(parsed.roots)),
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn keeps_digits_order_escapes_and_repeated_keys() {
        let src = r#"{"z":12345678901234567890123,"a":1.10,"n":1E+2,"e":"\u00e9\/","z":[]}"#;
        let out = run("dev.json", src, json!({"mode": "minify"}));
        assert_eq!(out.text, src);
        assert_eq!(fact(&out, "repeated_keys"), "z");
        let pretty = run("dev.json", src, json!({"indent": "tab"}));
        assert!(pretty.text.starts_with("{\n\t\"z\": 12345678901234567890123,\n\t\"a\": 1.10,"), "{}", pretty.text);
        assert_eq!(run("dev.json", &pretty.text, json!({"mode": "minify"})).text, src);
    }

    #[test]
    fn repairs_hand_written_json_and_says_so() {
        let src = "{ // note\n 'a': [1, 2,], b: .5, c: 0xFF\n d: None, }";
        let out = run("dev.json", src, json!({"mode": "minify"}));
        assert_eq!(out.text, r#"{"a":[1,2],"b":0.5,"c":255,"d":null}"#);
        assert_eq!(fact(&out, "repaired"), out.diagnostics.len().to_string());
        let strict = run("dev.json", src, json!({"tolerant": false}));
        assert!(strict.text.is_empty());
        assert_eq!((strict.diagnostics[0].line, strict.diagnostics[0].column), (1, 3));
    }

    #[test]
    fn json_lines_stay_separate() {
        let out = run("dev.json", "{\"a\": 1}\n{\"a\": 2}\n", json!({"mode": "minify"}));
        assert_eq!(out.text, "{\"a\":1}\n{\"a\":2}");
        assert_eq!(fact(&out, "documents"), "2");
    }

    #[test]
    fn sorts_keys_at_every_level() {
        let out = run("dev.json", r#"{"b":{"d":1,"c":2},"a":0}"#, json!({"mode": "minify", "sort_keys": true}));
        assert_eq!(out.text, r#"{"a":0,"b":{"c":2,"d":1}}"#);
    }

    #[test]
    fn broken_input_is_a_positioned_diagnostic() {
        for (src, line, column) in [
            ("{\"a\": }", 1, 7),
            ("{\"a\": 1\n", 2, 1),
            ("[1, 2", 1, 6),
            ("{\"a\" 1}", 1, 6),
            ("[1, abc]", 1, 5),
            ("{\"a\": \"x}", 1, 7),
            ("[1] 2", 1, 5),
            ("{\"a\": 1.2.3}", 1, 7),
            ("}", 1, 1),
            ("/* x", 1, 1),
        ] {
            let out = run("dev.json", src, json!({}));
            let d = out.diagnostics.last().unwrap_or_else(|| panic!("{src}"));
            assert_eq!((d.line, d.column), (line, column), "{src}: {}", d.message);
            assert!(out.text.is_empty());
        }
        let deep = "[".repeat(100_000);
        assert_eq!(run("dev.json", &deep, json!({})).diagnostics.len(), 1);
    }

    #[test]
    fn validates_strictly() {
        let out = run("dev.json", r#"{"a":[{},{"b":1}]}"#, json!({"mode": "validate"}));
        assert_eq!((fact(&out, "valid"), fact(&out, "objects"), fact(&out, "depth")), ("✓", "3", "3"));
        assert_eq!(fact(&run("dev.json", "[1,]", json!({"mode": "validate"})), "valid"), "✗");
        assert!(run("dev.json", "  \n", json!({"mode": "validate"})).facts.is_empty());
    }

    #[test]
    fn unicode_text_survives() {
        let out = run("dev.json", r#"["日本語 😀 \ud83d\ude00 \ud800"]"#, json!({"mode": "minify"}));
        assert_eq!(out.text, r#"["日本語 😀 \ud83d\ude00 \ud800"]"#);
        assert_eq!(super::value::unescape(r"\ud83d\ude00 \ud800x"), "😀 \u{fffd}x");
    }
}
