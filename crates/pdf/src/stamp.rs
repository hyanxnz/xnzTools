//! Drawing on top of (or behind) existing pages: watermarks and page numbers.

use crate::doc::{Pdf, as_dict, deref, flate, get_array, get_dict, get_int, get_name, numbers, rect, rect_object};
use crate::font::{Font, win_ansi};
use crate::geometry::{MM, Matrix, PageBox, operands, page_rect};
use hayro::hayro_syntax::content::UntypedIter;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;
use xnz_core::{Category, Ctx, Error, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

/// Height of capitals relative to the font size.
const CAP: f64 = 0.72;
/// More copies than this per page are a sign of a tiny size on a huge page, not of intent.
const MAX_TILES: f64 = 2_000.0;

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.watermark", Category::Pdf, &[FileKind::Pdf], Produces::Same)
            .suffix("-watermark")
            .live_preview()
            .params(vec![
                Param::text("text", "").required(),
                Param::select("position", &["center", "tile", "corners"], "center"),
                Param::int("opacity", 1, 100, 30).unit("%"),
                Param::color("color", "#808080"),
                Param::int("angle", -180, 180, 45).unit("°").when("position", &["center", "tile"]),
                Param::int("size", 0, 500, 0).unit("pt"),
                Param::pages("pages"),
                Param::select("layer", &["over", "behind"], "over").advanced(),
                Param::password("password").advanced(),
            ]),
        watermark,
    );
    r.each(
        ToolSpec::each("pdf.page_numbers", Category::Pdf, &[FileKind::Pdf], Produces::Same)
            .suffix("-numbered")
            .live_preview()
            .params(vec![
                Param::text("format", "{n}").required(),
                Param::select("position", &["top_left", "top", "top_right", "bottom_left", "bottom", "bottom_right"], "bottom"),
                Param::int("first_number", 0, 1_000_000, 1),
                Param::bool("skip_first", false),
                Param::int("size", 4, 72, 10).unit("pt").advanced(),
                Param::int("margin", 0, 100, 10).unit("mm").advanced(),
                Param::color("color", "#000000").advanced(),
                Param::password("password").advanced(),
            ]),
        page_numbers,
    );
}

fn encode(key: &str, text: &str) -> Result<Vec<u8>> {
    win_ansi(text).map_err(|c| Error::param(key, format!("`{c}` is not available; only Latin letters and symbols can be used")))
}

/// Text placed on a page in display coordinates; the matrix positions its baseline start.
struct Line<'a> {
    text: &'a [u8],
    at: Matrix,
}

struct Style {
    font: ObjectId,
    /// Graphics state holding the opacity.
    opacity: Option<ObjectId>,
    size: f64,
    color: [u8; 4],
}

/// A transparent sheet the size of the page with `lines` drawn on it.
fn sheet(doc: &mut Document, (w, h): (f64, f64), style: &Style, lines: &[Line]) -> ObjectId {
    let mut content = String::new();
    if style.opacity.is_some() {
        content.push_str("/G gs ");
    }
    let [r, g, b, _] = style.color.map(|c| f64::from(c) / 255.0);
    // Writing to a String cannot fail.
    let _ = writeln!(content, "{}rg BT /F {}Tf", operands(&[r, g, b]), operands(&[style.size]));
    for line in lines {
        let _ = write!(content, "{}Tm <", operands(&line.at.0));
        for byte in line.text {
            let _ = write!(content, "{byte:02x}");
        }
        content.push_str("> Tj\n");
    }
    content.push_str("ET");

    let mut resources = Dictionary::new();
    let mut fonts = Dictionary::new();
    fonts.set("F", style.font);
    resources.set("Font", fonts);
    if let Some(id) = style.opacity {
        let mut states = Dictionary::new();
        states.set("G", id);
        resources.set("ExtGState", states);
    }
    doc.add_object(flate(form_dict(page_rect(w, h), resources), content.into_bytes()))
}

pub fn form_dict(bbox: Object, resources: Dictionary) -> Dictionary {
    let mut dict = Dictionary::new();
    dict.set("Type", "XObject");
    dict.set("Subtype", "Form");
    dict.set("BBox", bbox);
    dict.set("Resources", resources);
    dict
}

/// Draws `form`, laid out in display coordinates, over or behind the content of a page.
pub fn place(pdf: &mut Pdf, index: usize, form: ObjectId, behind: bool) -> Result<()> {
    let page = pdf.page(index)?;
    let display = PageBox::of(&pdf.doc, page).display_to_page();
    let existing: Vec<Object> = match page.get(b"Contents") {
        Ok(Object::Reference(id)) => match pdf.doc.get_object(*id) {
            Ok(Object::Array(a)) => a.clone(),
            Ok(_) => vec![Object::Reference(*id)],
            Err(_) => vec![],
        },
        Ok(Object::Array(a)) => a.clone(),
        _ => vec![],
    };
    let mut resources = get_dict(&pdf.doc, page, b"Resources").cloned().unwrap_or_default();
    let mut xobjects = get_dict(&pdf.doc, &resources, b"XObject").cloned().unwrap_or_default();
    let name = (1..).map(|n| format!("Xnz{n}")).find(|n| !xobjects.has(n.as_bytes())).unwrap_or_default();
    xobjects.set(name.as_bytes(), form);
    resources.set("XObject", xobjects);

    let draw = format!("q {}cm /{name} Do Q", operands(&display.0));
    let contents = if behind {
        let first = pdf.doc.add_object(flate(Dictionary::new(), draw.into_bytes()));
        [vec![first.into()], existing].concat()
    } else {
        // The page may leave its coordinate system changed, and even states unclosed.
        let close = "Q ".repeat(open_states(&pdf.content(index)?) + 1);
        let before = pdf.doc.add_object(flate(Dictionary::new(), b"q".to_vec()));
        let after = pdf.doc.add_object(flate(Dictionary::new(), format!("\n{close}{draw}").into_bytes()));
        [vec![before.into()], existing, vec![after.into()]].concat()
    };
    let page = pdf.page_mut(index)?;
    page.set("Resources", resources);
    page.set("Contents", contents);
    Ok(())
}

/// How many `q` operators are never matched by a `Q`.
fn open_states(content: &[u8]) -> usize {
    let mut depth = 0usize;
    let mut operations = UntypedIter::new(content);
    while let Some(op) = operations.next() {
        match &**op.operator {
            b"q" => depth += 1,
            b"Q" => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth.min(10_000)
}

fn watermark(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let text = encode("text", p.str("text").trim())?;
    let mut pdf = Pdf::input(ctx, input, p)?;
    let pages = p.pages("pages", pdf.pages.len())?;
    let font = Font::Bold;
    let font_id = font.add(&mut pdf.doc);
    let opacity = p.f64("opacity") / 100.0;
    let state = (opacity < 1.0).then(|| {
        let mut state = Dictionary::new();
        state.set("Type", "ExtGState");
        state.set("ca", opacity);
        pdf.doc.add_object(state)
    });
    let angle = p.f64("angle");
    let unit = font.width(&text);

    // Pages of the same size share one sheet.
    let mut sheets: HashMap<(i64, i64), ObjectId> = HashMap::new();
    for (i, &index) in pages.iter().enumerate() {
        ctx.step(i, pages.len())?;
        let (w, h) = PageBox::of(&pdf.doc, pdf.page(index)?).size();
        let key = ((w * 10.0) as i64, (h * 10.0) as i64);
        let form = match sheets.get(&key) {
            Some(id) => *id,
            None => {
                let chosen = p.f64("size");
                let (size, places) = match p.str("position") {
                    "tile" => tiled(w, h, unit, angle, chosen),
                    "corners" => corners(w, h, unit, chosen),
                    _ => centered(w, h, unit, angle, chosen),
                };
                let style = Style { font: font_id, opacity: state, size, color: p.rgba("color") };
                let lines: Vec<_> = places.into_iter().map(|at| Line { text: &text, at }).collect();
                let id = sheet(&mut pdf.doc, (w, h), &style, &lines);
                sheets.insert(key, id);
                id
            }
        };
        place(&mut pdf, index, form, p.str("layer") == "behind")?;
    }
    pdf.deliver(ctx)
}

// Each layout returns the font size and the matrix of every copy. `unit` is the text width at size 1
// and `size` is 0 for automatic.

fn centered(w: f64, h: f64, unit: f64, angle: f64, size: f64) -> (f64, Vec<Matrix>) {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let fitting = (0.85 * w / (unit * cos + CAP * sin)).min(0.85 * h / (unit * sin + CAP * cos)).min(w.min(h) / 4.0);
    let size = if size > 0.0 { size } else { fitting.max(4.0) };
    let middle = Matrix::translate(-unit * size / 2.0, -CAP * size / 2.0);
    (size, vec![middle.then(Matrix::rotate(angle)).then(Matrix::translate(w / 2.0, h / 2.0))])
}

fn tiled(w: f64, h: f64, unit: f64, angle: f64, size: f64) -> (f64, Vec<Matrix>) {
    let size = if size > 0.0 { size } else { (w.min(h) / 24.0).clamp(8.0, 40.0) };
    let turned = Matrix::rotate(angle).then(Matrix::translate(w / 2.0, h / 2.0));
    let Some(back) = turned.invert() else { return (size, vec![]) };
    let [x0, y0, x1, y1] = back.bounds([0.0, 0.0, w, h]);
    let (mut dx, mut dy) = (unit * size + 3.0 * size, 5.0 * size);
    let crowding = (((x1 - x0) / dx + 2.0) * ((y1 - y0) / dy + 2.0) / MAX_TILES).sqrt().max(1.0);
    (dx, dy) = (dx * crowding, dy * crowding);
    let mut places = vec![];
    let rows = ((y1 - y0) / dy).ceil() as i64;
    for row in 0..=rows {
        // Every other row is shifted, so no straight strip of the page stays free of text.
        let shift = if row % 2 == 0 { 0.0 } else { -dx / 2.0 };
        let mut x = x0 + shift;
        while x < x1 {
            places.push(Matrix::translate(x, y0 + row as f64 * dy).then(turned));
            x += dx;
        }
    }
    (size, places)
}

fn corners(w: f64, h: f64, unit: f64, size: f64) -> (f64, Vec<Matrix>) {
    let size = if size > 0.0 { size } else { (w.min(h) / 40.0).clamp(8.0, 40.0) };
    let margin = size * 1.5;
    let (right, top) = (w - margin - unit * size, h - margin - CAP * size);
    let places = [(margin, margin), (right, margin), (margin, top), (right, top)];
    (size, places.map(|(x, y)| Matrix::translate(x, y)).to_vec())
}

fn page_numbers(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let format = p.str("format").trim();
    if !format.contains("{n}") {
        return Err(Error::param("format", "must contain {n}"));
    }
    encode("format", format)?;
    let mut pdf = Pdf::input(ctx, input, p)?;
    let total = pdf.pages.len();
    let first = p.u64("first_number");
    let last = (first + total as u64).saturating_sub(1);
    let font = Font::Regular;
    let style = Style { font: font.add(&mut pdf.doc), opacity: None, size: p.f64("size"), color: p.rgba("color") };
    let margin = p.f64("margin") * MM;
    let (row, column) = match p.str("position") {
        "top" => ("top", ""),
        "bottom" => ("bottom", ""),
        other => other.split_once('_').unwrap_or(("bottom", "")),
    };
    for index in usize::from(p.bool("skip_first"))..total {
        ctx.step(index, total)?;
        let number = first + index as u64;
        let text = encode("format", &format.replace("{n}", &number.to_string()).replace("{total}", &last.to_string()))?;
        let (w, h) = PageBox::of(&pdf.doc, pdf.page(index)?).size();
        let width = font.width(&text) * style.size;
        let x = match column {
            "left" => margin,
            "right" => w - margin - width,
            _ => (w - width) / 2.0,
        };
        let y = if row == "top" { h - margin - CAP * style.size } else { margin };
        let form = sheet(&mut pdf.doc, (w, h), &style, &[Line { text: &text, at: Matrix::translate(x, y) }]);
        place(&mut pdf, index, form, false)?;
    }
    pdf.deliver(ctx)
}

/// Appends the pictures of a page's annotations (form fields, stamps, notes) to its content, so they
/// survive when the page is turned into an image or a form. Returns the drawing operators and the
/// XObjects they use.
pub fn flatten_annotations(doc: &Document, page: &Dictionary, prefix: &str) -> (String, Vec<(String, ObjectId)>) {
    const HIDDEN: i64 = 1 << 1;
    const NO_VIEW: i64 = 1 << 5;
    let mut content = String::new();
    let mut used = vec![];
    for annot in get_array(doc, page, b"Annots").unwrap_or_default() {
        let Some(annot) = as_dict(deref(doc, annot)) else { continue };
        let skipped = matches!(get_name(doc, annot, b"Subtype"), Some(b"Popup" | b"Link"));
        if skipped || get_int(doc, annot, b"F").unwrap_or(0) & (HIDDEN | NO_VIEW) != 0 {
            continue;
        }
        let Some(target) = rect(doc, annot, b"Rect") else { continue };
        let Some(normal) = get_dict(doc, annot, b"AP").and_then(|ap| ap.get(b"N").ok()) else { continue };
        // Either the picture itself or a dictionary with one picture per state.
        let picture = match deref(doc, normal) {
            Object::Dictionary(states) => {
                let state = get_name(doc, annot, b"AS").unwrap_or(b"Off");
                states.get(state).ok()
            }
            _ => Some(normal),
        };
        let Some(Ok((Some(id), Object::Stream(form)))) = picture.map(|o| doc.dereference(o)) else { continue };
        let matrix = get_array(doc, &form.dict, b"Matrix").and_then(|m| numbers(doc, m));
        let matrix = matrix.and_then(|m| m.try_into().ok()).map_or(Matrix::scale(1.0), Matrix);
        let Some(bbox) = rect(doc, &form.dict, b"BBox") else { continue };
        let shown = matrix.bounds(bbox);
        let (sx, sy) = ((target[2] - target[0]) / (shown[2] - shown[0]), (target[3] - target[1]) / (shown[3] - shown[1]));
        if !sx.is_finite() || !sy.is_finite() {
            continue;
        }
        let name = format!("{prefix}{}", used.len());
        let place = [sx, 0.0, 0.0, sy, target[0] - shown[0] * sx, target[1] - shown[1] * sy];
        let _ = write!(content, "\nq {}cm /{name} Do Q", operands(&place));
        used.push((name, id));
    }
    (content, used)
}

/// A page as a reusable drawing in the page's own coordinates, annotations included.
pub fn page_as_form(pdf: &mut Pdf, index: usize) -> Result<ObjectId> {
    let content = pdf.content(index)?;
    let page = pdf.page(index)?;
    let visible = PageBox::of(&pdf.doc, page);
    let mut resources = get_dict(&pdf.doc, page, b"Resources").cloned().unwrap_or_default();
    let (extra, used) = flatten_annotations(&pdf.doc, page, "XnzA");
    let group = get_dict(&pdf.doc, page, b"Group").cloned();
    if !used.is_empty() {
        let mut xobjects = get_dict(&pdf.doc, &resources, b"XObject").cloned().unwrap_or_default();
        for (name, id) in used {
            xobjects.set(name, id);
        }
        resources.set("XObject", xobjects);
    }
    let close = "Q ".repeat(open_states(&content) + 1);
    let content = [b"q\n", &content[..], b"\n", close.as_bytes(), extra.as_bytes()].concat();
    let mut dict = form_dict(rect_object(visible.rect), resources);
    if let Some(group) = group {
        dict.set("Group", group);
    }
    Ok(pdf.doc.add_object(flate(dict, content)))
}
