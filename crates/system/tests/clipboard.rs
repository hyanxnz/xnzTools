//! Exercises the real clipboard calls without touching the user's clipboard: every window station
//! has its own, so this process first moves away from the interactive one.
#![cfg(windows)]

use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
use windows::Win32::System::StationsAndDesktops::{
    CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW, SetProcessWindowStation, UOI_NAME,
};
use windows::core::PCWSTR;
use xnz_core::{CallCtx, Env, ErrorCode, Registry, Result};

const WINSTA_ALL_ACCESS: u32 = 0x37f;

fn private_clipboard() {
    // SAFETY: called once, before anything in this process uses the clipboard. The handle stays open on purpose.
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, WINSTA_ALL_ACCESS, None).expect("private window station");
        SetProcessWindowStation(station).expect("switch window station");
        let mut name = [0u16; 128];
        let now = HANDLE(GetProcessWindowStation().unwrap().0);
        GetUserObjectInformationW(now, UOI_NAME, Some(name.as_mut_ptr().cast()), 256, None).unwrap();
        let name = String::from_utf16_lossy(&name);
        assert!(!name.to_lowercase().starts_with("winsta0"), "still on the user's clipboard");
        // The station is shared by the logon session, so an earlier run may have left something in it.
        OpenClipboard(None).unwrap();
        EmptyClipboard().unwrap();
        CloseClipboard().unwrap();
    }
}

// A single test, because the clipboard is shared by the whole process.
#[test]
fn files_and_images_round_trip() {
    private_clipboard();
    let mut r = Registry::default();
    xnz_system::register(&mut r);
    let dir = tempfile::tempdir().unwrap();
    let env = Env::at(dir.path().join("dados"));
    let call = |name: &str, args: Value| -> Result<Value> { r.get_call(name)?(&CallCtx::standalone(&env), args) };

    assert_eq!(call("clipboard.read", json!({})).unwrap(), json!({"files": [], "has_image": false}));

    let a = dir.path().join("ação 日本 🎵.txt");
    let b = dir.path().join("pasta");
    std::fs::write(&a, "x").unwrap();
    std::fs::create_dir(&b).unwrap();
    assert_eq!(call("clipboard.write_files", json!({"paths": [a, b]})).unwrap(), json!({"files": 2}));
    let got = call("clipboard.read", json!({"image": true})).unwrap();
    assert_eq!((&got["files"], &got["has_image"], got.get("image_path")), (&json!([a, b]), &json!(false), None));

    let missing = call("clipboard.write_files", json!({"paths": [dir.path().join("nada")]})).unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    assert_eq!(call("clipboard.read", json!({})).unwrap()["files"], json!([a, b]), "a failed copy must keep what was there");

    xnz_system::clipboard::write_text("olá 🎵\nlinha 2\r\nfim").unwrap();
    let got = call("clipboard.read", json!({"image": true})).unwrap();
    assert_eq!(got, json!({"files": [], "text": "olá 🎵\r\nlinha 2\r\nfim", "has_image": false}));

    let img = RgbaImage::from_fn(7, 4, |x, y| Rgba([x as u8 * 30, y as u8 * 60, 9, if x == 0 { 0 } else { 255 }]));
    let source = dir.path().join("imagem é.png");
    img.save(&source).unwrap();
    assert_eq!(call("clipboard.write_image", json!({"path": source})).unwrap(), json!({"width": 7, "height": 4}));
    let peek = call("clipboard.read", json!({})).unwrap();
    assert_eq!((&peek["has_image"], peek.get("image_path"), &peek["files"]), (&json!(true), None, &json!([])));
    assert!(!env.data_dir.join("clipboard").exists(), "looking must not write anything");
    let got = call("clipboard.read", json!({"image": true})).unwrap();
    let saved = image::open(got["image_path"].as_str().unwrap()).unwrap().into_rgba8();
    assert_eq!(saved, img);

    std::fs::write(&source, b"\x89PNG\r\n\x1a\n broken").unwrap();
    assert_eq!(call("clipboard.write_image", json!({"path": source})).unwrap_err().code, ErrorCode::Corrupt);
}
