use crate::random::{pick, secure};
use rand::{Rng, RngExt};
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

const LATIN: &str = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua enim ad minim veniam quis nostrud exercitation ullamco laboris nisi aliquip ex ea commodo consequat duis aute irure in reprehenderit voluptate velit esse cillum fugiat nulla pariatur excepteur sint occaecat cupidatat non proident sunt culpa qui officia deserunt mollit anim id est laborum at vero eos accusamus iusto odio dignissimos ducimus blanditiis praesentium voluptatum deleniti atque corrupti quos dolores quas molestias excepturi similique mollitia animi rerum facilis expedita distinctio nam libero tempore cum soluta nobis eligendi optio cumque nihil impedit quo minus";

const OPENING: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit";

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.lorem", Category::Text).no_input().params(vec![
            Param::select("style", &["latin", "portuguese"], "latin"),
            Param::select("unit", &["paragraphs", "sentences", "words"], "paragraphs"),
            Param::int("count", 1, 1000, 3),
            Param::bool("classic_start", true).when("style", &["latin"]),
        ]),
        run,
    );
}

fn run(_: &str, p: &Params) -> Result<TextOut> {
    let mut rng = secure();
    let latin: Vec<&str> = LATIN.split(' ').collect();
    let count = p.u32("count") as usize;
    let classic = p.str("style") == "latin" && p.bool("classic_start");
    let sentence = |rng: &mut _, first: bool| match p.str("style") {
        "latin" if first && classic => format!("{OPENING}."),
        "latin" => latin_sentence(rng, &latin),
        _ => portuguese_sentence(rng),
    };
    let mut first = true;
    let mut sentences = |n: usize, rng: &mut _| -> String {
        (0..n).map(|_| sentence(rng, std::mem::take(&mut first))).collect::<Vec<_>>().join(" ")
    };
    Ok(TextOut::new(match p.str("unit") {
        "words" => {
            let mut words: Vec<String> = vec![];
            while words.len() < count {
                words.extend(sentences(5, &mut rng).split(' ').map(str::to_owned));
            }
            words.truncate(count);
            words.join(" ").trim_end_matches([',', '.']).to_owned()
        }
        "sentences" => sentences(count, &mut rng),
        _ => (0..count)
            .map(|_| {
                let n = rng.random_range(3..=6);
                sentences(n, &mut rng)
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
    }))
}

fn capitalized(mut s: String) -> String {
    if let Some(c) = s.chars().next() {
        s.replace_range(..c.len_utf8(), &c.to_uppercase().to_string());
    }
    s
}

fn latin_sentence(rng: &mut impl Rng, words: &[&str]) -> String {
    let n = rng.random_range(6..=16);
    let mut out = String::new();
    let mut last = "";
    for i in 0..n {
        let word = loop {
            let w = *pick(rng, words);
            if w != last {
                break w;
            }
        };
        if i > 0 {
            out.push_str(if i > 2 && i + 2 < n && rng.random_bool(0.12) { ", " } else { " " });
        }
        out.push_str(word);
        last = word;
    }
    capitalized(out + ".")
}

/// Sentences that are correct and read naturally, but say nothing in particular.
fn portuguese_sentence(rng: &mut impl Rng) -> String {
    const WHEN: [&str; 10] = [
        "no começo da manhã",
        "ao longo da semana",
        "depois da chuva",
        "naquele mesmo dia",
        "perto do fim da tarde",
        "de tempos em tempos",
        "antes do jantar",
        "durante a viagem",
        "com o passar dos anos",
        "em um domingo tranquilo",
    ];
    // Subject, and whether it is plural.
    const WHO: [(&str, bool); 16] = [
        ("a pequena cidade", false),
        ("o velho relógio", false),
        ("a vizinha do terceiro andar", false),
        ("o barco azul", false),
        ("a luz da varanda", false),
        ("o cheiro de café", false),
        ("a estrada de terra", false),
        ("um gato curioso", false),
        ("as árvores do parque", true),
        ("os livros da estante", true),
        ("as janelas abertas", true),
        ("os barcos do porto", true),
        ("as crianças da rua", true),
        ("os sinos da igreja", true),
        ("duas bicicletas antigas", true),
        ("as nuvens baixas", true),
    ];
    // Singular and plural.
    const DOES: [(&str, &str); 12] = [
        ("parecia guardar", "pareciam guardar"),
        ("deixava para trás", "deixavam para trás"),
        ("lembrava", "lembravam"),
        ("anunciava", "anunciavam"),
        ("acompanhava", "acompanhavam"),
        ("escondia", "escondiam"),
        ("trazia de volta", "traziam de volta"),
        ("atravessava", "atravessavam"),
        ("cercava", "cercavam"),
        ("esperava", "esperavam"),
        ("mudava", "mudavam"),
        ("revelava", "revelavam"),
    ];
    const WHAT: [&str; 14] = [
        "uma história antiga",
        "o silêncio da praça",
        "a promessa de um dia melhor",
        "o caminho até o rio",
        "uma conversa sem pressa",
        "o ritmo da vizinhança",
        "as cores do inverno",
        "um jardim esquecido",
        "a chegada do trem",
        "o som das ondas",
        "pequenos segredos",
        "a calma do lugar",
        "um mapa feito à mão",
        "a melodia de sempre",
    ];
    const TAIL: [&str; 8] = [
        "sem que ninguém percebesse",
        "como se fosse a primeira vez",
        "com a paciência de sempre",
        "e tudo seguia em paz",
        "enquanto o vento mudava de direção",
        "e ninguém tinha pressa",
        "sob um céu muito claro",
        "e a rua voltava a ficar quieta",
    ];
    let (who, plural) = *pick(rng, &WHO);
    let (one, many) = *pick(rng, &DOES);
    let core = format!("{who} {} {}", if plural { many } else { one }, pick(rng, &WHAT));
    let mut s = if rng.random_bool(0.45) { format!("{}, {core}", pick(rng, &WHEN)) } else { core };
    if rng.random_bool(0.5) {
        s = format!("{s}, {}", pick(rng, &TAIL));
    }
    capitalized(s + ".")
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::json;

    #[test]
    fn amounts_and_styles() {
        let f = |p| run("text.lorem", "", p).text;
        let t = f(json!({}));
        assert!(t.starts_with("Lorem ipsum dolor sit amet, consectetur adipiscing elit.") && t.split("\n\n").count() == 3);
        for style in ["latin", "portuguese"] {
            assert_eq!(f(json!({"unit": "words", "count": 57, "style": style})).split_whitespace().count(), 57);
            let s = f(json!({"unit": "sentences", "count": 20, "style": style}));
            assert_eq!(s.matches('.').count(), 20);
            assert!(s.split(". ").all(|x| x.starts_with(char::is_uppercase)), "{s}");
        }
        assert_eq!(f(json!({"unit": "words", "count": 1})), "Lorem");
        assert_ne!(f(json!({"classic_start": false})), f(json!({"classic_start": false})));
    }
}
