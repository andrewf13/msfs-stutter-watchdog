//! Reads the settings that affect how the sim runs. Read only: nothing here changes a thing.

use crate::win::{from_wide, unix_ms};
use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use watchdog_core::changes::{Snapshot, Values};
use watchdog_core::{smbios, usercfg};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Power::{PowerGetActiveScheme, PowerReadFriendlyName};
use windows_sys::Win32::System::SystemInformation::{GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable};
use winreg::enums::*;
use winreg::types::FromRegValue;
use winreg::{RegKey, HKEY};

const CARDS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

pub fn read() -> Snapshot {
    let mut groups = BTreeMap::new();
    let mut add = |name: &str, values: Option<Values>| {
        if let Some(v) = values.filter(|v| !v.is_empty()) {
            groups.insert(name.to_string(), v);
        }
    };
    let cfg = sim_folder().and_then(|dir| fs::read(dir.join("UserCfg.opt")).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
    add("msfs", cfg.as_deref().map(usercfg::parse));
    add("windows", Some(windows()));
    add("graphics", Some(graphics()));
    add("amd", amd());
    add("nvidia", nvidia());
    add("hardware", Some(hardware()));
    add("startup", Some(startup()));
    add("programs", Some(programs()));
    // An empty Community folder still counts as read, so the first add-on shows up as added.
    if let Some(found) = cfg.as_deref().and_then(usercfg::packages_path).and_then(|p| addons(&Path::new(&p).join("Community"))) {
        groups.insert("addons".to_string(), found);
    }
    Snapshot { at: unix_ms(), groups }
}

/// The 2024 sim's settings folder: Microsoft Store first, then Steam.
fn sim_folder() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    // With both installed, the one used last is the one that matters.
    [
        local.join(r"Packages\Microsoft.Limitless_8wekyb3d8bbwe\LocalCache"),
        roaming.join("Microsoft Flight Simulator 2024"),
    ]
    .into_iter()
    .filter_map(|p| Some((fs::metadata(p.join("UserCfg.opt")).ok()?.modified().ok()?, p)))
    .max_by_key(|p| p.0)
    .map(|p| p.1)
}

fn addons(community: &Path) -> Option<Values> {
    let mut out = Values::new();
    for entry in fs::read_dir(community).ok()?.flatten() {
        let path = entry.path(); // may be a link made by an add-on manager; reading follows it
        if !path.is_dir() {
            continue;
        }
        let version = fs::read(path.join("manifest.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
            .and_then(|m| m.get("package_version")?.as_str().map(str::to_string));
        out.insert(entry.file_name().to_string_lossy().into_owned(), version.unwrap_or_else(|| "Installed".into()));
    }
    Some(out)
}

fn value<T: FromRegValue>(root: HKEY, path: &str, name: &str) -> Option<T> {
    RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()?.get_value(name).ok()
}

fn on(v: bool) -> String {
    if v { "On" } else { "Off" }.to_string()
}

fn windows() -> Values {
    let mut out = Values::new();
    let version = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    if let (Some(build), Some(revision)) = (value::<String>(HKEY_LOCAL_MACHINE, version, "CurrentBuildNumber"), value::<u32>(HKEY_LOCAL_MACHINE, version, "UBR")) {
        let name: String = value(HKEY_LOCAL_MACHINE, version, "DisplayVersion").unwrap_or_default();
        out.insert("Windows version".into(), format!("{name} ({build}.{revision})").trim().to_string());
    }
    let mut flag = |name: &str, state: Option<bool>| {
        out.insert(name.into(), state.map_or("Windows default".into(), on));
    };
    flag("Game Mode", value::<u32>(HKEY_CURRENT_USER, r"Software\Microsoft\GameBar", "AutoGameModeEnabled").map(|v| v != 0));
    flag("Hardware-accelerated GPU scheduling", value::<u32>(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode").map(|v| v == 2));
    flag("Background game recording", value::<u32>(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "HistoricalCaptureEnabled").map(|v| v != 0));
    flag("Memory integrity", value::<u32>(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity", "Enabled").map(|v| v != 0));
    // One value holds several switches: "VRROptimizeEnable=1;SwapEffectUpgradeEnable=1;"
    let direct: String = value(HKEY_CURRENT_USER, r"Software\Microsoft\DirectX\UserGpuPreferences", "DirectXUserGlobalSettings").unwrap_or_default();
    let part = |name: &str| direct.split(';').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(|v| v == "1");
    flag("Variable refresh rate", part("VRROptimizeEnable"));
    flag("Optimisations for windowed games", part("SwapEffectUpgradeEnable"));
    if let Some(plan) = power_plan() {
        out.insert("Power plan".into(), plan);
    }
    for (name, mode) in screens() {
        out.insert(name, mode);
    }
    out
}

fn power_plan() -> Option<String> {
    unsafe {
        let mut id = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut id) != 0 {
            return None;
        }
        let mut name = [0u16; 256];
        let mut size = 512u32;
        let ok = PowerReadFriendlyName(std::ptr::null_mut(), id, std::ptr::null(), std::ptr::null(), name.as_mut_ptr().cast(), &mut size) == 0;
        windows_sys::Win32::Foundation::LocalFree(id.cast());
        ok.then(|| from_wide(&name)).filter(|n| !n.is_empty())
    }
}

fn screens() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        for i in 0.. {
            let mut device: DISPLAY_DEVICEW = std::mem::zeroed();
            device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), i, &mut device, 0) == 0 {
                break;
            }
            let mut mode: DEVMODEW = std::mem::zeroed();
            mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0 && EnumDisplaySettingsW(device.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0 {
                out.push((format!("Screen {}", out.len() + 1), format!("{} x {} at {} Hz", mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency)));
            }
        }
    }
    out
}

/// Each graphics card's registry key.
fn cards() -> Vec<RegKey> {
    let Ok(class) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(CARDS) else { return Vec::new() };
    class.enum_keys().flatten().filter(|k| k.len() == 4 && k.bytes().all(|b| b.is_ascii_digit())).filter_map(|k| class.open_subkey(k).ok()).collect()
}

fn graphics() -> Values {
    let mut out = Values::new();
    for card in cards() {
        let text = |name: &str| card.get_value::<String, _>(name).ok();
        let (Some(name), Some(driver)) = (text("DriverDesc"), text("DriverVersion")) else { continue };
        // AMD's own version number is the one people know a release by.
        out.insert(format!("{name} driver"), text("RadeonSoftwareVersion").map_or(driver.clone(), |v| format!("Adrenalin {v} ({driver})")));
    }
    out
}

pub fn graphics_memory_mb() -> f32 {
    cards().iter().filter_map(|c| c.get_value::<u64, _>("HardwareInformation.qwMemorySize").ok()).max().map_or(0.0, |b| b as f32 / 1_048_576.0)
}

/// Settings from AMD's Adrenalin app, as its driver stores them. AMD doesn't document the names,
/// so they're shown as they are.
fn amd() -> Option<Values> {
    let mut out = Values::new();
    for card in cards() {
        if !card.get_value::<String, _>("ProviderName").is_ok_and(|p| p.contains("Advanced Micro") || p.contains("AMD")) {
            continue;
        }
        let Ok(umd) = card.open_subkey("UMD") else { continue };
        for (name, v) in umd.enum_values().flatten() {
            out.insert(name, readable(&v));
        }
    }
    Some(out)
}

fn nvidia() -> Option<Values> {
    let folder = PathBuf::from(std::env::var_os("ProgramData")?).join(r"NVIDIA Corporation\Drs");
    let print = fingerprint(&folder.join("nvdrsdb0.bin"))?;
    Some([("NVIDIA Control Panel settings".to_string(), print)].into())
}

/// A short stand-in for a file's contents, to notice when they change.
fn fingerprint(path: &Path) -> Option<String> {
    let mut h = DefaultHasher::new();
    fs::read(path).ok()?.hash(&mut h);
    Some(format!("version {:06x}", h.finish() & 0xFF_FFFF))
}

fn readable(v: &winreg::RegValue) -> String {
    match v.vtype {
        REG_SZ | REG_EXPAND_SZ => String::from_reg_value(v).unwrap_or_default(),
        REG_DWORD => u32::from_reg_value(v).map_or(String::new(), |n| n.to_string()),
        // AMD stores most of its text as raw 16-bit characters.
        _ if v.bytes.len() >= 2 && v.bytes.len() % 2 == 0 && v.bytes.chunks(2).all(|c| c[1] == 0 && (c[0] == 0 || (32..127).contains(&c[0]))) => {
            from_wide(&v.bytes.chunks(2).map(|c| c[0] as u16).collect::<Vec<_>>())
        }
        _ => v.bytes.iter().take(16).map(|b| format!("{b:02x}")).collect(),
    }
}

fn hardware() -> Values {
    let mut out = Values::new();
    let mut add = |name: &str, v: Option<String>| {
        if let Some(v) = v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            out.insert(name.into(), v);
        }
    };
    add("Processor", value(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString"));
    let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
    add("BIOS version", value(HKEY_LOCAL_MACHINE, bios, "BIOSVersion"));
    add("BIOS date", value(HKEY_LOCAL_MACHINE, bios, "BIOSReleaseDate"));
    let mut kb = 0u64;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0 {
        add("Memory", Some(format!("{} GB", kb / 1_048_576)));
    }
    let speeds: Vec<u32> = smbios::memory(&firmware_table()).iter().map(|m| m.1).filter(|s| *s > 0).collect();
    add("Memory speed", speeds.iter().min().map(|s| format!("{s} MT/s")));
    out
}

fn firmware_table() -> Vec<u8> {
    let raw = u32::from_be_bytes(*b"RSMB");
    unsafe {
        let size = GetSystemFirmwareTable(raw, 0, std::ptr::null_mut(), 0);
        let mut table = vec![0u8; size as usize];
        let got = GetSystemFirmwareTable(raw, 0, table.as_mut_ptr().cast(), size) as usize;
        table.truncate(got.min(size as usize));
        // Windows puts eight bytes of its own in front.
        table.split_off(table.len().min(8))
    }
}

/// Programs that start with Windows, and whether Task Manager has them switched off.
fn startup() -> Values {
    let mut out = Values::new();
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let approved = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Ok(key) = RegKey::predef(root).open_subkey(run) else { continue };
        let states = RegKey::predef(root).open_subkey(approved).ok();
        for (name, _) in key.enum_values().flatten() {
            let off = states.as_ref().and_then(|s| s.get_raw_value(&name).ok()).is_some_and(|v| v.bytes.first().is_some_and(|b| b % 2 == 1));
            out.insert(name, on(!off));
        }
    }
    out
}

fn programs() -> Values {
    let mut out = Values::new();
    let list = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    for (root, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)] {
        let Ok(key) = RegKey::predef(root).open_subkey_with_flags(list, KEY_READ | view) else { continue };
        for app in key.enum_keys().flatten().filter_map(|k| key.open_subkey(k).ok()) {
            let Ok(name) = app.get_value::<String, _>("DisplayName") else { continue };
            // Parts of other programs, and Edge, which updates itself every few days.
            if app.get_value::<u32, _>("SystemComponent").is_ok_and(|v| v == 1) || name.starts_with("Microsoft Edge") {
                continue;
            }
            out.insert(name, app.get_value("DisplayVersion").unwrap_or_else(|_| "Installed".into()));
        }
    }
    out
}
