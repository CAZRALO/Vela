use crate::ipc::{BatteryState, SystemState, UsbDrive, WallpaperAccent};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_EJECT_MEDIA,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Shutdown::{ExitWindowsEx, LockWorkStation, EWX_REBOOT, EWX_SHUTDOWN, SHTDN_REASON_MAJOR_OTHER};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, VIRTUAL_KEY, VK_CONTROL, VK_D, VK_K,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, GetMessageW, SendMessageTimeoutW, SetWindowsHookExW,
    UnhookWindowsHookEx, HWND_BROADCAST, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SMTO_ABORTIFHUNG,
    WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SETTINGCHANGE, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use winreg::enums::*;
use winreg::RegKey;

const DRIVE_REMOVABLE: u32 = 2;
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn get_battery_state() -> BatteryState {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_ok() {
            if sps.BatteryFlag == 128 || sps.BatteryLifePercent == 255 {
                return BatteryState {
                    present: false,
                    pct: 100,
                    charging: true,
                    time_remaining_secs: None,
                };
            }
            let charging = sps.ACLineStatus == 1 || (sps.BatteryFlag & 8) != 0;
            let time_remaining_secs = if sps.BatteryLifeTime != u32::MAX && !charging {
                Some(sps.BatteryLifeTime)
            } else {
                None
            };
            BatteryState {
                present: true,
                pct: (sps.BatteryLifePercent as u32).min(100),
                charging,
                time_remaining_secs,
            }
        } else {
            BatteryState {
                present: false,
                pct: 100,
                charging: true,
                time_remaining_secs: None,
            }
        }
    }
}

pub fn is_dark_mode() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") {
        let val: u32 = key.get_value("AppsUseLightTheme").unwrap_or(0);
        return val == 0;
    }
    true
}

pub fn toggle_dark_mode() -> bool {
    let next_dark = !is_dark_mode();
    let val: u32 = if next_dark { 0 } else { 1 };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((key, _)) =
        hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
    {
        let _ = key.set_value("AppsUseLightTheme", &val);
        let _ = key.set_value("SystemUsesLightTheme", &val);
        unsafe {
            let mut result: usize = 0;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                500,
                Some(&mut result),
            );
        }
    }
    next_dark
}

fn power_mode_cache() -> &'static Mutex<(Instant, String)> {
    static CACHE: OnceLock<Mutex<(Instant, String)>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(60), "balanced".to_string())))
}

pub fn get_power_mode() -> String {
    if let Ok(g) = power_mode_cache().lock() {
        if g.0.elapsed() < Duration::from_secs(30) {
            return g.1.clone();
        }
    }
    let mut mode = "balanced".to_string();
    if let Ok(output) = Command::new("powercfg")
        .args(["/getactivescheme"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let txt = String::from_utf8_lossy(&output.stdout).to_lowercase();
        if txt.contains("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c") || txt.contains("high") {
            mode = "performance".to_string();
        } else if txt.contains("a1841308-3541-4fab-bc81-f71556f20b4a") || txt.contains("saver") {
            mode = "saver".to_string();
        }
    }
    if let Ok(mut g) = power_mode_cache().lock() {
        g.0 = Instant::now();
        g.1 = mode.clone();
    }
    mode
}

pub fn cycle_power_mode() -> String {
    let cur = get_power_mode();
    let (next_name, guid) = match cur.as_str() {
        "saver" => ("balanced", "381b4222-f694-41f0-9685-ff5bb260df2e"),
        "balanced" => ("performance", "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"),
        _ => ("saver", "a1841308-3541-4fab-bc81-f71556f20b4a"),
    };
    let _ = Command::new("powercfg")
        .args(["/setactive", guid])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    if let Ok(mut g) = power_mode_cache().lock() {
        g.0 = Instant::now();
        g.1 = next_name.to_string();
    }
    next_name.to_string()
}

pub fn get_quiet_mode() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) =
        hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings")
    {
        let v: u32 = key.get_value("NOC_GLOBAL_SETTING_TOASTS_ENABLED").unwrap_or(1);
        return v == 0;
    }
    false
}

pub fn toggle_quiet_mode() -> bool {
    let next_quiet = !get_quiet_mode();
    let enabled: u32 = if next_quiet { 0 } else { 1 };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((key, _)) =
        hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings")
    {
        let _ = key.set_value("NOC_GLOBAL_SETTING_TOASTS_ENABLED", &enabled);
    }
    next_quiet
}

pub fn get_night_light_hint() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(
        r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate",
    ) {
        if let Ok(bytes) = key.get_raw_value("Data") {
            let d = bytes.bytes;
            if d.len() > 24 {
                return d[18] == 0x15;
            }
        }
    }
    false
}

pub fn open_night_light_settings() {
    let _ = open::that("ms-settings:nightlight");
}

pub fn open_screenshot() {
    let _ = open::that("ms-screenclip:");
}

pub fn open_cast() {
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
                        wVk: VK_K,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_K,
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
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn pick_color_at_cursor() -> Option<(String, String)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let hdc = GetDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let color = GetPixel(hdc, pt.x, pt.y);
        ReleaseDC(None, hdc);
        let raw = color.0;
        let r = (raw & 0xFF) as u8;
        let g = ((raw >> 8) & 0xFF) as u8;
        let b = ((raw >> 16) & 0xFF) as u8;
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        let rgb = format!("rgb({r}, {g}, {b})");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(hex.clone());
        }
        Some((hex, rgb))
    }
}

pub fn list_usb_drives() -> Vec<UsbDrive> {
    let mut drives = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i as u8) as char;
        let root = format!("{ch}:\\");
        let root_w: Vec<u16> = OsStr::new(&root)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dtype = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };
        if dtype == DRIVE_REMOVABLE {
            let mut label_buf = [0u16; 128];
            let ok = unsafe {
                GetVolumeInformationW(
                    PCWSTR(root_w.as_ptr()),
                    Some(&mut label_buf),
                    None,
                    None,
                    None,
                    None,
                )
                .is_ok()
            };
            let label = if ok {
                let len = label_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(label_buf.len());
                let s = String::from_utf16_lossy(&label_buf[..len]).trim().to_string();
                if s.is_empty() {
                    "USB Drive".to_string()
                } else {
                    s
                }
            } else {
                "USB Drive".to_string()
            };
            drives.push(UsbDrive {
                letter: format!("{ch}:"),
                label,
            });
        }
    }
    drives
}

pub fn eject_usb_drive(letter: &str) -> bool {
    let clean = letter.trim().trim_end_matches('\\').trim_end_matches(':');
    if clean.len() != 1 {
        return false;
    }
    let dev_path = format!(r"\\.\{clean}:");
    let wide: Vec<u16> = OsStr::new(&dev_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let Ok(handle) = CreateFileW(
            PCWSTR(wide.as_ptr()),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        ) else {
            return false;
        };
        let mut bytes_returned = 0u32;
        let _ = DeviceIoControl(
            handle,
            FSCTL_LOCK_VOLUME,
            None,
            0,
            None,
            0,
            Some(&mut bytes_returned),
            None,
        );
        let _ = DeviceIoControl(
            handle,
            FSCTL_DISMOUNT_VOLUME,
            None,
            0,
            None,
            0,
            Some(&mut bytes_returned),
            None,
        );
        let ok = DeviceIoControl(
            handle,
            IOCTL_STORAGE_EJECT_MEDIA,
            None,
            0,
            None,
            0,
            Some(&mut bytes_returned),
            None,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

pub fn lock_screen() {
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn power_action(action: &str) {
    match action {
        "sleep" => {
            let _ = Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        "restart" => unsafe {
            let _ = ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_MAJOR_OTHER);
        },
        "shutdown" => unsafe {
            let _ = ExitWindowsEx(EWX_SHUTDOWN, SHTDN_REASON_MAJOR_OTHER);
        },
        _ => {}
    }
}

pub fn show_desktop() {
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
                        wVk: VK_D,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_D,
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
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn start_global_hotkeys(on_hotkey: impl Fn(&'static str) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let mods = MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        // Register non-conflicting Alt+Shift+<Key> shortcuts for Vela panels.
        let bindings: &[(i32, u32, &'static str)] = &[
            (1, b'A' as u32, "quick_settings"),
            (2, b'C' as u32, "calendar"),
            (3, b'S' as u32, "start"),
            (4, b'H' as u32, "hardware"),
            (5, b'T' as u32, "tray_apps"),
            (6, b'V' as u32, "clipboard"),
            (7, b'P' as u32, "peripherals"),
            (8, b'Q' as u32, "ai_limits"),
        ];
        for (id, vk, _) in bindings {
            let _ = RegisterHotKey(None, *id, mods, *vk);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                let id = msg.wParam.0 as i32;
                if let Some((_, _, panel)) = bindings.iter().find(|(bid, _, _)| *bid == id) {
                    on_hotkey(*panel);
                }
            }
        }
    });
}

// ============================================================================
// Low-level Windows Key Hook (bare Win tap -> Vela Start, optional Win+V -> Vela Clipboard)
// ============================================================================

pub static INTERCEPT_WIN_KEY: AtomicBool = AtomicBool::new(true);
pub static INTERCEPT_WIN_V: AtomicBool = AtomicBool::new(false);
const OUR_KEY_TAG: usize = 0x5645_4C41; // "VELA"

pub fn sync_win_key_hook(win_key: bool, win_v: bool) {
    INTERCEPT_WIN_KEY.store(win_key, Ordering::Relaxed);
    INTERCEPT_WIN_V.store(win_v, Ordering::Relaxed);
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WinKeyVerdict {
    pub swallow: bool,
    pub send_mask: bool,
    pub trigger_panel: Option<&'static str>,
}

#[derive(Debug, Default)]
pub struct WinKeyMachine {
    pub win_down: bool,
    pub win_used: bool,
    pub win_kept: bool,
    pub eaten_v: bool,
}

impl WinKeyMachine {
    pub fn step(
        &mut self,
        vk: u16,
        down: bool,
        intercept_win: bool,
        intercept_win_v: bool,
        ctrl_down: bool,
        alt_down: bool,
        shift_down: bool,
    ) -> WinKeyVerdict {
        if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
            if down {
                if !self.win_down {
                    self.win_down = true;
                    self.win_used = false;
                    self.win_kept = false;
                }
                return WinKeyVerdict::default();
            }
            self.win_down = false;
            if !self.win_used && (intercept_win || self.win_kept) {
                let trigger = if !self.win_kept && intercept_win {
                    Some("start")
                } else {
                    None
                };
                self.win_kept = false;
                return WinKeyVerdict {
                    swallow: false,
                    send_mask: true,
                    trigger_panel: trigger,
                };
            }
            self.win_kept = false;
            return WinKeyVerdict::default();
        }

        if vk == b'V' as u16 && !down && self.eaten_v {
            self.eaten_v = false;
            return WinKeyVerdict {
                swallow: true,
                send_mask: false,
                trigger_panel: None,
            };
        }

        if self.win_down {
            if vk == b'V' as u16
                && down
                && intercept_win_v
                && !ctrl_down
                && !alt_down
                && !shift_down
            {
                self.win_kept = true;
                self.eaten_v = true;
                return WinKeyVerdict {
                    swallow: true,
                    send_mask: false,
                    trigger_panel: Some("clipboard"),
                };
            }
            // Any other key pressed while Win is held -> let Windows handle shortcut (Win+D, Win+E, Win+Shift+S...).
            if down {
                self.win_used = true;
            }
        }

        WinKeyVerdict::default()
    }
}

type HookCallback = Box<dyn Fn(&'static str) + Send + 'static>;
thread_local! {
    static WIN_HOOK_STATE: std::cell::RefCell<(WinKeyMachine, Option<HookCallback>)> =
        std::cell::RefCell::new((WinKeyMachine::default(), None));
}

fn send_mask_key() {
    const MASK_VK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: MASK_VK,
                    dwExtraInfo: OUR_KEY_TAG,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: MASK_VK,
                    dwFlags: KEYEVENTF_KEYUP,
                    dwExtraInfo: OUR_KEY_TAG,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn ll_keyboard_proc(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode < 0 {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }
    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    if kb.dwExtraInfo == OUR_KEY_TAG || (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }
    let msg = wparam.0 as u32;
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if !down && !up {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let vk = kb.vkCode as u16;
    let phys_win = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
    let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
    let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
    let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
    let intercept_win = INTERCEPT_WIN_KEY.load(Ordering::Relaxed);
    let intercept_win_v = INTERCEPT_WIN_V.load(Ordering::Relaxed);

    let mut verdict = WinKeyVerdict::default();
    WIN_HOOK_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        // Recover from stuck win_down after Win+L lock screen or elevated window.
        if vk != VK_LWIN.0 && vk != VK_RWIN.0 && !phys_win {
            st.0.win_down = false;
        }
        verdict = st.0.step(
            vk,
            down,
            intercept_win,
            intercept_win_v,
            ctrl_down,
            alt_down,
            shift_down,
        );
        if let Some(panel) = verdict.trigger_panel {
            if let Some(cb) = st.1.as_ref() {
                cb(panel);
            }
        }
    });

    if verdict.send_mask {
        send_mask_key();
    }
    if verdict.swallow {
        return LRESULT(1);
    }
    CallNextHookEx(None, ncode, wparam, lparam)
}

pub fn start_win_key_hook(on_panel: impl Fn(&'static str) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        WIN_HOOK_STATE.with(|cell| {
            cell.borrow_mut().1 = Some(Box::new(on_panel));
        });
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) else {
            return;
        };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
}

fn wallpaper_cache() -> &'static Mutex<(String, Option<SystemTime>, WallpaperAccent)> {
    static CACHE: OnceLock<Mutex<(String, Option<SystemTime>, WallpaperAccent)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new((
            String::new(),
            None,
            WallpaperAccent {
                tint_r: 28,
                tint_g: 24,
                tint_b: 48,
                accent_r: 167,
                accent_g: 139,
                accent_b: 250,
            },
        ))
    })
}

pub fn extract_wallpaper_accent() -> WallpaperAccent {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let wp_path = hkcu
        .open_subkey(r"Control Panel\Desktop")
        .ok()
        .and_then(|k| k.get_value::<String, _>("WallPaper").ok())
        .unwrap_or_default();
    let wp_mtime = std::fs::metadata(&wp_path).ok().and_then(|m| m.modified().ok());

    if let Ok(g) = wallpaper_cache().lock() {
        if g.0 == wp_path && g.1 == wp_mtime && !wp_path.is_empty() {
            return g.2.clone();
        }
    }

    // 1. Try sampling Windows DWM accent color as a crisp fallback.
    let (mut ar, mut ag, mut ab) = (167u8, 139u8, 250u8); // Smooth violet default
    unsafe {
        let mut color = 0u32;
        let mut opaque = windows::core::BOOL(0);
        if DwmGetColorizationColor(&mut color, &mut opaque).is_ok() {
            ar = ((color >> 16) & 0xFF) as u8;
            ag = ((color >> 8) & 0xFF) as u8;
            ab = (color & 0xFF) as u8;
        }
    }

    let (mut tr, mut tg, mut tb) = (
        ((ar as f32 * 0.22) + 14.0).min(52.0) as u8,
        ((ag as f32 * 0.20) + 14.0).min(48.0) as u8,
        ((ab as f32 * 0.26) + 22.0).min(64.0) as u8,
    );

    if wp_path.to_lowercase().ends_with(".png") && Path::new(&wp_path).exists() {
        if let Ok(file) = std::fs::File::open(&wp_path) {
            let decoder = png::Decoder::new(std::io::BufReader::new(file));
            if let Ok(mut reader) = decoder.read_info() {
                if let Some(size) = reader.output_buffer_size() {
                    if size <= 48 * 1024 * 1024 {
                        let mut buf = vec![0u8; size];
                        if let Ok(info) = reader.next_frame(&mut buf) {
                            let stride = info.color_type.samples();
                            if stride >= 3 {
                                let step = (info.buffer_size() / stride / 256).max(1) * stride;
                                let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
                                let mut i = 0usize;
                                while i + 2 < info.buffer_size() {
                                    sr += buf[i] as u64;
                                    sg += buf[i + 1] as u64;
                                    sb += buf[i + 2] as u64;
                                    n += 1;
                                    i += step;
                                }
                                if n > 0 {
                                    let mr = (sr / n) as f32;
                                    let mg = (sg / n) as f32;
                                    let mb = (sb / n) as f32;
                                    tr = (mr * 0.26 + 12.0).clamp(12.0, 56.0) as u8;
                                    tg = (mg * 0.26 + 12.0).clamp(12.0, 52.0) as u8;
                                    tb = (mb * 0.30 + 18.0).clamp(18.0, 68.0) as u8;
                                    // Lift average color into vibrant readable accent.
                                    ar = (mr * 0.55 + 110.0).clamp(90.0, 235.0) as u8;
                                    ag = (mg * 0.55 + 95.0).clamp(80.0, 230.0) as u8;
                                    ab = (mb * 0.55 + 125.0).clamp(120.0, 250.0) as u8;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let result = WallpaperAccent {
        tint_r: tr,
        tint_g: tg,
        tint_b: tb,
        accent_r: ar,
        accent_g: ag,
        accent_b: ab,
    };
    if let Ok(mut g) = wallpaper_cache().lock() {
        *g = (wp_path, wp_mtime, result.clone());
    }
    result
}

pub fn get_os_info() -> String {
    static OS_INFO: OnceLock<String> = OnceLock::new();
    OS_INFO
        .get_or_init(|| {
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            if let Ok(key) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") {
                let name: String = key
                    .get_value("ProductName")
                    .unwrap_or_else(|_| "Windows".to_string());
                let build: String = key.get_value("CurrentBuildNumber").unwrap_or_default();
                let display_name = if build.parse::<u32>().unwrap_or(0) >= 22000 {
                    name.replace("Windows 10", "Windows 11")
                } else {
                    name
                };
                return format!("{display_name} (Build {build})");
            }
            "Windows 11".to_string()
        })
        .clone()
}

pub fn set_start_with_windows(enable: bool) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok((key, _)) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") else {
        return false;
    };
    let _ = key.delete_value("inMood");
    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let cmd = format!("\"{}\"", exe.to_string_lossy());
        key.set_value("Vela", &cmd).is_ok()
    } else {
        let _ = key.delete_value("Vela");
        true
    }
}

pub fn get_system_state() -> SystemState {
    SystemState {
        battery: get_battery_state(),
        power_mode: get_power_mode(),
        dark_mode: is_dark_mode(),
        night_light: get_night_light_hint(),
        quiet_mode: get_quiet_mode(),
        usb_drives: list_usb_drives(),
        accent: extract_wallpaper_accent(),
        os_info: get_os_info(),
    }
}
