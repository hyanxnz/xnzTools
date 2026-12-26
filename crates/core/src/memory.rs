//! Caps how much memory concurrent decoders may use, so 200 dropped photos don't swap the machine.

use parking_lot::{Condvar, Mutex};
use std::sync::Arc;

pub struct MemoryBudget {
    limit: u64,
    used: Mutex<u64>,
    freed: Condvar,
}

/// Releases its share when dropped.
pub struct MemoryGuard {
    budget: Arc<MemoryBudget>,
    bytes: u64,
}

impl MemoryBudget {
    pub fn new(limit: u64) -> Arc<Self> {
        Arc::new(Self { limit, used: Mutex::new(0), freed: Condvar::new() })
    }
    /// Half of physical memory.
    pub fn for_this_machine() -> Arc<Self> {
        Self::new(physical_memory() / 2)
    }
    /// Blocks until `bytes` fit. A request larger than the whole budget waits to run alone.
    pub fn reserve(self: &Arc<Self>, bytes: u64) -> MemoryGuard {
        let bytes = bytes.min(self.limit);
        let mut used = self.used.lock();
        while *used + bytes > self.limit {
            self.freed.wait(&mut used);
        }
        *used += bytes;
        MemoryGuard { budget: self.clone(), bytes }
    }
}

impl Drop for MemoryGuard {
    fn drop(&mut self) {
        *self.budget.used.lock() -= self.bytes;
        self.budget.freed.notify_all();
    }
}

const FALLBACK: u64 = 8 << 30;

#[cfg(windows)]
pub fn physical_memory() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `s` is a properly sized, writable MEMORYSTATUSEX with dwLength set as documented.
    match unsafe { GlobalMemoryStatusEx(&mut s) } {
        Ok(()) => s.ullTotalPhys,
        Err(_) => FALLBACK,
    }
}

#[cfg(not(windows))]
pub fn physical_memory() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| s.lines().next()?.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(FALLBACK, |kb| kb * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn oversized_request_runs_alone() {
        let b = MemoryBudget::new(100);
        let g = b.reserve(1_000);
        let b2 = b.clone();
        let t = std::thread::spawn(move || drop(b2.reserve(1)));
        std::thread::sleep(Duration::from_millis(30));
        assert!(!t.is_finished(), "second reservation must wait");
        drop(g);
        t.join().unwrap();
        assert_eq!(*b.used.lock(), 0);
    }
}
