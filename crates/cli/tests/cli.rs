//! Runs the real program on generated files.

use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

fn xnz(data: &Path) -> Command {
    let mut c = Command::cargo_bin("xnz").unwrap();
    c.env("XNZ_DATA_DIR", data).args(["--lang", "en"]);
    c
}
fn stdout(c: &mut Command) -> String {
    String::from_utf8(c.assert().success().get_output().stdout.clone()).unwrap()
}
/// A bitmap needs no encoder to write by hand.
fn bmp(path: &Path, w: u32, h: u32) {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = b"BM".to_vec();
    for v in [size, 0, 54, 40, w, h] {
        b.extend(v.to_le_bytes());
    }
    b.extend([1, 0, 24, 0]);
    b.extend([0; 24]);
    b.extend((0..row * h).map(|i| (i % 251) as u8));
    std::fs::write(path, b).unwrap();
}

#[test]
fn converts_a_pattern_into_a_folder_and_keeps_originals() {
    let t = tempfile::tempdir().unwrap();
    let files = t.path().join("fotos ção");
    std::fs::create_dir(&files).unwrap();
    for n in ["a", "b"] {
        bmp(&files.join(format!("{n}.bmp")), 40, 30);
    }
    std::fs::write(files.join("notas.txt"), "x").unwrap();
    let out = t.path().join("out");
    let text = stdout(
        xnz(t.path())
            .args(["run", "image.convert", "-p", "format=png", "--name", "{name}-{n:2}", "-o"])
            .arg(&out)
            .arg(files.join("*.bmp")),
    );
    let mut made: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    made.sort();
    assert_eq!(made, ["a-01.png", "b-02.png"]);
    assert!(std::fs::read(out.join("a-01.png")).unwrap().starts_with(b"\x89PNG"));
    assert_eq!(text.lines().count(), 2, "{text}");
    assert_eq!(std::fs::read_dir(&files).unwrap().count(), 3);
}

#[test]
fn one_broken_file_fails_alone() {
    let t = tempfile::tempdir().unwrap();
    bmp(&t.path().join("good.bmp"), 8, 8);
    std::fs::write(t.path().join("bad.png"), "not an image").unwrap();
    let run = xnz(t.path())
        .args(["run", "image.convert", "--json", "-p", "format=png", "-o"])
        .arg(t.path().join("out"))
        .args([t.path().join("good.bmp"), t.path().join("bad.png")])
        .assert()
        .code(1);
    let sum: Value = serde_json::from_slice(&run.get_output().stdout).unwrap();
    assert_eq!((sum["done"].as_u64(), sum["failed"].as_u64()), (Some(1), Some(1)));
    assert!(String::from_utf8_lossy(&run.get_output().stderr).contains("bad.png"));
}

#[test]
fn text_tools_read_arguments_and_pipes() {
    let t = tempfile::tempdir().unwrap();
    let piped = stdout(xnz(t.path()).args(["text", "dev.json", "-p", "mode=minify"]).write_stdin("{ \"b\": [1, 2] }\r\n"));
    assert_eq!(piped.trim_end(), r#"{"b":[1,2]}"#);
    xnz(t.path()).args(["text", "dev.json", "{ nope"]).assert().code(1);
}

#[test]
fn wrong_usage_is_explained_and_changes_nothing() {
    let t = tempfile::tempdir().unwrap();
    bmp(&t.path().join("a.bmp"), 8, 8);
    for (args, says) in [
        (vec!["run", "image.convrt", "a.bmp"], "image.convrt"),
        (vec!["run", "image.convert", "-p", "formt=png", "a.bmp"], "formt"),
        (vec!["run", "image.convert", "-p", "format=nope", "a.bmp"], "format"),
        (vec!["run", "dev.json", "a.bmp"], "xnz text dev.json"),
        (vec!["info", "qrcode"], "general.qr"),
        (vec!["workflow", "run", "none", "a.bmp"], "none"),
    ] {
        let run = xnz(t.path()).current_dir(t.path()).args(&args).assert().code(2);
        let err = String::from_utf8_lossy(&run.get_output().stderr).into_owned();
        assert!(err.contains(says), "{args:?}: {err}");
    }
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 1);
}

#[test]
fn passwords_come_from_the_environment() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("nota.txt"), "segredo").unwrap();
    let list = stdout(xnz(t.path()).args(["info", "files.encrypt", "--json"]));
    let spec: Value = serde_json::from_str(&list).unwrap();
    let key =
        spec["params"].as_array().unwrap().iter().find(|p| p["type"] == "password").unwrap()["key"].as_str().unwrap().to_string();
    let missing = xnz(t.path())
        .args(["run", "files.encrypt", "-p", &format!("{key}=env:XNZ_NOT_SET")])
        .arg(t.path().join("nota.txt"))
        .assert()
        .code(2);
    assert!(String::from_utf8_lossy(&missing.get_output().stderr).contains("XNZ_NOT_SET"));
    xnz(t.path())
        .env("XNZ_TEST_PASS", "uma frase bem longa 42")
        .args(["run", "files.encrypt", "-p", &format!("{key}=env:XNZ_TEST_PASS"), "-o"])
        .arg(t.path().join("out"))
        .arg(t.path().join("nota.txt"))
        .assert()
        .success();
    let made = std::fs::read_dir(t.path().join("out")).unwrap().next().unwrap().unwrap().path();
    assert!(!std::fs::read(made).unwrap().windows(7).any(|w| w == b"segredo"));
}

#[test]
fn runs_a_template_and_an_exported_workflow() {
    let t = tempfile::tempdir().unwrap();
    bmp(&t.path().join("a.bmp"), 2400, 60);
    let listed = stdout(xnz(t.path()).args(["workflow", "list"]));
    assert!(listed.contains("web_images") && listed.contains("image.resize"), "{listed}");
    xnz(t.path())
        .args(["workflow", "run", "web_images", "-o"])
        .arg(t.path().join("one"))
        .arg(t.path().join("a.bmp"))
        .assert()
        .success();
    assert!(t.path().join("one/a.webp").is_file());

    let wf = r#"{"name":"x","steps":[{"tool":"image.resize","params":{"width":100},"enabled":true},{"tool":"image.convert","params":{"format":"png"},"enabled":true}]}"#;
    std::fs::write(t.path().join("x.json"), wf).unwrap();
    xnz(t.path())
        .args(["workflow", "run"])
        .arg(t.path().join("x.json"))
        .arg("-o")
        .arg(t.path().join("two"))
        .arg(t.path().join("a.bmp"))
        .assert()
        .success();
    let png = std::fs::read(t.path().join("two/a.png")).unwrap();
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 100);
}

#[test]
fn every_tool_can_be_described() {
    let t = tempfile::tempdir().unwrap();
    let all: Value = serde_json::from_str(&stdout(xnz(t.path()).args(["list", "--json"]))).unwrap();
    let doc = stdout(xnz(t.path()).args(["catalog", "--markdown"]));
    let all = all.as_array().unwrap();
    assert!(all.len() > 100);
    for s in all {
        assert!(doc.contains(&format!("`{}`", s["id"].as_str().unwrap())), "{}", s["id"]);
    }
    assert!(
        doc.lines().filter(|l| l.contains(" | `")).all(|l| l.split(" | ").take(3).all(|c| c.len() > 2)),
        "a tool without words"
    );
}

#[test]
fn joining_names_the_bad_file_not_the_first() {
    let t = tempfile::tempdir().unwrap();
    let (good, bad) = (t.path().join("good.bmp"), t.path().join("bad.bmp"));
    bmp(&good, 40, 30);
    std::fs::write(&bad, b"BM nonsense").unwrap();
    let run = xnz(t.path()).args(["run", "pdf.from_images"]).args([&good, &bad]).assert().failure();
    let said = String::from_utf8(run.get_output().stderr.clone()).unwrap();
    assert!(said.starts_with(bad.to_str().unwrap()), "{said}");
}
