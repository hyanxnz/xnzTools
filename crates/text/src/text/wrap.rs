use unicode_segmentation::UnicodeSegmentation;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.wrap", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["words", "exact", "unwrap"], "words"),
            Param::int("width", 1, 10_000, 80).when("mode", &["words", "exact"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let width = p.u32("width") as usize;
    let lines = input.lines();
    let mut out = match p.str("mode") {
        "unwrap" => return Ok(TextOut::new(unwrap(input))),
        "exact" => lines.map(|l| exact(l, width)).collect::<Vec<_>>().join("\n"),
        _ => lines.map(|l| words(l, width)).collect::<Vec<_>>().join("\n"),
    };
    if input.ends_with('\n') {
        out.push('\n');
    }
    Ok(TextOut::new(out))
}

fn exact(line: &str, width: usize) -> String {
    let mut out = String::with_capacity(line.len() + line.len() / width + 1);
    for (i, g) in line.graphemes(true).enumerate() {
        if i > 0 && i % width == 0 {
            out.push('\n');
        }
        out.push_str(g);
    }
    out
}

/// Breaks between words, repeating the indentation; a word wider than the line gets its own.
fn words(line: &str, width: usize) -> String {
    let size = |s: &str| if s.is_ascii() { s.len() } else { s.graphemes(true).count() };
    if size(line) <= width {
        return line.trim_end().to_owned();
    }
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    let indent = if size(indent) * 2 > width { "" } else { indent };
    let mut out = String::from(indent);
    let mut used = size(indent);
    let mut first = true;
    for word in body.split_whitespace() {
        let n = size(word);
        if !first && used + 1 + n > width {
            out.push('\n');
            out.push_str(indent);
            used = size(indent);
            first = true;
        }
        if !first {
            out.push(' ');
            used += 1;
        }
        out.push_str(word);
        used += n;
        first = false;
    }
    out
}

/// One line per paragraph; blank lines separate paragraphs.
fn unwrap(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut open = false;
    for line in input.lines().map(str::trim) {
        if line.is_empty() {
            out.push_str(if open { "\n\n" } else { "" });
            open = false;
        } else {
            out.push_str(if open { " " } else { "" });
            out.push_str(line);
            open = true;
        }
    }
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    #[test]
    fn wraps_and_unwraps() {
        let f = |s: &str, p| run("text.wrap", s, p).text;
        let text = "A ligeira raposa marrom salta sobre o cão preguiçoso.";
        let wrapped = f(text, json!({"width": 20}));
        assert_eq!(wrapped, "A ligeira raposa\nmarrom salta sobre o\ncão preguiçoso.");
        assert_eq!(f(&format!("{wrapped}\n\n\nFim\n"), json!({"mode": "unwrap"})), format!("{text}\n\nFim"));
        assert_eq!(f("  um dois três", json!({"width": 9})), "  um dois\n  três");
        assert_eq!(f("ação👩‍👧!", json!({"width": 2, "mode": "exact"})), "aç\não\n👩‍👧!");
        assert_eq!(f("supercalifragilistic a", json!({"width": 5})), "supercalifragilistic\na");
        assert_eq!(f("a\n\nb\n", json!({})), "a\n\nb\n");
    }
}
