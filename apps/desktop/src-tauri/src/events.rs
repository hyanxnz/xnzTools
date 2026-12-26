use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use xnz_core::{EventSink, JobEvent};

/// Sends job events to the UI in small batches: a job over thousands of tiny files would otherwise
/// spend more time crossing the bridge than working.
pub struct Batcher(Mutex<mpsc::Sender<JobEvent>>);

impl Batcher {
    pub fn new(app: AppHandle) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<JobEvent>();
        std::thread::Builder::new().name("xnz-events".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                std::thread::sleep(Duration::from_millis(16));
                let batch: Vec<_> = std::iter::once(first).chain(rx.try_iter().take(2000)).collect();
                let _ = app.emit_to("main", "job", batch);
            }
        })?;
        Ok(Self(Mutex::new(tx)))
    }
}

impl EventSink for Batcher {
    fn emit(&self, event: &JobEvent) {
        let _ = self.0.lock().send(event.clone());
    }
}

/// Explorer starts one process per selected file. Paths that arrive close together are handed to
/// the UI as a single drop.
#[derive(Default)]
pub struct Inbox(Mutex<Vec<PathBuf>>);

impl Inbox {
    pub fn push(&self, app: &AppHandle, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let first = {
            let mut q = self.0.lock();
            let first = q.is_empty();
            q.extend(paths);
            first
        };
        if first {
            let app = app.clone();
            std::thread::spawn(move || {
                use tauri::Manager;
                std::thread::sleep(Duration::from_millis(350));
                let all = std::mem::take(&mut *app.state::<crate::State>().inbox.0.lock());
                let _ = app.emit_to("main", "open-files", all);
            });
        }
    }
}
