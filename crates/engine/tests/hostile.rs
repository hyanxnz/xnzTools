//! Every file tool against files that lie about what they are. A tool may refuse or, when it treats
//! files as plain bytes, succeed; it may not crash, hang, touch the input or leave debris behind.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use xnz_core::*;
use xnz_engine::registry;

const NAMES: [(FileKind, &[&str]); 8] = [
    (FileKind::Image, &["a.png", "b.jpg", "c.webp", "d.gif", "e.tiff", "f.bmp"]),
    (FileKind::Svg, &["a.svg"]),
    (FileKind::Pdf, &["a.pdf"]),
    (FileKind::Video, &["a.mp4"]),
    (FileKind::Audio, &["a.mp3"]),
    (FileKind::Archive, &["a.zip", "b.7z", "c.tar.gz"]),
    (FileKind::Text, &["a.csv", "b.json"]),
    (FileKind::Any, &["a.bin", "b.xnzenc"]),
];

/// The right first bytes for the extension, followed by nonsense.
fn liar(name: &str, len: usize) -> Vec<u8> {
    let head: &[u8] = match name.rsplit('.').next().unwrap() {
        "png" => b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\x7f\xff\xff\xff\x7f\xff\xff\xff\x08\x06\0\0\0",
        "jpg" => b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xff\xc0\0\x11\x08\xff\xff\xff\xff\x03",
        "webp" => b"RIFF\xff\xff\xff\x7fWEBPVP8X\n\0\0\0\x10\0\0\0\xff\xff\xff\xff\xff\xff",
        "gif" => b"GIF89a\xff\xff\xff\xff\xf7\0\0",
        "tiff" => b"II*\0\x08\0\0\0\xff\xff",
        "bmp" => b"BM\xff\xff\xff\xff\0\0\0\0\x36\0\0\0\x28\0\0\0\xff\xff\xff\x7f\xff\xff\xff\x7f\x01\0\x20\0",
        "svg" => b"<svg xmlns='http://www.w3.org/2000/svg' width='999999999' height='999999999'><g><g>",
        "pdf" => b"%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 1 0 R>>endobj\nxref\n0 99999999\ntrailer<</Root 1 0 R/Size 99999999>>\nstartxref\n9\n%%EOF",
        "mp4" => b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom\xff\xff\xff\xffmoov",
        "mp3" => b"ID3\x04\0\0\x7f\x7f\x7f\x7f",
        "zip" => b"PK\x03\x04\x14\0\0\0\x08\0",
        "7z" => b"7z\xbc\xaf\x27\x1c\0\x04\xff\xff\xff\xff",
        "gz" => b"\x1f\x8b\x08\0\0\0\0\0\0\x03",
        "json" => b"[[[[[[[[[[",
        _ => b"\xff\xfe\0\xd8",
    };
    let mut x = 0x9e37_79b9_u32;
    let noise = std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    });
    head.iter().copied().chain(noise).take(len).collect()
}

fn inputs(dir: &Path, kinds: &[FileKind]) -> Vec<PathBuf> {
    let mut out = vec![];
    for (kind, names) in NAMES {
        if kinds.contains(&kind) {
            for (sort, len) in [("empty", 0), ("short", 11), ("noise", 6000)] {
                for n in names {
                    let p = dir.join(format!("{sort}-{n}"));
                    std::fs::write(&p, liar(n, len)).unwrap();
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Something valid for parameters that can't be left empty.
fn params(spec: &ToolSpec, dir: &Path) -> Map<String, Value> {
    let mut map = Map::new();
    for p in &spec.params {
        let v = match p.kind {
            ParamKind::Password => "uma senha de teste 1".into(),
            ParamKind::Text { .. } if p.required => "x".into(),
            ParamKind::Pages if p.required => "1".into(),
            ParamKind::File { .. } => dir.join("noise-a.png").to_string_lossy().into_owned(),
            _ => continue,
        };
        map.insert(p.key.into(), v.into());
    }
    map
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| (e.path().to_path_buf(), std::fs::read(e.path()).unwrap()))
        .collect()
}

/// Splits the catalogue so the parts run at the same time.
fn check(part: usize) {
    let t = tempfile::tempdir().unwrap();
    let engine = Engine::new(registry(), Env::at(t.path().join("data")), Arc::new(()));
    let has_ffmpeg = std::process::Command::new("ffmpeg").arg("-version").output().is_ok();
    let mut problems = vec![];
    let mut ran = 0;
    let file_tools = engine.registry.tools().iter().filter(|d| matches!(d.runner, Runner::Each(_) | Runner::Collect(_)));
    for (i, def) in file_tools.enumerate() {
        let spec = &def.spec;
        if i % 4 != part || (spec.requires.contains(&Component::Ffmpeg) && !has_ffmpeg) {
            continue;
        }
        let dir = t.path().join(spec.id);
        let out = t.path().join(format!("{}-out", spec.id));
        std::fs::create_dir(&dir).unwrap();
        let files = inputs(&dir, &spec.accepts);
        if files.is_empty() {
            continue;
        }
        std::fs::write(dir.join("noise-a.png"), liar("a.png", 6000)).unwrap();
        let before = snapshot(&dir);
        let start = Instant::now();
        let groups: Vec<Vec<PathBuf>> = if spec.arity == Arity::Collect {
            files.chunks(2.max(spec.min_inputs)).map(<[_]>::to_vec).collect()
        } else {
            vec![files]
        };
        for g in groups {
            let req = JobRequest {
                tool: spec.id.into(),
                inputs: g.iter().cloned().map(Into::into).collect(),
                params: params(spec, &dir),
                output: OutputOptions { dir: Some(out.clone()), ..Default::default() },
            };
            match engine.run(&req) {
                Ok(sum) => {
                    ran += sum.done + sum.failed;
                    for (n, e) in sum.errors.iter().filter(|(_, e)| e.code == ErrorCode::Internal) {
                        problems.push(format!("{} {}: {}", spec.id, g[*n].file_name().unwrap().to_string_lossy(), e.detail));
                    }
                }
                Err(e) if e.code == ErrorCode::Internal || e.code == ErrorCode::InvalidParam => {
                    problems.push(format!("{}: {e}", spec.id))
                }
                Err(_) => ran += 1,
            }
        }
        if start.elapsed() > Duration::from_secs(25) {
            problems.push(format!("{} took {:?}", spec.id, start.elapsed()));
        }
        if snapshot(&dir) != before {
            problems.push(format!("{} changed its input folder", spec.id));
        }
        if let Some(e) =
            std::fs::read_dir(&out).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with(".xnz"))
        {
            problems.push(format!("{} left {}", spec.id, e.path().display()));
        }
    }
    assert!(ran > 50, "only {ran} runs");
    assert!(problems.is_empty(), "{} problems\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn lying_files_1() {
    check(0);
}
#[test]
fn lying_files_2() {
    check(1);
}
#[test]
fn lying_files_3() {
    check(2);
}
#[test]
fn lying_files_4() {
    check(3);
}
