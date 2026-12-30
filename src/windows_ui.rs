use crate::config::{local_data_dir, AppConfig};
use crate::ipc::{serialize_js_dispatch, BackendEvent, FrontendCommand};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::{EventLoop, EventLoopProxy, EventLoopWindowTarget};
use tao::monitor::MonitorHandle;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon as WindowIcon, Window, WindowBuilder};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongW, GetWindowRect, SetWindowLongW, SetWindowPos,
    ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use wry::{WebContext, WebView, WebViewBuilder};

const NOTCH_HTML: &str = include_str!("../ui/notch/index.html");
const DOCK_HTML: &str = include_str!("../ui/dock/index.html");
const FLYOUT_HTML: &str = include_str!("../ui/flyout/index.html");
const PREVIEW_HTML: &str = include_str!("../ui/preview/index.html");

const SHARED_TOKENS_CSS: &str = include_str!("../ui/shared/tokens.css");
const SHARED_ICONS_JS: &str = include_str!("../ui/shared/icons.js");
const SHARED_I18N_JS: &str = include_str!("../ui/shared/i18n.js");
const SHARED_BRIDGE_JS: &str = include_str!("../ui/shared/bridge.js");

pub const NOTCH_HIDDEN_W: f64 = 160.0;
pub const NOTCH_HIDDEN_H: f64 = 10.0;
pub const NOTCH_PEEK_W: f64 = 408.0;
pub const NOTCH_PEEK_H: f64 = 34.0;
pub const NOTCH_ALERT_W: f64 = 456.0;
pub const NOTCH_ALERT_H: f64 = 86.0;
pub const NOTCH_EXPANDED_W: f64 = 486.0;
pub const NOTCH_EXPANDED_H: f64 = 204.0;

pub fn notch_dimensions(state: &str) -> (f64, f64) {
    match state {
        "peek" => (NOTCH_PEEK_W, NOTCH_PEEK_H),
        "alert" => (NOTCH_ALERT_W, NOTCH_ALERT_H),
        "expanded" => (NOTCH_EXPANDED_W, NOTCH_EXPANDED_H),
        _ => (NOTCH_HIDDEN_W, NOTCH_HIDDEN_H),
    }
}

pub const DOCK_CANVAS_H: f64 = 128.0;
pub const DOCK_DEFAULT_W: f64 = 900.0;
const MAX_MULTI_MONITORS: usize = 4;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Ipc {
        dock_idx: Option<usize>,
        cmd: FrontendCommand,
    },
    Backend(BackendEvent),
    TrayMenu(String),
    GlobalHotkey(&'static str),
    FullscreenMonitorChanged(Option<PhysRect>),
    FlyoutFocusLost,
    DockPassThroughChanged {
        dock_idx: usize,
        pass_through: bool,
    },
    ActiveMonitorChanged(usize),
    DockAutoHideReveal {
        dock_idx: usize,
        revealed: bool,
    },
    PreviewRefreshTick,
    PreviewHideCheck,
    PreviewAutoHide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PhysRect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn overlaps(&self, other: &PhysRect) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone)]
pub struct MonitorGeom {
    pub logical: LogicalRect,
    pub physical: PhysRect,
    pub is_primary: bool,
}

pub fn monitor_index_for_point(monitors: &[PhysRect], x: i32, y: i32) -> Option<usize> {
    monitors.iter().position(|r| r.contains(x, y))
}

fn handle_to_geom(m: &MonitorHandle, primary_pos: (i32, i32)) -> MonitorGeom {
    let scale = m.scale_factor().max(0.5);
    let pp = m.position();
    let ps = m.size();
    let lp = pp.to_logical::<f64>(scale);
    let ls = ps.to_logical::<f64>(scale);
    let is_primary = (pp.x, pp.y) == primary_pos;
    MonitorGeom {
        logical: LogicalRect {
            x: lp.x,
            y: lp.y,
            w: ls.width,
            h: ls.height,
        },
        physical: PhysRect {
            left: pp.x,
            top: pp.y,
            right: pp.x + ps.width as i32,
            bottom: pp.y + ps.height as i32,
        },
        is_primary,
    }
}

fn collect_monitors(
    primary: Option<MonitorHandle>,
    available: impl Iterator<Item = MonitorHandle>,
) -> Vec<MonitorGeom> {
    let primary_pos = primary
        .as_ref()
        .map(|m| (m.position().x, m.position().y))
        .unwrap_or((0, 0));
    let mut list: Vec<MonitorGeom> = available
        .map(|m| handle_to_geom(&m, primary_pos))
        .take(MAX_MULTI_MONITORS)
        .collect();
    if list.is_empty() {
        list.push(MonitorGeom {
            logical: LogicalRect {
                x: 0.0,
                y: 0.0,
                w: 1707.0,
                h: 1067.0,
            },
            physical: PhysRect {
                left: 0,
                top: 0,
                right: 1707,
                bottom: 1067,
            },
            is_primary: true,
        });
    }
    // Primary monitor always at index 0.
    list.sort_by(|a, b| b.is_primary.cmp(&a.is_primary));
    list
}

/// Interactive hit strip in physical screen coordinates for the visible dock bar.
pub fn compute_dock_hit_rect(
    win: PhysRect,
    bar_height: u32,
    content_width_logical: Option<f64>,
    dock_position: &str,
    scale: f64,
) -> PhysRect {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let bar_h = bar_height.clamp(36, 68) as f64;
    let win_h = (win.bottom - win.top).max(0);
    let strip_h = (((bar_h + 6.0) * s).round() as i32).clamp(0, win_h);
    let (top, bottom) = if dock_position == "top" {
        (win.top, win.top + strip_h)
    } else {
        (win.bottom - strip_h, win.bottom)
    };

    let win_w = (win.right - win.left).max(0);
    let (left, right) = match content_width_logical {
        Some(cw) if cw.is_finite() && cw > 0.0 => {
            let target_w = (((cw + 8.0) * s).round() as i32).clamp(0, win_w);
            let inset_x = ((win_w - target_w) / 2).max(0);
            (win.left + inset_x, win.right - inset_x)
        }
        _ => (win.left, win.right),
    };

    PhysRect {
        left,
        top,
        right,
        bottom,
    }
}

/// Computes live window preview popover bounds anchored above/below a Dock icon,
/// properly clamped to the monitor's logical rect (including negative secondary offsets).
pub fn compute_preview_rect(
    mon: LogicalRect,
    dock_x: f64,
    dock_w: f64,
    dock_position: &str,
    bar_height: u32,
    anchor_x_ratio: f64,
    card_count: usize,
) -> LogicalRect {
    let cols = card_count.clamp(1, 4) as f64;
    let max_w = (mon.w - 24.0).max(260.0);
    let w = (cols * 252.0 + 28.0).min(max_w);
    let h = if card_count > 4 { 378.0 } else { 206.0 };
    let ratio = if anchor_x_ratio.is_finite() {
        anchor_x_ratio.clamp(0.05, 0.95)
    } else {
        0.5
    };
    let anchor_x = dock_x + dock_w * ratio;
    let margin = 12.0;
    let max_x = (mon.x + mon.w - w - margin).max(mon.x + margin);
    let x = (anchor_x - w / 2.0).clamp(mon.x + margin, max_x);

    let bar_h = bar_height.clamp(36, 68) as f64;
    let raw_y = if dock_position == "top" {
        mon.y + bar_h + 16.0
    } else {
        mon.y + mon.h - bar_h - 16.0 - h
    };
    let max_y = (mon.y + mon.h - h - margin).max(mon.y + margin);
    let y = raw_y.clamp(mon.y + margin, max_y);

    LogicalRect { x, y, w, h }
}

#[derive(Debug, Clone)]
pub struct PreviewWatchState {
    pub hwnd_raw: isize,
    pub visible: bool,
    pub dock_idx: usize,
    pub shown_at: Instant,
    pub fg_hwnd_raw: isize,
}

/// Returns true if cursor is inside the preview window or the vertical bridge corridor
/// directly below/above it (±24px side margin). Moving sideways to other dock islands closes preview.
pub fn cursor_in_preview_corridor(
    pt_x: i32,
    pt_y: i32,
    preview: PhysRect,
    dock_hit: PhysRect,
) -> bool {
    if preview.contains(pt_x, pt_y) {
        return true;
    }
    let min_y = preview.top.min(dock_hit.top);
    let max_y = preview.bottom.max(dock_hit.bottom);
    pt_x >= preview.left - 24 && pt_x < preview.right + 24 && pt_y >= min_y && pt_y < max_y
}

#[derive(Debug, Clone)]
pub struct DockHitEntry {
    pub hwnd_raw: isize,
    pub bar_height: u32,
    pub content_width: Option<f64>,
    pub dock_position: String,
    pub visible: bool,
    pub force_capture: bool,
    pub last_pass_through: bool,
    pub auto_hide: bool,
    pub last_revealed: bool,
}

pub fn apply_dock_click_through(hwnd: HWND, pass_through: bool) {
    unsafe {
        let cur = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let mut next = cur | WS_EX_TOOLWINDOW.0;
        if pass_through {
            next |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        } else {
            next &= !(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0);
        }
        if next != cur {
            SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub fn spawn_dock_hit_watcher(
    entries: Arc<Mutex<Vec<DockHitEntry>>>,
    monitors_phys: Arc<Mutex<Vec<PhysRect>>>,
    mode_ref: Arc<Mutex<String>>,
    preview_watch: Arc<Mutex<PreviewWatchState>>,
    proxy: EventLoopProxy<AppEvent>,
) {
    std::thread::spawn(move || {
        let mut last_active_mon: Option<usize> = None;
        let mut preview_left_since: Option<Instant> = None;
        let mut was_mouse_down = false;
        loop {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt).is_err() } {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }

            let mouse_down = unsafe {
                (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
            };
            let fresh_click = mouse_down && !was_mouse_down;
            was_mouse_down = mouse_down;

            let mode = mode_ref.lock().map(|m| m.clone()).unwrap_or_default();
            if mode == "active" {
                let mons = monitors_phys.lock().map(|v| v.clone()).unwrap_or_default();
                if let Some(idx) = monitor_index_for_point(&mons, pt.x, pt.y) {
                    if last_active_mon != Some(idx) {
                        last_active_mon = Some(idx);
                        let _ = proxy.send_event(AppEvent::ActiveMonitorChanged(idx));
                    }
                }
            }

            let snapshot = entries.lock().ok().map(|v| v.clone()).unwrap_or_default();
            let mut any_near = false;
            let mut updates: Vec<(usize, bool)> = Vec::new();
            let mut dock_hits: Vec<Option<PhysRect>> = vec![None; snapshot.len()];

            for (idx, cfg) in snapshot.iter().enumerate() {
                if !cfg.visible {
                    continue;
                }
                let hwnd = HWND(cfg.hwnd_raw as *mut _);
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr).is_err() } {
                    continue;
                }
                let dpi = unsafe { GetDpiForWindow(hwnd) };
                let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
                let win = PhysRect {
                    left: wr.left,
                    top: wr.top,
                    right: wr.right,
                    bottom: wr.bottom,
                };
                let hit = compute_dock_hit_rect(
                    win,
                    cfg.bar_height,
                    cfg.content_width,
                    &cfg.dock_position,
                    scale,
                );
                dock_hits[idx] = Some(hit);

                // Auto-hide reveal strip at bottom/top edge (8px trigger).
                let mut is_revealed = true;
                if cfg.auto_hide {
                    let edge_h = (8.0 * scale).round() as i32;
                    let on_edge = if cfg.dock_position == "top" {
                        pt.x >= win.left && pt.x < win.right && pt.y >= win.top && pt.y < win.top + edge_h
                    } else {
                        pt.x >= win.left && pt.x < win.right && pt.y >= win.bottom - edge_h && pt.y < win.bottom
                    };
                    let in_open_bar = cfg.last_revealed && hit.contains(pt.x, pt.y);
                    is_revealed = cfg.force_capture || on_edge || in_open_bar;
                    if is_revealed != cfg.last_revealed {
                        let _ = proxy.send_event(AppEvent::DockAutoHideReveal {
                            dock_idx: idx,
                            revealed: is_revealed,
                        });
                    }
                }

                let want_pass_through = if cfg.auto_hide && !is_revealed {
                    true
                } else {
                    !cfg.force_capture && !hit.contains(pt.x, pt.y)
                };
                if want_pass_through != cfg.last_pass_through || is_revealed != cfg.last_revealed {
                    updates.push((idx, want_pass_through));
                    if want_pass_through != cfg.last_pass_through {
                        let _ = proxy.send_event(AppEvent::DockPassThroughChanged {
                            dock_idx: idx,
                            pass_through: want_pass_through,
                        });
                    }
                }
                if !want_pass_through || (pt.y >= win.top - 160 && pt.y <= win.bottom + 160) {
                    any_near = true;
                }
            }

            if !updates.is_empty() {
                if let Ok(mut g) = entries.lock() {
                    for (idx, pt_val) in updates {
                        if let Some(item) = g.get_mut(idx) {
                            item.last_pass_through = pt_val;
                            if item.auto_hide {
                                let hwnd = HWND(item.hwnd_raw as *mut _);
                                let mut wr = RECT::default();
                                if unsafe { GetWindowRect(hwnd, &mut wr).is_ok() } {
                                    let dpi = unsafe { GetDpiForWindow(hwnd) };
                                    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
                                    let edge_h = (8.0 * scale).round() as i32;
                                    let on_edge = if item.dock_position == "top" {
                                        pt.x >= wr.left && pt.x < wr.right && pt.y >= wr.top && pt.y < wr.top + edge_h
                                    } else {
                                        pt.x >= wr.left && pt.x < wr.right && pt.y >= wr.bottom - edge_h && pt.y < wr.bottom
                                    };
                                    item.last_revealed = !pt_val || on_edge || item.force_capture;
                                }
                            } else {
                                item.last_revealed = true;
                            }
                        }
                    }
                }
            }

            // OS-level preview auto-hide guard so WS_EX_NOACTIVATE previews can never get stuck open.
            let pw = preview_watch.lock().ok().map(|p| p.clone());
            if let Some(pw) = pw {
                if pw.visible {
                    any_near = true;
                    let phwnd = HWND(pw.hwnd_raw as *mut _);
                    let mut pr = RECT::default();
                    if unsafe { GetWindowRect(phwnd, &mut pr).is_ok() } {
                        let preview_rect = PhysRect {
                            left: pr.left,
                            top: pr.top,
                            right: pr.right,
                            bottom: pr.bottom,
                        };
                        let dock_hit = dock_hits
                            .get(pw.dock_idx)
                            .and_then(|o| *o)
                            .unwrap_or(preview_rect);
                        let elapsed = pw.shown_at.elapsed();
                        let cur_fg = unsafe { GetForegroundWindow().0 as isize };
                        let fg_changed =
                            cur_fg != 0 && cur_fg != pw.fg_hwnd_raw && elapsed >= Duration::from_millis(150);
                        if fg_changed
                            || (fresh_click
                                && elapsed >= Duration::from_millis(100)
                                && !preview_rect.contains(pt.x, pt.y))
                        {
                            preview_left_since = None;
                            let _ = proxy.send_event(AppEvent::PreviewAutoHide);
                        } else if cursor_in_preview_corridor(pt.x, pt.y, preview_rect, dock_hit) {
                            preview_left_since = None;
                        } else {
                            let since = *preview_left_since.get_or_insert_with(Instant::now);
                            if elapsed >= Duration::from_millis(150)
                                && since.elapsed() >= Duration::from_millis(180)
                            {
                                preview_left_since = None;
                                let _ = proxy.send_event(AppEvent::PreviewAutoHide);
                            }
                        }
                    }
                } else {
                    preview_left_since = None;
                }
            }

            std::thread::sleep(Duration::from_millis(if any_near { 16 } else { 40 }));
        }
    });
}

pub fn trim_working_set() {
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn panel_dimensions(panel: &str) -> (f64, f64) {
    match panel {
        "quick_settings" => (420.0, 576.0),
        "calendar" => (432.0, 628.0),
        "clipboard" => (432.0, 580.0),
        "hardware" => (424.0, 504.0),
        "settings" => (860.0, 600.0),
        "wallpaper" => (440.0, 460.0),
        "start" => (620.0, 620.0),
        "tray_apps" => (376.0, 420.0),
        "keyboard" => (324.0, 320.0),
        "peripherals" => (396.0, 520.0),
        "ai_limits" => (416.0, 540.0),
        "weather" => (396.0, 520.0),
        "github" => (410.0, 540.0),
        "screen_time" => (416.0, 540.0),
        _ => (420.0, 576.0),
    }
}

/// Computes flyout position in logical pixels clamped inside monitor bounds.
pub fn compute_flyout_rect(
    mon_x: f64,
    mon_y: f64,
    mon_w: f64,
    mon_h: f64,
    dock_w: f64,
    panel: &str,
    anchor: Option<&str>,
) -> LogicalRect {
    let (w, h) = panel_dimensions(panel);
    let margin = 12.0;
    let dock_bottom_clearance = 56.0;
    let dock_left = mon_x + (mon_w - dock_w) / 2.0;
    let dock_right = dock_left + dock_w;

    if panel == "settings" {
        let margin = 16.0;
        let max_x = (mon_x + mon_w - w - margin).max(mon_x + margin);
        let max_y = (mon_y + mon_h - h - margin).max(mon_y + margin);
        let x = (mon_x + (mon_w - w) / 2.0).clamp(mon_x + margin, max_x);
        let y = (mon_y + (mon_h - h) / 2.0).clamp(mon_y + margin, max_y);
        return LogicalRect { x, y, w, h };
    }

    let raw_x = match anchor {
        Some("left") => dock_left,
        Some("right") => dock_right - w,
        Some("center") => mon_x + (mon_w - w) / 2.0,
        _ => dock_right - w,
    };
    let max_x = (mon_x + mon_w - w - margin).max(mon_x + margin);
    let x = raw_x.clamp(mon_x + margin, max_x);

    let raw_y = mon_y + mon_h - dock_bottom_clearance - h;
    let max_y = (mon_y + mon_h - h - margin).max(mon_y + margin);
    let y = raw_y.clamp(mon_y + margin, max_y);

    LogicalRect { x, y, w, h }
}

fn assemble_html(template: &str) -> String {
    template
        .replace("/*__TOKENS_CSS__*/", SHARED_TOKENS_CSS)
        .replace("/*__ICONS_JS__*/", SHARED_ICONS_JS)
        .replace("/*__I18N_JS__*/", SHARED_I18N_JS)
        .replace("/*__BRIDGE_JS__*/", SHARED_BRIDGE_JS)
}

fn apply_toolwindow_topmost(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (style | WS_EX_TOOLWINDOW.0) as i32);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn apply_noactivate_topmost(window: &Window, show: bool) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            hwnd,
            GWL_EXSTYLE,
            (style | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as i32,
        );
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if show {
            flags |= SWP_SHOWWINDOW;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
}

pub struct DockSlot {
    pub monitor_geom: MonitorGeom,
    pub window: Window,
    pub webview: WebView,
    pub width: f64,
    pub pass_through: bool,
}

fn vela_window_icon() -> Option<WindowIcon> {
    WindowIcon::from_rgba(crate::tray::VELA_ICON_RGBA_32.to_vec(), 32, 32).ok()
}

fn build_dock_slot<T: 'static>(
    target: &EventLoopWindowTarget<T>,
    web_context: &mut WebContext,
    proxy: &EventLoopProxy<AppEvent>,
    mon: MonitorGeom,
    dock_idx: usize,
    dock_position: &str,
    visible: bool,
) -> DockSlot {
    let y = if dock_position == "top" {
        mon.logical.y
    } else {
        mon.logical.y + mon.logical.h - DOCK_CANVAS_H
    };
    let title = if dock_idx == 0 {
        "Vela Dock".to_string()
    } else {
        format!("Vela Dock {}", dock_idx + 1)
    };
    let window = WindowBuilder::new()
        .with_title(title)
        .with_window_icon(vela_window_icon())
        .with_inner_size(LogicalSize::new(DOCK_DEFAULT_W, DOCK_CANVAS_H))
        .with_position(LogicalPosition::new(
            mon.logical.x + (mon.logical.w - DOCK_DEFAULT_W) / 2.0,
            y,
        ))
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(visible)
        .with_skip_taskbar(true)
        .with_undecorated_shadow(false)
        .build(target)
        .expect("Failed to create dock window");
    apply_toolwindow_topmost(&window);
    apply_dock_click_through(HWND(window.hwnd() as *mut _), true);

    let dock_proxy = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(web_context)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_html(assemble_html(DOCK_HTML))
        .with_ipc_handler(move |req| {
            if let Ok(cmd) = serde_json::from_str::<FrontendCommand>(req.body()) {
                let _ = dock_proxy.send_event(AppEvent::Ipc {
                    dock_idx: Some(dock_idx),
                    cmd,
                });
            }
        })
        .build(&window)
        .expect("Failed to create dock webview");

    DockSlot {
        monitor_geom: mon,
        window,
        webview,
        width: DOCK_DEFAULT_W,
        pass_through: true,
    }
}

fn build_notch_webview(
    web_context: &mut WebContext,
    proxy: &EventLoopProxy<AppEvent>,
    notch_window: &Window,
) -> WebView {
    let notch_proxy = proxy.clone();
    WebViewBuilder::new_with_web_context(web_context)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_html(assemble_html(NOTCH_HTML))
        .with_ipc_handler(move |req| {
            if let Ok(cmd) = serde_json::from_str::<FrontendCommand>(req.body()) {
                let _ = notch_proxy.send_event(AppEvent::Ipc {
                    dock_idx: None,
                    cmd,
                });
            }
        })
        .build(notch_window)
        .expect("Failed to create notch webview")
}

pub struct ShellWindows {
    web_context: WebContext,
    pub notch_window: Window,
    pub notch_webview: Option<WebView>,
    pub docks: Vec<DockSlot>,
    pub flyout_window: Window,
    pub flyout_webview: WebView,
    pub preview_window: Window,
    pub preview_webview: WebView,
    pub monitors: Vec<MonitorGeom>,
    pub monitors_phys: Arc<Mutex<Vec<PhysRect>>>,
    pub dock_hit_entries: Arc<Mutex<Vec<DockHitEntry>>>,
    pub multi_monitor_mode: Arc<Mutex<String>>,
    pub active_monitor_idx: usize,
    pub dock_position: String,
    pub dock_alignment: String,
    pub dock_full_width: bool,
    pub dock_auto_hide: bool,
    pub notch_state: String,
    pub flyout_visible: bool,
    pub active_flyout_panel: String,
    pub active_flyout_dock_idx: usize,
    pub flyout_opened_at: Instant,
    pub flyout_closed_at: Instant,
    pub last_closed_panel: String,
    pub preview_visible: bool,
    pub preview_hovered: bool,
    pub preview_app_id: String,
    pub preview_dock_idx: usize,
    pub preview_anchor_ratio: f64,
    pub preview_hide_deadline: Option<Instant>,
    pub preview_watch: Arc<Mutex<PreviewWatchState>>,
    pub fullscreen_mon: Option<PhysRect>,
    pub dock_enabled: bool,
    pub notch_enabled: bool,
}

impl ShellWindows {
    pub fn new(
        event_loop: &EventLoop<AppEvent>,
        proxy: EventLoopProxy<AppEvent>,
        cfg: &AppConfig,
    ) -> Self {
        let data_dir = local_data_dir().join("WebView2");
        let _ = std::fs::create_dir_all(&data_dir);
        let mut web_context = WebContext::new(Some(data_dir));

        let monitors = collect_monitors(event_loop.primary_monitor(), event_loop.available_monitors());
        let primary = monitors[0].logical;

        // 1. Top Notch Window
        let (init_nw, init_nh) = notch_dimensions("hidden");
        let notch_window = WindowBuilder::new()
            .with_title("Vela Notch")
            .with_inner_size(LogicalSize::new(init_nw, init_nh))
            .with_position(LogicalPosition::new(
                primary.x + (primary.w - init_nw) / 2.0,
                primary.y,
            ))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(true)
            .with_resizable(false)
            .with_visible(cfg.notch_enabled)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
            .build(event_loop)
            .expect("Failed to create notch window");
        apply_toolwindow_topmost(&notch_window);

        let notch_webview = if cfg.notch_enabled {
            Some(build_notch_webview(&mut web_context, &proxy, &notch_window))
        } else {
            None
        };

        // 2. Dock windows (1 for primary, plus secondaries when multi_monitor_mode == "all")
        let mut docks = Vec::new();
        let mut hit_entries = Vec::new();
        let dock_count = if cfg.multi_monitor_mode == "all" {
            monitors.len()
        } else {
            1
        };
        for (idx, mon) in monitors.iter().take(dock_count).enumerate() {
            let slot = build_dock_slot(
                event_loop,
                &mut web_context,
                &proxy,
                mon.clone(),
                idx,
                &cfg.dock_position,
                cfg.dock_enabled,
            );
            hit_entries.push(DockHitEntry {
                hwnd_raw: slot.window.hwnd(),
                bar_height: cfg.bar_height,
                content_width: None,
                dock_position: cfg.dock_position.clone(),
                visible: cfg.dock_enabled,
                force_capture: false,
                last_pass_through: true,
                auto_hide: cfg.dock_auto_hide,
                last_revealed: !cfg.dock_auto_hide,
            });
            docks.push(slot);
        }

        // 3. Shared Reusable Flyout Window
        let rect = compute_flyout_rect(
            primary.x,
            primary.y,
            primary.w,
            primary.h,
            DOCK_DEFAULT_W,
            "quick_settings",
            Some("right"),
        );
        let flyout_window = WindowBuilder::new()
            .with_title("Vela Flyout")
            .with_window_icon(vela_window_icon())
            .with_inner_size(LogicalSize::new(rect.w, rect.h))
            .with_position(LogicalPosition::new(rect.x, rect.y))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(true)
            .with_resizable(false)
            .with_visible(false)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
            .build(event_loop)
            .expect("Failed to create flyout window");
        apply_toolwindow_topmost(&flyout_window);

        let flyout_proxy = proxy.clone();
        let flyout_webview = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_transparent(true)
            .with_background_color((0, 0, 0, 0))
            .with_html(assemble_html(FLYOUT_HTML))
            .with_ipc_handler(move |req| {
                if let Ok(cmd) = serde_json::from_str::<FrontendCommand>(req.body()) {
                    let _ = flyout_proxy.send_event(AppEvent::Ipc {
                        dock_idx: None,
                        cmd,
                    });
                }
            })
            .build(&flyout_window)
            .expect("Failed to create flyout webview");

        // 4. Live Window Preview Popover (never steals focus!)
        let preview_window = WindowBuilder::new()
            .with_title("Vela Preview")
            .with_inner_size(LogicalSize::new(280.0, 206.0))
            .with_position(LogicalPosition::new(primary.x + 100.0, primary.y + 100.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(true)
            .with_resizable(false)
            .with_visible(false)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
            .build(event_loop)
            .expect("Failed to create preview window");
        apply_noactivate_topmost(&preview_window, false);

        let preview_proxy = proxy;
        let preview_webview = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_transparent(true)
            .with_background_color((0, 0, 0, 0))
            .with_html(assemble_html(PREVIEW_HTML))
            .with_ipc_handler(move |req| {
                if let Ok(cmd) = serde_json::from_str::<FrontendCommand>(req.body()) {
                    let _ = preview_proxy.send_event(AppEvent::Ipc {
                        dock_idx: None,
                        cmd,
                    });
                }
            })
            .build(&preview_window)
            .expect("Failed to create preview webview");

        let phys_vec: Vec<PhysRect> = monitors.iter().map(|m| m.physical).collect();
        let preview_hwnd_raw = preview_window.hwnd();

        Self {
            web_context,
            notch_window,
            notch_webview,
            docks,
            flyout_window,
            flyout_webview,
            preview_window,
            preview_webview,
            monitors,
            monitors_phys: Arc::new(Mutex::new(phys_vec)),
            dock_hit_entries: Arc::new(Mutex::new(hit_entries)),
            multi_monitor_mode: Arc::new(Mutex::new(cfg.multi_monitor_mode.clone())),
            active_monitor_idx: 0,
            dock_position: cfg.dock_position.clone(),
            dock_alignment: cfg.dock_alignment.clone(),
            dock_full_width: cfg.dock_full_width,
            dock_auto_hide: cfg.dock_auto_hide,
            notch_state: "hidden".to_string(),
            flyout_visible: false,
            active_flyout_panel: String::new(),
            active_flyout_dock_idx: 0,
            flyout_opened_at: Instant::now() - Duration::from_secs(10),
            flyout_closed_at: Instant::now() - Duration::from_secs(10),
            last_closed_panel: String::new(),
            preview_visible: false,
            preview_hovered: false,
            preview_app_id: String::new(),
            preview_dock_idx: 0,
            preview_anchor_ratio: 0.5,
            preview_hide_deadline: None,
            preview_watch: Arc::new(Mutex::new(PreviewWatchState {
                hwnd_raw: preview_hwnd_raw,
                visible: false,
                dock_idx: 0,
                shown_at: Instant::now() - Duration::from_secs(10),
                fg_hwnd_raw: 0,
            })),
            fullscreen_mon: None,
            dock_enabled: cfg.dock_enabled,
            notch_enabled: cfg.notch_enabled,
        }
    }

    pub fn set_notch_enabled(&mut self, enabled: bool, proxy: &EventLoopProxy<AppEvent>) {
        self.notch_enabled = enabled;
        if enabled {
            if self.notch_webview.is_none() {
                self.notch_webview = Some(build_notch_webview(
                    &mut self.web_context,
                    proxy,
                    &self.notch_window,
                ));
            }
        } else {
            self.notch_state = "hidden".to_string();
            self.notch_window.set_visible(false);
            self.notch_webview = None;
        }
        self.apply_visibility();
    }

    pub fn broadcast(&self, event: &BackendEvent) {
        let js = serialize_js_dispatch(event);
        if let Some(wv) = &self.notch_webview {
            let _ = wv.evaluate_script(&js);
        }
        for d in &self.docks {
            let _ = d.webview.evaluate_script(&js);
        }
        let _ = self.flyout_webview.evaluate_script(&js);
        let _ = self.preview_webview.evaluate_script(&js);
    }

    pub fn send_all_docks(&self, event: &BackendEvent) {
        let js = serialize_js_dispatch(event);
        for d in &self.docks {
            let _ = d.webview.evaluate_script(&js);
        }
    }

    pub fn send_notch(&self, event: &BackendEvent) {
        if let Some(wv) = &self.notch_webview {
            let js = serialize_js_dispatch(event);
            let _ = wv.evaluate_script(&js);
        }
    }

    pub fn send_dock(&self, dock_idx: usize, event: &BackendEvent) {
        if let Some(d) = self.docks.get(dock_idx) {
            let js = serialize_js_dispatch(event);
            let _ = d.webview.evaluate_script(&js);
        }
    }

    pub fn send_flyout(&self, event: &BackendEvent) {
        let js = serialize_js_dispatch(event);
        let _ = self.flyout_webview.evaluate_script(&js);
    }

    pub fn send_preview(&self, event: &BackendEvent) {
        let js = serialize_js_dispatch(event);
        let _ = self.preview_webview.evaluate_script(&js);
    }

    /// Routes backend events only to windows that display them (skips hidden windows/panels).
    pub fn dispatch(&self, event: &BackendEvent) {
        match event {
            BackendEvent::DockApps { .. } => self.send_all_docks(event),
            BackendEvent::StartApps { .. } => {
                if self.flyout_visible && self.active_flyout_panel == "start" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Media { .. } => {
                self.send_notch(event);
                self.send_all_docks(event);
            }
            BackendEvent::Wallpapers { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "wallpaper" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Telemetry { .. } => {
                self.send_all_docks(event);
                if self.notch_state != "hidden" {
                    self.send_notch(event);
                }
                if self.flyout_visible && self.active_flyout_panel == "hardware" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::BackgroundApps { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "tray_apps" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Keyboard { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "keyboard" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::AudioLevel { .. } => self.send_all_docks(event),
            BackendEvent::Audio { .. } | BackendEvent::Wifi { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "quick_settings" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Monitors { .. } | BackendEvent::Bluetooth { .. } => {
                if self.flyout_visible && self.active_flyout_panel == "quick_settings" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Peripherals { .. } => {
                self.send_all_docks(event);
                if self.notch_state != "hidden" {
                    self.send_notch(event);
                }
                if self.flyout_visible
                    && (self.active_flyout_panel == "peripherals"
                        || self.active_flyout_panel == "quick_settings")
                {
                    self.send_flyout(event);
                }
            }
            BackendEvent::AiLimits { .. } => {
                self.send_all_docks(event);
                if self.notch_state != "hidden" {
                    self.send_notch(event);
                }
                if self.flyout_visible
                    && (self.active_flyout_panel == "ai_limits"
                        || self.active_flyout_panel == "hardware")
                {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Weather { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "weather" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::GitHub { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "github" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::ScreenTime { .. } => {
                self.send_all_docks(event);
                if self.flyout_visible && self.active_flyout_panel == "screen_time" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::UpdateStatus { .. } => {
                if self.flyout_visible && self.active_flyout_panel == "settings" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Calendar { .. } => {
                if self.notch_state == "expanded" {
                    self.send_notch(event);
                }
                if self.flyout_visible && self.active_flyout_panel == "calendar" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::Toast { .. } => {
                if self.flyout_visible {
                    self.send_flyout(event);
                }
            }
            BackendEvent::ConfigUpdated { .. }
            | BackendEvent::System { .. }
            | BackendEvent::ActiveTheme { .. } => {
                self.broadcast(event);
            }
            BackendEvent::PillAlert { .. } | BackendEvent::PillAlertDismiss { .. } => {
                self.send_notch(event);
                self.send_all_docks(event);
            }
            BackendEvent::PillAlertsHistory { .. } => {
                self.send_notch(event);
            }
            BackendEvent::ClipboardHistory { .. } => {
                if self.flyout_visible
                    && (self.active_flyout_panel == "clipboard"
                        || self.active_flyout_panel == "calendar")
                {
                    self.send_flyout(event);
                }
            }
            BackendEvent::ThemeStore { .. } => {
                if self.flyout_visible && self.active_flyout_panel == "settings" {
                    self.send_flyout(event);
                }
            }
            BackendEvent::WindowPreviews { .. } => {
                self.send_preview(event);
            }
            BackendEvent::LunarDateResult { .. }
            | BackendEvent::FlyoutPanel { .. }
            | BackendEvent::ColorPicked { .. } => self.send_flyout(event),
        }
    }

    pub fn notch_target_monitor_geom(&self) -> &MonitorGeom {
        let mode = self.multi_monitor_mode.lock().map(|m| m.clone()).unwrap_or_default();
        if mode == "active" {
            if let Some(m) = self.monitors.get(self.active_monitor_idx) {
                return m;
            }
        }
        &self.monitors[0]
    }

    pub fn reposition_notch(&self) {
        let mon = self.notch_target_monitor_geom();
        let (w, h) = notch_dimensions(&self.notch_state);
        let scale = ((mon.physical.right - mon.physical.left) as f64 / mon.logical.w.max(1.0)).max(0.5);
        let phys_w = (w * scale).round() as i32;
        let phys_h = (h * scale).round() as i32;
        let phys_x = mon.physical.left + ((mon.physical.right - mon.physical.left) - phys_w) / 2;
        let phys_y = mon.physical.top;
        let hwnd = HWND(self.notch_window.hwnd() as *mut _);
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), phys_x, phys_y, phys_w, phys_h, SWP_NOACTIVATE);
        }
    }

    pub fn set_notch_state(&mut self, state: &str) {
        let normalized = match state {
            "peek" => "peek",
            "alert" => "alert",
            "expanded" => "expanded",
            _ => "hidden",
        };
        if self.notch_state == normalized {
            return;
        }
        self.notch_state = normalized.to_string();
        self.reposition_notch();
    }

    pub fn apply_flyout_backdrop(&self, glass_style: &str) {
        let hwnd = HWND(self.flyout_window.hwnd() as *mut _);
        let use_acrylic = matches!(glass_style, "live" | "clear");
        let backdrop: u32 = if use_acrylic { 3 } else { 1 };
        let corner = if use_acrylic {
            DWMWCP_ROUND.0 as u32
        } else {
            DWMWCP_DONOTROUND.0 as u32
        };
        let margins = if use_acrylic {
            MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            }
        } else {
            MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 0,
                cyBottomHeight: 0,
            }
        };
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub fn set_dock_pass_through(&mut self, dock_idx: usize, pass_through: bool) {
        let Some(slot) = self.docks.get_mut(dock_idx) else {
            return;
        };
        if slot.pass_through == pass_through {
            return;
        }
        slot.pass_through = pass_through;
        apply_dock_click_through(HWND(slot.window.hwnd() as *mut _), pass_through);
        if pass_through {
            let _ = slot
                .webview
                .evaluate_script("window.__velaDockLeave && window.__velaDockLeave();");
        }
    }

    pub fn set_dock_bar_height(&self, bar_height: u32) {
        if let Ok(mut g) = self.dock_hit_entries.lock() {
            for e in g.iter_mut() {
                e.bar_height = bar_height.clamp(36, 68);
            }
        }
    }

    pub fn apply_visibility(&mut self) {
        let mode = self.multi_monitor_mode.lock().map(|m| m.clone()).unwrap_or_default();
        let fs = self.fullscreen_mon;

        let mut vis_flags = Vec::with_capacity(self.docks.len());
        for (idx, slot) in self.docks.iter().enumerate() {
            let allowed_by_mode = match mode.as_str() {
                "all" => true,
                _ => idx == 0,
            };
            let mon_is_fs = fs.map(|f| slot.monitor_geom.physical.overlaps(&f)).unwrap_or(false);
            let vis = self.dock_enabled && allowed_by_mode && !mon_is_fs;
            slot.window.set_visible(vis);
            vis_flags.push(vis);
        }

        if let Ok(mut g) = self.dock_hit_entries.lock() {
            for (idx, e) in g.iter_mut().enumerate() {
                if let Some(&vis) = vis_flags.get(idx) {
                    e.visible = vis;
                }
            }
        }

        let notch_mon_phys = if mode == "active" {
            self.monitors
                .get(self.active_monitor_idx)
                .map(|m| m.physical)
                .unwrap_or(self.monitors[0].physical)
        } else {
            self.monitors[0].physical
        };
        let notch_fs = fs.map(|f| notch_mon_phys.overlaps(&f)).unwrap_or(false);
        self.notch_window.set_visible(self.notch_enabled && !notch_fs);

        if notch_fs && self.flyout_visible {
            self.close_flyout();
        }
        if fs.is_some() && self.preview_visible {
            self.hide_preview();
        }
    }

    pub fn set_dock_capture(&mut self, dock_idx: usize, active: bool) {
        if let Ok(mut g) = self.dock_hit_entries.lock() {
            if let Some(e) = g.get_mut(dock_idx) {
                e.force_capture = active;
            }
        }
        if active {
            self.set_dock_pass_through(dock_idx, false);
        }
    }

    pub fn dock_x_for(&self, mon: LogicalRect, w: f64) -> f64 {
        if self.dock_full_width {
            return mon.x;
        }
        match self.dock_alignment.as_str() {
            "left" => mon.x + 12.0,
            "right" => (mon.x + mon.w - w - 12.0).max(mon.x),
            _ => mon.x + (mon.w - w) / 2.0,
        }
    }

    pub fn set_dock_auto_hide_reveal(&self, dock_idx: usize, revealed: bool) {
        if let Some(slot) = self.docks.get(dock_idx) {
            let js = format!(
                "window.__velaDockAutoHide && window.__velaDockAutoHide({});",
                if revealed { "true" } else { "false" }
            );
            let _ = slot.webview.evaluate_script(&js);
        }
    }

    pub fn apply_dock_layout_config(&mut self, cfg: &AppConfig) {
        self.dock_alignment = cfg.dock_alignment.clone();
        self.dock_full_width = cfg.dock_full_width;
        self.dock_auto_hide = cfg.dock_auto_hide;
        if let Ok(mut g) = self.dock_hit_entries.lock() {
            for e in g.iter_mut() {
                e.auto_hide = cfg.dock_auto_hide;
                if !cfg.dock_auto_hide {
                    e.last_revealed = true;
                }
            }
        }
        if !cfg.dock_auto_hide {
            for idx in 0..self.docks.len() {
                self.set_dock_auto_hide_reveal(idx, true);
            }
        }
        let mut updates = Vec::new();
        for (idx, slot) in self.docks.iter_mut().enumerate() {
            let mon = slot.monitor_geom.logical;
            let w = if self.dock_full_width {
                mon.w
            } else {
                slot.width.min((mon.w - 24.0).max(400.0))
            };
            slot.width = w;
            slot.window.set_inner_size(LogicalSize::new(w, DOCK_CANVAS_H));
            let y = if self.dock_position == "top" {
                mon.y
            } else {
                mon.y + mon.h - DOCK_CANVAS_H
            };
            let x = if self.dock_full_width {
                mon.x
            } else {
                match self.dock_alignment.as_str() {
                    "left" => mon.x + 12.0,
                    "right" => (mon.x + mon.w - w - 12.0).max(mon.x),
                    _ => mon.x + (mon.w - w) / 2.0,
                }
            };
            slot.window.set_outer_position(LogicalPosition::new(x, y));
            apply_toolwindow_topmost(&slot.window);
            if self.dock_full_width {
                updates.push((idx, Some(mon.w)));
            }
        }
        if !updates.is_empty() {
            if let Ok(mut g) = self.dock_hit_entries.lock() {
                for (idx, cw) in updates {
                    if let Some(e) = g.get_mut(idx) {
                        e.content_width = cw;
                    }
                }
            }
        }
    }

    pub fn set_dock_position(&mut self, pos: &str) {
        let normalized = if pos == "top" { "top" } else { "bottom" };
        if self.dock_position == normalized {
            return;
        }
        self.dock_position = normalized.to_string();
        if let Ok(mut g) = self.dock_hit_entries.lock() {
            for e in g.iter_mut() {
                e.dock_position = normalized.to_string();
            }
        }
        for slot in &self.docks {
            let mon = slot.monitor_geom.logical;
            let y = if normalized == "top" {
                mon.y
            } else {
                mon.y + mon.h - DOCK_CANVAS_H
            };
            slot.window
                .set_outer_position(LogicalPosition::new(self.dock_x_for(mon, slot.width), y));
            apply_toolwindow_topmost(&slot.window);
        }
    }

    pub fn resize_dock(&mut self, dock_idx: usize, requested_width: f64, content_width: Option<f64>) {
        let full = self.dock_full_width;
        let alignment = self.dock_alignment.clone();
        let dock_pos = self.dock_position.clone();
        let Some(slot) = self.docks.get_mut(dock_idx) else {
            return;
        };
        let mon = slot.monitor_geom.logical;
        let effective_cw = if full { Some(mon.w) } else { content_width };
        if effective_cw.is_some() {
            if let Ok(mut g) = self.dock_hit_entries.lock() {
                if let Some(e) = g.get_mut(dock_idx) {
                    e.content_width = effective_cw;
                }
            }
        }
        let w = if full {
            mon.w
        } else {
            requested_width.clamp(380.0, (mon.w - 24.0).max(400.0))
        };
        if (w - slot.width).abs() < 2.0 {
            return;
        }
        slot.width = w;
        slot.window.set_inner_size(LogicalSize::new(w, DOCK_CANVAS_H));
        let y = if dock_pos == "top" {
            mon.y
        } else {
            mon.y + mon.h - DOCK_CANVAS_H
        };
        let x = if full {
            mon.x
        } else {
            match alignment.as_str() {
                "left" => mon.x + 12.0,
                "right" => (mon.x + mon.w - w - 12.0).max(mon.x),
                _ => mon.x + (mon.w - w) / 2.0,
            }
        };
        slot.window.set_outer_position(LogicalPosition::new(x, y));
        apply_toolwindow_topmost(&slot.window);
    }

    pub fn move_primary_dock_to_active_monitor(&mut self, mon_idx: usize) {
        if mon_idx >= self.monitors.len() {
            return;
        }
        self.active_monitor_idx = mon_idx;
        let mode = self.multi_monitor_mode.lock().map(|m| m.clone()).unwrap_or_default();
        if mode != "active" {
            return;
        }
        let mon = self.monitors[mon_idx].clone();
        if let Some(slot) = self.docks.get_mut(0) {
            slot.monitor_geom = mon.clone();
            let y = if self.dock_position == "top" {
                mon.logical.y
            } else {
                mon.logical.y + mon.logical.h - DOCK_CANVAS_H
            };
            slot.window.set_outer_position(LogicalPosition::new(
                mon.logical.x + (mon.logical.w - slot.width) / 2.0,
                y,
            ));
            apply_toolwindow_topmost(&slot.window);
        }
        self.reposition_notch();
        self.apply_visibility();
    }

    pub fn sync_multi_monitor(
        &mut self,
        target: &EventLoopWindowTarget<AppEvent>,
        proxy: &EventLoopProxy<AppEvent>,
        cfg: &AppConfig,
    ) {
        let fresh = collect_monitors(target.primary_monitor(), target.available_monitors());
        self.monitors = fresh;
        if let Ok(mut mp) = self.monitors_phys.lock() {
            *mp = self.monitors.iter().map(|m| m.physical).collect();
        }
        if let Ok(mut m) = self.multi_monitor_mode.lock() {
            *m = cfg.multi_monitor_mode.clone();
        }
        self.dock_enabled = cfg.dock_enabled;
        self.notch_enabled = cfg.notch_enabled;

        let target_idx = if cfg.multi_monitor_mode == "active" {
            self.active_monitor_idx.min(self.monitors.len() - 1)
        } else {
            0
        };

        // Ensure dock 0 sits on primary (or active in "active" mode).
        if let Some(slot0) = self.docks.get_mut(0) {
            slot0.monitor_geom = self.monitors[target_idx].clone();
            let mon = slot0.monitor_geom.logical;
            let y = if self.dock_position == "top" {
                mon.y
            } else {
                mon.y + mon.h - DOCK_CANVAS_H
            };
            slot0
                .window
                .set_outer_position(LogicalPosition::new(mon.x + (mon.w - slot0.width) / 2.0, y));
        }

        if cfg.multi_monitor_mode == "all" {
            for (idx, mon) in self.monitors.iter().enumerate().skip(1) {
                if let Some(existing) = self.docks.get_mut(idx) {
                    existing.monitor_geom = mon.clone();
                    let y = if self.dock_position == "top" {
                        mon.logical.y
                    } else {
                        mon.logical.y + mon.logical.h - DOCK_CANVAS_H
                    };
                    existing.window.set_outer_position(LogicalPosition::new(
                        mon.logical.x + (mon.logical.w - existing.width) / 2.0,
                        y,
                    ));
                } else {
                    let slot = build_dock_slot(
                        target,
                        &mut self.web_context,
                        proxy,
                        mon.clone(),
                        idx,
                        &self.dock_position,
                        cfg.dock_enabled,
                    );
                    let cfg_ev = BackendEvent::ConfigUpdated { config: cfg.clone() };
                    let js = serialize_js_dispatch(&cfg_ev);
                    let _ = slot.webview.evaluate_script(&js);
                    if let Ok(mut g) = self.dock_hit_entries.lock() {
                        g.push(DockHitEntry {
                            hwnd_raw: slot.window.hwnd(),
                            bar_height: cfg.bar_height,
                            content_width: None,
                            dock_position: self.dock_position.clone(),
                            visible: cfg.dock_enabled,
                            force_capture: false,
                            last_pass_through: true,
                            auto_hide: cfg.dock_auto_hide,
                            last_revealed: !cfg.dock_auto_hide,
                        });
                    }
                    self.docks.push(slot);
                }
            }
        }

        self.reposition_notch();
        self.apply_visibility();
    }

    pub fn open_flyout_on(
        &mut self,
        dock_idx: usize,
        panel: &str,
        sub_panel: Option<String>,
        anchor: Option<&str>,
    ) {
        if !self.flyout_visible
            && sub_panel.is_none()
            && self.last_closed_panel == panel
            && self.flyout_closed_at.elapsed() < Duration::from_millis(280)
        {
            self.last_closed_panel.clear();
            return;
        }
        if self.flyout_visible
            && self.active_flyout_panel == panel
            && sub_panel.is_none()
            && self.flyout_opened_at.elapsed() > Duration::from_millis(220)
        {
            self.close_flyout();
            return;
        }

        let slot = self.docks.get(dock_idx).or_else(|| self.docks.first());
        let (mon, dock_w) = match slot {
            Some(s) => (s.monitor_geom.logical, s.width),
            None => (self.monitors[0].logical, DOCK_DEFAULT_W),
        };
        let mut rect = compute_flyout_rect(mon.x, mon.y, mon.w, mon.h, dock_w, panel, anchor);
        if panel != "settings" && self.dock_position == "top" {
            let max_y = (mon.y + mon.h - rect.h - 12.0).max(mon.y + 12.0);
            rect.y = (mon.y + 56.0).clamp(mon.y + 12.0, max_y);
        }

        self.flyout_window
            .set_inner_size(LogicalSize::new(rect.w, rect.h));
        self.flyout_window
            .set_outer_position(LogicalPosition::new(rect.x, rect.y));
        let ev = BackendEvent::FlyoutPanel {
            panel: panel.to_string(),
            sub_panel,
        };
        self.send_flyout(&ev);
        if panel == "start" {
            self.send_all_docks(&ev);
        }
        self.flyout_window.set_visible(true);
        self.flyout_window.set_focus();
        apply_toolwindow_topmost(&self.flyout_window);
        self.flyout_visible = true;
        self.active_flyout_panel = panel.to_string();
        self.active_flyout_dock_idx = dock_idx;
        self.flyout_opened_at = Instant::now();
        self.hide_preview();
    }

    pub fn close_flyout(&mut self) {
        if self.flyout_visible {
            self.flyout_window.set_visible(false);
            self.flyout_visible = false;
            let closed = std::mem::take(&mut self.active_flyout_panel);
            if closed == "start" {
                self.send_all_docks(&BackendEvent::FlyoutPanel {
                    panel: String::new(),
                    sub_panel: None,
                });
            }
            self.last_closed_panel = closed;
            self.flyout_closed_at = Instant::now();
            trim_working_set();
        }
    }

    pub fn is_cursor_in_dock(&self, dock_idx: usize) -> bool {
        let Some(slot) = self.docks.get(dock_idx) else {
            return false;
        };
        let mut pt = POINT::default();
        let mut wr = RECT::default();
        let hwnd = HWND(slot.window.hwnd() as *mut _);
        if unsafe { GetCursorPos(&mut pt).is_err() || GetWindowRect(hwnd, &mut wr).is_err() } {
            return false;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        let (bar_h, content_w, dock_pos) = self
            .dock_hit_entries
            .lock()
            .ok()
            .and_then(|g| g.get(dock_idx).map(|e| (e.bar_height, e.content_width, e.dock_position.clone())))
            .unwrap_or((40, None, self.dock_position.clone()));
        let win = PhysRect {
            left: wr.left,
            top: wr.top,
            right: wr.right,
            bottom: wr.bottom,
        };
        compute_dock_hit_rect(win, bar_h, content_w, &dock_pos, scale).contains(pt.x, pt.y)
    }

    pub fn is_cursor_in_preview(&self) -> bool {
        if !self.preview_visible {
            return false;
        }
        let mut pt = POINT::default();
        let mut pr = RECT::default();
        let hwnd = HWND(self.preview_window.hwnd() as *mut _);
        if unsafe { GetCursorPos(&mut pt).is_err() || GetWindowRect(hwnd, &mut pr).is_err() } {
            return false;
        }
        PhysRect {
            left: pr.left,
            top: pr.top,
            right: pr.right,
            bottom: pr.bottom,
        }
        .contains(pt.x, pt.y)
    }

    pub fn show_preview(
        &mut self,
        dock_idx: usize,
        app_id: String,
        anchor_x_ratio: f64,
        card_count: usize,
        bar_height: u32,
    ) {
        let slot = self.docks.get(dock_idx).or_else(|| self.docks.first());
        let (mon, dock_w) = match slot {
            Some(s) => (s.monitor_geom.logical, s.width),
            None => (self.monitors[0].logical, DOCK_DEFAULT_W),
        };
        let dock_x = mon.x + (mon.w - dock_w) / 2.0;
        let rect = compute_preview_rect(
            mon,
            dock_x,
            dock_w,
            &self.dock_position,
            bar_height,
            anchor_x_ratio,
            card_count,
        );
        self.preview_window
            .set_inner_size(LogicalSize::new(rect.w, rect.h));
        self.preview_window
            .set_outer_position(LogicalPosition::new(rect.x, rect.y));
        let _ = self.preview_webview.set_visible(true);
        apply_noactivate_topmost(&self.preview_window, true);
        self.preview_visible = true;
        self.preview_app_id = app_id;
        self.preview_dock_idx = dock_idx;
        self.preview_anchor_ratio = anchor_x_ratio;
        self.preview_hide_deadline = None;
        let fg_raw = unsafe { GetForegroundWindow().0 as isize };
        if let Ok(mut pw) = self.preview_watch.lock() {
            pw.visible = true;
            pw.dock_idx = dock_idx;
            pw.shown_at = Instant::now();
            pw.fg_hwnd_raw = fg_raw;
        }
    }

    pub fn hide_preview(&mut self) {
        // Hide WebView2 controller surface AND both Win32 SW_HIDE / tao visibility state.
        let _ = self.preview_webview.set_visible(false);
        let hwnd = HWND(self.preview_window.hwnd() as *mut _);
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        self.preview_window.set_visible(false);
        let _ = self
            .preview_webview
            .evaluate_script("window.__velaClearPreview && window.__velaClearPreview();");
        self.preview_visible = false;
        self.preview_hovered = false;
        self.preview_app_id.clear();
        self.preview_hide_deadline = None;
        if let Ok(mut pw) = self.preview_watch.lock() {
            pw.visible = false;
        }
    }
}
