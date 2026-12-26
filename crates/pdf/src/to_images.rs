//! Pages as images, and the images inside pages.

use crate::codec::set_png_dpi;
use crate::view::{self, MAX_SIDE, Visitor, pixel_size, stream_id, walk};
use hayro::RenderCache;
use hayro::hayro_interpret::{Image, ImageData, InterpreterCache, LumaData, RasterImage, kurbo::Affine};
use hayro::hayro_syntax::{Filter, Pdf};
use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, GrayAlphaImage, GrayImage, ImageEncoder, RgbImage, RgbaImage};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use xnz_core::{
    Category, Cost, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec,
};

/// A page this large at 600 dpi is a poster; the resolution is lowered beyond it.
const MAX_PIXELS: f64 = 150e6;

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.to_images", Category::Pdf, &[FileKind::Pdf], Produces::Kind(FileKind::Image))
            .cost(Cost::Heavy)
            .params(vec![
                Param::select("format", &["png", "jpg", "webp"], "png"),
                Param::int("dpi", 72, 600, 150).unit("dpi"),
                Param::int("quality", 1, 100, 90).when("format", &["jpg"]),
                Param::pages("pages"),
                Param::password("password").advanced(),
            ]),
        to_images,
    );
    r.each(
        ToolSpec::each("pdf.extract_images", Category::Pdf, &[FileKind::Pdf], Produces::Kind(FileKind::Image)).params(vec![
            Param::pages("pages"),
            Param::int("min_size", 1, 2000, 16).unit("px").advanced(),
            Param::password("password").advanced(),
        ]),
        extract_images,
    );
}

fn to_images(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let pdf = view::load(input, p.opt_str("password"))?;
    let pages = p.pages("pages", pdf.pages().len())?;
    let format = p.str("format");
    let digits = pdf.pages().len().to_string().len();
    let paths: Vec<PathBuf> = if let [_] = pages[..] {
        vec![ctx.output(format)]
    } else {
        let dir = ctx.output_dir("")?;
        let mut taken = HashSet::new();
        let name = |index: &usize| {
            // A page asked for twice is written twice.
            let base = format!("{}-{:0digits$}", ctx.name(), index + 1);
            let name =
                (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} ({n})") }).find(|n| taken.insert(n.clone()));
            dir.join(xnz_core::names::sanitize(&format!("{}.{format}", name.unwrap_or(base))))
        };
        pages.iter().map(name).collect()
    };

    // One thread per page, each holding its own font cache. Not `rayon`: a worker waiting for
    // memory there could pick up another page that waits as well.
    let (next, done, reduced) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || -> Result<()> {
        let cache = RenderCache::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let (Some(index), Some(path)) = (pages.get(i), paths.get(i)) else { return Ok(()) };
            ctx.check()?;
            if write_page(ctx, &pdf, &cache, *index, path, p)? {
                reduced.fetch_add(1, Ordering::Relaxed);
            }
            ctx.step(done.fetch_add(1, Ordering::Relaxed) + 1, pages.len())?;
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(pages.len()).min(16);
    std::thread::scope(|s| {
        let workers: Vec<_> =
            (0..threads).map(|_| s.spawn(|| work().inspect_err(|_| next.store(usize::MAX / 2, Ordering::Relaxed)))).collect();
        workers.into_iter().try_for_each(|w| w.join().unwrap_or_else(|_| Err(Error::internal("a page could not be drawn"))))
    })?;
    let outcome = Outcome::files(paths);
    Ok(if reduced.into_inner() > 0 { outcome.with_note(Note::new("resolution_reduced")) } else { outcome })
}

/// Returns whether the resolution had to be lowered.
fn write_page<'a>(ctx: &Ctx, pdf: &'a Pdf, cache: &RenderCache<'a>, index: usize, path: &Path, p: &Params) -> Result<bool> {
    let page = view::page(pdf, index)?;
    let (w, h) = page.render_dimensions();
    let (w, h) = (f64::from(w), f64::from(h));
    let wanted = p.f64("dpi") / 72.0;
    let scale = wanted.min((MAX_PIXELS / (w * h)).sqrt()).min(f64::from(MAX_SIDE) / w.max(h));
    let (width, height) = pixel_size(page, scale as f32);
    let _memory = ctx.reserve(u64::from(width) * u64::from(height) * 12);
    let image = view::render(page, cache, scale as f32)?;
    let dpi = scale * 72.0;
    let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
    let (width, height) = rgb.dimensions();
    let mut out = vec![];
    let color = image::ExtendedColorType::Rgb8;
    match p.str("format") {
        "jpg" => {
            let mut encoder = JpegEncoder::new_with_quality(&mut out, p.int("quality").clamp(1, 100) as u8);
            encoder.set_pixel_density(PixelDensity::dpi(dpi.round() as u16));
            encoder.write_image(&rgb, width, height, color)
        }
        "webp" => WebPEncoder::new_lossless(&mut out).write_image(&rgb, width, height, color),
        _ => PngEncoder::new(&mut out).write_image(&rgb, width, height, color),
    }
    .map_err(Error::internal)?;
    if p.str("format") == "png" {
        set_png_dpi(&mut out, dpi);
    }
    std::fs::write(path, out)?;
    Ok(scale < wanted * 0.999)
}

fn extract_images(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let pdf = view::load(input, p.opt_str("password"))?;
    let pages = p.pages("pages", pdf.pages().len())?;
    let cache = InterpreterCache::new();
    let mut extractor = Extractor {
        ctx,
        dir: None,
        min: p.u32("min_size"),
        visited: HashSet::new(),
        contents: HashSet::new(),
        outputs: vec![],
        failed: None,
    };
    for (i, &index) in pages.iter().enumerate() {
        ctx.step(i, pages.len())?;
        walk(view::page(&pdf, index)?, &cache, &mut extractor)?;
        if let Some(e) = extractor.failed.take() {
            return Err(e);
        }
    }
    if extractor.outputs.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "the PDF has no embedded images"));
    }
    Ok(Outcome::files(extractor.outputs))
}

struct Extractor<'c, 'e> {
    ctx: &'c Ctx<'e>,
    dir: Option<PathBuf>,
    min: u32,
    visited: HashSet<lopdf::ObjectId>,
    contents: HashSet<u64>,
    outputs: Vec<PathBuf>,
    failed: Option<Error>,
}

impl<'a> Visitor<'a> for Extractor<'_, '_> {
    fn image(&mut self, image: &Image<'a, '_>, _: Affine) {
        if self.failed.is_some() || image.width() < self.min || image.height() < self.min {
            return;
        }
        let stream = match image {
            Image::Raster(i) => i.stream(),
            Image::Stencil(i) => i.stream(),
        };
        if stream_id(stream).is_some_and(|id| !self.visited.insert(id)) {
            return;
        }
        let result = self.ctx.check().and_then(|()| {
            let _memory = self.ctx.reserve(u64::from(image.width()) * u64::from(image.height()) * 10);
            match picture(image)? {
                Some((data, ext)) => self.write(&data, ext),
                None => Ok(()),
            }
        });
        self.failed = result.err();
    }
}

impl Extractor<'_, '_> {
    fn write(&mut self, data: &[u8], ext: &str) -> Result<()> {
        let mut hasher = DefaultHasher::new();
        data.hash(&mut hasher);
        if !self.contents.insert(hasher.finish()) {
            return Ok(());
        }
        let dir = match &self.dir {
            Some(dir) => dir.clone(),
            None => self.dir.insert(self.ctx.output_dir("")?).clone(),
        };
        let name = format!("{}-{:03}.{ext}", self.ctx.name(), self.outputs.len() + 1);
        let path = dir.join(xnz_core::names::sanitize(&name));
        std::fs::write(&path, data)?;
        self.outputs.push(path);
        Ok(())
    }
}

/// File contents and extension for an image; `None` when it cannot be decoded.
fn picture(image: &Image) -> Result<Option<(Vec<u8>, &'static str)>> {
    match image {
        Image::Raster(raster) => {
            let dict = raster.stream().dict();
            let plain = !["SMask", "Mask", "Decode"].iter().any(|k| dict.contains_key(k));
            if plain && raster.stream().filters()[..] == [Filter::DctDecode] {
                return Ok(Some((raster.stream().raw_data().into_owned(), "jpg")));
            }
            decoded(raster).map(png).transpose()
        }
        Image::Stencil(stencil) => {
            let mut pixels = None;
            stencil.with_stencil(
                |mask, _| {
                    // Opaque where the page is painted: show that as black on white.
                    let ink = mask.data.iter().map(|v| 255 - v).collect();
                    pixels = GrayImage::from_raw(mask.width, mask.height, ink).map(DynamicImage::ImageLuma8);
                },
                None,
            );
            pixels.map(png).transpose()
        }
    }
}

fn png(image: DynamicImage) -> Result<(Vec<u8>, &'static str)> {
    let mut out = vec![];
    image.write_with_encoder(PngEncoder::new(&mut out)).map_err(Error::internal)?;
    Ok((out, "png"))
}

fn decoded(raster: &RasterImage) -> Option<DynamicImage> {
    let mut out = None;
    raster.with_rgba(
        |color, alpha| {
            let (w, h) = (color.width(), color.height());
            let Some(alpha) = alpha.and_then(|a| fit(a, w, h)) else {
                out = match color {
                    ImageData::Rgb(c) => RgbImage::from_raw(w, h, c.data).map(DynamicImage::ImageRgb8),
                    ImageData::Luma(c) => GrayImage::from_raw(w, h, c.data).map(DynamicImage::ImageLuma8),
                };
                return;
            };
            out = match color {
                ImageData::Rgb(c) => {
                    let pixels =
                        c.data.as_chunks::<3>().0.iter().zip(alpha.pixels()).flat_map(|(c, a)| [c[0], c[1], c[2], a.0[0]]);
                    RgbaImage::from_raw(w, h, pixels.collect()).map(DynamicImage::ImageRgba8)
                }
                ImageData::Luma(c) => {
                    let pixels = c.data.iter().zip(alpha.pixels()).flat_map(|(c, a)| [*c, a.0[0]]);
                    GrayAlphaImage::from_raw(w, h, pixels.collect()).map(DynamicImage::ImageLumaA8)
                }
            };
        },
        None,
    );
    out
}

/// Masks may have a resolution of their own.
fn fit(mask: LumaData, width: u32, height: u32) -> Option<GrayImage> {
    let mask = GrayImage::from_raw(mask.width, mask.height, mask.data)?;
    if mask.dimensions() == (width, height) {
        return Some(mask);
    }
    Some(image::imageops::resize(&mask, width, height, image::imageops::FilterType::Triangle))
}
