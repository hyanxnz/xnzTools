//! `integration.*`: entries in Explorer's classic context menu and in "Send to". Per user, without
//! administrator rights, and removed completely when turned off or when the app is uninstalled
//! (`installer.nsh` repeats the names and the command line used here).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use xnz_core::{CallCtx, Error, Registry, Result};

pub fn register(r: &mut Registry) {
    r.call("integration.status", |_, _| Ok(serde_json::to_value(Integration::for_user()?.status()?)?));
    r.call("integration.set", call_set);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetArgs {
    part: Part,
    on: bool,
    /// Defaults to the running program.
    #[serde(default)]
    exe: Option<PathBuf>,
    /// Text of the menu entry; the default follows the language of Windows, like the rest of the menu.
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    ContextMenu,
    SendTo,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Status {
    pub context_menu: bool,
    pub send_to: bool,
    /// Program the entries point to.
    pub exe: Option<PathBuf>,
    /// The entries point to a program that is gone, as after moving the portable version.
    pub broken: bool,
}

/// Where the entries live. Tests point this at throwaway locations.
pub struct Integration {
    /// Registry key under `HKEY_CURRENT_USER`.
    pub classes: String,
    pub send_to: PathBuf,
}

fn call_set(_: &CallCtx, args: Value) -> Result<Value> {
    let a: SetArgs = serde_json::from_value(args)?;
    let exe = match a.exe {
        Some(e) => e,
        None => std::env::current_exe()?,
    };
    apply(&Integration::for_user()?, a.part, a.on.then_some(&exe), a.label.as_deref().unwrap_or(default_label()))
}

fn apply(place: &Integration, part: Part, exe: Option<&PathBuf>, label: &str) -> Result<Value> {
    match part {
        Part::ContextMenu => place.set_context_menu(exe.map(|e| (e.as_path(), label)))?,
        Part::SendTo => place.set_send_to(exe.map(PathBuf::as_path))?,
    }
    Ok(serde_json::to_value(place.status()?)?)
}

#[cfg(windows)]
fn default_label() -> &'static str {
    const PORTUGUESE: u16 = 0x16;
    // SAFETY: no arguments, no preconditions. The low ten bits are the primary language.
    let language = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff;
    if language == PORTUGUESE { "Abrir com o xnzTools" } else { "Open with xnzTools" }
}

#[cfg(not(windows))]
fn default_label() -> &'static str {
    "Open with xnzTools"
}

#[cfg_attr(not(windows), allow(dead_code))]
fn check_exe(exe: &std::path::Path) -> Result<()> {
    let is_exe = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !exe.is_absolute() || !is_exe || !exe.is_file() || exe.to_string_lossy().contains(['"', '%']) {
        return Err(Error::param("exe", "expected the full path of an existing .exe"));
    }
    Ok(())
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::win::{error, in_sta, text, wide};
    use std::io::ErrorKind;
    use std::path::Path;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{FOLDERID_SendTo, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
    use windows::core::{Interface, PCWSTR};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    const VERB: &str = "xnzTools";
    const LINK: &str = "xnzTools.lnk";
    /// Every file, and folders themselves.
    const TARGETS: [&str; 2] = ["*", "Directory"];

    impl Integration {
        pub fn for_user() -> Result<Self> {
            // SAFETY: the returned string is copied and then freed once.
            let send_to = unsafe {
                let p = SHGetKnownFolderPath(&FOLDERID_SendTo, KF_FLAG_DEFAULT, None).map_err(error)?;
                let s = p.to_string();
                CoTaskMemFree(Some(p.0.cast()));
                PathBuf::from(s.map_err(Error::internal)?)
            };
            Ok(Self { classes: r"Software\Classes".into(), send_to })
        }

        fn verb_key(&self, target: &str) -> String {
            format!(r"{}\{target}\shell\{VERB}", self.classes)
        }

        /// `Some((program, label))` adds the entry, `None` removes it.
        pub fn set_context_menu(&self, entry: Option<(&Path, &str)>) -> Result<()> {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let Some((exe, label)) = entry else {
                for target in TARGETS {
                    match hkcu.delete_subkey_all(self.verb_key(target)) {
                        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
                        _ => {}
                    }
                }
                return Ok(());
            };
            check_exe(exe)?;
            // `&` marks a shortcut key in menus; registry strings cannot hold control characters.
            let label: String = label.chars().filter(|c| !c.is_control()).take(80).collect::<String>().replace('&', "&&");
            for target in TARGETS {
                let (key, _) = hkcu.create_subkey(self.verb_key(target))?;
                key.set_value("MUIVerb", &label)?;
                key.set_value("Icon", &format!("\"{}\",0", exe.display()))?;
                key.set_value("MultiSelectModel", &"Player")?;
                let (command, _) = key.create_subkey("command")?;
                command.set_value("", &format!("\"{}\" --open \"%1\"", exe.display()))?;
            }
            Ok(())
        }

        pub fn set_send_to(&self, exe: Option<&Path>) -> Result<()> {
            let link = self.send_to.join(LINK);
            let Some(exe) = exe else {
                return match std::fs::remove_file(link) {
                    Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(()),
                };
            };
            check_exe(exe)?;
            let (exe, link) = (wide(exe), wide(link));
            // SAFETY: both strings are null-terminated and outlive the calls.
            let write = || unsafe {
                let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let exe = PCWSTR(exe.as_ptr());
                shell.SetPath(exe)?;
                // Explorer appends the selected files after this.
                shell.SetArguments(windows::core::w!("--open"))?;
                shell.SetIconLocation(exe, 0)?;
                shell.cast::<IPersistFile>()?.Save(PCWSTR(link.as_ptr()), true)
            };
            in_sta(|| write().map_err(error))
        }

        pub fn status(&self) -> Result<Status> {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let command = |target: &str| {
                let key = hkcu.open_subkey(format!(r"{}\command", self.verb_key(target))).ok()?;
                let line: String = key.get_value("").ok()?;
                line.strip_prefix('"')?.split_once('"').map(|(exe, _)| PathBuf::from(exe))
            };
            let menu = TARGETS.map(command);
            let link = self.link_target()?;
            let exe = menu.iter().flatten().next().or(link.as_ref()).cloned();
            let broken = menu.iter().flatten().chain(&link).any(|p| !p.is_file());
            Ok(Status { context_menu: menu.iter().all(Option::is_some), send_to: link.is_some(), exe, broken })
        }

        fn link_target(&self) -> Result<Option<PathBuf>> {
            let link = self.send_to.join(LINK);
            if !link.is_file() {
                return Ok(None);
            }
            let link = wide(link);
            // SAFETY: `link` is null-terminated; `buf` is passed with its length.
            let read = || unsafe {
                let mut buf = [0u16; 1024];
                let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                shell.cast::<IPersistFile>()?.Load(PCWSTR(link.as_ptr()), STGM_READ)?;
                shell.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
                Ok(PathBuf::from(text(&buf)))
            };
            in_sta(|| read().map(Some).map_err(error))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Writes only below a key of its own, removed even when a test fails.
        struct Sandbox {
            place: Integration,
            key: String,
            dir: tempfile::TempDir,
        }
        impl Drop for Sandbox {
            fn drop(&mut self) {
                let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.key);
            }
        }
        fn sandbox(name: &str) -> Sandbox {
            let dir = tempfile::tempdir().unwrap();
            let send_to = dir.path().join("Enviar para ação");
            std::fs::create_dir(&send_to).unwrap();
            let key = format!(r"Software\xnzTools-test-{}-{name}", std::process::id());
            Sandbox { place: Integration { classes: format!(r"{key}\Classes"), send_to }, key, dir }
        }
        fn exe(s: &Sandbox) -> PathBuf {
            let exe = s.dir.path().join("Programa é.exe");
            std::fs::write(&exe, b"MZ").unwrap();
            exe
        }

        #[test]
        fn adds_and_removes_everything() {
            let s = sandbox("full");
            let exe = exe(&s);
            let off = Status { context_menu: false, send_to: false, exe: None, broken: false };
            assert_eq!(s.place.status().unwrap(), off);
            s.place.set_context_menu(Some((&exe, "Abrir com P&D\n"))).unwrap();
            s.place.set_send_to(Some(&exe)).unwrap();
            assert_eq!(
                s.place.status().unwrap(),
                Status { context_menu: true, send_to: true, exe: Some(exe.clone()), broken: false }
            );

            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            for target in ["*", "Directory"] {
                let k = hkcu.open_subkey(format!(r"{}\Classes\{target}\shell\xnzTools", s.key)).unwrap();
                assert_eq!(k.get_value::<String, _>("MUIVerb").unwrap(), "Abrir com P&&D");
                assert_eq!(k.get_value::<String, _>("MultiSelectModel").unwrap(), "Player");
                let command: String = k.open_subkey("command").unwrap().get_value("").unwrap();
                assert_eq!(command, format!("\"{}\" --open \"%1\"", exe.display()));
            }

            // Twice, because removing what is not there must also work.
            for _ in 0..2 {
                s.place.set_context_menu(None).unwrap();
                s.place.set_send_to(None).unwrap();
                assert_eq!(s.place.status().unwrap(), off);
            }
            for target in ["*", "Directory"] {
                assert!(hkcu.open_subkey(format!(r"{}\Classes\{target}\shell\xnzTools", s.key)).is_err());
            }
            assert_eq!(std::fs::read_dir(&s.place.send_to).unwrap().count(), 0);
        }

        #[test]
        fn each_part_is_switched_on_its_own() {
            let s = sandbox("parts");
            let exe = exe(&s);
            let set = |part: &str, on: bool| {
                let a: SetArgs = serde_json::from_value(serde_json::json!({"part": part, "on": on})).unwrap();
                let v = apply(&s.place, a.part, a.on.then_some(&exe), default_label()).unwrap();
                (v["context_menu"].as_bool().unwrap(), v["send_to"].as_bool().unwrap())
            };
            assert_eq!(set("send_to", true), (false, true));
            assert_eq!(set("context_menu", true), (true, true));
            assert_eq!(set("send_to", false), (true, false));
            assert_eq!(set("context_menu", false), (false, false));
            assert!(serde_json::from_value::<SetArgs>(serde_json::json!({"part": "other", "on": true})).is_err());
        }

        #[test]
        fn notices_a_program_that_moved() {
            let s = sandbox("moved");
            let exe = exe(&s);
            s.place.set_send_to(Some(&exe)).unwrap();
            s.place.set_context_menu(Some((&exe, "x"))).unwrap();
            std::fs::remove_file(&exe).unwrap();
            assert!(s.place.status().unwrap().broken);
        }

        #[test]
        fn refuses_strange_programs() {
            let s = sandbox("refuse");
            std::fs::write(s.dir.path().join("a.bat"), b"").unwrap();
            for bad in [PathBuf::from("a.exe"), s.dir.path().join("a.bat"), s.dir.path().join("missing.exe")] {
                assert_eq!(s.place.set_context_menu(Some((&bad, "x"))).unwrap_err().param.as_deref(), Some("exe"));
                assert_eq!(s.place.set_send_to(Some(&bad)).unwrap_err().param.as_deref(), Some("exe"));
            }
        }
    }
}

#[cfg(not(windows))]
impl Integration {
    pub fn for_user() -> Result<Self> {
        Err(Error::unsupported("Explorer integration only exists on Windows"))
    }
    pub fn set_context_menu(&self, _: Option<(&std::path::Path, &str)>) -> Result<()> {
        Self::for_user().map(|_| ())
    }
    pub fn set_send_to(&self, _: Option<&std::path::Path>) -> Result<()> {
        Self::for_user().map(|_| ())
    }
    pub fn status(&self) -> Result<Status> {
        Err(Self::for_user().err().unwrap_or_else(|| Error::unsupported("not available")))
    }
}
