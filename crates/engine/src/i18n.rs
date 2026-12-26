//! Locale files embedded in the binary, for the CLI and for tests. The desktop UI loads the same
//! files on its side.

use std::collections::HashMap;
use std::sync::LazyLock;

pub type Dict = HashMap<String, String>;

macro_rules! locale {
    ($lang:literal: $($file:literal),+ $(,)?) => {
        [$(($file, include_str!(concat!("../../../locales/", $lang, "/", $file, ".json")))),+]
    };
}

const EN: [(&str, &str); 12] =
    locale!("en": "common", "ui", "image", "media", "pdf", "files", "text", "system", "catalog", "guides", "screens", "cli");
const PT: [(&str, &str); 12] =
    locale!("pt-BR": "common", "ui", "image", "media", "pdf", "files", "text", "system", "catalog", "guides", "screens", "cli");

fn merge(files: &[(&str, &str)]) -> Dict {
    let mut all = Dict::new();
    for (name, json) in files {
        let part: Dict = serde_json::from_str(json).unwrap_or_else(|e| panic!("locale file {name}: {e}"));
        all.extend(part);
    }
    all
}

static DICTS: LazyLock<[Dict; 2]> = LazyLock::new(|| [merge(&PT), merge(&EN)]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    En,
}

impl Lang {
    /// From a BCP 47 tag such as `pt-BR` or `en-US`. Anything that isn't Portuguese gets English.
    pub fn from_tag(tag: &str) -> Self {
        if tag.to_ascii_lowercase().starts_with("pt") { Self::PtBr } else { Self::En }
    }
    pub fn dict(self) -> &'static Dict {
        &DICTS[self as usize]
    }
    pub fn get(self, key: &str) -> Option<&'static str> {
        self.dict().get(key).map(String::as_str)
    }
    /// The text, or the key itself when it is missing.
    pub fn text(self, key: &str) -> &str
    where
        Self: 'static,
    {
        match self.get(key) {
            Some(s) => s,
            // Leaking is fine: a missing key is a bug that tests catch, and there are finitely many.
            None => Box::leak(key.to_owned().into_boxed_str()),
        }
    }
    pub fn param(self, tool: &str, key: &str) -> &'static str {
        self.get(&format!("{tool}.p.{key}")).or_else(|| self.get(&format!("p.{key}"))).unwrap_or("")
    }
    pub fn option(self, tool: &str, key: &str, opt: &str) -> Option<&'static str> {
        self.get(&format!("{tool}.o.{key}.{opt}")).or_else(|| self.get(&format!("o.{opt}")))
    }
}
