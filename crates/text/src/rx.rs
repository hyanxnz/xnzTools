//! User-written regular expressions: bounded compilation, matching and replacement.

use fancy_regex::{Captures, CompileError, Regex, RegexBuilder};
use std::time::{Duration, Instant};
use xnz_core::{Error, ErrorCode, Result};

const MAX_PATTERN: usize = 20_000;
const MAX_TIME: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub ignore_case: bool,
    pub multi_line: bool,
    pub dot_all: bool,
    pub extended: bool,
}

#[derive(Debug, Clone)]
pub struct PatternError {
    /// Byte offset in the pattern, when known.
    pub at: Option<usize>,
    pub message: String,
}

impl PatternError {
    pub fn into_error(self, param: &str) -> Error {
        let place = self.at.map_or(String::new(), |i| format!(" (at {})", i + 1));
        Error::param(param, self.message + &place)
    }
}

pub fn compile(pattern: &str, flags: Flags) -> std::result::Result<Regex, PatternError> {
    if pattern.len() > MAX_PATTERN {
        return Err(PatternError { at: None, message: format!("Longer than {MAX_PATTERN} characters") });
    }
    RegexBuilder::new(pattern)
        .case_insensitive(flags.ignore_case)
        .multi_line(flags.multi_line)
        .dot_matches_new_line(flags.dot_all)
        .verbose_mode(flags.extended)
        .backtrack_limit(500_000)
        .delegate_size_limit(8 << 20)
        .delegate_dfa_size_limit(8 << 20)
        .max_prog_size(200_000)
        .build()
        .map_err(|e| describe(pattern, &e))
}

fn describe(pattern: &str, e: &fancy_regex::Error) -> PatternError {
    if let fancy_regex::Error::ParseError(at, kind) = e {
        let mut at = (*at).min(pattern.len());
        while !pattern.is_char_boundary(at) {
            at -= 1;
        }
        // Reported at the end of the pattern; the parenthesis itself is more useful.
        if matches!(kind, fancy_regex::ParseError::UnclosedOpenParen) {
            at = unclosed_paren(pattern).unwrap_or(at);
        }
        return PatternError { at: Some(at), message: kind.to_string() };
    }
    let message = match e {
        fancy_regex::Error::CompileError(c) => match &**c {
            CompileError::InnerError(inner) if inner.size_limit().is_some() => "The pattern is too large".into(),
            CompileError::InnerError(inner) => match inner.syntax_error() {
                // Syntax errors print as a drawing over several lines, with the reason last.
                Some(s) => {
                    let text = s.to_string();
                    let last = text.lines().last().unwrap_or_default();
                    last.strip_prefix("error: ").unwrap_or(last).to_owned()
                }
                None => inner.to_string(),
            },
            other => other.to_string(),
        },
        other => other.to_string(),
    };
    PatternError { at: None, message }
}

fn unclosed_paren(pattern: &str) -> Option<usize> {
    let mut open = vec![];
    let mut in_class = false;
    let mut it = pattern.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '\\' => {
                it.next();
            }
            '[' => in_class = true,
            ']' => in_class = false,
            '(' if !in_class => open.push(i),
            ')' if !in_class => {
                open.pop();
            }
            _ => {}
        }
    }
    open.pop()
}

/// Calls `each` for every match until it returns false or time runs out. Returns whether all matches were seen.
pub fn for_each_match<'t>(re: &Regex, text: &'t str, mut each: impl FnMut(Captures<'t, str>) -> bool) -> Result<bool> {
    let start = Instant::now();
    for (n, found) in re.captures_iter(text).enumerate() {
        let caps = found.map_err(|_| too_slow())?;
        if !each(caps) {
            return Ok(false);
        }
        if n % 64 == 0 && start.elapsed() > MAX_TIME {
            return Err(too_slow());
        }
    }
    Ok(true)
}

pub fn too_slow() -> Error {
    Error::new(ErrorCode::Timeout, "the pattern takes too long on this text")
}

/// Replacement text with `$1`, `$name`, `${name}`, `$<name>`, `$&` and `$$`.
/// References to groups that do not exist stay as written, as in JavaScript.
pub fn expand(template: &str, caps: &Captures<str>, re: &Regex, out: &mut String) {
    let mut rest = template;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        match reference(rest, re) {
            Some((Ref::Dollar, len)) => {
                out.push('$');
                rest = &rest[len..];
            }
            Some((Ref::Group(n), len)) => {
                out.push_str(caps.get(n).map_or("", |m| m.as_str()));
                rest = &rest[len..];
            }
            None => out.push('$'),
        }
    }
    out.push_str(rest);
}

enum Ref {
    Dollar,
    Group(usize),
}

fn reference(rest: &str, re: &Regex) -> Option<(Ref, usize)> {
    let by_name = |name: &str| match name.parse::<usize>() {
        Ok(n) => (n < re.captures_len()).then_some(n),
        Err(_) => re.capture_names().position(|g| g == Some(name)),
    };
    let first = rest.chars().next()?;
    let closing = match first {
        '$' => return Some((Ref::Dollar, 1)),
        '&' => return Some((Ref::Group(0), 1)),
        '{' => '}',
        '<' => '>',
        '0'..='9' => {
            // `$12` is group 12 if there is one, else group 1 followed by a 2.
            let two = rest.get(..2).filter(|d| d.bytes().all(|b| b.is_ascii_digit())).and_then(by_name);
            return match two {
                Some(n) => Some((Ref::Group(n), 2)),
                None => Some((Ref::Group(by_name(&rest[..1])?), 1)),
            };
        }
        c if c.is_alphabetic() || c == '_' => {
            let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            return Some((Ref::Group(by_name(&rest[..end])?), end));
        }
        _ => return None,
    };
    let end = rest.find(closing)?;
    Some((Ref::Group(by_name(&rest[1..end])?), end + 1))
}

/// Replaces every match (or just the first), returning the new text and the number of replacements.
pub fn replace(re: &Regex, text: &str, template: &str, all: bool) -> Result<(String, usize)> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    let mut oversized = false;
    for_each_match(re, text, |caps| {
        if let Some(m) = caps.get(0) {
            out.push_str(&text[last..m.start()]);
            expand(template, &caps, re, &mut out);
            last = m.end();
            count += 1;
        }
        oversized = out.len() > crate::util::MAX_OUTPUT;
        all && !oversized
    })?;
    if oversized {
        return Err(crate::util::too_large("the result"));
    }
    out.push_str(&text[last..]);
    Ok((out, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(pattern: &str, text: &str, template: &str) -> String {
        replace(&compile(pattern, Flags::default()).unwrap(), text, template, true).unwrap().0
    }

    #[test]
    fn replacement_references() {
        assert_eq!(sub(r"(\w+) (\w+)", "ana maria", "$2 $1 $$1 $&"), "maria ana $1 ana maria");
        assert_eq!(sub(r"(?<d>\d+)", "a1b22", "<$d|${d}|$<d>|${1}>"), "a<1|1|1|1>b<22|22|22|22>");
        assert_eq!(sub("(a)", "a", "$12 $2 $x ${no} $"), "a2 $2 $x ${no} $");
        assert_eq!(sub("x*", "aé", "-"), "-a-é-");
    }

    #[test]
    fn errors_have_positions() {
        assert_eq!(compile("ab(c", Flags::default()).unwrap_err().at, Some(2));
        assert!(!compile("[z-a]", Flags::default()).unwrap_err().message.contains('\n'));
        assert!(compile("(a{1000}){1000}", Flags::default()).is_err());
    }

    #[test]
    fn catastrophic_patterns_stop() {
        let re = compile(r"(a+)+(?=b)\1c", Flags::default()).unwrap();
        let start = Instant::now();
        let r = replace(&re, &"a".repeat(5000), "", true);
        assert!(r.is_err() || r.is_ok_and(|(_, n)| n == 0));
        assert!(start.elapsed().as_secs() < 5);
    }
}
