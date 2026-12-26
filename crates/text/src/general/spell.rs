use crate::util::diagnostic;
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_LINES: usize = 10_000;
/// Largest number with a name here, exclusive.
const LIMIT: u128 = 1_000_000_000_000_000_000_000;
const MAX_ORDINAL: u128 = 1999;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("general.spell_number", Category::General).params(vec![
            Param::select("mode", &["plain", "currency", "ordinal", "roman"], "plain"),
            Param::select("locale", &["en", "pt-BR"], "en").when("mode", &["plain", "currency", "ordinal"]),
            Param::select("currency", &["brl", "usd"], "brl").when("mode", &["currency"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let portuguese = p.str("locale") == "pt-BR";
    let mut out = TextOut::default();
    let mut lines = vec![];
    let mut at = 0;
    for line in input.split('\n').take(MAX_LINES) {
        let start = at + line.len() - line.trim_start().len();
        at += line.len() + 1;
        let text = line.trim();
        if text.is_empty() {
            lines.push(String::new());
            continue;
        }
        let spelled = match p.str("mode") {
            "roman" => roman(text),
            mode => Number::read(text, portuguese).and_then(|n| match mode {
                "currency" => currency(&n, portuguese, p.str("currency") == "usd"),
                "ordinal" => ordinal(&n, portuguese),
                _ => Ok(plain(&n, portuguese)),
            }),
        };
        lines.push(spelled.unwrap_or_else(|message| {
            out.diagnostics.push(diagnostic(input, start, message));
            String::new()
        }));
    }
    out.text = lines.join("\n").trim_end().to_owned();
    Ok(out)
}

struct Number {
    negative: bool,
    whole: u128,
    decimals: String,
}

type Spelled = std::result::Result<String, String>;

impl Number {
    /// Reads `1.234,56`, `1,234.56`, `R$ 10`; the locale settles `1.234` and `1,234`.
    fn read(s: &str, portuguese: bool) -> std::result::Result<Self, String> {
        let s = s.replace("R$", "").replace(['$', ' ', '\u{a0}', '\''], "");
        let (negative, s) = s.strip_prefix(['-', '−']).map_or((false, s.as_str()), |r| (true, r));
        let bad = || "This is not a number".to_owned();
        let (comma, dot) = (s.rfind(','), s.rfind('.'));
        let split = match (comma, dot) {
            (Some(c), Some(d)) => Some(c.max(d)),
            (None, None) => None,
            (one, other) => {
                let i = one.or(other).unwrap_or(0);
                let mark = if one.is_some() { ',' } else { '.' };
                let native = mark == if portuguese { ',' } else { '.' };
                let groups = s.matches(mark).count() > 1 || !native && s.len() - i == 4;
                if groups { None } else { Some(i) }
            }
        };
        let (whole, decimals) = split.map_or((s, ""), |i| (&s[..i], &s[i + 1..]));
        let mut groups = whole.split([',', '.']);
        let first = groups.next().unwrap_or("");
        if !groups.all(|g| g.len() == 3) || first.is_empty() && decimals.is_empty() {
            return Err(bad());
        }
        let digits: String = whole.chars().filter(|c| !matches!(c, ',' | '.')).collect();
        if !digits.chars().chain(decimals.chars()).all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        let digits = digits.trim_start_matches('0');
        let whole = if digits.is_empty() { Some(0) } else { digits.parse().ok() };
        match whole.filter(|n| *n < LIMIT) {
            Some(whole) if decimals.len() <= 12 => Ok(Self { negative, whole, decimals: decimals.to_owned() }),
            _ => Err("This number is too long to be put into words".into()),
        }
    }
}

fn plain(n: &Number, portuguese: bool) -> String {
    let words = |v| if portuguese { portuguese_words(v) } else { english_words(v) };
    let mut out = String::new();
    if n.negative && (n.whole > 0 || n.decimals.contains(|c| c != '0')) {
        out.push_str(if portuguese { "menos " } else { "minus " });
    }
    out.push_str(&words(n.whole));
    if n.decimals.is_empty() {
        return out;
    }
    out.push_str(if portuguese { " vírgula" } else { " point" });
    let rest = n.decimals.trim_start_matches('0');
    for _ in 0..n.decimals.len() - rest.len() {
        out.push_str(" zero");
    }
    if portuguese {
        if let Ok(v) = rest.parse() {
            out.push(' ');
            out.push_str(&portuguese_words(v));
        }
    } else {
        for d in rest.bytes() {
            out.push(' ');
            out.push_str(&english_words(u128::from(d - b'0')));
        }
    }
    out
}

fn currency(n: &Number, portuguese: bool, dollars: bool) -> Spelled {
    if n.decimals.len() > 2 && n.decimals[2..].contains(|c| c != '0') {
        return Err("An amount has at most two decimal places".into());
    }
    let cents: u128 = format!("{:0<2.2}", n.decimals).parse().unwrap_or(0);
    let (one, many) = match (portuguese, dollars) {
        (true, true) => ("dólar", "dólares"),
        (false, true) => ("dollar", "dollars"),
        _ => ("real", "reais"),
    };
    let (cent, cents_name) = if dollars && !portuguese { ("cent", "cents") } else { ("centavo", "centavos") };
    let words = |v| if portuguese { portuguese_words(v) } else { english_words(v) };
    let mut parts = vec![];
    if n.whole > 0 || cents == 0 {
        // Um milhão de reais, but um milhão e cem mil reais.
        let of = if portuguese && n.whole >= 1_000_000 && n.whole.is_multiple_of(1_000_000) { "de " } else { "" };
        parts.push(format!("{} {of}{}", words(n.whole), if n.whole == 1 { one } else { many }));
    }
    if cents > 0 {
        parts.push(format!("{} {}", words(cents), if cents == 1 { cent } else { cents_name }));
    }
    let text = parts.join(if portuguese { " e " } else { " and " });
    let sign = if n.negative && (n.whole > 0 || cents > 0) { if portuguese { "menos " } else { "minus " } } else { "" };
    Ok(format!("{sign}{text}"))
}

/// Groups of three digits, highest first, with their position (0 = units).
fn groups(n: u128) -> Vec<(usize, u32)> {
    let mut out = vec![];
    let mut rest = n;
    let mut i = 0;
    while rest > 0 {
        if !rest.is_multiple_of(1000) {
            out.push((i, (rest % 1000) as u32));
        }
        rest /= 1000;
        i += 1;
    }
    out.reverse();
    out
}

fn portuguese_words(n: u128) -> String {
    const SMALL: [&str; 20] = [
        "",
        "um",
        "dois",
        "três",
        "quatro",
        "cinco",
        "seis",
        "sete",
        "oito",
        "nove",
        "dez",
        "onze",
        "doze",
        "treze",
        "quatorze",
        "quinze",
        "dezesseis",
        "dezessete",
        "dezoito",
        "dezenove",
    ];
    const TENS: [&str; 10] = ["", "", "vinte", "trinta", "quarenta", "cinquenta", "sessenta", "setenta", "oitenta", "noventa"];
    const HUNDREDS: [&str; 10] = [
        "",
        "cento",
        "duzentos",
        "trezentos",
        "quatrocentos",
        "quinhentos",
        "seiscentos",
        "setecentos",
        "oitocentos",
        "novecentos",
    ];
    const SCALES: [(&str, &str); 7] = [
        ("", ""),
        ("mil", "mil"),
        ("milhão", "milhões"),
        ("bilhão", "bilhões"),
        ("trilhão", "trilhões"),
        ("quatrilhão", "quatrilhões"),
        ("quintilhão", "quintilhões"),
    ];
    if n == 0 {
        return "zero".into();
    }
    let below_thousand = |v: u32| {
        if v == 100 {
            return "cem".to_owned();
        }
        let (h, rest) = (v / 100, v % 100);
        let (tens, unit) = if rest < 20 { (0, rest) } else { (rest / 10, rest % 10) };
        [HUNDREDS[h as usize], TENS[tens as usize], SMALL[unit as usize]]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" e ")
    };
    let all = groups(n);
    let mut out = String::new();
    for (k, (scale, v)) in all.iter().enumerate() {
        if k > 0 {
            // "e" goes before a last group that is a round hundred or has no hundreds.
            let last = k + 1 == all.len();
            out.push_str(if last && (*v < 100 || v % 100 == 0) { " e " } else { " " });
        }
        let (one, many) = SCALES[*scale];
        match (scale, v) {
            (0, _) => out.push_str(&below_thousand(*v)),
            (1, 1) => out.push_str("mil"),
            _ => out.push_str(&format!("{} {}", below_thousand(*v), if *v == 1 { one } else { many })),
        }
    }
    out
}

fn english_words(n: u128) -> String {
    const SMALL: [&str; 20] = [
        "",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    const SCALES: [&str; 7] = ["", " thousand", " million", " billion", " trillion", " quadrillion", " quintillion"];
    if n == 0 {
        return "zero".into();
    }
    let below_thousand = |v: u32| {
        let (h, rest) = (v / 100, v % 100);
        let mut parts = vec![];
        if h > 0 {
            parts.push(format!("{} hundred", SMALL[h as usize]));
        }
        if rest >= 20 {
            let unit = SMALL[rest as usize % 10];
            parts.push(format!("{}{}{unit}", TENS[rest as usize / 10], if unit.is_empty() { "" } else { "-" }));
        } else if rest > 0 {
            parts.push(SMALL[rest as usize].into());
        }
        parts.join(" ")
    };
    groups(n).iter().map(|(scale, v)| below_thousand(*v) + SCALES[*scale]).collect::<Vec<_>>().join(" ")
}

fn ordinal(n: &Number, portuguese: bool) -> Spelled {
    if n.negative || !n.decimals.is_empty() || !(1..=MAX_ORDINAL).contains(&n.whole) {
        return Err(format!("Ordinals go from 1 to {MAX_ORDINAL}"));
    }
    if portuguese {
        const UNITS: [&str; 10] =
            ["", "primeiro", "segundo", "terceiro", "quarto", "quinto", "sexto", "sétimo", "oitavo", "nono"];
        const TENS: [&str; 10] = [
            "",
            "décimo",
            "vigésimo",
            "trigésimo",
            "quadragésimo",
            "quinquagésimo",
            "sexagésimo",
            "septuagésimo",
            "octogésimo",
            "nonagésimo",
        ];
        const HUNDREDS: [&str; 10] = [
            "",
            "centésimo",
            "ducentésimo",
            "trecentésimo",
            "quadringentésimo",
            "quingentésimo",
            "sexcentésimo",
            "septingentésimo",
            "octingentésimo",
            "noningentésimo",
        ];
        let n = n.whole as usize;
        let parts = [if n >= 1000 { "milésimo" } else { "" }, HUNDREDS[n / 100 % 10], TENS[n / 10 % 10], UNITS[n % 10]];
        return Ok(parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "));
    }
    let words = english_words(n.whole);
    let cut = words.rfind([' ', '-']).map_or(0, |i| i + 1);
    let last = &words[cut..];
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l => l.strip_suffix('y').map_or_else(|| format!("{l}th"), |stem| format!("{stem}ieth")),
    };
    Ok(format!("{}{last}", &words[..cut]))
}

const ROMAN: [(u32, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

fn to_roman(mut n: u32) -> String {
    let mut out = String::new();
    for (value, letters) in ROMAN {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

/// Both ways: digits become letters and letters become digits.
fn roman(s: &str) -> Spelled {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return match s.parse() {
            Ok(n @ 1..=3999) => Ok(to_roman(n)),
            _ => Err("Roman numerals go from 1 to 3999".into()),
        };
    }
    let upper = s.to_uppercase();
    let mut rest = upper.as_str();
    let mut n = 0;
    for (value, letters) in ROMAN {
        while n < 4000
            && let Some(r) = rest.strip_prefix(letters)
        {
            n += value;
            rest = r;
        }
    }
    if rest.is_empty() && to_roman(n.min(4000)) == upper { Ok(n.to_string()) } else { Err("This is not a Roman numeral".into()) }
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    fn say(s: &str, mode: &str, locale: &str) -> String {
        let out = run("general.spell_number", s, json!({"mode": mode, "locale": locale}));
        assert!(out.diagnostics.is_empty(), "{s}: {:?}", out.diagnostics);
        out.text
    }

    #[test]
    fn portuguese() {
        for (s, want) in [
            ("0", "zero"),
            ("16", "dezesseis"),
            ("100", "cem"),
            ("101", "cento e um"),
            ("1.234", "mil duzentos e trinta e quatro"),
            ("1100", "mil e cem"),
            ("2023", "dois mil e vinte e três"),
            ("1.000.000", "um milhão"),
            ("2.345.678", "dois milhões trezentos e quarenta e cinco mil seiscentos e setenta e oito"),
            ("1.000.001", "um milhão e um"),
            ("-3,05", "menos três vírgula zero cinco"),
            ("12,34", "doze vírgula trinta e quatro"),
            (
                "999999999999999999999",
                "novecentos e noventa e nove quintilhões novecentos e noventa e nove quatrilhões novecentos e noventa e nove trilhões novecentos e noventa e nove bilhões novecentos e noventa e nove milhões novecentos e noventa e nove mil novecentos e noventa e nove",
            ),
        ] {
            assert_eq!(say(s, "plain", "pt-BR"), want, "{s}");
        }
        for (s, want) in [
            ("1.234,56", "mil duzentos e trinta e quatro reais e cinquenta e seis centavos"),
            ("R$ 1,00", "um real"),
            ("0,01", "um centavo"),
            ("2000000", "dois milhões de reais"),
            ("1100000", "um milhão e cem mil reais"),
            ("0", "zero reais"),
        ] {
            assert_eq!(say(s, "currency", "pt-BR"), want, "{s}");
        }
        assert_eq!(
            say("1\n22\n345\n1000", "ordinal", "pt-BR"),
            "primeiro\nvigésimo segundo\ntrecentésimo quadragésimo quinto\nmilésimo"
        );
    }

    #[test]
    fn english() {
        for (s, want) in [
            ("1,234", "one thousand two hundred thirty-four"),
            ("1000000", "one million"),
            ("-0.05", "minus zero point zero five"),
            ("90", "ninety"),
        ] {
            assert_eq!(say(s, "plain", "en"), want, "{s}");
        }
        let out = run("general.spell_number", "$1,001.50", json!({"mode": "currency", "currency": "usd"}));
        assert_eq!(out.text, "one thousand one dollars and fifty cents");
        assert_eq!(say("1\n12\n20\n101\n1000", "ordinal", "en"), "first\ntwelfth\ntwentieth\none hundred first\none thousandth");
    }

    #[test]
    fn roman_both_ways() {
        assert_eq!(say("1994\nMMXXVI\nxiv\n3999", "roman", "en"), "MCMXCIV\n2026\n14\nMMMCMXCIX");
    }

    #[test]
    fn mistakes() {
        for (s, mode) in [
            ("abc", "plain"),
            ("1.2.3", "plain"),
            ("", "plain"),
            ("1000000000000000000000", "plain"),
            ("IIII", "roman"),
            ("4000", "roman"),
            ("MMMMMMMMMMMMMMMMMMM", "roman"),
            ("0", "ordinal"),
            ("1.5", "ordinal"),
            ("1.999", "currency"),
            ("é", "roman"),
            ("-", "plain"),
            (",", "plain"),
        ] {
            let out = run("general.spell_number", s, json!({"mode": mode}));
            assert_eq!(out.diagnostics.len(), usize::from(!s.is_empty()), "{s}");
        }
    }
}
