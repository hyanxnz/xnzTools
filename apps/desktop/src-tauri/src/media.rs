//! The `xnz://` protocol, which feeds pictures and media to the UI, and live previews.

use crate::commands::State;
use parking_lot::{Condvar, Mutex};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, UriSchemeContext, UriSchemeResponder, Wry};
use xnz_core::kind::ext_of;
use xnz_core::{CancelToken, Engine, Error, ErrorCode, FileKind, Result};
use xnz_engine::visual;

/// Largest slice of a file sent at once; players ask for the rest.
const CHUNK: u64 = 4 << 20;
const CACHE_BYTES: usize = 48 << 20;
const BROWSER_IMAGES: [&str; 9] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "svg", "ico"];

type Task = Box<dyn FnOnce() + Send>;

/// Draws thumbnails newest request first, so scrolling a long list shows what is on screen now.
#[derive(Default)]
struct Pool {
    tasks: Mutex<Vec<Task>>,
    wake: Condvar,
}

fn pool() -> &'static Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let pool = Arc::new(Pool::default());
        for _ in 0..3 {
            let p = pool.clone();
            let _ = std::thread::Builder::new().name("xnz-thumb".into()).stack_size(16 << 20).spawn(move || {
                loop {
                    let task = {
                        let mut q = p.tasks.lock();
                        loop {
                            match q.pop() {
                                Some(t) => break t,
                                None => p.wake.wait(&mut q),
                            }
                        }
                    };
                    task();
                }
            });
        }
        pool
    })
}

#[derive(Default)]
struct Cache {
    items: HashMap<String, Vec<u8>>,
    order: std::collections::VecDeque<String>,
    bytes: usize,
}

impl Cache {
    fn put(&mut self, key: String, data: Vec<u8>) {
        self.bytes += data.len();
        self.order.push_back(key.clone());
        if let Some(old) = self.items.insert(key, data) {
            self.bytes -= old.len();
        }
        while self.bytes > CACHE_BYTES {
            let Some(k) = self.order.pop_front() else { break };
            if let Some(d) = self.items.remove(&k) {
                self.bytes -= d.len();
            }
        }
    }
}

static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

pub fn serve(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = ctx.app_handle().clone();
    let kind = request.uri().path().trim_start_matches('/').to_string();
    let plain = kind == "file";
    let work = move || {
        let result = xnz_core::engine::guard(|| answer(&app, &kind, &request));
        responder.respond(result.unwrap_or_else(|e| {
            let status = match e.code {
                ErrorCode::PermissionDenied => StatusCode::FORBIDDEN,
                ErrorCode::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            };
            reply(status, "text/plain", e.to_string().into_bytes())
        }));
    };
    if plain {
        // Reading a file is quick and must not wait behind slow thumbnails.
        tauri::async_runtime::spawn_blocking(work);
    } else {
        let p = pool();
        p.tasks.lock().push(Box::new(work));
        p.wake.notify_one();
    }
}

fn reply(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut r = Response::new(body);
    *r.status_mut() = status;
    let h = r.headers_mut();
    if let Ok(v) = mime.parse() {
        h.insert(header::CONTENT_TYPE, v);
    }
    // Lets screens read pixels back from a canvas. Only this app's webviews can reach the protocol.
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    r
}

fn answer(app: &AppHandle, kind: &str, req: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>> {
    let q: HashMap<String, String> =
        url::form_urlencoded::parse(req.uri().query().unwrap_or_default().as_bytes()).into_owned().collect();
    let text = |k: &str| q.get(k).map(String::as_str).unwrap_or_default();
    let number = |k: &str| text(k).parse::<u32>().unwrap_or(0);
    let path = PathBuf::from(text("path"));
    let state = app.state::<State>();
    if !state.may_read(&path) {
        return Err(Error::new(ErrorCode::PermissionDenied, "this file was not opened by the user"));
    }
    if kind == "file" {
        return file(&path, req);
    }
    let size = number("size").clamp(16, 4096);
    let meta = std::fs::metadata(&path)?;
    let stamp = meta.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let page = number("page");
    let at = text("at");
    let key = format!("{kind}|{size}|{page}|{at}|{stamp}|{}|{}", meta.len(), path.display());
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(hit) = cache.lock().items.get(&key).cloned() {
        return Ok(reply(StatusCode::OK, sniff(&hit), hit));
    }
    let env = &state.app.engine.env;
    let data = match kind {
        "thumb" => visual::thumbnail(env, &path, size)?,
        "frame" => visual::frame(env, &path, size, at.parse().ok().filter(|t: &f64| t.is_finite()).unwrap_or(0.0))?,
        "wave" => visual::wave(env, &path, size)?,
        "page" => visual::page(&path, page as usize, size, text("password"))?,
        _ => return Err(Error::new(ErrorCode::NotFound, "no such resource")),
    };
    cache.lock().put(key, data.clone());
    Ok(reply(StatusCode::OK, sniff(&data), data))
}

fn sniff(data: &[u8]) -> &'static str {
    match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, ..] => "image/jpeg",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        _ => "application/octet-stream",
    }
}

fn mime(path: &Path) -> &'static str {
    match ext_of(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        // Drawn through <img>, where scripts never run.
        "svg" => "image/svg+xml",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b` within `len`, limited to one chunk.
fn range(header: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1)?;
    let (start, end) = match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(a), Ok(b)) => (a, b),
        (Ok(a), Err(_)) => (a, last),
        (Err(_), Ok(n)) => (len.saturating_sub(n), last),
        _ => return None,
    };
    (start <= last && start <= end).then(|| (start, end.min(last).min(start + CHUNK - 1)))
}

fn file(path: &Path, req: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let asked = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|h| range(h, len));
    let mut body = vec![];
    let Some((start, end)) = asked else {
        f.read_to_end(&mut body)?;
        return Ok(reply(StatusCode::OK, mime(path), body));
    };
    f.seek(SeekFrom::Start(start))?;
    f.take(end - start + 1).read_to_end(&mut body)?;
    let mut r = reply(StatusCode::PARTIAL_CONTENT, mime(path), body);
    let h = r.headers_mut();
    h.insert(header::ACCEPT_RANGES, header::HeaderValue::from_static("bytes"));
    if let Ok(v) = format!("bytes {start}-{end}/{len}").parse() {
        h.insert(header::CONTENT_RANGE, v);
    }
    Ok(r)
}

fn link(kind: &str, path: &Path, extra: &str) -> String {
    let path: String = url::form_urlencoded::byte_serialize(path.to_string_lossy().as_bytes()).collect();
    let base = if cfg!(windows) { "http://xnz.localhost/" } else { "xnz://localhost/" };
    format!("{base}{kind}?path={path}{extra}")
}

/// Renders of the file on screen with the options being tried. One at a time per slot: a newer
/// request cancels the one before it.
#[derive(Default)]
pub struct Previews {
    dir: Mutex<Option<tempfile::TempDir>>,
    slots: Mutex<HashMap<String, Slot>>,
    next: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct Slot {
    cancel: CancelToken,
    shown: Option<PathBuf>,
}

impl Previews {
    pub fn owns(&self, p: &Path) -> bool {
        // `starts_with` compares components, so `..` must be ruled out first.
        let clean = !p.components().any(|c| matches!(c, std::path::Component::ParentDir));
        clean && self.dir.lock().as_ref().is_some_and(|d| p.starts_with(d.path()))
    }
    pub fn clear(&self) {
        self.dir.lock().take();
    }

    pub fn render(&self, engine: &Engine, slot: &str, tool: &str, path: &Path, params: &Map<String, Value>) -> Result<Value> {
        let cancel = CancelToken::default();
        {
            let mut slots = self.slots.lock();
            let s = slots.entry(slot.into()).or_default();
            s.cancel.cancel();
            s.cancel = cancel.clone();
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = {
            let mut root = self.dir.lock();
            if root.is_none() {
                *root = Some(tempfile::Builder::new().prefix("xnz-preview-").tempdir()?);
            }
            root.as_ref().map(|d| d.path().join(n.to_string())).ok_or_else(|| Error::internal("no preview folder"))?
        };
        std::fs::create_dir_all(&dir)?;
        let done = engine.preview(tool, path, params, &dir, cancel.clone()).and_then(|o| {
            cancel.check()?;
            let out = o.outputs.first().ok_or_else(|| Error::new(ErrorCode::NothingToDo, "nothing to show"))?.clone();
            let probe = visual::probe(&engine.env, &out).unwrap_or_default();
            let url = if FileKind::detect(&out) == FileKind::Pdf {
                link("page", &out, "&page=0&size=1600")
            } else if BROWSER_IMAGES.contains(&ext_of(&out).as_str()) {
                link("file", &out, "")
            } else {
                link("thumb", &out, "&size=1600")
            };
            let size = std::fs::metadata(&out)?.len();
            Ok(json!({ "url": url, "size": size, "width": probe.width.unwrap_or(0), "height": probe.height.unwrap_or(0), "note": o.note }))
        });
        if done.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return done;
        }
        // The previous picture may still be on screen until the UI swaps it, so only the one before goes.
        let old = self.slots.lock().get_mut(slot).and_then(|s| s.shown.replace(dir));
        if let Some(old) = old {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let _ = std::fs::remove_dir_all(old);
            });
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_stay_inside_the_file() {
        assert_eq!(range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(range("bytes=-30", 100), Some((70, 99)));
        assert_eq!(range("bytes=50-900", 100), Some((50, 99)));
        for bad in ["bytes=100-", "bytes=9-3", "bytes=x-y", "items=0-1"] {
            assert_eq!(range(bad, 100), None, "{bad}");
        }
        assert_eq!(range("bytes=0-", 0), None);
        assert_eq!(range("bytes=0-", u64::MAX), Some((0, CHUNK - 1)));
    }

    #[test]
    fn previews_own_only_their_folder() {
        let p = Previews::default();
        let d = tempfile::tempdir().unwrap();
        let root = d.path().to_path_buf();
        *p.dir.lock() = Some(d);
        assert!(p.owns(&root.join("1/a.png")));
        assert!(!p.owns(&root.join("../secret.txt")));
        assert!(!p.owns(Path::new("C:/Windows/win.ini")));
    }
}
