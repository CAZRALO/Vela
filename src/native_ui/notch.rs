// Native Win32 + Direct2D Dynamic Top Notch (replaces notch WebView2)
use crate::config::AppConfig;
use crate::ipc::{
    AiLimitsSnapshot, BackendEvent, CalendarSnapshot, FrontendCommand, MediaSnapshot,
    PeripheralsSnapshot, PillAlert, SystemState, TelemetrySnapshot, ThemePack,
};
use crate::native_ui::d2d::{D2DContext, ImageCache, LayeredSurface};
use crate::native_ui::theme::{RgbColor, ThemePalette};
use crate::native_ui::to_wide_null;
use crate::native_ui::ui_kit::{
    device_glyph, draw_bitmap_rounded_cover, draw_button, draw_glass_shell, draw_icon,
    draw_icon_button, draw_pill_badge, draw_progress_bar, draw_round_rect, draw_text, fill_ellipse,
    fill_round_rect, fmt_cpu_freq, fmt_speed, fmt_time, UiRect,
};
use crate::windows_ui::{notch_dimensions, AppEvent, MonitorGeom};
use chrono::{Datelike, Local};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, KillTimer, LoadCursorW,
    RegisterClassW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WM_LBUTTONDOWN,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_TIMER,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_DWELL: usize = 1;
const TIMER_HIDE: usize = 2;
const TIMER_ALERT: usize = 3;
const TIMER_POMODORO: usize = 4;

const DWELL_MS: u64 = 550;

#[derive(Clone)]
enum NotchAction {
    Expand,
    Collapse,
    ToggleDark,
    PrevPage,
    NextPage,
    SetPage(usize),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek(UiRect),
    OpenFlyout(&'static str, Option<&'static str>),
    FocusToggle,
    FocusReset,
    CopyOtp(String, String),
    OpenAlertFile(String),
    StashScreenshot(String, Option<String>),
    DismissAlert(String),
}

struct NotchInner {
    hwnd: HWND,
    proxy: EventLoopProxy<AppEvent>,
    d2d: Rc<D2DContext>,
    surface: LayeredSurface,
    img_cache: ImageCache,
    pal: ThemePalette,
    cfg: AppConfig,
    system: Option<SystemState>,
    active_pack: Option<ThemePack>,
    media: MediaSnapshot,
    telemetry: Option<TelemetrySnapshot>,
    calendar: Option<CalendarSnapshot>,
    peripherals: PeripheralsSnapshot,
    ai_limits: AiLimitsSnapshot,
    active_alert: Option<PillAlert>,
    alerts_history: Vec<PillAlert>,

    state: String, // "hidden" | "peek" | "alert" | "expanded"
    page: usize,
    visible: bool,
    mouse_inside: bool,
    hover_pt: Option<(f32, f32)>,
    last_hover_hit_idx: Option<usize>,
    last_resize_at: Instant,
    dwell_started: Option<Instant>,
    alert_started: Option<(Instant, u32)>,
    alert_paused_remaining_ms: Option<u32>,

    focus_left_secs: u32,
    focus_running: bool,

    x_px: i32,
    y_px: i32,
    w_px: i32,
    h_px: i32,
    scale: f64,
    target_mon: MonitorGeom,
    hits: Vec<(UiRect, NotchAction)>,
}

impl NotchInner {
    fn rest_state(&self) -> &'static str {
        if self.cfg.notch_auto_hide {
            "hidden"
        } else {
            "peek"
        }
    }

    fn refresh_palette(&mut self) {
        let sa = self.system.as_ref().map(|s| &s.accent);
        self.pal = ThemePalette::from_vela_config(&self.cfg, sa, self.active_pack.as_ref());
    }

    fn compute_geom(&mut self) {
        let mon = &self.target_mon;
        let (w, h) = notch_dimensions(&self.state);
        let scale = ((mon.physical.right - mon.physical.left) as f64 / mon.logical.w.max(1.0)).max(0.5);
        self.scale = scale;
        self.w_px = (w * scale).round().max(1.0) as i32;
        self.h_px = (h * scale).round().max(1.0) as i32;
        self.x_px = mon.physical.left + ((mon.physical.right - mon.physical.left) - self.w_px) / 2;
        self.y_px = mon.physical.top;
    }

    fn apply_state(&mut self, next: &str, notify_shell: bool) {
        let normalized = match next {
            "peek" => "peek",
            "alert" => "alert",
            "expanded" => "expanded",
            _ => "hidden",
        };
        if self.state == normalized {
            return;
        }
        if normalized != "peek" {
            self.dwell_started = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DWELL);
            }
        }
        self.state = normalized.to_string();
        self.last_resize_at = Instant::now();
        self.compute_geom();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.x_px,
                self.y_px,
                self.w_px,
                self.h_px,
                SWP_NOACTIVATE,
            );
        }
        if notify_shell {
            let _ = self.proxy.send_event(AppEvent::Ipc {
                dock_idx: None,
                cmd: FrontendCommand::SetNotchState {
                    state: normalized.to_string(),
                },
            });
        }
        self.render();
    }

    fn start_dwell(&mut self) {
        self.dwell_started = Some(Instant::now());
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_DWELL, 50, None);
        }
        self.render();
    }

    fn stop_dwell(&mut self) {
        self.dwell_started = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_DWELL);
        }
    }

    fn cancel_hide(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_HIDE);
        }
    }

    fn schedule_hide(&mut self, delay_ms: u32) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_HIDE, delay_ms, None);
        }
    }

    fn show_alert(&mut self, alert: PillAlert) {
        self.cancel_hide();
        self.stop_dwell();
        let ttl = alert.ttl_secs.clamp(4, 30);
        self.active_alert = Some(alert);
        self.alert_started = Some((Instant::now(), ttl * 1000));
        self.alert_paused_remaining_ms = None;
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_ALERT, 100, None);
        }
        if self.state != "expanded" {
            self.apply_state("alert", true);
        } else {
            self.render();
        }
    }

    fn dismiss_alert(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ALERT);
        }
        self.active_alert = None;
        self.alert_started = None;
        self.alert_paused_remaining_ms = None;
        if self.state == "alert" {
            let rest = self.rest_state();
            self.apply_state(rest, true);
        } else {
            self.render();
        }
    }

    fn render(&mut self) {
        if !self.visible || self.w_px <= 0 || self.h_px <= 0 {
            return;
        }
        let state = self.state.clone();
        let pal = self.pal;
        let is_dark = pal.is_dark;
        let hover = self.hover_pt;
        let cfg = self.cfg.clone();
        let media = self.media.clone();
        let tel = self.telemetry.clone();
        let cal = self.calendar.clone();
        let periph = self.peripherals.clone();
        let ai = self.ai_limits.clone();
        let active_alert = self.active_alert.clone();
        let alerts_history = self.alerts_history.clone();
        let page = self.page;
        let focus_left = self.focus_left_secs;
        let focus_running = self.focus_running;
        let dwell_frac = self
            .dwell_started
            .map(|t| (t.elapsed().as_millis() as f32 / DWELL_MS as f32).clamp(0.0, 1.0));
        let alert_frac = self
            .alert_started
            .map(|(t, ttl_ms)| (1.0 - t.elapsed().as_millis() as f32 / ttl_ms.max(1) as f32).clamp(0.0, 1.0));

        let mut new_hits: Vec<(UiRect, NotchAction)> = Vec::new();
        let d2d = Rc::clone(&self.d2d);
        let img_cache = &mut self.img_cache;

        self.surface.render_and_present_gen(
            d2d.as_ref(),
            self.hwnd,
            self.x_px,
            self.y_px,
            self.w_px,
            self.h_px,
            self.scale,
            255,
            |rt, w, h, rt_gen| {
                let is_hov = |r: UiRect| hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
                // Top-attached notch surface (hue-tinted Smooth glass)
                let notch_bg = pal.solid.with_alpha(0.94);
                let notch_top = pal.glass_top.with_alpha(0.92);
                let notch_bot = pal.glass_bottom.with_alpha(0.96);
                let notch_border = pal.rim_top;
                let notch_fg = RgbColor::rgb_hex(0xF6F6F8);
                let notch_muted = RgbColor::rgba(255, 255, 255, 168);
                let n_pal = ThemePalette {
                    is_dark: true,
                    glass_bg: notch_bg,
                    glass_top: if is_dark { notch_top } else { RgbColor::rgba(20, 22, 30, 236) },
                    glass_bottom: if is_dark { notch_bot } else { RgbColor::rgba(14, 15, 22, 245) },
                    glass_border: notch_border,
                    text_primary: notch_fg,
                    text_secondary: RgbColor::rgba(255, 255, 255, 185),
                    text_muted: notch_muted,
                    card_surface: RgbColor::rgba(255, 255, 255, 17),
                    card_surface_hover: RgbColor::rgba(255, 255, 255, 28),
                    card_border: RgbColor::rgba(255, 255, 255, 0),
                    control_subtle: RgbColor::rgba(255, 255, 255, 28),
                    control_hover: RgbColor::rgba(255, 255, 255, 42),
                    progress_track: RgbColor::rgba(255, 255, 255, 34),
                    ..pal
                };

                match state.as_str() {
                    "hidden" => {
                        let grip = UiRect::new((w - 64.0) * 0.5, 2.0, 64.0, 4.0);
                        fill_round_rect(rt, grip, 2.0, RgbColor::rgba(255, 255, 255, 120));
                        new_hits.push((UiRect::new(0.0, 0.0, w, h), NotchAction::Expand));
                    }
                    "peek" => {
                        let body = UiRect::new(6.0, -14.0, w - 12.0, h + 10.0);
                        draw_glass_shell(rt, body, 16.0, &n_pal);

                        let playing = media.has_media && media.status == "playing";
                        let dot_col = if playing { n_pal.ok } else { n_pal.accent };
                        fill_ellipse(rt, 22.0, h * 0.5 - 1.0, 4.0, dot_col);

                        if cfg.hardware.show_in_notch {
                            if let Some(ref t) = tel {
                                let down = format!("↓{}", fmt_speed(t.net_down_bps));
                                let up = format!("↑{}", fmt_speed(t.net_up_bps));
                                let mut cpu_parts = vec![format!("C {}%", t.cpu_pct.round() as i32)];
                                if let Some(mhz) = t.cpu_freq_mhz {
                                    cpu_parts.push(fmt_cpu_freq(mhz, true));
                                }
                                if cfg.hardware.show_temps {
                                    if let Some(ct) = t.cpu_temp_c {
                                        cpu_parts.push(format!("{}°", ct.round() as i32));
                                    }
                                }
                                let cpu = cpu_parts.join(" ");
                                let gpu = t
                                    .gpu_pct
                                    .map(|g| {
                                        if cfg.hardware.show_temps {
                                            if let Some(gt) = t.gpu_temp_c {
                                                return format!("G {}% {}°", g.round() as i32, gt.round() as i32);
                                            }
                                        }
                                        format!("G {}%", g.round() as i32)
                                    })
                                    .unwrap_or_default();

                                let x0 = 38.0;
                                let mut cx = x0;
                                for (txt, col, mw) in [
                                    (down.as_str(), n_pal.info, 56.0),
                                    (up.as_str(), n_pal.rose, 56.0),
                                    (cpu.as_str(), notch_fg, 124.0),
                                    (gpu.as_str(), n_pal.purple, 90.0),
                                ] {
                                    if txt.is_empty() {
                                        continue;
                                    }
                                    draw_text(
                                        rt,
                                        &d2d,
                                        txt,
                                        UiRect::new(cx, 2.0, mw, h - 8.0),
                                        11.0,
                                        600,
                                        col,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                    cx += mw + 4.0;
                                }
                            } else {
                                draw_text(
                                    rt,
                                    &d2d,
                                    "Vela",
                                    UiRect::new(38.0, 2.0, w - 56.0, h - 8.0),
                                    11.0,
                                    600,
                                    notch_muted,
                                    DWRITE_TEXT_ALIGNMENT_CENTER,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                            }
                        } else if media.has_media {
                            let label = format!("{} — {}", media.title, media.artist);
                            draw_text(
                                rt,
                                &d2d,
                                &label,
                                UiRect::new(36.0, 2.0, w - 52.0, h - 8.0),
                                11.0,
                                600,
                                notch_fg,
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                false,
                            );
                        }

                        if let Some(df) = dwell_frac {
                            let bar = UiRect::new(22.0, h - 7.0, w - 44.0, 2.5);
                            draw_progress_bar(rt, bar, df, n_pal.accent, RgbColor::rgba(255, 255, 255, 28));
                        }
                        new_hits.push((UiRect::new(0.0, 0.0, w, h), NotchAction::Expand));
                    }
                    "alert" => {
                        let body = UiRect::new(6.0, -18.0, w - 12.0, h + 12.0);
                        draw_glass_shell(rt, body, 20.0, &n_pal);
                        if matches!(active_alert.as_ref().map(|a| a.kind.as_str()), Some("otp" | "screenshot")) {
                            let accent_b = match active_alert.as_ref().map(|a| a.kind.as_str()) {
                                Some("otp") => n_pal.warn,
                                _ => n_pal.info,
                            };
                            draw_round_rect(rt, body, 20.0, accent_b.with_alpha(0.55), 1.2);
                        }

                        if let Some(alert) = active_alert {
                            let badge_rc = UiRect::new(20.0, 18.0, 44.0, 44.0);
                            if alert.kind == "screenshot" {
                                if let Some(uri) = alert.thumb_data_uri.as_deref() {
                                    if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                        draw_bitmap_rounded_cover(
                                            rt,
                                            &d2d,
                                            &bmp,
                                            iw_f,
                                            ih_f,
                                            badge_rc,
                                            10.0,
                                        );
                                    }
                                } else {
                                    fill_round_rect(rt, badge_rc, 10.0, n_pal.info.with_alpha(0.22));
                                    draw_icon(rt, &d2d, "\u{E722}", badge_rc, 18.0, n_pal.info);
                                }
                            } else if alert.kind == "otp" {
                                fill_round_rect(rt, badge_rc, 10.0, n_pal.warn.with_alpha(0.22));
                                draw_icon(rt, &d2d, "\u{E8D7}", badge_rc, 18.0, n_pal.warn);
                            } else {
                                fill_round_rect(rt, badge_rc, 10.0, n_pal.accent.with_alpha(0.22));
                                draw_icon(rt, &d2d, "\u{EA8F}", badge_rc, 18.0, n_pal.accent);
                            }

                            let close_rc = UiRect::new(w - 42.0, 26.0, 26.0, 26.0);
                            draw_icon_button(rt, &d2d, close_rc, "\u{E8BB}", &n_pal, is_hov(close_rc), false);
                            new_hits.push((close_rc, NotchAction::DismissAlert(alert.id.clone())));

                            let mut meta_right = close_rc.x - 8.0;
                            if alert.kind == "otp" {
                                if let Some(code) = alert.otp_code.clone() {
                                    let btn = UiRect::new(meta_right - 74.0, 26.0, 74.0, 26.0);
                                    draw_button(rt, &d2d, btn, "Copy", &n_pal, true, is_hov(btn));
                                    new_hits.push((btn, NotchAction::CopyOtp(code.clone(), alert.id.clone())));
                                    meta_right = btn.x - 8.0;

                                    draw_text(
                                        rt,
                                        &d2d,
                                        &format!("{} · {}", alert.app_name, alert.timestamp),
                                        UiRect::new(74.0, 14.0, meta_right - 74.0, 16.0),
                                        10.5,
                                        600,
                                        notch_muted,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                    draw_text(
                                        rt,
                                        &d2d,
                                        &code,
                                        UiRect::new(74.0, 30.0, meta_right - 74.0, 34.0),
                                        22.0,
                                        700,
                                        n_pal.warn,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                }
                            } else {
                                if alert.kind == "screenshot" {
                                    if let Some(fp) = alert.file_path.clone() {
                                        let sb = UiRect::new(meta_right - 52.0, 26.0, 52.0, 26.0);
                                        draw_button(rt, &d2d, sb, "Stash", &n_pal, false, is_hov(sb));
                                        new_hits.push((
                                            sb,
                                            NotchAction::StashScreenshot(fp.clone(), alert.thumb_data_uri.clone()),
                                        ));
                                        let ob = UiRect::new(sb.x - 48.0, 26.0, 44.0, 26.0);
                                        draw_button(rt, &d2d, ob, "Mở", &n_pal, true, is_hov(ob));
                                        new_hits.push((ob, NotchAction::OpenAlertFile(fp)));
                                        meta_right = ob.x - 8.0;
                                    }
                                }
                                let meta_w = (meta_right - 74.0).max(40.0);
                                draw_text(
                                    rt,
                                    &d2d,
                                    &format!("{} · {}", alert.app_name, alert.timestamp),
                                    UiRect::new(74.0, 14.0, meta_w, 15.0),
                                    10.0,
                                    600,
                                    notch_muted,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    &alert.title,
                                    UiRect::new(74.0, 29.0, meta_w, 18.0),
                                    12.5,
                                    700,
                                    notch_fg,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    &alert.body,
                                    UiRect::new(74.0, 47.0, meta_w, 16.0),
                                    11.0,
                                    400,
                                    n_pal.text_secondary,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                            }
                        }

                        if let Some(af) = alert_frac {
                            let bar = UiRect::new(22.0, h - 12.0, w - 44.0, 3.0);
                            draw_progress_bar(rt, bar, af, n_pal.accent, RgbColor::rgba(255, 255, 255, 24));
                        }
                    }
                    "expanded" => {
                        let body = UiRect::new(6.0, -22.0, w - 12.0, h + 16.0);
                        draw_glass_shell(rt, body, 22.0, &n_pal);

                        // Header
                        let hdr_rc = UiRect::new(18.0, 10.0, w - 36.0, 32.0);
                        let name = if cfg.greeting_name.trim().is_empty() {
                            "Bạn"
                        } else {
                            cfg.greeting_name.trim()
                        };
                        let av_rc = UiRect::new(20.0, 13.0, 26.0, 26.0);
                        fill_ellipse(rt, av_rc.x + 13.0, av_rc.y + 13.0, 13.0, n_pal.accent.with_alpha(0.28));
                        let initial = name.chars().next().unwrap_or('V').to_uppercase().to_string();
                        draw_text(
                            rt,
                            &d2d,
                            &initial,
                            av_rc,
                            12.0,
                            700,
                            n_pal.accent,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            false,
                        );
                        let now = Local::now();
                        let days = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
                        let wd = now.weekday().num_days_from_sunday() as usize;
                        let greet = format!("Xin chào, {name}  ·  {}, {} thg {}", days[wd], now.day(), now.month());
                        draw_text(
                            rt,
                            &d2d,
                            &greet,
                            UiRect::new(54.0, 13.0, w - 110.0, 26.0),
                            12.0,
                            600,
                            notch_fg,
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            false,
                        );
                        let theme_btn = UiRect::new(w - 48.0, 13.0, 26.0, 26.0);
                        draw_icon_button(rt, &d2d, theme_btn, "\u{E706}", &n_pal, is_hov(theme_btn), false);
                        new_hits.push((theme_btn, NotchAction::ToggleDark));
                        new_hits.push((hdr_rc, NotchAction::Collapse));

                        // Carousel arrows
                        let prev_rc = UiRect::new(14.0, 88.0, 24.0, 44.0);
                        let next_rc = UiRect::new(w - 38.0, 88.0, 24.0, 44.0);
                        draw_icon_button(rt, &d2d, prev_rc, "\u{E76B}", &n_pal, is_hov(prev_rc), false);
                        draw_icon_button(rt, &d2d, next_rc, "\u{E76C}", &n_pal, is_hov(next_rc), false);
                        new_hits.push((prev_rc, NotchAction::PrevPage));
                        new_hits.push((next_rc, NotchAction::NextPage));

                        let content = UiRect::new(46.0, 48.0, w - 92.0, h - 82.0);
                        match page {
                            0 => {
                                // Media page
                                let art_rc = UiRect::new(content.x, content.y + 8.0, 96.0, 96.0);
                                fill_round_rect(rt, art_rc, 14.0, n_pal.card_surface);
                                if let Some(uri) = media.thumbnail_data_uri.as_deref() {
                                    if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                                        draw_bitmap_rounded_cover(
                                            rt,
                                            &d2d,
                                            &bmp,
                                            iw_f,
                                            ih_f,
                                            art_rc,
                                            14.0,
                                        );
                                    }
                                } else {
                                    draw_icon(rt, &d2d, "\u{E8D6}", art_rc, 28.0, notch_muted);
                                }

                                let mx = art_rc.x + art_rc.w + 14.0;
                                let mw = (content.x + content.w - mx).max(40.0);
                                let title = if media.has_media {
                                    media.title.as_str()
                                } else {
                                    "Chưa có nhạc đang phát"
                                };
                                let sub = if media.has_media {
                                    if media.artist.is_empty() {
                                        media.app_id.as_str()
                                    } else {
                                        media.artist.as_str()
                                    }
                                } else {
                                    "Mở Spotify, YouTube hoặc nhạc bất kỳ"
                                };
                                draw_text(
                                    rt,
                                    &d2d,
                                    title,
                                    UiRect::new(mx, content.y + 10.0, mw, 22.0),
                                    14.0,
                                    700,
                                    notch_fg,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    sub,
                                    UiRect::new(mx, content.y + 32.0, mw, 18.0),
                                    11.5,
                                    400,
                                    notch_muted,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );

                                let pct = if media.duration_secs > 0.0 {
                                    (media.position_secs / media.duration_secs).clamp(0.0, 1.0) as f32
                                } else {
                                    0.0
                                };
                                let seek_hit = UiRect::new(mx, content.y + 52.0, (mw - 86.0).max(40.0), 18.0);
                                let seek_bar = UiRect::new(seek_hit.x, seek_hit.y + 7.0, seek_hit.w, 4.0);
                                draw_progress_bar(rt, seek_bar, pct, n_pal.accent, n_pal.progress_track);
                                new_hits.push((seek_hit, NotchAction::MediaSeek(seek_hit)));

                                let time_lbl = format!(
                                    "{} / {}",
                                    fmt_time(media.position_secs),
                                    fmt_time(media.duration_secs)
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    &time_lbl,
                                    UiRect::new(seek_hit.x + seek_hit.w + 6.0, content.y + 52.0, 80.0, 18.0),
                                    10.0,
                                    500,
                                    notch_muted,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );

                                let by = content.y + 76.0;
                                let b_prev = UiRect::new(mx, by, 32.0, 30.0);
                                let b_play = UiRect::new(mx + 38.0, by, 34.0, 30.0);
                                let b_next = UiRect::new(mx + 78.0, by, 32.0, 30.0);
                                draw_icon_button(rt, &d2d, b_prev, "\u{E892}", &n_pal, is_hov(b_prev), false);
                                draw_icon_button(
                                    rt,
                                    &d2d,
                                    b_play,
                                    if media.status == "playing" {
                                        "\u{E769}"
                                    } else {
                                        "\u{E768}"
                                    },
                                    &n_pal,
                                    is_hov(b_play),
                                    true,
                                );
                                draw_icon_button(rt, &d2d, b_next, "\u{E893}", &n_pal, is_hov(b_next), false);
                                new_hits.push((b_prev, NotchAction::MediaPrev));
                                new_hits.push((b_play, NotchAction::MediaPlayPause));
                                new_hits.push((b_next, NotchAction::MediaNext));

                                let b_cal = UiRect::new(mx + mw - 32.0, by, 32.0, 30.0);
                                let b_hw = UiRect::new(b_cal.x - 38.0, by, 32.0, 30.0);
                                draw_icon_button(rt, &d2d, b_hw, "\u{E950}", &n_pal, is_hov(b_hw), false);
                                draw_icon_button(rt, &d2d, b_cal, "\u{E787}", &n_pal, is_hov(b_cal), false);
                                new_hits.push((b_hw, NotchAction::OpenFlyout("hardware", Some("center"))));
                                new_hits.push((b_cal, NotchAction::OpenFlyout("calendar", Some("right"))));
                            }
                            1 => {
                                // Hardware 3x2 grid
                                let gap = 8.0;
                                let cw = (content.w - gap * 2.0) / 3.0;
                                let ch = (content.h - gap) / 2.0;
                                let t = tel.as_ref();
                                let cpu_lbl = t
                                    .and_then(|x| x.cpu_freq_mhz)
                                    .map(|m| format!("CPU · {}", fmt_cpu_freq(m, false)))
                                    .unwrap_or_else(|| "CPU".to_string());
                                let stats = [
                                    (
                                        "DOWNLOAD".to_string(),
                                        t.map(|x| format!("{}/s", fmt_speed(x.net_down_bps))).unwrap_or_else(|| "--".into()),
                                        n_pal.info,
                                    ),
                                    (
                                        "UPLOAD".to_string(),
                                        t.map(|x| format!("{}/s", fmt_speed(x.net_up_bps))).unwrap_or_else(|| "--".into()),
                                        n_pal.rose,
                                    ),
                                    (
                                        cpu_lbl,
                                        t.map(|x| {
                                            if cfg.hardware.show_temps {
                                                if let Some(c) = x.cpu_temp_c {
                                                    return format!("{}% · {}°C", x.cpu_pct.round() as i32, c.round() as i32);
                                                }
                                            }
                                            format!("{}%", x.cpu_pct.round() as i32)
                                        })
                                        .unwrap_or_else(|| "--".into()),
                                        notch_fg,
                                    ),
                                    (
                                        "RAM".to_string(),
                                        t.map(|x| format!("{}% · {:.1}G", x.ram_pct.round() as i32, x.ram_used_gb))
                                            .unwrap_or_else(|| "--".into()),
                                        notch_fg,
                                    ),
                                    (
                                        "GPU".to_string(),
                                        t.and_then(|x| x.gpu_pct)
                                            .map(|g| {
                                                if cfg.hardware.show_temps {
                                                    if let Some(gt) = t.and_then(|x| x.gpu_temp_c) {
                                                        return format!("{}% · {}°C", g.round() as i32, gt.round() as i32);
                                                    }
                                                }
                                                format!("{}%", g.round() as i32)
                                            })
                                            .unwrap_or_else(|| "--".into()),
                                        n_pal.purple,
                                    ),
                                    (
                                        "VRAM".to_string(),
                                        t.and_then(|x| x.gpu_vram_used_mb)
                                            .map(|m| format!("{:.1} GB", m as f32 / 1024.0))
                                            .unwrap_or_else(|| "--".into()),
                                        notch_fg,
                                    ),
                                ];
                                for (i, (lbl, val, col)) in stats.iter().enumerate() {
                                    let r = i / 3;
                                    let c = i % 3;
                                    let rc = UiRect::new(
                                        content.x + c as f32 * (cw + gap),
                                        content.y + 4.0 + r as f32 * (ch + gap),
                                        cw,
                                        ch - 4.0,
                                    );
                                    fill_round_rect(rt, rc, 10.0, n_pal.card_surface);
                                    draw_round_rect(rt, rc, 10.0, n_pal.card_border, 1.0);
                                    draw_text(
                                        rt,
                                        &d2d,
                                        lbl.as_str(),
                                        UiRect::new(rc.x + 10.0, rc.y + 8.0, rc.w - 20.0, 14.0),
                                        9.5,
                                        700,
                                        notch_muted,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                    draw_text(
                                        rt,
                                        &d2d,
                                        val,
                                        UiRect::new(rc.x + 10.0, rc.y + 24.0, rc.w - 20.0, rc.h - 30.0),
                                        14.5,
                                        700,
                                        *col,
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                }
                            }
                            2 => {
                                // Pomodoro Focus page
                                let card = UiRect::new(content.x, content.y + 6.0, content.w, content.h - 12.0);
                                fill_round_rect(rt, card, 14.0, n_pal.card_surface);
                                draw_round_rect(rt, card, 14.0, n_pal.card_border, 1.0);
                                draw_text(
                                    rt,
                                    &d2d,
                                    "POMODORO FOCUS",
                                    UiRect::new(card.x + 18.0, card.y + 14.0, 220.0, 16.0),
                                    10.0,
                                    700,
                                    n_pal.accent,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                draw_text(
                                    rt,
                                    &d2d,
                                    &fmt_time(focus_left as f64),
                                    UiRect::new(card.x + 18.0, card.y + 30.0, 180.0, 46.0),
                                    34.0,
                                    700,
                                    notch_fg,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                let today_iso = Local::now().format("%Y-%m-%d").to_string();
                                let next_ev = cal
                                    .as_ref()
                                    .and_then(|c| c.events.iter().find(|e| e.date >= today_iso))
                                    .map(|e| format!("{} · {}", if e.time.is_empty() { "Cả ngày" } else { &e.time }, e.title))
                                    .unwrap_or_else(|| "Không có lịch sắp tới".to_string());
                                draw_text(
                                    rt,
                                    &d2d,
                                    &next_ev,
                                    UiRect::new(card.x + 18.0, card.y + card.h - 28.0, card.w - 150.0, 18.0),
                                    11.0,
                                    400,
                                    notch_muted,
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                    false,
                                );
                                let b_tog = UiRect::new(card.x + card.w - 118.0, card.y + 22.0, 100.0, 30.0);
                                let b_rst = UiRect::new(card.x + card.w - 118.0, card.y + 60.0, 100.0, 28.0);
                                draw_button(
                                    rt,
                                    &d2d,
                                    b_tog,
                                    if focus_running { "Tạm dừng" } else { "Bắt đầu" },
                                    &n_pal,
                                    true,
                                    is_hov(b_tog),
                                );
                                draw_button(rt, &d2d, b_rst, "Đặt lại", &n_pal, false, is_hov(b_rst));
                                new_hits.push((b_tog, NotchAction::FocusToggle));
                                new_hits.push((b_rst, NotchAction::FocusReset));
                            }
                            3 => {
                                // Alerts Feed
                                if alerts_history.is_empty() {
                                    draw_text(
                                        rt,
                                        &d2d,
                                        "Chưa có thông báo mới",
                                        content,
                                        12.0,
                                        500,
                                        notch_muted,
                                        DWRITE_TEXT_ALIGNMENT_CENTER,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                } else {
                                    let row_h = 34.0;
                                    for (i, a) in alerts_history.iter().take(3).enumerate() {
                                        let rc = UiRect::new(
                                            content.x,
                                            content.y + 4.0 + i as f32 * (row_h + 6.0),
                                            content.w,
                                            row_h,
                                        );
                                        fill_round_rect(rt, rc, 9.0, n_pal.card_surface);
                                        draw_round_rect(rt, rc, 9.0, n_pal.card_border, 1.0);
                                        let mut right = rc.x + rc.w - 6.0;
                                        if a.kind == "otp" {
                                            if let Some(code) = a.otp_code.clone() {
                                                let btn = UiRect::new(right - 52.0, rc.y + 6.0, 52.0, 22.0);
                                                draw_button(rt, &d2d, btn, "Copy", &n_pal, true, is_hov(btn));
                                                new_hits.push((btn, NotchAction::CopyOtp(code, a.id.clone())));
                                                right = btn.x - 6.0;
                                            }
                                        } else if a.kind == "screenshot" {
                                            if let Some(fp) = a.file_path.clone() {
                                                let btn = UiRect::new(right - 44.0, rc.y + 6.0, 44.0, 22.0);
                                                draw_button(rt, &d2d, btn, "Mở", &n_pal, false, is_hov(btn));
                                                new_hits.push((btn, NotchAction::OpenAlertFile(fp)));
                                                right = btn.x - 6.0;
                                            }
                                        }
                                        let t_w = (right - rc.x - 10.0).max(40.0);
                                        let line = if a.kind == "otp" {
                                            format!("{} · {}", a.otp_code.as_deref().unwrap_or(""), a.app_name)
                                        } else {
                                            format!("{} · {}", a.title, a.app_name)
                                        };
                                        draw_text(
                                            rt,
                                            &d2d,
                                            &line,
                                            UiRect::new(rc.x + 10.0, rc.y, t_w, rc.h),
                                            11.5,
                                            600,
                                            notch_fg,
                                            DWRITE_TEXT_ALIGNMENT_LEADING,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                    }
                                }
                            }
                            _ => {
                                // Peripherals & AI Quotas
                                let conn: Vec<_> = periph.devices.iter().filter(|d| d.connected).take(4).collect();
                                let gap = 8.0;
                                let cw = (content.w - gap) / 2.0;
                                if conn.is_empty() {
                                    draw_text(
                                        rt,
                                        &d2d,
                                        "Chưa phát hiện thiết bị ngoại vi kết nối",
                                        UiRect::new(content.x, content.y + 4.0, content.w, 40.0),
                                        11.5,
                                        500,
                                        notch_muted,
                                        DWRITE_TEXT_ALIGNMENT_CENTER,
                                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                        false,
                                    );
                                } else {
                                    for (i, d) in conn.iter().enumerate() {
                                        let r = i / 2;
                                        let c = i % 2;
                                        let rc = UiRect::new(
                                            content.x + c as f32 * (cw + gap),
                                            content.y + 2.0 + r as f32 * 36.0,
                                            cw,
                                            30.0,
                                        );
                                        fill_round_rect(rt, rc, 8.0, n_pal.card_surface);
                                        draw_icon(rt, &d2d, device_glyph(&d.kind), UiRect::new(rc.x + 6.0, rc.y, 20.0, rc.h), 13.0, n_pal.accent);
                                        let pct_s = d.battery_pct.map(|p| format!("{p}%")).unwrap_or_else(|| "Online".into());
                                        let col = n_pal.battery_color(d.battery_pct, &d.charging_state);
                                        draw_text(
                                            rt,
                                            &d2d,
                                            &d.compact_name,
                                            UiRect::new(rc.x + 28.0, rc.y, rc.w - 82.0, rc.h),
                                            11.0,
                                            600,
                                            notch_fg,
                                            DWRITE_TEXT_ALIGNMENT_LEADING,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                        draw_text(
                                            rt,
                                            &d2d,
                                            &pct_s,
                                            UiRect::new(rc.x + rc.w - 52.0, rc.y, 44.0, rc.h),
                                            11.5,
                                            700,
                                            col,
                                            DWRITE_TEXT_ALIGNMENT_CENTER,
                                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                                            false,
                                        );
                                    }
                                }

                                // AI quota pills
                                let ai_ok: Vec<_> = ai
                                    .providers
                                    .iter()
                                    .filter(|p| p.status == "ok" && !p.windows.is_empty())
                                    .take(3)
                                    .collect();
                                if !ai_ok.is_empty() {
                                    let pw = (content.w - gap * (ai_ok.len().saturating_sub(1) as f32)) / ai_ok.len() as f32;
                                    for (i, p) in ai_ok.iter().enumerate() {
                                        let w0 = &p.windows[0];
                                        let val = if cfg.ai_count_mode == "used" {
                                            w0.used_pct
                                        } else {
                                            w0.remaining_pct
                                        }
                                        .round() as i32;
                                        let prc = UiRect::new(content.x + i as f32 * (pw + gap), content.y + 76.0, pw, 20.0);
                                        draw_pill_badge(
                                            rt,
                                            &d2d,
                                            prc,
                                            &format!("{} {}%", p.name, val),
                                            RgbColor::rgba(255, 255, 255, 22),
                                            notch_fg,
                                        );
                                    }
                                }

                                let bp = UiRect::new(content.x + content.w * 0.5 - 110.0, content.y + content.h - 24.0, 104.0, 22.0);
                                let ba = UiRect::new(content.x + content.w * 0.5 + 6.0, content.y + content.h - 24.0, 104.0, 22.0);
                                draw_button(rt, &d2d, bp, "Thiết bị", &n_pal, false, is_hov(bp));
                                draw_button(rt, &d2d, ba, "AI Limits", &n_pal, false, is_hov(ba));
                                new_hits.push((bp, NotchAction::OpenFlyout("peripherals", Some("right"))));
                                new_hits.push((ba, NotchAction::OpenFlyout("ai_limits", Some("right"))));
                            }
                        }

                        // Dots
                        let total_dots_w = 5.0 * 12.0;
                        let dx0 = (w - total_dots_w) * 0.5 + 6.0;
                        let dy = h - 19.0;
                        for i in 0..5usize {
                            let cx = dx0 + i as f32 * 12.0;
                            let active = i == page;
                            fill_ellipse(
                                rt,
                                cx,
                                dy,
                                if active { 4.0 } else { 2.8 },
                                if active {
                                    n_pal.accent
                                } else {
                                    RgbColor::rgba(255, 255, 255, 80)
                                },
                            );
                            new_hits.push((UiRect::new(cx - 6.0, dy - 7.0, 12.0, 14.0), NotchAction::SetPage(i)));
                        }
                    }
                    _ => {}
                }
            },
        );
        self.hits = new_hits;
    }

    fn send_cmd(&self, cmd: FrontendCommand) {
        let _ = self.proxy.send_event(AppEvent::Ipc {
            dock_idx: None,
            cmd,
        });
    }

    fn handle_mouse_move(&mut self, px: i32, py: i32) {
        self.hover_pt = Some((px as f32 / self.scale as f32, py as f32 / self.scale as f32));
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
            self.cancel_hide();
            if self.state == "alert" {
                if let Some((started, ttl_ms)) = self.alert_started.take() {
                    let rem = ttl_ms.saturating_sub(started.elapsed().as_millis() as u32);
                    self.alert_paused_remaining_ms = Some(rem.max(1000));
                }
            } else if self.state == "hidden" {
                self.apply_state("peek", true);
                self.start_dwell();
                return;
            } else if self.state == "peek" && self.dwell_started.is_none() {
                self.start_dwell();
                return;
            }
        }
        if self.state == "expanded" || self.state == "alert" {
            let fx = px as f32 / self.scale as f32;
            let fy = py as f32 / self.scale as f32;
            let cur_idx = self.hits.iter().rposition(|(rc, _)| rc.contains(fx, fy));
            if cur_idx != self.last_hover_hit_idx {
                self.last_hover_hit_idx = cur_idx;
                self.render();
            }
        }
    }

    fn handle_mouse_leave(&mut self) {
        if self.last_resize_at.elapsed().as_millis() < 240 {
            return;
        }
        self.mouse_inside = false;
        self.hover_pt = None;
        let had_hover = self.last_hover_hit_idx.take().is_some();
        self.stop_dwell();
        if self.state == "alert" {
            let rem = self.alert_paused_remaining_ms.take().unwrap_or(3500).min(3500);
            self.alert_started = Some((Instant::now(), rem));
            return;
        }
        let delay = if self.state == "expanded" { 700 } else { 420 };
        self.schedule_hide(delay);
        if self.state == "expanded" && had_hover {
            self.render();
        }
    }

    fn handle_click(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        // Iterate reverse so topmost controls (buttons on header) win over header collapse rect.
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(rc, _)| rc.contains(fx, fy))
            .map(|(_, act)| act.clone());
        let Some(action) = hit else { return };

        match action {
            NotchAction::Expand => {
                self.cancel_hide();
                self.stop_dwell();
                self.apply_state("expanded", true);
            }
            NotchAction::Collapse => {
                self.cancel_hide();
                self.stop_dwell();
                let rest = self.rest_state();
                self.apply_state(rest, true);
            }
            NotchAction::ToggleDark => self.send_cmd(FrontendCommand::ToggleDarkMode),
            NotchAction::PrevPage => {
                self.page = (self.page + 4) % 5;
                self.render();
            }
            NotchAction::NextPage => {
                self.page = (self.page + 1) % 5;
                self.render();
            }
            NotchAction::SetPage(p) => {
                self.page = p % 5;
                self.render();
            }
            NotchAction::MediaPrev => self.send_cmd(FrontendCommand::MediaPrev),
            NotchAction::MediaPlayPause => self.send_cmd(FrontendCommand::MediaPlayPause),
            NotchAction::MediaNext => self.send_cmd(FrontendCommand::MediaNext),
            NotchAction::MediaSeek(rc) => {
                if self.media.duration_secs > 0.0 {
                    let ratio = ((fx - rc.x) / rc.w.max(1.0)).clamp(0.0, 1.0) as f64;
                    self.send_cmd(FrontendCommand::MediaSeek {
                        position_secs: ratio * self.media.duration_secs,
                    });
                }
            }
            NotchAction::OpenFlyout(panel, anchor) => {
                self.cancel_hide();
                self.stop_dwell();
                let rest = self.rest_state();
                self.apply_state(rest, true);
                self.send_cmd(FrontendCommand::OpenFlyout {
                    panel: panel.to_string(),
                    sub_panel: None,
                    anchor: anchor.map(|s| s.to_string()),
                });
            }
            NotchAction::FocusToggle => {
                self.focus_running = !self.focus_running;
                unsafe {
                    if self.focus_running {
                        let _ = SetTimer(Some(self.hwnd), TIMER_POMODORO, 1000, None);
                    } else {
                        let _ = KillTimer(Some(self.hwnd), TIMER_POMODORO);
                    }
                }
                self.render();
            }
            NotchAction::FocusReset => {
                self.focus_running = false;
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_POMODORO);
                }
                self.focus_left_secs = self.cfg.focus_minutes.max(1) * 60;
                self.render();
            }
            NotchAction::CopyOtp(code, id) => {
                self.send_cmd(FrontendCommand::CopyOtp { code, alert_id: id });
                self.dismiss_alert();
            }
            NotchAction::OpenAlertFile(path) => {
                self.send_cmd(FrontendCommand::OpenAlertFile { path });
                self.dismiss_alert();
            }
            NotchAction::StashScreenshot(path, thumb) => {
                self.send_cmd(FrontendCommand::SaveScreenshotToStash {
                    path,
                    thumb_data_uri: thumb,
                });
                self.dismiss_alert();
            }
            NotchAction::DismissAlert(id) => {
                self.send_cmd(FrontendCommand::DismissPillAlert { id });
                self.dismiss_alert();
            }
        }
    }

    fn handle_timer(&mut self, id: usize) {
        match id {
            TIMER_DWELL => {
                if let Some(t) = self.dwell_started {
                    if t.elapsed().as_millis() >= DWELL_MS as u128 {
                        self.stop_dwell();
                        if self.state == "peek" {
                            self.apply_state("expanded", true);
                        }
                    } else {
                        self.render();
                    }
                }
            }
            TIMER_HIDE => {
                self.cancel_hide();
                if !self.mouse_inside && self.state != "alert" {
                    let rest = self.rest_state();
                    self.apply_state(rest, true);
                }
            }
            TIMER_ALERT => {
                if let Some((started, ttl_ms)) = self.alert_started {
                    if started.elapsed().as_millis() >= ttl_ms as u128 {
                        self.dismiss_alert();
                    } else {
                        self.render();
                    }
                }
            }
            TIMER_POMODORO => {
                if self.focus_running {
                    if self.focus_left_secs > 0 {
                        self.focus_left_secs -= 1;
                    } else {
                        self.focus_running = false;
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_POMODORO);
                        }
                    }
                    if self.state == "expanded" && self.page == 2 {
                        self.render();
                    }
                }
            }
            _ => {}
        }
    }
}

pub struct NativeNotchWindow {
    inner: Rc<RefCell<NotchInner>>,
}

impl NativeNotchWindow {
    pub fn new(
        d2d: Rc<D2DContext>,
        proxy: EventLoopProxy<AppEvent>,
        cfg: &AppConfig,
        initial_mon: MonitorGeom,
    ) -> Self {
        let h_inst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cls = to_wide_null("VelaNativeNotch");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(notch_wnd_proc),
            hInstance: h_inst.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let title = to_wide_null("Vela Notch");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                160,
                10,
                None,
                None,
                Some(h_inst.into()),
                None,
            )
            .expect("Failed to create native notch window")
        };

        let init_state = if cfg.notch_auto_hide { "hidden" } else { "peek" };
        let pal = ThemePalette::from_vela_config(cfg, None, None);
        let mut inner_val = NotchInner {
            hwnd,
            proxy,
            d2d,
            surface: LayeredSurface::new(),
            img_cache: ImageCache::new(64),
            pal,
            cfg: cfg.clone(),
            system: None,
            active_pack: None,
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
            telemetry: None,
            calendar: None,
            peripherals: PeripheralsSnapshot::default(),
            ai_limits: AiLimitsSnapshot::default(),
            active_alert: None,
            alerts_history: Vec::new(),
            state: init_state.to_string(),
            page: 0,
            visible: cfg.notch_enabled,
            mouse_inside: false,
            hover_pt: None,
            last_hover_hit_idx: None,
            last_resize_at: Instant::now(),
            dwell_started: None,
            alert_started: None,
            alert_paused_remaining_ms: None,
            focus_left_secs: cfg.focus_minutes.max(1) * 60,
            focus_running: false,
            x_px: 0,
            y_px: 0,
            w_px: 160,
            h_px: 10,
            scale: 1.0,
            target_mon: initial_mon,
            hits: Vec::new(),
        };
        inner_val.compute_geom();
        let inner = Rc::new(RefCell::new(inner_val));
        let ptr = Rc::into_raw(Rc::clone(&inner));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        }
        Self { inner }
    }

    pub fn set_visible(&self, vis: bool) {
        let mut inner = self.inner.borrow_mut();
        inner.visible = vis;
        unsafe {
            let _ = ShowWindow(inner.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if vis {
            inner.compute_geom();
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
            inner.render();
        }
    }

    pub fn reposition(&self, mon: &MonitorGeom, state: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.target_mon = mon.clone();
        if !state.is_empty() {
            inner.state = state.to_string();
        }
        inner.compute_geom();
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

    pub fn set_state(&self, state: &str, mon: &MonitorGeom) {
        let mut inner = self.inner.borrow_mut();
        inner.target_mon = mon.clone();
        inner.apply_state(state, false);
    }

    pub fn handle_event(&self, event: &BackendEvent, mon: &MonitorGeom) {
        let mut inner = self.inner.borrow_mut();
        inner.target_mon = mon.clone();
        match event {
            BackendEvent::ConfigUpdated { config } => {
                inner.cfg = config.clone();
                if !inner.focus_running && config.focus_minutes > 0 {
                    inner.focus_left_secs = config.focus_minutes * 60;
                }
                inner.refresh_palette();
                if !config.notch_auto_hide && inner.state == "hidden" {
                    inner.apply_state("peek", true);
                } else if config.notch_auto_hide && inner.state == "peek" && inner.dwell_started.is_none() && !inner.mouse_inside {
                    inner.apply_state("hidden", true);
                } else if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::System { data } => {
                inner.system = Some(data.clone());
                inner.refresh_palette();
                if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::ActiveTheme { pack } => {
                inner.active_pack = pack.clone();
                inner.refresh_palette();
                if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::Media { data } => {
                inner.media = data.clone();
                if inner.visible && (inner.state == "peek" || (inner.state == "expanded" && inner.page == 0)) {
                    inner.render();
                }
            }
            BackendEvent::Telemetry { data } => {
                inner.telemetry = Some(data.clone());
                if inner.visible && (inner.state == "peek" || (inner.state == "expanded" && inner.page == 1)) {
                    inner.render();
                }
            }
            BackendEvent::Calendar { data } => {
                inner.calendar = Some(data.clone());
                if inner.visible && inner.state == "expanded" && inner.page == 2 {
                    inner.render();
                }
            }
            BackendEvent::Peripherals { data } => {
                inner.peripherals = data.clone();
                if inner.visible && inner.state == "expanded" && inner.page == 4 {
                    inner.render();
                }
            }
            BackendEvent::AiLimits { data } => {
                inner.ai_limits = data.clone();
                if inner.visible && inner.state == "expanded" && inner.page == 4 {
                    inner.render();
                }
            }
            BackendEvent::PillAlert { alert } => {
                inner.alerts_history.insert(0, alert.clone());
                inner.alerts_history.truncate(20);
                inner.show_alert(alert.clone());
            }
            BackendEvent::PillAlertDismiss { id } => {
                if inner.active_alert.as_ref().map(|a| &a.id) == Some(id) {
                    inner.dismiss_alert();
                }
            }
            BackendEvent::PillAlertsHistory { items } => {
                inner.alerts_history = items.clone();
                if inner.visible && inner.state == "expanded" && inner.page == 3 {
                    inner.render();
                }
            }
            _ => {}
        }
    }
}

impl Drop for NativeNotchWindow {
    fn drop(&mut self) {
        let hwnd = self.inner.borrow().hwnd;
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_DWELL);
            let _ = KillTimer(Some(hwnd), TIMER_HIDE);
            let _ = KillTimer(Some(hwnd), TIMER_ALERT);
            let _ = KillTimer(Some(hwnd), TIMER_POMODORO);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<NotchInner>;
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

unsafe extern "system" fn notch_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<NotchInner>;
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
                    inner.handle_click(x, y);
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
