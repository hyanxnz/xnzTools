use super::*;
use crate::outline::{Targets, read};

/// Titles and page numbers of the bookmarks, indented by level.
fn outline(path: &Path) -> Vec<(String, Option<usize>)> {
    fn list(items: &[crate::outline::Bookmark], depth: usize, out: &mut Vec<(String, Option<usize>)>) {
        for b in items {
            let title = lopdf::decode_text_string(&b.title).unwrap();
            out.push((format!("{}{title}", "  ".repeat(depth)), b.target.as_ref().map(|t| t.page)));
            list(&b.children, depth + 1, out);
        }
    }
    let pdf = open(path);
    let mut out = vec![];
    list(&read(&pdf.doc, &Targets::new(&pdf.doc, &pdf.pages)), 0, &mut out);
    out
}

fn entry(title: &str, page: Option<usize>) -> (String, Option<usize>) {
    (title.into(), page)
}

/// Bookmarks to the second and third page, a link from page 1 to page 3, and a filled text field.
fn rich_book() -> Document {
    let mut book = Book::new().colored(RED, "Página 1").colored(GREEN, "Página 2").colored(BLUE, "Página 3");
    let dest = |book: &Book, page: usize| vec![Object::Reference(book.pages[page]), "Fit".into()];
    let (root, first, second) = (book.doc.new_object_id(), book.doc.new_object_id(), book.doc.new_object_id());
    let a = dictionary! {
        "Title" => lopdf::text_string("Início"), "Parent" => root, "Next" => second, "Dest" => dest(&book, 1),
    };
    let b = dictionary! {
        "Title" => lopdf::text_string("Fim"), "Parent" => root, "Prev" => first,
        "A" => dictionary! { "S" => "GoTo", "D" => dest(&book, 2) },
    };
    book.doc.objects.insert(first, a.into());
    book.doc.objects.insert(second, b.into());
    let node = dictionary! { "Type" => "Outlines", "First" => first, "Last" => second, "Count" => 2 };
    book.doc.objects.insert(root, node.into());
    book.catalog("Outlines", root);

    let link = book.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![10.into(), 10.into(), 50.into(), 50.into()],
        "Dest" => dest(&book, 2),
    });
    let look = book.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 60.into(), 20.into()],
            "Resources" => Dictionary::new(),
        },
        b"0 g 0 0 60 20 re f".to_vec(),
    ));
    let field = book.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => lopdf::text_string("nome"),
        "V" => lopdf::text_string("João"), "Rect" => vec![120.into(), 20.into(), 180.into(), 40.into()],
        "F" => 4, "P" => book.pages[0], "AP" => dictionary! { "N" => look },
    });
    let first_page = book.pages[0];
    book.doc.get_dictionary_mut(first_page).unwrap().set("Annots", vec![link.into(), field.into()]);
    book.catalog("AcroForm", dictionary! { "Fields" => vec![Object::Reference(field)] });
    book.done()
}

#[test]
fn merge_keeps_pages_and_their_inherited_attributes() {
    let lab = Lab::new();
    let a = lab.save("primeiro.pdf", rich_book());
    let mut turned = Book::new().colored(RED, "Deitada").colored(GREEN, "De novo");
    let root = turned.root;
    let node = turned.doc.get_dictionary_mut(root).unwrap();
    node.set("Rotate", 90);
    node.set("MediaBox", vec![0.into(), 0.into(), 400.into(), 500.into()]);
    let b = lab.save("segundo ção.pdf", turned.done());

    let out = lab.run_all("pdf.merge", &[&a, &b, &a], json!({})).outputs.remove(0);
    let sizes: Vec<_> = (0..8).map(|i| draw(&out, i).dimensions()).collect();
    assert_eq!(sizes, [[(200, 300); 3].as_slice(), &[(500, 400); 2], &[(200, 300); 3]].concat());
    assert_eq!([0, 1, 2, 5, 6, 7].map(|i| at(&draw(&out, i), 50, 250)), [RED, GREEN, BLUE, RED, GREEN, BLUE]);
    // Turned clockwise, the lower left corner ends up at the top left.
    assert_eq!(at(&draw(&out, 3), 50, 50), RED);
    let text = lab.text(&out);
    assert!(text.contains("Página 3") && text.contains("De novo"), "{text}");

    let expected = [
        entry("primeiro", Some(0)),
        entry("  Início", Some(1)),
        entry("  Fim", Some(2)),
        entry("segundo ção", Some(3)),
        entry("primeiro", Some(5)),
        entry("  Início", Some(6)),
        entry("  Fim", Some(7)),
    ];
    assert_eq!(outline(&out), expected);

    // Both copies of the form work on their own: distinct names, each on its page.
    let pdf = open(&out);
    let form = crate::doc::get_dict(&pdf.doc, crate::doc::catalog(&pdf.doc).unwrap(), b"AcroForm").unwrap();
    let fields = crate::doc::get_array(&pdf.doc, form, b"Fields").unwrap();
    let names: Vec<String> = fields
        .iter()
        .map(|f| crate::doc::get_text(&pdf.doc, crate::doc::as_dict(crate::doc::deref(&pdf.doc, f)).unwrap(), b"T").unwrap())
        .collect();
    assert_eq!(names, ["nome", "nome_2"]);
    // The link of the third file goes to its own last page.
    let annots = crate::doc::get_array(&pdf.doc, pdf.page(5).unwrap(), b"Annots").unwrap();
    let link = crate::doc::as_dict(crate::doc::deref(&pdf.doc, &annots[0])).unwrap();
    let dest = crate::doc::get_array(&pdf.doc, link, b"Dest").unwrap();
    assert_eq!(dest[0].as_reference().unwrap(), pdf.pages[7]);
}

#[test]
fn merge_without_file_bookmarks_and_with_bad_input() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rich_book());
    let b = lab.save("b.pdf", rgb_book());
    let out = lab.run_all("pdf.merge", &[&b, &a], json!({ "bookmarks": false })).outputs.remove(0);
    assert_eq!(outline(&out), [entry("Início", Some(4)), entry("Fim", Some(5))]);
    let bad = lab.file("quebrado.pdf", b"%PDF-1.7 nothing here");
    let e = lab.try_run("pdf.merge", &[&a, &bad], json!({})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Corrupt);
    assert!(e.detail.contains("quebrado.pdf"), "{}", e.detail);
}

#[test]
fn split_modes() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let parts = lab.run_all("pdf.split", &[&a], json!({})).outputs;
    assert_eq!(parts.iter().map(|p| colors(p)).collect::<Vec<_>>(), [[RED], [GREEN], [BLUE]]);
    let names: Vec<_> = parts.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["saída-1.pdf", "saída-2.pdf", "saída-3.pdf"]);

    let parts = lab.run_all("pdf.split", &[&a], json!({ "mode": "every", "every": 2 })).outputs;
    assert_eq!(parts.iter().map(|p| colors(p)).collect::<Vec<_>>(), [vec![RED, GREEN], vec![BLUE]]);

    let parts = lab.run_all("pdf.split", &[&a], json!({ "mode": "ranges", "ranges": "2-3; 1" })).outputs;
    assert_eq!(parts.iter().map(|p| colors(p)).collect::<Vec<_>>(), [vec![GREEN, BLUE], vec![RED]]);

    for ranges in ["", "4", "x"] {
        let e = lab.fails("pdf.split", &a, json!({ "mode": "ranges", "ranges": ranges }));
        assert_eq!(e.param.as_deref(), Some("ranges"));
    }
    let e = lab.fails("pdf.split", &a, json!({ "mode": "every", "every": 3 }));
    assert_eq!(e.code, ErrorCode::NothingToDo);
}

#[test]
fn split_parts_hold_only_what_they_need() {
    let lab = Lab::new();
    // Every page lists all images, as some programs do, but its own is the only big one it shows.
    let mut book = Book::new();
    let mut names = Dictionary::new();
    for n in 0..6u32 {
        let noise = (0..20_000u32).map(|i| (super::images::noise(i, n) >> 3) as u8).collect();
        let dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 200, "Height" => 100,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        };
        names.set(format!("I{n}"), book.doc.add_object(Stream::new(dict, noise)));
    }
    for n in 0..6 {
        let only = dictionary! { "I" => names.get(format!("I{n}").as_bytes()).unwrap().clone() };
        book = book.page(b"q 100 0 0 50 0 0 cm /I Do Q", dictionary! { "Resources" => dictionary! { "XObject" => only } });
    }
    let a = lab.save("a.pdf", book.done());
    for part in lab.run_all("pdf.split", &[&a], json!({})).outputs {
        let size = std::fs::metadata(&part).unwrap().len();
        assert!((20_000..23_000).contains(&size), "{size}");
    }
    let parts = lab.run_all("pdf.split", &[&a], json!({ "mode": "max_size", "max_size": 50_000 })).outputs;
    assert_eq!(parts.iter().map(|p| crate::page_count(p, None).unwrap()).collect::<Vec<_>>(), [2, 2, 2]);
    assert!(parts.iter().all(|p| std::fs::metadata(p).unwrap().len() <= 50_000));
    let e = lab.fails("pdf.split", &a, json!({ "mode": "max_size", "max_size": 15_000 }));
    assert_eq!(e.code, ErrorCode::Unreachable);
}

#[test]
fn extract_keeps_order_or_removes() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rich_book());
    let out = lab.run("pdf.extract", &a, json!({ "pages": "3, 1" }));
    assert_eq!(colors(&out), [BLUE, RED]);
    assert_eq!(outline(&out), [entry("Fim", Some(0))]);
    let out = lab.run("pdf.extract", &a, json!({ "mode": "remove", "pages": "2" }));
    assert_eq!(colors(&out), [RED, BLUE]);
    assert!(!contains(&everything(&out), "Página 2"));
    assert_eq!(lab.fails("pdf.extract", &a, json!({})).param.as_deref(), Some("pages"));
    assert_eq!(lab.fails("pdf.extract", &a, json!({ "mode": "remove", "pages": "1-3" })).param.as_deref(), Some("pages"));
}

#[test]
fn organize_follows_the_plan() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rich_book());
    let out = lab.run("pdf.organize", &a, json!({ "plan": "3, 1@90, blank, 2, 3" }));
    let pages: Vec<_> = (0..5).map(|i| draw(&out, i)).collect();
    let sizes: Vec<_> = pages.iter().map(RgbaImage::dimensions).collect();
    // The blank page looks like the one before it, which was turned.
    assert_eq!(sizes, [(200, 300), (300, 200), (300, 200), (200, 300), (200, 300)]);
    assert_eq!(
        [at(&pages[0], 50, 250), at(&pages[1], 50, 50), at(&pages[3], 50, 250), at(&pages[4], 50, 250)],
        [BLUE, RED, GREEN, BLUE]
    );
    assert!(pages[2].pixels().all(|p| p.0 == [255; 4]));
    assert_eq!(outline(&out), [entry("Início", Some(3)), entry("Fim", Some(0))]);
    assert_eq!(lab.fails("pdf.organize", &a, json!({ "plan": "blank" })).param.as_deref(), Some("plan"));
}

#[test]
fn rotate_adds_to_the_current_rotation() {
    let lab = Lab::new();
    let book = Book::new().colored(RED, "a").page(&swatch(GREEN, "b"), dictionary! { "Rotate" => 270 }).colored(BLUE, "c");
    let a = lab.save("a.pdf", book.done());
    let out = lab.run("pdf.rotate", &a, json!({ "angle": "180", "pages": "1-2" }));
    let pages: Vec<_> = (0..3).map(|i| draw(&out, i)).collect();
    assert_eq!(pages.iter().map(RgbaImage::dimensions).collect::<Vec<_>>(), [(200, 300), (300, 200), (200, 300)]);
    assert_eq!([at(&pages[0], 150, 50), at(&pages[1], 50, 50), at(&pages[2], 50, 250)], [RED, GREEN, BLUE]);
}

#[test]
fn several_pages_per_sheet() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rich_book());
    let out = lab.run("pdf.nup", &a, json!({ "margin": 0 }));
    let pdf = open(&out);
    assert_eq!(pdf.pages.len(), 2);
    let sheet = draw(&out, 0);
    assert_eq!(sheet.dimensions(), (842, 595));
    // Each 200 x 300 page becomes 397 x 595, centered in its half.
    assert_eq!([at(&sheet, 110, 500), at(&sheet, 530, 500), at(&sheet, 350, 500)], [RED, GREEN, WHITE]);
    // The form field was drawn into the page.
    assert!(ink(&sheet) > 5_000);
    assert_eq!(outline(&out), [entry("Início", Some(0)), entry("Fim", Some(1))]);
    let text = lab.text(&out);
    assert!(text.contains("Página 1") && text.contains("Página 3"), "{text}");

    let four = draw(&lab.run("pdf.nup", &a, json!({ "layout": "4", "margin": 0, "paper": "letter" })), 0);
    assert_eq!(four.dimensions(), (612, 792));
    assert_eq!([at(&four, 60, 350), at(&four, 366, 350), at(&four, 60, 746), at(&four, 366, 746)], [RED, GREEN, BLUE, WHITE]);

    let booklet = lab.run("pdf.nup", &a, json!({ "layout": "booklet", "margin": 0 }));
    let (front, back) = (draw(&booklet, 0), draw(&booklet, 1));
    assert_eq!([at(&front, 110, 500), at(&front, 530, 500)], [WHITE, RED]);
    assert_eq!([at(&back, 110, 500), at(&back, 530, 500)], [GREEN, BLUE]);
}

#[test]
fn turned_pages_stay_upright_on_sheets() {
    let lab = Lab::new();
    let turned = || dictionary! { "Rotate" => 90 };
    let a = lab.save("a.pdf", Book::new().page(&swatch(RED, "a"), turned()).page(&swatch(BLUE, "b"), turned()).done());
    let sheet = draw(&lab.run("pdf.nup", &a, json!({ "margin": 0 })), 0);
    // Landscape pages are stacked: each 300 x 200 page is 595 x 397, in halves 421 high.
    assert_eq!(sheet.dimensions(), (595, 842));
    assert_eq!([at(&sheet, 100, 100), at(&sheet, 100, 530), at(&sheet, 500, 100)], [RED, BLUE, WHITE]);
}
