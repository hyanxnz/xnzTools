//! A JSON model that keeps what usual parsers throw away: exact digits, key order, repeated keys
//! and the original escapes. The parser also understands JSON5-style input and says what it fixed.

use num_bigint::BigUint;
use std::borrow::Cow;

const MAX_DEPTH: usize = 256;
const MAX_ISSUES: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub enum Str<'a> {
    /// Body of a valid JSON string literal, escapes included, without the quotes.
    Raw(&'a str),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Json<'a> {
    Null,
    Bool(bool),
    /// A valid JSON number, digits as written.
    Num(Cow<'a, str>),
    Str(Str<'a>),
    Arr(Vec<Json<'a>>),
    Obj(Vec<(Str<'a>, Json<'a>)>),
}

impl Str<'_> {
    pub fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Text(s) => Cow::Borrowed(s),
            Self::Raw(r) if !r.contains('\\') => Cow::Borrowed(r),
            Self::Raw(r) => Cow::Owned(unescape(r)),
        }
    }
    fn write(&self, out: &mut String) {
        match self {
            Self::Raw(r) => {
                out.push('"');
                out.push_str(r);
                out.push('"');
            }
            Self::Text(s) => write_string(s, out),
        }
    }
}

impl From<String> for Str<'_> {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

impl Json<'_> {
    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(Str::Text(s.into()))
    }
    pub fn num(n: impl ToString) -> Self {
        Self::Num(Cow::Owned(n.to_string()))
    }
    pub fn is_scalar(&self) -> bool {
        !matches!(self, Self::Arr(_) | Self::Obj(_))
    }
    /// Scalars without quotes; containers as compact JSON; null as nothing.
    pub fn plain_text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Str(s) => s.text().into_owned(),
            _ => self.compact(),
        }
    }
    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }
    pub fn pretty(&self, indent: &str) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(indent), 0);
        out
    }
    pub fn write(&self, out: &mut String, indent: Option<&str>, depth: usize) {
        let newline = |out: &mut String, depth: usize| {
            if let Some(i) = indent {
                out.push('\n');
                (0..depth).for_each(|_| out.push_str(i));
            }
        };
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Num(n) => out.push_str(n),
            Self::Str(s) => s.write(out),
            Self::Arr(v) if v.is_empty() => out.push_str("[]"),
            Self::Obj(v) if v.is_empty() => out.push_str("{}"),
            Self::Arr(v) => {
                out.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    x.write(out, indent, depth + 1);
                }
                newline(out, depth);
                out.push(']');
            }
            Self::Obj(v) => {
                out.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    k.write(out);
                    out.push_str(if indent.is_some() { ": " } else { ":" });
                    x.write(out, indent, depth + 1);
                }
                newline(out, depth);
                out.push('}');
            }
        }
    }
    pub fn sort_keys(&mut self) {
        match self {
            Self::Arr(v) => v.iter_mut().for_each(Self::sort_keys),
            Self::Obj(v) => {
                v.sort_by(|(a, _), (b, _)| a.text().cmp(&b.text()));
                v.iter_mut().for_each(|(_, x)| x.sort_keys());
            }
            _ => {}
        }
    }
}

pub fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Decodes the escapes of a JSON string body. Unpaired surrogates become U+FFFD; unknown escapes lose the backslash.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let Some(c) = rest.chars().next() else {
            out.push('\\');
            break;
        };
        rest = &rest[c.len_utf8()..];
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0' => out.push('\0'),
            '\n' => {}
            'x' => match hex(rest, 2) {
                Some(n) => {
                    out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                    rest = &rest[2..];
                }
                None => out.push('x'),
            },
            'u' => {
                let Some(hi) = hex(rest, 4) else {
                    out.push('u');
                    continue;
                };
                rest = &rest[4..];
                let low = rest.strip_prefix("\\u").and_then(|r| hex(r, 4)).filter(|lo| (0xdc00..0xe000).contains(lo));
                match low {
                    Some(lo) if (0xd800..0xdc00).contains(&hi) => {
                        out.push(char::from_u32(0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)).unwrap_or('\u{fffd}'));
                        rest = &rest[6..];
                    }
                    _ => out.push(char::from_u32(hi).unwrap_or('\u{fffd}')),
                }
            }
            c => out.push(c),
        }
    }
    out.push_str(rest);
    out
}

fn hex(s: &str, digits: usize) -> Option<u32> {
    let h = s.get(..digits)?;
    if h.bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(h, 16).ok() } else { None }
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub at: usize,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Parsed<'a> {
    /// More than one for JSON Lines.
    pub roots: Vec<Json<'a>>,
    /// Departures from strict JSON that were understood anyway.
    pub issues: Vec<Issue>,
    /// What stopped the parser.
    pub fatal: Option<Issue>,
    pub repeated_keys: Vec<String>,
}

/// Parses strict JSON, JSON Lines and the usual hand-written variants: comments, trailing or missing
/// commas, single quotes, bare keys, hex numbers and Python literals.
pub fn parse(text: &str) -> Parsed<'_> {
    let mut p = Parser { text, b: text.as_bytes(), i: 0, issues: vec![], repeated: vec![] };
    if text.starts_with('\u{feff}') {
        p.i = 3;
    }
    let mut roots = vec![];
    let mut fatal = None;
    let mut last_end = 0;
    loop {
        if let Err(e) = p.skip_space() {
            fatal = Some(e);
            break;
        }
        if p.i >= p.b.len() {
            break;
        }
        if !roots.is_empty() && !text[last_end..p.i].contains('\n') {
            fatal = Some(p.issue("Unexpected content after the end of the JSON value"));
            break;
        }
        match p.value(0) {
            Ok(v) => roots.push(v),
            Err(e) => {
                fatal = Some(e);
                break;
            }
        }
        last_end = p.i;
    }
    if roots.is_empty() && fatal.is_none() && !text.trim().is_empty() {
        fatal = Some(p.issue("There is no JSON value here"));
    }
    Parsed { roots, issues: p.issues, fatal, repeated_keys: p.repeated }
}

struct Parser<'a> {
    text: &'a str,
    b: &'a [u8],
    i: usize,
    issues: Vec<Issue>,
    repeated: Vec<String>,
}

type Step<T> = Result<T, Issue>;

impl<'a> Parser<'a> {
    fn issue(&self, message: impl Into<String>) -> Issue {
        Issue { at: self.i, message: message.into() }
    }
    fn tolerate(&mut self, at: usize, message: impl Into<String>) {
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(Issue { at, message: message.into() });
        }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn char(&self) -> Option<char> {
        self.text.get(self.i..)?.chars().next()
    }

    fn skip_space(&mut self) -> Step<()> {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.i += 1,
                Some(b'/') if self.b.get(self.i + 1) == Some(&b'*') => {
                    let Some(end) = self.text[self.i + 2..].find("*/") else {
                        return Err(self.issue("This comment is never closed"));
                    };
                    self.tolerate(self.i, "JSON does not allow comments");
                    self.i += end + 4;
                }
                Some(b'#') => self.line_comment(),
                Some(b'/') if self.b.get(self.i + 1) == Some(&b'/') => self.line_comment(),
                Some(b) if b >= 0x80 => match self.char() {
                    Some(c) if c.is_whitespace() || c == '\u{feff}' => {
                        self.tolerate(self.i, format!("Invisible character U+{:04X} between values", c as u32));
                        self.i += c.len_utf8();
                    }
                    _ => return Ok(()),
                },
                _ => return Ok(()),
            }
        }
    }
    fn line_comment(&mut self) {
        self.tolerate(self.i, "JSON does not allow comments");
        self.i += self.text[self.i..].find('\n').unwrap_or(self.b.len() - self.i);
    }

    fn value(&mut self, depth: usize) -> Step<Json<'a>> {
        if depth > MAX_DEPTH {
            return Err(self.issue(format!("Nested more than {MAX_DEPTH} levels deep")));
        }
        match self.peek() {
            None => Err(self.issue("The text ends where a value was expected")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"' | b'\'') => Ok(Json::Str(self.string()?)),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.') => self.number(),
            Some(_) => self.word(),
        }
    }

    fn array(&mut self, depth: usize) -> Step<Json<'a>> {
        let open = self.i;
        self.i += 1;
        let mut items = vec![];
        loop {
            self.skip_space()?;
            match self.peek() {
                None => return Err(self.unclosed(open, '[')),
                Some(b']') => break,
                Some(b',') => return Err(self.issue("There is no value before this comma")),
                _ => {}
            }
            items.push(self.value(depth + 1)?);
            if !self.separator(open, b']')? {
                break;
            }
        }
        self.i += 1;
        Ok(Json::Arr(items))
    }

    fn object(&mut self, depth: usize) -> Step<Json<'a>> {
        let open = self.i;
        self.i += 1;
        let mut items: Vec<(Str<'a>, Json<'a>)> = vec![];
        loop {
            self.skip_space()?;
            let key = match self.peek() {
                None => return Err(self.unclosed(open, '{')),
                Some(b'}') => break,
                Some(b',') => return Err(self.issue("There is no property before this comma")),
                Some(b'"' | b'\'') => self.string()?,
                Some(_) => self.bare_key()?,
            };
            self.skip_space()?;
            if self.peek() != Some(b':') {
                return Err(self.issue(format!("Expected `:` after the key \"{}\"", clip(&key.text()))));
            }
            self.i += 1;
            self.skip_space()?;
            if matches!(self.peek(), Some(b',' | b'}')) {
                return Err(self.issue(format!("The key \"{}\" has no value", clip(&key.text()))));
            }
            let v = self.value(depth + 1)?;
            items.push((key, v));
            if !self.separator(open, b'}')? {
                break;
            }
        }
        self.i += 1;
        self.note_repeated(&items);
        Ok(Json::Obj(items))
    }

    fn note_repeated(&mut self, items: &[(Str<'a>, Json<'a>)]) {
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        for (k, _) in items {
            let k = k.text();
            if self.repeated.len() < MAX_ISSUES && !seen.insert(k.clone()) && !self.repeated.iter().any(|r| *r == k) {
                self.repeated.push(k.into_owned());
            }
        }
    }

    /// After an element: consumes the comma. False when the container ends (the closer is left in place).
    fn separator(&mut self, open: usize, close: u8) -> Step<bool> {
        let after_value = self.i;
        self.skip_space()?;
        match self.peek() {
            None => Err(self.unclosed(open, if close == b']' { '[' } else { '{' })),
            Some(c) if c == close => Ok(false),
            Some(b',') => {
                let comma = self.i;
                self.i += 1;
                self.skip_space()?;
                if self.peek() == Some(close) {
                    self.tolerate(comma, "JSON does not allow a comma after the last item");
                    return Ok(false);
                }
                Ok(true)
            }
            Some(b']' | b'}' | b':') => Err(self.issue(format!("Expected `,` or `{}`", close as char))),
            Some(_) if self.i > after_value => {
                self.tolerate(after_value, "A comma is missing between these items");
                Ok(true)
            }
            Some(_) => Err(self.issue(format!("Expected `,` or `{}`", close as char))),
        }
    }

    fn unclosed(&self, open: usize, bracket: char) -> Issue {
        let (line, _) = crate::util::line_col(self.text, open);
        self.issue(format!("The text ends before the `{bracket}` opened on line {line} is closed"))
    }

    fn string(&mut self) -> Step<Str<'a>> {
        let start = self.i;
        let quote = self.b[start];
        self.i += 1;
        let body = self.i;
        let mut strict = quote == b'"';
        loop {
            match self.peek() {
                None => return Err(Issue { at: start, message: "This text is missing its closing quote".into() }),
                Some(q) if q == quote => break,
                Some(b'\\') => {
                    let ok = match self.b.get(self.i + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => true,
                        Some(b'u') => self.text.get(self.i + 2..).is_some_and(|r| hex(r, 4).is_some()),
                        None => return Err(Issue { at: start, message: "This text is missing its closing quote".into() }),
                        _ => false,
                    };
                    if !ok && strict {
                        self.tolerate(self.i, "Invalid escape; a lone backslash must be written as `\\\\`");
                        strict = false;
                    }
                    self.i += 2;
                    while !self.text.is_char_boundary(self.i) {
                        self.i += 1;
                    }
                }
                Some(c) if c < 0x20 => {
                    if strict && c == b'\n' && !self.closes_soon(quote) {
                        return Err(Issue { at: start, message: "This text is missing its closing quote".into() });
                    }
                    if strict {
                        self.tolerate(self.i, "Line breaks and tabs inside a text must be escaped");
                    }
                    strict = false;
                    self.i += 1;
                }
                Some(_) => self.i += 1,
            }
        }
        let raw = &self.text[body..self.i];
        self.i += 1;
        if quote == b'\'' {
            self.tolerate(start, "JSON texts need double quotes");
        }
        Ok(if strict { Str::Raw(raw) } else { Str::Text(unescape(raw)) })
    }

    /// Tells a line break typed inside a text from a forgotten closing quote.
    fn closes_soon(&self, quote: u8) -> bool {
        let rest = &self.b[self.i + 1..];
        let Some(end) = rest.iter().position(|c| *c == quote) else { return false };
        let after = rest[end + 1..].iter().find(|c| !c.is_ascii_whitespace());
        matches!(after, None | Some(b',' | b'}' | b']' | b':'))
    }

    fn bare_key(&mut self) -> Step<Str<'a>> {
        let start = self.i;
        let end = self.word_end();
        if end == start {
            let c = self.char().unwrap_or(' ');
            return Err(self.issue(format!("Expected a key in double quotes, found `{c}`")));
        }
        self.tolerate(start, "JSON keys need double quotes");
        self.i = end;
        Ok(Str::Text(self.text[start..end].into()))
    }

    fn word_end(&self) -> usize {
        let rest = &self.text[self.i..];
        self.i + rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '-'))).unwrap_or(rest.len())
    }

    fn word(&mut self) -> Step<Json<'a>> {
        let start = self.i;
        let end = self.word_end();
        let word = &self.text[start..end];
        let (v, note) = match word {
            "null" => (Json::Null, None),
            "true" => (Json::Bool(true), None),
            "false" => (Json::Bool(false), None),
            "True" | "TRUE" => (Json::Bool(true), Some("`true` must be lowercase")),
            "False" | "FALSE" => (Json::Bool(false), Some("`false` must be lowercase")),
            "None" | "undefined" | "Null" | "NULL" => (Json::Null, Some("JSON writes a missing value as `null`")),
            "NaN" | "Infinity" => (Json::Null, Some("JSON has no NaN or Infinity; `null` was used")),
            "" => {
                let c = self.char().unwrap_or(' ');
                return Err(self.issue(format!("Expected a value, found `{c}`")));
            }
            _ => return Err(self.issue(format!("`{}` needs double quotes", clip(word)))),
        };
        if let Some(n) = note {
            self.tolerate(start, n);
        }
        self.i = end;
        Ok(v)
    }

    fn number(&mut self) -> Step<Json<'a>> {
        let start = self.i;
        let rest = &self.text[start..];
        let len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_'))).unwrap_or(rest.len());
        let raw = &rest[..len];
        self.i += len;
        if is_strict_number(raw) {
            return Ok(Json::Num(Cow::Borrowed(raw)));
        }
        let Some(fixed) = relaxed_number(raw) else {
            self.i = start;
            return Err(self.issue(format!("`{}` is not a valid number", clip(raw))));
        };
        self.tolerate(start, format!("`{}` is not written as a JSON number", clip(raw)));
        Ok(fixed)
    }
}

pub fn is_strict_number(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |mut i: usize| {
        let from = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        (i > from).then_some(i)
    };
    let start = usize::from(b.first() == Some(&b'-'));
    let Some(mut i) = digits(start) else { return false };
    if b[start] == b'0' && i > start + 1 {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        match digits(i + 1) {
            Some(j) => i = j,
            None => return false,
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        match digits(i + 1 + sign) {
            Some(j) => i = j,
            None => return false,
        }
    }
    i == b.len()
}

/// `+1`, `.5`, `5.`, `007`, `1_000` and `0xFF`.
fn relaxed_number(s: &str) -> Option<Json<'static>> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => ("-", b),
        None => ("", s.strip_prefix('+').unwrap_or(s)),
    };
    if matches!(body, "Infinity" | "NaN") {
        return Some(Json::Null);
    }
    if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        let n = BigUint::parse_bytes(h.as_bytes(), 16)?;
        return Some(Json::num(format!("{neg}{n}")));
    }
    let body = body.replace('_', "");
    let (mantissa, exp) = match body.find(['e', 'E']) {
        Some(i) => body.split_at(i),
        None => (body.as_str(), ""),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let int = match int.trim_start_matches('0') {
        "" => "0",
        i => i,
    };
    let dot = if frac.is_empty() { "" } else { "." };
    let n = format!("{neg}{int}{dot}{frac}{exp}");
    is_strict_number(&n).then(|| Json::num(n))
}

fn clip(s: &str) -> String {
    if s.chars().count() > 40 { s.chars().take(40).chain(['…']).collect() } else { s.into() }
}
