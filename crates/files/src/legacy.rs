//! Text from before Unicode, mostly file names inside old zip files.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{BIG5, EUC_JP, EUC_KR, GBK, SHIFT_JIS, WINDOWS_1252};

/// Bytes 0x80 to 0xFF in code page 850, the DOS one for Western Europe and Brazil.
const CP850: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ',
    'Ö', 'Ü', 'ø', '£', 'Ø', '×', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '®', '¬', '½', '¼', '¡', '«', '»', '░', '▒',
    '▓', '│', '┤', 'Á', 'Â', 'À', '©', '╣', '║', '╗', '╝', '¢', '¥', '┐', '└', '┴', '┬', '├', '─', '┼', 'ã', 'Ã', '╚', '╔', '╩',
    '╦', '╠', '═', '╬', '¤', 'ð', 'Ð', 'Ê', 'Ë', 'È', 'ı', 'Í', 'Î', 'Ï', '┘', '┌', '█', '▄', '¦', 'Ì', '▀', 'Ó', 'ß', 'Ô', 'Ò',
    'õ', 'Õ', 'µ', 'þ', 'Þ', 'Ú', 'Û', 'Ù', 'ý', 'Ý', '¯', '´', '\u{ad}', '±', '‗', '¾', '¶', '§', '÷', '¸', '°', '¨', '·', '¹',
    '³', '²', '■', '\u{a0}',
];

pub fn cp850(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if b < 0x80 { b as char } else { CP850[usize::from(b) - 0x80] }).collect()
}

/// `text` in code page 850, or `None` if it does not fit.
pub fn to_cp850(text: &str) -> Option<Vec<u8>> {
    let byte = |c: char| match c {
        '\0'..='\x7f' => Some(c as u8),
        _ => CP850.iter().position(|x| *x == c).map(|i| i as u8 + 0x80),
    };
    text.chars().map(byte).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NameEncoding {
    Cp850,
    Other(&'static encoding_rs::Encoding),
}

impl NameEncoding {
    /// Picks one encoding for all the names of an archive that are not UTF-8.
    pub fn detect(names: &[&[u8]]) -> Self {
        let high = names.iter().flat_map(|n| n.iter()).filter(|b| **b >= 0x80).count();
        let letters = names.iter().flat_map(|n| n.iter()).filter(|b| b.is_ascii_alphabetic()).count();
        // Accents are sprinkled over western names, while East Asian ones are nearly all high bytes.
        // Short western names look like valid Chinese to a detector, so it is only asked then.
        if high > letters {
            let mut d = EncodingDetector::new(Iso2022JpDetection::Deny);
            for n in names {
                d.feed(n, false);
                d.feed(b"\n", false);
            }
            d.feed(b"", true);
            let e = d.guess(None, Utf8Detection::Deny);
            let clean = |n: &&[u8]| e.decode_without_bom_handling_and_without_replacement(n).is_some();
            if [SHIFT_JIS, GBK, BIG5, EUC_KR, EUC_JP].contains(&e) && names.iter().all(clean) {
                return Self::Other(e);
            }
        }
        let total = |decode: &dyn Fn(&[u8]) -> String| names.iter().map(|n| score(&decode(n))).sum::<i64>();
        let windows = total(&|n| WINDOWS_1252.decode_without_bom_handling(n).0.into_owned());
        if windows > total(&cp850) { Self::Other(WINDOWS_1252) } else { Self::Cp850 }
    }

    pub fn decode(self, name: &[u8]) -> String {
        match (std::str::from_utf8(name), self) {
            (Ok(s), _) => s.into(),
            (_, Self::Cp850) => cp850(name),
            (_, Self::Other(e)) => e.decode_without_bom_handling(name).0.into_owned(),
        }
    }
}

/// How much a decoded name looks like something a person typed: accented letters whose case fits
/// the letters around them.
fn score(s: &str) -> i64 {
    let chars: Vec<char> = s.chars().collect();
    let mut total = 0;
    for (i, c) in chars.iter().enumerate().filter(|(_, c)| !c.is_ascii()) {
        let near = |d: Option<&char>| d.is_some_and(|d| d.is_alphabetic() && d.is_lowercase());
        let lower_context = near(i.checked_sub(1).and_then(|i| chars.get(i))) || near(chars.get(i + 1));
        total += match c {
            'ª' | 'º' | '°' => 1,
            _ if !"áàâãäåæçéèêëíìîïñóòôõöøœúùûüýÿß".contains(c.to_lowercase().next().unwrap_or(*c)) => {
                -3
            }
            _ if c.is_uppercase() && lower_context && i > 0 => -1,
            _ => 2,
        };
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_page_round_trips() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(to_cp850(&cp850(&all)).unwrap(), all);
        assert_eq!(to_cp850("漢"), None);
    }

    #[test]
    fn picks_the_encoding_of_old_archives() {
        let names = ["Relatório de março.txt", "AÇÃO/Informações.doc", "não.txt", "São João/pão.jpg", "ÓTIMO.TXT"];
        for set in [&names[..], &names[..1], &names[1..2], &names[2..3], &names[3..4]] {
            let dos: Vec<Vec<u8>> = set.iter().map(|n| to_cp850(n).unwrap()).collect();
            let win: Vec<Vec<u8>> = set.iter().map(|n| WINDOWS_1252.encode(n).0.into_owned()).collect();
            for raw in [dos, win] {
                let refs: Vec<&[u8]> = raw.iter().map(Vec::as_slice).collect();
                let e = NameEncoding::detect(&refs);
                let got: Vec<String> = refs.iter().map(|r| e.decode(r)).collect();
                assert_eq!(got, set, "{e:?}");
            }
        }
        let jp = ["写真/東京タワー.jpg", "資料/会議の記録.txt"];
        let raw: Vec<Vec<u8>> = jp.iter().map(|n| SHIFT_JIS.encode(n).0.into_owned()).collect();
        let refs: Vec<&[u8]> = raw.iter().map(Vec::as_slice).collect();
        let e = NameEncoding::detect(&refs);
        assert_eq!(refs.iter().map(|r| e.decode(r)).collect::<Vec<_>>(), jp);
        assert_eq!(e.decode("já é utf-8 ✓".as_bytes()), "já é utf-8 ✓");
    }
}
