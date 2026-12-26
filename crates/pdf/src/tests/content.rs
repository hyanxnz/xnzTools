use super::*;
use crate::{TextSpan, add_text_layer};

/// Lines of text at the given positions.
fn typed(lines: &[(f64, f64, &str)]) -> Vec<u8> {
    let mut out = b"BT /F 10 Tf ".to_vec();
    for (x, y, text) in lines {
        out.extend(format!("1 0 0 1 {x} {y} Tm (").into_bytes());
        out.extend(crate::font::win_ansi(text).unwrap());
        out.extend(b") Tj ");
    }
    out.extend(b"ET");
    out
}

fn page_text(content: &[u8]) -> String {
    let lab = Lab::new();
    let a = lab.save("a.pdf", Book::new().page(content, Dictionary::new()).done());
    lab.text(&a)
}

#[test]
fn accents_spaces_and_paragraphs() {
    let text = page_text(&typed(&[
        (20.0, 250.0, "Ação rápida é às vezes"),
        (20.0, 238.0, "difícil — «coração»"),
        (20.0, 226.0, "de avó."),
        (20.0, 200.0, "Segundo parágrafo"),
    ]));
    assert_eq!(text, "Ação rápida é às vezes\ndifícil — «coração»\nde avó.\n\nSegundo parágrafo\n");
}

#[test]
fn spaces_come_from_positions() {
    // Kerning inside words, wide adjustments between them, and no space character at all.
    assert_eq!(page_text(b"BT /F 10 Tf 20 200 Td [(T) 80 (oda) -300 (a) -280 (v) 30 (ida)] TJ ET"), "Toda a vida\n");
    // Words drawn out of order on the same line, then a superscript.
    let content = b"BT /F 10 Tf 1 0 0 1 60 200 Tm (dois) Tj 1 0 0 1 20 200 Tm (um) Tj 1 0 0 1 100 200 Tm (x) Tj /F 6 Tf 1 0 0 1 105.2 203.5 Tm (2) Tj ET";
    assert_eq!(page_text(content), "um\tdois\tx2\n");
    // Text drawn twice to look bold.
    assert_eq!(page_text(b"BT /F 10 Tf 20 200 Td (Forte) Tj 0.3 0 Td (Forte) Tj ET"), "Forte\n");
    // Stretched to twice its width.
    assert_eq!(page_text(b"BT /F 10 Tf 200 Tz 20 200 Td (Bem largo) Tj ET"), "Bem largo\n");
}

#[test]
fn page_breaks_and_rotated_pages() {
    let lab = Lab::new();
    let book = Book::new().page(&typed(&[(20.0, 200.0, "um")]), Dictionary::new());
    let a = lab.save("a.pdf", book.page(&typed(&[(20.0, 200.0, "dois")]), dictionary! { "Rotate" => 90 }).done());
    let read = |mode: &str| std::fs::read_to_string(lab.run("pdf.text", &a, json!({ "page_break": mode }))).unwrap();
    assert_eq!(read("blank_line"), "um\n\ndois\n");
    assert_eq!(read("form_feed"), "um\n\u{c}dois\n");
    assert_eq!(read("page_number"), "--- 1 ---\n\num\n\n--- 2 ---\n\ndois\n");
}

/// A font with codes of its own whose meaning only a ToUnicode table tells.
fn coded(map: &str) -> Book {
    let mut book = Book::new();
    let table = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapType 2 def\n\
         1 begincodespacerange <00> <ff> endcodespacerange\n{map}\nendcmap end end"
    );
    let table = book.doc.add_object(Stream::new(Dictionary::new(), table.into_bytes()));
    let font = book.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ABCDEF+Coisa", "FirstChar" => 1, "LastChar" => 3,
        "Widths" => vec![500.into(), 500.into(), 500.into()], "ToUnicode" => table,
    });
    let resources = dictionary! { "Resources" => dictionary! { "Font" => dictionary! { "F" => font } } };
    book.page(b"BT /F 10 Tf 20 200 Td <010203> Tj ET", resources)
}

#[test]
fn meaning_comes_from_to_unicode() {
    let lab = Lab::new();
    // A letter in decomposed form, a ligature, and one code that means three letters.
    let map = "3 beginbfchar <01> <00630327> <02> <FB01> <03> <00660066006C> endbfchar";
    let a = lab.save("a.pdf", coded(map).done());
    assert_eq!(lab.text(&a), "çfiffl\n");
    assert_eq!(lab.info(&a)["fonts"], json!(["Coisa"]));
}

#[test]
fn scans_ask_for_ocr() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", Book::new().page(b"1 0 0 rg 0 0 50 50 re f", Dictionary::new()).done());
    let e = lab.fails("pdf.text", &a, json!({}));
    assert_eq!(e.code, ErrorCode::NothingToDo);
    assert!(e.detail.contains("needs_ocr"), "{}", e.detail);
    assert_eq!(lab.info(&a)["has_text"], false);
}

#[test]
fn text_layer_is_invisible_and_searchable() {
    let lab = Lab::new();
    let scan = b"0.9 g 0 0 200 300 re f q 0.1 0 0 0.1 9 9 cm".to_vec();
    let turned = dictionary! { "Rotate" => 90, "CropBox" => vec![10.into(), 20.into(), 200.into(), 300.into()] };
    let a = lab.save("a.pdf", Book::new().page(&scan, Dictionary::new()).page(&scan, turned).done());
    let word = |text: &str, x: f64, y: f64, width: f64| TextSpan { text: text.into(), x, y, width, height: 12.0 };
    let layer = [
        (0, vec![word("Ação", 20.0, 30.0, 28.0), word("пример", 52.0, 30.0, 40.0), word("日本🎨", 20.0, 50.0, 40.0)]),
        (1, vec![word("Coração", 30.0, 30.0, 50.0), word("são", 30.0, 100.0, 20.0)]),
    ];
    let out = lab.path("com texto é.pdf");
    add_text_layer(&a, &out, &layer).unwrap();
    for page in 0..2 {
        assert_eq!(draw(&a, page), draw(&out, page), "nothing visible changes");
    }
    let text = lab.text(&out);
    assert_eq!(text, "Ação пример\n日本🎨\n\nCoração\n\nsão\n");
    assert_eq!(lab.info(&out)["has_text"], true);

    // Every span covers the box it was given, also on the turned and cropped page.
    #[derive(Default)]
    struct Boxes(Vec<(f64, f64)>);
    impl<'a> crate::view::Visitor<'a> for Boxes {
        fn glyphs(&mut self, run: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>, to: hayro::hayro_interpret::kurbo::Affine) {
            for glyph in run.glyphs() {
                let [.., x, y] = (to * glyph.transform()).as_coeffs();
                self.0.push((x, y));
            }
        }
    }
    let pdf = crate::view::load(&out, None).unwrap();
    for (page, spans) in &layer {
        let mut found = Boxes::default();
        let cache = hayro::hayro_interpret::InterpreterCache::new();
        crate::view::walk(crate::view::page(&pdf, *page).unwrap(), &cache, &mut found).unwrap();
        let mut found = found.0.into_iter();
        for span in spans {
            let count = span.text.chars().count();
            for i in 0..count {
                let (x, y) = found.next().unwrap();
                let wanted = (span.x + span.width * i as f64 / count as f64, span.y + span.height * 0.8);
                assert!((x - wanted.0).abs() < 0.1 && (y - wanted.1).abs() < 0.1, "{x} {y} {wanted:?}");
            }
        }
    }
    add_text_layer(&a, &out, &[]).unwrap();
    assert_eq!(crate::page_count(&out, None).unwrap(), 2);
    assert_eq!(add_text_layer(&a, &out, &[(9, vec![])]).unwrap_err().code, ErrorCode::InvalidInput);
}

fn described() -> Document {
    let mut book = Book::new().colored(RED, "Página 1").colored(GREEN, "Página 2");
    let xmp = "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF><rdf:Description pdfaid:part=\"2\" pdfaid:conformance=\"B\">\
        <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Velho</rdf:li></rdf:Alt></dc:title>\
        <dc:description><rdf:Alt><rdf:li>Só no XMP</rdf:li></rdf:Alt></dc:description>\
        </rdf:Description></rdf:RDF></x:xmpmeta>";
    let packet = Stream::new(dictionary! { "Type" => "Metadata", "Subtype" => "XML" }, xmp.as_bytes().to_vec());
    let packet = book.doc.add_object(packet);
    book.catalog("Metadata", packet);
    let info = book.doc.add_object(dictionary! {
        "Title" => lopdf::text_string("Velho"), "Author" => lopdf::text_string("Zé"),
        "Producer" => Object::string_literal("LibreOffice"), "CreationDate" => Object::string_literal("D:20240131120000-03'00'"),
    });
    book.doc.trailer.set("Info", info);
    book.done()
}

#[test]
fn info_describes_the_document() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", described());
    let info = lab.info(&a);
    assert_eq!((&info["pages"], &info["version"], &info["encrypted"]), (&json!(2), &json!("1.5"), &json!(false)));
    assert_eq!((&info["title"], &info["author"], &info["subject"]), (&json!("Velho"), &json!("Zé"), &json!("Só no XMP")));
    assert_eq!((&info["producer"], &info["created"]), (&json!("LibreOffice"), &json!("2024-01-31T12:00:00-03:00")));
    assert_eq!(info["page_sizes"], json!([{ "width_mm": 70.6, "height_mm": 105.8, "count": 2 }]));
    assert_eq!((&info["has_text"], &info["images"], &info["fonts"]), (&json!(true), &json!(0), &json!(["Helvetica"])));
    assert_eq!(info["size"], std::fs::metadata(&a).unwrap().len());
}

#[test]
fn metadata_changes_both_places() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", described());
    let out = lab.run("pdf.metadata", &a, json!({ "title": "Relatório <2> & cia", "keywords": "a, b" }));
    let info = lab.info(&out);
    assert_eq!(
        (&info["title"], &info["author"], &info["keywords"]),
        (&json!("Relatório <2> & cia"), &json!("Zé"), &json!("a, b"))
    );
    assert_eq!(info["subject"], "Só no XMP");
    let raw = everything(&out);
    assert!(contains(&raw, "Relatório &lt;2&gt; &amp; cia") && contains(&raw, "<pdfaid:part>2</pdfaid:part>"));
    assert!(!contains(&raw, "Velho"));
    assert_eq!(lab.fails("pdf.metadata", &a, json!({})).code, ErrorCode::InvalidParam);

    let bare = lab.run("pdf.metadata", &a, json!({ "clear_all": true }));
    let info = lab.info(&bare);
    for key in ["title", "author", "subject", "producer", "created", "modified"] {
        assert_eq!(info[key], Value::Null, "{key}");
    }
    assert_eq!(colors(&bare), [RED, GREEN]);
    let raw = everything(&bare);
    assert!(!contains(&raw, "LibreOffice") && !contains(&raw, "xmpmeta"));
    // Only what was typed in remains.
    let fresh = lab.info(&lab.run("pdf.metadata", &a, json!({ "clear_all": true, "title": "Novo" })));
    assert_eq!((&fresh["title"], &fresh["author"], &fresh["modified"]), (&json!("Novo"), &Value::Null, &Value::Null));
}

#[test]
fn open_call() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", described());
    let turned = lab.run("pdf.rotate", &a, json!({ "pages": "2" }));
    let open = lab.registry.get_call("pdf.open").unwrap();
    let result = open(&CallCtx::standalone(&lab.env), json!({ "path": turned })).unwrap();
    let page = |w: f64, h: f64, r: i32| json!({ "width": w, "height": h, "rotation": r });
    assert_eq!(result, json!({ "pages": [page(200.0, 300.0, 0), page(300.0, 200.0, 90)], "encrypted": false, "title": "Velho" }));

    let locked = lab.run("pdf.protect", &a, json!({ "password": "x" }));
    let ask = |password: Value| open(&CallCtx::standalone(&lab.env), json!({ "path": locked, "password": password }));
    assert_eq!(ask(Value::Null).unwrap_err().code, ErrorCode::PasswordRequired);
    assert_eq!(ask(json!("y")).unwrap_err().code, ErrorCode::WrongPassword);
    let result = ask(json!("x")).unwrap();
    assert_eq!((&result["encrypted"], &result["title"]), (&json!(true), &json!("Velho")));
    assert_eq!(open(&CallCtx::standalone(&lab.env), json!({})).unwrap_err().code, ErrorCode::InvalidInput);
}

#[test]
fn thumbnails_follow_changes_on_disk() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let first = crate::render_page(&a, None, 0, 600).unwrap();
    assert_eq!((first.dimensions(), at(&first, 100, 500)), ((400, 600), RED));
    lab.save("a.pdf", Book::new().colored(BLUE, "Outro conteúdo, de outro tamanho").done());
    let second = crate::render_page(&a, None, 0, 600).unwrap();
    assert_eq!(at(&second, 100, 500), BLUE);
}
