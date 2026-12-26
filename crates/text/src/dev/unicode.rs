use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategory as G, UnicodeEmoji, UnicodeGeneralCategory};
use unicode_script::UnicodeScript;
use unicode_segmentation::UnicodeSegmentation;
use xnz_core::{Category, FileKind, Registry, ToolSpec};

const MAX_CHARS: usize = 2000;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("dev.unicode", Category::Dev).accepting(&[FileKind::Text]));
    r.call("text.unicode", |_, args| {
        let a: Args = serde_json::from_value(args)?;
        Ok(serde_json::to_value(inspect(&a.text))?)
    });
}

#[derive(Deserialize)]
struct Args {
    text: String,
}

#[derive(Serialize)]
struct Report {
    chars: Vec<Info>,
    /// Characters in the whole text, also those past the listed ones.
    total: usize,
    /// What a person would count as characters: an emoji with skin tone is one.
    graphemes: usize,
    truncated: bool,
    invisible: usize,
    bidi: usize,
    confusable: usize,
}

#[derive(Serialize)]
struct Info {
    char: char,
    codepoint: String,
    name: String,
    category: &'static str,
    script: &'static str,
    utf8: String,
    utf16: String,
    html: String,
    /// Position in UTF-16 units.
    offset: usize,
    invisible: bool,
    /// Changes the direction of the text around it.
    bidi: bool,
    /// The plain character this one can be mistaken for.
    looks_like: Option<char>,
}

fn inspect(text: &str) -> Report {
    let mut r = Report {
        chars: vec![],
        total: 0,
        graphemes: text.graphemes(true).count(),
        truncated: false,
        invisible: 0,
        bidi: 0,
        confusable: 0,
    };
    let mut offset = 0;
    for c in text.chars() {
        let (invisible, bidi, looks_like) = (is_invisible(c), is_bidi(c), looks_like(c));
        r.total += 1;
        r.invisible += usize::from(invisible);
        r.bidi += usize::from(bidi);
        r.confusable += usize::from(looks_like.is_some());
        if r.chars.len() < MAX_CHARS {
            let hex = |units: &mut dyn Iterator<Item = String>| units.collect::<Vec<_>>().join(" ");
            r.chars.push(Info {
                char: c,
                codepoint: format!("U+{:04X}", c as u32),
                name: name(c),
                category: category(c),
                script: c.script().full_name(),
                utf8: hex(&mut c.encode_utf8(&mut [0; 4]).bytes().map(|b| format!("{b:02X}"))),
                utf16: hex(&mut c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("{u:04X}"))),
                html: html(c),
                offset,
                invisible,
                bidi,
                looks_like,
            });
        }
        offset += c.len_utf16();
    }
    r.truncated = r.total > r.chars.len();
    r
}

fn name(c: char) -> String {
    const C0: [&str; 33] = [
        "NULL",
        "START OF HEADING",
        "START OF TEXT",
        "END OF TEXT",
        "END OF TRANSMISSION",
        "ENQUIRY",
        "ACKNOWLEDGE",
        "BELL",
        "BACKSPACE",
        "CHARACTER TABULATION",
        "LINE FEED",
        "LINE TABULATION",
        "FORM FEED",
        "CARRIAGE RETURN",
        "SHIFT OUT",
        "SHIFT IN",
        "DATA LINK ESCAPE",
        "DEVICE CONTROL ONE",
        "DEVICE CONTROL TWO",
        "DEVICE CONTROL THREE",
        "DEVICE CONTROL FOUR",
        "NEGATIVE ACKNOWLEDGE",
        "SYNCHRONOUS IDLE",
        "END OF TRANSMISSION BLOCK",
        "CANCEL",
        "END OF MEDIUM",
        "SUBSTITUTE",
        "ESCAPE",
        "INFORMATION SEPARATOR FOUR",
        "INFORMATION SEPARATOR THREE",
        "INFORMATION SEPARATOR TWO",
        "INFORMATION SEPARATOR ONE",
        "SPACE",
    ];
    if let Some(n) = C0.get(c as usize) {
        return (*n).into();
    }
    match (unicode_names2::name(c), c.general_category()) {
        (Some(n), _) => n.to_string(),
        (_, G::Control) => "CONTROL".into(),
        (_, G::PrivateUse) => "PRIVATE USE".into(),
        _ => "UNASSIGNED".into(),
    }
}

fn category(c: char) -> &'static str {
    match c.general_category() {
        G::UppercaseLetter => "Lu",
        G::LowercaseLetter => "Ll",
        G::TitlecaseLetter => "Lt",
        G::ModifierLetter => "Lm",
        G::OtherLetter => "Lo",
        G::NonspacingMark => "Mn",
        G::SpacingMark => "Mc",
        G::EnclosingMark => "Me",
        G::DecimalNumber => "Nd",
        G::LetterNumber => "Nl",
        G::OtherNumber => "No",
        G::ConnectorPunctuation => "Pc",
        G::DashPunctuation => "Pd",
        G::OpenPunctuation => "Ps",
        G::ClosePunctuation => "Pe",
        G::InitialPunctuation => "Pi",
        G::FinalPunctuation => "Pf",
        G::OtherPunctuation => "Po",
        G::MathSymbol => "Sm",
        G::CurrencySymbol => "Sc",
        G::ModifierSymbol => "Sk",
        G::OtherSymbol => "So",
        G::SpaceSeparator => "Zs",
        G::LineSeparator => "Zl",
        G::ParagraphSeparator => "Zp",
        G::Control => "Cc",
        G::Format => "Cf",
        G::Surrogate => "Cs",
        G::PrivateUse => "Co",
        G::Unassigned => "Cn",
    }
}

fn html(c: char) -> String {
    match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        '\u{a0}' => "&nbsp;".into(),
        '\u{ad}' => "&shy;".into(),
        c => format!("&#x{:X};", c as u32),
    }
}

/// Takes no visible room, or looks like an ordinary space without being one.
pub fn is_invisible(c: char) -> bool {
    if matches!(c, ' ' | '\n' | '\r' | '\t') {
        return false;
    }
    matches!(c.general_category(), G::Control | G::Format | G::SpaceSeparator | G::LineSeparator | G::ParagraphSeparator)
        || is_joiner_or_selector(c)
        || matches!(c, '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}')
}

fn is_joiner_or_selector(c: char) -> bool {
    matches!(c, '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Invisible characters nobody would miss: everything invisible except spaces and the parts of emoji.
pub fn is_removable(c: char, before: Option<char>) -> bool {
    let holds_emoji = || before.is_some_and(|b| b.is_emoji_char_or_emoji_component() || is_joiner_or_selector(b));
    is_invisible(c)
        && c.general_category() != G::SpaceSeparator
        && !(matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}') && holds_emoji())
}

fn is_bidi(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn looks_like(c: char) -> Option<char> {
    const PAIRS: &[(&str, &str)] = &[
        // Cyrillic
        ("аеорсухіјѕһԁԛԝӏ", "aeopcyxijshdqwl"),
        ("АВЕКМНОРСТХІЈЅУ", "ABEKMHOPCTXIJSY"),
        // Greek
        ("ΑΒΕΖΗΙΚΜΝΟΡΤΥΧ", "ABEZHIKMNOPTYX"),
        ("ονυι", "ovui"),
        // Armenian and Latin letters of other alphabets
        ("օսոհցıɑɡǃ", "ounhgiag!"),
        // Punctuation that breaks code
        ("\u{37e}∕⁄∖։꞉‚", ";//\\::,"),
        ("‐‑‒–—−", "------"),
        ("“”„″‘’′ʼ", "\"\"\"\"''''"),
    ];
    if c.is_ascii() {
        return None;
    }
    for (from, to) in PAIRS {
        if let Some(i) = from.chars().position(|x| x == c) {
            return to.chars().nth(i);
        }
    }
    // Fullwidth forms and mathematical alphabets.
    matches!(c, '\u{ff01}'..='\u{ff5e}' | '\u{1d400}'..='\u{1d7ff}').then(|| c.nfkc().next().filter(char::is_ascii)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::call;
    use serde_json::json;

    #[test]
    fn describes_characters() {
        let r = call("text.unicode", json!({"text": "é😀\n"}));
        assert_eq!(
            r["chars"][0],
            json!({"char": "é", "codepoint": "U+00E9", "name": "LATIN SMALL LETTER E WITH ACUTE", "category": "Ll", "script": "Latin",
                   "utf8": "C3 A9", "utf16": "00E9", "html": "&#xE9;", "offset": 0, "invisible": false, "bidi": false, "looks_like": null})
        );
        assert_eq!((&r["chars"][1]["utf16"], &r["chars"][1]["name"]), (&json!("D83D DE00"), &json!("GRINNING FACE")));
        assert_eq!((&r["chars"][2]["name"], &r["chars"][2]["offset"]), (&json!("LINE FEED"), &json!(3)));
    }

    #[test]
    fn finds_tricks() {
        let r = call("text.unicode", json!({"text": "p\u{430}ypal\u{200b}\u{202e}x\u{a0}ｅ𝐚"}));
        assert_eq!((&r["invisible"], &r["bidi"], &r["confusable"]), (&json!(3), &json!(1), &json!(3)));
        assert_eq!(r["chars"][1]["looks_like"], "a");
        assert_eq!(r["chars"][6]["name"], "ZERO WIDTH SPACE");
    }

    #[test]
    fn lookalike_pairs_line_up() {
        for (c, want) in
            [('у', 'y'), ('ӏ', 'l'), ('У', 'Y'), ('Χ', 'X'), ('ι', 'i'), ('ǃ', '!'), ('‚', ','), ('−', '-'), ('ʼ', '\'')]
        {
            assert_eq!(looks_like(c), Some(want), "{c}");
        }
        assert_eq!((looks_like('é'), looks_like('ж'), looks_like('a')), (None, None, None));
    }

    #[test]
    fn counts_and_limits() {
        let r = call("text.unicode", json!({"text": "👩‍👩‍👧".repeat(1000)}));
        assert_eq!((&r["graphemes"], &r["total"], &r["truncated"]), (&json!(1000), &json!(5000), &json!(true)));
        assert_eq!(r["chars"].as_array().unwrap().len(), 2000);
        call("text.unicode", json!({"text": "\u{0}\u{378}\u{e000}\u{10ffff}\u{85}"}));
        assert_eq!(call("text.unicode", json!({"text": ""}))["total"], 0);
    }

    #[test]
    fn emoji_joiners_are_not_removable() {
        assert!(!is_removable('\u{200d}', Some('👩')) && !is_removable('\u{fe0f}', Some('❤')));
        assert!(is_removable('\u{200d}', Some('a')) && is_removable('\u{200b}', Some('👩')) && !is_removable('\u{a0}', None));
    }
}
