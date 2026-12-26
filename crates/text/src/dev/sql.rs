use crate::util::diagnostic;
use sqlformat::{Dialect, FormatOptions, Indent, QueryParams};
use xnz_core::{Category, Diagnostic, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_INPUT: usize = 4 << 20;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.sql", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["format", "minify"], "format"),
            Param::select("dialect", &["generic", "postgres", "sqlserver"], "generic"),
            Param::select("indent", crate::json::INDENTS, "2").when("mode", &["format"]),
            Param::bool("uppercase", true).when("mode", &["format"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.trim().is_empty() {
        return Ok(TextOut::default());
    }
    if input.len() > MAX_INPUT {
        return Err(crate::util::too_large("the query"));
    }
    let dialect = match p.str("dialect") {
        "postgres" => Dialect::PostgreSql,
        "sqlserver" => Dialect::SQLServer,
        _ => Dialect::Generic,
    };
    let pieces = split(input, dialect);
    let mut out = TextOut::default().lang("sql");
    out.diagnostics = check(input, &pieces);
    out.text = if p.str("mode") == "minify" {
        minify(&pieces)
    } else {
        let options = FormatOptions {
            indent: match p.str("indent") {
                "tab" => Indent::Tabs,
                "4" => Indent::Spaces(4),
                _ => Indent::Spaces(2),
            },
            uppercase: p.bool("uppercase").then_some(true),
            lines_between_queries: 2,
            dialect,
            ..Default::default()
        };
        sqlformat::format(input, &QueryParams::None, &options)
    };
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Space,
    Comment,
    /// `/*+ ... */` and `/*! ... */` change how the query runs.
    Hint,
    Quoted {
        closed: bool,
    },
    Code,
}

struct Piece<'a> {
    kind: Kind,
    at: usize,
    text: &'a str,
}

fn split(sql: &str, dialect: Dialect) -> Vec<Piece<'_>> {
    let mut out = vec![];
    let mut i = 0;
    while i < sql.len() {
        let rest = &sql[i..];
        let first = rest.chars().next().unwrap_or(' ');
        let until = |from: usize, end: &str| rest[from..].find(end).map(|n| from + n + end.len());
        let (kind, len) = match first {
            c if c.is_whitespace() => (Kind::Space, rest.len() - rest.trim_start().len()),
            '-' if rest.starts_with("--") => (Kind::Comment, rest.find('\n').unwrap_or(rest.len())),
            '/' if rest.starts_with("/*") => {
                let hint = rest[2..].starts_with(['+', '!']);
                (if hint { Kind::Hint } else { Kind::Comment }, until(2, "*/").unwrap_or(rest.len()))
            }
            '\'' | '"' | '`' => quoted(rest, first),
            '[' if dialect == Dialect::SQLServer => quoted(rest, ']'),
            '$' if dialect == Dialect::PostgreSql && dollar_tag(rest).is_some() => {
                let tag = dollar_tag(rest).unwrap_or("$$");
                let end = until(tag.len(), tag);
                (Kind::Quoted { closed: end.is_some() }, end.unwrap_or(rest.len()))
            }
            c if c.is_alphanumeric() || c == '_' => {
                (Kind::Code, rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len()))
            }
            c => (Kind::Code, c.len_utf8()),
        };
        out.push(Piece { kind, at: i, text: &rest[..len] });
        i += len;
    }
    out
}

/// A quoted text; a doubled quote stands for itself.
fn quoted(rest: &str, close: char) -> (Kind, usize) {
    let mut from = 1;
    while let Some(n) = rest[from..].find(close) {
        from += n + 1;
        if !rest[from..].starts_with(close) {
            return (Kind::Quoted { closed: true }, from);
        }
        from += 1;
    }
    (Kind::Quoted { closed: false }, rest.len())
}

fn dollar_tag(rest: &str) -> Option<&str> {
    let end = rest[1..].find('$')? + 2;
    let name = &rest[1..end - 1];
    let ok = !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    ok.then(|| &rest[..end])
}

fn check(sql: &str, pieces: &[Piece]) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut open = vec![];
    for p in pieces {
        match (p.kind, p.text) {
            (Kind::Quoted { closed: false }, _) => out.push(diagnostic(sql, p.at, "This quote is never closed")),
            (Kind::Code, "(") => open.push(p.at),
            (Kind::Code, ")") if open.pop().is_none() => out.push(diagnostic(sql, p.at, "This `)` has no matching `(`")),
            _ => {}
        }
    }
    out.extend(open.last().map(|at| diagnostic(sql, *at, "This `(` is never closed")));
    out.truncate(20);
    out
}

fn minify(pieces: &[Piece]) -> String {
    let mut out = String::new();
    let mut space = false;
    let tight = |c: Option<char>| c.is_none_or(|c| matches!(c, ',' | ';' | '(' | ')' | '=' | '\n'));
    for p in pieces {
        if matches!(p.kind, Kind::Space | Kind::Comment) {
            space = true;
            continue;
        }
        if space && !tight(out.chars().next_back()) && !tight(p.text.chars().next()) {
            out.push(' ');
        }
        space = false;
        out.push_str(p.text);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    const SRC: &str = "select id, 'it''s -- not a comment' as x from users u -- people\nwhere u.id in (1, 2) /* two */ and name = \"Zé  Silva\"";

    #[test]
    fn formats_with_uppercase_keywords() {
        let t = run("dev.sql", SRC, json!({})).text;
        assert!(t.starts_with("SELECT\n  id,\n  'it''s -- not a comment' AS x\nFROM\n  users u"), "{t}");
        assert!(run("dev.sql", "select 1", json!({"uppercase": false})).text.starts_with("select"));
    }

    #[test]
    fn minifies_without_touching_texts() {
        let t = run("dev.sql", SRC, json!({"mode": "minify"})).text;
        assert_eq!(t, "select id,'it''s -- not a comment' as x from users u where u.id in(1,2)and name=\"Zé  Silva\"");
        let pg = run("dev.sql", "select  $a$ x  y $a$ ,  1 - -1", json!({"mode": "minify", "dialect": "postgres"})).text;
        assert_eq!(pg, "select $a$ x  y $a$,1 - -1");
        let ms = run("dev.sql", "select [a  b] /*+ hint */ from t", json!({"mode": "minify", "dialect": "sqlserver"})).text;
        assert_eq!(ms, "select [a  b] /*+ hint */ from t");
    }

    #[test]
    fn reports_unbalanced_quotes_and_parentheses() {
        for (src, column) in [("select 'a", 8), ("select (1", 8), ("select 1)", 9), ("(')", 2)] {
            let out = run("dev.sql", src, json!({}));
            assert_eq!(out.diagnostics[0].column, column, "{src}");
            assert!(!out.text.is_empty());
        }
        run("dev.sql", "é😀 $$ [ ' /* ", json!({"dialect": "postgres"}));
    }
}
