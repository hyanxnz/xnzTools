//! Generates small clips and looks inside results, using the same FFmpeg the tools use.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use xnz_core::{CancelToken, Ctx, Env, Outcome, Params, Registry, Result, Runner};
use xnz_media::{FfmpegPaths, MediaInfo};

pub struct Lab {
    dir: tempfile::TempDir,
    pub env: Env,
    pub paths: FfmpegPaths,
    registry: Registry,
    runs: AtomicUsize,
}

/// Skips the calling test when FFmpeg is not installed.
#[macro_export]
macro_rules! lab {
    () => {
        match $crate::lab::Lab::open() {
            Some(lab) => lab,
            None => {
                println!("SKIPPED: FFmpeg not found on PATH, nothing was tested here");
                return;
            }
        }
    };
}

impl Lab {
    pub fn open() -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::at(dir.path().join("data"));
        let paths = xnz_media::locate(&env)?;
        let mut registry = Registry::default();
        xnz_media::register(&mut registry);
        Some(Self { dir, env, paths, registry, runs: AtomicUsize::new(0) })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let p = self.dir.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        p
    }

    /// Runs ffmpeg with `args`, writing to `name`.
    pub fn make(&self, name: &str, args: &[&str]) -> PathBuf {
        let out = self.path(name);
        let done = Command::new(&self.paths.ffmpeg).args(["-v", "error", "-y"]).args(args).arg(&out).output().unwrap();
        assert!(done.status.success(), "fixture {name}: {}", String::from_utf8_lossy(&done.stderr));
        out
    }

    /// Three seconds: red, green, blue, one second each, with a 440 Hz tone.
    pub fn rgb(&self, name: &str) -> PathBuf {
        self.make(
            name,
            &[
                "-f",
                "lavfi",
                "-i",
                &timeline("320x180", 30),
                "-f",
                "lavfi",
                "-i",
                "sine=440:d=3",
                "-shortest",
                "-pix_fmt",
                "yuv420p",
            ],
        )
    }

    /// Two seconds of a still picture: red top left, green top right, blue bottom left, white bottom right.
    pub fn corners(&self, name: &str) -> PathBuf {
        self.make(name, &["-f", "lavfi", "-i", CORNERS, "-pix_fmt", "yuv420p"])
    }

    /// Mono sine wave.
    pub fn tone(&self, name: &str, hz: u32, secs: f64) -> PathBuf {
        self.make(name, &["-f", "lavfi", "-i", &format!("sine={hz}:d={secs}:r=44100")])
    }

    pub fn run(&self, tool: &str, input: &Path, params: Value) -> Result<Outcome> {
        self.run_all(tool, &[input.to_path_buf()], params, &CancelToken::default())
    }

    pub fn run_all(&self, tool: &str, inputs: &[PathBuf], params: Value, cancel: &CancelToken) -> Result<Outcome> {
        let def = self.registry.get(tool)?;
        let params = Params::resolve(&def.spec.params, params.as_object().unwrap())?;
        let out = self.path(&format!("out{}/x", self.runs.fetch_add(1, Ordering::Relaxed)));
        let stem = inputs[0].file_stem().unwrap().to_string_lossy().into_owned();
        let mut ctx = Ctx::standalone(&self.env, out.parent().unwrap(), &stem);
        ctx.cancel = cancel.clone();
        match def.runner {
            Runner::Each(f) => f(&ctx, &inputs[0], &params),
            Runner::Collect(f) => f(&ctx, inputs, &params),
            _ => panic!("{tool} does not process files"),
        }
    }

    /// Runs a tool that must succeed with exactly one file.
    pub fn one(&self, tool: &str, input: &Path, params: Value) -> PathBuf {
        let done = self.run(tool, input, params).unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(done.outputs.len(), 1, "{tool}");
        assert!(done.outputs[0].is_file());
        done.outputs[0].clone()
    }

    pub fn info(&self, path: &Path) -> MediaInfo {
        xnz_media::probe_media(&self.env, path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// Average color of a small square around a position given as fractions of the picture.
    pub fn pixel(&self, path: &Path, time: f64, x: f64, y: f64) -> [i32; 3] {
        let vf = format!("crop=8:8:(iw-8)*{x}:(ih-8)*{y},scale=1:1:flags=area,format=rgb24");
        let done = Command::new(&self.paths.ffmpeg)
            .args(["-v", "error", "-ss", &time.to_string(), "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-vf", &vf, "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        assert_eq!(done.stdout.len(), 3, "no frame at {time}: {}", String::from_utf8_lossy(&done.stderr));
        [0, 1, 2].map(|i| i32::from(done.stdout[i]))
    }

    /// Decoded samples between -1 and 1, mixed to mono at 48 kHz.
    pub fn pcm(&self, path: &Path) -> Vec<f32> {
        let done = Command::new(&self.paths.ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        done.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    /// Level in dBFS between two moments.
    pub fn level(&self, path: &Path, from: f64, to: f64) -> f64 {
        rms(&self.pcm(path), from, to)
    }
}

pub fn timeline(size: &str, fps: u32) -> String {
    let c = |color: &str| format!("color={color}:s={size}:r={fps}:d=1");
    format!("{}[a];{}[b];{}[c];[a][b][c]concat=n=3", c("red"), c("lime"), c("blue"))
}

pub const CORNERS: &str =
    "color=red:s=320x180:r=30:d=2,drawbox=160:0:160:90:lime:fill,drawbox=0:90:160:90:blue:fill,drawbox=160:90:160:90:white:fill";

pub fn rms(pcm: &[f32], from: f64, to: f64) -> f64 {
    let at = |t: f64| ((t * 48_000.0) as usize).min(pcm.len());
    let part = &pcm[at(from)..at(to)];
    assert!(!part.is_empty(), "no audio between {from} and {to}");
    let power = part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64;
    10.0 * power.max(1e-12).log10()
}

/// Frequency from zero crossings; good enough for a pure tone.
pub fn frequency(pcm: &[f32], from: f64, to: f64) -> f64 {
    let part = &pcm[(from * 48_000.0) as usize..((to * 48_000.0) as usize).min(pcm.len())];
    let ups = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 / (part.len() as f64 / 48_000.0)
}

#[track_caller]
pub fn close(actual: f64, expected: f64, slack: f64) {
    assert!((actual - expected).abs() <= slack, "{actual} is not within {slack} of {expected}");
}

pub const RED: [i32; 3] = [255, 0, 0];
pub const GREEN: [i32; 3] = [0, 255, 0];
pub const BLUE: [i32; 3] = [0, 0, 255];
pub const WHITE: [i32; 3] = [255, 255, 255];

#[track_caller]
pub fn color(actual: [i32; 3], expected: [i32; 3]) {
    let far = actual.iter().zip(expected).any(|(a, e)| (a - e).abs() > 40);
    assert!(!far, "{actual:?} is not {expected:?}");
}

pub fn defaults() -> Value {
    json!({})
}
