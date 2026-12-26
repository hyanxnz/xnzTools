use parking_lot::{Condvar, Mutex};
use std::io::Write;
use xnz_core::{EventSink, JobEvent, JobSummary};

/// Draws one line on the terminal and hands the summary to whoever waits for the job.
pub struct Progress {
    draw: bool,
    state: Mutex<State>,
    done: Condvar,
}

#[derive(Default)]
struct State {
    total: usize,
    settled: usize,
    /// Progress of the items that are running, by index.
    running: std::collections::HashMap<usize, f32>,
    shown: Option<u32>,
    summary: Option<JobSummary>,
}

impl Progress {
    pub fn new(draw: bool) -> Self {
        Self { draw, state: Mutex::default(), done: Condvar::new() }
    }
    pub fn wait(&self) -> JobSummary {
        let mut st = self.state.lock();
        loop {
            if let Some(s) = st.summary.take() {
                return s;
            }
            self.done.wait(&mut st);
        }
    }
}

impl EventSink for Progress {
    fn emit(&self, e: &JobEvent) {
        let mut st = self.state.lock();
        match e {
            JobEvent::Queued { total, .. } => st.total = *total,
            JobEvent::ItemStarted { index, .. } => {
                st.running.insert(*index, 0.0);
            }
            JobEvent::ItemProgress { index, value, .. } => {
                st.running.insert(*index, *value);
            }
            JobEvent::ItemDone { index, .. } | JobEvent::ItemSkipped { index, .. } | JobEvent::ItemFailed { index, .. } => {
                st.running.remove(index);
                st.settled += 1;
            }
            JobEvent::Finished { summary, .. } => {
                if self.draw && st.shown.is_some() {
                    eprint!("\r{:30}\r", "");
                }
                st.summary = Some(summary.clone());
                self.done.notify_all();
                return;
            }
        }
        if !self.draw {
            return;
        }
        let part: f32 = st.running.values().sum();
        let percent = ((st.settled as f32 + part) * 100.0 / st.total.max(1) as f32).min(100.0) as u32;
        if st.shown != Some(percent) {
            st.shown = Some(percent);
            eprint!("\r{percent:>3}%  {}/{}", st.settled.min(st.total), st.total);
            let _ = std::io::stderr().flush();
        }
    }
}
