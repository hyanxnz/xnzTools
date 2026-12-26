use std::collections::HashMap;
use std::fmt::Write;
use unicode_segmentation::UnicodeSegmentation;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

/// Silent reading speed of an adult, in words per minute.
const READING_SPEED: usize = 220;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.stats", Category::Text)
            .accepting(&[FileKind::Text])
            .params(vec![Param::bool("ignore_common", true), Param::int("top", 0, 1000, 20).advanced()]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.is_empty() {
        return Ok(TextOut::default());
    }
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut words = 0usize;
    for w in input.unicode_words() {
        words += 1;
        *count.entry(w.to_lowercase()).or_default() += 1;
    }
    let characters = input.graphemes(true).filter(|g| !matches!(*g, "\n" | "\r\n")).count();
    let visible = input.graphemes(true).filter(|g| !g.chars().all(char::is_whitespace)).count();
    let sentences = input.unicode_sentences().filter(|s| s.contains(char::is_alphanumeric)).count();
    let paragraphs = input.lines().fold((0, true), |(n, blank), l| {
        let now = l.trim().is_empty();
        (n + usize::from(blank && !now), now)
    });
    let seconds = (words * 60).div_ceil(READING_SPEED);
    let unique = count.len();
    let mut top: Vec<(String, usize)> =
        count.into_iter().filter(|(w, _)| !p.bool("ignore_common") || !is_common(w) && w.chars().count() > 1).collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut table = String::new();
    for (w, n) in top.iter().take(p.u32("top") as usize) {
        let _ = writeln!(table, "{n:>6}  {w}");
    }
    Ok(TextOut::new(table.trim_end_matches('\n'))
        .fact("characters", characters)
        .fact("characters_no_spaces", visible)
        .fact("words", words)
        .fact("unique_words", unique)
        .fact("sentences", sentences)
        .fact("paragraphs", paragraphs.0)
        .fact("lines", input.lines().count())
        .fact("reading_time", format!("{}:{:02}", seconds / 60, seconds % 60))
        .fact("bytes", input.len()))
}

/// Words too frequent in Portuguese or English to say anything about a text.
pub fn is_common(word: &str) -> bool {
    const PT: &str = "a à ao aos aquela aquele aquilo as às até com como da das de dela dele deles depois do dos e é ela elas ele eles em entre era eram essa esse esta está estão estas este estes eu foi foram há isso isto já lhe mais mas me mesmo meu meus minha muito na não nas nem no nos nós nossa nosso num numa o os ou para pela pelas pelo pelos por qual quando que quem se sem ser seu seus só sua suas são também te tem têm teu tua tu um uma umas uns você vocês vos";
    const EN: &str = "a about after all also an and any are as at be been before but by can could did do does for from had has have he her here him his how i if in into is it its just me more most my no not now of on one only or other our out over s she so some such t than that the their them then there these they this those to up us was we were what when where which who will with would you your";
    PT.split(' ').chain(EN.split(' ')).any(|w| w == word)
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn counts() {
        let out = run("text.stats", "Olá, mundo! O mundo é grande.\nE redondo.\n\nFim 👩‍👩‍👧", json!({}));
        for (k, v) in [
            ("words", "9"),
            ("unique_words", "8"),
            ("sentences", "4"),
            ("paragraphs", "2"),
            ("lines", "4"),
            ("characters", "44"),
            ("characters_no_spaces", "37"),
            ("reading_time", "0:03"),
        ] {
            assert_eq!(fact(&out, k), v, "{k}");
        }
        assert_eq!(out.text.lines().next(), Some("     2  mundo"));
        assert!(!out.text.contains("  é"));
        assert!(run("text.stats", "o o a", json!({"ignore_common": false})).text.starts_with("     2  o\n"));
    }
}
