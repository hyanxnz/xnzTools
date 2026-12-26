use serde::{Deserialize, Serialize};
use similar::{ChangeTag, DiffOp, DiffTag, TextDiffConfig};
use std::borrow::Cow;
use std::fmt::Write;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use xnz_core::{Category, FileKind, Registry, Result, ToolSpec};

const MAX_INPUT: usize = 32 << 20;
const MAX_ROWS: usize = 50_000;
/// Lines longer than this are shown without marking what changed inside them.
const MAX_INLINE: usize = 5_000;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("text.diff", Category::Text).accepting(&[FileKind::Text]));
    r.call("text.diff", |_, args| Ok(serde_json::to_value(diff(&serde_json::from_value(args)?)?)?));
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Granularity {
    Line,
    #[default]
    Word,
    Char,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Args {
    a: String,
    b: String,
    ignore_whitespace: bool,
    ignore_case: bool,
    /// How finely changes inside a line are marked.
    granularity: Granularity,
}

#[derive(Serialize)]
struct Report {
    identical: bool,
    added: usize,
    removed: usize,
    /// 0 to 1.
    similarity: f32,
    rows: Vec<Row>,
    /// There are more rows than were returned; the patch is complete.
    truncated: bool,
    line_endings_differ: bool,
    /// Unified patch, empty when there are no differences.
    patch: String,
}

#[derive(Serialize)]
struct Row {
    kind: &'static str,
    left: Option<Side>,
    right: Option<Side>,
}

#[derive(Serialize)]
struct Side {
    line: usize,
    parts: Vec<Part>,
}

#[derive(Serialize, Debug, PartialEq)]
struct Part {
    text: String,
    changed: bool,
}

impl Side {
    fn whole(index: usize, text: &str) -> Self {
        Self { line: index + 1, parts: vec![Part { text: text.into(), changed: false }] }
    }
}

fn split(s: &str) -> Vec<&str> {
    let body = s.strip_suffix('\n').unwrap_or(s);
    if s.is_empty() { vec![] } else { body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect() }
}

fn diff(args: &Args) -> Result<Report> {
    if args.a.len() + args.b.len() > MAX_INPUT {
        return Err(crate::util::too_large("the text"));
    }
    let (a, b) = (split(&args.a), split(&args.b));
    let key = |l: &&str| -> String {
        let l = if args.ignore_whitespace { l.split_whitespace().collect() } else { (*l).to_owned() };
        if args.ignore_case { l.to_lowercase() } else { l }
    };
    let (keys_a, keys_b): (Vec<String>, Vec<String>) = (a.iter().map(key).collect(), b.iter().map(key).collect());
    let refs_a: Vec<&str> = keys_a.iter().map(String::as_str).collect();
    let refs_b: Vec<&str> = keys_b.iter().map(String::as_str).collect();
    // Past the time limit the result is still correct, only longer than necessary.
    let changes = TextDiffConfig::default().timeout(Duration::from_secs(2)).diff_slices(&refs_a, &refs_b);
    let mut r = Report {
        identical: true,
        added: 0,
        removed: 0,
        similarity: changes.ratio(),
        rows: vec![],
        truncated: false,
        line_endings_differ: !a.is_empty() && !b.is_empty() && args.a.contains("\r\n") != args.b.contains("\r\n"),
        patch: String::new(),
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    for op in changes.ops() {
        let (tag, old, new) = op.as_tag_tuple();
        if tag != DiffTag::Equal {
            r.identical = false;
            r.removed += old.len();
            r.added += new.len();
        }
        for i in 0..old.len().max(new.len()) {
            if r.rows.len() == MAX_ROWS {
                r.truncated = true;
                break;
            }
            let left = old.clone().nth(i).and_then(|n| Some((n, *a.get(n)?)));
            let right = new.clone().nth(i).and_then(|n| Some((n, *b.get(n)?)));
            let whole = |s: Option<(usize, &str)>| s.map(|(n, l)| Side::whole(n, l));
            r.rows.push(match (left, right) {
                (Some((n, x)), Some((m, y))) if tag == DiffTag::Replace => {
                    let (px, py) = inline(x, y, args.granularity, deadline);
                    Row {
                        kind: "replace",
                        left: Some(Side { line: n + 1, parts: px }),
                        right: Some(Side { line: m + 1, parts: py }),
                    }
                }
                (l, r) => {
                    let kind = match (tag, &r) {
                        (DiffTag::Equal, _) => "equal",
                        (_, None) => "delete",
                        _ => "insert",
                    };
                    Row { kind, left: whole(l), right: whole(r) }
                }
            });
        }
    }
    if !r.identical {
        r.patch = patch(&changes.grouped_ops(3), &a, &b, args);
    }
    Ok(r)
}

/// Marks what differs between two versions of a line.
fn inline(x: &str, y: &str, granularity: Granularity, deadline: Instant) -> (Vec<Part>, Vec<Part>) {
    let plain = |s: &str| vec![Part { text: s.into(), changed: false }];
    if granularity == Granularity::Line || x.len().max(y.len()) > MAX_INLINE || Instant::now() > deadline {
        return (plain(x), plain(y));
    }
    let pieces = |s| -> Vec<&str> {
        if granularity == Granularity::Char { str::graphemes(s, true).collect() } else { str::split_word_bounds(s).collect() }
    };
    let (tx, ty) = (pieces(x), pieces(y));
    let d = TextDiffConfig::default().deadline(deadline).diff_slices(&tx, &ty);
    // Lines with little in common are easier to read without confetti.
    if d.ratio() < 0.3 {
        return (plain(x), plain(y));
    }
    let (mut left, mut right) = (vec![], vec![]);
    for c in d.iter_all_changes() {
        if c.tag() != ChangeTag::Insert {
            push(&mut left, c.value(), c.tag() == ChangeTag::Delete);
        }
        if c.tag() != ChangeTag::Delete {
            push(&mut right, c.value(), c.tag() == ChangeTag::Insert);
        }
    }
    (left, right)
}

fn push(parts: &mut Vec<Part>, text: &str, changed: bool) {
    match parts.last_mut() {
        Some(p) if p.changed == changed => p.text.push_str(text),
        _ => parts.push(Part { text: text.into(), changed }),
    }
}

/// Built by hand because the compared lines are not the original ones when differences are ignored.
fn patch(groups: &[Vec<DiffOp>], a: &[&str], b: &[&str], args: &Args) -> String {
    let mut out = String::from("--- a\n+++ b\n");
    let open_ended = |s: &str| !s.is_empty() && !s.ends_with('\n');
    let (open_a, open_b) = (open_ended(&args.a), open_ended(&args.b));
    let mut line = |sign: char, text: &str, last: bool| {
        let _ = writeln!(out, "{sign}{text}");
        if last {
            out.push_str("\\ No newline at end of file\n");
        }
    };
    let position = |start: usize, len: usize| -> Cow<'static, str> {
        match len {
            0 => format!("{start},0").into(),
            1 => (start + 1).to_string().into(),
            _ => format!("{},{len}", start + 1).into(),
        }
    };
    for group in groups {
        let (Some(first), Some(end)) = (group.first(), group.last()) else { continue };
        let old = first.old_range().start..end.old_range().end;
        let new = first.new_range().start..end.new_range().end;
        line('@', &format!("@ -{} +{} @@", position(old.start, old.len()), position(new.start, new.len())), false);
        for op in group {
            let (tag, old, new) = op.as_tag_tuple();
            if tag == DiffTag::Equal {
                old.filter_map(|i| Some((i, a.get(i)?))).for_each(|(i, l)| line(' ', l, open_a && i + 1 == a.len()));
                continue;
            }
            old.filter_map(|i| Some((i, a.get(i)?))).for_each(|(i, l)| line('-', l, open_a && i + 1 == a.len()));
            new.filter_map(|i| Some((i, b.get(i)?))).for_each(|(i, l)| line('+', l, open_b && i + 1 == b.len()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::call;
    use serde_json::{Value, json};

    /// Minimal `patch`: enough to prove that the output describes the change.
    fn apply(a: &str, patch: &str) -> String {
        let source: Vec<&str> = a.lines().collect();
        let mut out: Vec<&str> = vec![];
        let mut at = 0;
        for l in patch.lines().skip(2) {
            if let Some(h) = l.strip_prefix("@@ -") {
                let mut n = h.split(' ').next().unwrap().split(',').map(|x| x.parse::<usize>().unwrap());
                let (start, len) = (n.next().unwrap(), n.next().unwrap_or(1));
                let start = if len == 0 { start } else { start - 1 };
                out.extend(&source[at..start]);
                at = start;
            } else if let Some(t) = l.strip_prefix('+') {
                out.push(t);
            } else if let Some(t) = l.strip_prefix([' ', '-']) {
                assert_eq!(source[at], t);
                at += 1;
                if l.starts_with(' ') {
                    out.push(t);
                }
            }
        }
        out.extend(&source[at..]);
        out.join("\n")
    }

    #[test]
    fn rows_with_marked_words() {
        let r = call("text.diff", json!({"a": "um\no gato preto dorme\ntrês\n", "b": "um\no gato branco dorme\ntrês\nquatro\n"}));
        let kinds: Vec<&str> = r["rows"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["equal", "replace", "equal", "insert"]);
        assert_eq!(
            r["rows"][1]["right"],
            json!({"line": 2, "parts": [{"text": "o gato ", "changed": false}, {"text": "branco", "changed": true}, {"text": " dorme", "changed": false}]})
        );
        assert_eq!((&r["rows"][3]["left"], &r["added"], &r["removed"]), (&Value::Null, &json!(2), &json!(1)));
        assert_eq!(r["patch"], "--- a\n+++ b\n@@ -1,3 +1,4 @@\n um\n-o gato preto dorme\n+o gato branco dorme\n três\n+quatro\n");
        let c = call("text.diff", json!({"a": "casa", "b": "casas", "granularity": "char"}));
        assert_eq!(c["rows"][0]["right"]["parts"][1], json!({"text": "s", "changed": true}));
    }

    #[test]
    fn patches_apply() {
        let a: String = (0..200).map(|i| format!("linha {i}\n")).collect();
        let b = a.replace("linha 3\n", "").replace("linha 50\n", "nova\noutra\n").replace("linha 199\n", "fim\n") + "x\n";
        for (a, b) in [(a.as_str(), b.as_str()), ("", "a\nb\n"), ("a\nb\n", ""), ("a", "b"), (b.as_str(), a.as_str())] {
            let r = call("text.diff", json!({"a": a, "b": b}));
            assert_eq!(apply(a, r["patch"].as_str().unwrap()), b.trim_end());
        }
        let r = call("text.diff", json!({"a": "a", "b": "b\n"}));
        assert_eq!(r["patch"], "--- a\n+++ b\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n");
    }

    #[test]
    fn ignoring_differences() {
        let same = |a: &str, b: &str, o: Value| {
            let mut args = json!({"a": a, "b": b});
            args.as_object_mut().unwrap().extend(o.as_object().unwrap().clone());
            call("text.diff", args)["identical"] == true
        };
        assert!(same("a  b", "ab ", json!({"ignore_whitespace": true})) && !same("a  b", "a b", json!({})));
        assert!(same("É", "é", json!({"ignore_case": true})) && !same("É", "é", json!({})));
        let r = call("text.diff", json!({"a": "a\r\nb\r\n", "b": "a\nb\n"}));
        assert_eq!((&r["identical"], &r["line_endings_differ"], &r["patch"]), (&json!(true), &json!(true), &json!("")));
        assert!(same("", "", json!({})));
    }

    #[test]
    fn unrelated_big_texts_finish() {
        let make =
            |salt: u64| -> String { (0..60_000u64).map(|i| format!("{} palavra\n", (i * 7919 + salt) % 50_021)).collect() };
        let start = Instant::now();
        let r = call("text.diff", json!({"a": make(1), "b": make(77)}));
        assert_eq!(r["truncated"], true);
        assert!(start.elapsed().as_secs() < 12, "{:?}", start.elapsed());
    }
}
