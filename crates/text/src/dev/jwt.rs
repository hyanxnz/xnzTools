use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD_INDIFFERENT, URL_SAFE_NO_PAD_INDIFFERENT};
use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use xnz_core::{CallCtx, Category, Error, Registry, Result, ToolSpec};

const MAX_TOKEN: usize = 1 << 20;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("dev.jwt", Category::Dev));
    r.call("text.jwt", |ctx, args| Ok(serde_json::to_value(inspect(ctx, serde_json::from_value(args)?, Timestamp::now())?)?));
}

#[derive(Deserialize)]
struct Args {
    token: String,
    #[serde(default)]
    secret: String,
    #[serde(default)]
    secret_base64: bool,
    /// PEM, for RS, PS, ES and EdDSA.
    #[serde(default)]
    public_key: String,
}

#[derive(Serialize, Debug)]
struct Report {
    header: Value,
    payload: Value,
    /// Indented originals: digits and key order as in the token.
    header_text: String,
    payload_text: String,
    algorithm: Option<String>,
    claims: Vec<Claim>,
    status: &'static str,
    signature: &'static str,
    /// Why the signature could not be checked.
    signature_detail: Option<String>,
}

#[derive(Serialize, Debug)]
struct Claim {
    name: String,
    value: Value,
    /// Set for the claims that are points in time.
    utc: Option<String>,
    local: Option<String>,
    seconds_from_now: Option<i64>,
}

fn inspect(_: &CallCtx, a: Args, now: Timestamp) -> Result<Report> {
    let token: String = a.token.split_whitespace().collect();
    // People paste the whole header line.
    let token = token.trim_start_matches("Authorization:").trim_start_matches("Bearer");
    if token.len() > MAX_TOKEN {
        return Err(crate::util::too_large("the token"));
    }
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() == 5 {
        return Err(Error::unsupported("this token is encrypted (JWE); only its recipient can read it"));
    }
    let [header, payload, signature] = parts[..] else {
        return Err(Error::input(format!("a JWT has 3 parts separated by dots; this text has {}", parts.len())));
    };
    let (header, header_text) = section(header, "header")?;
    let (payload, payload_text) = section(payload, "payload")?;
    let algorithm = header.get("alg").and_then(Value::as_str).map(str::to_owned);
    let signed = &token[..token.len() - signature.len() - 1];
    let (state, detail) = check_signature(algorithm.as_deref().unwrap_or(""), signed, signature, &a);
    let time = |name: &str| payload.get(name).and_then(seconds);
    let status = match (time("exp"), time("nbf")) {
        (Some(exp), _) if exp <= now.as_second() => "expired",
        (_, Some(nbf)) if nbf > now.as_second() => "not_yet_valid",
        (Some(_), _) => "active",
        _ => "no_expiry",
    };
    let claims = payload.as_object().map(|o| o.iter().map(|(k, v)| claim(k, v, now)).collect()).unwrap_or_default();
    Ok(Report {
        header,
        payload,
        header_text,
        payload_text,
        algorithm,
        claims,
        status,
        signature: state,
        signature_detail: detail,
    })
}

fn section(part: &str, name: &str) -> Result<(Value, String)> {
    let bytes = URL_SAFE_NO_PAD_INDIFFERENT.decode(part).map_err(|_| Error::input(format!("the {name} is not Base64url")))?;
    let text = String::from_utf8(bytes).map_err(|_| Error::input(format!("the {name} is not text")))?;
    let value = serde_json::from_str(&text).map_err(|e| Error::input(format!("the {name} is not JSON: {e}")))?;
    let pretty = crate::json::parse_one(&text).map_or(text.clone(), |j| j.pretty("  "));
    Ok((value, pretty))
}

fn seconds(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
}

fn claim(name: &str, value: &Value, now: Timestamp) -> Claim {
    let is_time = matches!(name, "exp" | "nbf" | "iat" | "auth_time" | "updated_at");
    let at = is_time.then(|| seconds(value)).flatten().and_then(|s| Timestamp::from_second(s).ok());
    let local = at.map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d %H:%M:%S %:z").to_string());
    Claim {
        name: name.into(),
        value: value.clone(),
        utc: at.map(|t| t.to_string()),
        local,
        seconds_from_now: at.map(|t| t.as_second() - now.as_second()),
    }
}

fn check_signature(alg: &str, signed: &str, signature: &str, a: &Args) -> (&'static str, Option<String>) {
    if alg.eq_ignore_ascii_case("none") || alg.is_empty() {
        return ("none", None);
    }
    let symmetric = alg.starts_with("HS");
    if if symmetric { a.secret.is_empty() } else { a.public_key.trim().is_empty() } {
        return ("unverified", None);
    }
    let Ok(sig) = URL_SAFE_NO_PAD_INDIFFERENT.decode(signature) else { return ("invalid", None) };
    let result = if symmetric {
        check_hmac(alg, signed.as_bytes(), &sig, a)
    } else {
        check_key(alg, signed.as_bytes(), &sig, &a.public_key)
    };
    match result {
        Ok(true) => ("valid", None),
        Ok(false) => ("invalid", None),
        Err(detail) => ("unverified", Some(detail)),
    }
}

type Checked = std::result::Result<bool, String>;

fn check_hmac(alg: &str, data: &[u8], sig: &[u8], a: &Args) -> Checked {
    let key = if a.secret_base64 {
        let clean: String = a.secret.split_whitespace().collect::<String>().replace('-', "+").replace('_', "/");
        STANDARD_NO_PAD_INDIFFERENT.decode(clean).map_err(|_| "the secret is not Base64".to_owned())?
    } else {
        a.secret.as_bytes().to_vec()
    };
    macro_rules! verify {
        ($d:ty) => {{
            let mut m = Hmac::<$d>::new_from_slice(&key).map_err(|e| e.to_string())?;
            m.update(data);
            Ok(m.verify_slice(sig).is_ok())
        }};
    }
    match alg {
        "HS256" => verify!(sha2::Sha256),
        "HS384" => verify!(sha2::Sha384),
        "HS512" => verify!(sha2::Sha512),
        _ => Err(format!("the algorithm {alg} is not supported")),
    }
}

fn check_key(alg: &str, data: &[u8], sig: &[u8], pem: &str) -> Checked {
    let pem = pem.trim();
    let bad_key = |e: String| format!("the public key does not fit {alg}: {e}");
    macro_rules! rsa_verify {
        ($scheme:ident, $d:ty) => {{
            let key = rsa::PublicKey::from_public_key_pem(pem)
                .or_else(|e| rsa::PublicKey::from_pkcs1_pem(pem).map_err(|_| e))
                .map_err(|e| bad_key(e.to_string()))?;
            let Ok(s) = rsa::$scheme::Signature::try_from(sig) else { return Ok(false) };
            Ok(rsa::$scheme::VerifyingKey::<$d>::new(key).verify(data, &s).is_ok())
        }};
    }
    macro_rules! ec_verify {
        ($curve:ident) => {{
            let key = $curve::ecdsa::VerifyingKey::from_public_key_pem(pem).map_err(|e| bad_key(e.to_string()))?;
            let Ok(s) = $curve::ecdsa::Signature::from_slice(sig) else { return Ok(false) };
            Ok(key.verify(data, &s).is_ok())
        }};
    }
    match alg {
        "RS256" => rsa_verify!(pkcs1v15, sha2::Sha256),
        "RS384" => rsa_verify!(pkcs1v15, sha2::Sha384),
        "RS512" => rsa_verify!(pkcs1v15, sha2::Sha512),
        "PS256" => rsa_verify!(pss, sha2::Sha256),
        "PS384" => rsa_verify!(pss, sha2::Sha384),
        "PS512" => rsa_verify!(pss, sha2::Sha512),
        "ES256" => ec_verify!(p256),
        "ES384" => ec_verify!(p384),
        "EdDSA" | "Ed25519" => {
            let key = ed25519_dalek::VerifyingKey::from_public_key_pem(pem).map_err(|e| bad_key(e.to_string()))?;
            let Ok(s) = ed25519_dalek::Signature::from_slice(sig) else { return Ok(false) };
            Ok(key.verify_strict(data, &s).is_ok())
        }
        _ => Err(format!("the algorithm {alg} is not supported")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{call, try_call};
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use rsa::pkcs8::EncodePublicKey;
    use rsa::signature::{SignatureEncoding, Signer};
    use serde_json::json;

    // The example token of jwt.io.
    const HS256: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyfQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";

    fn unsigned(alg: &str, payload: &str) -> String {
        let e = |s: &str| URL_SAFE_NO_PAD.encode(s);
        format!("{}.{}", e(&format!("{{\"alg\":\"{alg}\"}}")), e(payload))
    }

    #[test]
    fn hmac_states() {
        let ok = call("text.jwt", json!({"token": format!("Bearer {HS256}\n"), "secret": "your-256-bit-secret"}));
        assert_eq!((&ok["signature"], &ok["status"], &ok["algorithm"]), (&json!("valid"), &json!("no_expiry"), &json!("HS256")));
        assert_eq!(ok["claims"][2]["utc"], "2018-01-18T01:30:22Z");
        assert_eq!(ok["payload"]["name"], "John Doe");
        assert_eq!(call("text.jwt", json!({"token": HS256, "secret": "x"}))["signature"], "invalid");
        assert_eq!(call("text.jwt", json!({"token": HS256}))["signature"], "unverified");
        let b64 = call("text.jwt", json!({"token": HS256, "secret": "eW91ci0yNTYtYml0LXNlY3JldA==", "secret_base64": true}));
        assert_eq!(b64["signature"], "valid");
        let none = format!("{}.", unsigned("none", "{}"));
        assert_eq!(call("text.jwt", json!({"token": none, "secret": "x"}))["signature"], "none");
    }

    #[test]
    fn validity_window() {
        let env = xnz_core::Env::at(std::env::temp_dir());
        let ctx = CallCtx::standalone(&env);
        let now = Timestamp::from_second(1_000_000).unwrap();
        for (payload, want) in [
            (r#"{"exp":999999}"#, "expired"),
            (r#"{"exp":1000001}"#, "active"),
            (r#"{"exp":1000009,"nbf":1000001}"#, "not_yet_valid"),
            (r#"{"exp":999999.5}"#, "expired"),
            (r#"{"exp":"soon"}"#, "no_expiry"),
        ] {
            let args = Args {
                token: unsigned("HS256", payload) + ".x",
                secret: String::new(),
                secret_base64: false,
                public_key: String::new(),
            };
            assert_eq!(inspect(&ctx, args, now).unwrap().status, want, "{payload}");
        }
    }

    #[test]
    fn public_keys() {
        let check = |token: String, pem: &str| call("text.jwt", json!({"token": token, "public_key": pem}))["signature"].clone();
        let sign = |alg: &str, f: &dyn Fn(&[u8]) -> Vec<u8>| {
            let data = unsigned(alg, r#"{"a":1}"#);
            format!("{data}.{}", URL_SAFE_NO_PAD.encode(f(data.as_bytes())))
        };
        let ending = Default::default();

        let ed = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let ed_pem = ed.verifying_key().to_public_key_pem(ending).unwrap();
        let token = sign("EdDSA", &|d| ed.sign(d).to_bytes().to_vec());
        assert_eq!(check(token.clone(), &ed_pem), "valid");
        assert_eq!(check(token.replace("eyJhIjoxfQ", "eyJhIjoyfQ"), &ed_pem), "invalid");

        let ec = p256::ecdsa::SigningKey::from_slice(&[7; 32]).unwrap();
        let ec_pem = ec.verifying_key().to_public_key_pem(ending).unwrap();
        let token = sign("ES256", &|d| Signer::<p256::ecdsa::Signature>::sign(&ec, d).to_bytes().to_vec());
        assert_eq!(check(token.clone(), &ec_pem), "valid");
        let wrong_kind = call("text.jwt", json!({"token": token, "public_key": ed_pem}));
        assert_eq!(wrong_kind["signature"], "unverified");
        assert!(wrong_kind["signature_detail"].as_str().unwrap().contains("ES256"));

        let rsa_key = rsa::PrivateKey::new(&mut crate::random::secure(), 2048).unwrap();
        let rsa_pem = rsa_key.to_public_key().to_public_key_pem(ending).unwrap();
        let signer = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(rsa_key);
        let token = sign("RS256", &|d| signer.sign(d).to_vec());
        assert_eq!(check(token.clone(), &rsa_pem), "valid");
        assert_eq!(check(token.replace("eyJhIjoxfQ", "eyJhIjoyfQ"), &rsa_pem), "invalid");
    }

    #[test]
    fn a_public_key_is_never_used_as_a_secret() {
        let r = call("text.jwt", json!({"token": HS256, "public_key": "-----BEGIN PUBLIC KEY-----"}));
        assert_eq!(r["signature"], "unverified");
    }

    #[test]
    fn hostile_tokens() {
        for t in ["", "a.b", "a.b.c", "e30.e30", "e30.bm90IGpzb24.x", "é.é.é", "a.b.c.d.e"] {
            assert!(try_call("text.jwt", json!({"token": t})).is_err(), "{t}");
        }
        let odd = format!("{}.!!", unsigned("HS256", "[1]"));
        assert_eq!(call("text.jwt", json!({"token": odd, "secret": "x"}))["signature"], "invalid");
        let far = format!("{}.x", unsigned("HS256", r#"{"exp":99999999999999999}"#));
        assert_eq!(call("text.jwt", json!({"token": far}))["claims"][0]["utc"], Value::Null);
    }
}
