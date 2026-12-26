//! `fonts.list`: the fonts installed on this computer, grouped by family.

use fontdb::{Database, FaceInfo, Language, Source, Style};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use xnz_core::{CallCtx, Result};

#[derive(Debug, Clone, Serialize)]
pub struct FontFamily {
    pub name: String,
    pub monospaced: bool,
    /// Has the accented letters of Portuguese, Spanish, French and German in every style.
    pub supports_latin: bool,
    /// Also has the letters of Polish, Czech, Turkish, Romanian and the like.
    pub supports_latin_ext: bool,
    pub styles: Vec<FontStyle>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FontStyle {
    pub weight: u16,
    pub italic: bool,
    /// CSS `font-stretch`, in percent.
    pub stretch: f32,
    pub monospaced: bool,
    pub postscript_name: String,
    pub path: PathBuf,
    /// Position inside a `.ttc` collection.
    pub index: u32,
    pub supports_latin: bool,
    pub supports_latin_ext: bool,
}

const LATIN: &str = "ÁÃÇÊÕÚáãçêõúàéíóôüñßäö";
const LATIN_EXT: &str = "ąćęłńśźżčďěňřšťůžğışőűăâîșț";

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    /// Reads the folders again, for a font installed while the app was open.
    refresh: bool,
}

static CACHE: Mutex<Option<Arc<Vec<FontFamily>>>> = Mutex::new(None);

pub fn call(_: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = if args.is_null() { Args::default() } else { serde_json::from_value(args)? };
    Ok(json!({ "families": *families(a.refresh) }))
}

pub fn families(refresh: bool) -> Arc<Vec<FontFamily>> {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    match &*cache {
        Some(list) if !refresh => list.clone(),
        _ => {
            let mut db = Database::new();
            db.load_system_fonts();
            cache.insert(Arc::new(collect(&db))).clone()
        }
    }
}

fn collect(db: &Database) -> Vec<FontFamily> {
    let faces: Vec<&FaceInfo> = db.faces().collect();
    // Checking coverage opens every font file; a few threads turn a second into a blink.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let styles: Vec<(String, FontStyle)> = std::thread::scope(|s| {
        let parts: Vec<_> = faces
            .chunks(faces.len().div_ceil(threads).max(1))
            .map(|part| s.spawn(move || part.iter().filter_map(|f| style(db, f)).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    let mut groups: BTreeMap<(String, String), Vec<FontStyle>> = BTreeMap::new();
    for (family, style) in styles {
        groups.entry((family.to_lowercase(), family)).or_default().push(style);
    }
    let mut out: Vec<FontFamily> = groups
        .into_iter()
        .map(|((_, name), mut styles)| {
            styles.sort_by(|a, b| {
                (a.weight, a.italic).cmp(&(b.weight, b.italic)).then(a.stretch.total_cmp(&b.stretch)).then(a.path.cmp(&b.path))
            });
            // The same style can be installed for the user and for everyone.
            styles.dedup_by(|a, b| a.postscript_name == b.postscript_name && a.weight == b.weight && a.italic == b.italic);
            FontFamily {
                name,
                monospaced: styles.iter().all(|s| s.monospaced),
                supports_latin: styles.iter().all(|s| s.supports_latin),
                supports_latin_ext: styles.iter().all(|s| s.supports_latin_ext),
                styles,
            }
        })
        .collect();
    out.sort_by_cached_key(|f| f.name.to_lowercase());
    out
}

fn style(db: &Database, f: &FaceInfo) -> Option<(String, FontStyle)> {
    let path = match &f.source {
        Source::File(p) | Source::SharedFile(p, _) => p.clone(),
        Source::Binary(_) => return None,
    };
    // The English name is what CSS and other programs expect.
    let name = f.families.iter().find(|n| n.1 == Language::English_UnitedStates).or(f.families.first())?.0.trim().to_string();
    // Leading dots and at-signs mark fonts the system hides (vertical variants, UI internals).
    if name.is_empty() || name.starts_with(['.', '@']) {
        return None;
    }
    let (latin, ext) = db
        .with_face_data(f.id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let has = |letters: &str| letters.chars().all(|c| face.glyph_index(c).is_some_and(|g| g.0 != 0));
            Some((has(LATIN), has(LATIN_EXT)))
        })
        .flatten()
        .unwrap_or_default();
    let style = FontStyle {
        weight: f.weight.0,
        italic: f.style != Style::Normal,
        stretch: percent(f.stretch),
        monospaced: f.monospaced,
        postscript_name: f.post_script_name.clone(),
        path,
        index: f.index,
        supports_latin: latin,
        supports_latin_ext: latin && ext,
    };
    Some((name, style))
}

fn percent(s: fontdb::Stretch) -> f32 {
    use fontdb::Stretch::*;
    match s {
        UltraCondensed => 50.0,
        ExtraCondensed => 62.5,
        Condensed => 75.0,
        SemiCondensed => 87.5,
        Normal => 100.0,
        SemiExpanded => 112.5,
        Expanded => 125.0,
        ExtraExpanded => 150.0,
        UltraExpanded => 200.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn finds_the_fonts_every_windows_has() {
        let list = families(false);
        let get = |name: &str| list.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name} missing"));
        let arial = get("Arial");
        assert!(arial.supports_latin && arial.supports_latin_ext && !arial.monospaced);
        let mut shapes: Vec<_> = arial.styles.iter().map(|s| (s.weight, s.italic)).collect();
        shapes.dedup();
        assert!([(400, false), (400, true), (700, false), (700, true)].iter().all(|s| shapes.contains(s)));
        assert!(get("Consolas").monospaced);
        assert!(!get("Webdings").supports_latin);
        assert!(list.is_sorted_by_key(|f| f.name.to_lowercase()));
        assert!(list.iter().flat_map(|f| &f.styles).all(|s| s.path.is_file()));
        assert!(Arc::ptr_eq(&list, &families(false)), "the second call must come from the cache");
        assert_eq!(families(true).len(), list.len());
    }

    #[test]
    fn unreadable_fonts_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ação.ttf"), b"\0\x01\0\0 not a font").unwrap();
        std::fs::write(dir.path().join("empty.otf"), b"").unwrap();
        let mut db = Database::new();
        db.load_fonts_dir(dir.path());
        assert!(collect(&db).is_empty());
    }
}
