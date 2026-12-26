use crate::random::{secure, shuffle};
use crate::rx::{Flags, compile};
use std::collections::HashSet;
use xnz_core::{Category, Error, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const SORTS: [&str; 4] = ["sort_asc", "sort_desc", "sort_natural", "sort_length"];

pub fn register(r: &mut Registry) {
    let mut operations = vec!["dedupe"];
    operations.extend(SORTS);
    operations.extend(["reverse", "shuffle", "number", "trim", "remove_empty"]);
    r.text(
        ToolSpec::text("text.lines", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select("operation", &operations, "sort_asc"),
            Param::bool("ignore_case", false).when("operation", &["dedupe"]),
            Param::int("start", 0, 1_000_000, 1).when("operation", &["number"]),
            Param::text("separator", ". ").when("operation", &["number"]),
        ]),
        run,
    );
    r.text(
        ToolSpec::text("text.filter", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["keep", "remove"], "keep"),
            Param::text("pattern", ""),
            Param::select("match", &["contains", "starts", "ends", "exact", "regex"], "contains"),
            Param::bool("ignore_case", true),
        ]),
        filter,
    );
}

/// Dictionary order: accents and capitals only decide between otherwise equal lines.
fn folded(s: &str) -> String {
    if s.is_ascii() { s.to_ascii_lowercase() } else { deunicode::deunicode(s).to_lowercase() }
}

fn joined(lines: &[&str], like: &str) -> String {
    let mut out = lines.join("\n");
    if like.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    out
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let mut lines: Vec<&str> = input.lines().collect();
    let before = lines.len();
    match p.str("operation") {
        "dedupe" => {
            let mut seen = HashSet::new();
            let ignore = p.bool("ignore_case");
            lines.retain(|l| seen.insert(if ignore { l.to_lowercase() } else { (*l).to_owned() }));
        }
        "sort_asc" => lines.sort_by_cached_key(|l| (folded(l), *l)),
        "sort_desc" => {
            lines.sort_by_cached_key(|l| (folded(l), *l));
            lines.reverse();
        }
        "sort_natural" => {
            let mut keyed: Vec<(String, &str)> = lines.iter().map(|l| (folded(l), *l)).collect();
            keyed.sort_by(|a, b| natord::compare(&a.0, &b.0).then_with(|| a.1.cmp(b.1)));
            lines = keyed.into_iter().map(|(_, l)| l).collect();
        }
        "sort_length" => lines.sort_by_key(|l| l.chars().count()),
        "reverse" => lines.reverse(),
        "shuffle" => shuffle(&mut secure(), &mut lines),
        "trim" => lines.iter_mut().for_each(|l| *l = l.trim()),
        "remove_empty" => lines.retain(|l| !l.trim().is_empty()),
        _ => {
            let start = p.u32("start") as usize;
            let width = (start + before.saturating_sub(1)).to_string().len();
            let numbered: Vec<String> =
                lines.iter().enumerate().map(|(i, l)| format!("{:>width$}{}{l}", start + i, p.str("separator"))).collect();
            crate::util::check_output(numbered.iter().map(String::len).sum())?;
            return Ok(TextOut::new(numbered.join("\n")).fact("lines", before));
        }
    }
    let mut out = TextOut::new(joined(&lines, input));
    if before > 0 {
        out = out.fact("lines", lines.len());
        if lines.len() < before {
            out = out.fact("removed", before - lines.len());
        }
    }
    Ok(out)
}

fn filter(input: &str, p: &Params) -> Result<TextOut> {
    let wanted = p.str("pattern");
    if wanted.is_empty() || input.is_empty() {
        return Ok(TextOut::new(input));
    }
    let quoted = fancy_regex::escape(wanted);
    let pattern = match p.str("match") {
        "regex" => wanted.to_owned(),
        "starts" => format!("^{quoted}"),
        "ends" => format!("{quoted}$"),
        "exact" => format!("^{quoted}$"),
        _ => quoted.into_owned(),
    };
    let re = compile(&pattern, Flags { ignore_case: p.bool("ignore_case"), ..Flags::default() })
        .map_err(|e| e.into_error("pattern"))?;
    let keep = p.str("mode") == "keep";
    let start = std::time::Instant::now();
    let mut lines = vec![];
    let mut total = 0;
    for l in input.lines() {
        total += 1;
        let hit = re.is_match(l).map_err(|_| Error { param: Some("pattern".into()), ..crate::rx::too_slow() })?;
        if hit == keep {
            lines.push(l);
        }
        if start.elapsed().as_secs() >= 3 {
            return Err(crate::rx::too_slow());
        }
    }
    Ok(TextOut::new(joined(&lines, input)).fact("lines", lines.len()).fact("removed", total - lines.len()))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    fn op(s: &str, operation: &str) -> String {
        run("text.lines", s, json!({ "operation": operation })).text
    }

    #[test]
    fn sorting() {
        assert_eq!(op("Zebra\nárvore\nbola\nArara\nÉter", "sort_asc"), "Arara\nárvore\nbola\nÉter\nZebra");
        assert_eq!(op("a\nc\nb\n", "sort_desc"), "c\nb\na\n");
        assert_eq!(op("item 10\nitem 9\nItem 1", "sort_natural"), "Item 1\nitem 9\nitem 10");
        assert_eq!(op("ççç\na\nbb", "sort_length"), "a\nbb\nççç");
    }

    #[test]
    fn other_operations() {
        let out = run("text.lines", "a\nA\nb\r\na\n", json!({"operation": "dedupe"}));
        assert_eq!((out.text.as_str(), fact(&out, "removed")), ("a\nA\nb\n", "1"));
        assert_eq!(run("text.lines", "a\nA", json!({"operation": "dedupe", "ignore_case": true})).text, "a");
        assert_eq!(
            (op("a\nb", "reverse"), op(" a \n b", "trim"), op("a\n \n\nb", "remove_empty")),
            ("b\na".into(), "a\nb".into(), "a\nb".into())
        );
        assert_eq!(run("text.lines", "x\ny", json!({"operation": "number", "start": 9, "separator": ") "})).text, " 9) x\n10) y");
        let text: String = (0..200).map(|i| format!("{i}\n")).collect();
        let mixed = op(&text, "shuffle");
        assert_ne!(mixed, text);
        assert_eq!(op(&mixed, "sort_natural"), text);
    }

    #[test]
    fn filters() {
        let text = "Erro: disco\nok\nerro: rede\n";
        let f = |p| run("text.filter", text, p).text;
        assert_eq!(f(json!({"pattern": "ERRO"})), "Erro: disco\nerro: rede\n");
        assert_eq!(f(json!({"pattern": "erro", "ignore_case": false, "mode": "remove"})), "Erro: disco\nok\n");
        assert_eq!(f(json!({"pattern": "o$|k$", "match": "regex"})), "Erro: disco\nok\n");
        assert_eq!(f(json!({"pattern": "ok", "match": "exact"})), "ok\n");
        assert_eq!(f(json!({"pattern": "."})), "");
        assert_eq!(f(json!({})), text);
        assert_eq!(
            try_run("text.filter", "x", json!({"pattern": "(", "match": "regex"})).unwrap_err().param.as_deref(),
            Some("pattern")
        );
    }
}
