//! Windows Imaging Component: opens what the Rust decoders cannot (HEIC, AVIF, JPEG XL, camera RAW) with
//! whatever codecs Windows has installed. HEIC and AVIF need the free extensions from the Microsoft Store.

use crate::color;
use crate::decode::{MAX_PIXELS, Picture, Source, check_size};
use crate::format::Format;
use crate::{heif, resize};
use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};
use windows::Win32::Foundation::{
    WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{HRESULT, Interface, w};
use xnz_core::{Error, Result};

/// "No decoder for this stream", reported by the HEIF codec when the HEVC or AV1 extension is missing.
const MF_E_TOPO_CODEC_NOT_FOUND: HRESULT = HRESULT(0xC00D_5212_u32 as i32);

/// COM for the current thread. If someone already initialized it (in any mode) it is theirs to end.
struct Com {
    ours: bool,
}

impl Com {
    fn start() -> Self {
        // SAFETY: plain per-thread initialization, balanced in `drop` when it succeeded.
        Self { ours: unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.ours {
            // SAFETY: matches the successful CoInitializeEx in `start`, on the same thread.
            unsafe { CoUninitialize() }
        }
    }
}

/// Decodes the main image or, given `thumbnail`, an embedded preview at least that large if there is one.
pub fn decode(src: &Source, thumbnail: Option<u32>) -> Result<Picture> {
    let _com = Com::start();
    // SAFETY: every interface is created, used and released on this thread while COM is up; `src.bytes`
    // outlives the stream that borrows it.
    let (mut img, icc, orientation) = unsafe { decode_frame(&src.bytes, thumbnail) }.map_err(|e| explain(&e, src.format))??;
    img.apply_orientation(orientation);
    if matches!(src.format, Format::Avif | Format::Heic)
        && let Some(bytes) = heif::alpha_as_main(&src.bytes)
    {
        // SAFETY: as above, with `bytes` outliving the call.
        let (mut mask, _, orientation) = unsafe { decode_frame(&bytes, None) }.map_err(|e| explain(&e, src.format))??;
        mask.apply_orientation(orientation);
        let mask = resize::exact(&mask, img.width(), img.height())?.into_luma8();
        let mut full = img.into_rgba8();
        full.pixels_mut().zip(mask.pixels()).for_each(|(p, a)| p.0[3] = a.0[0]);
        img = full.into();
    }
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(&src.bytes[..]))
        .ok()
        .map(|e| e.buf().to_vec())
        .filter(|_| src.format != Format::Raw);
    Ok(Picture { img, icc: color::useful_icc(icc), exif })
}

/// Displayed size of the main image, without decoding it.
pub fn dimensions(src: &Source) -> Result<(u32, u32)> {
    let _com = Com::start();
    // SAFETY: as in `decode`.
    let read = || unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(&src.bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        Ok((size(&frame.cast()?)?, orientation(&frame)))
    };
    let ((w, h), o) = read().map_err(|e: windows::core::Error| explain(&e, src.format))?;
    Ok(if crate::info::swaps_sides(o) { (h, w) } else { (w, h) })
}

type Frame = (DynamicImage, Option<Vec<u8>>, Orientation);

unsafe fn decode_frame(bytes: &[u8], thumbnail: Option<u32>) -> windows::core::Result<Result<Frame>> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let preview = thumbnail.and_then(|px| preview(&decoder, &frame, px));
        let bitmap: IWICBitmapSource = match preview {
            Some(p) => p,
            None => frame.cast()?,
        };
        let (w, h) = size(&bitmap)?;
        if let Err(e) = check_size(w, h) {
            return Ok(Err(e));
        }
        let rgba = factory.CreateFormatConverter()?;
        rgba.Initialize(&bitmap, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        debug_assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        rgba.CopyPixels(std::ptr::null(), w * 4, &mut buf)?;
        let img = RgbaImage::from_raw(w, h, buf).map(DynamicImage::from).unwrap_or_default();
        let img = if img.as_bytes().as_chunks::<4>().0.iter().all(|p| p[3] == 255) { img.into_rgb8().into() } else { img };
        Ok(Ok((img, profile(&factory, &frame), orientation(&frame))))
    }
}

unsafe fn size(b: &IWICBitmapSource) -> windows::core::Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    unsafe { b.GetSize(&mut w, &mut h)? };
    Ok((w, h))
}

/// RAW files carry full-size JPEG previews that open in a fraction of the time developing them takes.
unsafe fn preview(decoder: &IWICBitmapDecoder, frame: &IWICBitmapFrameDecode, px: u32) -> Option<IWICBitmapSource> {
    unsafe {
        let big_enough = |b: &IWICBitmapSource| size(b).is_ok_and(|(w, h)| w.max(h) >= px);
        frame.GetThumbnail().ok().filter(big_enough).or_else(|| decoder.GetPreview().ok().filter(big_enough))
    }
}

unsafe fn profile(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<Vec<u8>> {
    unsafe {
        let mut contexts = [Some(factory.CreateColorContext().ok()?)];
        let mut found = 0;
        frame.GetColorContexts(&mut contexts, &mut found).ok()?;
        let ctx = contexts[0].as_ref().filter(|_| found > 0)?;
        if ctx.GetType().ok()? != WICColorContextProfile {
            return None;
        }
        let mut len = 0;
        let _ = ctx.GetProfileBytes(&mut [], &mut len);
        if len == 0 || len > 8 << 20 {
            return None;
        }
        let mut icc = vec![0; len as usize];
        ctx.GetProfileBytes(&mut icc, &mut len).ok()?;
        Some(icc)
    }
}

unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> Orientation {
    unsafe {
        let mut value = PROPVARIANT::default();
        frame
            .GetMetadataQueryReader()
            .and_then(|r| r.GetMetadataByName(w!("System.Photo.Orientation"), &mut value))
            .ok()
            .and_then(|()| u16::try_from(&value).ok())
            .and_then(|v| Orientation::from_exif(v.min(255) as u8))
            .unwrap_or(Orientation::NoTransforms)
    }
}

fn explain(e: &windows::core::Error, format: Format) -> Error {
    let missing = [
        WINCODEC_ERR_COMPONENTNOTFOUND,
        WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
        WINCODEC_ERR_COMPONENTINITIALIZEFAILURE,
        MF_E_TOPO_CODEC_NOT_FOUND,
    ];
    if missing.contains(&e.code()) {
        return Error::unsupported(format!("Windows has no {} codec installed for this file ({e})", format.label()));
    }
    Error::corrupt(format!("{}: {e}", format.label()))
}

/// Writes a HEIC with the system encoder, or `None` where Windows has none. Only tests need this.
#[cfg(test)]
pub fn encode_heic(img: &image::RgbImage) -> Option<Vec<u8>> {
    let _com = Com::start();
    let (w, h) = img.dimensions();
    let bgr: Vec<u8> = img.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0]]).collect();
    let file = tempfile::Builder::new().suffix(".heic").tempfile().ok()?.into_temp_path();
    // SAFETY: as in `decode`; `bgr` holds h rows of w * 3 bytes.
    let write = || unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&windows::core::HSTRING::from(file.as_os_str()), 0xC000_0000)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatHeif, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let source = factory.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat24bppBGR, w * 3, &bgr)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    };
    write().inspect_err(|e| println!("no HEIC encoder: {e}")).ok()?;
    std::fs::read(&file).ok()
}
