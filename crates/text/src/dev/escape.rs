use crate::json::value::{unescape, write_string};
use crate::util::invalid_at;
use std::borrow::Cow;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const TARGETS: &[&str] = &["json", "javascript", "regex", "shell_posix", "powershell", "sql", "csv", "unicode"];

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.escape", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("target", TARGETS, "json"),
            Param::select("mode", &["escape", "unescape"], "escape"),
            Param::bool("quotes", false).when("target", &["json", "javascript"]).when("mode", &["escape"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.is_empty() {
        return Ok(TextOut::default());
    }
    let quotes = p.bool("quotes");
    let text = if p.str("mode") == "escape" {
        match p.str("target") {
            "json" => json(input, quotes),
            "javascript" => javascript(input, quotes),
            "regex" => fancy_regex::escape(input).into_owned(),
            "shell_posix" => format!("'{}'", input.replace('\'', r"'\''")),
            "powershell" => format!("'{}'", input.replace('\'', "''")),
            "sql" => format!("'{}'", input.replace('\'', "''")),
            "csv" => csv_field(input).into_owned(),
            _ => unicode(input),
        }
    } else {
        let undone = match p.str("target") {
            "json" | "javascript" => undo_backslashes(input),
            "unicode" => Ok(undo_unicode(input)),
            "regex" => Ok(undo_regex(input)),
            "shell_posix" => undo_shell(input),
            "powershell" | "sql" => undo_doubled(input, '\''),
            _ => undo_doubled(input, '"'),
        };
        match undone {
            Ok(t) => t,
            Err((at, message)) => return Ok(invalid_at(input, at, message)),
        }
    };
    crate::util::check_output(text.len())?;
    Ok(TextOut::new(text))
}

type Undone = std::result::Result<String, (usize, &'static str)>;

fn json(s: &str, quotes: bool) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    write_string(s, &mut out);
    if quotes { out } else { out[1..out.len() - 1].to_owned() }
}

fn javascript(s: &str, quotes: bool) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\'' => out.push_str("\\'"),
            '"' if !quotes => out.push_str("\\\""),
            // Would start a substitution in a template literal.
            '`' if !quotes => out.push_str("\\`"),
            '$' if !quotes => out.push_str("\\$"),
            '\u{2028}' | '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    // Keeps `</script>` from ending an inline script.
    let out = out.replace("</", "<\\/");
    if quotes { format!("'{out}'") } else { out }
}

fn unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut units = [0u16; 2];
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            c.encode_utf16(&mut units).iter().for_each(|u| out.push_str(&format!("\\u{u:04x}")));
        }
    }
    out
}

pub fn csv_field(s: &str) -> Cow<'_, str> {
    let risky = s.contains(['"', ',', ';', '\n', '\r', '\t']) || s.starts_with(' ') || s.ends_with(' ');
    if risky { Cow::Owned(format!("\"{}\"", s.replace('"', "\"\""))) } else { Cow::Borrowed(s) }
}

fn undo_backslashes(s: &str) -> Undone {
    let t = s.trim();
    let quoted = t.len() >= 2 && ['"', '\'', '`'].iter().any(|q| t.starts_with(*q) && t.ends_with(*q));
    let body = if quoted { &t[1..t.len() - 1] } else { s };
    let trailing = body.len() - body.trim_end_matches('\\').len();
    if trailing % 2 == 1 {
        return Err((s.trim_end().len().saturating_sub(1 + usize::from(quoted)), "The text ends in the middle of an escape"));
    }
    // `\u{1F600}` is JavaScript only; the shared decoder knows the four-digit form.
    let mut plain = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find('\\') {
        let after = &rest[i + 1..];
        let code = after.strip_prefix("u{").and_then(|r| r.split_once('}')).filter(|(h, _)| (1..=6).contains(&h.len()));
        match code.and_then(|(h, tail)| Some((char::from_u32(u32::from_str_radix(h, 16).ok()?)?, tail))) {
            Some((c, tail)) => {
                plain.push_str(&rest[..i]);
                if c == '\\' {
                    plain.push('\\');
                }
                plain.push(c);
                rest = tail;
            }
            None => {
                let n = i + 1 + after.chars().next().map_or(0, char::len_utf8);
                plain.push_str(&rest[..n]);
                rest = &rest[n..];
            }
        }
    }
    plain.push_str(rest);
    Ok(unescape(&plain))
}

/// Only `\uXXXX`; every other backslash is ordinary text here.
fn undo_unicode(s: &str) -> String {
    let mut plain = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('\\') {
        plain.push_str(&rest[..i]);
        let is_code =
            rest[i + 1..].strip_prefix('u').and_then(|r| r.get(..4)).is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        plain.push_str(if is_code { "\\" } else { "\\\\" });
        rest = &rest[i + 1..];
    }
    plain.push_str(rest);
    unescape(&plain)
}

fn undo_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some('n' | 't' | 'r')) => out.push(match it.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                _ => '\r',
            }),
            // `\d` and friends are classes, not escaped characters.
            ('\\', Some(n)) if !n.is_alphanumeric() => {
                out.push(*n);
                it.next();
            }
            _ => out.push(c),
        }
    }
    out
}

fn undo_shell(s: &str) -> Undone {
    let mut out = String::with_capacity(s.len());
    let mut it = s.char_indices().peekable();
    while let Some((at, c)) = it.next() {
        match c {
            '\'' => loop {
                match it.next() {
                    Some((_, '\'')) => break,
                    Some((_, c)) => out.push(c),
                    None => return Err((at, "This quote is never closed")),
                }
            },
            '"' => loop {
                match it.next() {
                    Some((_, '"')) => break,
                    Some((_, '\\')) => match it.next() {
                        Some((_, '\n')) => {}
                        Some((_, c @ ('"' | '\\' | '$' | '`'))) => out.push(c),
                        Some((_, c)) => out.extend(['\\', c]),
                        None => return Err((at, "This quote is never closed")),
                    },
                    Some((_, c)) => out.push(c),
                    None => return Err((at, "This quote is never closed")),
                }
            },
            '\\' => match it.next() {
                Some((_, '\n')) => {}
                Some((_, c)) => out.push(c),
                None => return Err((at, "The text ends in the middle of an escape")),
            },
            c => out.push(c),
        }
    }
    Ok(out)
}

fn undo_doubled(s: &str, quote: char) -> Undone {
    let t = s.trim();
    let doubled = format!("{quote}{quote}");
    let body = match t.strip_prefix(quote) {
        None => return Ok(s.replace(&doubled, &quote.to_string())),
        Some(b) => b,
    };
    match body.strip_suffix(quote) {
        Some(b) if !b.replace(&doubled, "").contains(quote) => Ok(b.replace(&doubled, &quote.to_string())),
        _ => Err((s.len() - s.trim_start().len(), "This quote is never closed, or a quote inside is not doubled")),
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    const NASTY: &str = "it's \"é\" \\ $x `y`\n\ttab 😀 </script>";

    #[test]
    fn everything_round_trips() {
        for target in super::TARGETS {
            let e = run("dev.escape", NASTY, json!({"target": target})).text;
            let back = run("dev.escape", &e, json!({"target": target, "mode": "unescape"}));
            assert_eq!(back.text, NASTY, "{target}: {e}");
        }
    }

    #[test]
    fn known_results() {
        let e = |t: &str, s: &str| run("dev.escape", s, json!({"target": t})).text;
        assert_eq!(e("json", "a\"\u{1}é"), "a\\\"\\u0001é");
        assert_eq!(e("unicode", "é😀a"), "\\u00e9\\ud83d\\ude00a");
        assert_eq!(e("shell_posix", "it's"), r"'it'\''s'");
        assert_eq!(e("sql", "O'Brien"), "'O''Brien'");
        assert_eq!(e("csv", "a;b"), "\"a;b\"");
        assert_eq!(e("csv", "ab"), "ab");
        assert_eq!(e("regex", "1.5*(x)"), r"1\.5\*\(x\)");
        assert_eq!(run("dev.escape", "a\"b", json!({"quotes": true})).text, "\"a\\\"b\"");
    }

    #[test]
    fn unescapes_foreign_spellings() {
        let u = |t: &str, s: &str| run("dev.escape", s, json!({"target": t, "mode": "unescape"}));
        assert_eq!(u("javascript", r"'\x41\u{1F600}\u{5c}n'").text, "A😀\\n");
        assert_eq!(u("shell_posix", "a\\ b\"$x\\$\"'c'").text, "a b$x$c");
        assert_eq!(u("regex", r"\d\.\/").text, "\\d./");
        for (t, s) in [("json", "abc\\"), ("shell_posix", "'abc"), ("sql", "'a"), ("csv", "\"a\"b\"")] {
            assert_eq!(u(t, s).diagnostics.len(), 1, "{t}");
        }
    }
}
