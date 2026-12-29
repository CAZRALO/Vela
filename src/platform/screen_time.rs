use crate::config::{app_data_dir, atomic_write_json, AppConfig};
use crate::ipc::{BackendEvent, ScreenTimeApp, ScreenTimeDaySummary, ScreenTimeSnapshot};
use crate::windows_ui::AppEvent;
use chrono::{Duration as ChronoDuration, Local};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const SAMPLE_SECS: u64 = 3;
const IDLE_THRESHOLD_MS: u32 = 120_000;

const EXCLUDED_EXES: &[&str] = &[
    "vela.exe",
    "lockapp.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "applicationframehost.exe",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScreenTimeAppEntry {
    pub name: String,
    pub exe_path: String,
    pub secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScreenTimeStore {
    pub days: BTreeMap<String, BTreeMap<String, ScreenTimeAppEntry>>,
}

pub enum ScreenTimeCmd {
    Refresh,
    ResetToday,
}

fn store_path() -> PathBuf {
    app_data_dir().join("screen_time.json")
}

fn cache() -> &'static Mutex<ScreenTimeSnapshot> {
    static C: OnceLock<Mutex<ScreenTimeSnapshot>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(ScreenTimeSnapshot::default()))
}

pub fn latest_snapshot() -> ScreenTimeSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn load_store() -> ScreenTimeStore {
    fs::read_to_string(store_path())
        .ok()
        .and_then(|s| serde_json::from_str::<ScreenTimeStore>(&s).ok())
        .unwrap_or_default()
}

pub fn save_store(store: &ScreenTimeStore) {
    let _ = atomic_write_json(&store_path(), store);
}

fn pretty_app_name(exe_key: &str) -> String {
    let stem = exe_key.strip_suffix(".exe").unwrap_or(exe_key);
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => exe_key.to_string(),
    }
}

pub fn record_sample(
    store: &mut ScreenTimeStore,
    date_iso: &str,
    exe_path: &str,
    secs: u64,
) {
    let exe_key = exe_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(exe_path)
        .to_ascii_lowercase();
    if exe_key.is_empty() || EXCLUDED_EXES.contains(&exe_key.as_str()) {
        return;
    }
    let day = store.days.entry(date_iso.to_string()).or_default();
    let entry = day.entry(exe_key.clone()).or_insert_with(|| ScreenTimeAppEntry {
        name: pretty_app_name(&exe_key),
        exe_path: exe_path.to_string(),
        secs: 0,
    });
    entry.secs = entry.secs.saturating_add(secs);
    if !exe_path.is_empty() {
        entry.exe_path = exe_path.to_string();
    }

    // Keep only the latest 14 days.
    while store.days.len() > 14 {
        if let Some(oldest) = store.days.keys().next().cloned() {
            store.days.remove(&oldest);
        } else {
            break;
        }
    }
}

pub fn build_snapshot(
    store: &ScreenTimeStore,
    enabled: bool,
    today_date: &str,
    active_app: &str,
    is_idle: bool,
) -> ScreenTimeSnapshot {
    let mut apps_today: Vec<ScreenTimeApp> = store
        .days
        .get(today_date)
        .map(|m| {
            m.iter()
                .map(|(k, v)| ScreenTimeApp {
                    exe_key: k.clone(),
                    name: v.name.clone(),
                    exe_path: v.exe_path.clone(),
                    secs: v.secs,
                    pct: 0.0,
                })
                .collect()
        })
        .unwrap_or_default();
    apps_today.sort_by(|a, b| b.secs.cmp(&a.secs));
    let total_secs_today: u64 = apps_today.iter().map(|a| a.secs).sum();
    if total_secs_today > 0 {
        for a in &mut apps_today {
            a.pct = ((a.secs as f32 / total_secs_today as f32) * 1000.0).round() / 10.0;
        }
    }
    apps_today.truncate(20);

    let today_naive = chrono::NaiveDate::parse_from_str(today_date, "%Y-%m-%d")
        .unwrap_or_else(|_| Local::now().date_naive());
    let mut last_7_days = Vec::with_capacity(7);
    for back in (0..7).rev() {
        let d = today_naive - ChronoDuration::days(back);
        let iso = d.format("%Y-%m-%d").to_string();
        let lbl = d.format("%d/%m").to_string();
        let total = store
            .days
            .get(&iso)
            .map(|m| m.values().map(|e| e.secs).sum())
            .unwrap_or(0);
        last_7_days.push(ScreenTimeDaySummary {
            date: iso,
            label: lbl,
            total_secs: total,
        });
    }

    ScreenTimeSnapshot {
        enabled,
        today_date: today_date.to_string(),
        total_secs_today,
        active_app: active_app.to_string(),
        is_idle,
        apps_today,
        last_7_days,
        updated_at: Local::now().format("%H:%M").to_string(),
    }
}

fn is_user_idle() -> bool {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !GetLastInputInfo(&mut lii).as_bool() {
            return false;
        }
        let now = GetTickCount();
        now.wrapping_sub(lii.dwTime) >= IDLE_THRESHOLD_MS
    }
}

fn foreground_exe_path() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

pub fn spawn_screen_time_worker(
    cfg: Arc<Mutex<AppConfig>>,
    proxy: EventLoopProxy<AppEvent>,
) -> mpsc::Sender<ScreenTimeCmd> {
    let (tx, rx) = mpsc::channel::<ScreenTimeCmd>();
    std::thread::spawn(move || {
        let mut store = load_store();
        let mut ticks = 0u64;
        let mut active_app = String::new();
        let mut last_idle = false;

        let init_today = Local::now().format("%Y-%m-%d").to_string();
        let init_en = cfg.lock().map(|c| c.screen_time_enabled).unwrap_or(true);
        let init_snap = build_snapshot(&store, init_en, &init_today, "", false);
        if let Ok(mut g) = cache().lock() {
            *g = init_snap.clone();
        }
        let _ = proxy.send_event(AppEvent::Backend(BackendEvent::ScreenTime { data: init_snap }));

        loop {
            let force_emit = match rx.recv_timeout(Duration::from_secs(SAMPLE_SECS)) {
                Ok(ScreenTimeCmd::Refresh) => true,
                Ok(ScreenTimeCmd::ResetToday) => {
                    let today = Local::now().format("%Y-%m-%d").to_string();
                    store.days.remove(&today);
                    save_store(&store);
                    true
                }
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };

            let enabled = cfg.lock().map(|c| c.screen_time_enabled).unwrap_or(true);
            let today = Local::now().format("%Y-%m-%d").to_string();

            if enabled && !force_emit {
                let idle = is_user_idle();
                last_idle = idle;
                if !idle {
                    if let Some(path) = foreground_exe_path() {
                        let key = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_ascii_lowercase();
                        active_app = pretty_app_name(&key);
                        record_sample(&mut store, &today, &path, SAMPLE_SECS);
                    }
                }
            }

            ticks = ticks.wrapping_add(1);
            if ticks % 10 == 0 && enabled {
                save_store(&store);
            }
            if force_emit || ticks % 5 == 0 {
                let snap = build_snapshot(&store, enabled, &today, &active_app, last_idle);
                if let Ok(mut g) = cache().lock() {
                    *g = snap.clone();
                }
                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::ScreenTime { data: snap }));
            }
        }
        save_store(&store);
    });
    tx
}
