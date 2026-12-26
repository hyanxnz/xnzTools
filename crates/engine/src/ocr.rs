//! Text recognition over images and scanned PDFs, using the engine that ships with Windows.

use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use xnz_core::{
    CallCtx, Category, Cost, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec,
};
use xnz_pdf::TextSpan;

const LANGUAGES: &[&str] = &["auto", "pt-BR", "en-US", "es-ES", "fr-FR", "de-DE", "it-IT"];
/// Long side of a rendered page. Around 200 dpi on A4, where the recognizer stops improving.
const PAGE_PX: u32 = 2400;

pub fn register(r: &mut Registry) {
    let language = || Param::select("language", LANGUAGES, "auto");
    r.each(
        ToolSpec::each("image.ocr", Category::Image, &[FileKind::Image], Produces::Kind(FileKind::Text))
            .own_screen()
            .cost(Cost::Heavy)
            .params(vec![language()]),
        image,
    );
    r.each(
        ToolSpec::each("pdf.ocr", Category::Pdf, &[FileKind::Pdf], Produces::Same)
            .suffix("-ocr")
            .cost(Cost::Heavy)
            .params(vec![language(), Param::pages("pages")]),
        pdf,
    );
    r.call("ocr.image", call);
}

fn tag(language: &str) -> Option<&str> {
    Some(language).filter(|l| *l != "auto" && !l.is_empty())
}

#[derive(Deserialize)]
struct Args {
    path: PathBuf,
    #[serde(default)]
    language: String,
}

fn call(_: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let page = xnz_system::ocr(&xnz_image::decode_rgba(&a.path)?, tag(&a.language))?;
    Ok(serde_json::to_value(page)?)
}

fn image(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let img = xnz_image::decode_rgba(input)?;
    ctx.check()?;
    let text = xnz_system::ocr(&img, tag(p.str("language")))?.text();
    if text.trim().is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no text was found in this image"));
    }
    let out = ctx.output("txt");
    std::fs::write(&out, text)?;
    Ok(Outcome::file(out))
}

fn pdf(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let sizes = xnz_pdf::page_sizes(input, None)?;
    let wanted = p.pages("pages", sizes.len())?;
    let mut found = vec![];
    for (done, &index) in wanted.iter().enumerate() {
        ctx.step(done, wanted.len())?;
        let img = xnz_pdf::render_page(input, None, index, PAGE_PX)?;
        let (w, h, _) = sizes[index];
        let scale = (f64::from(w) / f64::from(img.width().max(1)), f64::from(h) / f64::from(img.height().max(1)));
        let page = xnz_system::ocr(&img, tag(p.str("language")))?;
        let spans: Vec<TextSpan> = page
            .lines
            .into_iter()
            .flat_map(|l| l.words)
            .map(|w| TextSpan {
                text: w.text,
                x: f64::from(w.x) * scale.0,
                y: f64::from(w.y) * scale.1,
                width: f64::from(w.w) * scale.0,
                height: f64::from(w.h) * scale.1,
            })
            .collect();
        if !spans.is_empty() {
            found.push((index, spans));
        }
    }
    if found.is_empty() {
        return Err(Error::new(ErrorCode::NothingToDo, "no text was found on these pages"));
    }
    let out = ctx.output("pdf");
    xnz_pdf::add_text_layer(input, &out, &found)?;
    Ok(Outcome::file(out))
}
