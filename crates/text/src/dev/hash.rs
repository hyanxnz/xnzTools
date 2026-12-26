use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.hash", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::text("hmac_key", ""),
            Param::select("encoding", &["hex", "hex_upper", "base64"], "hex").advanced(),
        ]),
        run,
    );
}

fn digest<D: sha2::Digest>(data: &[u8]) -> Vec<u8> {
    D::digest(data).to_vec()
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.is_empty() {
        return Ok(TextOut::default());
    }
    let data = input.as_bytes();
    // Not trimmed: spaces are part of a key.
    let key = p.str("hmac_key").as_bytes();
    let sums: Vec<(&'static str, Vec<u8>)> = if key.is_empty() {
        vec![
            ("md5", digest::<md5::Md5>(data)),
            ("sha1", digest::<sha1::Sha1>(data)),
            ("sha256", digest::<sha2::Sha256>(data)),
            ("sha512", digest::<sha2::Sha512>(data)),
            ("blake3", blake3::hash(data).as_bytes().to_vec()),
            ("crc32", crc32fast::hash(data).to_be_bytes().to_vec()),
        ]
    } else {
        macro_rules! hmac {
            ($d:ty) => {{
                let mut m = Hmac::<$d>::new_from_slice(key).map_err(xnz_core::Error::internal)?;
                m.update(data);
                m.finalize().into_bytes().to_vec()
            }};
        }
        vec![
            ("hmac_md5", hmac!(md5::Md5)),
            ("hmac_sha1", hmac!(sha1::Sha1)),
            ("hmac_sha256", hmac!(sha2::Sha256)),
            ("hmac_sha512", hmac!(sha2::Sha512)),
        ]
    };
    let show = |b: &[u8]| -> String {
        match p.str("encoding") {
            "base64" => base64::engine::general_purpose::STANDARD.encode(b),
            "hex_upper" => b.iter().map(|x| format!("{x:02X}")).collect(),
            _ => b.iter().map(|x| format!("{x:02x}")).collect(),
        }
    };
    let out = sums.into_iter().fold(TextOut::default(), |out, (k, v)| out.fact(k, show(&v)));
    Ok(out.fact("bytes", data.len()))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn known_digests() {
        let out = run("dev.hash", "abc", json!({}));
        for (k, v) in [
            ("md5", "900150983cd24fb0d6963f7d28e17f72"),
            ("sha1", "a9993e364706816aba3e25717850c26c9cd0d89d"),
            ("sha256", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            ("blake3", "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"),
            ("crc32", "352441c2"),
        ] {
            assert_eq!(fact(&out, k), v);
        }
        assert!(fact(&out, "sha512").starts_with("ddaf35a193617aba"));
        assert_eq!(fact(&run("dev.hash", "abc", json!({"encoding": "base64"})), "sha1"), "qZk+NkcGgWq6PiVxeFDCbJzQ2J0=");
    }

    #[test]
    fn known_hmac() {
        let out = run("dev.hash", "what do ya want for nothing?", json!({"hmac_key": "Jefe"}));
        assert_eq!(fact(&out, "hmac_sha256"), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(fact(&out, "hmac_md5"), "750c783e6ab0b503eaa86e310a5db738");
    }

    #[test]
    fn unicode_is_hashed_as_utf8() {
        assert_eq!(fact(&run("dev.hash", "ç", json!({})), "bytes"), "2");
        assert!(run("dev.hash", "", json!({})).facts.is_empty());
    }
}
