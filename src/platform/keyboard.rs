use crate::ipc::{ImeAppInfo, KeyboardLayoutItem, KeyboardState};
use crate::platform::apps::extract_icon_data_uri;
use std::collections::HashSet;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetKeyboardLayout, GetKeyboardLayoutList, SendInput, HKL, INPUT,
    INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KLF_SETFORPROCESS, VK_LWIN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SetForegroundWindow,
};

const WM_INPUTLANGCHANGEREQUEST: u32 = 0x0050;
const INPUTLANGCHANGE_SYSCHARSET: usize = 0x0001;

static LAST_EXTERNAL_FG_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn track_foreground_window() {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid != 0 && pid != std::process::id() {
            LAST_EXTERNAL_FG_HWND.store(fg.0 as isize, Ordering::Relaxed);
        }
    }
}

pub fn locale_info_from_lang_id(lang_id: u16) -> (String, String) {
    match lang_id {
        0x0409 => ("ENG".to_string(), "English (United States)".to_string()),
        0x0809 => ("ENG".to_string(), "English (United Kingdom)".to_string()),
        0x0C09 => ("ENG".to_string(), "English (Australia)".to_string()),
        0x1009 => ("ENG".to_string(), "English (Canada)".to_string()),
        0x042A => ("VIE".to_string(), "Tiếng Việt".to_string()),
        0x0411 => ("JPN".to_string(), "日本語 (Japanese)".to_string()),
        0x0412 => ("KOR".to_string(), "한국어 (Korean)".to_string()),
        0x0804 => ("CHS".to_string(), "中文 (简体)".to_string()),
        0x0404 => ("CHT".to_string(), "中文 (繁體)".to_string()),
        0x040C => ("FRA".to_string(), "Français".to_string()),
        0x0407 => ("DEU".to_string(), "Deutsch".to_string()),
        0x0C0A | 0x040A => ("ESP".to_string(), "Español".to_string()),
        0x0419 => ("RUS".to_string(), "Русский".to_string()),
        0x041E => ("THA".to_string(), "ไทย (Thai)".to_string()),
        _ => match lang_id & 0x03FF {
            0x09 => ("ENG".to_string(), format!("English (0x{lang_id:04X})")),
            0x2A => ("VIE".to_string(), "Tiếng Việt".to_string()),
            0x11 => ("JPN".to_string(), "日本語".to_string()),
            0x12 => ("KOR".to_string(), "한국어".to_string()),
            0x04 => ("CHN".to_string(), "中文".to_string()),
            0x0C => ("FRA".to_string(), "Français".to_string()),
            0x07 => ("DEU".to_string(), "Deutsch".to_string()),
            0x0A => ("ESP".to_string(), "Español".to_string()),
            0x19 => ("RUS".to_string(), "Русский".to_string()),
            0x1E => ("THA".to_string(), "ไทย".to_string()),
            _ => (format!("{lang_id:04X}"), format!("Layout 0x{lang_id:04X}")),
        },
    }
}

fn ime_cache() -> &'static Mutex<(Instant, Option<ImeAppInfo>, Option<System>)> {
    static CACHE: OnceLock<Mutex<(Instant, Option<ImeAppInfo>, Option<System>)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new((
            Instant::now() - Duration::from_secs(30),
            None,
            System::new().ok(),
        ))
    })
}

fn detect_vietnamese_ime() -> Option<ImeAppInfo> {
    let mut guard = match ime_cache().lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if guard.0.elapsed() < Duration::from_secs(5) {
        return guard.1.clone();
    }
    guard.0 = Instant::now();
    let sys = guard.2.as_mut()?;
    let refresh = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

    let candidates = [
        ("evkey64.exe", "EVKey", "Ctrl+Shift / Alt+Z"),
        ("evkey32.exe", "EVKey", "Ctrl+Shift / Alt+Z"),
        ("unikeynt.exe", "UniKey", "Ctrl+Shift / Alt+Z"),
        ("unikey.exe", "UniKey", "Ctrl+Shift / Alt+Z"),
        ("openkey.exe", "OpenKey", "Ctrl+Shift / Alt+Z"),
    ];

    let mut found = None;
    for (pid, proc_info) in sys.processes() {
        let Some(exe) = proc_info.exe() else {
            continue;
        };
        let fname = exe
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if let Some((_, label, shortcut)) = candidates.iter().find(|(c, _, _)| *c == fname) {
            let exe_path = exe.to_string_lossy().to_string();
            found = Some(ImeAppInfo {
                pid: pid.as_u32(),
                name: label.to_string(),
                exe_path: exe_path.clone(),
                shortcut: shortcut.to_string(),
                icon_data_uri: extract_icon_data_uri(&exe_path, None),
            });
            break;
        }
    }
    guard.1 = found.clone();
    found
}

fn active_hkl_for_external() -> HKL {
    unsafe {
        let saved = LAST_EXTERNAL_FG_HWND.load(Ordering::Relaxed);
        if saved != 0 {
            let hwnd = HWND(saved as *mut _);
            let tid = GetWindowThreadProcessId(hwnd, None);
            if tid != 0 {
                let h = GetKeyboardLayout(tid);
                if !h.0.is_null() {
                    return h;
                }
            }
        }
        GetKeyboardLayout(0)
    }
}

pub fn get_keyboard_state() -> KeyboardState {
    track_foreground_window();
    let active_hkl = active_hkl_for_external();
    let active_val = active_hkl.0 as isize;

    let mut hkls = vec![HKL::default(); 16];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut hkls)) }.max(0) as usize;
    hkls.truncate(count);

    let mut seen = HashSet::new();
    let mut layouts = Vec::new();
    for h in hkls {
        let raw = h.0 as isize;
        if raw == 0 || !seen.insert(raw) {
            continue;
        }
        let lang_id = (raw as usize & 0xFFFF) as u16;
        let (short_code, display_name) = locale_info_from_lang_id(lang_id);
        layouts.push(KeyboardLayoutItem {
            hkl: raw,
            lang_id,
            short_code,
            display_name,
            active: raw == active_val,
        });
    }

    if layouts.is_empty() && active_val != 0 {
        let lang_id = (active_val as usize & 0xFFFF) as u16;
        let (short_code, display_name) = locale_info_from_lang_id(lang_id);
        layouts.push(KeyboardLayoutItem {
            hkl: active_val,
            lang_id,
            short_code,
            display_name,
            active: true,
        });
    }

    let (active_code, active_name) = layouts
        .iter()
        .find(|l| l.active)
        .map(|l| (l.short_code.clone(), l.display_name.clone()))
        .unwrap_or_else(|| {
            let lang_id = (active_val as usize & 0xFFFF) as u16;
            locale_info_from_lang_id(lang_id)
        });

    KeyboardState {
        active_code,
        active_name,
        active_hkl: active_val,
        layouts,
        ime_app: detect_vietnamese_ime(),
    }
}

pub fn switch_keyboard_layout(target_hkl: isize) -> bool {
    let hkl = HKL(target_hkl as *mut _);
    unsafe {
        let _ = ActivateKeyboardLayout(hkl, KLF_SETFORPROCESS);
        let saved = LAST_EXTERNAL_FG_HWND.load(Ordering::Relaxed);
        if saved != 0 {
            let hwnd = HWND(saved as *mut _);
            let _ = SetForegroundWindow(hwnd);
            return PostMessageW(
                Some(hwnd),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(INPUTLANGCHANGE_SYSCHARSET),
                LPARAM(target_hkl),
            )
            .is_ok();
        }
    }
    true
}

pub fn cycle_keyboard_layout() -> bool {
    let st = get_keyboard_state();
    if st.layouts.len() >= 2 {
        let cur_idx = st.layouts.iter().position(|l| l.active).unwrap_or(0);
        let next = &st.layouts[(cur_idx + 1) % st.layouts.len()];
        return switch_keyboard_layout(next.hkl);
    }
    // Fallback: synthesize Win+Space.
    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SPACE,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SPACE,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) > 0
    }
}
