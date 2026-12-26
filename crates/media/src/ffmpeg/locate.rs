//! Finds FFmpeg and learns what this particular build can do.

use super::process::{self, Stdout};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};
use xnz_core::{CancelToken, Env, Error, ErrorCode, Result};

/// Oldest major version whose options we rely on (`-fps_mode`, `-stats_period`, chapters in ffprobe...).
const OLDEST_MAJOR: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Installed by the app, in its components folder.
    Component,
    /// Found on `PATH`.
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub source: Source,
}

/// Our own component first, then `PATH`.
pub fn locate(env: &Env) -> Option<FfmpegPaths> {
    let own = env.components_dir().join("ffmpeg");
    pair_in(&own, Source::Component).or_else(|| {
        // Relative and empty entries would resolve against the current directory, where a planted
        // `ffmpeg.exe` could be waiting next to a downloaded video.
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).filter(|d| d.is_absolute()).find_map(|d| pair_in(&d, Source::Path))
    })
}

fn pair_in(dir: &Path, source: Source) -> Option<FfmpegPaths> {
    let exe = |name: &str| Some(dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).filter(|p| p.is_file());
    Some(FfmpegPaths { ffmpeg: exe("ffmpeg")?, ffprobe: exe("ffprobe")?, source })
}

pub fn require(env: &Env) -> Result<(FfmpegPaths, Arc<Capabilities>)> {
    let paths = locate(env).ok_or_else(|| Error::new(ErrorCode::MissingComponent, "ffmpeg"))?;
    let caps = capabilities(&paths)?;
    if caps.major.is_some_and(|m| m < OLDEST_MAJOR) {
        let detail = format!("ffmpeg {} is too old; {OLDEST_MAJOR}.0 or newer is needed", caps.version);
        return Err(Error::new(ErrorCode::MissingComponent, detail));
    }
    Ok((paths, caps))
}

/// What a build supports. Full and "essentials" builds differ in encoders and filters.
pub struct Capabilities {
    pub version: String,
    /// `None` for development builds, whose version is a commit or a date.
    major: Option<u32>,
    encoders: HashSet<String>,
    filters: HashSet<String>,
    gpu: OnceLock<Vec<&'static str>>,
}

impl Capabilities {
    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }
    pub fn has_filter(&self, name: &str) -> bool {
        self.filters.contains(name)
    }

    /// Hardware encoders that really work here. Builds list encoders for every vendor, so the only
    /// reliable check is encoding something. Takes under a second, once per process.
    pub fn gpu_encoders(&self, paths: &FfmpegPaths) -> &[&'static str] {
        self.gpu.get_or_init(|| {
            std::thread::scope(|s| {
                let tries: Vec<_> = GPU_ENCODERS
                    .iter()
                    .filter(|e| self.has_encoder(e))
                    .map(|e| s.spawn(move || encodes(paths, e).then_some(*e)))
                    .collect();
                tries.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
            })
        })
    }
}

/// In order of preference within each codec.
pub const GPU_ENCODERS: &[&str] =
    &["h264_nvenc", "h264_qsv", "h264_amf", "hevc_nvenc", "hevc_qsv", "hevc_amf", "av1_nvenc", "av1_qsv", "av1_amf"];

fn encodes(paths: &FfmpegPaths, encoder: &str) -> bool {
    let args = ["-hide_banner", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=gray:s=640x360:r=30:d=0.2"];
    let args = args.into_iter().chain(["-pix_fmt", "yuv420p", "-c:v", encoder, "-f", "null", "-"]);
    run_short(&paths.ffmpeg, args, 15).is_ok()
}

fn run_short<'a>(exe: &Path, args: impl IntoIterator<Item = &'a str>, secs: u64) -> Result<String> {
    let args: Vec<_> = args.into_iter().map(Into::into).collect();
    let run = process::Run {
        exe,
        args: &args,
        cwd: None,
        cancel: &CancelToken::default(),
        timeout: Some(Duration::from_secs(secs)),
        log_limit: 8 * 1024,
    };
    let done = run.exec(Stdout::Capture(4 << 20))?;
    if done.success { Ok(String::from_utf8_lossy(&done.stdout).into_owned()) } else { Err(Error::internal(done.log)) }
}

type Key = (PathBuf, Option<SystemTime>);

/// Cached per executable and modification time, so installing or updating FFmpeg is picked up.
pub fn capabilities(paths: &FfmpegPaths) -> Result<Arc<Capabilities>> {
    static CACHE: Mutex<Option<HashMap<Key, Arc<Capabilities>>>> = Mutex::new(None);
    let modified = std::fs::metadata(&paths.ffmpeg).and_then(|m| m.modified()).ok();
    let key = (paths.ffmpeg.clone(), modified);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let cache = cache.get_or_insert_default();
    if let Some(c) = cache.get(&key) {
        return Ok(c.clone());
    }
    let ask = |what: &str| run_short(&paths.ffmpeg, ["-hide_banner", what], 20);
    let version = parse_version(&ask("-version")?)
        .ok_or_else(|| Error::new(ErrorCode::MissingComponent, "ffmpeg: the program found does not identify itself as FFmpeg"))?;
    let caps = Arc::new(Capabilities {
        major: major_of(&version),
        version,
        encoders: names(&ask("-encoders")?),
        filters: names(&ask("-filters")?),
        gpu: OnceLock::new(),
    });
    cache.insert(key, caps.clone());
    Ok(caps)
}

fn parse_version(out: &str) -> Option<String> {
    out.lines().next()?.strip_prefix("ffmpeg version ")?.split_whitespace().next().map(Into::into)
}

/// `9.1-full_build` and `n7.0.2` have one; `N-118896-g1234` and `2026-11-02-git` do not.
fn major_of(version: &str) -> Option<u32> {
    let v = version.strip_prefix('n').unwrap_or(version);
    let (major, _) = v.split_once('.')?;
    major.parse().ok().filter(|m| *m < 1000)
}

/// Second column of `-encoders` and `-filters`.
fn names(out: &str) -> HashSet<String> {
    out.lines().filter_map(|l| l.split_whitespace().nth(1)).map(Into::into).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let line = "ffmpeg version 9.1-full_build-www.gyan.dev Copyright (c) 2000-2026";
        assert_eq!(parse_version(line).as_deref(), Some("9.1-full_build-www.gyan.dev"));
        assert_eq!(parse_version("something else"), None);
        assert_eq!(major_of("9.1-full_build-www.gyan.dev"), Some(9));
        assert_eq!(major_of("n7.0.2"), Some(7));
        assert_eq!(major_of("N-118896-g9f0970ee35"), None);
        assert_eq!(major_of("2026-11-02-git-abc"), None);
    }

    #[test]
    fn components_folder_wins_and_both_programs_are_needed() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::at(tmp.path());
        let dir = env.components_dir().join("ffmpeg");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = |n: &str| dir.join(format!("{n}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(exe("ffmpeg"), "").unwrap();
        assert!(locate(&env).is_none_or(|p| p.source == Source::Path));
        std::fs::write(exe("ffprobe"), "").unwrap();
        let found = locate(&env).unwrap();
        assert_eq!((found.source, found.ffmpeg), (Source::Component, exe("ffmpeg")));
    }
}
