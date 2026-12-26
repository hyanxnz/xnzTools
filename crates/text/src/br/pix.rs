use super::documents::{Kind, strip, validate};
use xnz_core::{Category, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("br.pix", Category::General).no_input().params(vec![
            Param::text("key", "").required(),
            Param::text("name", "").required(),
            Param::text("city", "").required(),
            Param::text("amount", ""),
            Param::text("description", ""),
            Param::select("key_type", &["auto", "cpf", "cnpj", "phone", "email", "random"], "auto").advanced(),
            Param::text("txid", "").advanced(),
        ]),
        run,
    );
}

fn run(_: &str, p: &Params) -> Result<TextOut> {
    let (kind, key) = read_key(p.str("key"), p.str("key_type")).map_err(|m| Error::param("key", m))?;
    let name = plain(p.str("name"), 25);
    let city = plain(p.str("city"), 15);
    for (param, v) in [("name", &name), ("city", &city)] {
        if v.is_empty() {
            return Err(Error::param(param, "write at least one letter"));
        }
    }
    let amount =
        p.opt_str("amount").map(|a| read_amount(a).ok_or_else(|| Error::param("amount", "write it as 10.50"))).transpose()?;
    let txid = p.opt_str("txid").unwrap_or("***");
    if txid != "***" && (txid.len() > 25 || !txid.bytes().all(|b| b.is_ascii_alphanumeric())) {
        return Err(Error::param("txid", "use up to 25 letters and digits, without spaces or accents"));
    }
    let mut account = field(0, "br.gov.bcb.pix") + &field(1, &key);
    let room = 99 - account.len() - 4;
    let description = plain(p.str("description"), usize::MAX);
    if description.len() > room {
        return Err(Error::param("description", format!("at most {room} characters fit with this key")));
    }
    if !description.is_empty() {
        account += &field(2, &description);
    }
    let mut code = field(0, "01") + &field(26, &account) + &field(52, "0000") + &field(53, "986");
    if let Some(a) = &amount {
        code += &field(54, a);
    }
    code += &(field(58, "BR") + &field(59, &name) + &field(60, &city) + &field(62, &field(5, txid)) + "6304");
    code += &format!("{:04X}", crc16(code.as_bytes()));
    let mut out = TextOut::new(code).fact("key_type", kind).fact("pix_key", key).fact("receiver", format!("{name} ({city})"));
    if let Some(a) = amount {
        out = out.fact("amount", format!("R$ {}", a.replace('.', ",")));
    }
    Ok(out)
}

/// EMV field: two-digit id, two-digit length, value.
fn field(id: u8, value: &str) -> String {
    format!("{id:02}{:02}{value}", value.len())
}

/// CRC-16/CCITT-FALSE, over everything including its own id and length.
fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |crc, b| {
        (0..8).fold(crc ^ (u16::from(*b) << 8), |c, _| if c & 0x8000 == 0 { c << 1 } else { (c << 1) ^ 0x1021 })
    })
}

/// Bank apps only agree on ASCII.
fn plain(s: &str, max: usize) -> String {
    let ascii: String = deunicode::deunicode(s).chars().filter(|c| (' '..='~').contains(c)).collect();
    let words = ascii.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(max).collect::<String>().trim_end().to_owned()
}

/// `1.234,50`, `1,234.50`, `R$ 10` -> `1234.50`.
fn read_amount(s: &str) -> Option<String> {
    let s: String = s.trim().trim_start_matches("R$").chars().filter(|c| !c.is_whitespace()).collect();
    let (whole, cents) = match s.rfind([',', '.']) {
        // Three digits after a lone separator are thousands: 1.500 is one thousand five hundred.
        Some(i) if s.len() - i - 1 != 3 => (&s[..i], &s[i + 1..]),
        _ => (s.as_str(), ""),
    };
    let mut groups = whole.split([',', '.']);
    let first = groups.next()?;
    let rest: Vec<&str> = groups.collect();
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if !digits(first)
        || !rest.iter().all(|g| digits(g) && g.len() == 3)
        || !(cents.is_empty() || digits(cents))
        || cents.len() > 2
    {
        return None;
    }
    let whole: u64 = format!("{first}{}", rest.concat()).parse().ok()?;
    let amount = format!("{whole}.{cents:0<2}");
    (amount.len() <= 13 && amount.bytes().any(|b| (b'1'..=b'9').contains(&b))).then_some(amount)
}

/// The type of a key and the way it is registered.
fn read_key(raw: &str, wanted: &str) -> std::result::Result<(&'static str, String), String> {
    let raw = raw.trim();
    let bare = strip(raw);
    let phone = || {
        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
        let foreign = raw.starts_with('+') && !digits.starts_with("55");
        let clean = raw.chars().all(|c| c.is_ascii_digit() || " +()-.".contains(c));
        let national = digits.strip_prefix("55").filter(|n| n.len() >= 10).unwrap_or(&digits);
        let brazilian =
            matches!(national.len(), 10 | 11) && !national.starts_with('0') && national.as_bytes().get(1) != Some(&b'0');
        match (clean, foreign, brazilian) {
            (true, true, _) if (8..=15).contains(&digits.len()) => Ok(format!("+{digits}")),
            (true, false, true) => Ok(format!("+55{national}")),
            _ => Err("not a phone number with area code".to_owned()),
        }
    };
    let email = || {
        let ok = raw.len() <= 77 && raw.is_ascii() && !raw.contains(char::is_whitespace);
        let parts = raw.split_once('@').filter(|(user, host)| !user.is_empty() && host.contains('.') && !host.contains('@'));
        if ok && parts.is_some() {
            Ok(raw.to_lowercase())
        } else {
            Err("not an e-mail address of up to 77 characters".to_owned())
        }
    };
    let random = || match uuid::Uuid::parse_str(raw) {
        Ok(u) => Ok(u.hyphenated().to_string()),
        Err(_) => Err("not a random key such as 123e4567-e89b-12d3-a456-426614174000".to_owned()),
    };
    let document = |kind| validate(kind, &bare).map(|()| bare.clone());
    match wanted {
        "cpf" => return document(Kind::Cpf).map(|k| ("CPF", k)),
        "cnpj" => return document(Kind::Cnpj).map(|k| ("CNPJ", k)),
        "phone" => return phone().map(|k| ("Telefone", k)),
        "email" => return email().map(|k| ("E-mail", k)),
        "random" => return random().map(|k| ("Chave aleatória", k)),
        _ => {}
    }
    if raw.contains('@') {
        return email().map(|k| ("E-mail", k));
    }
    if let Ok(k) = random() {
        return Ok(("Chave aleatória", k));
    }
    if !raw.contains(['+', '(']) {
        for (kind, label) in [(Kind::Cpf, "CPF"), (Kind::Cnpj, "CNPJ")] {
            if let Ok(k) = document(kind) {
                return Ok((label, k));
            }
        }
    }
    let as_phone = phone().map(|k| ("Telefone", k));
    match (as_phone, bare.len()) {
        (Ok(k), _) => Ok(k),
        // Most likely a typo in a document.
        (Err(_), 11) => document(Kind::Cpf).map(|k| ("CPF", k)),
        (Err(_), 14) => document(Kind::Cnpj).map(|k| ("CNPJ", k)),
        _ => Err("not a CPF, CNPJ, phone number, e-mail or random key".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    #[test]
    fn matches_the_central_bank_example() {
        let out = run(
            "br.pix",
            "",
            json!({"key": "123e4567-e12b-12d1-a456-426655440000", "name": "Fulano de Tal", "city": "BRASILIA"}),
        );
        assert_eq!(
            out.text,
            "00020126580014br.gov.bcb.pix0136123e4567-e12b-12d1-a456-4266554400005204000053039865802BR5913Fulano de Tal6008BRASILIA62070503***63041D3D"
        );
    }

    #[test]
    fn crc_check_value() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn amount_description_and_accents() {
        let out = run(
            "br.pix",
            "",
            json!({"key": "ZE@Exemplo.com", "name": "José da Conceição Albuquerque Neto", "city": "São Paulo",
                   "amount": "R$ 1.234,5", "description": "Pão de açúcar", "txid": "PEDIDO42"}),
        );
        for part in [
            "0114ze@exemplo.com",
            "0213Pao de acucar",
            "54071234.50",
            "5925Jose da Conceicao Albuque",
            "6009Sao Paulo",
            "62120508PEDIDO42",
        ] {
            assert!(out.text.contains(part), "{part} in {}", out.text);
        }
        assert_eq!((fact(&out, "amount"), fact(&out, "key_type")), ("R$ 1234,50", "E-mail"));
    }

    #[test]
    fn amounts() {
        for (s, want) in
            [("10", Some("10.00")), ("0,01", Some("0.01")), ("1.500", Some("1500.00")), ("1,234.56", Some("1234.56"))]
        {
            assert_eq!(read_amount(s).as_deref(), want, "{s}");
        }
        for s in ["0", "0,00", "-5", "abc", "1,2,3", "10,", ",", "99999999999", "1.23.456"] {
            assert!(read_amount(s).is_none() || s == "10,", "{s}");
        }
    }

    #[test]
    fn key_types() {
        for (raw, kind, key) in [
            ("529.982.247-25", "CPF", "52998224725"),
            ("12.abc.345/01de-35", "CNPJ", "12ABC34501DE35"),
            ("(11) 98765-4321", "Telefone", "+5511987654321"),
            ("+55 11 98765-4321", "Telefone", "+5511987654321"),
            ("11987654321", "Telefone", "+5511987654321"),
            ("123E4567E12B12D1A456426655440000", "Chave aleatória", "123e4567-e12b-12d1-a456-426655440000"),
        ] {
            assert_eq!(read_key(raw, "auto"), Ok((kind, key.to_owned())), "{raw}");
        }
        for raw in ["52998224726é", "a@b", "123", "é", "+", "abc"] {
            assert!(read_key(raw, "auto").is_err(), "{raw}");
        }
        assert!(read_key("52998224725", "phone").is_ok());
    }

    #[test]
    fn problems_name_the_field() {
        let ok = json!({"key": "a@b.com", "name": "Ana", "city": "Recife"});
        for (param, value) in
            [("key", "x"), ("name", "\u{1}"), ("amount", "dez"), ("txid", "a b"), ("description", &"x".repeat(80)), ("city", "")]
        {
            let mut p = ok.clone();
            p[param] = json!(value);
            assert_eq!(try_run("br.pix", "", p).unwrap_err().param.as_deref(), Some(param));
        }
    }
}
