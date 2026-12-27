//! Every file tool against files that lie about what they are. A tool may refuse or, when it treats
//! files as plain bytes, succeed; it may not crash, hang, touch the input or leave debris behind.

use serde_json::{Map, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xnz_core::*;
use xnz_engine::registry;

/// No honest input here needs this much at once. A computer with less memory than a lying header
/// asks for would close the app, so the request itself is the failure, wherever the test runs.
const HUGE: usize = 2 << 30;
static ASKED_TOO_MUCH: AtomicBool = AtomicBool::new(false);
static WHO: Mutex<Vec<String>> = Mutex::new(vec![]);

struct Watch;

#[global_allocator]
static WATCH: Watch = Watch;

impl Watch {
    fn note(size: usize) {
        thread_local!(static BUSY: Cell<bool> = const { Cell::new(false) });
        if size < HUGE || BUSY.replace(true) {
            return;
        }
        ASKED_TOO_MUCH.store(true, Ordering::SeqCst);
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        WHO.lock().unwrap().push(format!("{size} bytes at once\n{trace}"));
        BUSY.set(false);
    }
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        Self::note(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        Self::note(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        Self::note(size);
        unsafe { System.realloc(p, l, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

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
            // Alone when possible: next to another bad file, which one is read first is a matter of luck.
            files.chunks(1.max(spec.min_inputs)).map(<[_]>::to_vec).collect()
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
        // The parts share the allocator, so the trace, not the tool being run, says who asked.
        if ASKED_TOO_MUCH.swap(false, Ordering::SeqCst) {
            problems.extend(WHO.lock().unwrap().drain(..));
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

/// Without this, a watcher that sees nothing would look like a clean result.
#[test]
fn the_watcher_works() {
    let watched = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "asks_for_too_much", "--ignored"])
        .output()
        .unwrap();
    assert!(watched.status.success(), "{}", String::from_utf8_lossy(&watched.stdout));
}

/// Runs in a process of its own, where no other test can take the blame.
#[test]
#[ignore = "started by the_watcher_works"]
fn asks_for_too_much() {
    drop(std::hint::black_box(Vec::<u8>::with_capacity(HUGE)));
    assert!(ASKED_TOO_MUCH.load(Ordering::SeqCst));
}

/// A tiny animation whose frames claim to be 65535 pixels wide and tall.
#[test]
fn small_animation_with_giant_frames() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("a.gif");
    let mut gif = b"GIF89a\x0a\0\x0a\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    for _ in 0..2 {
        gif.extend(b"\x21\xf9\x04\0\x0a\0\0\0\x2c\0\0\0\0\xff\xff\xff\xff\0\x02\x02\x44\x01\0");
    }
    gif.push(b';');
    std::fs::write(&file, gif).unwrap();
    let engine = Engine::new(registry(), Env::at(t.path().join("data")), Arc::new(()));
    let mut ran = 0;
    for def in engine.registry.tools().iter().filter(|d| matches!(d.runner, Runner::Each(_) | Runner::Collect(_))) {
        let spec = &def.spec;
        if !spec.accepts.contains(&FileKind::Image) || spec.requires.contains(&Component::Ffmpeg) {
            continue;
        }
        let output = OutputOptions { dir: Some(t.path().join("out")), ..Default::default() };
        let inputs = vec![file.clone().into(); 1.max(spec.min_inputs)];
        let _ = engine.run(&JobRequest { tool: spec.id.into(), inputs, params: params(spec, t.path()), output });
        ran += 1;
        let who = std::mem::take(&mut *WHO.lock().unwrap());
        assert!(who.is_empty(), "{}: {}", spec.id, who.join("\n"));
    }
    assert!(ran > 10, "only {ran} tools");
}

struct Total(Mutex<Vec<usize>>);

impl EventSink for Total {
    fn emit(&self, e: &JobEvent) {
        if let JobEvent::Queued { total, .. } = e {
            self.0.lock().unwrap().push(*total);
        }
    }
}

/// Joining files is one unit of work, and its error names the file that caused it.
#[test]
fn a_bad_file_among_good_ones_is_the_one_blamed() {
    let t = tempfile::tempdir().unwrap();
    let paths = ["1.png", "2.gif", "3.png"].map(|n| t.path().join(n));
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::new(8, 8).write_to(&mut png, image::ImageFormat::Png).unwrap();
    for p in &paths {
        std::fs::write(p, png.get_ref()).unwrap();
    }
    std::fs::write(&paths[1], liar("a.gif", 6000)).unwrap();
    let sink = Arc::new(Total(Mutex::default()));
    let engine = Engine::new(registry(), Env::at(t.path().join("data")), sink.clone());
    for tool in ["pdf.from_images", "image.sheet", "image.animate"] {
        let inputs = paths.iter().cloned().map(Into::into).collect();
        let output = OutputOptions { dir: Some(t.path().join("out")), ..Default::default() };
        let sum = engine.run(&JobRequest { tool: tool.into(), inputs, params: Map::new(), output }).unwrap();
        assert_eq!((sum.done, sum.failed), (0, 1), "{tool}");
        assert_eq!(sum.errors[0].1.file.as_ref(), Some(&paths[1]), "{tool}: {}", sum.errors[0].1);
    }
    assert_eq!(*sink.0.lock().unwrap(), [1, 1, 1]);
}
