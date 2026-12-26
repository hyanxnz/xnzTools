//! Made-up people for testing: names and places are common ones, combined at random.

use crate::br::documents::{Kind, generate, masked};
use crate::random::{pick, secure};
use rand::rngs::Xoshiro256PlusPlus;
use rand::{Rng, RngExt, SeedableRng};
use std::fmt::Write;
use xnz_core::{Category, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

const FIELDS: [&str; 17] = [
    "id",
    "name",
    "first_name",
    "last_name",
    "username",
    "email",
    "phone",
    "cpf",
    "cnpj",
    "address",
    "city",
    "state",
    "postal_code",
    "company",
    "birthdate",
    "uuid",
    "credit_card",
];

/// Published by payment providers for their test modes; no bank issues them.
const TEST_CARDS: [&str; 6] =
    ["4242424242424242", "4111111111111111", "5555555555554444", "378282246310005", "6011111111111117", "3056930009020004"];

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.fake", Category::Dev).no_input().params(vec![
            Param::select("locale", &["en", "pt-BR"], "en"),
            Param::text("fields", "name,email,phone,city,birthdate"),
            Param::int("count", 1, 10_000, 10),
            Param::select("format", &["json", "csv", "sql"], "json"),
            Param::text("table", "people").when("format", &["sql"]),
            Param::text("seed", "").advanced(),
        ]),
        run,
    );
}

fn run(_: &str, p: &Params) -> Result<TextOut> {
    let mut fields: Vec<&str> = vec![];
    for name in p.str("fields").split([',', ';', ' ', '\n']).map(str::trim).filter(|f| !f.is_empty()) {
        let known = FIELDS.iter().find(|f| f.eq_ignore_ascii_case(name));
        let field = known.ok_or_else(|| Error::param("fields", format!("`{name}` is not one of: {}", FIELDS.join(", "))))?;
        if !fields.contains(field) {
            fields.push(field);
        }
    }
    if fields.is_empty() {
        return Err(Error::param("fields", format!("choose from: {}", FIELDS.join(", "))));
    }
    // The same seed gives the same people, also in later versions: the generator's algorithm is fixed.
    let mut rng = match p.opt_str("seed") {
        Some(seed) => Xoshiro256PlusPlus::seed_from_u64(crate::random::hash(seed)),
        None => Xoshiro256PlusPlus::seed_from_u64(secure().random()),
    };
    let places = if p.str("locale") == "pt-BR" { &BRAZIL } else { &USA };
    let rows: Vec<Vec<String>> = (1..=p.u32("count"))
        .map(|id| {
            let person = Person::new(places, id, &mut rng);
            fields.iter().map(|f| person.get(f)).collect()
        })
        .collect();
    Ok(match p.str("format") {
        "csv" => to_csv(&fields, &rows)?.lang("csv"),
        "sql" => to_sql(p.str("table"), &fields, &rows)?.lang("sql"),
        _ => to_json(&fields, &rows)?.lang("json"),
    })
}

struct Person<'a> {
    id: u32,
    first: &'a str,
    last: String,
    username: String,
    email: String,
    phone: String,
    cpf: String,
    cnpj: String,
    address: String,
    place: &'a Place,
    postal_code: String,
    company: String,
    birthdate: String,
    uuid: String,
    card: &'a str,
}

impl<'a> Person<'a> {
    /// Every value is drawn even if it is not shown, so adding a field keeps the others.
    fn new(l: &'a Locale, id: u32, rng: &mut impl Rng) -> Self {
        let first = *pick(rng, l.first);
        let surname = *pick(rng, l.last);
        let last = if l.brazil && rng.random_bool(0.6) { format!("{} {surname}", pick(rng, l.last)) } else { surname.to_owned() };
        let simple = |s: &str| deunicode::deunicode(s).to_lowercase().replace([' ', '\''], "");
        let number = rng.random_range(1..1000);
        let username = format!("{}{}{number}", simple(first), pick(rng, &["", ".", "_"]));
        // Domains reserved for examples: nobody receives these messages.
        let host = pick(rng, &["example.com", "example.org", "example.net"]);
        let place = pick(rng, l.places);
        let phone = if l.brazil {
            format!("({}) 9{:04}-{:04}", place.area, rng.random_range(1000..10_000), rng.random_range(0..10_000))
        } else {
            // 555-0100 to 555-0199 are set aside for fiction.
            format!("({}) 555-01{:02}", place.area, rng.random_range(0..100))
        };
        let building = rng.random_range(1..3000);
        let street = pick(rng, l.streets);
        let address = if l.brazil { format!("{street}, {building}") } else { format!("{building} {street}") };
        let postal_code = if l.brazil {
            format!("{}{:03}-{:03}", place.postal, rng.random_range(0..1000), rng.random_range(0..1000))
        } else {
            format!("{}{:02}", place.postal, rng.random_range(0..100))
        };
        let company = format!("{} {}", pick(rng, l.last), pick(rng, l.company));
        let birthdate =
            format!("{}-{:02}-{:02}", rng.random_range(1945..=2006), rng.random_range(1..=12), rng.random_range(1..=28));
        Self {
            id,
            first,
            email: format!("{}.{}{number}@{host}", simple(first), simple(surname)),
            last,
            username,
            phone,
            cpf: masked(Kind::Cpf, &generate(Kind::Cpf, rng)),
            cnpj: masked(Kind::Cnpj, &generate(Kind::Cnpj, rng)),
            address,
            place,
            postal_code,
            company,
            birthdate,
            uuid: uuid::Builder::from_random_bytes(rng.random()).into_uuid().to_string(),
            card: pick(rng, &TEST_CARDS),
        }
    }

    fn get(&self, field: &str) -> String {
        match field {
            "id" => self.id.to_string(),
            "name" => format!("{} {}", self.first, self.last),
            "first_name" => self.first.into(),
            "last_name" => self.last.clone(),
            "username" => self.username.clone(),
            "email" => self.email.clone(),
            "phone" => self.phone.clone(),
            "cpf" => self.cpf.clone(),
            "cnpj" => self.cnpj.clone(),
            "address" => self.address.clone(),
            "city" => self.place.city.into(),
            "state" => self.place.state.into(),
            "postal_code" => self.postal_code.clone(),
            "company" => self.company.clone(),
            "birthdate" => self.birthdate.clone(),
            "uuid" => self.uuid.clone(),
            "credit_card" => self.card.into(),
            _ => String::new(),
        }
    }
}

fn to_json(fields: &[&str], rows: &[Vec<String>]) -> Result<TextOut> {
    let mut out = String::from("[\n");
    for (i, row) in rows.iter().enumerate() {
        out.push_str("  {\n");
        for (j, (field, value)) in fields.iter().zip(row).enumerate() {
            let value = if *field == "id" { value.clone() } else { serde_json::to_string(value)? };
            let comma = if j + 1 < fields.len() { "," } else { "" };
            let _ = writeln!(out, "    \"{field}\": {value}{comma}");
        }
        out.push_str(if i + 1 < rows.len() { "  },\n" } else { "  }\n" });
    }
    out.push(']');
    Ok(TextOut::new(out))
}

fn to_csv(fields: &[&str], rows: &[Vec<String>]) -> Result<TextOut> {
    let mut w = csv::Writer::from_writer(vec![]);
    let bad = |e: csv::Error| Error::internal(e);
    w.write_record(fields).map_err(bad)?;
    for row in rows {
        w.write_record(row).map_err(bad)?;
    }
    let bytes = w.into_inner().map_err(Error::internal)?;
    Ok(TextOut::new(String::from_utf8_lossy(&bytes).trim_end()))
}

fn to_sql(table: &str, fields: &[&str], rows: &[Vec<String>]) -> Result<TextOut> {
    let ok = !table.is_empty() && table.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    if !ok {
        return Err(Error::param("table", "use only letters, digits and `_`"));
    }
    let mut out = String::new();
    // Several databases refuse more than 1000 rows in one statement.
    for chunk in rows.chunks(500) {
        let _ = writeln!(out, "INSERT INTO {table} ({}) VALUES", fields.join(", "));
        for (i, row) in chunk.iter().enumerate() {
            let quote = |(f, v): (&&str, &String)| if *f == "id" { v.clone() } else { format!("'{}'", v.replace('\'', "''")) };
            let values: Vec<String> = fields.iter().zip(row).map(quote).collect();
            let _ = writeln!(out, "  ({}){}", values.join(", "), if i + 1 < chunk.len() { "," } else { ";" });
        }
    }
    Ok(TextOut::new(out.trim_end()))
}

struct Place {
    city: &'static str,
    state: &'static str,
    area: &'static str,
    /// Leading digits of the postal codes there.
    postal: &'static str,
}

const fn place(city: &'static str, state: &'static str, area: &'static str, postal: &'static str) -> Place {
    Place { city, state, area, postal }
}

struct Locale {
    brazil: bool,
    first: &'static [&'static str],
    last: &'static [&'static str],
    streets: &'static [&'static str],
    company: &'static [&'static str],
    places: &'static [Place],
}

#[rustfmt::skip]
static BRAZIL: Locale = Locale {
    brazil: true,
    first: &[
        "Ana", "Maria", "Beatriz", "Júlia", "Letícia", "Camila", "Larissa", "Fernanda", "Gabriela", "Mariana", "Amanda", "Luíza",
        "Helena", "Alice", "Sofia", "Isabela", "Patrícia", "Aline", "Bruna", "Carolina", "Daniela", "Débora", "Eduarda", "Flávia",
        "Heloísa", "Ingrid", "Joana", "Lívia", "Natália", "Renata", "Sandra", "Tatiane", "Vanessa", "Yasmin", "Cecília", "Rosângela",
        "João", "José", "Antônio", "Francisco", "Carlos", "Paulo", "Pedro", "Lucas", "Luiz", "Marcos", "Gabriel", "Rafael",
        "Daniel", "Marcelo", "Bruno", "Eduardo", "Felipe", "Rodrigo", "Mateus", "André", "Fernando", "Fábio", "Leonardo", "Gustavo",
        "Guilherme", "Tiago", "Vinícius", "Caio", "Diego", "Henrique", "Igor", "Miguel", "Otávio", "Renato", "Samuel", "Davi",
    ],
    last: &[
        "Silva", "Santos", "Oliveira", "Souza", "Rodrigues", "Ferreira", "Alves", "Pereira", "Lima", "Gomes", "Costa", "Ribeiro",
        "Martins", "Carvalho", "Almeida", "Lopes", "Soares", "Fernandes", "Vieira", "Barbosa", "Rocha", "Dias", "Nascimento", "Andrade",
        "Moreira", "Nunes", "Marques", "Machado", "Mendes", "Freitas", "Cardoso", "Ramos", "Gonçalves", "Santana", "Teixeira", "Araújo",
        "Pinto", "Moraes", "Cavalcanti", "Monteiro", "Batista", "Campos", "Correia", "Duarte", "Farias", "Guimarães", "Peixoto", "Queiroz",
    ],
    streets: &[
        "Rua das Flores", "Rua São João", "Rua Sete de Setembro", "Rua Quinze de Novembro", "Rua Tiradentes", "Rua Dom Pedro II",
        "Avenida Brasil", "Avenida Getúlio Vargas", "Avenida Santos Dumont", "Avenida Rui Barbosa", "Rua Marechal Deodoro",
        "Rua Santo Antônio", "Rua Castro Alves", "Rua Machado de Assis", "Rua José Bonifácio", "Travessa da Paz", "Alameda dos Ipês",
        "Rua das Palmeiras", "Rua Bela Vista", "Avenida Beira Rio", "Rua do Comércio", "Rua Duque de Caxias",
    ],
    company: &["Ltda", "e Filhos Ltda", "Comércio Ltda", "Serviços Ltda", "Tecnologia Ltda", "Alimentos S.A.", "Transportes Ltda", "Engenharia S.A."],
    places: &[
        place("São Paulo", "SP", "11", "01"), place("Campinas", "SP", "19", "13"), place("Rio de Janeiro", "RJ", "21", "22"),
        place("Niterói", "RJ", "21", "24"), place("Vitória", "ES", "27", "29"), place("Belo Horizonte", "MG", "31", "30"),
        place("Uberlândia", "MG", "34", "38"), place("Salvador", "BA", "71", "40"), place("Aracaju", "SE", "79", "49"),
        place("Recife", "PE", "81", "50"), place("Maceió", "AL", "82", "57"), place("João Pessoa", "PB", "83", "58"),
        place("Natal", "RN", "84", "59"), place("Fortaleza", "CE", "85", "60"), place("Teresina", "PI", "86", "64"),
        place("São Luís", "MA", "98", "65"), place("Belém", "PA", "91", "66"), place("Palmas", "TO", "63", "77"),
        place("Campo Grande", "MS", "67", "79"), place("Curitiba", "PR", "41", "80"), place("Londrina", "PR", "43", "86"),
        place("Florianópolis", "SC", "48", "88"), place("Joinville", "SC", "47", "89"), place("Porto Alegre", "RS", "51", "90"),
    ],
};

#[rustfmt::skip]
static USA: Locale = Locale {
    brazil: false,
    first: &[
        "Mary", "Patricia", "Jennifer", "Linda", "Elizabeth", "Barbara", "Susan", "Jessica", "Sarah", "Karen", "Emily", "Emma",
        "Olivia", "Ava", "Sophia", "Hannah", "Grace", "Chloe", "Zoe", "Rachel", "Laura", "Megan", "Nicole", "Amy", "Diana", "Julia",
        "Alice", "Claire", "Naomi", "Ruth", "James", "Robert", "John", "Michael", "David", "William", "Richard", "Joseph", "Thomas",
        "Charles", "Daniel", "Matthew", "Anthony", "Mark", "Andrew", "Joshua", "Kevin", "Brian", "Ryan", "Jacob", "Ethan", "Noah",
        "Liam", "Henry", "Owen", "Lucas", "Isaac", "Peter", "Adam", "Samuel",
    ],
    last: &[
        "Smith", "Johnson", "Williams", "Brown", "Jones", "Garcia", "Miller", "Davis", "Martinez", "Lopez", "Wilson", "Anderson",
        "Taylor", "Moore", "Jackson", "Martin", "Lee", "Thompson", "White", "Harris", "Clark", "Lewis", "Robinson", "Walker", "Young",
        "Allen", "King", "Wright", "Scott", "Hill", "Green", "Adams", "Nelson", "Baker", "Hall", "Rivera", "Campbell", "Mitchell",
        "Carter", "Roberts", "Turner", "Phillips", "Parker", "Evans", "Edwards", "Collins", "Stewart", "Morris", "O'Brien", "Murphy",
    ],
    streets: &[
        "Main Street", "Oak Street", "Maple Avenue", "Cedar Lane", "Pine Street", "Elm Street", "Washington Avenue", "Lake Drive",
        "Hill Road", "Park Avenue", "Sunset Boulevard", "River Road", "Church Street", "Highland Avenue", "Forest Drive",
        "Meadow Lane", "Spring Street", "Franklin Street", "Willow Court", "Lincoln Avenue",
    ],
    company: &["LLC", "Inc.", "& Sons", "Group", "Partners", "Logistics LLC", "Foods Inc.", "Studio"],
    places: &[
        place("New York", "NY", "212", "100"), place("Boston", "MA", "617", "021"), place("Philadelphia", "PA", "215", "191"),
        place("Atlanta", "GA", "404", "303"), place("Miami", "FL", "305", "331"), place("Nashville", "TN", "615", "372"),
        place("Columbus", "OH", "614", "432"), place("Detroit", "MI", "313", "482"), place("Milwaukee", "WI", "414", "532"),
        place("Minneapolis", "MN", "612", "554"), place("Chicago", "IL", "312", "606"), place("Kansas City", "MO", "816", "641"),
        place("Dallas", "TX", "214", "752"), place("Houston", "TX", "713", "770"), place("Denver", "CO", "303", "802"),
        place("Phoenix", "AZ", "602", "850"), place("Los Angeles", "CA", "213", "900"), place("San Francisco", "CA", "415", "941"),
        place("Portland", "OR", "503", "972"), place("Seattle", "WA", "206", "981"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::br::documents::{strip, validate};
    use crate::testing::{run, try_run};
    use serde_json::{Value, json};

    fn all(locale: &str, format: &str, seed: &str) -> String {
        run("dev.fake", "", json!({"locale": locale, "fields": FIELDS.join(","), "count": 200, "format": format, "seed": seed}))
            .text
    }

    #[test]
    fn people_are_consistent_and_reachable_nowhere() {
        for (locale, places) in [("pt-BR", &BRAZIL), ("en", &USA)] {
            let people: Vec<serde_json::Map<String, Value>> = serde_json::from_str(&all(locale, "json", "")).unwrap();
            assert_eq!(people.len(), 200);
            for p in &people {
                let get = |k: &str| p[k].as_str().unwrap();
                assert_eq!(p.len(), FIELDS.len());
                assert!(get("email").is_ascii() && get("email").contains("@example."), "{}", get("email"));
                assert_eq!(validate(Kind::Cpf, &strip(get("cpf"))), Ok(()));
                assert_eq!(validate(Kind::Cnpj, &strip(get("cnpj"))), Ok(()));
                let place = places.places.iter().find(|x| x.city == get("city")).unwrap();
                assert!(
                    get("phone").contains(place.area)
                        && get("postal_code").starts_with(place.postal)
                        && get("state") == place.state
                );
                assert!(get("birthdate").parse::<jiff::civil::Date>().is_ok() && uuid::Uuid::parse_str(get("uuid")).is_ok());
                if locale == "pt-BR" {
                    assert_eq!(validate(Kind::Cep, &strip(get("postal_code"))), Ok(()), "{}", get("postal_code"));
                    assert_eq!(get("postal_code").len(), 9);
                }
            }
            assert_eq!(people[4]["id"], 5);
        }
    }

    #[test]
    fn test_cards_pass_the_luhn_check() {
        for card in TEST_CARDS {
            let sum: u32 = card
                .bytes()
                .rev()
                .enumerate()
                .map(|(i, b)| {
                    let d = u32::from(b - b'0') * (1 + i as u32 % 2);
                    d / 10 + d % 10
                })
                .sum();
            assert_eq!(sum % 10, 0, "{card}");
        }
    }

    #[test]
    fn seeds_repeat() {
        assert_eq!(all("en", "json", "abc"), all("en", "json", "abc"));
        assert_ne!(all("en", "json", "abc"), all("en", "json", "abd"));
        assert_ne!(all("en", "json", ""), all("en", "json", ""));
    }

    #[test]
    fn csv_and_sql() {
        let text = all("en", "csv", "1");
        let mut r = csv::Reader::from_reader(text.as_bytes());
        assert_eq!(r.headers().unwrap().iter().collect::<Vec<_>>(), FIELDS);
        assert_eq!(r.records().collect::<Result<Vec<_>, _>>().unwrap().len(), 200);
        let sql = run("dev.fake", "", json!({"format": "sql", "count": 1200, "fields": "id, last_name", "seed": "x"})).text;
        assert_eq!((sql.matches("INSERT INTO people (id, last_name) VALUES").count(), sql.matches(';').count()), (3, 3));
        assert!(sql.contains("'O''Brien'"));
    }

    #[test]
    fn unknown_fields_are_named() {
        for (param, p) in [
            ("fields", json!({"fields": "name,shoe"})),
            ("fields", json!({"fields": " , "})),
            ("table", json!({"format": "sql", "table": "a; drop"})),
        ] {
            assert_eq!(try_run("dev.fake", "", p).unwrap_err().param.as_deref(), Some(param));
        }
    }
}
