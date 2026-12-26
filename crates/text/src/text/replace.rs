use crate::rx::{Flags, compile, replace};
use crate::util::unescape_typed;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.replace", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::text("find", ""),
            Param::text("replace_with", ""),
            Param::bool("ignore_case", false),
            Param::bool("whole_word", false),
            Param::bool("escapes", false),
            Param::bool("regex", false),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let find = p.str("find");
    if find.is_empty() || input.is_empty() {
        return Ok(TextOut::new(input));
    }
    let regex = p.bool("regex");
    let typed = |s: &str| if p.bool("escapes") { unescape_typed(s) } else { s.to_owned() };
    let (mut pattern, template) = if regex {
        (format!("(?:{find})"), unescape_typed(p.str("replace_with")))
    } else {
        (fancy_regex::escape(&typed(find)).into_owned(), typed(p.str("replace_with")).replace('$', "$$"))
    };
    let flags = Flags { ignore_case: p.bool("ignore_case"), multi_line: true, ..Flags::default() };
    if regex {
        // Compiled as typed first, so that positions in messages are right.
        compile(find, flags).map_err(|e| e.into_error("find"))?;
    }
    if p.bool("whole_word") {
        let is_word = |c: Option<char>| regex || c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let (before, after) = (is_word(find.chars().next()), is_word(find.chars().next_back()));
        pattern = format!("{}{pattern}{}", if before { r"\b" } else { "" }, if after { r"\b" } else { "" });
    }
    let re = compile(&pattern, flags).map_err(|e| e.into_error("find"))?;
    let (text, count) = replace(&re, input, &template, true)?;
    Ok(TextOut::new(text).fact("replacements", count))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    #[test]
    fn literal() {
        let out = run("text.replace", "custa $5 (cinco) $5", json!({"find": "$5", "replace_with": "R$1"}));
        assert_eq!((out.text.as_str(), fact(&out, "replacements")), ("custa R$1 (cinco) R$1", "2"));
        let f = |s, p| run("text.replace", s, p).text;
        assert_eq!(f("Pé pé", json!({"find": "PÉ", "replace_with": "x", "ignore_case": true})), "x x");
        assert_eq!(f("ana banana ana", json!({"find": "ana", "replace_with": "eva", "whole_word": true})), "eva banana eva");
        assert_eq!(f("a, b", json!({"find": ", ", "replace_with": "\\n", "escapes": true})), "a\nb");
        assert_eq!(f("C:\\new", json!({"find": "\\new", "replace_with": "\\t"})), "C:\\t");
        assert_eq!(f("abc", json!({"find": "", "replace_with": "x"})), "abc");
    }

    #[test]
    fn regex() {
        let f = |s, p| run("text.replace", s, p).text;
        assert_eq!(
            f("2024-01-31", json!({"find": r"(\d+)-(\d+)-(\d+)", "replace_with": "$3/$2/$1", "regex": true})),
            "31/01/2024"
        );
        assert_eq!(f("a\nb", json!({"find": "^", "replace_with": "> ", "regex": true})), "> a\n> b");
        let e = try_run("text.replace", "x", json!({"find": "a(", "regex": true})).unwrap_err();
        assert!(e.param.as_deref() == Some("find") && e.detail.contains("(at 2)"), "{}", e.detail);
    }

    #[test]
    fn large_text_is_quick() {
        let start = std::time::Instant::now();
        let out = run(
            "text.replace",
            &"casa amarela ".repeat(200_000),
            json!({"find": "casa", "replace_with": "lar", "whole_word": true}),
        );
        assert_eq!(fact(&out, "replacements"), "200000");
        assert!(start.elapsed().as_secs() < 8, "{:?}", start.elapsed());
    }
}
