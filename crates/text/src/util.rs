use xnz_core::{Diagnostic, Error, ErrorCode, Result, TextOut};

/// Upper bound for anything a tool puts on screen.
pub const MAX_OUTPUT: usize = 64 << 20;

/// 1-based line and column (in characters) of a byte offset.
pub fn line_col(text: &str, byte: usize) -> (usize, usize) {
    let mut at = byte.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let before = &text[..at];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (before.matches('\n').count() + 1, before[start..].chars().count() + 1)
}

pub fn diagnostic(text: &str, byte: usize, message: impl Into<String>) -> Diagnostic {
    let (line, column) = line_col(text, byte);
    Diagnostic { line, column, message: message.into() }
}

pub fn invalid_at(text: &str, byte: usize, message: impl Into<String>) -> TextOut {
    TextOut { diagnostics: vec![diagnostic(text, byte, message)], ..Default::default() }
}

/// Facts are shown untranslated, so yes and no are symbols.
pub fn mark(yes: bool) -> &'static str {
    if yes { "✓" } else { "✗" }
}

pub fn too_large(what: &str) -> Error {
    Error::new(ErrorCode::TooLarge, format!("{what} is too large"))
}

pub fn check_output(len: usize) -> Result<()> {
    if len > MAX_OUTPUT { Err(too_large("the result")) } else { Ok(()) }
}

/// Turns the `\n`, `\t`, `\\` and `\u{..}` people type into the characters they mean; other backslashes stay.
pub fn unescape_typed(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.peek() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            _ => {
                out.push('\\');
                continue;
            }
        }
        it.next();
    }
    out
}

/// Maps byte offsets to UTF-16 offsets. Offsets must be asked for in increasing order.
pub struct Utf16Cursor<'a> {
    text: &'a str,
    byte: usize,
    units: usize,
}

impl<'a> Utf16Cursor<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, byte: 0, units: 0 }
    }
    pub fn at(&mut self, byte: usize) -> usize {
        if byte < self.byte {
            (self.byte, self.units) = (0, 0);
        }
        self.units += self.text.get(self.byte..byte).unwrap_or_default().chars().map(char::len_utf16).sum::<usize>();
        self.byte = byte;
        self.units
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_one_based_and_count_characters() {
        assert_eq!(line_col("ação\nxy", 0), (1, 1));
        assert_eq!(line_col("ação\nxy", "ação\nx".len()), (2, 2));
        assert_eq!(line_col("ação", 3), (1, 3));
        assert_eq!(line_col("a", 99), (1, 2));
    }

    #[test]
    fn typed_escapes() {
        assert_eq!(unescape_typed(r"a\nb\tc\\n\d\"), "a\nb\tc\\n\\d\\");
    }

    #[test]
    fn utf16_offsets() {
        let mut c = Utf16Cursor::new("a😀é!");
        assert_eq!([c.at(0), c.at(1), c.at(5), c.at(7), c.at(1)], [0, 1, 3, 4, 1]);
    }
}
