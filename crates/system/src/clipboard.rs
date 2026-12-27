//! `clipboard.*`: files and images, which a web view cannot reach on its own.

use image::{DynamicImage, ImageDecoder, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xnz_core::{CallCtx, Env, Error, ErrorCode, Registry, Result};

const MAX_TEXT: usize = 5_000_000;
/// Pasted images are working copies; a day is plenty.
const KEEP_IMAGES: Duration = Duration::from_secs(24 * 3600);

pub fn register(r: &mut Registry) {
    r.call("clipboard.read", call_read);
    r.call("clipboard.write_files", call_write_files);
    r.call("clipboard.write_image", call_write_image);
}

#[derive(Debug, Default, Serialize)]
pub struct Clipboard {
    pub files: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub has_image: bool,
    /// A PNG saved in the app's own folder; only when asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_path: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct ReadArgs {
    /// Saves a copied image to disk. Off by default: looking at the clipboard should leave no trace.
    image: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesArg {
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArg {
    path: PathBuf,
}

fn call_read(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: ReadArgs = if args.is_null() { ReadArgs::default() } else { serde_json::from_value(args)? };
    Ok(serde_json::to_value(read(ctx.env, a.image)?)?)
}

fn call_write_files(_: &CallCtx, args: Value) -> Result<Value> {
    let a: FilesArg = serde_json::from_value(args)?;
    write_files(&a.paths)?;
    Ok(json!({ "files": a.paths.len() }))
}

fn call_write_image(_: &CallCtx, args: Value) -> Result<Value> {
    let a: ImageArg = serde_json::from_value(args)?;
    let img = image::ImageReader::open(&a.path)?.with_guessed_format()?.decode().map_err(Error::corrupt)?.into_rgba8();
    write_image(&img)?;
    Ok(json!({ "width": img.width(), "height": img.height() }))
}

pub fn read(env: &Env, save_image: bool) -> Result<Clipboard> {
    let raw = sys::read(save_image)?;
    // Files copied in Explorer may come with a preview; the files are what the user meant.
    let has_image = raw.has_image && raw.files.is_empty();
    if !save_image || !has_image {
        return Ok(Clipboard { files: raw.files, text: raw.text, has_image, image_path: None });
    }
    let dir = env.data_dir.join("clipboard");
    clean(&dir);
    let png = match (raw.png, raw.dib) {
        (Some(png), _) if image::load_from_memory_with_format(&png, ImageFormat::Png).is_ok() => Some(png),
        (_, Some(dib)) => Some(encode_png(&decode_dib(&dib)?)?),
        _ => None,
    };
    let image_path = png.map(|bytes| save(&dir, &bytes)).transpose()?;
    Ok(Clipboard { files: raw.files, text: raw.text, has_image, image_path })
}

/// Replaces the clipboard with plain text.
pub fn write_text(text: &str) -> Result<()> {
    sys::write_text(text)
}

pub fn write_files(paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no files to copy"));
    }
    let full = paths
        .iter()
        .map(|p| {
            std::fs::metadata(p)?;
            Ok(std::path::absolute(p)?)
        })
        .collect::<Result<Vec<_>>>()?;
    sys::write_files(&full)
}

pub fn write_image(img: &RgbaImage) -> Result<()> {
    sys::write_image(&encode_png(img)?, &encode_dib(img))
}

fn save(dir: &Path, png: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = dir.join(format!("clipboard-{stamp}.png"));
    std::fs::write(&path, png)?;
    Ok(path)
}

fn clean(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with("clipboard-");
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if ours && age.is_some_and(|a| a > KEEP_IMAGES) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(vec![]);
    img.write_to(&mut out, ImageFormat::Png).map_err(Error::internal)?;
    Ok(out.into_inner())
}

/// Where the pixels start in a bitmap that comes without a file header to say so.
fn pixel_offset(dib: &[u8]) -> Option<usize> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let header = u32_at(0)? as usize;
    if header == 12 {
        let bits = u16::from_le_bytes(dib.get(10..12)?.try_into().ok()?);
        return Some(12 + if bits <= 8 { 3 << bits } else { 0 });
    }
    let bits = u32_at(12)? >> 16;
    let (compression, colors) = (u32_at(16)?, u32_at(32)? as usize);
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        // Larger headers hold the masks themselves, but some programs repeat them after the header.
        (108 | 124, 3) if dib.get(header..header + 12)? == &dib[40..52] => 12,
        _ => 0,
    };
    let palette = if bits <= 8 && colors == 0 { 1 << bits } else { colors.min(256) };
    Some(header + masks + palette * 4)
}

fn decode_dib(dib: &[u8]) -> Result<RgbaImage> {
    let offset = pixel_offset(dib).ok_or_else(|| Error::corrupt("incomplete bitmap"))? as u32 + 14;
    let mut file = Vec::with_capacity(dib.len() + 14);
    file.extend(b"BM");
    file.extend((dib.len() as u32 + 14).to_le_bytes());
    file.extend([0; 4]);
    file.extend(offset.to_le_bytes());
    file.extend(dib);
    let decoder = image::codecs::bmp::BmpDecoder::new(Cursor::new(file)).map_err(Error::corrupt)?;
    // The size comes from whatever program filled the clipboard.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(2 << 30);
    limits.reserve(decoder.total_bytes()).map_err(Error::corrupt)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(Error::corrupt)?.into_rgba8();
    // Many programs leave the fourth byte at zero, which would read as fully transparent.
    if img.pixels().all(|p| p.0[3] == 0) {
        img.pixels_mut().for_each(|p| p.0[3] = 255);
    }
    Ok(img)
}

/// A `BITMAPV5HEADER` followed by bottom-up BGRA rows, which every Windows program can paste.
fn encode_dib(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let size = w as usize * h as usize * 4;
    let mut out = Vec::with_capacity(124 + size);
    let mut u32s = |values: &[u32]| values.iter().for_each(|v| out.extend(v.to_le_bytes()));
    // size, width, height, planes + bit count, BI_BITFIELDS, image size, resolution x2, colors x2, masks RGBA
    u32s(&[124, w, h, 1 | 32 << 16, 3, size as u32, 2835, 2835, 0, 0, 0xff0000, 0xff00, 0xff, 0xff00_0000]);
    u32s(&[0x7352_4742]); // LCS_sRGB
    u32s(&[0; 12]); // endpoints and gamma, unused for sRGB
    u32s(&[4, 0, 0, 0]); // LCS_GM_IMAGES, no embedded profile
    for row in img.rows().rev() {
        out.extend(row.flat_map(|p| [p.0[2], p.0[1], p.0[0], p.0[3]]));
    }
    out
}

#[derive(Default)]
struct Raw {
    files: Vec<PathBuf>,
    text: Option<String>,
    has_image: bool,
    png: Option<Vec<u8>>,
    dib: Option<Vec<u8>>,
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::win::error;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    use windows::core::w;

    const MAX_FILES: u32 = 100_000;

    struct Open;
    impl Open {
        fn new() -> Result<Self> {
            // Another program may hold the clipboard for a moment, typically a clipboard manager.
            for attempt in 0..20 {
                if attempt > 0 {
                    std::thread::sleep(Duration::from_millis(15));
                }
                // SAFETY: closed by Drop on this same thread.
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Ok(Self);
                }
            }
            Err(Error::new(ErrorCode::PermissionDenied, "another program is using the clipboard"))
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: opened by `new`.
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn id(f: CLIPBOARD_FORMAT) -> u32 {
        f.0.into()
    }

    fn png_format() -> u32 {
        // SAFETY: a constant, null-terminated name.
        unsafe { RegisterClipboardFormatW(w!("PNG")) }
    }

    fn bytes(_: &Open, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the handle stays valid while the clipboard is open, and the lock spans the copy.
        unsafe {
            IsClipboardFormatAvailable(format).ok()?;
            let h = HGLOBAL(GetClipboardData(format).ok()?.0);
            let p = GlobalLock(h);
            if p.is_null() {
                return None;
            }
            let out = std::slice::from_raw_parts(p.cast::<u8>(), GlobalSize(h)).to_vec();
            let _ = GlobalUnlock(h);
            Some(out)
        }
    }

    pub fn read(with_image: bool) -> Result<Raw> {
        let open = Open::new()?;
        let mut raw = Raw::default();
        // SAFETY: as in `bytes`; the buffer passed to DragQueryFileW has the length it asked for.
        unsafe {
            if IsClipboardFormatAvailable(id(CF_HDROP)).is_ok()
                && let Ok(h) = GetClipboardData(id(CF_HDROP))
            {
                let drop = HDROP(h.0);
                for i in 0..DragQueryFileW(drop, u32::MAX, None).min(MAX_FILES) {
                    let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    raw.files.push(OsString::from_wide(&buf[..n.min(buf.len())]).into());
                }
            }
        }
        raw.text = bytes(&open, id(CF_UNICODETEXT)).map(|b| {
            let units = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).take(MAX_TEXT);
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        });
        // SAFETY: only asks which formats are there.
        raw.has_image =
            [png_format(), id(CF_DIB), id(CF_DIBV5)].iter().any(|f| unsafe { IsClipboardFormatAvailable(*f) }.is_ok());
        if with_image && raw.files.is_empty() {
            raw.png = bytes(&open, png_format());
            raw.dib = bytes(&open, id(CF_DIBV5)).or_else(|| bytes(&open, id(CF_DIB)));
        }
        Ok(raw)
    }

    fn put(_: &Open, format: u32, data: &[u8]) -> Result<()> {
        // SAFETY: the block is as large as `data`; once SetClipboardData succeeds it belongs to the system.
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).map_err(error)?;
            let p = GlobalLock(h);
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(Error::internal("out of memory for the clipboard"));
            }
            p.cast::<u8>().copy_from_nonoverlapping(data.as_ptr(), data.len());
            let _ = GlobalUnlock(h);
            if let Err(e) = SetClipboardData(format, Some(HANDLE(h.0))) {
                let _ = GlobalFree(Some(h));
                return Err(error(e));
            }
        }
        Ok(())
    }

    pub fn write_text(text: &str) -> Result<()> {
        // Windows programs expect CRLF; a null would end the text early.
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n").replace('\0', "");
        let data: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let open = Open::new()?;
        unsafe { EmptyClipboard() }.map_err(error)?;
        put(&open, id(CF_UNICODETEXT), &data)
    }

    pub fn write_files(paths: &[PathBuf]) -> Result<()> {
        // DROPFILES: offset of the list, a point and a flag we do not use, and "names are UTF-16".
        let mut data: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        for p in paths {
            data.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
        }
        data.extend([0, 0]);
        let open = Open::new()?;
        unsafe { EmptyClipboard() }.map_err(error)?;
        put(&open, id(CF_HDROP), &data)?;
        // Without this, some programs treat the paste as a move.
        let effect = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
        put(&open, effect, &1u32.to_le_bytes())
    }

    pub fn write_image(png: &[u8], dib: &[u8]) -> Result<()> {
        let open = Open::new()?;
        unsafe { EmptyClipboard() }.map_err(error)?;
        // PNG first: programs that understand it keep the transparency intact.
        put(&open, png_format(), png)?;
        put(&open, id(CF_DIBV5), dib)
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    fn no<T>() -> Result<T> {
        Err(Error::unsupported("the clipboard is only available on Windows for now"))
    }
    pub fn read(_: bool) -> Result<Raw> {
        no()
    }
    pub fn write_text(_: &str) -> Result<()> {
        no()
    }
    pub fn write_files(_: &[PathBuf]) -> Result<()> {
        no()
    }
    pub fn write_image(_: &[u8], _: &[u8]) -> Result<()> {
        no()
    }
}

/// The clipboard itself is tested in `tests/clipboard.rs`, away from the user's.
#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn sample() -> RgbaImage {
        RgbaImage::from_fn(5, 3, |x, y| Rgba([x as u8 * 50, y as u8 * 100, 200, if x == 0 { 0 } else { 128 }]))
    }

    #[test]
    fn bitmaps_survive_the_round_trip() {
        assert_eq!(decode_dib(&encode_dib(&sample())).unwrap(), sample());
    }

    #[test]
    fn masks_repeated_after_the_header_are_skipped() {
        let mut dib = encode_dib(&sample());
        let masks = dib[40..52].to_vec();
        dib.splice(124..124, masks);
        assert_eq!(decode_dib(&dib).unwrap(), sample());
    }

    #[test]
    fn classic_bitmaps() {
        // 2x1, 24 bits: blue, red, and two bytes of row padding.
        let mut dib: Vec<u8> = [40u32, 2, 1, 1 | 24 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        dib.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        let img = decode_dib(&dib).unwrap();
        assert_eq!((img.get_pixel(0, 0).0, img.get_pixel(1, 0).0), ([0, 0, 255, 255], [255, 0, 0, 255]));
        // 8x1, one bit per pixel, with a palette of white and green.
        let mut dib: Vec<u8> =
            [40u32, 8, 1, 1 | 1 << 16, 0, 0, 0, 0, 2, 0, 0xffffff, 0x00ff00].iter().flat_map(|v| v.to_le_bytes()).collect();
        dib.extend([0b1000_0000, 0, 0, 0]);
        let img = decode_dib(&dib).unwrap();
        assert_eq!((img.get_pixel(0, 0).0, img.get_pixel(7, 0).0), ([0, 255, 0, 255], [255; 4]));
    }

    #[test]
    fn empty_alpha_means_opaque() {
        let mut img = sample();
        img.pixels_mut().for_each(|p| p.0[3] = 0);
        assert!(decode_dib(&encode_dib(&img)).unwrap().pixels().all(|p| p.0[3] == 255));
    }

    #[test]
    fn hostile_bitmaps_are_errors() {
        let dib = encode_dib(&sample());
        for cut in [0, 3, 39, 123, 130] {
            assert_eq!(decode_dib(&dib[..cut]).unwrap_err().code, ErrorCode::Corrupt, "{cut}");
        }
        let mut huge = dib.clone();
        huge[4..12].copy_from_slice(&[0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0x7f]);
        assert!(decode_dib(&huge).is_err());
        // Small enough for the format, far too large for the memory of most computers.
        huge[4..12].copy_from_slice(&[0x40, 0x9c, 0, 0, 0x40, 0x9c, 0, 0]);
        let e = decode_dib(&huge).unwrap_err();
        assert!(e.detail.contains("limit"), "{e}");
    }

    #[test]
    fn old_images_are_cleaned_and_other_files_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = SystemTime::now() - KEEP_IMAGES * 2;
        for name in ["clipboard-1.png", "clipboard-2.png", "mine.png"] {
            let f = std::fs::File::create(dir.path().join(name)).unwrap();
            if name != "clipboard-2.png" {
                f.set_modified(old).unwrap();
            }
        }
        clean(dir.path());
        let mut left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["clipboard-2.png", "mine.png"]);
    }
}
