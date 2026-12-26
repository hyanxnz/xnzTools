use crate::dev::unicode::{is_invisible, is_removable};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.clean", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::bool("collapse_spaces", true),
            Param::bool("collapse_blank_lines", true),
            Param::bool("remove_invisible", true),
            Param::bool("join_lines", false),
            Param::bool("remove_html", false),
            Param::bool("straight_quotes", false),
            Param::bool("remove_accents", false),
        ]),
        run,
    );
    r.text(
        ToolSpec::text("text.slug", Category::Text).params(vec![
            Param::select("separator", &["hyphen", "underscore", "dot"], "hyphen"),
            Param::bool("lowercase", true),
            Param::int("max_length", 0, 1000, 0).advanced(),
        ]),
        slug,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let mut s = input.replace("\r\n", "\n");
    let mut out = TextOut::default();
    if p.bool("remove_html") {
        s = strip_html(&s);
    }
    if p.bool("remove_invisible") {
        let mut before = None;
        let mut removed = 0;
        s = s
            .chars()
            .filter_map(|c| {
                let gone = is_removable(c, before);
                removed += usize::from(gone);
                before = Some(c);
                // Spaces of unusual width stay spaces.
                if gone { None } else { Some(if is_invisible(c) && c.is_whitespace() { ' ' } else { c }) }
            })
            .collect();
        if removed > 0 {
            out = out.fact("invisible_removed", removed);
        }
    }
    if p.bool("join_lines") {
        s = join_lines(&s);
    }
    if p.bool("straight_quotes") {
        s = straight(&s);
    }
    if p.bool("remove_accents") {
        s = remove_accents(&s);
    }
    if p.bool("collapse_spaces") {
        s = s.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    }
    if p.bool("collapse_blank_lines") {
        let mut kept: Vec<&str> = vec![];
        for l in s.split('\n') {
            if !l.trim().is_empty() || kept.last().is_some_and(|k| !k.trim().is_empty()) {
                kept.push(l);
            }
        }
        s = kept.join("\n").trim_end().to_owned();
    }
    out.text = s;
    Ok(out)
}

pub fn remove_accents(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).nfc().collect()
}

fn straight(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '“' | '”' | '„' | '‟' | '«' | '»' | '″' => out.push('"'),
            '‘' | '’' | '‚' | '‛' | '′' | '‹' | '›' => out.push('\''),
            '–' | '—' | '−' | '‐' | '‑' => out.push('-'),
            '…' => out.push_str("..."),
            c => out.push(c),
        }
    }
    out
}

/// Text copied from a PDF has a line break at the end of every printed line.
fn join_lines(s: &str) -> String {
    let widest = s.lines().map(|l| l.trim().chars().count()).max().unwrap_or(0);
    let mut out = String::with_capacity(s.len());
    let mut previous = "";
    for line in s.lines().map(str::trim) {
        let ends_sentence = previous.ends_with(['.', '!', '?', ':', ';', '”', '"']);
        let short = previous.chars().count() * 10 < widest * 7;
        if line.is_empty() || previous.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
        } else if is_item(line) || ends_sentence && short {
            out.push('\n');
        } else if previous.ends_with('-')
            && previous.chars().rev().nth(1).is_some_and(char::is_alphabetic)
            && line.starts_with(char::is_lowercase)
        {
            out.pop();
        } else {
            out.push(' ');
        }
        out.push_str(line);
        previous = line;
    }
    out
}

fn is_item(line: &str) -> bool {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with(['•', '·', '▪', '◦', '*'])
        || line.starts_with("- ")
        || line.starts_with("– ")
        || rest.len() < line.len() && rest.starts_with([')', '.']) && rest[1..].starts_with(' ')
}

fn strip_html(s: &str) -> String {
    const BREAKS: [&str; 15] =
        ["br", "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "table", "ul", "ol", "blockquote"];
    let mut out = String::with_capacity(s.len());
    // Nothing after the last `>` can be a tag.
    let (mut rest, tail) = s.split_at(s.rfind('>').map_or(0, |i| i + 1));
    let mut unclosed = false;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map(|e| e + 3);
            unclosed |= end.is_none();
            rest = &rest[end.unwrap_or(rest.len())..];
            continue;
        }
        let name: String = rest[1..]
            .chars()
            .skip_while(|c| *c == '/')
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase();
        let is_tag = !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())
            || rest.starts_with("<!")
            || rest.starts_with("<?");
        let Some(end) = tag_end(rest).filter(|_| is_tag) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        if matches!(name.as_str(), "script" | "style") && !rest.starts_with("</") {
            // `to_ascii_lowercase` keeps byte offsets.
            let close = format!("</{name}");
            let after = &rest[end..];
            let stop = after.as_bytes().windows(close.len()).position(|w| w.eq_ignore_ascii_case(close.as_bytes()));
            unclosed |= stop.is_none();
            rest = &after[stop.unwrap_or(after.len())..];
            continue;
        }
        if BREAKS.contains(&name.as_str()) && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if name == "td" && rest.starts_with("</") {
            out.push('\t');
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    if !unclosed && !tail.starts_with("<!--") {
        out.push_str(tail);
    }
    html_escape::decode_html_entities(&out).into_owned()
}

/// Length of the tag; `>` inside quotes does not end it.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices().take(4_000) {
        match (quote, c) {
            (None, '>') => return Some(i + 1),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            _ => {}
        }
    }
    // An unbalanced quote or a very long attribute: settle for the first `>`.
    s.find('>').map(|i| i + 1)
}

fn slug(input: &str, p: &Params) -> Result<TextOut> {
    let sep = match p.str("separator") {
        "underscore" => '_',
        "dot" => '.',
        _ => '-',
    };
    let max = p.u32("max_length") as usize;
    let one = |line: &str| {
        let ascii = deunicode::deunicode_with_tofu(&line.replace(['\'', '’'], ""), " ");
        let ascii = if p.bool("lowercase") { ascii.to_lowercase() } else { ascii };
        let mut out = String::new();
        for word in ascii.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
            let joined = out.len() + usize::from(!out.is_empty()) + word.len();
            if max > 0 && joined > max {
                if out.is_empty() {
                    out.push_str(&word[..max.min(word.len())]);
                }
                break;
            }
            if !out.is_empty() {
                out.push(sep);
            }
            out.push_str(word);
        }
        out
    };
    Ok(TextOut::new(input.lines().map(one).collect::<Vec<_>>().join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn default_cleaning() {
        let out = run("text.clean", "  a\u{a0} b\t c \r\n\n\n\nx\u{200b}y 👩‍👧 ❤️\n\n", json!({}));
        assert_eq!((out.text.as_str(), fact(&out, "invisible_removed")), ("a b c\n\nxy 👩‍👧 ❤️", "1"));
    }

    #[test]
    fn options() {
        let f = |s, key: &str| run("text.clean", s, json!({ key: true })).text;
        assert_eq!(f("“Olá” — d’água…", "straight_quotes"), "\"Olá\" - d'água...");
        assert_eq!(f("Ação Ñandú e\u{301}", "remove_accents"), "Acao Nandu e");
        let html =
            "<style>p{}</style><p class=\"a>b\">Oi &amp; tchau</p><!-- x --><script>if(a<b){}</SCRIPT><ul><li>1 < 2<li>dois</ul>";
        assert_eq!(f(html, "remove_html"), "Oi & tchau\n1 < 2\ndois");
    }

    #[test]
    fn joins_pdf_lines() {
        let pdf = "Este é um pará-\ngrafo quebrado em várias\nlinhas pelo leitor.\nFim.\nOutro parágrafo aqui embaixo\ncontinua.\n\n• item um\n• item dois\n1. três";
        assert_eq!(
            run("text.clean", pdf, json!({"join_lines": true})).text,
            "Este é um parágrafo quebrado em várias linhas pelo leitor.\nFim.\nOutro parágrafo aqui embaixo continua.\n\n• item um\n• item dois\n1. três"
        );
    }

    #[test]
    fn broken_html_is_total() {
        for s in ["<", "<a", "<!--", "<script>", "a < b > c", "</", "<é>", "<a \"", "<style>é</styl", "&#xZZ; &amp"] {
            strip_html(s);
        }
        assert_eq!(strip_html("a < b > c <3"), "a < b > c <3");
        assert_eq!(strip_html("a<script>x > y; z") + &strip_html("b<!-- x > y"), "ab");
        let start = std::time::Instant::now();
        strip_html(&"<a \"".repeat(20_000));
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn slugs() {
        let f = |s, p| run("text.slug", s, p).text;
        assert_eq!(f("Olá, Mundo! D'água & Café\nSegunda  linha", json!({})), "ola-mundo-dagua-cafe\nsegunda-linha");
        assert_eq!(f("A B", json!({"separator": "underscore", "lowercase": false})), "A_B");
        assert_eq!(f("primeira palavra longa", json!({"max_length": 17})), "primeira-palavra");
        assert_eq!(f("extraordinariamente", json!({"max_length": 5})), "extra");
    }
}
