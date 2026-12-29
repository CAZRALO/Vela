use crate::ipc::BackgroundAppItem;
use crate::platform::apps::extract_icon_data_uri;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    SW_SHOW,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

const WELL_KNOWN_TRAY_EXES: &[&str] = &[
    "evkey64.exe",
    "evkey32.exe",
    "unikeynt.exe",
    "openkey.exe",
    "lenovo legion toolkit.exe",
    "powertoys.exe",
    "securityhealthsystray.exe",
    "onedrive.exe",
    "nvidia overlay.exe",
    "spacedeskservicetray.exe",
    "ollama app.exe",
    "zalo.exe",
    "discord.exe",
    "telegram.exe",
    "steam.exe",
    "trafficmonitor.exe",
    "lively.exe",
    "sharex.exe",
    "everything.exe",
];

const EXCLUDED_EXES: &[&str] = &[
    "explorer.exe",
    "vela.exe",
    "svchost.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "applicationframehost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
];

pub fn normalize_tray_exe_key(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_lowercase()
}

fn read_notify_icon_tooltips() -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(root) = hkcu.open_subkey(r"Control Panel\NotifyIconSettings") else {
        return map;
    };
    for sub_name in root.enum_keys().filter_map(|k| k.ok()) {
        let Ok(sub) = root.open_subkey(&sub_name) else {
            continue;
        };
        let Ok(exe_raw) = sub.get_value::<String, _>("ExecutablePath") else {
            continue;
        };
        let key = normalize_tray_exe_key(&exe_raw);
        if key.is_empty() || EXCLUDED_EXES.contains(&key.as_str()) {
            continue;
        }
        let tip = sub
            .get_value::<String, _>("InitialTooltip")
            .unwrap_or_default()
            .trim()
            .to_string();
        map.entry(key)
            .and_modify(|existing| {
                if existing.is_empty() && !tip.is_empty() {
                    *existing = tip.clone();
                }
            })
            .or_insert(tip);
    }
    map
}

fn friendly_label(exe_key: &str, exe_path: &str) -> String {
    match exe_key {
        "evkey64.exe" | "evkey32.exe" => "EVKey".to_string(),
        "unikeynt.exe" | "unikey.exe" => "UniKey".to_string(),
        "openkey.exe" => "OpenKey".to_string(),
        "securityhealthsystray.exe" => "Windows Security".to_string(),
        "spacedeskservicetray.exe" => "spacedesk".to_string(),
        "wpscloudsvr.exe" => "WPS Cloud".to_string(),
        "ollama app.exe" => "Ollama".to_string(),
        "geminiapplauncher.exe" => "Gemini".to_string(),
        "launcher.app.exe" => "LAI Launcher".to_string(),
        "nvidia overlay.exe" => "NVIDIA Overlay".to_string(),
        "lenovo legion toolkit.exe" => "Legion Toolkit".to_string(),
        _ => Path::new(exe_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| exe_key.to_string()),
    }
}

fn proc_system() -> &'static Mutex<System> {
    static SYS: OnceLock<Mutex<System>> = OnceLock::new();
    SYS.get_or_init(|| Mutex::new(System::new().expect("sysinfo System")))
}

pub fn enumerate_background_apps() -> Vec<BackgroundAppItem> {
    let tooltips = read_notify_icon_tooltips();
    let mut sys = match proc_system().lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    let refresh = ProcessRefreshKind::nothing()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_memory();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

    let mut chosen: HashMap<String, (u32, String, f32)> = HashMap::new();
    for (pid, proc_info) in sys.processes() {
        let Some(exe) = proc_info.exe() else {
            continue;
        };
        let exe_path = exe.to_string_lossy().to_string();
        let key = normalize_tray_exe_key(&exe_path);
        if key.is_empty() || EXCLUDED_EXES.contains(&key.as_str()) {
            continue;
        }
        let is_tray = tooltips.contains_key(&key) || WELL_KNOWN_TRAY_EXES.contains(&key.as_str());
        if !is_tray {
            continue;
        }
        let mem_mb = proc_info.memory() as f32 / (1024.0 * 1024.0);
        let replace = chosen
            .get(&key)
            .map(|(_, _, prev_mem)| mem_mb > *prev_mem)
            .unwrap_or(true);
        if replace {
            chosen.insert(key, (pid.as_u32(), exe_path, mem_mb));
        }
    }

    let mut items: Vec<BackgroundAppItem> = chosen
        .into_iter()
        .map(|(key, (pid, exe_path, mem_mb))| {
            let name = friendly_label(&key, &exe_path);
            let tooltip = tooltips
                .get(&key)
                .cloned()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| name.clone());
            let icon_data_uri = extract_icon_data_uri(&exe_path, None);
            BackgroundAppItem {
                id: format!("tray:{key}"),
                name,
                tooltip,
                exe_path,
                pid,
                icon_data_uri,
                mem_mb: (mem_mb * 10.0).round() / 10.0,
            }
        })
        .collect();

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

pub fn open_background_app(exe_path: &str, pid: u32) {
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let data = &mut *(lparam.0 as *mut (u32, Option<HWND>));
        let mut wpid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        if wpid == data.0 {
            data.1 = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx: (u32, Option<HWND>) = (pid, None);
    unsafe {
        let _ = EnumWindows(
            Some(enum_cb),
            LPARAM(&mut ctx as *mut (u32, Option<HWND>) as isize),
        );
        if let Some(hwnd) = ctx.1 {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
            return;
        }
    }

    if !exe_path.is_empty() && Path::new(exe_path).exists() {
        let _ = open::that(exe_path);
    }
}

pub fn terminate_background_app(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(handle, 0).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

pub fn open_file_location(exe_path: &str) {
    if exe_path.is_empty() {
        return;
    }
    let _ = Command::new("explorer.exe")
        .arg(format!("/select,{exe_path}"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}
