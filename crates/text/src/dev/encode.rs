//! Base64 and HTML entities.

use crate::util::{check_output, invalid_at};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD_INDIFFERENT, URL_SAFE, URL_SAFE_NO_PAD};
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const PREVIEW: usize = 512;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.base64", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["encode", "decode"], "encode"),
            Param::bool("url_safe", false).when("mode", &["encode"]),
            Param::bool("padding", true).when("mode", &["encode"]).when_on("url_safe"),
            Param::int("wrap", 0, 1000, 0).when("mode", &["encode"]).advanced(),
        ]),
        base64_tool,
    );
    r.text(
        ToolSpec::text("dev.entities", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["encode", "decode"], "encode"),
            Param::bool("all_non_ascii", false).when("mode", &["encode"]),
        ]),
        entities,
    );
}

fn base64_tool(input: &str, p: &Params) -> Result<TextOut> {
    if input.trim().is_empty() {
        return Ok(TextOut::default());
    }
    if p.str("mode") == "decode" {
        return Ok(decode_base64(input));
    }
    check_output(input.len() / 3 * 4)?;
    let engine = match (p.bool("url_safe"), p.bool("padding")) {
        (false, _) => &STANDARD,
        (true, true) => &URL_SAFE,
        (true, false) => &URL_SAFE_NO_PAD,
    };
    let encoded = engine.encode(input);
    let wrap = p.u32("wrap") as usize;
    let text = if wrap == 0 {
        encoded
    } else {
        // Base64 is ASCII, so any chunk is valid text.
        encoded.as_bytes().chunks(wrap).map(String::from_utf8_lossy).collect::<Vec<_>>().join("\n")
    };
    let len = text.len();
    Ok(TextOut::new(text).fact("size_change", format!("{} → {len} B", input.len())))
}

/// Accepts both alphabets, any line breaks, missing padding and `data:` URLs.
fn decode_base64(input: &str) -> TextOut {
    let mut start = input.len() - input.trim_start().len();
    let mut media = None;
    if input[start..].starts_with("data:")
        && let Some(comma) = input[start..].find(',')
    {
        media = input[start + 5..start + comma].split(';').next().filter(|m| !m.is_empty());
        start += comma + 1;
    }
    let mut symbols = Vec::with_capacity(input.len() - start);
    let mut end = None;
    for (i, c) in input[start..].char_indices() {
        let at = start + i;
        match c {
            c if c.is_whitespace() => {}
            '=' => end = end.or(Some(at)),
            _ if end.is_some() => return invalid_at(input, at, "There is content after the final `=`"),
            '-' => symbols.push(b'+'),
            '_' => symbols.push(b'/'),
            c if c.is_ascii_alphanumeric() || matches!(c, '+' | '/') => symbols.push(c as u8),
            c => return invalid_at(input, at, format!("`{c}` is not a Base64 character")),
        }
    }
    let bytes = match STANDARD_NO_PAD_INDIFFERENT.decode(&symbols) {
        Ok(b) => b,
        // A leftover symbol cannot encode a whole byte.
        Err(_) if symbols.len() % 4 == 1 => {
            return invalid_at(input, end.unwrap_or(input.trim_end().len()), "The Base64 text is cut short");
        }
        Err(_) => return invalid_at(input, end.unwrap_or(input.trim_end().len()), "The last characters are not valid Base64"),
    };
    let size = bytes.len();
    let out = match String::from_utf8(bytes) {
        Ok(s) if !looks_binary(&s) => TextOut::new(s),
        Ok(s) => binary(s.as_bytes()),
        Err(e) => binary(e.as_bytes()),
    };
    let out = out.fact("decoded_size", format!("{size} B"));
    match media {
        Some(m) => out.fact("media_type", m),
        None => out,
    }
}

fn looks_binary(s: &str) -> bool {
    s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}' | '\u{1b}'))
}

fn binary(b: &[u8]) -> TextOut {
    let mut text = hex_dump(&b[..b.len().min(PREVIEW)]);
    if b.len() > PREVIEW {
        text.push_str("…\n");
    }
    TextOut::new(text).fact("signature", signature(b))
}

pub fn hex_dump(b: &[u8]) -> String {
    let mut out = String::new();
    for (i, row) in b.chunks(16).enumerate() {
        let hex: Vec<String> = row.iter().map(|x| format!("{x:02x}")).collect();
        let ascii: String = row.iter().map(|x| if x.is_ascii_graphic() || *x == b' ' { *x as char } else { '.' }).collect();
        out.push_str(&format!("{:08x}  {:<47}  {ascii}\n", i * 16, hex.join(" ")));
    }
    out
}

fn signature(b: &[u8]) -> &'static str {
    const KNOWN: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n", "PNG"),
        (b"\xff\xd8\xff", "JPEG"),
        (b"GIF8", "GIF"),
        (b"RIFF", "RIFF (WebP, WAV, AVI)"),
        (b"%PDF", "PDF"),
        (b"PK\x03\x04", "ZIP (DOCX, XLSX, JAR)"),
        (b"\x1f\x8b", "GZIP"),
        (b"7z\xbc\xaf", "7Z"),
        (b"OggS", "OGG"),
        (b"ID3", "MP3"),
        (b"wOFF", "WOFF"),
        (b"wOF2", "WOFF2"),
        (b"\0asm", "WebAssembly"),
        (b"MZ", "EXE"),
        (b"\x7fELF", "ELF"),
        (b"SQLite format 3", "SQLite"),
        (b"\x30\x82", "DER"),
    ];
    KNOWN.iter().find(|(magic, _)| b.starts_with(magic)).map_or("?", |(_, name)| name)
}

fn entities(input: &str, p: &Params) -> Result<TextOut> {
    if p.str("mode") == "decode" {
        return Ok(TextOut::new(html_escape::decode_html_entities(input)));
    }
    let all = p.bool("all_non_ascii");
    let mut out = String::with_capacity(input.len() + 16);
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c if all && !c.is_ascii() => out.push_str(&format!("&#{};", c as u32)),
            c => out.push(c),
        }
    }
    check_output(out.len())?;
    Ok(TextOut::new(out).lang("html"))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    fn decode(s: &str) -> xnz_core::TextOut {
        run("dev.base64", s, json!({"mode": "decode"}))
    }

    #[test]
    fn base64_encodes() {
        assert_eq!(run("dev.base64", "Olá, 😀?>", json!({})).text, "T2zDoSwg8J+YgD8+");
        assert_eq!(run("dev.base64", "Olá, 😀?>", json!({"url_safe": true})).text, "T2zDoSwg8J-YgD8-");
        assert_eq!(run("dev.base64", "a", json!({"url_safe": true, "padding": false})).text, "YQ");
        assert_eq!(run("dev.base64", "abcdef", json!({"wrap": 3})).text, "YWJ\njZG\nVm");
    }

    #[test]
    fn base64_decodes_every_common_spelling() {
        for s in ["T2zDoSwg8J+YgD8+", "T2zDoSwg\r\n 8J-YgD8-\n", "data:text/plain;base64,T2zDoSwg8J+YgD8+"] {
            assert_eq!(decode(s).text, "Olá, 😀?>", "{s}");
        }
        assert_eq!(decode("YQ").text, "a");
        assert_eq!(decode("YQ==\n").text, "a");
    }

    #[test]
    fn binary_is_shown_as_hex() {
        let out = decode("iVBORw0KGgoAAAANSUhEUg==");
        assert!(
            out.text.starts_with("00000000  89 50 4e 47 0d 0a 1a 0a 00 00 00 0d 49 48 44 52  .PNG........IHDR\n"),
            "{}",
            out.text
        );
        assert_eq!((fact(&out, "signature"), fact(&out, "decoded_size")), ("PNG", "16 B"));
    }

    #[test]
    fn bad_base64_is_located() {
        for (s, column) in [("YWJj*A", 5), ("YWJjZ", 6), ("YQ==YQ", 5), ("ação", 2)] {
            let out = decode(s);
            assert_eq!((out.text.as_str(), out.diagnostics[0].column), ("", column), "{s}");
        }
    }

    #[test]
    fn entities_both_ways() {
        let src = "<a href=\"x\">é & 'b'</a>";
        let enc = run("dev.entities", src, json!({"all_non_ascii": true})).text;
        assert_eq!(enc, "&lt;a href=&quot;x&quot;&gt;&#233; &amp; &#39;b&#39;&lt;/a&gt;");
        assert_eq!(run("dev.entities", &enc, json!({"mode": "decode"})).text, src);
        let named = run("dev.entities", "&atilde;&nbsp;&hellip;&#x1F600;&bogus; & x", json!({"mode": "decode"}));
        assert_eq!(named.text, "ã\u{a0}…😀&bogus; & x");
    }
}
