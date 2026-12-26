use crate::util::diagnostic;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use url::Url;
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

/// What `encodeURIComponent` leaves alone.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');
/// What `encodeURI` leaves alone, plus `%` so that encoded parts are not encoded twice.
const FULL: &AsciiSet = &COMPONENT
    .remove(b';')
    .remove(b',')
    .remove(b'/')
    .remove(b'?')
    .remove(b':')
    .remove(b'@')
    .remove(b'&')
    .remove(b'=')
    .remove(b'+')
    .remove(b'$')
    .remove(b'#')
    .remove(b'[')
    .remove(b']')
    .remove(b'%');

const TRACKING: &[&str] = &[
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "wbraid",
    "gbraid",
    "msclkid",
    "igshid",
    "igsh",
    "mc_cid",
    "mc_eid",
    "yclid",
    "twclid",
    "ttclid",
    "li_fat_id",
    "_hsenc",
    "_hsmi",
    "vero_id",
    "mkt_tok",
    "oly_enc_id",
    "oly_anon_id",
    "s_cid",
    "spm",
    "scid",
];

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.url", Category::Dev).params(vec![
            Param::select("mode", &["encode", "decode"], "encode"),
            Param::select("scope", &["component", "full"], "component").when("mode", &["encode"]),
            Param::bool("plus", false).advanced(),
            Param::bool("each_line", false).advanced(),
        ]),
        url_code,
    );
    r.text(ToolSpec::text("dev.url_parts", Category::Dev), url_parts);
}

fn url_code(input: &str, p: &Params) -> Result<TextOut> {
    let decode = p.str("mode") == "decode";
    let plus = p.bool("plus");
    let set = if p.str("scope") == "full" { FULL } else { COMPONENT };
    let mut out = TextOut::default();
    if decode {
        for (i, _) in input.match_indices('%') {
            let ok = input.as_bytes().get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
            if !ok && out.diagnostics.len() < 20 {
                out.diagnostics.push(diagnostic(input, i, "`%` must be followed by two hexadecimal digits"));
            }
        }
    }
    let convert = |s: &str| {
        if decode {
            let spaced = if plus { s.replace('+', " ") } else { s.to_owned() };
            percent_decode_str(&spaced).decode_utf8_lossy().into_owned()
        } else {
            let e = utf8_percent_encode(s, set).to_string();
            if plus { e.replace("%20", "+") } else { e }
        }
    };
    out.text = if p.bool("each_line") { input.lines().map(convert).collect::<Vec<_>>().join("\n") } else { convert(input) };
    if decode && out.text.contains('\u{fffd}') && !input.contains('\u{fffd}') {
        out.diagnostics.push(diagnostic(input, 0, "Some encoded bytes are not UTF-8 text; they were replaced by \u{fffd}"));
    }
    Ok(out)
}

fn is_tracking(key: &str) -> bool {
    key.starts_with("utm_") || TRACKING.contains(&key)
}

fn url_parts(input: &str, _: &Params) -> Result<TextOut> {
    let raw = input.trim();
    if raw.is_empty() {
        return Ok(TextOut::default());
    }
    let parsed = Url::parse(raw).or_else(|e| match e {
        // `example.com/x` is what people copy from the address bar.
        url::ParseError::RelativeUrlWithoutBase => Url::parse(&format!("https://{raw}")),
        e => Err(e),
    });
    let mut u = match parsed {
        // `localhost:3000` parses as the scheme "localhost".
        Ok(u) if u.cannot_be_a_base() && raw.split(':').nth(1).is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit())) => {
            Url::parse(&format!("http://{raw}")).unwrap_or(u)
        }
        Ok(u) => u,
        Err(e) => return Ok(crate::util::invalid_at(input, 0, format!("This is not a URL: {e}"))),
    };
    let decode = |s: &str| percent_decode_str(s).decode_utf8_lossy().into_owned();
    let mut out = TextOut::default().fact("scheme", u.scheme());
    if let Some(host) = u.host_str() {
        out = out.fact("host", host);
        if host.contains("xn--") {
            out = out.fact("host_unicode", idna_to_unicode(host));
        }
    }
    if let Some(port) = u.port_or_known_default() {
        out = out.fact("port", port);
    }
    if !u.username().is_empty() {
        out = out.fact("username", decode(u.username()));
    }
    if u.password().is_some() {
        out = out.fact("has_password", crate::util::mark(true));
    }
    if !u.path().is_empty() {
        out = out.fact("path", decode(u.path()));
    }
    if let Some(f) = u.fragment() {
        out = out.fact("fragment", decode(f));
    }
    let pairs: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    if pairs.is_empty() {
        return Ok(out);
    }
    out = out.fact("query_params", pairs.len());
    let width = pairs.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0).min(40);
    out.text = pairs.iter().map(|(k, v)| format!("{k:<width$}  {v}\n")).collect();
    if pairs.iter().any(|(k, _)| is_tracking(k)) {
        let kept: Vec<String> = u
            .query()
            .unwrap_or("")
            .split('&')
            .filter(|p| !is_tracking(p.split('=').next().unwrap_or("")))
            .map(str::to_owned)
            .collect();
        u.set_query(if kept.is_empty() { None } else { Some(kept.join("&")) }.as_deref());
        out = out.fact("clean_url", u);
    }
    Ok(out)
}

fn idna_to_unicode(host: &str) -> String {
    host.split('.')
        .map(|label| label.strip_prefix("xn--").and_then(punycode).unwrap_or_else(|| label.to_owned()))
        .collect::<Vec<_>>()
        .join(".")
}

/// RFC 3492 decoder.
fn punycode(s: &str) -> Option<String> {
    let (base, tail) = s.rsplit_once('-').unwrap_or(("", s));
    let mut out: Vec<char> = base.chars().collect();
    let (mut n, mut i, mut bias) = (128u32, 0u32, 72u32);
    let mut it = tail.bytes().peekable();
    while it.peek().is_some() {
        let old = i;
        let mut w = 1u32;
        let mut k = 36;
        loop {
            let digit = match it.next()? {
                b @ b'a'..=b'z' => b - b'a',
                b @ b'A'..=b'Z' => b - b'A',
                b @ b'0'..=b'9' => b - b'0' + 26,
                _ => return None,
            };
            let digit = u32::from(digit);
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias { 1 } else { (k - bias).min(26) };
            if digit < t {
                break;
            }
            w = w.checked_mul(36 - t)?;
            k += 36;
        }
        let len = out.len() as u32 + 1;
        let mut delta = if old == 0 { (i - old) / 700 } else { (i - old) / 2 };
        delta += delta / len;
        let mut k = 0;
        while delta > 455 {
            delta /= 35;
            k += 36;
        }
        bias = k + 36 * delta / (delta + 38);
        n = n.checked_add(i / len)?;
        i %= len;
        out.insert(i as usize, char::from_u32(n)?);
        i += 1;
    }
    Some(out.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn encodes_like_javascript() {
        let src = "a b&c=é/?(x)";
        assert_eq!(run("dev.url", src, json!({})).text, "a%20b%26c%3D%C3%A9%2F%3F(x)");
        assert_eq!(run("dev.url", src, json!({"scope": "full"})).text, "a%20b&c=%C3%A9/?(x)");
        assert_eq!(run("dev.url", "a b+c", json!({"plus": true})).text, "a+b%2Bc");
        assert_eq!(run("dev.url", "a b\nc/d", json!({"each_line": true})).text, "a%20b\nc%2Fd");
    }

    #[test]
    fn decodes_and_reports_damage() {
        let d = |s: &str| run("dev.url", s, json!({"mode": "decode"}));
        assert_eq!(d("a%20b%C3%A9+c").text, "a bé+c");
        assert_eq!(run("dev.url", "a+b", json!({"mode": "decode", "plus": true})).text, "a b");
        let bad = d("100% %zz %41");
        assert_eq!((bad.text.as_str(), bad.diagnostics.len(), bad.diagnostics[0].column), ("100% %zz A", 2, 4));
        assert_eq!(d("%ff").diagnostics.len(), 1);
        assert_eq!(d("é%").diagnostics[0].column, 2);
    }

    #[test]
    fn takes_urls_apart() {
        let out = run("dev.url_parts", " https://ana:x@ex%61mple.com:8443/a%20b?q=caf%C3%A9+1&utm_source=n&b#top ", json!({}));
        for (k, v) in [
            ("host", "example.com"),
            ("port", "8443"),
            ("path", "/a b"),
            ("username", "ana"),
            ("has_password", "✓"),
            ("fragment", "top"),
        ] {
            assert_eq!(fact(&out, k), v);
        }
        assert_eq!(out.text, "q           café 1\nutm_source  n\nb           \n");
        assert_eq!(fact(&out, "clean_url"), "https://ana:x@example.com:8443/a%20b?q=caf%C3%A9+1&b#top");
    }

    #[test]
    fn urls_without_scheme_and_international_names() {
        assert_eq!(fact(&run("dev.url_parts", "example.com/x", json!({})), "scheme"), "https");
        assert_eq!(fact(&run("dev.url_parts", "localhost:3000/x", json!({})), "port"), "3000");
        assert_eq!(fact(&run("dev.url_parts", "https://münchen.de/", json!({})), "host_unicode"), "münchen.de");
        assert_eq!(super::punycode("ls8h"), Some("💩".into()));
        assert_eq!(run("dev.url_parts", "http://[::1", json!({})).diagnostics.len(), 1);
        assert_eq!(fact(&run("dev.url_parts", "mailto:a@b.c", json!({})), "scheme"), "mailto");
    }
}
