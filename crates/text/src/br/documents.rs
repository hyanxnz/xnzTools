//! Check digits of Brazilian registration numbers.

use crate::random::{pick, secure};
use rand::{Rng, RngExt};
use std::fmt::Write;
use xnz_core::{Category, Diagnostic, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_LINES: usize = 100_000;
const MAX_PROBLEMS: usize = 100;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("br.documents", Category::General).params(vec![
            Param::select("mode", &["generate", "validate", "format"], "generate"),
            Param::select("kind", &["cpf", "cnpj", "cnpj_alphanumeric", "pis", "cnh", "titulo", "renavam", "cep"], "cpf"),
            Param::int("count", 1, 10_000, 5).when("mode", &["generate"]),
            Param::bool("punctuation", true),
        ]),
        run,
    );
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Cpf,
    Cnpj,
    CnpjAlphanumeric,
    Pis,
    Cnh,
    Titulo,
    Renavam,
    Cep,
}

impl Kind {
    fn from_key(s: &str) -> Self {
        match s {
            "cnpj" => Self::Cnpj,
            "cnpj_alphanumeric" => Self::CnpjAlphanumeric,
            "pis" => Self::Pis,
            "cnh" => Self::Cnh,
            "titulo" => Self::Titulo,
            "renavam" => Self::Renavam,
            "cep" => Self::Cep,
            _ => Self::Cpf,
        }
    }

    fn len(self) -> usize {
        match self {
            Self::Cnpj | Self::CnpjAlphanumeric => 14,
            Self::Titulo => 12,
            Self::Cep => 8,
            _ => 11,
        }
    }

    fn is_cnpj(self) -> bool {
        matches!(self, Self::Cnpj | Self::CnpjAlphanumeric)
    }

    /// `#` stands for one character of the number.
    fn mask(self) -> &'static str {
        match self {
            Self::Cpf => "###.###.###-##",
            Self::Cnpj | Self::CnpjAlphanumeric => "##.###.###/####-##",
            Self::Pis => "###.#####.##-#",
            Self::Titulo => "#### #### ####",
            Self::Renavam => "##########-#",
            Self::Cnh => "###########",
            Self::Cep => "#####-###",
        }
    }
}

pub fn masked(kind: Kind, number: &str) -> String {
    let mut digits = number.chars();
    kind.mask().chars().map_while(|m| if m == '#' { digits.next() } else { Some(m) }).collect()
}

/// A digit is worth its value and a letter its ASCII code minus 48, as in the alphanumeric CNPJ.
fn value(b: u8) -> u32 {
    u32::from(b.saturating_sub(48))
}

fn weighted(number: &[u8], weights: impl Iterator<Item = u32>) -> u32 {
    number.iter().zip(weights).map(|(b, w)| value(*b) * w).sum()
}

/// The usual rule: 11 minus the remainder, where 10 and 11 become 0.
fn complement(sum: u32) -> u32 {
    match sum % 11 {
        0 | 1 => 0,
        r => 11 - r,
    }
}

/// Weights 2, 3, ... counted from the right, starting over after `top`.
fn from_right(len: usize, top: u32) -> impl Iterator<Item = u32> {
    (0..len as u32).rev().map(move |i| 2 + i % (top - 1))
}

/// The check digits for the leading part of a number.
fn check_digits(kind: Kind, base: &[u8]) -> String {
    let twice = |top: u32| {
        let a = complement(weighted(base, from_right(base.len(), top)));
        let longer = [base, &[b'0' + a as u8]].concat();
        format!("{a}{}", complement(weighted(&longer, from_right(longer.len(), top))))
    };
    match kind {
        Kind::Cpf => twice(11),
        Kind::Cnpj | Kind::CnpjAlphanumeric => twice(9),
        Kind::Pis | Kind::Renavam => complement(weighted(base, from_right(base.len(), 9))).to_string(),
        Kind::Cnh => {
            let first = weighted(base, (1..=9).rev()) % 11;
            let second = weighted(base, 1..=9) % 11;
            let (first, second) = if first == 10 { (0, (second + 9) % 11) } else { (first, second) };
            format!("{first}{}", second % 10)
        }
        Kind::Titulo => {
            let state = base.get(8..).unwrap_or_default();
            // São Paulo and Minas Gerais use 1 where the others use 0.
            let fix = |rest: u32| match rest {
                0 if matches!(state, b"01" | b"02") => 1,
                10 => 0,
                r => r,
            };
            let a = fix(weighted(base, 2..=9) % 11);
            let b = fix((weighted(state, 7..=8) + a * 9) % 11);
            format!("{a}{b}")
        }
        Kind::Cep => String::new(),
    }
}

/// Without punctuation. Meant for test data; it may coincide with a number that exists.
pub fn generate(kind: Kind, rng: &mut impl Rng) -> String {
    let digits = |rng: &mut _, n: usize| -> String { (0..n).map(|_| char::from(*pick(rng, b"0123456789"))).collect() };
    loop {
        let base = match kind {
            Kind::Cnpj => digits(rng, 8) + "0001",
            Kind::CnpjAlphanumeric => (0..12).map(|_| char::from(*pick(rng, b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"))).collect(),
            Kind::Titulo => format!("{}{:02}", digits(rng, 8), rng.random_range(1..=28)),
            Kind::Pis => format!("1{}", digits(rng, 9)),
            Kind::Renavam => format!("0{}", digits(rng, 9)),
            Kind::Cep => digits(rng, 8),
            _ => digits(rng, 9),
        };
        // Programs disagree about the second digit of a CNH whose first one overflows.
        let disputed = kind == Kind::Cnh && weighted(base.as_bytes(), (1..=9).rev()) % 11 == 10;
        let number = base.clone() + &check_digits(kind, base.as_bytes());
        if !disputed && validate(kind, &number).is_ok() {
            return number;
        }
    }
}

/// Letters and digits only, uppercase.
pub fn strip(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '.' | '-' | '/' | '–')).map(|c| c.to_ascii_uppercase()).collect()
}

/// Checks a number as returned by `strip`.
pub fn validate(kind: Kind, number: &str) -> std::result::Result<(), String> {
    check_shape(kind, number)?;
    let bytes = number.as_bytes();
    if kind == Kind::Cep {
        return state_of_cep(number).map(|_| ()).ok_or_else(|| "No state uses this range".into());
    }
    if bytes.windows(2).all(|w| w[0] == w[1]) {
        return Err("Numbers with a single repeated digit are never issued".into());
    }
    if kind == Kind::Titulo && !(1..=28).contains(&number[8..10].parse::<u32>().unwrap_or(0)) {
        return Err(format!("There is no state with code {}", &number[8..10]));
    }
    let checks = if matches!(kind, Kind::Pis | Kind::Renavam) { 1 } else { 2 };
    let (base, found) = number.split_at(number.len() - checks);
    let expected = check_digits(kind, base.as_bytes());
    if expected == found { Ok(()) } else { Err(format!("Check digit is {found}, but {expected} was expected")) }
}

fn check_shape(kind: Kind, number: &str) -> std::result::Result<(), String> {
    let digits_only = if kind.is_cnpj() { number.len().saturating_sub(2) } else { 0 };
    for (i, c) in number.char_indices() {
        if !(c.is_ascii_digit() || i < digits_only && c.is_ascii_uppercase()) {
            return Err(format!("`{c}` is not allowed here"));
        }
    }
    let (have, want) = (number.len(), kind.len());
    if have == want { Ok(()) } else { Err(format!("Has {have} digits, but {want} were expected")) }
}

fn state_of_cep(cep: &str) -> Option<&'static str> {
    Some(match cep.get(..5)?.parse::<u32>().ok()? {
        1000..=19999 => "SP",
        20000..=28999 => "RJ",
        29000..=29999 => "ES",
        30000..=39999 => "MG",
        40000..=48999 => "BA",
        49000..=49999 => "SE",
        50000..=56999 => "PE",
        57000..=57999 => "AL",
        58000..=58999 => "PB",
        59000..=59999 => "RN",
        60000..=63999 => "CE",
        64000..=64999 => "PI",
        65000..=65999 => "MA",
        66000..=68899 => "PA",
        68900..=68999 => "AP",
        69000..=69299 | 69400..=69899 => "AM",
        69300..=69399 => "RR",
        69900..=69999 => "AC",
        70000..=72799 | 73000..=73699 => "DF",
        72800..=72999 | 73700..=76799 => "GO",
        76800..=76999 => "RO",
        77000..=77999 => "TO",
        78000..=78899 => "MT",
        79000..=79999 => "MS",
        80000..=87999 => "PR",
        88000..=89999 => "SC",
        90000..=99999 => "RS",
        _ => return None,
    })
}

/// Where the number was issued, for the kinds that say so.
fn region(kind: Kind, number: &str) -> Option<&'static str> {
    const BY_CPF: [&str; 10] = [
        "RS",
        "DF, GO, MS, MT, TO",
        "AC, AM, AP, PA, RO, RR",
        "CE, MA, PI",
        "AL, PB, PE, RN",
        "BA, SE",
        "MG",
        "ES, RJ",
        "SP",
        "PR, SC",
    ];
    const BY_TITULO: [&str; 28] = [
        "SP", "MG", "RJ", "RS", "BA", "PR", "CE", "PE", "SC", "GO", "MA", "PB", "PA", "ES", "PI", "RN", "AL", "MT", "MS", "DF",
        "SE", "AM", "RO", "AC", "AP", "RR", "TO", "ZZ",
    ];
    match kind {
        Kind::Cpf => BY_CPF.get(number.get(8..9)?.parse::<usize>().ok()?).copied(),
        Kind::Titulo => BY_TITULO.get(number.get(8..10)?.parse::<usize>().ok()?.checked_sub(1)?).copied(),
        Kind::Cep => state_of_cep(number),
        _ => None,
    }
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let kind = Kind::from_key(p.str("kind"));
    let show = |n: &str| if p.bool("punctuation") { masked(kind, n) } else { n.to_owned() };
    if p.str("mode") == "generate" {
        if kind == Kind::Cep {
            return Err(Error::param("kind", "postal codes can only be checked and formatted"));
        }
        let mut rng = secure();
        let all: Vec<String> = (0..p.u32("count")).map(|_| show(&generate(kind, &mut rng))).collect();
        return Ok(TextOut::new(all.join("\n")));
    }
    let validating = p.str("mode") == "validate";
    let mut out = TextOut::default();
    let (mut valid, mut invalid) = (0, 0);
    let mut last = None;
    for (i, line) in input.lines().enumerate().take(MAX_LINES) {
        let number = strip(line);
        if number.is_empty() {
            out.text.push('\n');
            continue;
        }
        let problem = if validating { validate(kind, &number) } else { check_shape(kind, &number) };
        let ok = problem.is_ok();
        let shown = if ok { show(&number) } else { line.trim().to_owned() };
        let _ = if validating { writeln!(out.text, "{} {shown}", crate::util::mark(ok)) } else { writeln!(out.text, "{shown}") };
        match problem {
            Ok(()) => {
                valid += 1;
                last = Some(number);
            }
            Err(message) => {
                invalid += 1;
                if out.diagnostics.len() < MAX_PROBLEMS {
                    out.diagnostics.push(Diagnostic { line: i + 1, column: 1, message });
                }
            }
        }
    }
    out.text.truncate(out.text.trim_end().len());
    if validating && valid + invalid > 0 {
        out = out.fact("valid_items", valid).fact("invalid_items", invalid);
        if let (1, Some(where_)) = (valid + invalid, last.and_then(|n| region(kind, &n))) {
            out = out.fact("region", where_);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    const KINDS: [(&str, Kind); 7] = [
        ("cpf", Kind::Cpf),
        ("cnpj", Kind::Cnpj),
        ("cnpj_alphanumeric", Kind::CnpjAlphanumeric),
        ("pis", Kind::Pis),
        ("cnh", Kind::Cnh),
        ("titulo", Kind::Titulo),
        ("renavam", Kind::Renavam),
    ];

    #[test]
    fn known_numbers() {
        for (kind, n) in [
            (Kind::Cpf, "529.982.247-25"),
            (Kind::Cpf, "111.444.777-35"),
            (Kind::Cnpj, "11.222.333/0001-81"),
            // The example published by Receita Federal for the alphanumeric CNPJ.
            (Kind::CnpjAlphanumeric, "12.ABC.345/01DE-35"),
            (Kind::Cnpj, "12.abc.345/01de-35"),
            (Kind::Pis, "170.33259.50-4"),
            (Kind::Cnh, "02650306461"),
            (Kind::Titulo, "0043 5687 0906"),
            (Kind::Renavam, "0063988496-2"),
            (Kind::Cep, "01310-100"),
        ] {
            assert_eq!(validate(kind, &strip(n)), Ok(()), "{n}");
        }
    }

    /// Digits only: letters 11 apart (`9` and `D`) weigh the same in the official rule.
    #[test]
    fn one_wrong_digit_is_noticed() {
        for (kind, n) in [(Kind::Cpf, "52998224725"), (Kind::Cnpj, "11222333000181"), (Kind::Pis, "17033259504")] {
            for i in 0..n.len() {
                let mut b = n.as_bytes().to_vec();
                b[i] = if b[i] == b'9' { b'8' } else { b'9' };
                if b != n.as_bytes() {
                    assert!(validate(kind, std::str::from_utf8(&b).unwrap()).is_err(), "{kind:?} {i}");
                }
            }
        }
        assert!(validate(Kind::Cpf, "11111111111").is_err());
        assert!(validate(Kind::Titulo, "004356872906").is_err());
        assert!(validate(Kind::Cep, "00000000").is_err());
    }

    #[test]
    fn generated_numbers_are_valid_and_formatted() {
        for (key, kind) in KINDS {
            let out = run("br.documents", "", json!({"kind": key, "count": 300}));
            assert_eq!(out.text.lines().count(), 300);
            for n in out.text.lines() {
                assert_eq!(n.len(), kind.mask().len(), "{n}");
                assert_eq!(validate(kind, &strip(n)), Ok(()), "{key} {n}");
            }
            let checked = run("br.documents", &out.text, json!({"kind": key, "mode": "validate"}));
            assert_eq!((fact(&checked, "valid_items"), fact(&checked, "invalid_items")), ("300", "0"));
        }
        let plain = run("br.documents", "", json!({"punctuation": false, "count": 1})).text;
        assert!(plain.len() == 11 && plain.bytes().all(|b| b.is_ascii_digit()));
        assert!(try_run("br.documents", "", json!({"kind": "cep"})).is_err());
    }

    #[test]
    fn validates_and_formats_lists() {
        let out = run("br.documents", "52998224725\n\n529.982.247-26\nabc", json!({"mode": "validate"}));
        assert_eq!(out.text, "✓ 529.982.247-25\n\n✗ 529.982.247-26\n✗ abc");
        assert_eq!(out.diagnostics[0].message, "Check digit is 26, but 25 was expected");
        assert_eq!((out.diagnostics[0].line, fact(&out, "invalid_items")), (3, "2"));
        let out = run("br.documents", "52998224725", json!({"mode": "validate"}));
        assert_eq!(fact(&out, "region"), "ES, RJ");
        assert_eq!(run("br.documents", "12abc34501de35", json!({"mode": "format", "kind": "cnpj"})).text, "12.ABC.345/01DE-35");
        assert_eq!(run("br.documents", "01310100", json!({"mode": "format", "kind": "cep"})).text, "01310-100");
        for hostile in ["é", "12345678é01", "😀😀😀😀😀", "１２３４５６７８９０１"] {
            for (key, _) in KINDS {
                run("br.documents", hostile, json!({"mode": "validate", "kind": key}));
            }
        }
    }
}
