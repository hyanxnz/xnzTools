//! Small helpers shared by the modules that talk to Windows.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize,
};
use xnz_core::{Error, ErrorCode, Result};

/// Null-terminated UTF-16.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Text up to the first null.
pub fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

pub fn error(e: windows::core::Error) -> Error {
    // HRESULT_FROM_WIN32 values carry an ordinary error number, which std already knows how to sort.
    let code = e.code().0 as u32;
    if code >> 16 == 0x8007 {
        return std::io::Error::from_raw_os_error((code & 0xffff) as i32).into();
    }
    Error::new(ErrorCode::Internal, format!("{} (0x{code:08x})", e.message()))
}

fn on_new_thread<T: Send>(f: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|s| s.spawn(f).join().unwrap_or_else(|_| Err(Error::internal("a Windows call panicked"))))
}

/// Runs `f` on a fresh single-threaded apartment, which shell interfaces expect. The caller's
/// thread keeps its own COM setup.
pub fn in_sta<T: Send>(f: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    on_new_thread(move || {
        // SAFETY: balanced by CoUninitialize below, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().map_err(error)?;
        let out = f();
        unsafe { CoUninitialize() };
        out
    })
}

/// Runs `f` where WinRT calls may block. The multithreaded apartment is kept for the life of the
/// process: `windows` caches activation factories, and they would dangle once COM shut down.
pub fn in_mta<T: Send>(f: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    static KEEP: OnceLock<bool> = OnceLock::new();
    // SAFETY: no preconditions. The returned cookie, only needed to undo this, is dropped on purpose.
    if !KEEP.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok()) {
        return Err(Error::internal("COM is not available"));
    }
    // A thread that never initialized COM belongs to that apartment implicitly.
    on_new_thread(f)
}
