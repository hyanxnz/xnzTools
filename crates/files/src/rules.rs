//! Turns an old file name into a new one. Pure functions; nothing here touches the disk.

use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::time::SystemTime;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use xnz_core::names::sanitize;
use xnz_core::{Error, Result};

const MAX_RULES: usize = 50;
/// Longer than any file system allows; stops rules from multiplying a name without end.
const RUNAWAY: usize = 4096;
const MAX_TEXT: usize = 1000;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Start,
    End,
    /// Before the character at `at` (0 is the first).
    Position,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    Lower,
    Upper,
    Title,
    Sentence,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExtMode {
    Lower,
    Upper,
    Replace,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Spaces {
    #[default]
    Keep,
    Underscore,
    Dash,
    Remove,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DateOf {
    #[default]
    Modified,
    Created,
}

fn yes() -> bool {
    true
}
fn one() -> i64 {
    1
}
fn end() -> Place {
    Place::End
}
fn dash() -> String {
    "-".into()
}
fn iso() -> String {
    "YYYY-MM-DD".into()
}

/// Applied in order, to the name without its extension.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Rule {
    Replace {
        find: String,
        #[serde(default)]
        with: String,
        #[serde(default)]
        regex: bool,
        #[serde(default)]
        case_sensitive: bool,
        #[serde(default = "yes")]
        all: bool,
    },
    Insert {
        text: String,
        #[serde(default = "end")]
        place: Place,
        #[serde(default)]
        at: usize,
    },
    Remove {
        #[serde(default)]
        from: usize,
        count: usize,
        #[serde(default)]
        from_end: bool,
    },
    Case {
        mode: Case,
    },
    Number {
        #[serde(default = "one")]
        start: i64,
        #[serde(default = "one")]
        step: i64,
        #[serde(default)]
        padding: usize,
        #[serde(default = "end")]
        place: Place,
        #[serde(default)]
        at: usize,
        #[serde(default = "dash")]
        separator: String,
        /// Starts over in each folder.
        #[serde(default)]
        per_folder: bool,
    },
    Date {
        #[serde(default)]
        of: DateOf,
        #[serde(default = "iso")]
        format: String,
        #[serde(default = "end")]
        place: Place,
        #[serde(default)]
        at: usize,
        #[serde(default = "dash")]
        separator: String,
    },
    Extension {
        mode: ExtMode,
        #[serde(default)]
        to: String,
    },
    Cleanup {
        /// Trims the ends and collapses repeated spaces.
        #[serde(default = "yes")]
        trim: bool,
        #[serde(default)]
        spaces: Spaces,
        #[serde(default)]
        remove_accents: bool,
    },
    Template {
        pattern: String,
    },
}

/// What rules may know about a file besides its name.
pub struct Subject {
    pub stem: String,
    pub ext: String,
    pub parent: String,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    /// Zero-based position in the whole list and within its folder.
    pub index: usize,
    pub index_in_folder: usize,
}

pub struct Rules(Vec<(Rule, Option<Regex>)>);

impl Rules {
    pub fn compile(rules: Vec<Rule>) -> Result<Self> {
        if rules.len() > MAX_RULES {
            return Err(Error::param("rules", format!("at most {MAX_RULES} rules")));
        }
        let compile = |r: Rule| {
            let texts = match &r {
                Rule::Replace { find, with, .. } => [find, with],
                Rule::Insert { text: t, .. } | Rule::Extension { to: t, .. } | Rule::Template { pattern: t } => [t, t],
                Rule::Number { separator, .. } => [separator, separator],
                Rule::Date { format, separator, .. } => [format, separator],
                Rule::Remove { .. } | Rule::Case { .. } | Rule::Cleanup { .. } => [const { &String::new() }; 2],
            };
            if texts.iter().any(|t| t.len() > MAX_TEXT) {
                return Err(Error::param("rules", "text too long"));
            }
            let re = match &r {
                Rule::Replace { find, regex, case_sensitive, .. } if !find.is_empty() => {
                    let source = if *regex { find.clone() } else { regex::escape(find) };
                    let re = RegexBuilder::new(&source).case_insensitive(!case_sensitive).size_limit(1 << 20).build();
                    Some(re.map_err(|e| Error::param("find", e.to_string()))?)
                }
                _ => None,
            };
            Ok((r, re))
        };
        rules.into_iter().map(compile).collect::<Result<_>>().map(Self)
    }

    /// The full new name, extension included. May be invalid; callers check with `problem`.
    pub fn apply(&self, s: &Subject) -> String {
        let mut stem = s.stem.clone();
        let mut ext = s.ext.clone();
        for (rule, re) in &self.0 {
            match rule {
                Rule::Replace { with, regex, all, .. } => {
                    let Some(re) = re else { continue };
                    let limit = usize::from(!all);
                    stem = if *regex {
                        re.replacen(&stem, limit, with.as_str()).into_owned()
                    } else {
                        re.replacen(&stem, limit, regex::NoExpand(with)).into_owned()
                    };
                }
                Rule::Insert { text, place, at } => stem = insert(&stem, &expand(text, &stem, &ext, s).0, *place, *at),
                Rule::Remove { from, count, from_end } => {
                    let n = stem.chars().count();
                    let start = if *from_end { n.saturating_sub(from.saturating_add(*count)) } else { *from };
                    let end = if *from_end { n.saturating_sub(*from) } else { from.saturating_add(*count) };
                    stem = stem.chars().enumerate().filter(|(i, _)| *i < start || *i >= end).map(|(_, c)| c).collect();
                }
                Rule::Case { mode } => stem = recase(&stem, *mode),
                Rule::Number { start, step, padding, place, at, separator, per_folder } => {
                    let i = if *per_folder { s.index_in_folder } else { s.index } as i64;
                    let n = start.saturating_add(step.saturating_mul(i));
                    let digits = format!("{n:0width$}", width = (*padding).min(20));
                    stem = attach(&stem, &digits, separator, *place, *at);
                }
                Rule::Date { of, format, place, at, separator } => {
                    let when = if *of == DateOf::Created { s.created } else { s.modified };
                    stem = attach(&stem, &date(when, format), separator, *place, *at);
                }
                Rule::Extension { mode, to } => {
                    ext = match mode {
                        ExtMode::Lower => ext.to_lowercase(),
                        ExtMode::Upper => ext.to_uppercase(),
                        ExtMode::Replace => to.trim().trim_start_matches('.').into(),
                    }
                }
                Rule::Cleanup { trim, spaces, remove_accents } => stem = cleanup(&stem, *trim, *spaces, *remove_accents),
                Rule::Template { pattern } => {
                    let (text, has_ext) = expand(pattern, &stem, &ext, s);
                    stem = text;
                    if has_ext {
                        (stem, ext) = split(&stem, false);
                    }
                }
            }
            if stem.len() > RUNAWAY {
                break;
            }
        }
        // Removing the whole name must not leave a bare `.jpg` behind.
        if ext.is_empty() || stem.trim().is_empty() { stem } else { format!("{stem}.{ext}") }
    }
}

/// Splits a name in stem and extension, treating `.tar.gz` and friends as one. Folders have no extension.
pub fn split(name: &str, is_dir: bool) -> (String, String) {
    let dot = match name.rfind('.') {
        Some(i) if i > 0 && !is_dir => i,
        _ => return (name.into(), String::new()),
    };
    let dot = match name[..dot].rfind('.') {
        Some(j) if j > 0 && name[j..dot].eq_ignore_ascii_case(".tar") => j,
        _ => dot,
    };
    (name[..dot].into(), name[dot + 1..].into())
}

fn byte_at(s: &str, at: usize) -> usize {
    s.char_indices().nth(at).map_or(s.len(), |(i, _)| i)
}

fn insert(s: &str, what: &str, place: Place, at: usize) -> String {
    let i = match place {
        Place::Start => 0,
        Place::End => s.len(),
        Place::Position => byte_at(s, at),
    };
    format!("{}{what}{}", &s[..i], &s[i..])
}

/// Inserts with a separator on the side facing the name.
fn attach(s: &str, what: &str, sep: &str, place: Place, at: usize) -> String {
    match place {
        _ if s.is_empty() || what.is_empty() => format!("{s}{what}"),
        Place::Start => format!("{what}{sep}{s}"),
        Place::End => format!("{s}{sep}{what}"),
        Place::Position => insert(s, what, place, at),
    }
}

fn recase(s: &str, mode: Case) -> String {
    match mode {
        Case::Lower => s.to_lowercase(),
        Case::Upper => s.to_uppercase(),
        Case::Title | Case::Sentence => {
            let mut out = String::with_capacity(s.len());
            let mut up = true;
            for c in s.chars() {
                if c.is_alphanumeric() {
                    if up {
                        out.extend(c.to_uppercase())
                    } else {
                        out.extend(c.to_lowercase())
                    }
                    up = false;
                } else {
                    out.push(c);
                    // An apostrophe is part of the word: "don't", "d'água".
                    up |= mode == Case::Title && !matches!(c, '\'' | '’') && !is_combining_mark(c);
                }
            }
            out
        }
    }
}

fn cleanup(s: &str, trim: bool, spaces: Spaces, accents: bool) -> String {
    let mut out = if accents { strip_accents(s) } else { s.to_string() };
    if trim {
        out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let with = match spaces {
        Spaces::Keep => return out,
        Spaces::Underscore => "_",
        Spaces::Dash => "-",
        Spaces::Remove => "",
    };
    out.split(char::is_whitespace).collect::<Vec<_>>().join(with)
}

fn strip_accents(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd().filter(|c| !is_combining_mark(*c)) {
        // Letters that carry their mark built in and so do not decompose.
        match c {
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("AE"),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("OE"),
            'ø' => out.push('o'),
            'Ø' => out.push('O'),
            'đ' | 'ð' => out.push('d'),
            'Đ' | 'Ð' => out.push('D'),
            'ł' => out.push('l'),
            'Ł' => out.push('L'),
            'ı' => out.push('i'),
            _ => out.push(c),
        }
    }
    out.nfc().collect()
}

/// `YYYY`, `YY`, `MM`, `DD`, `HH`, `mm`, `ss` in local time; anything else is kept. Blank without a date.
pub fn date(t: Option<SystemTime>, format: &str) -> String {
    let Some(z) = t.and_then(crate::fsx::local) else { return String::new() };
    let mut out = String::new();
    let mut rest = format;
    while let Some(c) = rest.chars().next() {
        let fields = [
            ("YYYY", format!("{:04}", z.year())),
            ("YY", format!("{:02}", z.year().rem_euclid(100))),
            ("MM", format!("{:02}", z.month())),
            ("DD", format!("{:02}", z.day())),
            ("HH", format!("{:02}", z.hour())),
            ("mm", format!("{:02}", z.minute())),
            ("ss", format!("{:02}", z.second())),
        ];
        match fields.iter().find(|(k, _)| rest.starts_with(k)) {
            Some((k, v)) => {
                out.push_str(v);
                rest = &rest[k.len()..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// Expands `{name}`, `{ext}`, `{parent}`, `{n}`, `{n:3}`, `{date}` and `{date:YYYYMMDD}`. Tells whether
/// `{ext}` was used. Unknown tokens stay as typed.
fn expand(pattern: &str, stem: &str, ext: &str, s: &Subject) -> (String, bool) {
    let mut out = String::new();
    let mut has_ext = false;
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}').map(|c| open + c) else { break };
        let token = &rest[open + 1..close];
        let (key, arg) = token.split_once(':').unwrap_or((token, ""));
        match key {
            "name" => out.push_str(stem),
            "ext" => {
                has_ext = true;
                out.push_str(ext);
            }
            "parent" => out.push_str(&s.parent),
            "n" => out.push_str(&format!("{:0width$}", s.index + 1, width = arg.parse::<usize>().unwrap_or(0).min(20))),
            "date" => out.push_str(&date(s.modified, if arg.is_empty() { "YYYY-MM-DD" } else { arg })),
            _ => out.push_str(&rest[open..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    (out, has_ext)
}

/// Why a name cannot be used, as a stable code.
pub fn problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() || name.chars().all(|c| c == '.') {
        Some("empty")
    } else if name.encode_utf16().count() > 255 {
        Some("too_long")
    } else if name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        Some("illegal_characters")
    } else if name.ends_with(['.', ' ']) {
        Some("trailing_dot_or_space")
    } else if sanitize(name) == format!("_{name}") {
        Some("reserved")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn subject(name: &str) -> Subject {
        let (stem, ext) = split(name, false);
        let t = crate::fsx::from_unix(1_700_000_000);
        Subject { stem, ext, parent: "Férias".into(), modified: t, created: t, index: 4, index_in_folder: 1 }
    }
    fn run(rules: Value, name: &str) -> String {
        Rules::compile(serde_json::from_value(rules).unwrap()).unwrap().apply(&subject(name))
    }

    #[test]
    fn replaces() {
        assert_eq!(run(json!([{"type": "replace", "find": "IMG", "with": "foto"}]), "img_img.jpg"), "foto_foto.jpg");
        let first = json!([{"type": "replace", "find": "a", "with": "$1", "all": false, "case_sensitive": true}]);
        assert_eq!(run(first, "Aaa.a"), "A$1a.a");
        let re = json!([{"type": "replace", "find": r"(\d+)-(\d+)", "with": "$2.$1", "regex": true}]);
        assert_eq!(run(re, "12-34.txt"), "34.12.txt");
        assert_eq!(run(json!([{"type": "replace", "find": "É", "with": "e"}]), "café.md"), "cafe.md");
        assert_eq!(run(json!([{"type": "replace", "find": "", "with": "x"}]), "a.b"), "a.b");
        let bad: Vec<Rule> = serde_json::from_value(json!([{"type": "replace", "find": "(", "regex": true}])).unwrap();
        assert_eq!(Rules::compile(bad).err().unwrap().param.as_deref(), Some("find"));
    }

    #[test]
    fn inserts_removes_and_numbers() {
        assert_eq!(run(json!([{"type": "insert", "text": "x", "place": "position", "at": 2}]), "ação.txt"), "açxão.txt");
        assert_eq!(run(json!([{"type": "insert", "text": "x", "place": "position", "at": 99}]), "a.txt"), "ax.txt");
        assert_eq!(run(json!([{"type": "insert", "text": "{parent} {n:2} ", "place": "start"}]), "a.txt"), "Férias 05 a.txt");
        assert_eq!(run(json!([{"type": "remove", "from": 1, "count": 2}]), "ação.txt"), "ao.txt");
        assert_eq!(run(json!([{"type": "remove", "from": 1, "count": 2, "from_end": true}]), "abcde.txt"), "abe.txt");
        assert_eq!(run(json!([{"type": "remove", "from": 0, "count": usize::MAX}]), "a.txt"), "");
        assert_eq!(run(json!([{"type": "number", "start": 10, "step": 5, "padding": 4}]), "a.txt"), "a-0030.txt");
        let per = json!([{"type": "number", "per_folder": true, "place": "start", "separator": " "}]);
        assert_eq!(run(per, "a.txt"), "2 a.txt");
    }

    #[test]
    fn cases_and_cleanup() {
        assert_eq!(run(json!([{"type": "case", "mode": "title"}]), "copo d'água-ÁGIL (novo).TXT"), "Copo D'água-Ágil (Novo).TXT");
        assert_eq!(run(json!([{"type": "case", "mode": "sentence"}]), "ÉPOCA DE OURO.txt"), "Época de ouro.txt");
        let c = json!([{"type": "cleanup", "remove_accents": true, "spaces": "underscore"}]);
        assert_eq!(run(c, "  São   João ß.txt"), "Sao_Joao_ss.txt");
        assert_eq!(run(json!([{"type": "extension", "mode": "lower"}]), "A.JPG"), "A.jpg");
        assert_eq!(run(json!([{"type": "extension", "mode": "replace", "to": ".png"}]), "A.tar.gz"), "A.png");
    }

    #[test]
    fn templates_and_dates() {
        assert_eq!(run(json!([{"type": "template", "pattern": "{parent}_{n:3}"}]), "a.jpg"), "Férias_005.jpg");
        assert_eq!(run(json!([{"type": "template", "pattern": "{ext}-{name}.bak"}]), "a.jpg"), "jpg-a.bak");
        assert_eq!(run(json!([{"type": "template", "pattern": "{name}.{ext}"}]), "a.tar.gz"), "a.tar.gz");
        let d = run(json!([{"type": "date", "format": "YYYYMMDD", "place": "start"}]), "a.jpg");
        assert!(d == "20231114-a.jpg" || d == "20231115-a.jpg", "{d}");
        assert_eq!(run(json!([{"type": "template", "pattern": "{x}{name"}]), "a.jpg"), "{x}{name.jpg");
    }

    #[test]
    fn names_that_cannot_exist() {
        for (n, why) in [
            ("", "empty"),
            ("..", "empty"),
            ("a/b", "illegal_characters"),
            ("a:b", "illegal_characters"),
            ("con.txt", "reserved"),
            ("Lpt1", "reserved"),
            ("a.", "trailing_dot_or_space"),
        ] {
            assert_eq!(problem(n), Some(why), "{n}");
        }
        assert_eq!(problem(&"é".repeat(256)), Some("too_long"));
        assert_eq!(problem("_con.txt"), None);
        assert_eq!(problem("Olá 🎉.txt"), None);
    }

    #[test]
    fn runaway_growth_stops() {
        let grow = vec![json!({"type": "replace", "find": "a", "with": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}); 50];
        assert!(run(Value::from(grow), "a.txt").len() < 1 << 20);
    }
}
