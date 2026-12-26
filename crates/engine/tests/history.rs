//! What the app remembers after real jobs over the full registry.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use xnz_core::{Env, JobRequest, OutputOptions, Step, Workflow};
use xnz_engine::App;
use xnz_engine::registry;
use xnz_engine::store::HistoryEntry;

fn app(dir: &Path) -> App {
    App::new(registry(), Env::at(dir.join("data")), Arc::new(()))
}
fn photo(dir: &Path) -> PathBuf {
    let p = dir.join("foto ção.png");
    image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([x as u8, y as u8, 9])).save(&p).unwrap();
    p
}
fn wait(app: &App, entries: usize) -> Vec<HistoryEntry> {
    let t = Instant::now();
    loop {
        let h = app.store.history();
        if h.len() >= entries || t.elapsed() > Duration::from_secs(20) {
            return h;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn step(tool: &str, params: Value) -> Step {
    Step { tool: tool.into(), params: params.as_object().unwrap().clone(), enabled: true }
}

#[test]
fn a_workflow_is_remembered_by_name() {
    let t = tempfile::tempdir().unwrap();
    let app = app(t.path());
    let wf = Workflow {
        id: "abc".into(),
        name: "Para o site".into(),
        steps: vec![
            step("image.resize", json!({"width": 60})),
            step("image.strip", json!({})),
            step("image.convert", json!({"format": "webp"})),
        ],
        output: OutputOptions { dir: Some(t.path().join("out")), ..Default::default() },
    };
    app.submit_workflow(wf, vec![photo(t.path()).into()]).unwrap();
    let h = wait(&app, 1);
    assert_eq!((h.len(), h[0].name.as_deref(), h[0].tool.as_str(), h[0].done), (1, Some("Para o site"), "abc", 1));
    assert_eq!(h[0].output_dir.as_deref(), Some(t.path().join("out").as_path()));
    assert_eq!(image::image_dimensions(t.path().join("out/foto ção.webp")).unwrap(), (60, 40));
}

#[test]
fn passwords_never_reach_the_disk() {
    let t = tempfile::tempdir().unwrap();
    let app = app(t.path());
    let secret = "correto-cavalo-bateria";
    let params = json!({"password": secret, "confirm": secret});
    let req = JobRequest {
        tool: "files.encrypt".into(),
        inputs: vec![photo(t.path()).into()],
        params: params.as_object().unwrap().clone(),
        output: OutputOptions::default(),
    };
    app.submit(req).unwrap();
    let h = wait(&app, 1);
    assert_eq!((h[0].done, h[0].failed), (1, 0));
    assert!(h[0].params.is_empty(), "{:?}", h[0].params);
    let mut looked = 0;
    for f in walkdir::WalkDir::new(t.path().join("data")).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        looked += 1;
        assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains(secret), "{}", f.path().display());
    }
    assert!(looked > 0, "history was not written");
}
