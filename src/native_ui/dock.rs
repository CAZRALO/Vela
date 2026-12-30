// Native Win32 + Direct2D Floating Dock (replaces dock WebView2)
use crate::config::{AppConfig, PinnedApp};
use crate::ipc::{
    AiLimitsSnapshot, BackendEvent, BackgroundAppItem, DockAppItem, FrontendCommand,
    GitHubSnapshot, KeyboardState, MediaSnapshot, PeripheralsSnapshot, PillAlert,
    ScreenTimeSnapshot, SystemState, TelemetrySnapshot, WallpaperSnapshot,
    WeatherSnapshot, WifiState,
};
use crate::native_ui::d2d::{D2DContext, ImageCache, LayeredSurface};
use crate::native_ui::motion::{tokens, Animated};
use crate::native_ui::theme::ThemePalette;
use crate::native_ui::to_wide_null;
use crate::native_ui::ui_kit::{
    device_glyph, draw_bitmap_contain, draw_bitmap_rounded_cover, draw_glass_shell_backdrop,
    draw_icon, draw_line, draw_round_rect, draw_smooth_chart, draw_start_mark, draw_text,
    fill_ellipse, fill_round_rect, fmt_cpu_freq, fmt_short_dur, fmt_speed, UiRect,
    WallpaperBackdrop,
};
use crate::windows_ui::{AppEvent, LogicalRect, MonitorGeom, DOCK_CANVAS_H, DOCK_DEFAULT_W};
use chrono::{Datelike, Local, Timelike};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, GetWindowLongPtrW, KillTimer, LoadCursorW, RegisterClassW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenuEx, GWLP_USERDATA, HWND_TOPMOST,
    IDC_ARROW, MA_NOACTIVATE, MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_TIMER,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_LENS: usize = 1;
const TIMER_PREVIEW: usize = 2;
const TIMER_CLOCK: usize = 3;

const LENS_REACH: f32 = 92.0;

#[derive(Clone)]
enum DockHit {
    Start,
    App(usize, f32), // index, center x_dip
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaBody,
    AlertBody(PillAlert),
    Wallpaper,
    Hw,
    Periph,
    Weather,
    PinnedTray(usize),
    GitHub,
    AiLimits,
    ScreenTime,
    Tray,
    Lang,
    SysStatus,
    Clock,
}

#[derive(Clone)]
struct IslandSpan {
    id: String,
    rc: UiRect,
}

enum CtxMenuRequest {
    App(DockAppItem),
    PinnedTray(BackgroundAppItem),
}

struct DockInner {
    dock_idx: usize,
    hwnd: HWND,
    proxy: EventLoopProxy<AppEvent>,
    d2d: Rc<D2DContext>,
    surface: LayeredSurface,
    img_cache: ImageCache,
    pal: ThemePalette,
    cfg: AppConfig,

    apps: Vec<DockAppItem>,
    media: MediaSnapshot,
    wallpaper: Option<WallpaperSnapshot>,
    telemetry: Option<TelemetrySnapshot>,
    peripherals: PeripheralsSnapshot,
    ai_limits: AiLimitsSnapshot,
    weather: WeatherSnapshot,
    github: GitHubSnapshot,
    screen_time: ScreenTimeSnapshot,
    bg_apps: Vec<BackgroundAppItem>,
    keyboard: Option<KeyboardState>,
    wifi: Option<WifiState>,
    audio_vol: u32,
    audio_muted: bool,
    system: Option<SystemState>,
    active_alert: Option<PillAlert>,
    alert_expires: Option<Instant>,
    start_open: bool,

    visible: bool,
    auto_hidden_revealed: bool,
    mon_logical: LogicalRect,
    win_log_x: f32,
    win_log_y: f32,
    x_px: i32,
    y_px: i32,
    w_px: i32,
    h_px: i32,
    scale: f64,
    width_dip: f64,
    dock_position: String,
    last_width_sent: f64,
    last_content_sent: f64,

    // Interactive state (Smooth spring animations)
    mouse_inside: bool,
    hover_pt: Option<(f32, f32)>,
    last_hover_hit_idx: Option<usize>,
    lens_x_anim: Animated,
    lens_k_anim: Animated,
    press_app_idx: Option<usize>,
    press_scale_anim: Animated,
    start_angle_anim: Animated,
    start_scale_anim: Animated,
    start_pressed: bool,
    wp_bmp: Option<(u64, u64, ID2D1Bitmap, f32, f32)>, // (rt_gen, wp_ver, bmp, bw, bh)
    anim_timer_active: bool,
    apps_scroll_x: f32,
    apps_max_scroll: f32,
    apps_clip_rc: UiRect,
    sys_rc: UiRect,
    media_rc: UiRect,

    hover_app_id: Option<String>,
    pending_preview: Option<(String, f64)>,

    drag_island: Option<(String, f32)>, // (id, start_x_dip)
    drag_active: bool,
    suppress_next_click: bool,
    capture_sent: bool,

    hits: Vec<(UiRect, DockHit)>,
    islands: Vec<IslandSpan>,
}

fn hw_cells(h: &crate::config::HardwareBarConfig) -> Vec<(&'static str, f32)> {
    if !h.show_in_dock {
        return Vec::new();
    }
    let show_ct = h.show_temps && h.show_cpu_temp;
    let show_gt = h.show_temps && h.show_gpu_temp;
    let mut cells = Vec::new();
    if h.show_cpu || show_ct || h.show_cpu_freq {
        let mut w = if show_ct && h.show_cpu_freq { 72.0 } else { 56.0 };
        if h.show_cpu_graph {
            w += 34.0;
        }
        cells.push(("cpu", w));
    }
    if h.show_gpu || show_gt || h.show_gpu_freq {
        let w = if show_gt && h.show_gpu_freq { 72.0 } else { 56.0 };
        cells.push(("gpu", w));
    }
    if h.show_ram {
        cells.push(("ram", 52.0));
    }
    if h.show_disk {
        cells.push(("disk", 58.0));
    }
    if h.show_net {
        cells.push(("net", 58.0));
    }
    cells
}

fn hw_total_width(h: &crate::config::HardwareBarConfig) -> f32 {
    let cells = hw_cells(h);
    if cells.is_empty() {
        return 0.0;
    }
    let inner: f32 = cells.iter().map(|(_, w)| *w).sum();
    let seps = cells.len().saturating_sub(1) as f32 * 9.0;
    inner + seps + 18.0
}

fn pretty_media_app(app_id: &str) -> String {
    let low = app_id.to_ascii_lowercase();
    if low.contains("operagx") {
        "Opera GX".to_string()
    } else if low.contains("opera") {
        "Opera".to_string()
    } else if low.contains("spotify") {
        "Spotify".to_string()
    } else if low.contains("msedge") || low.contains("edge") {
        "Edge".to_string()
    } else if low.contains("chrome") {
        "Chrome".to_string()
    } else if low.contains("brave") {
        "Brave".to_string()
    } else if low.contains("firefox") {
        "Firefox".to_string()
    } else if low.contains("vlc") {
        "VLC".to_string()
    } else {
        app_id.rsplit(['\\', '/', '.']).next().unwrap_or(app_id).to_string()
    }
}

fn time_greeting(name: &str) -> String {
    let hour = Local::now().hour();
    let hello = match hour {
        5..=11 => "Chào buổi sáng",
        12..=17 => "Chào buổi chiều",
        18..=22 => "Chào buổi tối",
        _ => "Khuya rồi",
    };
    let clean = name.trim();
    if clean.is_empty() {
        hello.to_string()
    } else {
        format!("{hello}, {clean}")
    }
}

impl DockInner {
    fn refresh_palette(&mut self) {
        let sa = self.system.as_ref().map(|s| &s.accent);
        self.pal = ThemePalette::from_vela_config(&self.cfg, sa, None);
    }

    fn send_cmd(&self, cmd: FrontendCommand) {
        let _ = self.proxy.send_event(AppEvent::Ipc {
            dock_idx: Some(self.dock_idx),
            cmd,
        });
    }

    fn set_capture_flag(&mut self, active: bool) {
        if self.capture_sent != active {
            self.capture_sent = active;
            self.send_cmd(FrontendCommand::SetDockCapture { active });
        }
    }

    fn start_lens_timer(&mut self) {
        if !self.anim_timer_active {
            self.anim_timer_active = true;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_LENS, 10, None);
            }
        }
    }

    fn measure_islands(&self, bar_h: f32, _avail_w: f32) -> Vec<(String, f32)> {
        let icon_sz = self.cfg.dock_icon_size.clamp(22, 46) as f32;
        let icon_gap = self.cfg.dock_icon_gap.clamp(2, 14) as f32;
        let d2d = &self.d2d;

        let apps_inner_w = if self.apps.is_empty() {
            0.0
        } else {
            self.apps.len() as f32 * (icon_sz + 8.0)
                + self.apps.len().saturating_sub(1) as f32 * icon_gap
        };
        let apps_w = 10.0 + (bar_h - 6.0).max(30.0) + 8.0 + apps_inner_w + 10.0;

        let media_w = if self.active_alert.is_some() {
            240.0
        } else if self.cfg.show_media_pill {
            if self.media.has_media {
                let tw = d2d.measure_text_width(&self.media.title, 12.0, 600);
                (bar_h + 10.0 + tw + 26.0).clamp(186.0, 248.0)
            } else {
                let greet = time_greeting(&self.cfg.greeting_name);
                (16.0 + 14.0 + d2d.measure_text_width(&greet, 12.5, 600) + 18.0).clamp(156.0, 248.0)
            }
        } else {
            0.0
        };

        let wp_w = if self.cfg.show_wallpaper_island {
            bar_h + 4.0
        } else {
            0.0
        };

        let conn_periph: Vec<_> = self.peripherals.devices.iter().filter(|d| d.connected).take(2).collect();
        let hw_main_w = hw_total_width(&self.cfg.hardware);
        let periph_w = if self.cfg.show_peripherals_on_dock && !conn_periph.is_empty() {
            conn_periph.len() as f32 * 52.0 + 12.0
        } else {
            0.0
        };
        let hw_w = if hw_main_w > 0.0 && periph_w > 0.0 {
            hw_main_w + 9.0 + periph_w
        } else {
            hw_main_w + periph_w
        };

        let weather_w = if self.cfg.show_weather_on_dock && self.weather.status == "ok" {
            let t_txt = format!("{}°", self.weather.temp.round() as i32);
            (32.0 + d2d.measure_text_width(&t_txt, 11.5, 700) + 12.0).max(60.0)
        } else {
            0.0
        };

        let pinned_tray_list: Vec<_> = self
            .cfg
            .pinned_tray_apps
            .iter()
            .filter_map(|k| {
                self.bg_apps.iter().find(|a| {
                    a.exe_path
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or("")
                        .eq_ignore_ascii_case(k)
                })
            })
            .collect();
        let ptray_w = if pinned_tray_list.is_empty() {
            0.0
        } else {
            10.0 + pinned_tray_list.len() as f32 * 28.0 + 4.0
        };

        let gh_w = if self.cfg.show_github_on_dock && self.github.status == "ok" {
            54.0
        } else {
            0.0
        };
        let ai_active: Vec<_> = self
            .ai_limits
            .providers
            .iter()
            .filter(|p| p.status == "ok" && !p.windows.is_empty())
            .take(2)
            .collect();
        let ai_w = if self.cfg.show_ai_limits_on_dock && !ai_active.is_empty() {
            ai_active.len() as f32 * 52.0 + 12.0
        } else {
            0.0
        };
        let st_w = if self.cfg.show_screen_time_on_dock && self.screen_time.enabled {
            68.0
        } else {
            0.0
        };
        let mut ins_parts = 0;
        let mut ins_w = 0.0;
        for w in [gh_w, ai_w, st_w] {
            if w > 0.0 {
                if ins_parts > 0 {
                    ins_w += 9.0;
                }
                ins_w += w;
                ins_parts += 1;
            }
        }

        let tray_w = if self.cfg.show_tray_pill { 44.0 } else { 0.0 };
        let lang_w = if self.cfg.show_lang_pill { 40.0 } else { 0.0 };
        let status_w = if self.system.as_ref().map(|s| s.battery.present).unwrap_or(false) {
            92.0
        } else {
            56.0
        };
        let mut sys_w = status_w;
        if tray_w > 0.0 {
            sys_w += tray_w + 9.0;
        }
        if lang_w > 0.0 {
            sys_w += lang_w + 9.0;
        }

        let clock_w = 64.0;

        let mut order: Vec<String> = if self.cfg.dock_order.is_empty() {
            vec!["apps", "media", "wallpaper", "hw", "insights", "sys", "clock"]
                .into_iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            self.cfg.dock_order.clone()
        };
        // Insert extra pills before "sys" (matching dock/index.html)
        let sys_pos = order.iter().position(|id| id == "sys").unwrap_or(order.len());
        let mut extras = Vec::new();
        if weather_w > 0.0 {
            extras.push("weather".to_string());
        }
        if ptray_w > 0.0 {
            extras.push("pinned_tray".to_string());
        }
        for (i, ex) in extras.into_iter().enumerate() {
            if !order.contains(&ex) {
                order.insert(sys_pos + i, ex);
            }
        }

        let mut out = Vec::new();
        for id in order {
            let w = match id.as_str() {
                "apps" => apps_w,
                "media" => media_w,
                "wallpaper" => wp_w,
                "hw" => hw_w,
                "weather" => weather_w,
                "pinned_tray" => ptray_w,
                "insights" => ins_w,
                "sys" => sys_w,
                "clock" => clock_w,
                _ => 0.0,
            };
            if w > 0.0 {
                out.push((id, w));
            }
        }
        out
    }

    fn render(&mut self) {
        if !self.visible || self.w_px <= 0 || self.h_px <= 0 {
            return;
        }
        if let Some(exp) = self.alert_expires {
            if Instant::now() >= exp {
                self.active_alert = None;
                self.alert_expires = None;
            }
        }

        let w_dip = self.w_px as f32 / self.scale as f32;
        let h_dip = self.h_px as f32 / self.scale as f32;
        let bar_h = self.cfg.bar_height.clamp(36, 68) as f32;
        let gap = if self.cfg.dock_shape == "bar" {
            0.0
        } else {
            self.cfg.dock_island_gap.clamp(2, 18) as f32
        };
        let radius = if self.cfg.dock_corner_radius >= 14 {
            bar_h * 0.5
        } else {
            self.cfg.dock_corner_radius.clamp(6, 26) as f32
        };
        let icon_sz = self.cfg.dock_icon_size.clamp(22, 46) as f32;
        let icon_gap = self.cfg.dock_icon_gap.clamp(2, 14) as f32;

        let measured = self.measure_islands(bar_h, w_dip - 16.0);
        let total_w: f32 = measured.iter().map(|(_, w)| *w).sum::<f32>()
            + measured.len().saturating_sub(1) as f32 * gap
            + 16.0;

        // Report natural width so ShellWindows resizes the layered host window accurately
        let target_win_w = (total_w + 48.0).ceil() as f64;
        if !self.cfg.dock_full_width
            && ((target_win_w - self.last_width_sent).abs() > 4.0
                || ((total_w as f64) - self.last_content_sent).abs() > 2.0)
        {
            self.last_width_sent = target_win_w;
            self.last_content_sent = total_w as f64;
            self.send_cmd(FrontendCommand::ResizeDock {
                width: target_win_w,
                content_width: Some(total_w as f64),
            });
        }

        let auto_hidden = self.cfg.dock_auto_hide && !self.auto_hidden_revealed;
        let bar_y = if self.dock_position == "top" {
            6.0
        } else {
            h_dip - bar_h - 6.0
        };

        let mut start_x = ((w_dip - (total_w - 16.0)) * 0.5).max(8.0);
        let mut new_hits = Vec::new();
        let mut new_islands = Vec::new();
        let mut apps_clip = UiRect::default();
        let mut sys_rc_out = UiRect::default();
        let mut media_rc_out = UiRect::default();

        let now_anim = Instant::now();
        let pal = self.pal;
        let hover = self.hover_pt;
        let d2d = Rc::clone(&self.d2d);
        let audio_vol = self.audio_vol;
        let audio_muted = self.audio_muted;
        let start_open = self.start_open;
        let start_angle = self.start_angle_anim.value(now_anim);
        let start_scale = self.start_scale_anim.value(now_anim);
        let start_pressed = self.start_pressed;
        let mon_logical = self.mon_logical;
        let win_log_x = self.win_log_x;
        let win_log_y = self.win_log_y;
        let lens_x = self.lens_x_anim.value(now_anim);
        let lens_k = self.lens_k_anim.value(now_anim).clamp(0.0, 1.15);
        let press_app_idx = self.press_app_idx;
        let press_scale = self.press_scale_anim.value(now_anim);
        let max_scale = if self.cfg.magnify_icons {
            self.cfg.dock_magnification.clamp(1.0, 2.0) as f32
        } else {
            1.0
        };
        let apps_scroll_x = self.apps_scroll_x;
        let mut next_apps_max_scroll = 0.0f32;
        let dock_pos_top = self.dock_position == "top";
        let x_px = self.x_px;
        let y_px = self.y_px;
        let w_px = self.w_px;
        let h_px = self.h_px;
        let scale = self.scale;
        let hwnd = self.hwnd;

        // Clamp horizontal overflow on apps island when window is narrower than total_w
        let overflow = (total_w - w_dip).max(0.0);

        let alpha_byte = if auto_hidden { 160u8 } else { 255u8 };
        // Destructure borrows so we never clone apps/media/telemetry/config on every frame.
        let DockInner {
            ref mut surface,
            ref mut img_cache,
            ref mut wp_bmp,
            ref cfg,
            ref apps,
            ref media,
            ref wallpaper,
            ref telemetry,
            ref peripherals,
            ref ai_limits,
            ref weather,
            ref github,
            ref screen_time,
            ref bg_apps,
            ref keyboard,
            ref wifi,
            ref system,
            ref active_alert,
            ..
        } = *self;

        surface.render_and_present_gen(
            d2d.as_ref(),
            hwnd,
            x_px,
            y_px,
            w_px,
            h_px,
            scale,
            alpha_byte,
            |rt, _w, h, rt_gen| {
                if auto_hidden {
                    // Subtle reveal indicator strip at screen edge
                    let strip_y = if dock_pos_top { 1.0 } else { h - 4.0 };
                    let strip = UiRect::new((w_dip - 120.0) * 0.5, strip_y, 120.0, 3.0);
                    fill_round_rect(rt, strip, 1.5, pal.text_muted.with_alpha(0.55));
                    return;
                }

                let wp_ref: Option<WallpaperBackdrop<'_>> = if cfg.glass_style != "solid" {
                    if let Some((wp_ver, decoded)) = crate::platform::wallpaper::get_blurred_wallpaper() {
                        let needs_upload = wp_bmp
                            .as_ref()
                            .map(|(g, v, _, _, _)| *g != rt_gen || *v != wp_ver)
                            .unwrap_or(true);
                        if needs_upload {
                            if let Some(bmp) = decoded.to_d2d_bitmap(rt) {
                                *wp_bmp = Some((rt_gen, wp_ver, bmp, decoded.width as f32, decoded.height as f32));
                            }
                        }
                    }
                    wp_bmp.as_ref().and_then(|(g, _, bmp, bw, bh)| {
                        if *g == rt_gen {
                            Some(WallpaperBackdrop {
                                bmp,
                                bmp_w: *bw,
                                bmp_h: *bh,
                                mon_w: mon_logical.w as f32,
                                mon_h: mon_logical.h as f32,
                                offset_x: win_log_x - mon_logical.x as f32,
                                offset_y: win_log_y - mon_logical.y as f32,
                            })
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };

                let is_hov = |r: UiRect| hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
                let unified = cfg.dock_shape == "bar";
                if unified {
                    let bar_rc = UiRect::new(start_x - 4.0, bar_y, (total_w - 8.0).min(w_dip - 8.0), bar_h);
                    draw_glass_shell_backdrop(rt, bar_rc, radius, &pal, wp_ref.as_ref());
                }

                let mut tooltip: Option<(f32, String)> = None;

                for (id, mut iw) in measured.iter() {
                    if id == "apps" && overflow > 0.0 {
                        iw = (iw - overflow).max(120.0);
                    }
                    let irc = UiRect::new(start_x, bar_y, iw, bar_h);
                    new_islands.push(IslandSpan { id: id.clone(), rc: irc });

                    if !unified {
                        draw_glass_shell_backdrop(rt, irc, radius, &pal, wp_ref.as_ref());
                    }

                    match id.as_str() {
                        "apps" => {
                            let sb_sz = (bar_h - 10.0).max(26.0);
                            let sb_rc = UiRect::new(irc.x + 8.0, irc.y + (bar_h - sb_sz) * 0.5, sb_sz, sb_sz);
                            let sb_hov = is_hov(sb_rc);
                            if start_open || sb_hov {
                                fill_round_rect(
                                    rt,
                                    sb_rc,
                                    sb_sz * 0.36,
                                    if start_open {
                                        pal.accent.with_alpha(0.18)
                                    } else {
                                        pal.glow
                                    },
                                );
                            }
                            let mark_sz = (sb_sz * 0.82).clamp(22.0, 27.0);
                            let mark_rc = UiRect::new(
                                sb_rc.x + (sb_rc.w - mark_sz) * 0.5,
                                sb_rc.y + (sb_rc.h - mark_sz) * 0.5,
                                mark_sz,
                                mark_sz,
                            );
                            let eff_scale = start_scale * if sb_hov && !start_pressed { 1.06 } else { 1.0 };
                            draw_start_mark(rt, mark_rc, &pal, start_angle, eff_scale);
                            new_hits.push((sb_rc, DockHit::Start));

                            let list_x = sb_rc.x + sb_rc.w + 8.0;
                            let list_w = (irc.x + irc.w - 8.0 - list_x).max(40.0);
                            apps_clip = UiRect::new(list_x, 0.0, list_w, h);
                            let nat_apps_w = if apps.is_empty() {
                                0.0
                            } else {
                                apps.len() as f32 * (icon_sz + 8.0)
                                    + apps.len().saturating_sub(1) as f32 * icon_gap
                            };
                            next_apps_max_scroll = (nat_apps_w - list_w).max(0.0);
                            let scroll = apps_scroll_x.clamp(0.0, next_apps_max_scroll);

                            let mut ax = list_x - scroll;
                            let grow = (max_scale - 1.0).max(0.0);
                            for (idx, app) in apps.iter().enumerate() {
                                let slot_w = icon_sz + 8.0;
                                let cx = ax + slot_w * 0.5;
                                let slot_rc = UiRect::new(ax, irc.y, slot_w, bar_h);
                                if ax + slot_w >= list_x && ax <= list_x + list_w {
                                    let near = if lens_k > 0.001 {
                                        (1.0 - (cx - lens_x).abs() / LENS_REACH).max(0.0)
                                    } else {
                                        0.0
                                    };
                                    let smooth = near * near * (3.0 - 2.0 * near);
                                    let p_sf = if press_app_idx == Some(idx) {
                                        press_scale
                                    } else {
                                        1.0
                                    };
                                    let scale_f = (1.0 + lens_k * grow * smooth) * p_sf;
                                    let draw_sz = icon_sz * scale_f;
                                    let bottom_y = if dock_pos_top {
                                        irc.y + 6.0 + draw_sz
                                    } else {
                                        irc.y + bar_h - 7.0
                                    };
                                    let ic_rc = UiRect::new(cx - draw_sz * 0.5, bottom_y - draw_sz, draw_sz, draw_sz);

                                    let mut drew_img = false;
                                    if let Some(uri) = app.icon_data_uri.as_deref() {
                                        if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                            draw_bitmap_contain(rt, &bmp, iw_f, ih_f, ic_rc, 1.0);
                                            drew_img = true;
                                        }
                                    }
                                    if !drew_img {
                                        fill_round_rect(rt, ic_rc, 8.0, pal.accent.with_alpha(0.22));
                                        let ch = app.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                                        draw_text(
                                            rt,
                                            &d2d,
                                            &ch,
                                            ic_rc,
                                            (draw_sz * 0.44).max(10.0),
                                            700,
                                            pal.accent,
                                            DWRITE_TEXT_ALIGNMENT_CENTER,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                    }

                                    if app.running {
                                        let dot_y = if dock_pos_top { irc.y + 3.0 } else { irc.y + bar_h - 3.5 };
                                        if app.active {
                                            fill_round_rect(rt, UiRect::new(cx - 8.0, dot_y - 1.5, 16.0, 3.0), 1.5, pal.accent);
                                        } else {
                                            fill_ellipse(rt, cx, dot_y, 2.0, pal.text_muted);
                                        }
                                    }

                                    if cfg.show_app_labels && is_hov(slot_rc) {
                                        tooltip = Some((cx, app.name.clone()));
                                    }
                                    new_hits.push((slot_rc, DockHit::App(idx, cx)));
                                }
                                ax += slot_w + icon_gap;
                            }
                        }
                        "media" => {
                            media_rc_out = irc;
                            if let Some(alert) = &active_alert {
                                let badge_col = match alert.kind.as_str() {
                                    "otp" => pal.warn,
                                    "screenshot" => pal.info,
                                    _ => pal.accent,
                                };
                                draw_round_rect(rt, irc, radius, badge_col.with_alpha(0.7), 1.0);
                                let ic = if alert.kind == "otp" {
                                    "\u{E8D7}"
                                } else if alert.kind == "screenshot" {
                                    "\u{E722}"
                                } else {
                                    "\u{EA8F}"
                                };
                                draw_icon(rt, &d2d, ic, UiRect::new(irc.x + 6.0, irc.y, 24.0, irc.h), 14.0, badge_col);
                                let title = if alert.kind == "otp" {
                                    format!("OTP: {}", alert.otp_code.as_deref().unwrap_or(""))
                                } else {
                                    alert.title.clone()
                                };
                                draw_text(
                                    rt,
                                    &d2d,
                                    &title,
                                    UiRect::new(irc.x + 32.0, irc.y + 4.0, irc.w - 40.0, 16.0),
                                    11.0,
                                    700,
                                    badge_col,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    &alert.body,
                                    UiRect::new(irc.x + 32.0, irc.y + 19.0, irc.w - 40.0, 15.0),
                                    10.0,
                                    400,
                                    pal.text_secondary,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                new_hits.push((irc, DockHit::AlertBody(alert.clone())));
                            } else {
                                // ALWAYS register MediaBody first so clicking anywhere outside transport buttons opens Home Hub!
                                new_hits.push((irc, DockHit::MediaBody));

                                let art_sz = (bar_h - 12.0).max(24.0);
                                let art_rc = UiRect::new(irc.x + 6.0, irc.y + (bar_h - art_sz) * 0.5, art_sz, art_sz);
                                if media.has_media {
                                    let mut drew = false;
                                    if let Some(uri) = media.thumbnail_data_uri.as_deref() {
                                        if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                            draw_bitmap_rounded_cover(rt, &d2d, &bmp, iw_f, ih_f, art_rc, 8.5);
                                            drew = true;
                                        }
                                    }
                                    if !drew {
                                        fill_round_rect(rt, art_rc, 8.5, pal.accent.with_alpha(0.18));
                                        draw_icon(rt, &d2d, "\u{E8D6}", art_rc, 13.0, pal.accent);
                                    }

                                    let tx = art_rc.x + art_rc.w + 9.0;
                                    let rem_w = (irc.x + irc.w - tx - 10.0).max(20.0);
                                    let hovered_media = is_hov(irc);
                                    if hovered_media {
                                        let btn_sz = 26.0;
                                        let gap_b = 6.0;
                                        let group_w = btn_sz * 3.0 + gap_b * 2.0;
                                        let bx0 = tx + ((rem_w - group_w) * 0.5).max(0.0);
                                        let by = irc.y + (bar_h - btn_sz) * 0.5;
                                        let b1 = UiRect::new(bx0, by, btn_sz, btn_sz);
                                        let b2 = UiRect::new(bx0 + btn_sz + gap_b, by, btn_sz, btn_sz);
                                        let b3 = UiRect::new(bx0 + (btn_sz + gap_b) * 2.0, by, btn_sz, btn_sz);
                                        for (br, ic, is_play) in [
                                            (b1, "\u{F8AC}", false),
                                            (
                                                b2,
                                                if media.status == "playing" { "\u{F8AE}" } else { "\u{F5B0}" },
                                                true,
                                            ),
                                            (b3, "\u{F8AD}", false),
                                        ] {
                                            if is_hov(br) {
                                                fill_round_rect(rt, br, btn_sz * 0.5, pal.glow);
                                            } else if is_play {
                                                fill_round_rect(rt, br, btn_sz * 0.5, pal.accent.with_alpha(0.20));
                                            }
                                            draw_icon(
                                                rt,
                                                &d2d,
                                                ic,
                                                br,
                                                11.5,
                                                if is_play { pal.accent } else { pal.text_primary },
                                            );
                                        }
                                        new_hits.push((b1, DockHit::MediaPrev));
                                        new_hits.push((b2, DockHit::MediaPlayPause));
                                        new_hits.push((b3, DockHit::MediaNext));
                                    } else {
                                        let t_top = media.title.as_str();
                                        let t_sub_owned = if media.artist.is_empty() {
                                            pretty_media_app(&media.app_id)
                                        } else {
                                            media.artist.clone()
                                        };
                                        draw_text(
                                            rt,
                                            &d2d,
                                            t_top,
                                            UiRect::new(tx, irc.y + bar_h * 0.5 - 15.0, rem_w, 16.0),
                                            12.0,
                                            600,
                                            pal.text_primary,
                                            DWRITE_TEXT_ALIGNMENT_LEADING,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                        draw_text(
                                            rt,
                                            &d2d,
                                            &t_sub_owned,
                                            UiRect::new(tx, irc.y + bar_h * 0.5 + 1.0, rem_w, 14.0),
                                            10.5,
                                            400,
                                            pal.text_secondary,
                                            DWRITE_TEXT_ALIGNMENT_LEADING,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                    }
                                } else {
                                    // Smooth idle greeting pill
                                    if is_hov(irc) {
                                        fill_round_rect(rt, irc, radius, pal.glow);
                                    }
                                    fill_ellipse(rt, irc.x + 18.0, irc.y + bar_h * 0.5, 3.5, pal.accent);
                                    let greet = time_greeting(&cfg.greeting_name);
                                    draw_text(
                                        rt,
                                        &d2d,
                                        &greet,
                                        UiRect::new(irc.x + 29.0, irc.y, (irc.w - 44.0).max(20.0), bar_h),
                                        12.5,
                                        600,
                                        pal.text_primary,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                }
                            }
                        }
                        "wallpaper" => {
                            let pad = 5.0;
                            let trc = UiRect::new(irc.x + pad, irc.y + pad, irc.w - pad * 2.0, irc.h - pad * 2.0);
                            let mut drew = false;
                            if let Some(uri) = wallpaper.as_ref().and_then(|w| w.current_thumb.as_deref()) {
                                if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                    draw_bitmap_rounded_cover(rt, &d2d, &bmp, iw_f, ih_f, trc, (radius - 4.0).max(5.0));
                                    drew = true;
                                }
                            }
                            if !drew {
                                draw_icon(rt, &d2d, "\u{EB9F}", trc, 15.0, pal.text_muted);
                            }
                            new_hits.push((irc, DockHit::Wallpaper));
                        }
                        "hw" => {
                            let mut cx = irc.x;
                            let cells = hw_cells(&cfg.hardware);
                            let hw_main_w = hw_total_width(&cfg.hardware);
                            if hw_main_w > 0.0 {
                                let hw_rc = UiRect::new(cx, irc.y, hw_main_w, bar_h);
                                let t = telemetry.as_ref();
                                let top_y = irc.y + (bar_h - 26.0) * 0.5;
                                let bot_y = top_y + 13.0;
                                let show_ct = cfg.hardware.show_temps && cfg.hardware.show_cpu_temp;
                                let show_gt = cfg.hardware.show_temps && cfg.hardware.show_gpu_temp;
                                let temp_color = |deg: f32| {
                                    if deg >= 88.0 {
                                        pal.danger
                                    } else if deg >= 75.0 {
                                        pal.warn
                                    } else {
                                        pal.text_secondary
                                    }
                                };
                                let pct_color = |pct: f32, normal: crate::native_ui::theme::RgbColor| {
                                    if pct >= 90.0 {
                                        pal.danger
                                    } else if pct >= 78.0 {
                                        pal.warn
                                    } else {
                                        normal
                                    }
                                };

                                let mut px = cx + 9.0;
                                for (idx, (kind, cw)) in cells.iter().enumerate() {
                                    if idx > 0 {
                                        draw_line(rt, px + 4.0, irc.y + 10.0, px + 4.0, irc.y + bar_h - 10.0, pal.border_subtle, 1.0);
                                        px += 9.0;
                                    }
                                    match *kind {
                                        "cpu" => {
                                            let tw = if cfg.hardware.show_cpu_graph { cw - 34.0 } else { *cw };
                                            let pct = t.map(|x| x.cpu_pct).unwrap_or(0.0);
                                            let col = pct_color(pct, pal.text_primary);
                                            let temp = if show_ct { t.and_then(|x| x.cpu_temp_c) } else { None };
                                            let freq = if cfg.hardware.show_cpu_freq { t.and_then(|x| x.cpu_freq_mhz) } else { None };
                                            let mut sub_parts = Vec::new();
                                            if let Some(m) = freq {
                                                sub_parts.push(fmt_cpu_freq(m, true));
                                            }
                                            if let Some(c) = temp {
                                                sub_parts.push(format!("{}°", c.round() as i32));
                                            }
                                            if !sub_parts.is_empty() {
                                                draw_text(rt, &d2d, "CPU", UiRect::new(px, top_y, 26.0, 13.0), 8.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                if cfg.hardware.show_cpu {
                                                    draw_text(rt, &d2d, &format!("{}%", pct.round() as i32), UiRect::new(px + 20.0, top_y, tw - 20.0, 13.0), 10.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                }
                                                let sub_col = temp.map(temp_color).unwrap_or(pal.text_secondary);
                                                draw_text(rt, &d2d, &sub_parts.join(" "), UiRect::new(px, bot_y, tw, 13.0), 9.0, 500, sub_col, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            } else {
                                                draw_text(rt, &d2d, "CPU", UiRect::new(px, irc.y, 26.0, bar_h), 9.0, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                draw_text(rt, &d2d, &format!("{}%", pct.round() as i32), UiRect::new(px + 22.0, irc.y, tw - 22.0, bar_h), 11.0, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            }
                                            if cfg.hardware.show_cpu_graph {
                                                if let Some(tel) = t {
                                                    let n = tel.cpu_hist.len();
                                                    let start = n.saturating_sub(24);
                                                    let pts: Vec<f32> = tel.cpu_hist.iter().skip(start).copied().collect();
                                                    let cy = irc.y + bar_h * 0.5;
                                                    let sp_rc = UiRect::new(px + tw + 4.0, cy - 8.0, 28.0, 16.0);
                                                    draw_smooth_chart(rt, &d2d, sp_rc, &pts, 100.0, pct_color(pct, pal.accent), true);
                                                }
                                            }
                                        }
                                        "gpu" => {
                                            let pct_opt = t.and_then(|x| x.gpu_pct);
                                            let pct_str = pct_opt.map(|g| format!("{}%", g.round() as i32)).unwrap_or_else(|| "--".into());
                                            let col = pct_opt.map(|g| pct_color(g, pal.purple)).unwrap_or(pal.text_muted);
                                            let temp = if show_gt { t.and_then(|x| x.gpu_temp_c) } else { None };
                                            let freq = if cfg.hardware.show_gpu_freq { t.and_then(|x| x.gpu_freq_mhz) } else { None };
                                            let mut sub_parts = Vec::new();
                                            if let Some(m) = freq {
                                                sub_parts.push(fmt_cpu_freq(m, true));
                                            }
                                            if let Some(c) = temp {
                                                sub_parts.push(format!("{}°", c.round() as i32));
                                            }
                                            if !sub_parts.is_empty() {
                                                draw_text(rt, &d2d, "GPU", UiRect::new(px, top_y, 26.0, 13.0), 8.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                if cfg.hardware.show_gpu {
                                                    draw_text(rt, &d2d, &pct_str, UiRect::new(px + 20.0, top_y, cw - 20.0, 13.0), 10.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                }
                                                let sub_col = temp.map(temp_color).unwrap_or(pal.text_secondary);
                                                draw_text(rt, &d2d, &sub_parts.join(" "), UiRect::new(px, bot_y, *cw, 13.0), 9.0, 500, sub_col, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            } else {
                                                draw_text(rt, &d2d, "GPU", UiRect::new(px, irc.y, 26.0, bar_h), 9.0, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                                draw_text(rt, &d2d, &pct_str, UiRect::new(px + 22.0, irc.y, cw - 22.0, bar_h), 11.0, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            }
                                        }
                                        "ram" => {
                                            let pct = t.map(|x| x.ram_pct).unwrap_or(0.0);
                                            let used = t.map(|x| x.ram_used_gb).unwrap_or(0.0);
                                            let col = pct_color(pct, pal.text_primary);
                                            let gb = if used >= 10.0 { format!("{used:.0} GB") } else { format!("{used:.1} GB") };
                                            draw_text(rt, &d2d, "RAM", UiRect::new(px, top_y, 24.0, 13.0), 8.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            draw_text(rt, &d2d, &format!("{}%", pct.round() as i32), UiRect::new(px + 20.0, top_y, cw - 20.0, 13.0), 10.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            draw_text(rt, &d2d, &gb, UiRect::new(px, bot_y, *cw, 13.0), 9.0, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                        }
                                        "disk" => {
                                            let pct = t.map(|x| x.disk_pct).unwrap_or(0.0);
                                            let rw = t.map(|x| x.disk_read_bps.saturating_add(x.disk_write_bps)).unwrap_or(0);
                                            let col = pct_color(pct, pal.text_primary);
                                            draw_text(rt, &d2d, "SSD", UiRect::new(px, top_y, 24.0, 13.0), 8.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            draw_text(rt, &d2d, &format!("{}%", pct.round() as i32), UiRect::new(px + 20.0, top_y, cw - 20.0, 13.0), 10.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            draw_text(rt, &d2d, &format!("{}/s", fmt_speed(rw)), UiRect::new(px, bot_y, *cw, 13.0), 9.0, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                        }
                                        "net" => {
                                            let up = t.map(|x| x.net_up_bps).unwrap_or(0);
                                            let down = t.map(|x| x.net_down_bps).unwrap_or(0);
                                            draw_text(rt, &d2d, &format!("↑{}", fmt_speed(up)), UiRect::new(px, top_y, *cw, 13.0), 9.5, 600, pal.rose, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                            draw_text(rt, &d2d, &format!("↓{}", fmt_speed(down)), UiRect::new(px, bot_y, *cw, 13.0), 9.5, 600, pal.info, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                        }
                                        _ => {}
                                    }
                                    px += *cw;
                                }
                                new_hits.push((hw_rc, DockHit::Hw));
                                cx += hw_main_w;
                            }
                            let conn_p: Vec<_> = peripherals.devices.iter().filter(|d| d.connected).take(2).collect();
                            if cfg.show_peripherals_on_dock && !conn_p.is_empty() {
                                if hw_main_w > 0.0 {
                                    draw_line(rt, cx + 4.0, irc.y + 10.0, cx + 4.0, irc.y + bar_h - 10.0, pal.border_subtle, 1.0);
                                    cx += 9.0;
                                }
                                let p_rc = UiRect::new(cx, irc.y, irc.x + irc.w - cx, bar_h);
                                let mut px = cx + 6.0;
                                for d in conn_p {
                                    let col = pal.battery_color(d.battery_pct, &d.charging_state);
                                    draw_icon(rt, &d2d, device_glyph(&d.kind), UiRect::new(px, irc.y, 18.0, bar_h), 12.5, if d.battery_pct.is_some_and(|p| p <= 20) { col } else { pal.text_secondary });
                                    let lbl = d.battery_pct.map(|p| format!("{p}%")).unwrap_or_else(|| "ON".into());
                                    draw_text(rt, &d2d, &lbl, UiRect::new(px + 18.0, irc.y, 32.0, bar_h), 11.0, 600, col, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                    px += 52.0;
                                }
                                new_hits.push((p_rc, DockHit::Periph));
                            }
                        }
                        "weather" => {
                            let w_ic = if weather.code >= 61 {
                                "\u{E706}"
                            } else if weather.is_day {
                                "\u{E706}"
                            } else {
                                "\u{E708}"
                            };
                            draw_icon(rt, &d2d, w_ic, UiRect::new(irc.x + 8.0, irc.y, 20.0, bar_h), 13.0, pal.warn);
                            draw_text(
                                rt,
                                &d2d,
                                &format!("{}°", weather.temp.round() as i32),
                                UiRect::new(irc.x + 30.0, irc.y, irc.w - 36.0, bar_h),
                                11.5,
                                700,
                                pal.text_primary,
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                false,
                            );
                            new_hits.push((irc, DockHit::Weather));
                        }
                        "pinned_tray" => {
                            let mut px = irc.x + 6.0;
                            for k in &cfg.pinned_tray_apps {
                                if let Some(idx) = bg_apps.iter().position(|a| {
                                    a.exe_path
                                        .rsplit(['\\', '/'])
                                        .next()
                                        .unwrap_or("")
                                        .eq_ignore_ascii_case(k)
                                }) {
                                    let brc = UiRect::new(px, irc.y + (bar_h - 24.0) * 0.5, 24.0, 24.0);
                                    if is_hov(brc) {
                                        fill_round_rect(rt, brc, 6.0, pal.surface_hover);
                                    }
                                    let mut drew = false;
                                    if let Some(uri) = bg_apps[idx].icon_data_uri.as_deref() {
                                        if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                            draw_bitmap_contain(rt, &bmp, iw_f, ih_f, UiRect::new(brc.x + 3.0, brc.y + 3.0, 18.0, 18.0), 1.0);
                                            drew = true;
                                        }
                                    }
                                    if !drew {
                                        draw_icon(rt, &d2d, "\u{E71D}", brc, 12.0, pal.text_primary);
                                    }
                                    new_hits.push((brc, DockHit::PinnedTray(idx)));
                                    px += 28.0;
                                }
                            }
                        }
                        "insights" => {
                            let mut cx = irc.x;
                            let mut had_prev = false;
                            if cfg.show_github_on_dock && github.status == "ok" {
                                let r = UiRect::new(cx, irc.y, 54.0, bar_h);
                                draw_icon(rt, &d2d, "\u{E774}", UiRect::new(cx + 6.0, irc.y, 18.0, bar_h), 12.0, pal.text_primary);
                                let cnt = github.unread_notifications.unwrap_or(github.recent_pushes_7d);
                                draw_text(rt, &d2d, &cnt.to_string(), UiRect::new(cx + 26.0, irc.y, 24.0, bar_h), 11.0, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                new_hits.push((r, DockHit::GitHub));
                                cx += 54.0;
                                had_prev = true;
                            }
                            let ai_active: Vec<_> = ai_limits
                                .providers
                                .iter()
                                .filter(|p| p.status == "ok" && !p.windows.is_empty())
                                .take(2)
                                .collect();
                            if cfg.show_ai_limits_on_dock && !ai_active.is_empty() {
                                if had_prev {
                                    draw_line(rt, cx + 4.0, irc.y + 9.0, cx + 4.0, irc.y + bar_h - 9.0, pal.border_subtle, 1.0);
                                    cx += 9.0;
                                }
                                let seg_w = ai_active.len() as f32 * 52.0 + 12.0;
                                let r = UiRect::new(cx, irc.y, seg_w, bar_h);
                                let mut ax = cx + 6.0;
                                for p in ai_active {
                                    let w0 = &p.windows[0];
                                    let val = if cfg.ai_count_mode == "used" {
                                        w0.used_pct
                                    } else {
                                        w0.remaining_pct
                                    }
                                    .round() as i32;
                                    let ch = p.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                                    let col = if w0.remaining_pct <= 20.0 { pal.danger } else if w0.remaining_pct <= 45.0 { pal.warn } else { pal.accent };
                                    draw_text(rt, &d2d, &ch, UiRect::new(ax, irc.y, 14.0, bar_h), 10.5, 700, col, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                    draw_text(rt, &d2d, &format!("{val}%"), UiRect::new(ax + 15.0, irc.y, 34.0, bar_h), 10.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                    ax += 52.0;
                                }
                                new_hits.push((r, DockHit::AiLimits));
                                cx += seg_w;
                                had_prev = true;
                            }
                            if cfg.show_screen_time_on_dock && screen_time.enabled {
                                if had_prev {
                                    draw_line(rt, cx + 4.0, irc.y + 9.0, cx + 4.0, irc.y + bar_h - 9.0, pal.border_subtle, 1.0);
                                    cx += 9.0;
                                }
                                let r = UiRect::new(cx, irc.y, 68.0, bar_h);
                                draw_icon(rt, &d2d, "\u{E916}", UiRect::new(cx + 5.0, irc.y, 16.0, bar_h), 11.0, pal.purple);
                                draw_text(rt, &d2d, &fmt_short_dur(screen_time.total_secs_today), UiRect::new(cx + 23.0, irc.y, 42.0, bar_h), 10.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                new_hits.push((r, DockHit::ScreenTime));
                            }
                        }
                        "sys" => {
                            sys_rc_out = irc;
                            let mut cx = irc.x;
                            if cfg.show_tray_pill {
                                let r = UiRect::new(cx, irc.y, 44.0, bar_h);
                                if is_hov(r) {
                                    fill_round_rect(rt, UiRect::new(r.x + 4.0, r.y + 5.0, r.w - 8.0, r.h - 10.0), 9.0, pal.glow);
                                }
                                draw_icon(rt, &d2d, "\u{E70E}", UiRect::new(cx + 6.0, irc.y, 14.0, bar_h), 11.0, pal.text_secondary);
                                draw_text(rt, &d2d, &bg_apps.len().to_string(), UiRect::new(cx + 21.0, irc.y, 20.0, bar_h), 10.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                new_hits.push((r, DockHit::Tray));
                                cx += 46.0;
                            }
                            if cfg.show_lang_pill {
                                let r = UiRect::new(cx, irc.y, 40.0, bar_h);
                                if is_hov(r) {
                                    fill_round_rect(rt, UiRect::new(r.x + 2.0, r.y + 5.0, r.w - 4.0, r.h - 10.0), 9.0, pal.glow);
                                }
                                let code = keyboard
                                    .as_ref()
                                    .map(|k| k.active_code.as_str())
                                    .unwrap_or("ENG");
                                draw_text(rt, &d2d, code, r, 10.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                                new_hits.push((r, DockHit::Lang));
                                cx += 42.0;
                            }
                            let st_rc = UiRect::new(cx, irc.y, (irc.x + irc.w - cx).max(20.0), bar_h);
                            if is_hov(st_rc) {
                                fill_round_rect(rt, UiRect::new(st_rc.x + 2.0, st_rc.y + 5.0, st_rc.w - 6.0, st_rc.h - 10.0), 9.0, pal.glow);
                            }
                            let wifi_on = wifi.as_ref().map(|w| w.radio_on).unwrap_or(true);
                            let wifi_col = if wifi_on { pal.text_primary } else { pal.text_muted };
                            draw_icon(rt, &d2d, if wifi_on { "\u{E701}" } else { "\u{EB5E}" }, UiRect::new(cx + 4.0, irc.y, 18.0, bar_h), 12.5, wifi_col);
                            let vol_ic = if audio_muted || audio_vol == 0 { "\u{E74F}" } else if audio_vol < 50 { "\u{E993}" } else { "\u{E767}" };
                            draw_icon(rt, &d2d, vol_ic, UiRect::new(cx + 26.0, irc.y, 18.0, bar_h), 12.5, if audio_muted { pal.text_muted } else { pal.text_primary });
                            if let Some(sys) = &system {
                                if sys.battery.present {
                                    let bcol = if sys.battery.charging {
                                        pal.ok
                                    } else if sys.battery.pct <= 15 {
                                        pal.danger
                                    } else {
                                        pal.text_secondary
                                    };
                                    draw_text(
                                        rt,
                                        &d2d,
                                        &format!("{}%", sys.battery.pct),
                                        UiRect::new(cx + 48.0, irc.y, 38.0, bar_h),
                                        11.0,
                                        500,
                                        bcol,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                }
                            }
                            new_hits.push((st_rc, DockHit::SysStatus));
                        }
                        "clock" => {
                            if is_hov(irc) {
                                fill_round_rect(rt, irc, radius, pal.glow);
                            }
                            let now = Local::now();
                            let time_s = if cfg.clock_24h {
                                format!("{:02}:{:02}", now.hour(), now.minute())
                            } else {
                                let h12 = now.hour12().1;
                                format!("{h12:02}:{:02}", now.minute())
                            };
                            let date_s = format!("{:02}/{:02}", now.day(), now.month());
                            draw_text(rt, &d2d, &time_s, UiRect::new(irc.x, irc.y + bar_h * 0.5 - 14.0, irc.w, 16.0), 12.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                            draw_text(rt, &d2d, &date_s, UiRect::new(irc.x, irc.y + bar_h * 0.5 + 1.0, irc.w, 13.0), 10.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                            new_hits.push((irc, DockHit::Clock));
                        }
                        _ => {}
                    }
                    start_x += iw + gap;
                }

                // Hover tooltip bubble above/below dock icon
                if let Some((cx, label)) = tooltip {
                    let tw = (d2d.measure_text_width(&label, 11.0, 600) + 18.0).clamp(42.0, 220.0);
                    let ty = if dock_pos_top { bar_y + bar_h + 12.0 } else { bar_y - 34.0 };
                    let trc = UiRect::new((cx - tw * 0.5).clamp(4.0, w_dip - tw - 4.0), ty, tw, 24.0);
                    fill_round_rect(rt, trc, 7.0, pal.glass_bg.with_alpha(0.95));
                    draw_round_rect(rt, trc, 7.0, pal.glass_border, 1.0);
                    draw_text(
                        rt,
                        &d2d,
                        &label,
                        trc,
                        11.0,
                        600,
                        pal.text_primary,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        false,
                    );
                }
            },
        );

        self.apps_max_scroll = next_apps_max_scroll;
        self.apps_clip_rc = apps_clip;
        self.sys_rc = sys_rc_out;
        self.media_rc = media_rc_out;
        self.hits = new_hits;
        self.islands = new_islands;
    }

    fn handle_mouse_move(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        self.hover_pt = Some((fx, fy));
        if !self.mouse_inside {
            self.mouse_inside = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }

        // Handle island drag-to-reorder
        if let Some((drag_id, start_x)) = self.drag_island.clone() {
            if !self.drag_active && (fx - start_x).abs() > 14.0 {
                self.drag_active = true;
                self.set_capture_flag(true);
            }
            if self.drag_active {
                let mut order = if self.cfg.dock_order.is_empty() {
                    vec!["apps", "media", "wallpaper", "hw", "insights", "sys", "clock"]
                        .into_iter()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>()
                } else {
                    self.cfg.dock_order.clone()
                };
                if let Some(target_span) = self.islands.iter().find(|sp| {
                    sp.id != drag_id && fx >= sp.rc.x && fx <= sp.rc.x + sp.rc.w
                }) {
                    if let (Some(from_i), Some(to_i)) = (
                        order.iter().position(|s| s == &drag_id),
                        order.iter().position(|s| s == &target_span.id),
                    ) {
                        if from_i != to_i {
                            order.swap(from_i, to_i);
                            self.cfg.dock_order = order.clone();
                            self.send_cmd(FrontendCommand::ReorderDock { order });
                            self.render();
                            return;
                        }
                    }
                }
            }
        }

        // Smooth spring lens magnification over apps island (coalesced by TIMER_LENS)
        let now = Instant::now();
        let in_apps = self.islands.iter().any(|sp| sp.id == "apps" && sp.rc.contains(fx, fy));
        let mut need_anim = false;
        if in_apps {
            if self.lens_k_anim.target() < 0.5 {
                // Entering apps island: snap lens X so the wave starts right under cursor
                self.lens_x_anim.set(fx);
                need_anim |= self.lens_k_anim.go(now, 1.0, tokens::FOLLOW);
            } else {
                need_anim |= self.lens_x_anim.go(now, fx, tokens::FOLLOW);
            }
        } else if self.lens_k_anim.target() > 0.01 {
            need_anim |= self.lens_k_anim.go(now, 0.0, tokens::RETREAT);
        }
        if need_anim {
            self.start_lens_timer();
        }

        let cur_hit_idx = self.hits.iter().rposition(|(rc, _)| rc.contains(fx, fy));

        // Preview hover detection
        if self.cfg.show_window_previews && !self.drag_active {
            let hovered_app = self.hits.iter().rev().find_map(|(rc, h)| {
                if rc.contains(fx, fy) {
                    if let DockHit::App(idx, cx) = h {
                        return self.apps.get(*idx).map(|a| (a.id.clone(), a.running, *cx));
                    }
                }
                None
            });
            match hovered_app {
                Some((id, true, cx)) => {
                    if self.hover_app_id.as_deref() != Some(id.as_str()) {
                        self.hover_app_id = Some(id.clone());
                        let w_dip = (self.w_px as f64 / self.scale).max(1.0);
                        let ratio = (cx as f64 / w_dip).clamp(0.05, 0.95);
                        self.pending_preview = Some((id, ratio));
                        unsafe {
                            let _ = SetTimer(Some(self.hwnd), TIMER_PREVIEW, 260, None);
                        }
                    }
                }
                _ => {
                    if self.hover_app_id.is_some() || self.pending_preview.is_some() {
                        self.hover_app_id = None;
                        self.pending_preview = None;
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW);
                        }
                        self.send_cmd(FrontendCommand::HideWindowPreviews);
                    }
                }
            }
        }

        // Only repaint immediately when the hovered hit changes; spring motion renders on 10ms timer.
        if cur_hit_idx != self.last_hover_hit_idx {
            self.last_hover_hit_idx = cur_hit_idx;
            self.render();
        }
    }

    fn handle_mouse_leave(&mut self) {
        let now = Instant::now();
        self.mouse_inside = false;
        self.hover_pt = None;
        self.last_hover_hit_idx = None;
        self.hover_app_id = None;
        self.pending_preview = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW);
        }
        self.send_cmd(FrontendCommand::HideWindowPreviews);
        if !self.drag_active && self.lens_k_anim.go(now, 0.0, tokens::RETREAT) {
            self.start_lens_timer();
        }
        self.render();
    }

    fn handle_lbutton_down(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        self.suppress_next_click = false;
        // Smooth press-down squash feedback on clicked Start mark or app icon
        match self.hits.iter().rev().find(|(rc, _)| rc.contains(fx, fy)).map(|(_, h)| h) {
            Some(DockHit::Start) => {
                self.start_pressed = true;
                self.start_scale_anim.go(Instant::now(), 0.82, tokens::FEEDBACK);
                self.start_lens_timer();
            }
            Some(DockHit::App(idx, _)) => {
                self.press_app_idx = Some(*idx);
                self.press_scale_anim.go(Instant::now(), 0.90, tokens::FEEDBACK);
                self.start_lens_timer();
            }
            _ => {}
        }
        if !self.cfg.dock_lock_drag {
            if let Some(sp) = self.islands.iter().find(|s| s.rc.contains(fx, fy)) {
                if sp.id != "weather" && sp.id != "pinned_tray" {
                    self.drag_island = Some((sp.id.clone(), fx));
                    self.drag_active = false;
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
            }
        }
    }

    fn handle_lbutton_up(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        if self.press_app_idx.is_some() {
            self.press_scale_anim.go(Instant::now(), 1.0, tokens::BOUNCE);
            self.start_lens_timer();
        }
        if self.start_pressed {
            self.start_pressed = false;
            self.start_scale_anim.go(Instant::now(), 1.0, tokens::BOUNCE);
            self.start_lens_timer();
        }
        let was_dragging = self.drag_active;
        if self.drag_island.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if was_dragging {
                self.drag_active = false;
                self.set_capture_flag(false);
                return;
            }
        }
        if self.suppress_next_click {
            self.suppress_next_click = false;
            return;
        }
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(rc, _)| rc.contains(fx, fy))
            .map(|(_, h)| h.clone());
        let Some(action) = hit else { return };

        match action {
            DockHit::Start => self.send_cmd(FrontendCommand::OpenStartMenu),
            DockHit::App(idx, _) => {
                self.send_cmd(FrontendCommand::ForceHideWindowPreviews);
                if let Some(app) = self.apps.get(idx) {
                    self.send_cmd(FrontendCommand::ActivateApp {
                        hwnd: app.primary_hwnd,
                        exe_path: app.exe_path.clone(),
                        args: app.args.clone(),
                    });
                }
            }
            DockHit::MediaPrev => self.send_cmd(FrontendCommand::MediaPrev),
            DockHit::MediaPlayPause => self.send_cmd(FrontendCommand::MediaPlayPause),
            DockHit::MediaNext => self.send_cmd(FrontendCommand::MediaNext),
            DockHit::MediaBody => {
                self.send_cmd(FrontendCommand::OpenFlyout {
                    panel: "calendar".to_string(),
                    sub_panel: None,
                    anchor: Some("center".to_string()),
                });
            }
            DockHit::AlertBody(a) => {
                if a.kind == "otp" {
                    if let Some(code) = a.otp_code {
                        self.send_cmd(FrontendCommand::CopyOtp {
                            code,
                            alert_id: a.id.clone(),
                        });
                    }
                } else if a.kind == "screenshot" {
                    if let Some(fp) = a.file_path {
                        self.send_cmd(FrontendCommand::OpenAlertFile { path: fp });
                    }
                }
                self.active_alert = None;
                self.alert_expires = None;
                self.render();
            }
            DockHit::Wallpaper => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "wallpaper".to_string(),
                sub_panel: None,
                anchor: Some("center".to_string()),
            }),
            DockHit::Hw => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "hardware".to_string(),
                sub_panel: None,
                anchor: Some("center".to_string()),
            }),
            DockHit::Periph => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "peripherals".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::Weather => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "weather".to_string(),
                sub_panel: None,
                anchor: Some("center".to_string()),
            }),
            DockHit::PinnedTray(idx) => {
                if let Some(app) = self.bg_apps.get(idx) {
                    self.send_cmd(FrontendCommand::OpenBackgroundApp {
                        exe_path: app.exe_path.clone(),
                        pid: app.pid,
                    });
                }
            }
            DockHit::GitHub => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "github".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::AiLimits => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "ai_limits".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::ScreenTime => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "screen_time".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::Tray => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "tray_apps".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::Lang => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "keyboard".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::SysStatus => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "quick_settings".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            DockHit::Clock => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "calendar".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
        }
    }

    fn handle_mbutton_down(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        if let Some((_, DockHit::App(idx, _))) = self.hits.iter().rev().find(|(rc, _)| rc.contains(fx, fy)) {
            if let Some(app) = self.apps.get(*idx) {
                if self.cfg.middle_click_closes {
                    if let Some(h) = app.primary_hwnd {
                        self.send_cmd(FrontendCommand::CloseWindow { hwnd: h });
                        return;
                    }
                }
                self.send_cmd(FrontendCommand::LaunchNewWindow {
                    exe_path: app.exe_path.clone(),
                    args: app.args.clone(),
                });
            }
        }
    }

    fn prepare_rbutton_menu(&mut self, px: i32, py: i32) -> Option<CtxMenuRequest> {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(rc, _)| rc.contains(fx, fy))
            .map(|(_, h)| h.clone())?;
        match hit {
            DockHit::Lang => {
                self.send_cmd(FrontendCommand::CycleKeyboardLayout);
                None
            }
            DockHit::App(idx, _) => {
                self.send_cmd(FrontendCommand::ForceHideWindowPreviews);
                self.apps.get(idx).cloned().map(CtxMenuRequest::App)
            }
            DockHit::PinnedTray(idx) => {
                self.bg_apps.get(idx).cloned().map(CtxMenuRequest::PinnedTray)
            }
            _ => None,
        }
    }

    fn handle_wheel(&mut self, px: i32, py: i32, delta: i16) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        if self.sys_rc.contains(fx, fy) {
            let step = if delta > 0 { 4 } else { -4 };
            self.send_cmd(FrontendCommand::AdjustMasterVolume { delta: step });
        } else if self.apps_clip_rc.contains(fx, fy) && self.apps_max_scroll > 0.0 {
            let step = if delta > 0 { -56.0 } else { 56.0 };
            self.apps_scroll_x = (self.apps_scroll_x + step).clamp(0.0, self.apps_max_scroll);
            self.render();
        }
    }

    fn handle_timer(&mut self, id: usize) {
        match id {
            TIMER_LENS => {
                let now = Instant::now();
                self.lens_x_anim.finalize_if_settled(now);
                self.lens_k_anim.finalize_if_settled(now);
                self.start_angle_anim.finalize_if_settled(now);
                self.start_scale_anim.finalize_if_settled(now);
                if self.press_scale_anim.finalize_if_settled(now) && (self.press_scale_anim.target() - 1.0).abs() < 0.001 {
                    self.press_app_idx = None;
                }
                let all_settled = self.lens_x_anim.settled(now)
                    && self.lens_k_anim.settled(now)
                    && self.press_scale_anim.settled(now)
                    && self.start_angle_anim.settled(now)
                    && self.start_scale_anim.settled(now);
                if all_settled {
                    self.anim_timer_active = false;
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_LENS);
                    }
                }
                self.render();
            }
            TIMER_PREVIEW => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW);
                }
                if let Some((app_id, ratio)) = self.pending_preview.take() {
                    self.send_cmd(FrontendCommand::RequestWindowPreviews {
                        app_id,
                        anchor_x_ratio: ratio,
                        dock_idx: self.dock_idx,
                    });
                }
            }
            TIMER_CLOCK => {
                if self.visible {
                    self.render();
                }
            }
            _ => {}
        }
    }
}

pub struct NativeDockWindow {
    inner: Rc<RefCell<DockInner>>,
}

impl NativeDockWindow {
    pub fn new(
        d2d: Rc<D2DContext>,
        proxy: EventLoopProxy<AppEvent>,
        mon: MonitorGeom,
        dock_idx: usize,
        dock_position: &str,
        visible: bool,
        cfg: &AppConfig,
    ) -> Self {
        let h_inst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cls = to_wide_null("VelaNativeDock");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dock_wnd_proc),
            hInstance: h_inst.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let scale = ((mon.physical.right - mon.physical.left) as f64 / mon.logical.w.max(1.0)).max(0.5);
        let init_w = if cfg.dock_full_width {
            mon.logical.w
        } else {
            DOCK_DEFAULT_W
        };
        let init_x = mon.logical.x + (mon.logical.w - init_w) * 0.5;
        let init_y = if dock_position == "top" {
            mon.logical.y
        } else {
            mon.logical.y + mon.logical.h - DOCK_CANVAS_H
        };
        let x_px = (init_x * scale).round() as i32;
        let y_px = (init_y * scale).round() as i32;
        let w_px = (init_w * scale).round().max(1.0) as i32;
        let h_px = (DOCK_CANVAS_H * scale).round().max(1.0) as i32;

        let title = to_wide_null(if dock_idx == 0 {
            "Vela Dock"
        } else {
            "Vela Dock Secondary"
        });
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                x_px,
                y_px,
                w_px,
                h_px,
                None,
                None,
                Some(h_inst.into()),
                None,
            )
            .expect("Failed to create native dock window")
        };

        let pal = ThemePalette::from_vela_config(cfg, None, None);
        let inner = Rc::new(RefCell::new(DockInner {
            dock_idx,
            hwnd,
            proxy,
            d2d,
            surface: LayeredSurface::new(),
            img_cache: ImageCache::new(160),
            pal,
            cfg: cfg.clone(),
            apps: Vec::new(),
            media: MediaSnapshot {
                has_media: false,
                title: String::new(),
                artist: String::new(),
                album: String::new(),
                app_id: String::new(),
                status: "stopped".to_string(),
                position_secs: 0.0,
                duration_secs: 0.0,
                thumbnail_data_uri: None,
            },
            wallpaper: None,
            telemetry: None,
            peripherals: PeripheralsSnapshot::default(),
            ai_limits: AiLimitsSnapshot::default(),
            weather: WeatherSnapshot::default(),
            github: GitHubSnapshot::default(),
            screen_time: ScreenTimeSnapshot::default(),
            bg_apps: Vec::new(),
            keyboard: None,
            wifi: None,
            audio_vol: 50,
            audio_muted: false,
            system: None,
            active_alert: None,
            alert_expires: None,
            start_open: false,
            visible,
            auto_hidden_revealed: !cfg.dock_auto_hide,
            mon_logical: mon.logical,
            win_log_x: init_x as f32,
            win_log_y: init_y as f32,
            x_px,
            y_px,
            w_px,
            h_px,
            scale,
            width_dip: init_w,
            dock_position: dock_position.to_string(),
            last_width_sent: 0.0,
            last_content_sent: 0.0,
            mouse_inside: false,
            hover_pt: None,
            last_hover_hit_idx: None,
            lens_x_anim: Animated::new(0.0),
            lens_k_anim: Animated::new(0.0),
            press_app_idx: None,
            press_scale_anim: Animated::new(1.0),
            start_angle_anim: Animated::new(0.0),
            start_scale_anim: Animated::new(1.0),
            start_pressed: false,
            wp_bmp: None,
            anim_timer_active: false,
            apps_scroll_x: 0.0,
            apps_max_scroll: 0.0,
            apps_clip_rc: UiRect::default(),
            sys_rc: UiRect::default(),
            media_rc: UiRect::default(),
            hover_app_id: None,
            pending_preview: None,
            drag_island: None,
            drag_active: false,
            suppress_next_click: false,
            capture_sent: false,
            hits: Vec::new(),
            islands: Vec::new(),
        }));

        let ptr = Rc::into_raw(Rc::clone(&inner));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
            let _ = SetTimer(Some(hwnd), TIMER_CLOCK, 15_000, None);
        }
        let win = Self { inner };
        win.set_visible(visible);
        win
    }

    pub fn hwnd_raw(&self) -> isize {
        self.inner.borrow().hwnd.0 as isize
    }

    pub fn set_visible(&self, vis: bool) {
        let mut inner = self.inner.borrow_mut();
        inner.visible = vis;
        unsafe {
            let _ = ShowWindow(inner.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if vis {
            inner.render();
        }
    }

    pub fn set_monitor_logical(&self, mon: LogicalRect) {
        self.inner.borrow_mut().mon_logical = mon;
    }

    pub fn set_bounds(&self, x_log: f64, y_log: f64, w_log: f64, h_log: f64, dpi_scale: f64) {
        let mut inner = self.inner.borrow_mut();
        let scale = dpi_scale.max(0.5);
        inner.scale = scale;
        inner.width_dip = w_log;
        inner.win_log_x = x_log as f32;
        inner.win_log_y = y_log as f32;
        inner.x_px = (x_log * scale).round() as i32;
        inner.y_px = (y_log * scale).round() as i32;
        inner.w_px = (w_log * scale).round().max(1.0) as i32;
        inner.h_px = (h_log * scale).round().max(1.0) as i32;
        unsafe {
            let _ = SetWindowPos(
                inner.hwnd,
                Some(HWND_TOPMOST),
                inner.x_px,
                inner.y_px,
                inner.w_px,
                inner.h_px,
                SWP_NOACTIVATE,
            );
        }
        if inner.visible {
            inner.render();
        }
    }

    pub fn set_dock_position(&self, pos: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.dock_position = pos.to_string();
        if inner.visible {
            inner.render();
        }
    }

    pub fn set_auto_hide_reveal(&self, revealed: bool) {
        let mut inner = self.inner.borrow_mut();
        if inner.auto_hidden_revealed != revealed {
            inner.auto_hidden_revealed = revealed;
            if inner.visible {
                inner.render();
            }
        }
    }

    pub fn on_pass_through_changed(&self, pass_through: bool) {
        if pass_through {
            let mut inner = self.inner.borrow_mut();
            if !inner.drag_active {
                inner.hover_pt = None;
                inner.last_hover_hit_idx = None;
                inner.hover_app_id = None;
                inner.pending_preview = None;
                if inner.lens_k_anim.go(Instant::now(), 0.0, tokens::RETREAT) {
                    inner.start_lens_timer();
                }
                if inner.visible {
                    inner.render();
                }
            }
        }
    }

    pub fn handle_event(&self, event: &BackendEvent) {
        let mut inner = self.inner.borrow_mut();
        let mut dirty = false;
        match event {
            BackendEvent::ConfigUpdated { config } => {
                inner.cfg = config.clone();
                inner.refresh_palette();
                inner.last_width_sent = 0.0;
                dirty = true;
            }
            BackendEvent::ActiveTheme { pack } => {
                let sa = inner.system.as_ref().map(|s| &s.accent);
                inner.pal = ThemePalette::from_vela_config(&inner.cfg, sa, pack.as_ref());
                dirty = true;
            }
            BackendEvent::System { data } => {
                inner.system = Some(data.clone());
                inner.refresh_palette();
                dirty = true;
            }
            BackendEvent::DockApps { apps } => {
                inner.apps = apps.clone();
                dirty = true;
            }
            BackendEvent::Media { data } => {
                inner.media = data.clone();
                dirty = true;
            }
            BackendEvent::Wallpapers { data } => {
                inner.wallpaper = Some(data.clone());
                dirty = true;
            }
            BackendEvent::Telemetry { data } => {
                inner.telemetry = Some(data.clone());
                dirty = true;
            }
            BackendEvent::Peripherals { data } => {
                inner.peripherals = data.clone();
                dirty = true;
            }
            BackendEvent::AiLimits { data } => {
                inner.ai_limits = data.clone();
                dirty = true;
            }
            BackendEvent::Weather { data } => {
                inner.weather = data.clone();
                dirty = true;
            }
            BackendEvent::GitHub { data } => {
                inner.github = data.clone();
                dirty = true;
            }
            BackendEvent::ScreenTime { data } => {
                inner.screen_time = data.clone();
                dirty = true;
            }
            BackendEvent::BackgroundApps { apps } => {
                inner.bg_apps = apps.clone();
                dirty = true;
            }
            BackendEvent::Keyboard { data } => {
                inner.keyboard = Some(data.clone());
                dirty = true;
            }
            BackendEvent::Wifi { data } => {
                inner.wifi = Some(data.clone());
                dirty = true;
            }
            BackendEvent::Audio { data } => {
                inner.audio_vol = data.master_volume;
                inner.audio_muted = data.master_muted;
                dirty = true;
            }
            BackendEvent::AudioLevel {
                master_volume,
                master_muted,
            } => {
                inner.audio_vol = *master_volume;
                inner.audio_muted = *master_muted;
                dirty = true;
            }
            BackendEvent::PillAlert { alert } => {
                let ttl = alert.ttl_secs.clamp(4, 20) as u64;
                inner.active_alert = Some(alert.clone());
                inner.alert_expires = Some(Instant::now() + std::time::Duration::from_secs(ttl));
                dirty = true;
            }
            BackendEvent::PillAlertDismiss { id } => {
                if inner.active_alert.as_ref().map(|a| &a.id) == Some(id) {
                    inner.active_alert = None;
                    inner.alert_expires = None;
                    dirty = true;
                }
            }
            BackendEvent::FlyoutPanel { panel, .. } => {
                let next_open = panel == "start";
                if inner.start_open != next_open {
                    inner.start_open = next_open;
                    let target = if next_open { 90.0 } else { 0.0 };
                    if inner.start_angle_anim.go(Instant::now(), target, tokens::PANEL) {
                        inner.start_lens_timer();
                    }
                    dirty = true;
                }
            }
            _ => {}
        }
        if dirty && inner.visible {
            inner.render();
        }
    }
}

impl Drop for NativeDockWindow {
    fn drop(&mut self) {
        let hwnd = self.inner.borrow().hwnd;
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_LENS);
            let _ = KillTimer(Some(hwnd), TIMER_PREVIEW);
            let _ = KillTimer(Some(hwnd), TIMER_CLOCK);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<DockInner>;
            let _ = DestroyWindow(hwnd);
            if !ptr.is_null() {
                drop(Rc::from_raw(ptr));
            }
        }
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn show_context_menu(hwnd: HWND, req: &CtxMenuRequest, proxy: &EventLoopProxy<AppEvent>, dock_idx: usize) {
    let send = |cmd: FrontendCommand| {
        let _ = proxy.send_event(AppEvent::Ipc {
            dock_idx: Some(dock_idx),
            cmd,
        });
    };
    send(FrontendCommand::SetDockCapture { active: true });
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let Ok(menu) = CreatePopupMenu() else {
            send(FrontendCommand::SetDockCapture { active: false });
            return;
        };
        match req {
            CtxMenuRequest::App(app) => {
                let s_new = to_wide_null("Mở cửa sổ mới");
                let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(s_new.as_ptr()));
                let pin_lbl = if app.pinned { "Bỏ ghim khỏi Dock" } else { "Ghim vào Dock" };
                let s_pin = to_wide_null(pin_lbl);
                let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(s_pin.as_ptr()));
                if app.running && app.primary_hwnd.is_some() {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let s_cls = to_wide_null("Đóng cửa sổ");
                    let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(s_cls.as_ptr()));
                }
                let cmd = TrackPopupMenuEx(menu, (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0, pt.x, pt.y, hwnd, None);
                let _ = DestroyMenu(menu);
                send(FrontendCommand::SetDockCapture { active: false });
                match cmd.0 {
                    1 => send(FrontendCommand::LaunchNewWindow {
                        exe_path: app.exe_path.clone(),
                        args: app.args.clone(),
                    }),
                    2 => send(FrontendCommand::TogglePinApp {
                        app: PinnedApp {
                            id: app.id.clone(),
                            name: app.name.clone(),
                            path: app.exe_path.clone(),
                            args: app.args.clone(),
                        },
                    }),
                    3 => {
                        if let Some(h) = app.primary_hwnd {
                            send(FrontendCommand::CloseWindow { hwnd: h });
                        }
                    }
                    _ => {}
                }
            }
            CtxMenuRequest::PinnedTray(app) => {
                let s_open = to_wide_null("Mở");
                let s_unpin = to_wide_null("Bỏ ghim");
                let s_kill = to_wide_null("Đóng tiến trình");
                let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(s_open.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(s_unpin.as_ptr()));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(s_kill.as_ptr()));
                let cmd = TrackPopupMenuEx(menu, (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0, pt.x, pt.y, hwnd, None);
                let _ = DestroyMenu(menu);
                send(FrontendCommand::SetDockCapture { active: false });
                match cmd.0 {
                    1 => send(FrontendCommand::OpenBackgroundApp {
                        exe_path: app.exe_path.clone(),
                        pid: app.pid,
                    }),
                    2 => {
                        let key = app
                            .exe_path
                            .rsplit(['\\', '/'])
                            .next()
                            .unwrap_or("")
                            .to_lowercase();
                        send(FrontendCommand::TogglePinTrayApp { exe_key: key });
                    }
                    3 => send(FrontendCommand::TerminateBackgroundApp { pid: app.pid }),
                    _ => {}
                }
            }
        }
    }
}

unsafe extern "system" fn dock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<DockInner>;
    if !ptr.is_null() {
        let cell = &*ptr;
        match msg {
            WM_MOUSEMOVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_mouse_move(x, y);
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    inner.handle_mouse_leave();
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_lbutton_down(x, y);
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_lbutton_up(x, y);
                }
                return LRESULT(0);
            }
            WM_MBUTTONDOWN => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_mbutton_down(x, y);
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let menu_info = if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner
                        .prepare_rbutton_menu(x, y)
                        .map(|req| (req, inner.proxy.clone(), inner.dock_idx))
                } else {
                    None
                };
                // Borrow released before synchronous modal TrackPopupMenuEx!
                if let Some((req, proxy, idx)) = menu_info {
                    show_context_menu(hwnd, &req, &proxy, idx);
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let delta = ((wp.0 >> 16) & 0xFFFF) as i16;
                    let mut pt = POINT {
                        x: (lp.0 & 0xFFFF) as i16 as i32,
                        y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                    };
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                    inner.handle_wheel(pt.x, pt.y, delta);
                }
                return LRESULT(0);
            }
            WM_TIMER => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    inner.handle_timer(wp.0);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
