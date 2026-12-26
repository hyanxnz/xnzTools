use super::*;
use std::time::{Duration, Instant};

const FILE_TOOLS: [&str; 6] = ["pdf.info", "pdf.text", "pdf.rotate", "pdf.compress", "pdf.to_images", "pdf.extract_images"];

#[test]
fn garbage_gives_typed_errors() {
    let lab = Lab::new();
    let mut whole = vec![];
    rgb_book().save_to(&mut whole).unwrap();
    let cases = [
        ("vazio.pdf", vec![]),
        ("texto.pdf", b"not a pdf at all".to_vec()),
        ("cabecalho.pdf", b"%PDF-1.7\n".to_vec()),
        ("nada.pdf", [b"%PDF-1.7\n".to_vec(), vec![0xff; 5_000]].concat()),
        ("sem-paginas.pdf", b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[]/Count 9>>endobj trailer<</Root 1 0 R>>".to_vec()),
    ];
    for (name, bytes) in cases {
        let path = lab.file(name, bytes);
        for tool in FILE_TOOLS {
            assert_eq!(lab.fails(tool, &path, json!({})).code, ErrorCode::Corrupt, "{tool} {name}");
        }
        assert_eq!(crate::page_count(&path, None).unwrap_err().code, ErrorCode::Corrupt);
    }
    // Damaged files may work or fail, but never panic or hang.
    for cut in (0..whole.len()).step_by(97) {
        let mut broken = whole.clone();
        broken[cut] ^= 0x55;
        let flipped = lab.file("trocado.pdf", &broken);
        let short = lab.file("cortado.pdf", &whole[..cut]);
        for path in [&flipped, &short] {
            for tool in ["pdf.info", "pdf.text", "pdf.compress"] {
                let _ = lab.try_run(tool, &[path], json!({}));
            }
        }
    }
}

#[test]
fn cycles_end() {
    let lab = Lab::new();
    let mut book = Book::new().colored(RED, "Página 1");
    // The root node is its own child, twice, next to a node that points back up.
    let loops = book
        .doc
        .add_object(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(book.root)], "Parent" => book.root });
    let (root, page) = (book.root, book.pages[0]);
    let outline = book.doc.new_object_id();
    let node = dictionary! { "Title" => lopdf::text_string("x"), "First" => outline, "Next" => outline, "Parent" => outline };
    book.doc.objects.insert(outline, node.into());
    book.catalog("Outlines", outline);
    let mut doc = book.done();
    let kids: Vec<Object> = vec![root.into(), loops.into(), page.into(), loops.into(), root.into()];
    doc.get_dictionary_mut(root).unwrap().set("Kids", kids);
    let a = lab.save("a.pdf", doc);
    let start = Instant::now();
    assert_eq!(crate::page_count(&a, None).unwrap(), open(&a).pages.len());
    for tool in FILE_TOOLS {
        let _ = lab.try_run(tool, &[&a], json!({}));
    }
    let out = lab.run_all("pdf.merge", &[&a, &a], json!({})).outputs.remove(0);
    assert_eq!(colors(&out)[0], RED);
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Zeros compressed about a thousand times, `megabytes` long once decoded.
fn bomb(megabytes: usize) -> Vec<u8> {
    crate::codec::deflate(&vec![0; megabytes << 20], 6)
}

#[test]
fn bombs_are_refused() {
    let lab = Lab::new();
    let start = Instant::now();
    let small = bomb(600);
    let content = Stream::new(dictionary! { "Filter" => "FlateDecode" }, small.clone());
    let mut book = Book::new();
    let id = book.doc.add_object(content);
    let a = lab.save("conteudo.pdf", book.page(b"", dictionary! { "Contents" => id }).done());
    for tool in ["pdf.info", "pdf.text", "pdf.to_images"] {
        assert_eq!(lab.fails(tool, &a, json!({})).code, ErrorCode::TooLarge, "{tool}");
    }
    // A bomb in a bomb is a few kilobytes on disk.
    let twice = Stream::new(
        dictionary! { "Filter" => vec!["FlateDecode".into(), "FlateDecode".into()] },
        crate::codec::deflate(&small, 6),
    );
    let mut book = Book::new();
    let id = book.doc.add_object(twice);
    let a = lab.save("dupla.pdf", book.page(b"", dictionary! { "Contents" => id }).done());
    assert_eq!(lab.fails("pdf.to_images", &a, json!({})).code, ErrorCode::TooLarge);
    // Tools that never look inside leave it alone.
    assert_eq!(open(&lab.run("pdf.rotate", &a, json!({}))).pages.len(), 1);

    // An image that claims absurd dimensions.
    let mut book = Book::new();
    let huge = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 60_000, "Height" => 60_000,
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
    };
    let id = book.doc.add_object(Stream::new(huge, vec![0; 5_000]));
    let resources = dictionary! { "Resources" => dictionary! { "XObject" => dictionary! { "I" => id } } };
    let a = lab.save("imagem.pdf", book.page(b"/I Do", resources).done());
    for tool in ["pdf.to_images", "pdf.extract_images"] {
        assert_eq!(lab.fails(tool, &a, json!({})).code, ErrorCode::TooLarge, "{tool}");
    }
    let _ = lab.try_run("pdf.compress", &[&a], json!({}));
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

#[test]
fn giant_pages_are_scaled_down() {
    let lab = Lab::new();
    let size = dictionary! { "MediaBox" => vec![0.into(), 0.into(), 14_400.into(), 14_400.into()] };
    let a = lab.save("a.pdf", Book::new().page(b"1 0 0 rg 0 0 14400 14400 re f", size).done());
    // Rendered at a size that is quick to test; the limit itself is arithmetic.
    let image = crate::render_page(&a, None, 0, 100).unwrap();
    assert_eq!((image.dimensions(), at(&image, 50, 50)), ((100, 100), RED));
    let e = crate::render_page(&a, None, 1, 100).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidInput);
}

#[test]
fn cancelling_stops() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let def = lab.registry.get("pdf.text").unwrap();
    let params = Params::resolve(&def.spec.params, &Default::default()).unwrap();
    let ctx = Ctx::standalone(&lab.env, lab.dir.path(), "x");
    ctx.cancel.cancel();
    let Runner::Each(run) = def.runner else { panic!() };
    assert_eq!(run(&ctx, &a, &params).unwrap_err().code, ErrorCode::Cancelled);
}
