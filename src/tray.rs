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

pub const VELA_ICON_RGBA_32: &[u8] = include_bytes!("../assets/vela-32.rgba");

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

    let icon = Icon::from_rgba(VELA_ICON_RGBA_32.to_vec(), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(concat!("Vela v", env!("CARGO_PKG_VERSION"), " — Windows 11 Dock, Notch & Telemetry"))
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
