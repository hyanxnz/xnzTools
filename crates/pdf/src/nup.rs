//! Several pages per sheet, and booklets to fold.

use crate::doc::{Pdf, catalog, flate, map_err, set_page_tree};
use crate::geometry::{MM, Matrix, PageBox, operands, page_rect, paper};
use crate::outline::{self, Bookmark, Targets, remap};
use crate::stamp::page_as_form;
use lopdf::Dictionary;
use std::collections::HashMap;
use std::path::Path;
use xnz_core::{Category, Ctx, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.nup", Category::Pdf, &[FileKind::Pdf], Produces::Same).suffix("-sheets").live_preview().params(vec![
            Param::select("layout", &["2", "4", "booklet"], "2"),
            Param::select("paper", &["a4", "letter"], "a4"),
            Param::bool("frame", false),
            Param::int("margin", 0, 40, 5).unit("mm").advanced(),
            Param::password("password").advanced(),
        ]),
        nup,
    );
}

/// Pages on each side of a sheet, in reading order of the cells. `None` leaves a cell empty.
fn arrange(layout: &str, pages: usize) -> Vec<Vec<Option<usize>>> {
    let existing = |page: usize| (page < pages).then_some(page);
    if layout != "booklet" {
        let cells = if layout == "4" { 4 } else { 2 };
        return (0..pages).step_by(cells).map(|first| (first..first + cells).map(existing).collect()).collect();
    }
    let total = pages.next_multiple_of(4);
    let side = |i: usize| {
        // The outer page goes left on the front of a sheet and right on its back.
        let (outer, inner) = (existing(total - 1 - i), existing(i));
        if i.is_multiple_of(2) { vec![outer, inner] } else { vec![inner, outer] }
    };
    (0..total / 2).map(side).collect()
}

fn nup(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let mut pdf = Pdf::input(ctx, input, p)?;
    let layout = p.str("layout");
    let total = pdf.pages.len();
    let sizes: Vec<(f64, f64)> = (0..total).map(|i| Ok(PageBox::of(&pdf.doc, pdf.page(i)?).size())).collect::<Result<_>>()?;
    let landscape_pages = sizes.iter().filter(|(w, h)| w > h).count() * 2 > total;

    let (short, long) = paper(p.str("paper"));
    // Two portrait pages sit side by side; two landscape ones are stacked.
    let landscape = if layout == "4" { landscape_pages } else { layout == "booklet" || !landscape_pages };
    let (sheet_w, sheet_h) = if landscape { (long, short) } else { (short, long) };
    let (columns, rows) = match layout {
        "4" => (2.0, 2.0),
        _ if landscape => (2.0, 1.0),
        _ => (1.0, 2.0),
    };
    let margin = p.f64("margin") * MM;
    let cell_w = (sheet_w - margin * (columns + 1.0)) / columns;
    let cell_h = (sheet_h - margin * (rows + 1.0)) / rows;

    let bookmarks = outline::read(&pdf.doc, &Targets::new(&pdf.doc, &pdf.pages));
    let root = pdf.doc.new_object_id();
    let (mut sheets, mut position) = (vec![], HashMap::new());
    let sides = arrange(layout, total);
    for (i, cells) in sides.iter().enumerate() {
        ctx.step(i, sides.len())?;
        let (mut content, mut forms) = (String::new(), Dictionary::new());
        for (cell, index) in cells.iter().enumerate() {
            let Some(index) = *index else { continue };
            let form = page_as_form(&mut pdf, index)?;
            let to_display = PageBox::of(&pdf.doc, pdf.page(index)?).display_to_page().invert();
            let (w, h) = sizes[index];
            let scale = (cell_w / w).min(cell_h / h);
            let column = (cell % columns as usize) as f64;
            let row = (cell / columns as usize) as f64;
            let x = margin + column * (cell_w + margin) + (cell_w - w * scale) / 2.0;
            let y = sheet_h - (row + 1.0) * (cell_h + margin) + (cell_h - h * scale) / 2.0;
            let place = to_display.unwrap_or(Matrix::scale(1.0)).then(Matrix::scale(scale)).then(Matrix::translate(x, y));
            content.push_str(&format!("q {}cm /P{cell} Do Q\n", operands(&place.0)));
            if p.bool("frame") {
                content.push_str(&format!("q 0.5 w 0.6 G {}re S Q\n", operands(&[x, y, w * scale, h * scale])));
            }
            forms.set(format!("P{cell}"), form);
            position.insert(index, sheets.len());
        }
        let mut resources = Dictionary::new();
        resources.set("XObject", forms);
        let mut sheet = Dictionary::new();
        sheet.set("Type", "Page");
        sheet.set("Parent", root);
        sheet.set("MediaBox", page_rect(sheet_w, sheet_h));
        sheet.set("Resources", resources);
        sheet.set("Contents", pdf.doc.add_object(flate(Dictionary::new(), content.into_bytes())));
        sheets.push(pdf.doc.add_object(sheet));
    }

    // Forms, tags and links describe pages that are now drawings.
    let old = catalog(&pdf.doc).cloned().unwrap_or_default();
    let mut new = Dictionary::new();
    new.set("Type", "Catalog");
    for key in [&b"OCProperties"[..], b"Lang", b"Metadata", b"OutputIntents"] {
        if let Ok(value) = old.get(key) {
            new.set(key, value.clone());
        }
    }
    let mut bookmarks = remap(bookmarks, &|page| position.get(&page).copied());
    show_whole_sheet(&mut bookmarks);
    if let Some(id) = outline::write(&mut pdf.doc, &bookmarks, &sheets) {
        new.set("Outlines", id);
    }
    *pdf.doc.catalog_mut().map_err(map_err)? = new;
    set_page_tree(&mut pdf.doc, root, &sheets)?;
    pdf.pages = sheets;
    pdf.deliver(ctx)
}

fn show_whole_sheet(bookmarks: &mut [Bookmark]) {
    for bookmark in bookmarks {
        if let Some(target) = &mut bookmark.target {
            target.view = vec!["Fit".into()];
        }
        show_whole_sheet(&mut bookmark.children);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrangements() {
        assert_eq!(arrange("2", 3), [vec![Some(0), Some(1)], vec![Some(2), None]]);
        assert_eq!(arrange("4", 5).len(), 2);
        // Printed on both sides and folded, this reads 1 to 8.
        let booklet = arrange("booklet", 8);
        assert_eq!(booklet, [[7, 0], [1, 6], [5, 2], [3, 4]].map(|s| s.map(Some).to_vec()));
        assert_eq!(arrange("booklet", 5)[0], [None, Some(0)]);
        assert_eq!(arrange("booklet", 1), [vec![None, Some(0)], vec![None, None]]);
    }
}
