use image::ImageFormat;
use std::path::Path;
use xnz_core::kind::ext_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Jpeg,
    Png,
    WebP,
    Avif,
    Gif,
    Bmp,
    Tiff,
    Ico,
    Qoi,
    Tga,
    Pnm,
    Hdr,
    Heic,
    Jxl,
    Raw,
}

const RAW_EXTS: &[&str] = &["dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf"];

impl Format {
    /// Content decides; the extension only settles formats without a reliable signature. Camera RAW files
    /// are TIFF containers, so there the extension has to come first.
    pub fn detect(head: &[u8], path: &Path) -> Option<Self> {
        let ext = ext_of(path);
        if RAW_EXTS.contains(&ext.as_str()) {
            return Some(Self::Raw);
        }
        Self::sniff(head).or_else(|| Self::from_ext(&ext))
    }

    fn sniff(b: &[u8]) -> Option<Self> {
        let brand = b.get(4..8) == Some(b"ftyp".as_slice());
        Some(match b {
            [0xff, 0xd8, 0xff, ..] => Self::Jpeg,
            [0x89, b'P', b'N', b'G', ..] => Self::Png,
            [b'G', b'I', b'F', b'8', ..] => Self::Gif,
            [b'B', b'M', ..] => Self::Bmp,
            [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] | [b'I', b'I', 43, 0, ..] | [b'M', b'M', 0, 43, ..] => Self::Tiff,
            [b'q', b'o', b'i', b'f', ..] => Self::Qoi,
            [0, 0, 1 | 2, 0, ..] => Self::Ico,
            [b'P', b'1'..=b'7', b'\n' | b'\r' | b' ' | b'\t' | b'#', ..] => Self::Pnm,
            [0xff, 0x0a, ..] | [0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', ..] => Self::Jxl,
            _ if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP".as_slice()) => Self::WebP,
            _ if b.starts_with(b"#?RADIANCE") || b.starts_with(b"#?RGBE") => Self::Hdr,
            _ if brand => match b.get(8..12)? {
                b"avif" | b"avis" => Self::Avif,
                b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"hevm" | b"hevs" => Self::Heic,
                // `mif1` only promises "some HEIF image"; the compatible brands say which codec.
                b"mif1" | b"msf1" if b.windows(4).take(64).any(|w| w == b"avif") => Self::Avif,
                b"mif1" | b"msf1" => Self::Heic,
                _ => return None,
            },
            _ => return None,
        })
    }

    pub fn from_ext(ext: &str) -> Option<Self> {
        Some(match ext {
            "jpg" | "jpeg" | "jpe" | "jfif" => Self::Jpeg,
            "png" | "apng" => Self::Png,
            "webp" => Self::WebP,
            "avif" => Self::Avif,
            "gif" => Self::Gif,
            "bmp" | "dib" => Self::Bmp,
            "tif" | "tiff" => Self::Tiff,
            "ico" => Self::Ico,
            "qoi" => Self::Qoi,
            "tga" => Self::Tga,
            "ppm" | "pgm" | "pbm" | "pnm" => Self::Pnm,
            "hdr" => Self::Hdr,
            "heic" | "heif" => Self::Heic,
            "jxl" => Self::Jxl,
            e if RAW_EXTS.contains(&e) => Self::Raw,
            _ => return None,
        })
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Avif => "avif",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Ico => "ico",
            Self::Qoi => "qoi",
            Self::Tga => "tga",
            Self::Pnm => "ppm",
            Self::Hdr => "hdr",
            Self::Heic => "heic",
            Self::Jxl => "jxl",
            Self::Raw => "raw",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::WebP => "WebP",
            Self::Avif => "AVIF",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Ico => "ICO",
            Self::Qoi => "QOI",
            Self::Tga => "TGA",
            Self::Pnm => "PNM",
            Self::Hdr => "Radiance HDR",
            Self::Heic => "HEIC",
            Self::Jxl => "JPEG XL",
            Self::Raw => "camera RAW",
        }
    }

    /// The `image` crate's decoder for this format, when it has one.
    pub fn native(self) -> Option<ImageFormat> {
        Some(match self {
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Png => ImageFormat::Png,
            Self::WebP => ImageFormat::WebP,
            Self::Gif => ImageFormat::Gif,
            Self::Bmp => ImageFormat::Bmp,
            Self::Tiff => ImageFormat::Tiff,
            Self::Ico => ImageFormat::Ico,
            Self::Qoi => ImageFormat::Qoi,
            Self::Tga => ImageFormat::Tga,
            Self::Pnm => ImageFormat::Pnm,
            Self::Hdr => ImageFormat::Hdr,
            Self::Avif | Self::Heic | Self::Jxl | Self::Raw => return None,
        })
    }

    /// What to save as when a tool keeps the input's format: itself if we can write it, else the closest
    /// format every program opens.
    pub fn writable(self, has_alpha: bool) -> Self {
        match self {
            Self::Heic | Self::Raw | Self::Hdr | Self::Jxl if !has_alpha => Self::Jpeg,
            Self::Heic | Self::Raw | Self::Hdr | Self::Jxl | Self::Pnm | Self::Ico => Self::Png,
            f => f,
        }
    }

    pub fn supports_alpha(self) -> bool {
        !matches!(self, Self::Jpeg | Self::Bmp | Self::Pnm | Self::Hdr)
    }

    pub fn embeds_icc(self) -> bool {
        matches!(self, Self::Jpeg | Self::Png | Self::WebP | Self::Tiff)
    }

    /// Largest side the container can describe.
    pub fn max_side(self) -> u32 {
        match self {
            Self::WebP => 16_383,
            Self::Jpeg => 65_500,
            Self::Gif | Self::Tga => 65_535,
            Self::Ico => 256,
            Self::Avif => 65_535,
            _ => u32::MAX,
        }
    }
}
