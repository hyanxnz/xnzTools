//! File-name hygiene. Everything that ends up on disk goes through here.

use std::path::{Path, PathBuf};

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Turns arbitrary text into a single safe path component, valid on Windows, Linux and macOS.
pub fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    while s.ends_with(['.', ' ']) {
        s.pop();
    }
    let s = s.trim_start().to_string();
    let base = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let s = if RESERVED.contains(&base.as_str()) { format!("_{s}") } else { s };
    let s = truncate(&s, 240);
    if s.is_empty() { "_".into() } else { s }
}

/// NTFS limits a component to 255 UTF-16 units. Keeps the extension when shortening.
fn truncate(s: &str, max: usize) -> String {
    if s.encode_utf16().count() <= max {
        return s.into();
    }
    let (stem, ext) = match s.rsplit_once('.') {
        Some((a, b)) if b.len() <= 10 && !a.is_empty() => (a, format!(".{b}")),
        _ => (s, String::new()),
    };
    let room = max - ext.encode_utf16().count();
    let mut out = String::new();
    let mut used = 0;
    for c in stem.chars() {
        used += c.len_utf16();
        if used > room {
            break;
        }
        out.push(c);
    }
    out + &ext
}

/// File stem as text. Handles `archive.tar.gz` as `archive`.
pub fn stem_of(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match stem.to_ascii_lowercase().strip_suffix(".tar") {
        Some(_) => stem[..stem.len() - 4].into(),
        None => stem,
    }
}

/// `photo.png` → `photo (2).png` → `photo (3).png`, until `taken` says no.
pub fn next_free(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(path) {
        return path.into();
    }
    let (stem, ext) = if path.is_dir() {
        (path.file_name().unwrap_or_default().to_string_lossy().into_owned(), String::new())
    } else {
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        (path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), ext)
    };
    (2u32..).map(|n| path.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !taken(p)).expect("u32 range")
}

/// Case-insensitive on Windows, where `A.png` and `a.PNG` are the same file.
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

pub fn path_key(p: &Path) -> String {
    let s = dunce::simplified(p).to_string_lossy();
    if cfg!(windows) { s.replace('/', "\\").to_lowercase() } else { s.into_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_hostile_names() {
        assert_eq!(sanitize("a/b\\c:d"), "a_b_c_d");
        assert_eq!(sanitize("../../etc"), ".._.._etc");
        assert_eq!(sanitize("con.txt"), "_con.txt");
        assert_eq!(sanitize("name. . "), "name");
        assert_eq!(sanitize(""), "_");
        assert_eq!(sanitize("São João 🎉.png"), "São João 🎉.png");
        let long = sanitize(&format!("{}.jpeg", "é".repeat(400)));
        assert!(long.ends_with(".jpeg") && long.encode_utf16().count() <= 240);
    }

    #[test]
    fn numbers_conflicts() {
        let taken = ["x.png", "x (2).png"];
        let got = next_free(Path::new("x.png"), |p| taken.contains(&p.to_str().unwrap()));
        assert_eq!(got, PathBuf::from("x (3).png"));
    }

    #[test]
    fn stems() {
        assert_eq!(stem_of(Path::new("a/b.tar.gz")), "b");
        assert_eq!(stem_of(Path::new("a/v1.2.png")), "v1.2");
    }
}
