//! Tools that read or convert.

mod common;

use common::{Lab, name};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use xnz_core::ErrorCode;

#[test]
fn compares_files() {
    let lab = Lab::new();
    let mut data = vec![1u8; 3_000_000];
    let a = lab.write("a.bin", &data);
    let b = lab.write("á b.bin", &data);
    data[2_500_000] = 9;
    let c = lab.write("c.bin", &data);
    let r = lab.call("files.compare", json!({ "a": a, "b": b })).unwrap();
    assert_eq!((&r["identical"], &r["same_file"], &r["first_difference"]), (&json!(true), &json!(false), &Value::Null));
    assert_eq!(r["sha256_a"], r["sha256_b"]);
    let r = lab.call("files.compare", json!({ "a": a, "b": c })).unwrap();
    assert_eq!((&r["identical"], &r["first_difference"]), (&json!(false), &json!(2_500_000)));
    let at = (2_500_000 - r["context"]["offset"].as_u64().unwrap() as usize) * 2;
    let byte = |side: &str| r["context"][side].as_str().unwrap()[at..at + 2].to_string();
    assert_eq!((byte("a"), byte("b")), ("01".into(), "09".into()));
    let short = lab.write("s.bin", [1u8; 10]);
    let r = lab.call("files.compare", json!({ "a": a, "b": short })).unwrap();
    assert_eq!(r["first_difference"], 10);
    assert_eq!(lab.call("files.compare", json!({ "a": a, "b": lab.at("x") })).unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn compares_folders() {
    let lab = Lab::new();
    for (name, data) in [
        ("a/igual.txt", "same"),
        ("b/igual.txt", "same"),
        ("a/sub/mudou.txt", "one"),
        ("b/sub/mudou.txt", "two"),
        ("a/só a.txt", "x"),
        ("b/só b.txt", "x"),
    ] {
        lab.write(name, data);
    }
    let get = |by: &str| lab.call("files.compare_folders", json!({ "a": lab.at("a"), "b": lab.at("b"), "by": by })).unwrap();
    let status = |r: &Value, rel: &str| {
        let rows = r["entries"].as_array().unwrap();
        rows.iter().find(|e| e["rel"].as_str().unwrap().replace('\\', "/") == rel).unwrap()["status"].clone()
    };
    let r = get("content");
    for (rel, s) in [("igual.txt", "same"), ("sub/mudou.txt", "different"), ("só a.txt", "only_a"), ("só b.txt", "only_b")] {
        assert_eq!(status(&r, rel), s);
    }
    assert_eq!(r["counts"], json!({ "different": 1, "only_a": 1, "only_b": 1, "same": 1 }));
    // Same size and written moments apart: dates cannot tell these two apart, which is why `content` exists.
    assert_eq!(status(&get("size_date"), "sub/mudou.txt"), "same");
    let e = lab.call("files.compare_folders", json!({ "a": lab.at("a"), "b": lab.at("a") })).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidInput);
}

#[test]
fn hashes_and_verifies() {
    let lab = Lab::new();
    let a = lab.write("d/abc.txt", "abc");
    lab.write("d/sub/não.txt", "olá");
    let all = ["md5", "sha1", "sha256", "sha512", "blake3", "crc32"];
    let r = lab.call("files.hash", json!({ "paths": [a], "algorithms": all })).unwrap();
    let h = &r["files"][0]["hashes"];
    assert_eq!(h["md5"], "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(h["crc32"], "352441c2");
    assert_eq!(h["sha256"], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    let out = lab.run("files.checksum_file", std::slice::from_ref(&a), json!({})).unwrap().outputs;
    assert_eq!(name(&out[0]), "abc.txt.sha256");
    assert_eq!(fs::read_to_string(&out[0]).unwrap(), format!("{}  abc.txt\n", h["sha256"].as_str().unwrap()));

    for algorithm in ["sha256", "blake3", "md5", "sha1", "sha512"] {
        let sums = lab.run("files.checksum_file", &[lab.at("d")], json!({ "algorithm": algorithm })).unwrap().outputs;
        let text = fs::read_to_string(&sums[0]).unwrap();
        assert!(text.contains("  d/sub/não.txt\n"), "{text}");
        let beside = lab.write(name(&sums[0]), &text);
        let r = lab.call("files.verify", json!({ "path": beside })).unwrap();
        let expected = json!({ "ok": 2, "mismatch": 0, "missing": 0, "unreadable": 0, "unsafe": 0 });
        assert_eq!(r["counts"], expected, "{algorithm}");
    }
    fs::write(lab.at("d/abc.txt"), "abd").unwrap();
    fs::rename(lab.at("d/sub/não.txt"), lab.at("d/sub/outro.txt")).unwrap();
    let extra = format!("{}{}  ../fora.txt\n", lab.read("d.sha256"), "0".repeat(64));
    let r = lab.call("files.verify", json!({ "path": lab.write("d.sha256", extra) })).unwrap();
    assert_eq!(r["counts"], json!({ "ok": 0, "mismatch": 1, "missing": 1, "unreadable": 0, "unsafe": 1 }));
    let junk = lab.write("junk.sha256", "nothing here");
    assert_eq!(lab.call("files.verify", json!({ "path": junk })).unwrap_err().code, ErrorCode::InvalidInput);
    assert!(lab.cancelled("files.hash", json!({ "paths": [a], "algorithms": ["md5"] })));
}

#[test]
fn splits_and_joins() {
    let lab = Lab::new();
    let data: Vec<u8> = (0..250_001u32).map(|i| (i % 251) as u8).collect();
    let input = lab.write("vídeo.mp4", &data);
    let parts = lab.run("files.split", std::slice::from_ref(&input), json!({ "part_size": 100_000 })).unwrap().outputs;
    let names: Vec<&str> = parts.iter().map(|p| name(p)).collect();
    assert_eq!(names, ["vídeo.mp4.001", "vídeo.mp4.002", "vídeo.mp4.003", "vídeo.mp4.sha256"]);
    assert_eq!(fs::metadata(&parts[2]).unwrap().len(), 50_001);

    // One part is enough to find the others, whichever it is.
    let join = |given: &[std::path::PathBuf]| lab.run("files.join", given, json!({}));
    for given in [&parts[..1], &parts[1..2], &parts[..]] {
        let out = join(given).unwrap();
        assert_eq!(name(&out.outputs[0]), "vídeo.mp4");
        assert_eq!(fs::read(&out.outputs[0]).unwrap(), data);
        assert_eq!(out.note.unwrap().code, "joined_verified");
    }
    let good = fs::read(&parts[1]).unwrap();
    let mut bad = good.clone();
    bad[5] ^= 1;
    fs::write(&parts[1], bad).unwrap();
    let e = join(&parts[..1]).unwrap_err();
    assert!(e.code == ErrorCode::Corrupt && e.detail.contains(".002"), "{e}");
    fs::write(&parts[1], &good[..good.len() - 1]).unwrap();
    assert_eq!(join(&parts[..1]).unwrap_err().code, ErrorCode::Corrupt);
    fs::write(&parts[1], &good).unwrap();

    // Only the checksum list can tell that the last part is not there.
    fs::rename(&parts[2], lab.at("away")).unwrap();
    let e = join(&parts[..1]).unwrap_err();
    assert!(e.code == ErrorCode::NotFound && e.detail.contains(".003"), "{e}");
    fs::rename(lab.at("away"), &parts[2]).unwrap();
    fs::rename(&parts[3], lab.at("sums")).unwrap();
    assert_eq!(join(&parts[..1]).unwrap().note.unwrap().code, "joined_unverified");
    fs::rename(&parts[1], lab.at("away")).unwrap();
    assert_eq!(join(&parts[..1]).unwrap_err().code, ErrorCode::NotFound);

    let code = |v: Value| lab.run("files.split", std::slice::from_ref(&input), v).unwrap_err().code;
    assert_eq!(code(json!({})), ErrorCode::NothingToDo);
    assert_eq!(code(json!({ "part_size": 10 })), ErrorCode::InvalidParam);
    assert_eq!(code(json!({ "part_size": 0 })), ErrorCode::InvalidParam);
    assert_eq!(join(&[input]).unwrap_err().code, ErrorCode::InvalidInput);
}

#[test]
fn encrypts_and_decrypts() {
    let lab = Lab::new();
    let text = "segredo ".repeat(20_000);
    let input = lab.write("diário.txt", &text);
    let pw = "correto cavalo";
    let out = lab.run("files.encrypt", &[input], json!({ "password": pw, "confirm": pw })).unwrap();
    let locked = &out.outputs[0];
    assert_eq!(name(locked), "diário.txt.age");
    let raw = fs::read(locked).unwrap();
    assert!(raw.starts_with(b"age-encryption.org/v1\n-> scrypt "));
    assert!(!raw.windows(7).any(|w| w == b"segredo"));
    let back = lab.run("files.decrypt", std::slice::from_ref(locked), json!({ "password": pw })).unwrap();
    assert_eq!(name(&back.outputs[0]), "diário.txt");
    assert_eq!(fs::read_to_string(&back.outputs[0]).unwrap(), text);

    let code = |p: &Path, pw: &str| lab.run("files.decrypt", &[p.into()], json!({ "password": pw })).unwrap_err().code;
    assert_eq!(code(locked, "errada"), ErrorCode::WrongPassword);
    let cut = lab.write("cut.age", &raw[..raw.len() - 100]);
    assert_eq!(code(&cut, pw), ErrorCode::Corrupt);
    assert_eq!(code(&lab.write("x.age", "just text"), "x"), ErrorCode::Unsupported);
    assert_eq!(code(&lab.write("e.age", ""), "x"), ErrorCode::Unsupported);
    // A header demanding hours of work.
    let at = raw.windows(4).position(|w| w == b" 18\n").unwrap();
    let mut costly = raw.clone();
    costly[at + 1..at + 3].copy_from_slice(b"40");
    assert_eq!(code(&lab.write("costly.age", costly), "x"), ErrorCode::TooLarge);
    let e = lab.run("files.encrypt", &[cut], json!({ "password": "a", "confirm": "b" })).unwrap_err();
    assert_eq!(e.param.as_deref(), Some("confirm"));
}

#[test]
fn converts_encodings() {
    let lab = Lab::new();
    let text = "Ação e reação: não é difícil.\r\nSegunda linha, com informações.\r\n";
    let input = lab.write("legenda.srt", encoding_rs::WINDOWS_1252.encode(text).0);
    let out = lab.run("files.encoding", std::slice::from_ref(&input), json!({})).unwrap();
    assert_eq!(name(&out.outputs[0]), "legenda.srt");
    assert_eq!(fs::read_to_string(&out.outputs[0]).unwrap(), text);
    let note = out.note.unwrap();
    assert_eq!((note.code, note.args["from"].as_str()), ("encoding_detected", "windows-1252"));
    let out = lab.run("files.encoding", std::slice::from_ref(&input), json!({ "to": "utf-16le", "newline": "lf" })).unwrap();
    let units: Vec<u16> = fs::read(&out.outputs[0]).unwrap().chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), format!("\u{feff}{}", text.replace("\r\n", "\n")));
    let kanji = lab.write("k.txt", "漢字");
    assert_eq!(lab.run("files.encoding", &[kanji], json!({ "to": "windows-1252" })).unwrap_err().code, ErrorCode::InvalidParam);
    let binary = lab.write("b.txt", [0u8, 1, 2, 3, 0xff, 0, 0]);
    assert_eq!(lab.run("files.encoding", std::slice::from_ref(&binary), json!({})).unwrap_err().code, ErrorCode::Unsupported);

    let size = fs::metadata(&input).unwrap().len();
    assert_eq!(xnz_files::read_text(&input, size).unwrap(), text);
    assert_eq!(xnz_files::read_text(&out.outputs[0], 1000).unwrap(), text.replace("\r\n", "\n"));
    assert_eq!(xnz_files::read_text(&input, size - 1).unwrap_err().code, ErrorCode::TooLarge);
    assert_eq!(xnz_files::read_text(&binary, 1000).unwrap_err().code, ErrorCode::Unsupported);
    assert_eq!(xnz_files::read_text(&lab.at("nope"), 1000).unwrap_err().code, ErrorCode::NotFound);
}

fn row<'a>(report: &'a Value, label: &str) -> Option<&'a Value> {
    let groups = report["groups"].as_array().unwrap();
    groups.iter().flat_map(|g| g["rows"].as_array().unwrap()).find(|r| r["label"] == label).map(|r| &r["value"])
}

#[test]
fn describes_files_and_folders() {
    let lab = Lab::new();
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let info = |n: &str, data: &[u8]| lab.run("files.info", &[lab.write(n, data)], json!({})).unwrap().report.unwrap();
    let r = info("d/ok.png", png);
    assert_eq!(row(&r, "real_type").unwrap(), "image/png");
    assert_eq!((row(&r, "type_warning"), row(&r, "size").unwrap()), (None, &json!(16)));
    assert_eq!(row(&r, "sha256").unwrap().as_str().unwrap().len(), 64);
    assert_eq!(row(&info("d/fake.jpg", png), "type_warning").unwrap(), "extension_mismatch");
    let exe = [&b"MZ\x90\0"[..], &[0; 100]].concat();
    assert_eq!(row(&info("d/fatura.pdf", &exe), "type_warning").unwrap(), "disguised_program");
    assert_eq!(row(&info("d/setup.exe", &exe), "type_warning"), None);
    assert_eq!(row(&info("d/page.pdf", b"<html>error 404</html>"), "type_warning").unwrap(), "extension_mismatch");
    assert_eq!(row(&info("d/notes.txt", "olá".as_bytes()), "type_warning"), None);
    assert_eq!(row(&info("d/zero", b""), "size").unwrap(), 0);
    let r = lab.run("files.info", &[lab.at("d")], json!({})).unwrap().report.unwrap();
    assert_eq!((row(&r, "files").unwrap(), row(&r, "folders").unwrap()), (&json!(7), &json!(0)));
    assert!(lab.run("files.info", &[lab.at("missing")], json!({})).is_err());
}

#[test]
fn changes_dates_on_a_copy() {
    let lab = Lab::new();
    let input = lab.write("foto.jpg", "data");
    let when = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options().write(true).open(&input).unwrap().set_modified(when).unwrap();
    let out = lab.run("files.timestamps", std::slice::from_ref(&input), json!({ "created": "1999-12-31 23:59" })).unwrap();
    let m = fs::metadata(&out.outputs[0]).unwrap();
    assert_eq!(m.modified().unwrap(), when, "a blank field keeps the original date");
    let created = jiff::Timestamp::try_from(m.created().unwrap()).unwrap().to_zoned_datetime(jiff::tz::TimeZone::system());
    assert_eq!(created.strftime("%Y-%m-%d %H:%M").to_string(), "1999-12-31 23:59");
    assert_eq!(fs::read(&out.outputs[0]).unwrap(), b"data");
    assert_eq!(fs::metadata(&input).unwrap().modified().unwrap(), when);
    let e = lab.run("files.timestamps", std::slice::from_ref(&input), json!({ "modified": "31/12/1999" })).unwrap_err();
    assert_eq!((e.code, e.param.as_deref()), (ErrorCode::InvalidParam, Some("modified")));
    assert_eq!(lab.run("files.timestamps", &[input], json!({})).unwrap_err().code, ErrorCode::NothingToDo);
}

#[test]
fn lists_a_folder() {
    let lab = Lab::new();
    lab.write("Meus.docs/b/foto 10.png", vec![0; 1500]);
    lab.write("Meus.docs/b/foto 2.png", "x");
    lab.write("Meus.docs/a, é.txt", "abc");
    let get = |p: Value| {
        let out = lab.run("files.listing", &[lab.at("Meus.docs")], p).unwrap().outputs;
        assert!(name(&out[0]).starts_with("Meus.docs."));
        fs::read_to_string(&out[0]).unwrap()
    };
    let expected = "Meus.docs\n├── b/\n│   ├── foto 2.png (1 B)\n│   └── foto 10.png (1.5 KB)\n└── a, é.txt (3 B)\n";
    assert_eq!(get(json!({})), expected);
    let csv = get(json!({ "format": "csv" }));
    assert!(csv.starts_with("\u{feff}path,name,type,size,modified\r\n"));
    assert!(csv.contains("\r\n\"a, é.txt\",\"a, é.txt\",file,3,2"), "{csv}");
    assert!(csv.contains("b,b,folder,,"));
    assert_eq!(get(json!({ "format": "md", "sizes": false, "depth": 1 })), "# Meus.docs\n\n- **b/**\n- a, é.txt\n");
    assert_eq!(get(json!({ "files": false })), "Meus.docs\n└── b/\n");
}

#[test]
fn base64_both_ways() {
    let lab = Lab::new();
    let bytes: Vec<u8> = (0..=255).collect();
    let input = lab.write("ícone.bin", &bytes);
    let r = lab.call("files.to_base64", json!({ "path": input, "data_uri": true })).unwrap();
    let text = r["text"].as_str().unwrap();
    assert!(text.starts_with("data:application/octet-stream;base64,AAEC"));
    let target = lab.at("saída.bin");
    let r = lab.call("files.from_base64", json!({ "text": text, "path": target })).unwrap();
    assert_eq!((r["size"].as_u64(), fs::read(&target).unwrap()), (Some(256), bytes));
    let e = lab.call("files.from_base64", json!({ "text": "YWJj", "path": target })).unwrap_err();
    assert_eq!((e.code, fs::metadata(&target).unwrap().len()), (ErrorCode::InvalidInput, 256));
    for (text, path) in [("@@@", "x.bin"), ("YWJj", "nul"), ("YWJj", "a:b"), ("YWJj", "no/such/folder.bin")] {
        assert!(lab.call("files.from_base64", json!({ "text": text, "path": lab.at(path) })).is_err(), "{text} {path}");
    }
    assert!(!lab.at("x.bin").exists());
    let big = lab.at("big.bin");
    fs::File::create(&big).unwrap().set_len(20_000_001).unwrap();
    assert_eq!(lab.call("files.to_base64", json!({ "path": big })).unwrap_err().code, ErrorCode::TooLarge);
}

#[test]
fn measures_disk_usage() {
    let lab = Lab::new();
    lab.write("d/grande/filme.mkv", vec![0; 500_000]);
    lab.write("d/grande/sub/x.mkv", vec![0; 100_000]);
    lab.write("d/a.txt", vec![0; 1000]);
    for i in 0..60 {
        lab.write(&format!("d/muitos/{i}.dat"), vec![0; 1000 + i]);
    }
    let r = lab.call("files.disk_usage", json!({ "path": lab.at("d"), "depth": 2 })).unwrap();
    let t = &r["tree"];
    let many: u64 = (0..60).map(|i| 1000 + i).sum();
    let totals = (t["size"].as_u64(), t["files"].as_u64(), t["dirs"].as_u64());
    assert_eq!(totals, (Some(601_000 + many), Some(63), Some(3)));
    let kids = t["children"].as_array().unwrap();
    assert_eq!(kids.iter().map(|k| k["name"].as_str().unwrap()).collect::<Vec<_>>(), ["grande", "muitos", "a.txt"]);
    assert_eq!(kids[0]["children"][0]["name"], "filme.mkv");
    let shown: u64 = kids[1]["children"].as_array().unwrap().iter().map(|c| c["size"].as_u64().unwrap()).sum();
    let rest = &kids[1]["rest"];
    assert_eq!((&rest["items"], shown + rest["size"].as_u64().unwrap()), (&json!(20), many));
    assert_eq!(r["largest_files"][0]["size"], 500_000);
    assert_eq!(r["by_extension"][0], json!({ "ext": "mkv", "files": 2, "size": 600_000 }));
    assert!(lab.cancelled("files.disk_usage", json!({ "path": lab.at("d") })));
    assert_eq!(lab.call("files.disk_usage", json!({ "path": lab.at("d/none") })).unwrap_err().code, ErrorCode::NotFound);
}
