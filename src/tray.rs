use crate::windows_ui::AppEvent;
use tao::event_loop::EventLoopProxy;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub const ID_QUICK_SETTINGS: &str = "open_quick_settings";
pub const ID_CALENDAR: &str = "open_calendar";
pub const ID_CLIPBOARD: &str = "open_clipboard";
pub const ID_PERIPHERALS: &str = "open_peripherals";
pub const ID_AI_LIMITS: &str = "open_ai_limits";
pub const ID_THEME_STORE: &str = "open_theme_store";
pub const ID_TOGGLE_NOTCH: &str = "toggle_notch";
pub const ID_TOGGLE_DOCK: &str = "toggle_dock";
pub const ID_TOGGLE_TASKBAR: &str = "toggle_taskbar";
pub const ID_RESTORE_TASKBAR: &str = "restore_taskbar";
pub const ID_SETTINGS: &str = "open_settings";
pub const ID_QUIT: &str = "quit";

fn generate_tray_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / s;
            let fy = (y as f32 + 0.5) / s;
            // Rounded square badge
            let dx = (fx - 0.5).abs() - 0.30;
            let dy = (fy - 0.5).abs() - 0.30;
            let dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0);
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 0.16 {
                // Smooth violet -> rose gradient
                let r = (124.0 + fx * 96.0 + fy * 20.0).clamp(0.0, 255.0) as u8;
                let g = (92.0 + (1.0 - fy) * 58.0).clamp(0.0, 255.0) as u8;
                let b = (240.0 - fx * 30.0).clamp(0.0, 255.0) as u8;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;

                // Crisp minimalist inner dot / pill arc representing Vela
                let inner_d = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
                if inner_d < 0.21 && inner_d > 0.12 && fy > 0.44 {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                }
                if ((fx - 0.38).powi(2) + (fy - 0.38).powi(2)).sqrt() < 0.065
                    || ((fx - 0.62).powi(2) + (fy - 0.38).powi(2)).sqrt() < 0.065
                {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                }
            } else {
                rgba[idx + 3] = 0;
            }
        }
    }
    rgba
}

pub fn create_tray(proxy: EventLoopProxy<AppEvent>) -> Option<TrayIcon> {
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id(
        ID_QUICK_SETTINGS,
        "Mở Cài đặt nhanh (Quick Settings)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_CALENDAR,
        "Mở Lịch & Ghi chú (Calendar)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_CLIPBOARD,
        "Lịch sử Clipboard (Alt+Shift+V)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_PERIPHERALS,
        "Thiết bị ngoại vi & Pin (Alt+Shift+P)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_AI_LIMITS,
        "Hạn mức AI (Alt+Shift+Q)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_THEME_STORE,
        "Kho giao diện (Theme Store)",
        true,
        None,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id(
        ID_TOGGLE_NOTCH,
        "Hiện / Ẩn Top Notch",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_TOGGLE_DOCK,
        "Hiện / Ẩn Dock",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_TOGGLE_TASKBAR,
        "Ẩn / Hiện Taskbar gốc Windows",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(
        ID_RESTORE_TASKBAR,
        "Khôi phục Taskbar Windows (Safe Restore)",
        true,
        None,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id(
        ID_SETTINGS,
        "Cài đặt (Settings)",
        true,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id(ID_QUIT, "Thoát Vela", true, None));

    let rgba = generate_tray_rgba(32);
    let icon = Icon::from_rgba(rgba, 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Vela — Windows 11 Dock, Notch & Telemetry")
        .with_icon(icon)
        .build()
        .ok()?;

    std::thread::spawn(move || {
        while let Ok(ev) = MenuEvent::receiver().recv() {
            let _ = proxy.send_event(AppEvent::TrayMenu(ev.id.0));
        }
    });

    Some(tray)
}
