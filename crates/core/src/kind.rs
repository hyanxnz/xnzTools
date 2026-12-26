use serde::{Deserialize, Serialize};
use std::path::Path;

/// Coarse file families used to match files with tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Image,
    Svg,
    Video,
    Audio,
    Pdf,
    Archive,
    Subtitle,
    Font,
    Text,
    Folder,
    /// As a tool's `accepts`, matches every file. As a detected kind, means "unknown".
    Any,
}

const TABLE: &[(FileKind, &[&str])] = &[
    (
        FileKind::Image,
        &[
            "png", "apng", "jpg", "jpeg", "jpe", "jfif", "webp", "avif", "gif", "bmp", "dib", "tif", "tiff", "ico", "tga", "qoi",
            "ppm", "pgm", "pbm", "pnm", "hdr", "heic", "heif", "jxl", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf",
        ],
    ),
    (FileKind::Svg, &["svg", "svgz"]),
    (
        FileKind::Video,
        &["mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "vob"],
    ),
    (FileKind::Audio, &["mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "wma", "aiff", "aif", "amr", "ac3", "mka"]),
    (FileKind::Pdf, &["pdf"]),
    (FileKind::Archive, &["zip", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst"]),
    (FileKind::Subtitle, &["srt", "vtt", "ass", "ssa"]),
    (FileKind::Font, &["ttf", "otf", "ttc", "woff", "woff2"]),
    (
        FileKind::Text,
        &[
            "txt", "md", "markdown", "json", "jsonc", "json5", "ndjson", "xml", "yaml", "yml", "toml", "csv", "tsv", "ini",
            "cfg", "conf", "env", "log", "html", "htm", "css", "scss", "js", "mjs", "cjs", "jsx", "tsx", "rs", "py", "go",
            "java", "kt", "c", "h", "cpp", "hpp", "cs", "rb", "php", "sh", "ps1", "bat", "sql", "lua", "swift",
        ],
    ),
];

impl FileKind {
    pub fn from_ext(ext: &str) -> Self {
        let ext = ext.to_ascii_lowercase();
        TABLE.iter().find(|(_, exts)| exts.contains(&ext.as_str())).map_or(Self::Any, |(k, _)| *k)
    }

    /// Detects by extension, falling back to magic bytes when the extension is missing or unknown.
    pub fn detect(path: &Path) -> Self {
        if path.is_dir() {
            return Self::Folder;
        }
        match Self::from_ext(&ext_of(path)) {
            Self::Any => sniff(path),
            k => k,
        }
    }

    pub fn accepts(self, actual: FileKind) -> bool {
        self == actual || (self == Self::Any && actual != Self::Folder)
    }

    pub fn extensions(self) -> &'static [&'static str] {
        TABLE.iter().find(|(k, _)| *k == self).map_or(&[], |(_, e)| e)
    }
}

/// Lowercase extension without the dot, or an empty string.
pub fn ext_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn sniff(path: &Path) -> FileKind {
    use std::io::Read;
    let mut buf = [0u8; 512];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    let b = &buf[..n];
    let at = |i: usize, s: &[u8]| b.len() >= i + s.len() && &b[i..i + s.len()] == s;
    match () {
        () if at(0, b"\x89PNG") || at(0, b"\xff\xd8\xff") || at(0, b"GIF8") || at(0, b"BM") || at(0, b"qoif") => FileKind::Image,
        () if at(0, b"RIFF") && at(8, b"WEBP") => FileKind::Image,
        () if at(0, b"RIFF") && at(8, b"WAVE") => FileKind::Audio,
        () if at(0, b"%PDF") => FileKind::Pdf,
        () if at(0, b"PK\x03\x04") || at(0, b"7z\xbc\xaf") || at(0, b"\x1f\x8b") => FileKind::Archive,
        () if at(4, b"ftypavif") || at(4, b"ftypheic") => FileKind::Image,
        () if at(4, b"ftypM4A") => FileKind::Audio,
        () if at(4, b"ftyp") || at(0, b"\x1a\x45\xdf\xa3") => FileKind::Video,
        () if at(0, b"ID3") || at(0, b"fLaC") || at(0, b"OggS") => FileKind::Audio,
        () if n > 0 && !b.contains(&0) && std::str::from_utf8(&b[..n.saturating_sub(4)]).is_ok() => FileKind::Text,
        () => FileKind::Any,
    }
}
