use crate::random::{pick, secure};
use heck::ToSnakeCase;
use rand::{Rng, RngExt};
use serde::Deserialize;
use serde_json::json;
use xnz_core::{Category, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

/// BIP-39 English list, MIT licence, as shipped by the tiny-bip39 crate (c) 2017-2018 Stephen Oliver.
const ENGLISH: &str = include_str!("words_en.txt");
/// Common Portuguese words without accents, chosen for this project.
const PORTUGUESE: &str = include_str!("words_pt.txt");

const SETS: [(&str, &str); 4] = [
    ("lowercase", "abcdefghijklmnopqrstuvwxyz"),
    ("uppercase", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
    ("digits", "0123456789"),
    ("symbols", "!@#$%&*()-_=+[]{};:,.?/"),
];
const AMBIGUOUS: &str = "Il1O0o|5S2Z8B";

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("general.password", Category::General).no_input().params(vec![
            Param::select("mode", &["random", "passphrase", "pin"], "random"),
            Param::int("length", 4, 256, 20).when("mode", &["random"]),
            Param::bool("lowercase", true).when("mode", &["random"]),
            Param::bool("uppercase", true).when("mode", &["random"]),
            Param::bool("digits", true).when("mode", &["random"]),
            Param::bool("symbols", true).when("mode", &["random"]),
            Param::bool("exclude_ambiguous", false).when("mode", &["random"]),
            Param::int("words", 3, 20, 6).when("mode", &["passphrase"]),
            Param::select("locale", &["en", "pt-BR"], "en").when("mode", &["passphrase"]),
            Param::text("separator", "-").when("mode", &["passphrase"]),
            Param::bool("capitalize", false).when("mode", &["passphrase"]),
            Param::bool("add_number", false).when("mode", &["passphrase"]),
            Param::int("pin_length", 3, 32, 6).when("mode", &["pin"]),
            Param::int("count", 1, 1000, 1),
        ]),
        run,
    );
    r.call("text.password_strength", |_, args| {
        let a: Args = serde_json::from_value(args)?;
        Ok(strength(&a.password))
    });
}

fn run(_: &str, p: &Params) -> Result<TextOut> {
    let mut rng = secure();
    let count = 0..p.u32("count");
    let (all, bits): (Vec<String>, f64) = match p.str("mode") {
        "pin" => {
            let n = p.u32("pin_length");
            let digits = b"0123456789";
            let all = count.map(|_| (0..n).map(|_| char::from(*pick(&mut rng, digits))).collect()).collect();
            (all, f64::from(n) * 10f64.log2())
        }
        "passphrase" => {
            let words: Vec<&str> = if p.str("locale") == "pt-BR" { PORTUGUESE } else { ENGLISH }.lines().collect();
            let n = p.u32("words");
            let bits = f64::from(n) * (words.len() as f64).log2();
            let number = p.bool("add_number");
            // The number goes after any of the words, which adds a little more.
            let extra = if number { (100.0 * f64::from(n)).log2() } else { 0.0 };
            (count.map(|_| passphrase(&mut rng, &words, p)).collect(), bits + extra)
        }
        _ => {
            let sets: Vec<Vec<char>> = SETS
                .iter()
                .filter(|(key, _)| p.bool(key))
                .map(|(_, chars)| chars.chars().filter(|c| !p.bool("exclude_ambiguous") || !AMBIGUOUS.contains(*c)).collect())
                .collect();
            if sets.is_empty() {
                return Err(Error::param("lowercase", "choose at least one kind of character"));
            }
            let length = p.u32("length");
            (count.map(|_| random(&mut rng, &sets, length)).collect(), random_bits(&sets, length))
        }
    };
    Ok(TextOut::new(all.join("\n")).fact("entropy", format!("{} bits", bits.floor())))
}

/// Draws whole passwords until one has every kind of character: all the acceptable ones stay equally likely.
fn random(rng: &mut impl Rng, sets: &[Vec<char>], length: u32) -> String {
    let all: Vec<char> = sets.concat();
    loop {
        let s: String = (0..length).map(|_| *pick(rng, &all)).collect();
        if sets.iter().all(|set| s.contains(set.as_slice())) {
            return s;
        }
    }
}

/// log2 of how many passwords contain every set, by inclusion and exclusion.
fn random_bits(sets: &[Vec<char>], length: u32) -> f64 {
    let total: usize = sets.iter().map(Vec::len).sum();
    let share: f64 = (0..1u32 << sets.len())
        .map(|without| {
            let gone: usize = sets.iter().enumerate().filter(|(i, _)| without & (1 << i) != 0).map(|(_, s)| s.len()).sum();
            let part = ((total - gone) as f64 / total as f64).powi(length as i32);
            if without.count_ones() % 2 == 0 { part } else { -part }
        })
        .sum();
    f64::from(length) * (total as f64).log2() + share.log2()
}

fn passphrase(rng: &mut impl Rng, words: &[&str], p: &Params) -> String {
    let n = p.u32("words");
    let numbered = if p.bool("add_number") { Some(rng.random_range(0..n)) } else { None };
    let chosen: Vec<String> = (0..n)
        .map(|i| {
            let mut w = (*pick(rng, words)).to_owned();
            if p.bool("capitalize") {
                w[..1].make_ascii_uppercase();
            }
            if numbered == Some(i) { format!("{w}{}", rng.random_range(0..100)) } else { w }
        })
        .collect();
    chosen.join(p.str("separator"))
}

#[derive(Deserialize)]
struct Args {
    password: String,
}

fn strength(password: &str) -> serde_json::Value {
    // Looking only at the start keeps this instant and can only underestimate.
    let start: String = password.chars().take(100).collect();
    let e = zxcvbn::zxcvbn(&start, &[]);
    let feedback = e.feedback();
    let code = |s: String| s.to_snake_case();
    let suggestions: Vec<String> =
        feedback.map(|f| f.suggestions().iter().map(|s| code(format!("{s:?}"))).collect()).unwrap_or_default();
    let guesses = if password.is_empty() { 0.0 } else { e.guesses_log10() };
    json!({
        "score": if password.is_empty() { 0 } else { u8::from(e.score()) },
        "guesses_log10": guesses,
        "seconds_online": 10f64.powf(guesses) / 10.0,
        "seconds_offline_slow": 10f64.powf(guesses) / 1e4,
        "seconds_offline_fast": 10f64.powf(guesses) / 1e10,
        "warning": feedback.and_then(|f| f.warning()).map(|w| code(format!("{w:?}"))),
        "suggestions": suggestions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{call, fact, run, try_run};
    use std::collections::HashSet;

    fn lines(p: serde_json::Value) -> Vec<String> {
        run("general.password", "", p).text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn random_passwords_have_every_kind() {
        let all = lines(json!({"length": 4, "count": 500}));
        for s in &all {
            assert!(s.len() == 4 && SETS.iter().all(|(_, set)| s.contains(|c| set.contains(c))), "{s}");
        }
        let safe = lines(json!({"exclude_ambiguous": true, "symbols": false, "count": 200}));
        assert!(
            safe.iter()
                .all(|s| s.len() == 20 && !s.contains(|c| AMBIGUOUS.contains(c)) && s.chars().all(|c| c.is_ascii_alphanumeric()))
        );
        assert_eq!(safe.iter().collect::<HashSet<_>>().len(), 200);
        let none = json!({"lowercase": false, "uppercase": false, "digits": false, "symbols": false});
        assert!(try_run("general.password", "", none).is_err());
    }

    #[test]
    fn every_character_is_equally_likely() {
        let only_digits = json!({"length": 256, "count": 400, "lowercase": false, "uppercase": false, "symbols": false});
        let mut seen = [0f64; 10];
        for b in lines(only_digits).concat().bytes() {
            seen[usize::from(b - b'0')] += 1.0;
        }
        let expected = 256.0 * 400.0 / 10.0;
        let chi2: f64 = seen.iter().map(|n| (n - expected).powi(2) / expected).sum();
        // Far beyond the 27.9 that happens once in a thousand runs.
        assert!(chi2 < 60.0, "{seen:?}");
    }

    #[test]
    fn entropy_is_exact() {
        // Two characters, one from each set: 2 * 10 * 26 orders.
        let sets =
            [("0".to_owned()..="9".to_owned()).start().chars().chain('1'..='9').collect::<Vec<_>>(), ('a'..='z').collect()];
        assert!((random_bits(&sets, 2) - 520f64.log2()).abs() < 1e-9);
        assert_eq!(fact(&run("general.password", "", json!({"mode": "pin", "pin_length": 6})), "entropy"), "19 bits");
        assert_eq!(fact(&run("general.password", "", json!({"mode": "passphrase"})), "entropy"), "66 bits");
    }

    #[test]
    fn word_lists() {
        for list in [ENGLISH, PORTUGUESE] {
            let words: Vec<&str> = list.lines().collect();
            assert!(words.len() >= 2048 && words.iter().collect::<HashSet<_>>().len() == words.len());
            assert!(words.iter().all(|w| (3..=10).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_lowercase())));
        }
        let p = &lines(
            json!({"mode": "passphrase", "words": 5, "locale": "pt-BR", "separator": ".", "capitalize": true, "add_number": true}),
        )[0];
        let words: Vec<&str> = p.split('.').collect();
        assert!(words.len() == 5 && words.iter().all(|w| w.starts_with(|c: char| c.is_ascii_uppercase())), "{p}");
        assert_eq!(words.iter().filter(|w| w.ends_with(|c: char| c.is_ascii_digit())).count(), 1);
    }

    #[test]
    fn strength_of_passwords() {
        let weak = call("text.password_strength", json!({"password": "123456"}));
        assert_eq!((&weak["score"], &weak["warning"]), (&json!(0), &json!("this_is_a_top10_password")));
        assert!(!weak["suggestions"].as_array().unwrap().is_empty());
        let strong = call("text.password_strength", json!({"password": "v9#kQz!72Lm@xPw0Rt"}));
        assert!(strong["score"] == 4 && strong["seconds_offline_fast"].as_f64().unwrap() > 1e6 && strong["warning"].is_null());
        assert_eq!(call("text.password_strength", json!({"password": ""}))["score"], 0);
        let start = std::time::Instant::now();
        call("text.password_strength", json!({"password": "é😀a".repeat(5000)}));
        assert!(start.elapsed().as_secs() < 5);
    }
}
