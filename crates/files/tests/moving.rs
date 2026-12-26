//! Tools that move things: nothing may get lost, whatever happens.

mod common;

use common::Lab;
use serde_json::{Value, json};
use std::fs;
use xnz_core::ErrorCode;

fn plan_names(v: &Value) -> Vec<&str> {
    v["items"].as_array().unwrap().iter().map(|i| i["new_name"].as_str().unwrap()).collect()
}

#[test]
fn renames_and_undoes() {
    let lab = Lab::new();
    let a = lab.write("f/São João 1.JPG", "1");
    let b = lab.write("f/São João 2.JPG", "2");
    let rules = json!([
        { "type": "replace", "find": "são joão", "with": "Festa" },
        { "type": "number", "start": 7, "padding": 3, "place": "start", "separator": "_" },
        { "type": "extension", "mode": "lower" },
    ]);
    let args = json!({ "paths": [a, b], "rules": rules });
    let plan = lab.call("files.rename_plan", args.clone()).unwrap();
    assert_eq!(plan_names(&plan), ["007_Festa 1.jpg", "008_Festa 2.jpg"]);
    assert_eq!(lab.files("f"), ["São João 1.JPG", "São João 2.JPG"], "planning must not touch anything");

    let done = lab.call("files.rename_apply", args.clone()).unwrap();
    assert_eq!(done["renamed"], 2);
    assert_eq!(lab.files("f"), ["007_Festa 1.jpg", "008_Festa 2.jpg"]);
    assert_eq!(lab.read("f/007_Festa 1.jpg"), "1");
    // The files the plan was about are gone now.
    assert!(lab.call("files.rename_apply", args).is_err());

    let listed = lab.call("files.journals", json!({})).unwrap();
    assert_eq!((&listed["items"][0]["journal_id"], &listed["items"][0]["can_undo"]), (&done["journal_id"], &json!(true)));
    let undone = lab.call("files.undo_moves", json!({ "journal_id": done["journal_id"] })).unwrap();
    assert_eq!(undone["restored"], 2);
    assert_eq!(lab.files("f"), ["São João 1.JPG", "São João 2.JPG"]);
    assert_eq!(lab.read("f/São João 2.JPG"), "2");
}

#[test]
fn chains_and_case_changes() {
    let lab = Lab::new();
    let paths = ["1.txt", "2.txt", "3.txt"].map(|n| lab.write(&format!("f/{n}"), n));
    // 1→2, 2→3, 3→4: every step but the last is blocked until the next one is out of the way.
    let up = json!([{ "type": "remove", "count": 1 }, { "type": "number", "start": 2, "separator": "" }]);
    let r = lab.call("files.rename_apply", json!({ "paths": paths, "rules": up })).unwrap();
    assert_eq!(lab.files("f"), ["2.txt", "3.txt", "4.txt"]);
    assert_eq!((lab.read("f/2.txt"), lab.read("f/4.txt")), ("1.txt".into(), "3.txt".into()));
    lab.call("files.undo_moves", json!({ "journal_id": r["journal_id"] })).unwrap();
    assert_eq!(lab.read("f/3.txt"), "3.txt");

    let args = json!({ "paths": [lab.at("f/1.txt")], "rules": [{ "type": "extension", "mode": "upper" }] });
    lab.call("files.rename_apply", args).unwrap();
    assert_eq!(lab.files("f"), ["1.TXT", "2.txt", "3.txt"]);
}

#[test]
fn conflicts_block_everything() {
    let lab = Lab::new();
    let a = lab.write("f/a1.txt", "a");
    let b = lab.write("f/b1.txt", "b");
    lab.write("f/z.txt", "bystander");
    let status = |rules: Value| {
        let args = json!({ "paths": [a, b], "rules": rules });
        let plan = lab.call("files.rename_plan", args.clone()).unwrap();
        assert_ne!(plan["problems"], 0);
        assert_eq!(lab.call("files.rename_apply", args).unwrap_err().code, ErrorCode::InvalidInput);
        plan["items"][0]["reason"].as_str().unwrap().to_string()
    };
    assert_eq!(status(json!([{ "type": "template", "pattern": "same" }])), "duplicate");
    assert_eq!(status(json!([{ "type": "template", "pattern": "nul" }])), "reserved");
    assert_eq!(status(json!([{ "type": "template", "pattern": "a?b" }])), "illegal_characters");
    assert_eq!(status(json!([{ "type": "insert", "text": "x".repeat(300) }])), "too_long");
    assert_eq!(status(json!([{ "type": "template", "pattern": "../x" }])), "illegal_characters");
    let z = json!({ "paths": [a], "rules": [{ "type": "template", "pattern": "z" }] });
    assert_eq!(lab.call("files.rename_plan", z.clone()).unwrap()["items"][0]["reason"], "exists");
    assert!(lab.call("files.rename_apply", z).is_err());
    assert_eq!(lab.files("f"), ["a1.txt", "b1.txt", "z.txt"]);
    assert_eq!(lab.read("f/z.txt"), "bystander");

    let bad = json!([{ "type": "replace", "find": "(", "with": "", "regex": true }]);
    let e = lab.call("files.rename_plan", json!({ "paths": [a], "rules": bad })).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidParam);
}

#[test]
fn folder_and_its_contents_together() {
    let lab = Lab::new();
    let file = lab.write("x/pai/filho/neto.txt", "x");
    let paths = [lab.at("x/pai"), lab.at("x/pai/filho"), file];
    let args = json!({ "paths": paths, "rules": [{ "type": "case", "mode": "upper" }] });
    let r = lab.call("files.rename_apply", args).unwrap();
    assert_eq!(lab.files("x"), ["PAI/FILHO/NETO.txt"]);
    lab.call("files.undo_moves", json!({ "journal_id": r["journal_id"] })).unwrap();
    assert_eq!(lab.files("x"), ["pai/filho/neto.txt"]);
}

#[cfg(windows)]
#[test]
fn a_failure_midway_rolls_back() {
    use std::os::windows::fs::OpenOptionsExt;
    let lab = Lab::new();
    let paths: Vec<_> = (1..=5).map(|i| lab.write(&format!("f/{i}.txt"), i.to_string())).collect();
    let args = json!({ "paths": paths, "rules": [{ "type": "insert", "text": "novo " }] });
    // Open without sharing deletion, so it cannot be renamed.
    let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&paths[3]).unwrap();
    assert!(lab.call("files.rename_apply", args.clone()).is_err());
    drop(lock);
    assert_eq!(lab.files("f"), ["1.txt", "2.txt", "3.txt", "4.txt", "5.txt"]);
    assert_eq!(lab.read("f/3.txt"), "3");
    assert_eq!(lab.call("files.rename_apply", args).unwrap()["renamed"], 5);
}

#[test]
fn undo_never_overwrites() {
    let lab = Lab::new();
    let a = lab.write("f/a.txt", "old");
    let args = json!({ "paths": [a], "rules": [{ "type": "template", "pattern": "b" }] });
    let r = lab.call("files.rename_apply", args).unwrap();
    lab.write("f/a.txt", "new");
    let u = lab.call("files.undo_moves", json!({ "journal_id": r["journal_id"] }));
    assert!(u.is_err() || u.unwrap()["restored"] == 0);
    assert_eq!((lab.read("f/a.txt"), lab.read("f/b.txt")), ("new".into(), "old".into()));
    for bad in ["../../x", "", "nope", "C:\\x"] {
        assert!(lab.call("files.undo_moves", json!({ "journal_id": bad })).is_err(), "{bad}");
    }
}

#[test]
fn organizes_and_undoes() {
    let lab = Lab::new();
    for n in ["foto.JPG", "doc.pdf", "música.mp3", "App.exe", "atalho.lnk", ".oculto", "x.part"] {
        lab.write(&format!("d/{n}"), n);
    }
    lab.write("d/Images/foto.JPG", "already there");
    lab.write("d/sub/solta.png", "8");
    let before = lab.files("d");
    let labels = json!({ "images": "Images", "documents": "Documentos", "audio": "Áudio" });
    let args = json!({ "folder": lab.at("d"), "scheme": "by_type", "labels": labels });
    let plan = lab.call("files.organize_plan", args.clone()).unwrap();
    assert_eq!(plan["moves"].as_array().unwrap().len(), 3, "{plan:#}");
    assert_eq!(lab.files("d"), before);
    let done = lab.call("files.organize_apply", args).unwrap();
    assert_eq!(done["moved"], 3);
    let after = lab.files("d");
    let expected =
        ["Documentos/doc.pdf", "Áudio/música.mp3", "Images/foto (2).JPG", "App.exe", "atalho.lnk", "sub/solta.png", "x.part"];
    for f in expected {
        assert!(after.contains(&f.to_string()), "{f} in {after:?}");
    }
    assert_eq!(lab.read("d/Images/foto.JPG"), "already there");
    lab.call("files.undo_moves", json!({ "journal_id": done["journal_id"] })).unwrap();
    assert_eq!(lab.files("d"), before);
    assert!(!lab.at("d/Documentos").exists(), "folders made for the move go away with it");
}

#[test]
fn organize_rules_stay_inside() {
    let lab = Lab::new();
    lab.write("d/a.log", "1");
    lab.write("d/b.txt", "2");
    let rule = |dest: &str| json!([{ "match": { "exts": ["log"] }, "dest": dest }]);
    let args = |dest: &str| json!({ "folder": lab.at("d"), "scheme": "rules", "rules": rule(dest) });
    for bad in ["../out", "D:\\x", "/abs", "a/../../b", "\\\\server\\x", ""] {
        assert!(lab.call("files.organize_plan", args(bad)).is_err(), "{bad}");
    }
    lab.call("files.organize_apply", args("Registros/2024")).unwrap();
    assert_eq!(lab.files("d"), ["Registros/2024/a.log", "b.txt"]);
}

#[test]
fn finds_true_duplicates_only() {
    let lab = Lab::new();
    let big = vec![7u8; 100_000];
    for n in ["a.bin", "sub/cópia.bin", "c.bin"] {
        lab.write(&format!("d/{n}"), &big);
    }
    // Same size and same ends, different middle.
    let mut near = big.clone();
    near[50_000] = 8;
    lab.write("d/near.bin", near);
    lab.write("d/zero1", "");
    lab.write("d/zero2", "");
    fs::hard_link(lab.at("d/a.bin"), lab.at("d/hard.bin")).unwrap();

    let r = lab.call("files.duplicates", json!({ "paths": [lab.at("d")] })).unwrap();
    let groups = r["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{r:#}");
    let found: Vec<&str> = groups[0]["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(found.len(), 3, "a hard link is not a copy: {found:?}");
    assert!(!found.iter().any(|f| f.contains("near") || f.contains("zero")));
    assert_eq!((&r["wasted_bytes"], &r["scanned"]), (&json!(200_000), &json!(7)));
    let r = lab.call("files.duplicates", json!({ "paths": [lab.at("d")], "exclude_patterns": ["sub"] })).unwrap();
    assert_eq!(r["groups"][0]["files"].as_array().unwrap().len(), 2);
    assert!(lab.cancelled("files.duplicates", json!({ "paths": [lab.at("d")] })));
    assert!(lab.call("files.duplicates", json!({ "paths": [lab.at("nope")] })).is_err());
}

#[test]
fn finds_empty_folders_and_files() {
    let lab = Lab::new();
    lab.write("d/cheia/a.txt", "x");
    lab.write("d/zero.txt", "");
    lab.write("d/pkg/__init__.py", "");
    for d in ["d/vazia/dentro/fundo", "d/cheia/vazia2", "d/.git/refs/tags"] {
        fs::create_dir_all(lab.at(d)).unwrap();
    }
    let r = lab.call("files.empty", json!({ "path": lab.at("d") })).unwrap();
    let folders: Vec<&str> = r["folders"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(folders, [lab.at("d/cheia/vazia2").to_str().unwrap(), lab.at("d/vazia").to_str().unwrap()]);
    assert_eq!(r["folders"][1]["folders_inside"], 2);
    assert_eq!(r["files"], json!([lab.at("d/zero.txt")]));
}
