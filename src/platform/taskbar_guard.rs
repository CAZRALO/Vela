use crate::config::{app_data_dir, atomic_write_json};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{s, w, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetClassNameW, IsWindowVisible, SetWindowPos, ShowWindow,
    HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, SW_SHOWNA,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const DETACHED_PROCESS: u32 = 0x00000008;

static TASKBAR_HIDDEN_ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCHDOG_SPAWNED: AtomicBool = AtomicBool::new(false);

pub fn has_hidden_marker() -> bool {
    if let Ok(text) = fs::read_to_string(state_path()) {
        if let Ok(state) = serde_json::from_str::<TaskbarState>(&text) {
            return state.hidden_by_vela;
        }
    }
    false
}

pub fn is_hidden_active() -> bool {
    TASKBAR_HIDDEN_ACTIVE.load(Ordering::Relaxed)
}

pub struct TaskbarRestoreGuard;

impl Drop for TaskbarRestoreGuard {
    fn drop(&mut self) {
        if is_hidden_active() || has_hidden_marker() || !is_native_taskbar_visible() {
            restore_native_taskbar();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskbarState {
    #[serde(alias = "hidden_by_inmood")]
    pub hidden_by_vela: bool,
    pub primary_was_visible: bool,
    pub parent_pid: u32,
}

fn state_path() -> PathBuf {
    app_data_dir().join("taskbar_state.json")
}

fn find_secondary_taskbars() -> Vec<HWND> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<HWND>);
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&buf[..len as usize]);
            if class_name == "Shell_SecondaryTrayWnd" {
                list.push(hwnd);
            }
        }
        BOOL(1)
    }

    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut hwnds as *mut Vec<HWND> as isize));
    }
    hwnds
}

pub fn hide_native_taskbar() -> bool {
    hide_native_taskbar_with_secondary(true)
}

pub fn hide_native_taskbar_with_secondary(hide_secondary: bool) -> bool {
    let primary = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) };
    let primary_hwnd = match primary {
        Ok(h) if !h.0.is_null() => Some(h),
        _ => None,
    };

    let prev_primary_vis = fs::read_to_string(state_path())
        .ok()
        .and_then(|t| serde_json::from_str::<TaskbarState>(&t).ok())
        .map(|s| s.primary_was_visible);

    let primary_was_visible = prev_primary_vis.unwrap_or_else(|| {
        primary_hwnd
            .map(|h| unsafe { IsWindowVisible(h).as_bool() })
            .unwrap_or(true)
    });

    let state = TaskbarState {
        hidden_by_vela: true,
        primary_was_visible,
        parent_pid: std::process::id(),
    };
    let _ = atomic_write_json(&state_path(), &state);
    TASKBAR_HIDDEN_ACTIVE.store(true, Ordering::Relaxed);

    let mut changed = false;
    if let Some(h) = primary_hwnd {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        changed = true;
    }
    for sec in find_secondary_taskbars() {
        unsafe {
            let _ = ShowWindow(sec, if hide_secondary { SW_HIDE } else { SW_SHOW });
        }
        changed = true;
    }

    // Spawn crash-recovery watchdog once per process so the taskbar always returns on force-kill.
    if !WATCHDOG_SPAWNED.swap(true, Ordering::Relaxed) {
        spawn_watchdog();
    }
    changed
}

#[repr(C)]
struct AccentPolicy {
    accent_state: i32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: i32,
    pv_data: *mut std::ffi::c_void,
    cb_data: usize,
}

const WCA_ACCENT_POLICY: i32 = 19;

/// TranslucentTB-style transparency directly on Windows native taskbars (Shell_TrayWnd & secondary).
pub fn apply_native_taskbar_style(style: &str) {
    type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;
    let (accent_state, gradient_color) = match style {
        "clear" => (2, 0x0000_0000u32),       // ACCENT_ENABLE_TRANSPARENTGRADIENT
        "blur" => (3, 0x0000_0000u32),        // ACCENT_ENABLE_BLURBEHIND
        "acrylic" => (4, 0x4514_1422u32),     // ACCENT_ENABLE_ACRYLICBLURBEHIND (ABGR)
        _ => (0, 0u32),                       // ACCENT_DISABLED
    };
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return;
        };
        let Some(proc_addr) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
            return;
        };
        let set_wca: SetWcaFn = std::mem::transmute(proc_addr);

        let mut targets = find_secondary_taskbars();
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            if !h.0.is_null() {
                targets.push(h);
            }
        }
        for hwnd in targets {
            let mut policy = AccentPolicy {
                accent_state,
                accent_flags: 0,
                gradient_color,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttribData {
                attrib: WCA_ACCENT_POLICY,
                pv_data: &mut policy as *mut AccentPolicy as *mut _,
                cb_data: std::mem::size_of::<AccentPolicy>(),
            };
            let _ = set_wca(hwnd, &mut data);
        }
    }
}

fn force_show_taskbar_hwnd(h: HWND) {
    if h.0.is_null() {
        return;
    }
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNA);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let _ = RedrawWindow(
            Some(h),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
    }
}

pub fn restore_native_taskbar() {
    apply_native_taskbar_style("default");
    if let Ok(h) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) } {
        if !h.0.is_null() {
            force_show_taskbar_hwnd(h);
        }
    }
    for sec in find_secondary_taskbars() {
        force_show_taskbar_hwnd(sec);
    }
    if !is_native_taskbar_visible() {
        std::thread::sleep(std::time::Duration::from_millis(80));
        if let Ok(h) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) } {
            if !h.0.is_null() {
                force_show_taskbar_hwnd(h);
            }
        }
        for sec in find_secondary_taskbars() {
            force_show_taskbar_hwnd(sec);
        }
    }
    TASKBAR_HIDDEN_ACTIVE.store(false, Ordering::Relaxed);
    let _ = fs::remove_file(state_path());
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) if !h.is_invalid() => {
                let mut code = 0u32;
                let ok = windows::Win32::System::Threading::GetExitCodeProcess(h, &mut code).is_ok();
                let _ = CloseHandle(h);
                ok && code == 259 // STILL_ACTIVE
            }
            _ => false,
        }
    }
}

pub fn is_native_taskbar_visible() -> bool {
    if let Ok(h) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) } {
        if !h.0.is_null() {
            return unsafe { IsWindowVisible(h).as_bool() };
        }
    }
    true
}

pub fn spawn_watchdog() {
    if let Ok(exe) = std::env::current_exe() {
        let pid = std::process::id().to_string();
        let _ = Command::new(exe)
            .args(["--watchdog", &pid])
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn();
    }
}

pub fn run_watchdog(parent_pid: u32) {
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) {
            if !handle.is_invalid() {
                let _ = WaitForSingleObject(handle, INFINITE);
                let _ = CloseHandle(handle);
            }
        }
    }
    // Restore if state still marks taskbar hidden (matching parent or dead PID) or taskbar is stuck hidden.
    let should_restore = match fs::read_to_string(state_path())
        .ok()
        .and_then(|t| serde_json::from_str::<TaskbarState>(&t).ok())
    {
        Some(state) if state.hidden_by_vela => {
            state.parent_pid == parent_pid || !is_pid_alive(state.parent_pid)
        }
        _ => !is_native_taskbar_visible(),
    };
    if should_restore {
        restore_native_taskbar();
    }
}
