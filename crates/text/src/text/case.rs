use heck::{ToKebabCase, ToLowerCamelCase, ToShoutySnakeCase, ToSnakeCase, ToUpperCamelCase};
use unicode_segmentation::UnicodeSegmentation;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.case", Category::Text).accepting(&[FileKind::Text]).params(vec![
            Param::select(
                "mode",
                &["upper", "lower", "title", "sentence", "camel", "pascal", "snake", "kebab", "constant", "swap"],
                "title",
            ),
            Param::select("locale", &["auto", "en", "pt-BR"], "auto").when("mode", &["title"]),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let each_line = |f: &dyn Fn(&str) -> String| input.split('\n').map(f).collect::<Vec<_>>().join("\n");
    Ok(TextOut::new(match p.str("mode") {
        "upper" => input.to_uppercase(),
        "lower" => input.to_lowercase(),
        "sentence" => each_line(&sentence),
        "camel" => each_line(&|l| l.to_lower_camel_case()),
        "pascal" => each_line(&|l| l.to_upper_camel_case()),
        "snake" => each_line(&|l| l.to_snake_case()),
        "kebab" => each_line(&|l| l.to_kebab_case()),
        "constant" => each_line(&|l| l.to_shouty_snake_case()),
        "swap" => input.chars().flat_map(swap).collect(),
        _ => {
            let small = small_words(input, p.str("locale"));
            each_line(&|l| title(l, small))
        }
    }))
}

fn swap(c: char) -> Vec<char> {
    if c.is_lowercase() { c.to_uppercase().collect() } else { c.to_lowercase().collect() }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + chars.as_str())
}

const PT: &str = "a o as os à às ao aos e ou de da do das dos em no na nos nas num numa um uma por pelo pela pelos pelas para com sem sob sobre até entre que se";
const EN: &str = "a an the and or nor but as at by for from in into of off on onto over per so the to up via with vs";

fn small_words(text: &str, locale: &str) -> &'static str {
    match locale {
        "en" => EN,
        "pt-BR" => PT,
        _ => {
            // Words that only one of the languages has, plus the letters English lacks.
            let count = |list: &str| text.unicode_words().filter(|w| list.split(' ').any(|l| w.eq_ignore_ascii_case(l))).count();
            let accents = text.chars().filter(|c| "ãõçáéíóúâêôàÃÕÇÁÉÍÓÚÂÊÔÀ".contains(*c)).count();
            let portuguese = count("o os e ou de da das dos em na nos nas um uma por para com sem que") + accents;
            if portuguese > count("an the and or but at by for from in of on to with is not") { PT } else { EN }
        }
    }
}

fn title(line: &str, small: &str) -> String {
    let shouting = !line.contains(char::is_lowercase);
    let mut start = true;
    let mut out = String::with_capacity(line.len());
    for piece in line.split_word_bounds() {
        if !piece.contains(char::is_alphanumeric) {
            start |= piece.contains([':', '.', '!', '?', '—', '–', '"', '“', '(', '¿']);
            out.push_str(piece);
            continue;
        }
        let lower = piece.to_lowercase();
        let letters = piece.chars().filter(|c| c.is_alphabetic()).count();
        // Leaves NASA, iPhone and McDonald as they are.
        let own_style = !shouting && letters > 1 && piece.chars().skip(1).any(char::is_uppercase);
        out.push_str(&if own_style {
            piece.to_owned()
        } else if !start && small.split(' ').any(|w| w == lower) {
            lower
        } else {
            capitalize(&lower)
        });
        start = false;
    }
    out
}

fn sentence(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut start = true;
    let mut after_stop = false;
    for c in line.chars() {
        if c.is_alphanumeric() {
            if start && c.is_alphabetic() {
                out.extend(c.to_uppercase())
            } else {
                out.extend(c.to_lowercase())
            }
            (start, after_stop) = (false, false);
        } else {
            start |= after_stop && c.is_whitespace();
            after_stop = matches!(c, '.' | '!' | '?' | '…') || after_stop && matches!(c, '"' | '”' | ')' | '\'');
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    fn case(s: &str, mode: &str) -> String {
        run("text.case", s, json!({"mode": mode})).text
    }

    #[test]
    fn titles_know_small_words() {
        assert_eq!(case("o senhor DOS anéis: a sociedade do anel", "title"), "O Senhor DOS Anéis: A Sociedade do Anel");
        assert_eq!(case("O SENHOR DOS ANÉIS", "title"), "O Senhor dos Anéis");
        assert_eq!(case("the lord of the rings", "title"), "The Lord of the Rings");
        assert_eq!(case("do no harm, don't panic", "title"), "Do No Harm, Don't Panic");
        assert_eq!(case("my iPhone and NASA", "title"), "My iPhone and NASA");
    }

    #[test]
    fn other_styles() {
        for (mode, want) in [
            ("upper", "OLÁ MUNDO, VELHO"),
            ("lower", "olá mundo, velho"),
            ("camel", "oláMundoVelho"),
            ("pascal", "OláMundoVelho"),
            ("snake", "olá_mundo_velho"),
            ("kebab", "olá-mundo-velho"),
            ("constant", "OLÁ_MUNDO_VELHO"),
            ("swap", "oLÁ MUNDO, vELHO"),
        ] {
            assert_eq!(case("Olá mundo, Velho", mode), want, "{mode}");
        }
        assert_eq!(case("OI. TUDO BEM? \"SIM!\" ÓTIMO, V1.5\nfim", "sentence"), "Oi. Tudo bem? \"Sim!\" Ótimo, v1.5\nFim");
        assert_eq!(case("fooBar\nHTTPServer id", "snake"), "foo_bar\nhttp_server_id");
    }
}
