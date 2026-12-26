//! Opening results with the user's own programs. Only for things that exist, and never running code.

use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use url::Url;
use xnz_core::kind::ext_of;
use xnz_core::{CallCtx, Error, ErrorCode, Registry, Result};

/// Opening one of these would run it. Results never need that, so they are shown in their folder instead.
const RUNNABLE: &[&str] = &[
    "exe",
    "com",
    "scr",
    "pif",
    "cpl",
    "msi",
    "msp",
    "msix",
    "appx",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "ws",
    "wsf",
    "wsh",
    "hta",
    "jar",
    "reg",
    "inf",
    "lnk",
    "url",
    "scf",
    "msc",
    "application",
    "gadget",
    "chm",
    "hlp",
    "settingcontent-ms",
];

pub fn register(r: &mut Registry) {
    r.call("shell.open", |_, a| {
        let revealed = !open(&path(a)?)?;
        Ok(json!({ "revealed": revealed }))
    });
    r.call("shell.reveal", |_, a| reveal(&path(a)?).map(|()| Value::Null));
    r.call("shell.open_url", call_open_url);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathArg {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UrlArg {
    url: String,
}

fn path(args: Value) -> Result<PathBuf> {
    Ok(serde_json::from_value::<PathArg>(args)?.path)
}

fn call_open_url(_: &CallCtx, args: Value) -> Result<Value> {
    open_url(&serde_json::from_value::<UrlArg>(args)?.url).map(|()| Value::Null)
}

/// Full path of something that exists.
fn existing(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err(Error::param("path", "expected a full path"));
    }
    std::fs::metadata(path)?;
    Ok(std::path::absolute(path)?)
}

fn is_runnable(path: &Path) -> bool {
    // Windows ignores trailing dots and spaces, so `a.exe.` still runs.
    let name = path.to_string_lossy();
    path.is_file() && RUNNABLE.contains(&ext_of(Path::new(name.trim_end_matches(['.', ' ']))).as_str())
}

/// Opens a file or folder with its default program. Returns `false` when it was only shown in its folder.
pub fn open(path: &Path) -> Result<bool> {
    let path = existing(path)?;
    if is_runnable(&path) {
        return reveal(&path).map(|()| false);
    }
    sys::launch(path.as_os_str()).map(|()| true)
}

/// Opens the folder with the item selected.
pub fn reveal(path: &Path) -> Result<()> {
    sys::reveal(&existing(path)?)
}

/// Opens an `http` or `https` address in the default browser.
pub fn open_url(url: &str) -> Result<()> {
    sys::launch(web_url(url)?.as_str().as_ref())
}

fn web_url(url: &str) -> Result<Url> {
    let parsed =
        Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()));
    parsed.ok_or_else(|| Error::new(ErrorCode::InvalidInput, "only http and https addresses can be opened"))
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::win::{error, in_sta, wide};
    use std::ffi::OsStr;
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    pub fn launch(target: &OsStr) -> Result<()> {
        let target = wide(target);
        in_sta(|| {
            // SAFETY: `target` is null-terminated and outlives the call.
            let code = unsafe {
                ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
            };
            match code.0 as usize {
                33.. => Ok(()),
                31 => Err(Error::unsupported("no program is associated with this kind of file")),
                5 => Err(Error::new(ErrorCode::PermissionDenied, "access denied")),
                2 | 3 => Err(Error::new(ErrorCode::NotFound, "not found")),
                n => Err(Error::internal(format!("ShellExecute failed with code {n}"))),
            }
        })
    }

    pub fn reveal(path: &Path) -> Result<()> {
        let path = wide(path);
        in_sta(|| {
            // SAFETY: `path` is null-terminated; the item list is freed exactly once.
            unsafe {
                let item = ILCreateFromPathW(PCWSTR(path.as_ptr()));
                if item.is_null() {
                    return Err(Error::new(ErrorCode::NotFound, "Explorer cannot show this location"));
                }
                let shown = SHOpenFolderAndSelectItems(item, None, 0).map_err(error);
                ILFree(Some(item));
                shown
            }
        })
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    pub fn launch(_: &std::ffi::OsStr) -> Result<()> {
        Err(Error::unsupported("opening files is only available on Windows for now"))
    }
    pub fn reveal(_: &Path) -> Result<()> {
        Err(Error::unsupported("showing files is only available on Windows for now"))
    }
}

/// The parts that open windows are not exercised here; see the validation log.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_does_not_exist_or_is_not_the_web() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(open(&dir.path().join("não existe.txt")).unwrap_err().code, ErrorCode::NotFound);
        assert_eq!(reveal(Path::new("relative.txt")).unwrap_err().param.as_deref(), Some("path"));
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:about",
            "calc.exe",
            "http://",
            "",
            r"\\host\share",
        ] {
            assert!(web_url(bad).is_err(), "{bad}");
        }
        assert_eq!(web_url("https://example.com/a b\"&calc").unwrap().as_str(), "https://example.com/a%20b%22&calc");
    }

    #[test]
    fn programs_are_recognized() {
        let dir = tempfile::tempdir().unwrap();
        for (name, want) in [("a.EXE", true), ("relatório.pdf.lnk", true), ("b.ps1", true), ("photo.png", false), ("exe", false)]
        {
            let p = dir.path().join(name);
            std::fs::write(&p, b"x").unwrap();
            assert_eq!(is_runnable(&p), want, "{name}");
        }
        std::fs::create_dir(dir.path().join("folder.exe")).unwrap();
        assert!(!is_runnable(&dir.path().join("folder.exe")));
    }
}
