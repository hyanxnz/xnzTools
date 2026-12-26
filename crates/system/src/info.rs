//! `system.info`: a snapshot of this computer. Nothing is sent anywhere.

use serde::Serialize;
use serde_json::Value;
use sysinfo::{CpuRefreshKind, DiskKind, Disks, MemoryRefreshKind, RefreshKind, System};
use xnz_core::{CallCtx, Error, Result};

/// Dotted paths of the fields that could tell this computer apart from others.
const IDENTIFYING: &[&str] = &["hostname", "disks.name"];

#[derive(Serialize)]
struct Info {
    hostname: Option<String>,
    os: Os,
    computer: Computer,
    cpu: Cpu,
    memory: Memory,
    gpus: Vec<Gpu>,
    disks: Vec<Disk>,
    displays: Vec<Display>,
    battery: Option<Battery>,
    identifying: &'static [&'static str],
}

#[derive(Serialize, Default)]
struct Os {
    /// `Windows 11 Pro`
    name: String,
    /// `24H2`
    version: Option<String>,
    /// `26100.2605`
    build: Option<String>,
    arch: String,
    uptime_s: Option<u64>,
}

#[derive(Serialize, Default)]
struct Computer {
    manufacturer: Option<String>,
    model: Option<String>,
    board: Option<String>,
    bios: Option<String>,
}

#[derive(Serialize)]
struct Cpu {
    name: String,
    cores: Option<usize>,
    threads: usize,
    usage_percent: f32,
    mhz: u64,
}

#[derive(Serialize)]
struct Memory {
    total: u64,
    used: u64,
}

#[derive(Serialize)]
struct Gpu {
    name: String,
    memory: u64,
}

#[derive(Serialize)]
struct Disk {
    mount: String,
    name: String,
    /// `ssd`, `hdd` or absent.
    kind: Option<&'static str>,
    file_system: String,
    total: u64,
    free: u64,
    removable: bool,
}

#[derive(Serialize)]
struct Display {
    width: u32,
    height: u32,
    hz: Option<u32>,
    scale_percent: Option<u32>,
    primary: bool,
}

#[derive(Serialize)]
struct Battery {
    percent: Option<u8>,
    charging: bool,
    plugged: bool,
    seconds_left: Option<u32>,
}

pub fn call(ctx: &CallCtx, _: Value) -> Result<Value> {
    let kinds = RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()).with_cpu(CpuRefreshKind::everything());
    let mut sys = System::new_with_specifics(kinds).map_err(Error::internal)?;
    // Usage is the difference between two readings.
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    ctx.cancel.check()?;
    sys.refresh_cpu_usage();
    let first = sys.cpus().first();
    let mut disks: Vec<Disk> = Disks::new_with_refreshed_list().map_err(Error::internal)?.iter().map(disk).collect();
    disks.sort_by(|a, b| a.mount.cmp(&b.mount));
    let info = Info {
        hostname: System::host_name().ok(),
        os: Os { arch: System::cpu_arch(), uptime_s: System::uptime().ok(), ..os::edition() },
        computer: os::computer(),
        cpu: Cpu {
            name: first.map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            cores: System::physical_core_count().ok(),
            threads: sys.cpus().len(),
            usage_percent: (sys.global_cpu_usage() * 10.0).round() / 10.0,
            mhz: first.map_or(0, |c| c.frequency()),
        },
        memory: Memory { total: sys.total_memory(), used: sys.used_memory() },
        gpus: os::gpus(),
        disks,
        displays: os::displays(),
        battery: os::battery(),
        identifying: IDENTIFYING,
    };
    Ok(serde_json::to_value(info)?)
}

fn disk(d: &sysinfo::Disk) -> Disk {
    Disk {
        mount: d.mount_point().display().to_string(),
        name: d.name().to_string_lossy().into_owned(),
        kind: match d.kind() {
            DiskKind::SSD => Some("ssd"),
            DiskKind::HDD => Some("hdd"),
            _ => None,
        },
        file_system: d.file_system().to_string_lossy().into_owned(),
        total: d.total_space(),
        free: d.available_space(),
        removable: d.is_removable(),
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use crate::win::text;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::core::PCWSTR;
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

    pub fn edition() -> Os {
        let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
            return Os { name: "Windows".into(), ..Default::default() };
        };
        let s = |name| k.get_value::<String, _>(name).ok().filter(|v| !v.is_empty());
        let build = s("CurrentBuild");
        let number: u32 = build.as_deref().and_then(|b| b.parse().ok()).unwrap_or(0);
        let mut name = s("ProductName").unwrap_or_else(|| "Windows".into());
        // Windows 11 still calls itself 10 in the registry, for compatibility.
        if number >= 22000 {
            name = name.replace("Windows 10", "Windows 11");
        }
        let revision = k.get_value::<u32, _>("UBR").ok();
        let build = build.map(|b| revision.map_or(b.clone(), |r| format!("{b}.{r}")));
        Os { name, version: s("DisplayVersion").or(s("ReleaseId")), build, ..Default::default() }
    }

    pub fn computer() -> Computer {
        let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS") else {
            return Computer::default();
        };
        // Assemblers often leave the factory placeholders in.
        let s = |name| {
            let v = k.get_value::<String, _>(name).ok()?.trim().to_string();
            let filler = ["", "to be filled by o.e.m.", "system product name", "system manufacturer", "default string", "o.e.m."];
            (!filler.contains(&v.to_lowercase().as_str())).then_some(v)
        };
        Computer {
            manufacturer: s("SystemManufacturer"),
            model: s("SystemProductName"),
            board: s("BaseBoardProduct"),
            bios: s("BIOSVersion"),
        }
    }

    pub fn gpus() -> Vec<Gpu> {
        let mut out = vec![];
        let mut seen = vec![];
        // SAFETY: plain COM calls; every object is released by its wrapper.
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return out };
        for i in 0..16 {
            let Ok(desc) = (unsafe { factory.EnumAdapters1(i).and_then(|a| a.GetDesc1()) }) else { break };
            // Virtual displays (remote desktop tools) expose the real card again under another LUID,
            // so the card is told apart by its hardware ids.
            let id = (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision);
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || seen.contains(&id) {
                continue;
            }
            seen.push(id);
            out.push(Gpu { name: text(&desc.Description).trim().into(), memory: desc.DedicatedVideoMemory as u64 });
        }
        out
    }

    pub fn displays() -> Vec<Display> {
        let mut out = vec![];
        for i in 0..64 {
            let mut dev = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            // SAFETY: both structures announce their own size, as these calls require.
            if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut dev, 0) }.as_bool() {
                break;
            }
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            let name = PCWSTR(dev.DeviceName.as_ptr());
            if !unsafe { EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() || mode.dmPelsWidth == 0 {
                continue;
            }
            let (mut x, mut y) = (0, 0);
            let scale_percent = unsafe {
                let monitor = MonitorFromPoint(
                    windows::Win32::Foundation::POINT {
                        x: mode.Anonymous1.Anonymous2.dmPosition.x + 1,
                        y: mode.Anonymous1.Anonymous2.dmPosition.y + 1,
                    },
                    MONITOR_DEFAULTTONULL,
                );
                GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok().map(|()| (x * 100 + 48) / 96)
            };
            out.push(Display {
                width: mode.dmPelsWidth,
                height: mode.dmPelsHeight,
                // 0 and 1 mean "whatever the hardware does".
                hz: Some(mode.dmDisplayFrequency).filter(|f| *f > 1),
                scale_percent,
                primary: dev.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0 != 0,
            });
        }
        out.sort_by_key(|d| !d.primary);
        out
    }

    pub fn battery() -> Option<Battery> {
        const NO_BATTERY: u8 = 128;
        const CHARGING: u8 = 8;
        let mut s = SYSTEM_POWER_STATUS::default();
        // SAFETY: `s` is a valid output structure.
        unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
        if s.BatteryFlag == u8::MAX || s.BatteryFlag & NO_BATTERY != 0 {
            return None;
        }
        Some(Battery {
            percent: Some(s.BatteryLifePercent).filter(|p| *p <= 100),
            charging: s.BatteryFlag & CHARGING != 0,
            plugged: s.ACLineStatus == 1,
            seconds_left: Some(s.BatteryLifeTime).filter(|t| *t != u32::MAX),
        })
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    pub fn edition() -> Os {
        Os { name: System::long_os_version().unwrap_or_default(), version: System::os_version().ok(), ..Default::default() }
    }
    pub fn computer() -> Computer {
        Computer::default()
    }
    pub fn gpus() -> Vec<Gpu> {
        vec![]
    }
    pub fn displays() -> Vec<Display> {
        vec![]
    }
    pub fn battery() -> Option<Battery> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xnz_core::Env;

    #[test]
    fn describes_this_machine() {
        let env = Env::at("unused");
        let v = call(&CallCtx::standalone(&env), Value::Null).unwrap();
        assert!(!v["os"]["name"].as_str().unwrap().is_empty() && !v["cpu"]["name"].as_str().unwrap().is_empty());
        let (total, used) = (v["memory"]["total"].as_u64().unwrap(), v["memory"]["used"].as_u64().unwrap());
        assert!(total > 1 << 28 && used > 0 && used < total);
        assert!((0.0..=100.0).contains(&v["cpu"]["usage_percent"].as_f64().unwrap()));
        assert!(v["cpu"]["threads"].as_u64().unwrap() >= v["cpu"]["cores"].as_u64().unwrap_or(1));
        let disks = v["disks"].as_array().unwrap();
        assert!(!disks.is_empty() && disks.iter().all(|d| d["free"].as_u64() <= d["total"].as_u64()));
        for path in IDENTIFYING {
            let mut at = &v;
            for key in path.split('.') {
                at = &at[key];
                if at.is_array() {
                    at = &at[0];
                }
            }
            assert!(!at.is_null(), "{path} does not exist");
        }
    }
}
