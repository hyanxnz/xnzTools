//! Converts text files between encodings and line endings, without ever losing a character silently.

use crate::fsx;
use crate::legacy;
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use std::io::Read;
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Category, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

const LIMIT: u64 = 512 << 20;

const FROM: &[&str] = &[
    "auto",
    "utf-8",
    "utf-16le",
    "utf-16be",
    "windows-1252",
    "cp850",
    "iso-8859-15",
    "windows-1250",
    "windows-1251",
    "koi8-r",
    "ibm866",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "shift_jis",
    "euc-jp",
    "gbk",
    "big5",
    "euc-kr",
];

pub fn register(r: &mut Registry) {
    let params = vec![
        Param::select("to", &["utf-8", "utf-8-bom", "utf-16le", "windows-1252"], "utf-8"),
        Param::select("newline", &["keep", "lf", "crlf"], "keep"),
        Param::select("from", FROM, "auto").advanced(),
    ];
    r.each(
        ToolSpec::each("files.encoding", Category::Files, &[FileKind::Text], Produces::Same).suffix("-converted").params(params),
        run,
    );
}

fn run(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let size = fsx::lstat(input)?.len();
    if size > LIMIT {
        return Err(Error::new(ErrorCode::TooLarge, format!("text files up to {} MB", LIMIT >> 20)));
    }
    let _room = ctx.reserve(size * 5);
    let bytes = std::fs::read(fsx::exact(input))?;
    ctx.check()?;
    let (text, found) = decode(&bytes, p.str("from"))?;
    let text = newlines(text, p.str("newline"));
    let result = encode(&text, p.str("to"))?;
    ctx.check()?;
    let ext = ext_of(input);
    let out = if ext.is_empty() { ctx.output_named(ctx.name()) } else { ctx.output(&ext) };
    std::fs::write(&out, result)?;
    Ok(Outcome::file(out).with_note(Note::new("encoding_detected").arg("from", found).arg("to", label(p.str("to")))))
}

fn label(to: &str) -> &'static str {
    match to {
        "utf-8-bom" => "UTF-8 (BOM)",
        "utf-16le" => "UTF-16LE",
        "windows-1252" => "windows-1252",
        _ => "UTF-8",
    }
}

/// Text and the name of the encoding it was in.
pub fn decode(bytes: &[u8], from: &str) -> Result<(String, &'static str)> {
    if from == "cp850" {
        return Ok((legacy::cp850(bytes), "cp850"));
    }
    let (encoding, skip) = match Encoding::for_bom(bytes) {
        // The mark is only evidence; an explicit choice for another encoding wins.
        Some((e, n)) if from == "auto" || Encoding::for_label(from.as_bytes()) == Some(e) => (e, n),
        _ if from == "auto" => (guess(bytes)?, 0),
        _ => (Encoding::for_label(from.as_bytes()).ok_or_else(|| Error::param("from", "unknown encoding"))?, 0),
    };
    let body = &bytes[skip..];
    let text = encoding.decode_without_bom_handling_and_without_replacement(body);
    let text = text.ok_or_else(|| Error::corrupt(format!("not valid {} text", encoding.name())))?;
    Ok((text.into_owned(), encoding.name()))
}

/// Reads a text file in whatever encoding it is in. Files over `max_bytes` give `TooLarge`, binary
/// ones `Unsupported`; the text is never cut.
pub fn read_text(path: &Path, max_bytes: u64) -> Result<String> {
    let file = fsx::open_named(path)?;
    let mut bytes = vec![];
    // Limited while reading as well, since a file can grow after its size was looked up.
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| fsx::at(path, e))?;
    if bytes.len() as u64 > max_bytes {
        return Err(Error::new(ErrorCode::TooLarge, format!("text files up to {max_bytes} bytes")));
    }
    Ok(decode(&bytes, "auto")?.0)
}

fn guess(bytes: &[u8]) -> Result<&'static Encoding> {
    if let Some(e) = utf16_without_mark(bytes) {
        return Ok(e);
    }
    if bytes.contains(&0) {
        return Err(Error::unsupported("this is a binary file, not text"));
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Ok(UTF_8);
    }
    let mut d = EncodingDetector::new(Iso2022JpDetection::Deny);
    d.feed(bytes, true);
    Ok(d.guess(None, Utf8Detection::Deny))
}

/// Mostly western text in UTF-16 has a zero in every other byte.
fn utf16_without_mark(bytes: &[u8]) -> Option<&'static Encoding> {
    let sample = &bytes[..bytes.len().min(4096)];
    if sample.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let zeros = |odd: usize| sample.iter().skip(odd).step_by(2).filter(|b| **b == 0).count() * 10 / (sample.len() / 2);
    match (zeros(0), zeros(1)) {
        (0, 7..) => Some(UTF_16LE),
        (7.., 0) => Some(UTF_16BE),
        _ => None,
    }
}

fn newlines(text: String, mode: &str) -> String {
    let eol = match mode {
        "lf" => "\n",
        "crlf" => "\r\n",
        _ => return text,
    };
    let mut out = String::with_capacity(text.len() + text.len() / 32);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push_str(eol);
            }
            '\n' => out.push_str(eol),
            _ => out.push(c),
        }
    }
    out
}

pub fn encode(text: &str, to: &str) -> Result<Vec<u8>> {
    match to {
        "utf-8-bom" => Ok([b"\xef\xbb\xbf", text.as_bytes()].concat()),
        "utf-16le" => Ok([0xfeff].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()),
        "windows-1252" => {
            let (bytes, _, lossy) = WINDOWS_1252.encode(text);
            if lossy { Err(Error::param("to", unmappable(text))) } else { Ok(bytes.into_owned()) }
        }
        _ => Ok(text.as_bytes().to_vec()),
    }
}

/// Points at the first character the target cannot hold.
fn unmappable(text: &str) -> String {
    for (n, line) in text.split('\n').enumerate() {
        for (col, c) in line.chars().enumerate() {
            if WINDOWS_1252.encode(c.encode_utf8(&mut [0; 4])).2 {
                return format!("windows-1252 has no `{c}` (line {}, column {})", n + 1, col + 1);
            }
        }
    }
    "windows-1252 cannot hold this text".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Ação e reação: coração, pão, maçã, não é difícil.\r\nSegunda linha com informações úteis.\n";

    #[test]
    fn detects_and_decodes() {
        let win = WINDOWS_1252.encode(TEXT).0.into_owned();
        assert_eq!(decode(&win, "auto").unwrap(), (TEXT.into(), "windows-1252"));
        for to in ["utf-8", "utf-8-bom", "utf-16le", "windows-1252"] {
            assert_eq!(decode(&encode(TEXT, to).unwrap(), "auto").unwrap().0, TEXT, "{to}");
        }
        let unmarked = &encode(TEXT, "utf-16le").unwrap()[2..];
        assert_eq!(decode(unmarked, "auto").unwrap(), (TEXT.into(), "UTF-16LE"));
        assert_eq!(decode(b"a\x87\xc6o", "cp850").unwrap().0, "ação");
        let jp = "これは日本語のテキストです。文字コードを検出します。";
        let sjis = encoding_rs::SHIFT_JIS.encode(jp).0.into_owned();
        assert_eq!(decode(&sjis, "auto").unwrap(), (jp.into(), "Shift_JIS"));
    }

    #[test]
    fn refuses_instead_of_losing() {
        let e = encode("ok\nabc漢", "windows-1252").unwrap_err();
        assert!(e.detail.contains("line 2, column 4"), "{e}");
        assert_eq!(decode(b"\xff\xff\xff", "utf-8").unwrap_err().code, ErrorCode::Corrupt);
        assert_eq!(decode(b"PK\x03\x04\0\0\0\x08\x01\x02\x00", "auto").unwrap_err().code, ErrorCode::Unsupported);
        assert_eq!(decode(b"", "auto").unwrap().0, "");
    }

    #[test]
    fn converts_line_endings() {
        assert_eq!(newlines("a\r\nb\nc\rd".into(), "lf"), "a\nb\nc\nd");
        assert_eq!(newlines("a\r\nb\nc\rd".into(), "crlf"), "a\r\nb\r\nc\r\nd");
        assert_eq!(newlines("a\r\nb\n".into(), "keep"), "a\r\nb\n");
    }
}
