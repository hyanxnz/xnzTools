use crate::util::invalid_at;
use num_bigint::{BigInt, BigUint, Sign};
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_INPUT: usize = 20_000;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.number_base", Category::Dev).params(vec![
            Param::select("from", &["auto", "bin", "oct", "dec", "hex", "custom"], "auto"),
            Param::int("from_base", 2, 36, 32).when("from", &["custom"]),
            Param::int("to_base", 2, 36, 36).advanced(),
            Param::bool("group", false),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let raw = input.trim();
    if raw.is_empty() {
        return Ok(TextOut::default());
    }
    if raw.len() > MAX_INPUT {
        return Err(crate::util::too_large("the number"));
    }
    let lead = input.len() - input.trim_start().len();
    let (negative, body) = match raw.strip_prefix(['-', '−']) {
        Some(b) => (true, b),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    let lower = body.to_ascii_lowercase();
    let prefix = |n: u32| match n {
        2 => lower.starts_with("0b"),
        8 => lower.starts_with("0o"),
        16 => lower.starts_with("0x"),
        _ => false,
    };
    let base = match p.str("from") {
        "bin" => 2,
        "oct" => 8,
        "dec" => 10,
        "hex" => 16,
        "custom" => p.u32("from_base"),
        _ => [2, 8, 16].into_iter().find(|b| prefix(*b)).unwrap_or_else(|| {
            let hex = lower.contains(|c: char| c.is_ascii_hexdigit() && c.is_ascii_alphabetic());
            if hex { 16 } else { 10 }
        }),
    };
    let digits = if prefix(base) { &body[2..] } else { body };
    let offset = lead + raw.len() - digits.len();
    let mut clean = String::with_capacity(digits.len());
    for (i, c) in digits.char_indices() {
        match c {
            ' ' | '_' | '\'' => {}
            c if c.is_digit(base) => clean.push(c),
            '.' | ',' => return Ok(invalid_at(input, offset + i, "Only whole numbers can be converted")),
            c => return Ok(invalid_at(input, offset + i, format!("`{c}` is not a digit in base {base}"))),
        }
    }
    let Some(magnitude) = BigUint::parse_bytes(clean.as_bytes(), base) else {
        return Ok(invalid_at(input, offset, "There are no digits here"));
    };
    let n = BigInt::from_biguint(if negative { Sign::Minus } else { Sign::Plus }, magnitude.clone());
    let sign = if n.sign() == Sign::Minus { "-" } else { "" };
    let show = |radix: u32| {
        let s = magnitude.to_str_radix(radix);
        let s = if p.bool("group") { group(&s, if radix == 10 || radix == 8 { 3 } else { 4 }) } else { s };
        format!("{sign}{s}")
    };
    let mut out =
        TextOut::default().fact("decimal", show(10)).fact("hexadecimal", show(16)).fact("binary", show(2)).fact("octal", show(8));
    let to = p.u32("to_base");
    if ![2, 8, 10, 16].contains(&to) {
        out = out.fact("other_base", format!("{} ({to})", show(to)));
    }
    out = out.fact("bits", magnitude.bits());
    if !negative && let Some(t) = as_text(&magnitude) {
        out = out.fact("as_text", t);
    }
    out.text = [8, 16, 32, 64].into_iter().filter_map(|w| fixed_width(&n, w, p.bool("group"))).collect();
    Ok(out)
}

fn group(s: &str, size: usize) -> String {
    let mut out = String::with_capacity(s.len() * 5 / 4);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(size) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn as_text(n: &BigUint) -> Option<String> {
    let bytes = n.to_bytes_be();
    let s = String::from_utf8(bytes).ok()?;
    (s.len() <= 200 && s.chars().all(|c| !c.is_control())).then_some(s)
}

/// How the value looks in a machine integer, in two's complement. `None` when it does not fit.
fn fixed_width(n: &BigInt, width: u32, grouped: bool) -> Option<String> {
    let v = i128::try_from(n).ok()?;
    let span = 1i128 << width;
    if v < -(span / 2) || v >= span {
        return None;
    }
    let bits = v.rem_euclid(span);
    let signed = if bits >= span / 2 { bits - span } else { bits };
    let (hex, bin) = (format!("{bits:0w$x}", w = width as usize / 4), format!("{bits:0w$b}", w = width as usize));
    let bin = if grouped { group(&bin, 8) } else { bin };
    Some(format!("int{width:<2}  {signed}\nuint{width:<2} {bits}\nhex    0x{hex}\nbin    {bin}\n\n"))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::{Value, json};

    fn conv(s: &str, p: Value) -> xnz_core::TextOut {
        run("dev.number_base", s, p)
    }

    #[test]
    fn all_bases_and_prefixes() {
        for s in ["255", "0xFF", "0b1111_1111", "0o377", "ff", " 2 55 "] {
            let out = conv(s, json!({}));
            assert_eq!((fact(&out, "decimal"), fact(&out, "hexadecimal"), fact(&out, "octal")), ("255", "ff", "377"), "{s}");
        }
        assert_eq!(fact(&conv("zz", json!({"from": "custom", "from_base": 36})), "decimal"), "1295");
        assert_eq!(fact(&conv("1295", json!({})), "other_base"), "zz (36)");
        assert_eq!(fact(&conv("1234567", json!({"group": true})), "decimal"), "1 234 567");
    }

    #[test]
    fn big_numbers_are_exact() {
        let n = "123456789012345678901234567890123456789012345678901234567890";
        let hex = fact(&conv(n, json!({})), "hexadecimal").to_owned();
        assert_eq!(fact(&conv(&format!("0x{hex}"), json!({})), "decimal"), n);
    }

    #[test]
    fn twos_complement() {
        let t = conv("-1", json!({})).text;
        assert!(t.starts_with("int8   -1\nuint8  255\nhex    0xff\nbin    11111111\n\n"), "{t}");
        assert!(t.contains("0xffffffffffffffff"));
        let t = conv("200", json!({})).text;
        assert!(t.starts_with("int8   -56\nuint8  200\n") && t.contains("int16  200\n"), "{t}");
        assert!(!conv("-129", json!({})).text.contains("int8 "));
        assert!(conv("18446744073709551616", json!({})).text.is_empty());
    }

    #[test]
    fn text_and_mistakes() {
        assert_eq!(fact(&conv("0x4f6c61", json!({})), "as_text"), "Ola");
        for (s, p, column) in
            [("12z", json!({}), 3), ("0b102", json!({}), 5), ("1.5", json!({}), 2), ("0x", json!({}), 3), ("-", json!({}), 2)]
        {
            assert_eq!(conv(s, p).diagnostics[0].column, column, "{s}");
        }
    }
}
