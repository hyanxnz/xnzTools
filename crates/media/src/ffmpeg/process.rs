//! Runs one child process: no window, low priority, bounded output, prompt cancellation, and no
//! orphans if we crash.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};
use xnz_core::{CancelToken, Error, ErrorCode, Result};

const POLL: Duration = Duration::from_millis(40);

pub struct Run<'a> {
    pub exe: &'a Path,
    pub args: &'a [OsString],
    pub cwd: Option<&'a Path>,
    pub cancel: &'a CancelToken,
    pub timeout: Option<Duration>,
    /// Only the last `log_limit` bytes of stderr are kept.
    pub log_limit: usize,
}

pub enum Stdout<'a> {
    /// Collects everything, up to a limit; more than that is an error.
    Capture(usize),
    /// Hands over each line. Returning `false` stops the process.
    Lines(&'a mut dyn FnMut(&str) -> bool),
}

pub struct Done {
    pub success: bool,
    /// The line callback asked to stop.
    pub stopped: bool,
    pub stdout: Vec<u8>,
    /// End of stderr. When the child failed without a word, how it ended.
    pub log: String,
}

/// Kills the child on every early return, including a panic in a callback.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Run<'_> {
    pub fn exec(&self, mut stdout: Stdout) -> Result<Done> {
        let mut cmd = Command::new(self.exe);
        cmd.args(self.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // FFREPORT would make FFmpeg write a log file next to whatever it is processing.
        cmd.env_remove("FFREPORT").env("AV_LOG_FORCE_NOCOLOR", "1");
        if let Some(dir) = self.cwd {
            cmd.current_dir(dir);
        }
        platform::prepare(&mut cmd);
        self.cancel.check()?;
        let mut child = Guard(cmd.spawn()?);
        platform::tie_to_us(&child.0);

        let (Some(mut out), Some(err)) = (child.0.stdout.take(), child.0.stderr.take()) else {
            return Err(Error::internal("child process without pipes"));
        };
        let limit = self.log_limit;
        let log = std::thread::spawn(move || read_tail(err, limit));
        // Both pipes are drained by their own thread, so neither can fill up and block the child.
        let (tx, rx) = sync_channel::<Vec<u8>>(16);
        std::thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });

        let started = Instant::now();
        let check = || {
            self.cancel.check()?;
            match self.timeout {
                Some(t) if started.elapsed() > t => Err(Error::new(ErrorCode::Timeout, "ffmpeg did not answer in time")),
                _ => Ok(()),
            }
        };
        let mut captured = vec![];
        let mut stopped = false;
        loop {
            check()?;
            match rx.recv_timeout(POLL) {
                Ok(chunk) => captured.extend_from_slice(&chunk),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
            match &mut stdout {
                Stdout::Capture(max) if captured.len() > *max => {
                    return Err(Error::new(ErrorCode::TooLarge, "ffmpeg produced more output than expected"));
                }
                Stdout::Capture(_) => {}
                Stdout::Lines(on_line) => {
                    while let Some(end) = captured.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = captured.drain(..=end).collect();
                        stopped |= !on_line(String::from_utf8_lossy(&line).trim());
                    }
                    captured.truncate(4096);
                }
            }
            if stopped {
                let _ = child.0.kill();
                break;
            }
        }
        let status = loop {
            if let Some(s) = child.0.try_wait()? {
                break s;
            }
            check()?;
            std::thread::sleep(Duration::from_millis(5));
        };
        let mut log = log.join().unwrap_or_default();
        if log.trim().is_empty() && !status.success() {
            log = format!("ffmpeg stopped without a message ({status})");
        }
        Ok(Done { success: status.success() && !stopped, stopped, stdout: captured, log })
    }
}

fn read_tail(mut r: impl Read, limit: usize) -> String {
    let mut tail = VecDeque::new();
    let mut buf = [0u8; 8 * 1024];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        tail.extend(&buf[..n]);
        let excess = tail.len().saturating_sub(limit);
        tail.drain(..excess);
    }
    String::from_utf8_lossy(tail.make_contiguous()).into_owned()
}

#[cfg(windows)]
mod platform {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
    use windows::core::PCWSTR;

    pub fn prepare(cmd: &mut Command) {
        cmd.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    }

    /// Puts the child in a job object that Windows closes, killing its members, when our process
    /// ends for any reason. Failure is tolerated: the child would merely finish on its own.
    pub fn tie_to_us(child: &Child) {
        // Stored as an integer because raw handles are not `Sync`. Never closed on purpose.
        static JOB: OnceLock<Option<isize>> = OnceLock::new();
        if let Some(job) = JOB.get_or_init(|| create_job().ok().map(|h| h.0 as isize)) {
            // SAFETY: the job handle lives as long as the process, and `child` keeps its own handle open.
            let _ = unsafe { AssignProcessToJobObject(HANDLE(*job as _), HANDLE(child.as_raw_handle())) };
        }
    }

    fn create_job() -> windows::core::Result<HANDLE> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: default security makes the handle non-inheritable, so no child can keep the job
        // alive; `info` matches the information class and its size.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let size = size_of_val(&info) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size)?;
            Ok(job)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn prepare(_: &mut std::process::Command) {}
    pub fn tie_to_us(_: &std::process::Child) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_keeps_only_the_end() {
        let text = "x".repeat(100_000) + "the end";
        assert_eq!(read_tail(text.as_bytes(), 7), "the end");
        assert_eq!(read_tail("short".as_bytes(), 100), "short");
    }
}
