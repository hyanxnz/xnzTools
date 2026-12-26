//! Files as Base64 text and back.

use crate::fsx::{self, name_of};
use crate::rules::problem;
use base64::Engine;
use base64::alphabet::{STANDARD, URL_SAFE};
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig, general_purpose};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::{CallCtx, Error, ErrorCode, Result};

const LIMIT: u64 = 20_000_000;

pub fn call_encode(_: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        path: PathBuf,
        #[serde(default)]
        data_uri: bool,
    }
    let a: Args = serde_json::from_value(args)?;
    let f = fsx::open_named(&a.path)?;
    let size = f.metadata()?.len();
    if size > LIMIT {
        return Err(too_large());
    }
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(f, LIMIT + 1), &mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(too_large());
    }
    let mime = mime(&a.path, &bytes);
    let mut text = if a.data_uri { format!("data:{mime};base64,") } else { String::new() };
    general_purpose::STANDARD.encode_string(&bytes, &mut text);
    Ok(json!({ "text": text, "mime": mime, "size": bytes.len() }))
}

fn too_large() -> Error {
    Error::new(ErrorCode::TooLarge, format!("files up to {} MB", LIMIT / 1_000_000))
}

fn mime(path: &Path, bytes: &[u8]) -> &'static str {
    // Text formats have no signature to go by.
    match ext_of(path).as_str() {
        "svg" => "image/svg+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "ico" => "image/x-icon",
        _ => infer::get(bytes).map_or("application/octet-stream", |t| t.mime_type()),
    }
}

pub fn call_decode(_: &CallCtx, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        text: String,
        path: PathBuf,
    }
    let a: Args = serde_json::from_value(args)?;
    let bytes = decode(&a.text)?;
    if !a.path.is_absolute() {
        return Err(Error::input("not a full path"));
    }
    if let Some(why) = problem(&name_of(&a.path)) {
        return Err(Error::input(format!("`{}` cannot be a file name ({why})", name_of(&a.path))));
    }
    // `create_new` makes "does it exist" and "create it" one step, so nothing can be overwritten.
    let mut f = OpenOptions::new().write(true).create_new(true).open(fsx::exact(&a.path)).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => Error::input(format!("`{}` already exists", a.path.display())),
        _ => fsx::at(&a.path, e),
    })?;
    if let Err(e) = f.write_all(&bytes).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(fsx::exact(&a.path));
        return Err(fsx::at(&a.path, e));
    }
    let found = infer::get(&bytes);
    Ok(json!({
        "path": a.path,
        "size": bytes.len(),
        "mime": found.map(|t| t.mime_type()),
        "extension": found.map(|t| t.extension()),
    }))
}

/// Accepts data URIs, line breaks, the URL-safe alphabet and missing padding.
fn decode(text: &str) -> Result<Vec<u8>> {
    let text = text.trim();
    let body = match text.get(..5) {
        Some(p) if p.eq_ignore_ascii_case("data:") => {
            let (head, body) = text.split_once(',').ok_or_else(|| Error::input("a data URI needs a comma"))?;
            if !head.to_ascii_lowercase().ends_with(";base64") {
                return Err(Error::unsupported("this data URI is not Base64"));
            }
            body
        }
        _ => text,
    };
    let clean: Vec<u8> = body.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no text"));
    }
    if clean.len() as u64 > LIMIT * 4 / 3 + 4 {
        return Err(too_large());
    }
    let url_safe = clean.iter().any(|b| matches!(b, b'-' | b'_'));
    let config = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
    let engine = GeneralPurpose::new(if url_safe { &URL_SAFE } else { &STANDARD }, config);
    engine.decode(&clean).map_err(|e| Error::input(format!("not valid Base64: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_what_people_paste() {
        for t in [
            "b2zDoSE/Pz4+",
            "b2zD\r\noSE/ Pz4+",
            "data:text/plain;base64,b2zDoSE/Pz4+",
            "b2zDoSE_Pz4-",
            "  DATA:;BASE64,b2zDoSE/Pz4+\n",
        ] {
            assert_eq!(decode(t).unwrap(), "olá!??>>".as_bytes(), "{t}");
        }
        assert_eq!(decode("YQ").unwrap(), b"a");
        for bad in ["", "não é base64", "data:text/plain,abc", "data:abc", "YQ==YQ=="] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }
}
