use crate::util::unescape_typed;
use std::collections::HashSet;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const SEPARATORS: [&str; 7] = ["newline", "comma", "semicolon", "tab", "space", "pipe", "custom"];

pub fn register(r: &mut Registry) {
    let mut split = vec!["auto"];
    split.extend(SEPARATORS);
    r.text(
        ToolSpec::text("text.list", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select("split_by", &split, "auto"),
            Param::text("split_custom", "").when("split_by", &["custom"]),
            Param::select("join_with", &SEPARATORS, "comma"),
            Param::text("join_custom", "").when("join_with", &["custom"]),
            Param::select("quote", &["none", "single", "double"], "none"),
            Param::text("prefix", ""),
            Param::text("suffix", ""),
            Param::bool("unique", false),
            Param::bool("keep_empty", false).advanced(),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.trim().is_empty() {
        return Ok(TextOut::default());
    }
    let by = match p.str("split_by") {
        "auto" => detect(input),
        other => other,
    };
    let custom = unescape_typed(p.str("split_custom"));
    let mut items: Vec<&str> = match by {
        "comma" => input.split(',').collect(),
        "semicolon" => input.split(';').collect(),
        "tab" => input.split('\t').collect(),
        "space" => input.split_whitespace().collect(),
        "pipe" => input.split('|').collect(),
        "custom" if !custom.is_empty() => input.split(custom.as_str()).collect(),
        _ => input.lines().collect(),
    };
    items.iter_mut().for_each(|i| *i = i.trim());
    if !p.bool("keep_empty") {
        items.retain(|i| !i.is_empty());
    }
    if p.bool("unique") {
        let mut seen = HashSet::new();
        items.retain(|i| seen.insert(*i));
    }
    let join = match p.str("join_with") {
        "newline" => "\n".into(),
        "semicolon" => "; ".into(),
        "tab" => "\t".into(),
        "space" => " ".into(),
        "pipe" => " | ".into(),
        "custom" => unescape_typed(p.str("join_custom")),
        _ => ", ".into(),
    };
    let quote = match p.str("quote") {
        "single" => "'",
        "double" => "\"",
        _ => "",
    };
    let (prefix, suffix) = (unescape_typed(p.str("prefix")), unescape_typed(p.str("suffix")));
    let extra = join.len() + prefix.len() + suffix.len() + 2;
    crate::util::check_output(input.len().saturating_add(items.len().saturating_mul(extra)))?;
    let shown: Vec<String> = items
        .iter()
        .map(|i| {
            // A quote inside is doubled, as SQL and CSV expect.
            let inner = if quote.is_empty() { (*i).to_owned() } else { i.replace(quote, &quote.repeat(2)) };
            format!("{prefix}{quote}{inner}{quote}{suffix}")
        })
        .collect();
    Ok(TextOut::new(shown.join(&join)).fact("items", items.len()))
}

fn detect(input: &str) -> &'static str {
    if input.trim().contains('\n') {
        return "newline";
    }
    [('\t', "tab"), (';', "semicolon"), ('|', "pipe"), (',', "comma")]
        .into_iter()
        .find(|(c, _)| input.contains(*c))
        .map_or("space", |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn columns_to_rows_and_back() {
        let f = |s, p| run("text.list", s, p).text;
        assert_eq!(f("a\r\nb \n\nc\n", json!({})), "a, b, c");
        assert_eq!(f("a; b;c", json!({"join_with": "newline"})), "a\nb\nc");
        assert_eq!(f("a, b, a", json!({"join_with": "newline", "unique": true})), "a\nb");
        assert_eq!(f("D'Ávila\nZé", json!({"quote": "single"})), "'D''Ávila', 'Zé'");
        assert_eq!(
            f("a b", json!({"prefix": "<li>", "suffix": "</li>", "join_with": "custom", "join_custom": "\\n"})),
            "<li>a</li>\n<li>b</li>"
        );
        assert_eq!(f("a--b----c", json!({"split_by": "custom", "split_custom": "--", "keep_empty": true})), "a, b, , c");
        assert_eq!(fact(&run("text.list", "1,2,3", json!({})), "items"), "3");
    }
}
