use crate::br::documents::{Kind, masked, strip, validate};
use crate::rx::{Flags, compile, for_each_match};
use std::collections::HashSet;
use std::net::IpAddr;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_FOUND: usize = 200_000;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.extract", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select(
                "kind",
                &["emails", "urls", "phones", "numbers", "dates", "ips", "hashtags", "cpf_cnpj", "custom"],
                "emails",
            ),
            Param::text("pattern", "").when("kind", &["custom"]),
            Param::bool("unique", true),
            Param::bool("sort", false),
        ]),
        run,
    );
}

const DATES: &str = r"(?xi)
    (?<![\d/.-])\d{4}-\d{2}-\d{2}(?:[T\ ]\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?(?![\d/-])
  | (?<![\d/.-])\d{1,2}([/.-])\d{1,2}\1(?:\d{4}|\d{2})(?![\d/-]|\.\d)
  | \b\d{1,2}º?\ de\ (?:janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro)(?:\ de\ \d{4})?\b
  | \b(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\.?\ \d{1,2}(?:st|nd|rd|th)?,?\ \d{4}\b
  | \b\d{1,2}\ (?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\ \d{4}\b";

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let kind = p.str("kind");
    let pattern = match kind {
        "urls" => r#"\b(?:https?|ftp)://[^\s<>"'`{}|\\^\[\]]+|\bwww\.[^\s<>"'`{}|\\^\[\]]+\.[^\s<>"'`{}|\\^\[\]]+"#,
        "phones" => r"\+?\(?\d[\d ().\-]{6,20}\d",
        "numbers" => r"(?:(?<![\w.,])[-−+])?\d+(?:[.,]\d+)*(?:[eE][+-]?\d+)?",
        "dates" => DATES,
        "ips" => r"[0-9A-Fa-f:.]*(?:\d\.\d|:[0-9A-Fa-f:])[0-9A-Fa-f:.]*",
        "hashtags" => r"(?<![\w&/#])#[\p{L}\p{N}_]*[\p{L}_][\p{L}\p{N}_]*",
        "cpf_cnpj" => {
            r"(?i)(?<![\w])[0-9A-Z]{2}\.?[0-9A-Z]{3}\.?[0-9A-Z]{3}/?[0-9A-Z]{4}-?\d{2}(?![\w])|(?<![\w])\d{3}\.?\d{3}\.?\d{3}-?\d{2}(?![\w])"
        }
        "custom" => p.str("pattern"),
        _ => r"[\p{L}\p{N}._%+-]+@(?:[\p{L}\p{N}](?:[\p{L}\p{N}-]*[\p{L}\p{N}])?\.)+\p{L}{2,}",
    };
    if pattern.is_empty() || input.is_empty() {
        return Ok(TextOut::default());
    }
    let re = compile(pattern, Flags { multi_line: true, ..Flags::default() }).map_err(|e| e.into_error("pattern"))?;
    let mut found: Vec<String> = vec![];
    let mut seen = HashSet::new();
    let mut size = 0;
    for_each_match(&re, input, |caps| {
        // With a group in a custom expression, the group is what people want.
        let wanted = if kind == "custom" { caps.get(1).or_else(|| caps.get(0)) } else { caps.get(0) };
        let item = wanted.and_then(|m| accept(kind, m.as_str()));
        if let Some(item) = item.filter(|i| !i.is_empty())
            && (!p.bool("unique") || seen.insert(item.to_lowercase()))
        {
            size += item.len() + 1;
            found.push(item);
        }
        found.len() < MAX_FOUND && size < crate::util::MAX_OUTPUT
    })?;
    if p.bool("sort") {
        found.sort_by(|a, b| natord::compare_ignore_case(a, b));
    }
    Ok(TextOut::new(found.join("\n")).fact("found", found.len()))
}

/// The final form of a candidate, or `None` when a closer look rules it out.
fn accept(kind: &str, raw: &str) -> Option<String> {
    match kind {
        "emails" => Some(raw.trim_start_matches(['.', '-', '%']).to_owned()),
        "urls" => {
            let mut s = raw;
            loop {
                let unopened = s.ends_with(')') && s.matches(')').count() > s.matches('(').count();
                match s.strip_suffix(['.', ',', ';', ':', '!', '?', '*', '…']) {
                    Some(shorter) => s = shorter,
                    None if unopened => s = &s[..s.len() - 1],
                    None => return Some(s.to_owned()),
                }
            }
        }
        "phones" => {
            let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
            let grouped = raw.contains([' ', '(', '-', '+']);
            let plausible = (8..=15).contains(&digits.len()) && raw.matches('(').count() == raw.matches(')').count();
            let looks_like_date = raw.len() <= 10 && raw.matches('-').count() == 2 && digits.len() == 8;
            let document = validate(Kind::Cpf, &strip(raw)).is_ok() && raw.matches('.').count() == 2;
            let address = raw.parse::<IpAddr>().is_ok();
            (plausible && (grouped || digits.len() >= 10) && !looks_like_date && !document && !address)
                .then(|| raw.trim().to_owned())
        }
        "ips" => {
            let s = raw.trim_matches('.').trim_end_matches(':');
            // `::1` starts with colons, `fe80::` ends with them.
            [raw.trim_end_matches('.'), s].into_iter().find(|s| s.parse::<IpAddr>().is_ok() && *s != "::").map(str::to_owned)
        }
        "cpf_cnpj" => {
            let n = strip(raw);
            let kind = if n.len() == 14 { Kind::Cnpj } else { Kind::Cpf };
            validate(kind, &n).is_ok().then(|| masked(kind, &n))
        }
        _ => Some(raw.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    fn get(kind: &str, text: &str) -> Vec<String> {
        run("text.extract", text, json!({ "kind": kind })).text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn finds_each_kind() {
        assert_eq!(get("emails", "a@b.com, <Zé.silva+x@exemplo.com.br>. A@B.com x@y"), ["a@b.com", "Zé.silva+x@exemplo.com.br"]);
        assert_eq!(
            get("urls", "veja https://pt.wikipedia.org/wiki/Rust_(linguagem). (http://a.b/c?d=1&e=2), www.xnz.dev!"),
            ["https://pt.wikipedia.org/wiki/Rust_(linguagem)", "http://a.b/c?d=1&e=2", "www.xnz.dev"]
        );
        assert_eq!(
            get(
                "phones",
                "Ligue (11) 98765-4321 ou +55 21 3333-4444. CPF 529.982.247-25, 2024-01-02, 192.168.0.100, 1-800-555-0199"
            ),
            ["(11) 98765-4321", "+55 21 3333-4444", "1-800-555-0199"]
        );
        assert_eq!(get("numbers", "de -3 a 1.234,56 e 6.02e23; x2 a-4"), ["-3", "1.234,56", "6.02e23", "2", "4"]);
        assert_eq!(
            get("ips", "10.0.0.1, 999.1.1.1 ::1 fe80::1ff:fe23:4567:890a. 12:30 1.2.3"),
            ["10.0.0.1", "::1", "fe80::1ff:fe23:4567:890a"]
        );
        assert_eq!(
            get("dates", "2024-01-31T10:00:00Z 31/12/2023 5 de março de 2024 March 5, 2024 1.2.3.4 99-1"),
            ["2024-01-31T10:00:00Z", "31/12/2023", "5 de março de 2024", "March 5, 2024"]
        );
        assert_eq!(get("hashtags", "#Olá #123 a#b &#39; #rust_lang"), ["#Olá", "#rust_lang"]);
        assert_eq!(
            get("cpf_cnpj", "52998224725 111.111.111-11 12.ABC.345/01DE-35 529.982.247-25"),
            ["529.982.247-25", "12.ABC.345/01DE-35"]
        );
    }

    #[test]
    fn custom_unique_and_sort() {
        let out = run("text.extract", "id=10 id=9 id=10", json!({"kind": "custom", "pattern": r"id=(\d+)", "sort": true}));
        assert_eq!((out.text.as_str(), fact(&out, "found")), ("9\n10", "2"));
        assert_eq!(run("text.extract", "a a", json!({"kind": "custom", "pattern": "a", "unique": false})).text, "a\na");
        assert!(try_run("text.extract", "a", json!({"kind": "custom", "pattern": "["})).is_err());
    }

    #[test]
    fn long_runs_stay_quick() {
        let start = std::time::Instant::now();
        for s in ["1".repeat(100_000), "a.".repeat(50_000), ":".repeat(100_000), "(1 ".repeat(30_000)] {
            for kind in ["emails", "urls", "phones", "numbers", "dates", "ips", "hashtags", "cpf_cnpj"] {
                let _ = try_run("text.extract", &s, json!({ "kind": kind }));
            }
        }
        assert!(start.elapsed().as_secs() < 25, "{:?}", start.elapsed());
    }
}
