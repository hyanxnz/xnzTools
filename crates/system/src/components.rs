//! `components.*`: optional programs downloaded on request from their publisher. Each one is pinned
//! to a version and a SHA-256, and nothing is unpacked before the hash matches.

use crate::net::client::{Client, Options, explain};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};
use xnz_core::{CallCtx, CancelToken, Env, Error, ErrorCode, Registry, Result, storage};

struct Component {
    id: &'static str,
    version: &'static str,
    url: String,
    sha256: String,
    /// Exact size of the download.
    size: u64,
    /// Room needed for the unpacked files.
    unpacked: u64,
    license: &'static str,
    homepage: &'static str,
    /// Must exist for the component to count as installed.
    programs: &'static [&'static str],
    /// Archive entry (without the top folder) to file name; `None` skips the entry.
    pick: fn(&str) -> Option<&str>,
}

fn all() -> Vec<Component> {
    vec![Component {
        id: "ffmpeg",
        version: "9.1",
        url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip".into(),
        sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd".into(),
        size: 119_467_219,
        unpacked: 300_000_000,
        license: "GPL-3.0",
        homepage: "https://www.gyan.dev/ffmpeg/builds/",
        programs: &["ffmpeg.exe", "ffprobe.exe"],
        pick: |name| match name {
            "bin/ffmpeg.exe" | "bin/ffprobe.exe" => name.strip_prefix("bin/"),
            "LICENSE" => Some(name),
            _ if name.starts_with("README") && !name.contains('/') => Some(name),
            _ => None,
        },
    }]
}

fn find(id: &str) -> Result<Component> {
    all().into_iter().find(|c| c.id == id).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no component named `{id}`")))
}

pub fn register(r: &mut Registry) {
    r.call("components.list", |ctx, _| Ok(json!(all().iter().map(|c| describe(ctx.env, c)).collect::<Vec<_>>())));
    r.call("components.install", |ctx, args| {
        let c = find(&id(args)?)?;
        let client =
            Client::new(Options { total: None, connect: Duration::from_secs(15), idle: Duration::from_secs(30), redirects: 5 })?;
        install(ctx, &c, &client)?;
        Ok(json!(describe(ctx.env, &c)))
    });
    r.call("components.remove", |ctx, args| {
        let c = find(&id(args)?)?;
        remove(&ctx.env.components_dir(), &c)?;
        Ok(json!(describe(ctx.env, &c)))
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdArg {
    id: String,
}

fn id(args: Value) -> Result<String> {
    Ok(serde_json::from_value::<IdArg>(args)?.id)
}

#[derive(Serialize)]
struct Info {
    id: &'static str,
    /// Version on offer.
    version: &'static str,
    installed: bool,
    installed_version: Option<String>,
    size: u64,
    license: &'static str,
    source_url: String,
    homepage: &'static str,
    sha256: String,
}

/// Written next to the programs, so an update of xnzTools can tell which version is there.
#[derive(Serialize, Deserialize, Default)]
struct Receipt {
    version: String,
    sha256: String,
}

fn describe(env: &Env, c: &Component) -> Info {
    let dir = env.components_dir().join(c.id);
    let installed = c.programs.iter().all(|p| dir.join(p).is_file());
    let receipt: Receipt = if installed { storage::load(&dir.join("component.json")) } else { Receipt::default() };
    Info {
        id: c.id,
        version: c.version,
        installed,
        installed_version: Some(receipt.version).filter(|v| !v.is_empty()),
        size: c.size,
        license: c.license,
        source_url: c.url.clone(),
        homepage: c.homepage,
        sha256: c.sha256.clone(),
    }
}

static BUSY: Mutex<()> = Mutex::new(());
const WORK: &str = ".installing-";

fn install(ctx: &CallCtx, c: &Component, client: &Client) -> Result<()> {
    let _only_one = match BUSY.try_lock() {
        Err(TryLockError::WouldBlock) => return Err(Error::input("an installation is already running")),
        other => other,
    };
    let root = ctx.env.components_dir();
    std::fs::create_dir_all(&root)?;
    sweep(&root);
    if let Some(free) = free_space(&root) {
        let needed = c.size + c.unpacked;
        if free < needed {
            return Err(Error::new(ErrorCode::DiskFull, format!("{needed} bytes needed, {free} free")));
        }
    }
    // On the same volume as the destination, so the final step is a rename.
    let work = tempfile::Builder::new().prefix(WORK).tempdir_in(&root)?;
    let archive = work.path().join("download.zip");
    let report =
        |phase: &str, received: u64, total: u64| (ctx.progress)(json!({ "phase": phase, "received": received, "total": total }));

    report("download", 0, c.size);
    let hash = download(&ctx.cancel, client, c, &archive, |n| report("download", n, c.size))?;
    report("verify", c.size, c.size);
    if hash != c.sha256 {
        return Err(Error::new(
            ErrorCode::Corrupt,
            format!("the download was discarded: expected SHA-256 {}, got {hash}", c.sha256),
        ));
    }
    let staged = work.path().join("files");
    std::fs::create_dir(&staged)?;
    extract(&ctx.cancel, c, &archive, &staged, |n, total| report("extract", n, total))?;
    storage::save(&staged.join("component.json"), &Receipt { version: c.version.into(), sha256: hash })?;

    // The previous version leaves only when the new one is complete, and returns if the swap fails.
    let (dest, old) = (root.join(c.id), work.path().join("old"));
    if dest.exists() {
        std::fs::rename(&dest, &old)?;
    }
    if let Err(e) = std::fs::rename(&staged, &dest) {
        if old.exists() {
            let _ = std::fs::rename(&old, &dest);
        }
        return Err(e.into());
    }
    report("done", c.size, c.size);
    Ok(())
}

fn remove(root: &Path, c: &Component) -> Result<()> {
    let dir = root.join(c.id);
    if !dir.exists() {
        return Err(Error::new(ErrorCode::NothingToDo, "not installed"));
    }
    // Renaming fails as a whole while a program is in use, instead of deleting half of the files.
    let work = tempfile::Builder::new().prefix(WORK).tempdir_in(root)?;
    std::fs::rename(&dir, work.path().join("old"))?;
    work.close()?;
    Ok(())
}

/// Leftovers of an installation that was killed.
fn sweep(root: &Path) {
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(WORK) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Saves to `path` and returns the SHA-256 in hex. The transfer runs on its own thread so that
/// cancelling does not wait for a stalled server.
fn download(cancel: &CancelToken, client: &Client, c: &Component, path: &Path, progress: impl Fn(u64)) -> Result<String> {
    let received = Arc::new(AtomicU64::new(0));
    let worker = {
        let (agent, url, size) = (client.agent().clone(), c.url.clone(), c.size);
        let (path, received, cancel) = (path.to_path_buf(), received.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("xnz-download".into())
            .spawn(move || transfer(&agent, &url, size, &path, &received, &cancel))?
    };
    let mut shown = Instant::now();
    while !worker.is_finished() {
        if cancel.is_cancelled() {
            client.agent().clone().shutdown();
            // The file must be closed before its folder can go; anything slower is swept next time.
            let limit = Instant::now() + Duration::from_secs(2);
            while !worker.is_finished() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(10));
            }
            return Err(Error::cancelled());
        }
        if shown.elapsed() > Duration::from_millis(100) {
            shown = Instant::now();
            progress(received.load(Ordering::Relaxed));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let hash = worker.join().unwrap_or_else(|_| Err(Error::internal("the download stopped unexpectedly")))?;
    cancel.check()?;
    progress(received.load(Ordering::Relaxed));
    Ok(hash)
}

fn transfer(
    agent: &ureq::Agent,
    url: &str,
    size: u64,
    path: &Path,
    received: &AtomicU64,
    cancel: &CancelToken,
) -> Result<String> {
    let interrupted = |n: u64| Error::new(ErrorCode::Network, format!("the download was interrupted after {n} of {size} bytes"));
    let mut response = agent.get(url).call().map_err(|e| explain(&e))?;
    if !response.status().is_success() {
        return Err(Error::new(ErrorCode::Network, format!("the server answered HTTP {}", response.status().as_u16())));
    }
    let mut body = response.body_mut().as_reader();
    let mut file = File::create(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    let mut total = 0u64;
    loop {
        cancel.check()?;
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(interrupted(total)),
        };
        total += n as u64;
        if total > size {
            return Err(Error::new(ErrorCode::Corrupt, format!("the download is larger than the {size} bytes expected")));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        received.store(total, Ordering::Relaxed);
    }
    if total < size {
        return Err(interrupted(total));
    }
    file.sync_all()?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn extract(cancel: &CancelToken, c: &Component, archive: &Path, dest: &Path, progress: impl Fn(u64, u64)) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?).map_err(Error::corrupt)?;
    let mut wanted: Vec<(usize, PathBuf)> = vec![];
    let mut total = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(Error::corrupt)?;
        let name = entry.name().map_err(Error::corrupt)?.replace('\\', "/");
        // Everything sits below one folder named after the release.
        let Some(file) = name.split_once('/').and_then(|(_, rest)| (c.pick)(rest)) else { continue };
        total += entry.size();
        wanted.push((i, dest.join(xnz_core::names::sanitize(file))));
    }
    // Twice the usual size leaves room for new versions and none for a decompression bomb.
    let limit = c.unpacked * 2;
    if total > limit {
        return Err(Error::new(ErrorCode::TooLarge, format!("the archive unpacks to {total} bytes")));
    }
    let mut done = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    for (i, path) in wanted {
        let mut entry = zip.by_index(i).map_err(Error::corrupt)?;
        let mut out = File::create_new(path)?;
        loop {
            cancel.check()?;
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > limit {
                return Err(Error::new(ErrorCode::TooLarge, "the archive unpacks to more than it declares"));
            }
            out.write_all(&buf[..n])?;
            progress(done, total);
        }
    }
    match c.programs.iter().find(|p| !dest.join(p).is_file()) {
        Some(missing) => Err(Error::corrupt(format!("the archive has no {missing}"))),
        None => Ok(()),
    }
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    let mut free = 0;
    let dir = crate::win::wide(dir);
    // SAFETY: `dir` is null-terminated and `free` is a valid output.
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(dir.as_ptr()),
            Some(&mut free),
            None,
            None,
        )
        .ok()?;
    }
    Some(free)
}

#[cfg(not(windows))]
fn free_space(_: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    // Installing takes a process-wide lock, so these tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, data) in files {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn release() -> Vec<u8> {
        let program = |b: u8| (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ b).collect::<Vec<_>>();
        archive(&[
            ("ffmpeg-9.1/bin/ffmpeg.exe", &program(1)),
            ("ffmpeg-9.1/bin/ffprobe.exe", &program(2)),
            ("ffmpeg-9.1/bin/ffplay.exe", b"not wanted"),
            ("ffmpeg-9.1/LICENSE", b"GPL"),
            ("ffmpeg-9.1/README.txt", b"read me"),
            ("ffmpeg-9.1/doc/README.html", b"not wanted"),
            ("../../evil.exe", b"not wanted"),
        ])
    }

    fn component(url: String, body: &[u8]) -> Component {
        let sha256 = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        Component { url, sha256, size: body.len() as u64, unpacked: 1_000_000, ..find("ffmpeg").unwrap() }
    }

    fn serve(body: Vec<u8>) -> String {
        testing::http(move |_, _| testing::answer("200 OK", &[], &body))
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn installs_reinstalls_and_removes() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let env = Env::at(dir.path().join("dados ação"));
        let body = release();
        let c = component(serve(body.clone()), &body);
        let root = env.components_dir();
        std::fs::create_dir_all(root.join(".installing-dead")).unwrap();
        let seen = Mutex::new(vec![]);
        let mut ctx = CallCtx::standalone(&env);
        ctx.progress = Box::new(|v| seen.lock().unwrap().push(v));
        assert!(!describe(&env, &c).installed);
        for _ in 0..2 {
            install(&ctx, &c, &testing::client()).unwrap();
            assert_eq!(names(&root), ["ffmpeg"], "no leftovers");
            assert_eq!(names(&root.join("ffmpeg")), ["LICENSE", "README.txt", "component.json", "ffmpeg.exe", "ffprobe.exe"]);
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(&body)).unwrap();
        let mut want = vec![];
        zip.by_index(0).unwrap().read_to_end(&mut want).unwrap();
        assert!(std::fs::read(root.join("ffmpeg/ffmpeg.exe")).unwrap() == want);
        let info = describe(&env, &c);
        assert_eq!((info.installed, info.installed_version.as_deref()), (true, Some("9.1")));
        remove(&root, &c).unwrap();
        assert!(names(&root).is_empty() && !describe(&env, &c).installed);
        assert_eq!(remove(&root, &c).unwrap_err().code, ErrorCode::NothingToDo);
        drop(ctx);
        let seen = seen.into_inner().unwrap();
        let mut phases: Vec<_> = seen.iter().map(|p| p["phase"].as_str().unwrap()).collect();
        phases.dedup();
        assert_eq!(phases[..4], ["download", "verify", "extract", "done"]);
        assert!(seen.iter().all(|p| p["received"].as_u64() <= p["total"].as_u64()));
    }

    #[test]
    fn a_bad_download_changes_nothing() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let env = Env::at(dir.path());
        let ctx = CallCtx::standalone(&env);
        let good = release();
        install(&ctx, &component(serve(good.clone()), &good), &testing::client()).unwrap();
        let before = std::fs::read(env.components_dir().join("ffmpeg/ffmpeg.exe")).unwrap();

        let mut tampered = good.clone();
        tampered[1000] ^= 1;
        let mut longer = good.clone();
        longer.push(0);
        let cut = {
            let body = good.clone();
            testing::http(move |_, _| {
                let mut all = testing::answer("200 OK", &[], &body);
                all.truncate(all.len() / 2);
                all
            })
        };
        let missing = archive(&[("x/bin/ffmpeg.exe", b"MZ")]);
        let not_zip = b"<html>".to_vec();
        for (what, c, want) in [
            ("tampered", component(serve(tampered), &good), ErrorCode::Corrupt),
            ("longer", component(serve(longer), &good), ErrorCode::Corrupt),
            ("cut", component(cut, &good), ErrorCode::Network),
            ("404", component(testing::http(|_, _| testing::answer("404 Not Found", &[], b"")), &good), ErrorCode::Network),
            ("incomplete", component(serve(missing.clone()), &missing), ErrorCode::Corrupt),
            ("not a zip", component(serve(not_zip.clone()), &not_zip), ErrorCode::Corrupt),
        ] {
            assert_eq!(install(&ctx, &c, &testing::client()).unwrap_err().code, want, "{what}");
            assert_eq!(names(&env.components_dir()), ["ffmpeg"], "{what}");
            assert!(std::fs::read(env.components_dir().join("ffmpeg/ffmpeg.exe")).unwrap() == before, "{what}");
        }
        let full = Component { unpacked: u64::MAX / 4, ..component(serve(good.clone()), &good) };
        if cfg!(windows) {
            assert_eq!(install(&ctx, &full, &testing::client()).unwrap_err().code, ErrorCode::DiskFull);
        }
    }

    #[test]
    fn cancelling_a_stalled_download_is_quick_and_clean() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let env = Env::at(dir.path());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0; 2048]);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nsome bytes").unwrap();
            std::thread::sleep(Duration::from_secs(10));
        });
        let ctx = CallCtx::standalone(&env);
        let cancel = ctx.cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            cancel.cancel();
        });
        let c = Component { size: 1_000_000, ..component(url, b"") };
        let started = Instant::now();
        assert!(install(&ctx, &c, &testing::client()).unwrap_err().is_cancelled());
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(names(&env.components_dir()).is_empty());
    }

    #[test]
    fn unknown_components_are_refused() {
        assert_eq!(find("evil").err().unwrap().code, ErrorCode::NotFound);
        assert!(all().iter().all(|c| c.url.starts_with("https://") && c.sha256.len() == 64));
    }
}
