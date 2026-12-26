use super::*;

#[test]
fn protect_then_unlock() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let locked = lab.run("pdf.protect", &a, json!({ "password": "sênha 1", "allow_print": false, "allow_edit": false }));
    let raw = std::fs::read(&locked).unwrap();
    let doc = Document::load_mem(&raw).unwrap();
    let dict = doc.get_encrypted().unwrap();
    let int = |key: &[u8]| dict.get(key).unwrap().as_i64().unwrap();
    assert_eq!((int(b"V"), int(b"R")), (5, 6));
    // Bits 3 (print), 4 (modify), 5 (copy), 6 (annotate), 12 (print well).
    let allowed = |bit: i64| int(b"P") >> (bit - 1) & 1 == 1;
    assert_eq!([3, 4, 5, 6, 12].map(allowed), [false, false, true, false, false]);
    assert!(!contains(&raw, "Helvetica Neue") && !contains(&raw, " Tj"));

    for tool in ["pdf.info", "pdf.text", "pdf.rotate", "pdf.compress", "pdf.to_images", "pdf.unlock"] {
        assert_eq!(lab.fails(tool, &locked, json!({})).code, ErrorCode::PasswordRequired, "{tool}");
        assert_eq!(lab.fails(tool, &locked, json!({ "password": "outra" })).code, ErrorCode::WrongPassword, "{tool}");
    }
    let e = lab.fails("pdf.protect", &locked, json!({ "password": "outra" }));
    assert_eq!(e.code, ErrorCode::PasswordRequired);
    assert_eq!(crate::page_count(&locked, None).unwrap_err().code, ErrorCode::PasswordRequired);
    let page = crate::render_page(&locked, Some("sênha 1"), 1, 300).unwrap();
    assert_eq!((page.dimensions(), at(&page, 50, 250)), ((200, 300), GREEN));
    let text = lab.run("pdf.text", &locked, json!({ "password": "sênha 1" }));
    assert!(std::fs::read_to_string(text).unwrap().contains("Página 2"));

    let free = lab.run("pdf.unlock", &locked, json!({ "password": "sênha 1" }));
    assert_eq!(colors(&free), [RED, GREEN, BLUE]);
    assert_eq!(lab.info(&free)["encrypted"], false);
    assert_eq!(lab.fails("pdf.unlock", &free, json!({})).code, ErrorCode::NothingToDo);

    let turned = lab.run_all("pdf.rotate", &[&locked], json!({ "password": "sênha 1" }));
    assert_eq!(turned.note.unwrap().code, "protection_removed");
}

#[test]
fn owner_passwords() {
    let lab = Lab::new();
    let a = lab.save("a.pdf", rgb_book());
    let e = lab.fails("pdf.protect", &a, json!({ "password": "x", "owner_password": "x" }));
    assert_eq!(e.param.as_deref(), Some("owner_password"));
    assert_eq!(lab.fails("pdf.protect", &a, json!({})).param.as_deref(), Some("password"));
    assert_eq!(lab.fails("pdf.protect", &a, json!({ "password": "x".repeat(200) })).param.as_deref(), Some("password"));
    let locked = lab.run("pdf.protect", &a, json!({ "password": "x", "owner_password": "dono" }));
    let free = lab.run("pdf.unlock", &locked, json!({ "password": "dono" }));
    assert_eq!(colors(&free), [RED, GREEN, BLUE]);
    // Without an owner password the document must not open with an empty one.
    let locked = lab.run("pdf.protect", &a, json!({ "password": "x" }));
    assert_eq!(lab.fails("pdf.unlock", &locked, json!({ "password": "" })).code, ErrorCode::PasswordRequired);
}

/// Encrypted with an empty password, as files that only restrict printing are.
pub fn restricted(doc: &mut Document) -> Vec<u8> {
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    let id = Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let version = EncryptionVersion::V2 {
        document: doc,
        owner_password: "dono",
        user_password: "",
        key_length: 128,
        permissions: Permissions::empty(),
    };
    let state = EncryptionState::try_from(version).unwrap();
    doc.encrypt(&state).unwrap();
    let mut out = vec![];
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn an_empty_password_needs_no_question() {
    let lab = Lab::new();
    let a = lab.file("a.pdf", restricted(&mut rgb_book()));
    let others = lab.save("b.pdf", rgb_book());
    for def in lab.registry.tools() {
        let id = def.spec.id;
        let params = match id {
            "pdf.from_images" | "pdf.extract_images" => continue,
            "pdf.split" | "pdf.compress" => json!({}),
            _ => {
                json!({ "pages": "1", "plan": "2,1", "text": "x", "title": "x", "password": if id == "pdf.protect" { "x" } else { "" } })
            }
        };
        let params: serde_json::Map<_, _> =
            params.as_object().unwrap().clone().into_iter().filter(|(k, _)| def.spec.params.iter().any(|p| p.key == k)).collect();
        let result = lab.try_run(id, &[&a, &others], params.into());
        assert!(result.is_ok(), "{id}: {result:?}");
    }
    assert_eq!(lab.info(&a)["encrypted"], true);
    assert_eq!(lab.info(&a)["title"], Value::Null);
}
