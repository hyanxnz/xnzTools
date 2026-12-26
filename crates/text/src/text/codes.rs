use super::clean::remove_accents;
use crate::util::invalid_at;
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_INPUT: usize = 4 << 20;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.codes", Category::Text).params(vec![
            Param::select("code", &["binary", "hex", "octal", "decimal", "morse", "rot13", "nato"], "binary"),
            Param::select("mode", &["encode", "decode"], "encode")
                .when("code", &["binary", "hex", "octal", "decimal", "morse", "nato"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.len() > MAX_INPUT {
        return Err(crate::util::too_large("the text"));
    }
    let encode = p.str("mode") == "encode";
    let radix = match p.str("code") {
        "rot13" => return Ok(TextOut::new(rot13(input))),
        "morse" => return Ok(if encode { to_words(input, morse, " ", " / ") } else { from_morse(input) }),
        "nato" => return Ok(if encode { to_words(input, nato, " ", " / ") } else { from_nato(input) }),
        "binary" => 2,
        "octal" => 8,
        "decimal" => 10,
        _ => 16,
    };
    Ok(if encode { TextOut::new(to_numbers(input, radix)) } else { from_numbers(input, radix) })
}

fn to_numbers(input: &str, radix: u32) -> String {
    let show = |b: u8| match radix {
        2 => format!("{b:08b}"),
        8 => format!("{b:03o}"),
        10 => b.to_string(),
        _ => format!("{b:02x}"),
    };
    input.bytes().map(show).collect::<Vec<_>>().join(" ")
}

fn from_numbers(input: &str, radix: u32) -> TextOut {
    let (digits, prefix) = match radix {
        2 => (8, "0b"),
        8 => (3, "0o"),
        10 => (3, ""),
        _ => (2, "0x"),
    };
    let mut bytes = vec![];
    let mut at = 0;
    for piece in input.split_inclusive(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
        let start = at;
        at += piece.len();
        let group = piece.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
        let body = group.strip_prefix(prefix).unwrap_or(group);
        let start = start + group.len() - body.len();
        if let Some((i, c)) = body.char_indices().find(|(_, c)| !c.is_digit(radix)) {
            return invalid_at(input, start + i, format!("`{c}` does not belong here"));
        }
        // Without spaces between the bytes, they have a fixed number of digits.
        let glued = body.len() > digits && radix != 10;
        if glued && !body.len().is_multiple_of(digits) {
            return invalid_at(input, start, format!("The number of digits is not a multiple of {digits}"));
        }
        for (n, chunk) in body.as_bytes().chunks(if glued { digits } else { body.len().max(1) }).enumerate() {
            match std::str::from_utf8(chunk).ok().and_then(|s| u8::from_str_radix(s, radix).ok()) {
                Some(b) => bytes.push(b),
                None => return invalid_at(input, start + n * digits, "This is more than a byte (255) can hold"),
            }
        }
    }
    match String::from_utf8(bytes) {
        Ok(s) => TextOut::new(s),
        Err(e) => {
            // Old programs wrote accents as single bytes.
            let latin: String = e.into_bytes().into_iter().map(char::from).collect();
            TextOut {
                diagnostics: vec![crate::util::diagnostic(input, 0, "Not UTF-8 text; read as Latin-1")],
                ..TextOut::new(latin)
            }
        }
    }
}

fn rot13(s: &str) -> String {
    let turn = |c: char, base: u8| char::from((c as u8 - base + 13) % 26 + base);
    s.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            c => c,
        })
        .collect()
}

#[rustfmt::skip]
const MORSE: &[(char, &str)] = &[
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."), ('H', "...."), ('I', ".."),
    ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."), ('O', "---"), ('P', ".--."), ('Q', "--.-"), ('R', ".-."),
    ('S', "..."), ('T', "-"), ('U', "..-"), ('V', "...-"), ('W', ".--"), ('X', "-..-"), ('Y', "-.--"), ('Z', "--.."),
    ('0', "-----"), ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"), ('5', "....."), ('6', "-...."), ('7', "--..."),
    ('8', "---.."), ('9', "----."), ('.', ".-.-.-"), (',', "--..--"), ('?', "..--.."), ('\'', ".----."), ('!', "-.-.--"),
    ('/', "-..-."), ('(', "-.--."), (')', "-.--.-"), ('&', ".-..."), (':', "---..."), (';', "-.-.-."), ('=', "-...-"),
    ('+', ".-.-."), ('-', "-....-"), ('_', "..--.-"), ('"', ".-..-."), ('$', "...-..-"), ('@', ".--.-."),
];

const NATO: [&str; 36] = [
    "Alfa", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "India", "Juliett", "Kilo", "Lima", "Mike",
    "November", "Oscar", "Papa", "Quebec", "Romeo", "Sierra", "Tango", "Uniform", "Victor", "Whiskey", "X-ray", "Yankee", "Zulu",
    "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
];

fn morse(c: char) -> Option<&'static str> {
    MORSE.iter().find(|(m, _)| *m == c).map(|(_, code)| *code)
}

fn nato(c: char) -> Option<&'static str> {
    let i = match c {
        'A'..='Z' => c as usize - 'A' as usize,
        '0'..='9' => c as usize - '0' as usize + 26,
        _ => return None,
    };
    NATO.get(i).copied()
}

fn to_words(input: &str, code: fn(char) -> Option<&'static str>, between: &str, gap: &str) -> TextOut {
    let mut out = TextOut::default();
    let mut lines = vec![];
    let mut skipped = String::new();
    for line in remove_accents(input).to_uppercase().lines() {
        let words: Vec<String> = line
            .split_whitespace()
            .map(|w| {
                let known = w.chars().filter_map(|c| {
                    let found = code(c);
                    if found.is_none() && !skipped.contains(c) && skipped.len() < 200 {
                        skipped.push(c);
                    }
                    found
                });
                known.collect::<Vec<_>>().join(between)
            })
            .filter(|w| !w.is_empty())
            .collect();
        lines.push(words.join(gap));
    }
    out.text = lines.join("\n");
    if skipped.is_empty() { out } else { out.fact("skipped", skipped) }
}

fn from_morse(input: &str) -> TextOut {
    let mut text = String::new();
    let mut at = 0;
    for piece in input.split_inclusive([' ', '/', '|', '\n', '\t', '\r']) {
        let start = at;
        at += piece.len();
        let signal = piece.trim_end_matches([' ', '/', '|', '\n', '\t', '\r']);
        if !signal.is_empty() {
            let plain = signal.replace(['·', '•', '*'], ".").replace(['−', '–', '—', '_'], "-");
            match MORSE.iter().find(|(_, code)| *code == plain) {
                Some((c, _)) => text.push(*c),
                None => return invalid_at(input, start, format!("`{signal}` is not a Morse signal")),
            }
        }
        match piece.chars().next_back() {
            Some('/' | '|') if !text.ends_with(' ') => text.push(' '),
            Some('\n') => text.push('\n'),
            _ => {}
        }
    }
    TextOut::new(text.trim_end())
}

fn from_nato(input: &str) -> TextOut {
    let mut text = String::new();
    let mut at = 0;
    for piece in input.split_inclusive(char::is_whitespace) {
        let start = at;
        at += piece.len();
        let word = piece.trim_end().trim_end_matches([',', '.']);
        let known = NATO.iter().position(|n| n.eq_ignore_ascii_case(word)).or(match word.to_ascii_lowercase().as_str() {
            "alpha" => Some(0),
            "juliet" => Some(9),
            "xray" => Some(23),
            "niner" => Some(35),
            _ => None,
        });
        match known {
            Some(i) => text.push(char::from(if i < 26 { b'A' + i as u8 } else { b'0' + (i - 26) as u8 })),
            None if word == "/" => text.push(' '),
            None if word.is_empty() => {}
            None => return invalid_at(input, start, format!("`{word}` is not a word of the alphabet")),
        }
        if piece.ends_with('\n') {
            text.push('\n');
        }
    }
    TextOut::new(text.trim_end())
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    fn code(s: &str, code: &str, mode: &str) -> xnz_core::TextOut {
        run("text.codes", s, json!({"code": code, "mode": mode}))
    }

    #[test]
    fn numbers_round_trip() {
        for (c, first) in [("binary", "01001111"), ("hex", "4f"), ("octal", "117"), ("decimal", "79")] {
            let e = code("Olá 😀", c, "encode").text;
            assert!(e.starts_with(&format!("{first} ")), "{e}");
            assert_eq!(code(&e, c, "decode").text, "Olá 😀");
        }
        assert_eq!(code("4f6c61", "hex", "decode").text, "Ola");
        assert_eq!(code("0x4f, 0x6c", "hex", "decode").text, "Ol");
        assert_eq!(code("0100111101101100", "binary", "decode").text, "Ol");
        assert_eq!(code("e1", "hex", "decode").text, "á");
    }

    #[test]
    fn spoken_codes() {
        assert_eq!(code("SOS é já", "morse", "encode").text, "... --- ... / . / .--- .-");
        assert_eq!(code("... --- ... / . / .--- .-\n—", "morse", "decode").text, "SOS E JA\nT");
        assert_eq!(code("Ab 1", "nato", "encode").text, "Alfa Bravo / One");
        assert_eq!(code("alpha bravo / one", "nato", "decode").text, "AB 1");
        assert_eq!(fact(&code("a#b", "morse", "encode"), "skipped"), "#");
        assert_eq!(run("text.codes", "Uryyb, é", json!({"code": "rot13"})).text, "Hello, é");
    }

    #[test]
    fn mistakes_have_positions() {
        for (s, c, column) in [
            ("01 2", "binary", 4),
            ("4f 6g", "hex", 5),
            ("300", "decimal", 1),
            ("123", "hex", 1),
            ("... é", "morse", 5),
            ("alfa foo", "nato", 6),
        ] {
            assert_eq!(code(s, c, "decode").diagnostics[0].column, column, "{s}");
        }
    }
}
