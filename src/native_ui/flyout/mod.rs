pub mod panels_hub;
pub mod panels_productivity;
pub mod panels_system;
pub mod state;

use crate::config::AppConfig;
use crate::ipc::{BackendEvent, CalendarEvent, FrontendCommand};
use crate::native_ui::d2d::{D2DContext, HwndD2DSurface};
use crate::native_ui::flyout::state::{EditTarget, FlyoutAction, FlyoutState, SliderKind};
use crate::native_ui::motion::{tokens, Animated};
use crate::native_ui::theme::{apply_fluent_backdrop, force_foreground_window, RgbColor, ThemePalette};
use crate::native_ui::to_wide_null;
use crate::native_ui::ui_kit::{
    draw_glass_rim, draw_text, draw_wallpaper_slice_rounded, fill_round_rect,
    fill_round_rect_gradient, UiRect, WallpaperBackdrop,
};
use crate::windows_ui::{AppEvent, LogicalRect};
use chrono::Local;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, ScreenToClient, SetBkColor, SetTextColor, ValidateRect,
    HBRUSH, HDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, IsChild, KillTimer, LoadCursorW, MoveWindow,
    RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, EN_CHANGE, ES_AUTOHSCROLL, ES_PASSWORD, GWL_STYLE, GWLP_USERDATA, HTCAPTION,
    HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOW, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_TIMER, WNDCLASSW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_THICKFRAME,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const EDIT_ID: usize = 9001;
const TIMER_ENTRANCE: usize = 1;

struct FlyoutInner {
    hwnd: HWND,
    edit_hwnd: HWND,
    edit_bg_brush: HBRUSH,
    edit_is_dark: bool,
    proxy: EventLoopProxy<AppEvent>,
    d2d: Rc<D2DContext>,
    surface: HwndD2DSurface,
    pal: ThemePalette,
    state: FlyoutState,
    hits: Vec<(UiRect, FlyoutAction)>,
    visible: bool,
    opened_at: Instant,
    scale: f64,
    mouse_inside: bool,
    last_hover_hit_idx: Option<usize>,
    last_slider_paint_at: Instant,
    entrance_x_px: i32,
    entrance_target_y_px: i32,
    entrance_y_anim: Animated,
    entrance_active: bool,
    syncing_edit: bool,
    mon_logical: LogicalRect,
    win_log_x: f32,
    win_log_y: f32,
    wp_bmp: Option<(u64, u64, ID2D1Bitmap, f32, f32)>,
}

impl FlyoutInner {
    fn refresh_palette(&mut self) {
        let sa = self.state.system.as_ref().map(|s| &s.accent);
        self.pal = ThemePalette::from_vela_config(
            &self.state.cfg,
            sa,
            self.state.active_pack.as_ref(),
        );
        let solid_ref = if self.pal.is_dark {
            self.pal.solid.to_colorref()
        } else {
            COLORREF(0x00FFFFFF)
        };
        self.edit_is_dark = self.pal.is_dark;
        unsafe {
            if !self.edit_bg_brush.0.is_null() {
                let _ = DeleteObject(self.edit_bg_brush.into());
            }
            self.edit_bg_brush = CreateSolidBrush(solid_ref);
        }
    }

    fn send_cmd(&self, cmd: FrontendCommand) {
        let _ = self.proxy.send_event(AppEvent::Ipc {
            dock_idx: None,
            cmd,
        });
    }

    fn show_edit(&mut self, target: EditTarget, rc: UiRect, initial: &str, is_password: bool) {
        self.state.edit_target = Some(target);
        self.state.edit_rect = Some(rc);
        self.state.edit_text = initial.to_string();

        let scale = self.scale.max(0.5);
        let x = (rc.x as f64 * scale).round() as i32;
        let y = (rc.y as f64 * scale).round() as i32;
        let w = (rc.w as f64 * scale).round().max(24.0) as i32;
        let h = (rc.h as f64 * scale).round().max(20.0) as i32;

        unsafe {
            let cur_style = GetWindowLongPtrW(self.edit_hwnd, GWL_STYLE) as u32;
            let next_style = if is_password {
                cur_style | ES_PASSWORD as u32
            } else {
                cur_style & !(ES_PASSWORD as u32)
            };
            SetWindowLongPtrW(self.edit_hwnd, GWL_STYLE, next_style as isize);
            let _ = SendMessageW(
                self.edit_hwnd,
                0x00CC, // EM_SETPASSWORDCHAR
                Some(WPARAM(if is_password { '•' as usize } else { 0 })),
                Some(LPARAM(0)),
            );
            self.syncing_edit = true;
            let wtxt = to_wide_null(initial);
            let _ = SetWindowTextW(self.edit_hwnd, PCWSTR(wtxt.as_ptr()));
            self.syncing_edit = false;
            let _ = MoveWindow(self.edit_hwnd, x, y, w, h, true);
            let _ = ShowWindow(self.edit_hwnd, SW_SHOW);
            let _ = SetFocus(Some(self.edit_hwnd));
            let len = initial.encode_utf16().count();
            let _ = SendMessageW(
                self.edit_hwnd,
                0x00B1, // EM_SETSEL
                Some(WPARAM(len)),
                Some(LPARAM(len as isize)),
            );
        }
    }

    fn hide_edit(&mut self) {
        self.state.edit_target = None;
        self.state.edit_rect = None;
        unsafe {
            let _ = ShowWindow(self.edit_hwnd, SW_HIDE);
        }
    }

    fn read_edit_text(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.edit_hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let got = GetWindowTextW(self.edit_hwnd, &mut buf);
            String::from_utf16_lossy(&buf[..got.max(0) as usize])
        }
    }

    fn on_edit_changed(&mut self) {
        if self.syncing_edit {
            return;
        }
        let txt = self.read_edit_text();
        self.state.edit_text = txt.clone();
        match self.state.edit_target {
            Some(EditTarget::StartSearch) => {
                self.state.start_query = txt;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            Some(EditTarget::ClipSearch) => {
                self.state.clip_query = txt;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            Some(EditTarget::SettingsGreeting) => {
                self.state.cfg.greeting_name = txt;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            Some(EditTarget::SettingsWeatherCity) => {
                self.state.cfg.weather_city = txt;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            Some(EditTarget::SettingsGitHubUser) => {
                self.state.cfg.github_username = txt;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            _ => {}
        }
    }

    fn paint(&mut self) {
        if !self.visible || self.hwnd.0.is_null() {
            return;
        }
        let mut rc_px = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc_px);
        }
        let w_px = (rc_px.right - rc_px.left).max(1) as u32;
        let h_px = (rc_px.bottom - rc_px.top).max(1) as u32;
        let scale = self.scale.max(0.5);
        let pal = self.pal;
        let is_solid = self.state.cfg.glass_style == "solid";
        let is_mica = self.state.cfg.glass_style == "mica";
        let tint = self.state.cfg.glass_tint.clamp(0.30, 1.0) as f32;
        let (clear, grad_top, grad_bot) = if is_solid {
            let s = pal.solid.with_alpha(1.0);
            (s, s, s)
        } else if is_mica {
            // Let DWM Mica shine through; scale tint overlay smoothly up to 100% opaque.
            let a = if tint >= 0.995 {
                1.0
            } else {
                0.08 + ((tint - 0.30) / 0.70).clamp(0.0, 1.0) * 0.74
            };
            (
                RgbColor::rgba(0, 0, 0, 0),
                pal.glass_top.with_alpha(a),
                pal.glass_bottom.with_alpha((a + 0.04).min(1.0)),
            )
        } else {
            // Smooth blurred-wallpaper glass (`live` / default): respect full 30%–100% tint range.
            let top_a = tint;
            let bot_a = (tint + 0.08).min(1.0);
            (
                pal.solid.with_alpha(1.0),
                pal.glass_top.with_alpha(top_a),
                pal.glass_bottom.with_alpha(bot_a),
            )
        };

        let mut new_hits = Vec::new();
        let d2d = Rc::clone(&self.d2d);
        let mon_logical = self.mon_logical;
        let win_log_x = self.win_log_x;
        let win_log_y = self.win_log_y;
        let st = &mut self.state;
        let wp_bmp = &mut self.wp_bmp;

        // Clear expired toast
        if let Some((_, _, exp)) = &st.toast {
            if Instant::now() >= *exp {
                st.toast = None;
            }
        }
        let toast_snap = st.toast.as_ref().map(|(m, k, _)| (m.clone(), k.clone()));

        self.surface
            .draw_gen(d2d.as_ref(), self.hwnd, w_px, h_px, scale, clear, |rt, w, h, rt_gen| {
                st.rt_gen = rt_gen;
                if !is_solid && !is_mica {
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
                    if let Some((g, _, bmp, bw, bh)) = wp_bmp.as_ref() {
                        if *g == rt_gen {
                            let wp = WallpaperBackdrop {
                                bmp,
                                bmp_w: *bw,
                                bmp_h: *bh,
                                mon_w: mon_logical.w as f32,
                                mon_h: mon_logical.h as f32,
                                offset_x: win_log_x - mon_logical.x as f32,
                                offset_y: win_log_y - mon_logical.y as f32,
                            };
                            draw_wallpaper_slice_rounded(rt, &wp, UiRect::new(0.0, 0.0, w, h), 0.0);
                        }
                    }
                }
                if !is_solid {
                    fill_round_rect_gradient(
                        rt,
                        UiRect::new(0.0, 0.0, w, h),
                        0.0,
                        grad_top,
                        grad_bot,
                        false,
                    );
                    if !is_mica && pal.is_dark {
                        let sheen = RgbColor::from_hsl(pal.accent.hsl().0, 0.36, 0.22).with_alpha(0.16);
                        fill_round_rect_gradient(
                            rt,
                            UiRect::new(0.0, 0.0, w, h * 0.55),
                            0.0,
                            sheen,
                            sheen.with_alpha(0.0),
                            false,
                        );
                    }
                }
                match st.active_panel.as_str() {
                    "quick_settings" => panels_system::render_quick_settings(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "hardware" => panels_system::render_hardware(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "keyboard" => panels_system::render_keyboard(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "tray_apps" => panels_system::render_tray_apps(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "wallpaper" => panels_system::render_wallpaper(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "peripherals" => panels_hub::render_peripherals(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "ai_limits" => panels_hub::render_ai_limits(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "weather" => panels_hub::render_weather(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "github" => panels_hub::render_github(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "screen_time" => panels_hub::render_screen_time(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "start" => panels_productivity::render_start(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "calendar" => panels_productivity::render_calendar(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "clipboard" => panels_productivity::render_clipboard(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    "settings" => panels_productivity::render_settings(rt, &d2d, st, w, h, &pal, &mut new_hits),
                    _ => panels_system::render_quick_settings(rt, &d2d, st, w, h, &pal, &mut new_hits),
                }

                if let Some((msg, kind)) = toast_snap {
                    let bg = if kind == "error" {
                        pal.danger.with_alpha(0.92)
                    } else if kind == "success" {
                        pal.ok.with_alpha(0.92)
                    } else {
                        RgbColor::rgba(20, 26, 38, 235)
                    };
                    let trc = UiRect::new(20.0, h - 42.0, (w - 40.0).max(80.0), 30.0);
                    fill_round_rect(rt, trc, 9.0, bg);
                    draw_text(
                        rt,
                        &d2d,
                        &msg,
                        trc,
                        11.0,
                        600,
                        RgbColor::rgba(255, 255, 255, 255),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        false,
                    );
                }
                // Crisp Smooth top-lit glass rim matching Windows 11 8px DWMWCP_ROUND corners
                draw_glass_rim(rt, UiRect::new(0.0, 0.0, w, h), 8.0, &pal);
            });

        self.hits = new_hits;
    }

    fn apply_slider(&mut self, kind: SliderKind, rc: UiRect, fx: f32) {
        let frac = ((fx - rc.x) / rc.w.max(1.0)).clamp(0.0, 1.0);
        match kind {
            SliderKind::MasterVol => {
                let v = (frac * 100.0).round() as u32;
                self.state.audio.master_volume = v;
                self.send_cmd(FrontendCommand::SetMasterVolume { volume: v });
            }
            SliderKind::AppVol(pid) => {
                let v = (frac * 100.0).round() as u32;
                if let Some(s) = self.state.audio.sessions.iter_mut().find(|s| s.pid == pid) {
                    s.volume = v;
                }
                self.send_cmd(FrontendCommand::SetAppVolume { pid, volume: v });
            }
            SliderKind::MonitorBri(idx) => {
                let v = (frac * 100.0).round() as u32;
                if let Some(m) = self.state.monitors.get_mut(idx) {
                    m.brightness = v;
                    let id = m.id.clone();
                    self.send_cmd(FrontendCommand::SetMonitorBrightness { id, brightness: v });
                }
            }
            SliderKind::AllBri => {
                let v = (frac * 100.0).round() as u32;
                for m in &mut self.state.monitors {
                    m.brightness = v;
                }
                self.send_cmd(FrontendCommand::SetAllBrightness { brightness: v });
            }
            SliderKind::DockBarHeight => {
                self.state.cfg.bar_height = (36.0 + frac * 32.0).round() as u32;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            SliderKind::DockIconSize => {
                self.state.cfg.dock_icon_size = (22.0 + frac * 24.0).round() as u32;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            SliderKind::DockCornerRadius => {
                self.state.cfg.dock_corner_radius = (6.0 + frac * 20.0).round() as u32;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
            SliderKind::GlassTint => {
                self.state.cfg.glass_tint = (0.30 + frac as f64 * 0.70).clamp(0.30, 1.0);
                self.refresh_palette();
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
            }
        }
        self.paint();
    }

    fn execute_action(&mut self, action: FlyoutAction, fx: f32) -> bool {
        let mut need_drag = false;
        match action {
            FlyoutAction::Close => self.send_cmd(FrontendCommand::CloseFlyout),
            FlyoutAction::DragHeader => need_drag = true,
            FlyoutAction::SetSubPanel(sub) => {
                self.hide_edit();
                self.state.sub_panel = sub.clone();
                self.state.scroll_y = 0.0;
                if sub.as_deref() == Some("wifi") {
                    self.send_cmd(FrontendCommand::ScanWifi);
                } else if sub.as_deref() == Some("bluetooth") {
                    self.send_cmd(FrontendCommand::RefreshNetwork);
                } else if sub.as_deref() == Some("audio") {
                    self.send_cmd(FrontendCommand::RefreshAudio);
                } else if sub.as_deref() == Some("monitors") {
                    self.send_cmd(FrontendCommand::RefreshMonitors);
                }
                self.paint();
            }
            FlyoutAction::Slider(kind, rc) => {
                self.state.dragging_slider = Some((kind, rc));
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
                self.apply_slider(kind, rc, fx);
            }
            FlyoutAction::StartEdit(target, rc, initial, is_pw) => {
                self.show_edit(target, rc, &initial, is_pw);
            }
            FlyoutAction::ToggleWifi => self.send_cmd(FrontendCommand::SetWifiRadio {
                on: !self.state.wifi.radio_on,
            }),
            FlyoutAction::ScanWifi => self.send_cmd(FrontendCommand::ScanWifi),
            FlyoutAction::ConnectWifi(ssid, prof, needs_pw, auth) => {
                if needs_pw {
                    self.state.wifi_pw_ssid = Some(ssid);
                    self.state.wifi_pw_auth = auth;
                    self.paint();
                } else {
                    self.send_cmd(FrontendCommand::ConnectWifi {
                        ssid,
                        profile_name: prof,
                        password: None,
                        secured: false,
                        auth_type: auth,
                    });
                }
            }
            FlyoutAction::DisconnectWifi => self.send_cmd(FrontendCommand::DisconnectWifi),
            FlyoutAction::SubmitWifiPw(ssid) => {
                let pw = self.read_edit_text();
                let auth = self.state.wifi_pw_auth.take();
                self.state.wifi_pw_ssid = None;
                self.hide_edit();
                self.send_cmd(FrontendCommand::ConnectWifi {
                    ssid,
                    profile_name: None,
                    password: Some(pw),
                    secured: true,
                    auth_type: auth,
                });
                self.paint();
            }
            FlyoutAction::OpenNetworkSettings => self.send_cmd(FrontendCommand::OpenNetworkSettings),
            FlyoutAction::ToggleBt => self.send_cmd(FrontendCommand::SetBluetoothRadio {
                on: !self.state.bt.radio_on,
            }),
            FlyoutAction::ToggleBtDevice {
                address,
                name,
                is_audio,
                connect,
            } => self.send_cmd(FrontendCommand::ToggleBluetoothDevice {
                address,
                name,
                is_audio,
                connect,
            }),
            FlyoutAction::OpenBtSettings => self.send_cmd(FrontendCommand::OpenBluetoothSettings),
            FlyoutAction::RefreshAudio => self.send_cmd(FrontendCommand::RefreshAudio),
            FlyoutAction::ToggleMasterMute => self.send_cmd(FrontendCommand::SetMasterMute {
                muted: !self.state.audio.master_muted,
            }),
            FlyoutAction::SetDefaultAudio(device_id) => {
                self.send_cmd(FrontendCommand::SetDefaultAudioDevice { device_id });
            }
            FlyoutAction::ToggleAppMute(pid, muted) => {
                self.send_cmd(FrontendCommand::SetAppMute { pid, muted });
            }
            FlyoutAction::RefreshMonitors => self.send_cmd(FrontendCommand::RefreshMonitors),
            FlyoutAction::ToggleNotch => self.send_cmd(FrontendCommand::ToggleNotch),
            FlyoutAction::CyclePowerMode => self.send_cmd(FrontendCommand::CyclePowerMode),
            FlyoutAction::ToggleQuietMode => self.send_cmd(FrontendCommand::ToggleQuietMode),
            FlyoutAction::ToggleDarkMode => self.send_cmd(FrontendCommand::ToggleDarkMode),
            FlyoutAction::ToggleNightLight => self.send_cmd(FrontendCommand::ToggleNightLight),
            FlyoutAction::OpenScreenshot => self.send_cmd(FrontendCommand::OpenScreenshot),
            FlyoutAction::OpenCast => self.send_cmd(FrontendCommand::OpenCast),
            FlyoutAction::PickScreenColor => self.send_cmd(FrontendCommand::PickScreenColor),
            FlyoutAction::EjectUsb(letter) => self.send_cmd(FrontendCommand::EjectUsb { letter }),
            FlyoutAction::LockScreen => self.send_cmd(FrontendCommand::LockScreen),
            FlyoutAction::PowerSleep => self.send_cmd(FrontendCommand::PowerAction {
                action: "sleep".to_string(),
            }),
            FlyoutAction::OpenSettings => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "settings".to_string(),
                sub_panel: None,
                anchor: Some("center".to_string()),
            }),
            FlyoutAction::OpenTrayApps => self.send_cmd(FrontendCommand::OpenFlyout {
                panel: "tray_apps".to_string(),
                sub_panel: None,
                anchor: Some("right".to_string()),
            }),
            FlyoutAction::MediaPrev => self.send_cmd(FrontendCommand::MediaPrev),
            FlyoutAction::MediaPlayPause => self.send_cmd(FrontendCommand::MediaPlayPause),
            FlyoutAction::MediaNext => self.send_cmd(FrontendCommand::MediaNext),
            FlyoutAction::SetClipFilter(f) => {
                self.state.clip_filter = f;
                self.state.clip_selected = 0;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            FlyoutAction::SelectClipItem(idx) => {
                self.state.clip_selected = idx;
                self.paint();
            }
            FlyoutAction::ToggleCalMonth => {
                self.state.cal_full_month = !self.state.cal_full_month;
                self.paint();
            }
            FlyoutAction::SwitchKeyboard(hkl) => {
                self.send_cmd(FrontendCommand::SwitchKeyboardLayout { hkl });
            }
            FlyoutAction::OpenLanguageSettings => self.send_cmd(FrontendCommand::OpenLanguageSettings),
            FlyoutAction::RefreshBgApps => self.send_cmd(FrontendCommand::RefreshBackgroundApps),
            FlyoutAction::OpenBgApp(exe_path, pid) => {
                self.send_cmd(FrontendCommand::OpenBackgroundApp { exe_path, pid });
            }
            FlyoutAction::TerminateBgApp(pid) => {
                self.send_cmd(FrontendCommand::TerminateBackgroundApp { pid });
            }
            FlyoutAction::TogglePinTrayApp(exe_key) => {
                self.send_cmd(FrontendCommand::TogglePinTrayApp { exe_key });
            }
            FlyoutAction::RefreshWallpapers => self.send_cmd(FrontendCommand::RefreshWallpapers),
            FlyoutAction::SetWallpaper(path) => self.send_cmd(FrontendCommand::SetWallpaper { path }),
            FlyoutAction::OpenPersonalization => self.send_cmd(FrontendCommand::OpenPersonalization),
            FlyoutAction::RefreshPeripherals => self.send_cmd(FrontendCommand::RefreshPeripherals),
            FlyoutAction::SetPeriphFilter(f) => {
                self.state.periph_filter = f;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            FlyoutAction::ToggleOfflinePeriph => {
                self.state.show_offline_periph = !self.state.show_offline_periph;
                self.paint();
            }
            FlyoutAction::EditPeriph(id) => {
                if self.state.editing_periph_id.as_deref() == Some(id.as_str()) {
                    self.state.editing_periph_id = None;
                    self.hide_edit();
                } else {
                    self.state.editing_periph_icon = self
                        .state
                        .peripherals
                        .devices
                        .iter()
                        .find(|d| d.id == id)
                        .map(|d| d.kind.clone())
                        .unwrap_or_else(|| "generic".into());
                    self.state.editing_periph_id = Some(id);
                }
                self.paint();
            }
            FlyoutAction::CyclePeriphIcon(_id, cur) => {
                const OPTS: &[&str] = &[
                    "mouse", "keyboard", "headset", "earbuds", "gamepad", "speaker", "phone",
                    "stylus", "generic",
                ];
                let idx = OPTS.iter().position(|&o| o == cur.as_str()).unwrap_or(0);
                self.state.editing_periph_icon = OPTS[(idx + 1) % OPTS.len()].to_string();
                self.paint();
            }
            FlyoutAction::SavePeriphOverride(device_id) => {
                let name = if matches!(&self.state.edit_target, Some(EditTarget::PeriphRename(id)) if id == &device_id) {
                    self.read_edit_text().trim().to_string()
                } else {
                    String::new()
                };
                let icon = self.state.editing_periph_icon.clone();
                self.state.editing_periph_id = None;
                self.hide_edit();
                self.send_cmd(FrontendCommand::SetPeripheralOverride {
                    device_id,
                    name,
                    icon,
                });
                self.paint();
            }
            FlyoutAction::ClearPeriphOverride(device_id) => {
                self.state.editing_periph_id = None;
                self.hide_edit();
                self.send_cmd(FrontendCommand::ClearPeripheralOverride { device_id });
                self.paint();
            }
            FlyoutAction::RefreshAiLimits => {
                self.send_cmd(FrontendCommand::RefreshAiLimits { include_cli: true });
            }
            FlyoutAction::ToggleAiCountMode => {
                self.state.cfg.ai_count_mode = if self.state.cfg.ai_count_mode == "used" {
                    "left".into()
                } else {
                    "used".into()
                };
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::ToggleAiAddForm => {
                self.state.ai_show_add = !self.state.ai_show_add;
                if !self.state.ai_show_add {
                    self.hide_edit();
                }
                self.paint();
            }
            FlyoutAction::AddAiSource => {
                let source = self.read_edit_text().trim().to_string();
                self.hide_edit();
                self.state.ai_show_add = false;
                if !source.is_empty() {
                    self.send_cmd(FrontendCommand::AddAiCustomSource { source });
                }
                self.paint();
            }
            FlyoutAction::RemoveAiSource(source) => {
                self.send_cmd(FrontendCommand::RemoveAiCustomSource { source });
            }
            FlyoutAction::InstallClaudeHook => {
                self.send_cmd(FrontendCommand::InstallClaudeStatusHook);
            }
            FlyoutAction::RefreshWeather => self.send_cmd(FrontendCommand::RefreshWeather),
            FlyoutAction::ToggleWeatherUnit => {
                self.state.cfg.weather_unit = if self.state.cfg.weather_unit == "f" {
                    "c".into()
                } else {
                    "f".into()
                };
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.send_cmd(FrontendCommand::RefreshWeather);
            }
            FlyoutAction::RefreshGitHub => self.send_cmd(FrontendCommand::RefreshGitHub),
            FlyoutAction::OpenWebUrl(url) => self.send_cmd(FrontendCommand::OpenWebUrl { url }),
            FlyoutAction::RefreshScreenTime => self.send_cmd(FrontendCommand::RefreshScreenTime),
            FlyoutAction::ResetScreenTime => self.send_cmd(FrontendCommand::ResetScreenTimeToday),
            FlyoutAction::OpenStartApp(path) => {
                self.send_cmd(FrontendCommand::LaunchStartApp { path });
            }
            FlyoutAction::OpenUserFolder(kind) => {
                self.send_cmd(FrontendCommand::OpenUserFolder { kind });
            }
            FlyoutAction::OpenWinStart => self.send_cmd(FrontendCommand::OpenWindowsNativeStart),
            FlyoutAction::CalPrevMonth => {
                if self.state.cal_month <= 1 {
                    self.state.cal_month = 12;
                    self.state.cal_year -= 1;
                } else {
                    self.state.cal_month -= 1;
                }
                self.paint();
            }
            FlyoutAction::CalNextMonth => {
                if self.state.cal_month >= 12 {
                    self.state.cal_month = 1;
                    self.state.cal_year += 1;
                } else {
                    self.state.cal_month += 1;
                }
                self.paint();
            }
            FlyoutAction::CalSelectDate(iso) => {
                self.state.cal_selected_date = iso.clone();
                self.send_cmd(FrontendCommand::GetLunarDate { date: iso });
                self.paint();
            }
            FlyoutAction::CalSetTab(tab) => {
                self.hide_edit();
                self.state.cal_tab = tab;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            FlyoutAction::AddCalEvent => {
                let title = self.read_edit_text().trim().to_string();
                self.hide_edit();
                if !title.is_empty() {
                    let ev = CalendarEvent {
                        id: format!("ev_{}", Local::now().timestamp_millis()),
                        title,
                        date: self.state.cal_selected_date.clone(),
                        time: String::new(),
                        end_time: String::new(),
                        meeting_url: String::new(),
                        description: String::new(),
                        source: "local".to_string(),
                        google_id: None,
                    };
                    self.send_cmd(FrontendCommand::AddCalendarEvent {
                        event: ev,
                        push_google: self.state.calendar.google.connected,
                    });
                }
                self.paint();
            }
            FlyoutAction::DeleteCalEvent(id) => {
                self.send_cmd(FrontendCommand::DeleteCalendarEvent { id });
            }
            FlyoutAction::ExportCalEvent(id) => {
                self.send_cmd(FrontendCommand::ExportEventToWindowsCalendar { id });
            }
            FlyoutAction::SyncGoogleCal => self.send_cmd(FrontendCommand::SyncGoogleCalendar),
            FlyoutAction::ConnectGoogleCal => self.send_cmd(FrontendCommand::ConnectGoogleCalendar),
            FlyoutAction::DisconnectGoogleCal => {
                self.send_cmd(FrontendCommand::DisconnectGoogleCalendar);
            }
            FlyoutAction::OpenWinCalendar => self.send_cmd(FrontendCommand::OpenWindowsCalendar),
            FlyoutAction::AddTodo => {
                let text = self.read_edit_text().trim().to_string();
                self.hide_edit();
                if !text.is_empty() {
                    self.send_cmd(FrontendCommand::AddTodo { text });
                }
                self.paint();
            }
            FlyoutAction::ToggleTodo(id) => self.send_cmd(FrontendCommand::ToggleTodo { id }),
            FlyoutAction::DeleteTodo(id) => self.send_cmd(FrontendCommand::DeleteTodo { id }),
            FlyoutAction::CopyText(text) => self.send_cmd(FrontendCommand::CopyToClipboard { text }),
            FlyoutAction::DeleteStash(id) => self.send_cmd(FrontendCommand::DeleteStash { id }),
            FlyoutAction::RefreshClipboard => self.send_cmd(FrontendCommand::RefreshClipboard),
            FlyoutAction::CopyClipItem(id) => self.send_cmd(FrontendCommand::CopyClipboardItem { id }),
            FlyoutAction::PinClipItem(id) => {
                self.send_cmd(FrontendCommand::TogglePinClipboardItem { id });
            }
            FlyoutAction::DeleteClipItem(id) => {
                self.send_cmd(FrontendCommand::DeleteClipboardItem { id });
            }
            FlyoutAction::ClearClipboard => self.send_cmd(FrontendCommand::ClearClipboardHistory),
            FlyoutAction::OpenClipImage(path) => {
                self.send_cmd(FrontendCommand::OpenClipboardImage { path });
            }
            FlyoutAction::SettingsTab(tab) => {
                self.hide_edit();
                self.state.settings_tab = tab;
                self.state.scroll_y = 0.0;
                self.paint();
            }
            FlyoutAction::ToggleCfgBool(key) => {
                let c = &mut self.state.cfg;
                match key {
                    "start_with_windows" => c.start_with_windows = !c.start_with_windows,
                    "hide_native_taskbar" => c.hide_native_taskbar = !c.hide_native_taskbar,
                    "clock_24h" => c.clock_24h = !c.clock_24h,
                    "show_lunar_date" => c.show_lunar_date = !c.show_lunar_date,
                    "eco_mode_on_battery" => c.eco_mode_on_battery = !c.eco_mode_on_battery,
                    "hide_in_fullscreen" => c.hide_in_fullscreen = !c.hide_in_fullscreen,
                    "remember_clipboard" => c.remember_clipboard = !c.remember_clipboard,
                    "dock_enabled" => c.dock_enabled = !c.dock_enabled,
                    "dock_auto_hide" => c.dock_auto_hide = !c.dock_auto_hide,
                    "dock_lock_drag" => c.dock_lock_drag = !c.dock_lock_drag,
                    "magnify_icons" => c.magnify_icons = !c.magnify_icons,
                    "show_window_previews" => c.show_window_previews = !c.show_window_previews,
                    "show_app_labels" => c.show_app_labels = !c.show_app_labels,
                    "dock_full_width" => c.dock_full_width = !c.dock_full_width,
                    "notch_enabled" => c.notch_enabled = !c.notch_enabled,
                    "notch_auto_hide" => c.notch_auto_hide = !c.notch_auto_hide,
                    "show_media_pill" => c.show_media_pill = !c.show_media_pill,
                    "show_wallpaper_island" => c.show_wallpaper_island = !c.show_wallpaper_island,
                    "show_peripherals_on_dock" => {
                        c.show_peripherals_on_dock = !c.show_peripherals_on_dock
                    }
                    "enable_24ghz_hid_scan" => c.enable_24ghz_hid_scan = !c.enable_24ghz_hid_scan,
                    "peripheral_low_battery_alert" => {
                        c.peripheral_low_battery_alert = !c.peripheral_low_battery_alert
                    }
                    "show_ai_limits_on_dock" => c.show_ai_limits_on_dock = !c.show_ai_limits_on_dock,
                    "show_weather_on_dock" => c.show_weather_on_dock = !c.show_weather_on_dock,
                    "show_github_on_dock" => c.show_github_on_dock = !c.show_github_on_dock,
                    "screen_time_enabled" => c.screen_time_enabled = !c.screen_time_enabled,
                    "hw_cpu" => c.hardware.show_cpu = !c.hardware.show_cpu,
                    "hw_cpu_temp" => c.hardware.show_cpu_temp = !c.hardware.show_cpu_temp,
                    "hw_cpu_freq" => c.hardware.show_cpu_freq = !c.hardware.show_cpu_freq,
                    "hw_gpu" => c.hardware.show_gpu = !c.hardware.show_gpu,
                    "hw_gpu_temp" => c.hardware.show_gpu_temp = !c.hardware.show_gpu_temp,
                    "hw_gpu_freq" => c.hardware.show_gpu_freq = !c.hardware.show_gpu_freq,
                    "hw_ram" => c.hardware.show_ram = !c.hardware.show_ram,
                    "hw_disk" => c.hardware.show_disk = !c.hardware.show_disk,
                    "hw_net" => c.hardware.show_net = !c.hardware.show_net,
                    "hw_cpu_graph" => c.hardware.show_cpu_graph = !c.hardware.show_cpu_graph,
                    _ => {}
                }
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetLanguage(lang) => {
                self.state.cfg.language = lang;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetTheme(theme) => {
                self.state.cfg.theme = theme;
                self.refresh_palette();
                apply_fluent_backdrop(self.hwnd, self.pal.is_dark, &self.state.cfg.glass_style);
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetGlassStyle(style) => {
                self.state.cfg.glass_style = style.clone();
                self.refresh_palette();
                apply_fluent_backdrop(self.hwnd, self.pal.is_dark, &style);
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetDockPosition(pos) => {
                self.state.cfg.dock_position = pos;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetDockShape(shp) => {
                self.state.cfg.dock_shape = shp;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetDockAlignment(al) => {
                self.state.cfg.dock_alignment = al;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::SetMultiMonitor(mode) => {
                self.state.cfg.multi_monitor_mode = mode;
                self.send_cmd(FrontendCommand::UpdateConfig {
                    config: self.state.cfg.clone(),
                });
                self.paint();
            }
            FlyoutAction::ApplyThemePack(id) => {
                self.send_cmd(FrontendCommand::ApplyThemePack { id });
            }
            FlyoutAction::InstallThemePack(id) => {
                self.send_cmd(FrontendCommand::InstallThemePack { id });
            }
            FlyoutAction::UninstallThemePack(id) => {
                self.send_cmd(FrontendCommand::UninstallThemePack { id });
            }
            FlyoutAction::CheckUpdates => self.send_cmd(FrontendCommand::CheckForUpdates),
            FlyoutAction::InstallUpdate => self.send_cmd(FrontendCommand::InstallUpdate),
            FlyoutAction::OpenDataFolder => self.send_cmd(FrontendCommand::OpenDataFolder),
            FlyoutAction::OpenThemesFolder => self.send_cmd(FrontendCommand::OpenThemesFolder),
            FlyoutAction::QuitApp => self.send_cmd(FrontendCommand::QuitApp),
        }
        need_drag
    }
}

pub struct NativeFlyoutWindow {
    inner: Rc<RefCell<FlyoutInner>>,
}

impl NativeFlyoutWindow {
    pub fn new(d2d: Rc<D2DContext>, proxy: EventLoopProxy<AppEvent>, cfg: &AppConfig) -> Self {
        let h_inst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cls = to_wide_null("VelaNativeFlyout");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(flyout_wnd_proc),
            hInstance: h_inst.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let title = to_wide_null("Vela Flyout");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP | WS_THICKFRAME,
                0,
                0,
                420,
                576,
                None,
                None,
                Some(h_inst.into()),
                None,
            )
            .expect("Failed to create native flyout window")
        };

        let edit_cls = to_wide_null("EDIT");
        let edit_hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_cls.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                26,
                Some(hwnd),
                Some(windows::Win32::UI::WindowsAndMessaging::HMENU(EDIT_ID as *mut _)),
                Some(h_inst.into()),
                None,
            )
            .expect("Failed to create flyout edit control")
        };

        let pal = ThemePalette::from_vela_config(cfg, None, None);
        let edit_bg_brush = unsafe {
            CreateSolidBrush(if pal.is_dark {
                pal.solid.to_colorref()
            } else {
                COLORREF(0x00FFFFFF)
            })
        };

        let inner = Rc::new(RefCell::new(FlyoutInner {
            hwnd,
            edit_hwnd,
            edit_bg_brush,
            edit_is_dark: pal.is_dark,
            proxy,
            d2d,
            surface: HwndD2DSurface::new(),
            pal,
            state: FlyoutState::new(cfg),
            hits: Vec::new(),
            visible: false,
            opened_at: Instant::now() - Duration::from_secs(10),
            scale: 1.0,
            mouse_inside: false,
            last_hover_hit_idx: None,
            last_slider_paint_at: Instant::now(),
            entrance_x_px: 0,
            entrance_target_y_px: 0,
            entrance_y_anim: Animated::new(0.0),
            entrance_active: false,
            syncing_edit: false,
            mon_logical: LogicalRect {
                x: 0.0,
                y: 0.0,
                w: 1707.0,
                h: 1067.0,
            },
            win_log_x: 0.0,
            win_log_y: 0.0,
            wp_bmp: None,
        }));

        let ptr = Rc::into_raw(Rc::clone(&inner));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        }
        apply_fluent_backdrop(hwnd, pal.is_dark, &cfg.glass_style);
        Self { inner }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_at(
        &self,
        x_log: f64,
        y_log: f64,
        w_log: f64,
        h_log: f64,
        dpi_scale: f64,
        mon: LogicalRect,
        panel: &str,
        sub_panel: Option<String>,
    ) {
        let hwnd = {
            let mut inner = self.inner.borrow_mut();
            inner.hide_edit();
            inner.scale = dpi_scale.max(0.5);
            inner.mon_logical = mon;
            inner.win_log_x = x_log as f32;
            inner.win_log_y = y_log as f32;
            inner.state.active_panel = panel.to_string();
            inner.state.sub_panel = sub_panel;
            inner.state.scroll_y = 0.0;
            inner.state.hover_pt = None;
            inner.state.wifi_pw_ssid = None;
            inner.visible = true;
            inner.opened_at = Instant::now();
            inner.last_hover_hit_idx = None;
            apply_fluent_backdrop(inner.hwnd, inner.pal.is_dark, &inner.state.cfg.glass_style);
            let x_px = (x_log * inner.scale).round() as i32;
            let y_px = (y_log * inner.scale).round() as i32;
            let w_px = (w_log * inner.scale).round().max(1.0) as i32;
            let h_px = (h_log * inner.scale).round().max(1.0) as i32;
            // Smooth spring slide-in (16 DIP rise from dock edge; keeps DWM Mica/Acrylic intact).
            let slide_px = (16.0 * inner.scale).round() as f32;
            let start_y_off = if inner.state.cfg.dock_position == "top" {
                -slide_px
            } else {
                slide_px
            };
            inner.entrance_x_px = x_px;
            inner.entrance_target_y_px = y_px;
            inner.entrance_y_anim.set(start_y_off);
            let now = Instant::now();
            inner.entrance_active = inner.entrance_y_anim.go(now, 0.0, tokens::PANEL);
            unsafe {
                let _ = SetWindowPos(
                    inner.hwnd,
                    Some(HWND_TOPMOST),
                    x_px,
                    y_px + start_y_off.round() as i32,
                    w_px,
                    h_px,
                    SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(inner.hwnd, SW_SHOW);
                if inner.entrance_active {
                    let _ = SetTimer(Some(inner.hwnd), TIMER_ENTRANCE, 10, None);
                }
            }
            inner.hwnd
        };
        force_foreground_window(hwnd);
        if let Ok(mut inner) = self.inner.try_borrow_mut() {
            inner.paint();
        }
    }

    pub fn close(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.visible {
            inner.hide_edit();
            inner.visible = false;
            inner.state.dragging_slider = None;
            inner.last_hover_hit_idx = None;
            if inner.entrance_active {
                inner.entrance_active = false;
                unsafe {
                    let _ = KillTimer(Some(inner.hwnd), TIMER_ENTRANCE);
                }
            }
            unsafe {
                let _ = ShowWindow(inner.hwnd, SW_HIDE);
            }
            // Keep surface & image cache warm so reopening panels feels instant (like Smooth).
        }
    }

    pub fn apply_backdrop(&self, glass_style: &str, theme: &str) {
        let mut inner = self.inner.borrow_mut();
        let is_dark = theme != "frosted-light";
        inner.state.cfg.glass_style = glass_style.to_string();
        apply_fluent_backdrop(inner.hwnd, is_dark, glass_style);
        if inner.visible {
            inner.paint();
        }
    }

    pub fn begin_drag(&self) {
        let hwnd = self.inner.borrow().hwnd;
        unsafe {
            let _ = ReleaseCapture();
            let _ = SendMessageW(
                hwnd,
                WM_NCLBUTTONDOWN,
                Some(WPARAM(HTCAPTION as usize)),
                Some(LPARAM(0)),
            );
        }
    }

    pub fn handle_event(&self, event: &BackendEvent) {
        let mut inner = self.inner.borrow_mut();
        match event {
            BackendEvent::ConfigUpdated { config } => {
                let prev_style = inner.state.cfg.glass_style.clone();
                let prev_dark = inner.pal.is_dark;
                inner.state.cfg = config.clone();
                inner.refresh_palette();
                if prev_style != inner.state.cfg.glass_style || prev_dark != inner.pal.is_dark {
                    apply_fluent_backdrop(
                        inner.hwnd,
                        inner.pal.is_dark,
                        &inner.state.cfg.glass_style,
                    );
                }
            }
            BackendEvent::Media { data } => inner.state.media = data.clone(),
            BackendEvent::ActiveTheme { pack } => {
                inner.state.active_pack = pack.clone();
                inner.refresh_palette();
            }
            BackendEvent::System { data } => {
                inner.state.system = Some(data.clone());
                inner.refresh_palette();
            }
            BackendEvent::Audio { data } => inner.state.audio = data.clone(),
            BackendEvent::AudioLevel {
                master_volume,
                master_muted,
            } => {
                inner.state.audio.master_volume = *master_volume;
                inner.state.audio.master_muted = *master_muted;
            }
            BackendEvent::Monitors { monitors } => inner.state.monitors = monitors.clone(),
            BackendEvent::Wifi { data } => inner.state.wifi = data.clone(),
            BackendEvent::Bluetooth { data } => inner.state.bt = data.clone(),
            BackendEvent::Peripherals { data } => inner.state.peripherals = data.clone(),
            BackendEvent::AiLimits { data } => inner.state.ai_limits = data.clone(),
            BackendEvent::Weather { data } => inner.state.weather = data.clone(),
            BackendEvent::GitHub { data } => inner.state.github = data.clone(),
            BackendEvent::ScreenTime { data } => inner.state.screen_time = data.clone(),
            BackendEvent::Calendar { data } => inner.state.calendar = data.clone(),
            BackendEvent::LunarDateResult { lunar, .. } => {
                inner.state.calendar.today_lunar = lunar.clone();
            }
            BackendEvent::Wallpapers { data } => inner.state.wallpapers = data.clone(),
            BackendEvent::ClipboardHistory { items, enabled } => {
                inner.state.clipboard_items = items.clone();
                inner.state.clipboard_enabled = *enabled;
            }
            BackendEvent::StartApps { apps, username } => {
                inner.state.start_apps = apps.clone();
                inner.state.start_username = username.clone();
            }
            BackendEvent::BackgroundApps { apps } => inner.state.bg_apps = apps.clone(),
            BackendEvent::Keyboard { data } => inner.state.keyboard = Some(data.clone()),
            BackendEvent::Telemetry { data } => inner.state.telemetry = Some(data.clone()),
            BackendEvent::ThemeStore {
                active_id,
                active_pack,
                packs,
            } => {
                inner.state.active_theme_id = active_id.clone();
                inner.state.active_pack = active_pack.clone();
                inner.state.theme_packs = packs.clone();
                inner.refresh_palette();
            }
            BackendEvent::UpdateStatus { data } => inner.state.update_status = data.clone(),
            BackendEvent::Toast { message, kind } => {
                inner.state.toast = Some((
                    message.clone(),
                    kind.clone(),
                    Instant::now() + Duration::from_secs(3),
                ));
            }
            BackendEvent::FlyoutPanel { panel, sub_panel } => {
                if !panel.is_empty() {
                    inner.state.active_panel = panel.clone();
                    inner.state.sub_panel = sub_panel.clone();
                }
            }
            _ => return,
        }
        if inner.visible {
            inner.paint();
        }
    }
}

impl Drop for NativeFlyoutWindow {
    fn drop(&mut self) {
        let (hwnd, brush) = {
            let inner = self.inner.borrow();
            (inner.hwnd, inner.edit_bg_brush)
        };
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ENTRANCE);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<FlyoutInner>;
            let _ = DestroyWindow(hwnd);
            if !brush.0.is_null() {
                let _ = DeleteObject(brush.into());
            }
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

unsafe extern "system" fn flyout_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wp.0 != 0 {
        return LRESULT(0);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<FlyoutInner>;
    if !ptr.is_null() {
        let cell = &*ptr;
        match msg {
            WM_PAINT => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    inner.paint();
                }
                let _ = ValidateRect(Some(hwnd), None);
                return LRESULT(0);
            }
            WM_CTLCOLOREDIT => {
                if let Ok(inner) = cell.try_borrow() {
                    let hdc = HDC(wp.0 as *mut _);
                    if inner.pal.is_dark {
                        SetTextColor(hdc, COLORREF(0x00F6F6F8));
                        SetBkColor(hdc, inner.pal.solid.to_colorref());
                    } else {
                        SetTextColor(hdc, COLORREF(0x0016161A));
                        SetBkColor(hdc, COLORREF(0x00FFFFFF));
                    }
                    return LRESULT(inner.edit_bg_brush.0 as isize);
                }
            }
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as usize;
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                if id == EDIT_ID && code == EN_CHANGE {
                    if let Ok(mut inner) = cell.try_borrow_mut() {
                        inner.on_edit_changed();
                    }
                    return LRESULT(0);
                }
            }
            WM_ACTIVATE => {
                let state = (wp.0 & 0xFFFF) as u32;
                if state == WA_INACTIVE {
                    let other = HWND(lp.0 as *mut _);
                    if let Ok(inner) = cell.try_borrow() {
                        let is_child = !other.0.is_null()
                            && (other == inner.edit_hwnd || IsChild(hwnd, other).as_bool());
                        if !is_child
                            && inner.visible
                            && inner.state.active_panel != "settings"
                            && inner.opened_at.elapsed() > Duration::from_millis(260)
                        {
                            let _ = inner.proxy.send_event(AppEvent::FlyoutFocusLost);
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (px, py) = lparam_xy(lp);
                    let fx = px as f32 / inner.scale as f32;
                    let fy = py as f32 / inner.scale as f32;
                    inner.state.hover_pt = Some((fx, fy));
                    if !inner.mouse_inside {
                        inner.mouse_inside = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    if let Some((kind, rc)) = inner.state.dragging_slider {
                        if inner.last_slider_paint_at.elapsed() >= Duration::from_millis(12) {
                            inner.last_slider_paint_at = Instant::now();
                            inner.apply_slider(kind, rc, fx);
                        }
                    } else {
                        // Only repaint when hovered interactive rect changes (coalesces 1000Hz mouse storms).
                        let cur_idx = inner.hits.iter().rposition(|(rc, _)| rc.contains(fx, fy));
                        if cur_idx != inner.last_hover_hit_idx {
                            inner.last_hover_hit_idx = cur_idx;
                            inner.paint();
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    inner.mouse_inside = false;
                    inner.state.hover_pt = None;
                    let had_hover = inner.last_hover_hit_idx.take().is_some();
                    if inner.state.dragging_slider.is_none() && had_hover {
                        inner.paint();
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let mut need_drag = false;
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (px, py) = lparam_xy(lp);
                    let fx = px as f32 / inner.scale as f32;
                    let fy = py as f32 / inner.scale as f32;
                    // Reverse hit-test so top buttons win over background cards/headers
                    let hit = inner
                        .hits
                        .iter()
                        .rev()
                        .find(|(rc, _)| rc.contains(fx, fy))
                        .map(|(_, a)| a.clone());
                    if let Some(act) = hit {
                        need_drag = inner.execute_action(act, fx);
                    }
                }
                if need_drag {
                    let _ = ReleaseCapture();
                    let _ = SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(0)),
                    );
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    if inner.state.dragging_slider.take().is_some() {
                        let _ = ReleaseCapture();
                    }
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
                    let _ = ScreenToClient(hwnd, &mut pt);
                    let step = if delta > 0 { -48.0 } else { 48.0 };
                    let next = (inner.state.scroll_y + step).clamp(0.0, inner.state.max_scroll);
                    if (next - inner.state.scroll_y).abs() > 0.5 {
                        inner.state.scroll_y = next;
                        inner.hide_edit();
                        inner.paint();
                    }
                }
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == TIMER_ENTRANCE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let now = Instant::now();
                    let y_off = inner.entrance_y_anim.value(now).round() as i32;
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        inner.entrance_x_px,
                        inner.entrance_target_y_px + y_off,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                    if inner.entrance_y_anim.finalize_if_settled(now) || inner.entrance_y_anim.settled(now) {
                        inner.entrance_active = false;
                        let _ = KillTimer(Some(hwnd), TIMER_ENTRANCE);
                    }
                }
                return LRESULT(0);
            }
            WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    if inner.state.sub_panel.is_some() {
                        inner.state.sub_panel = None;
                        inner.state.scroll_y = 0.0;
                        inner.paint();
                    } else {
                        inner.send_cmd(FrontendCommand::CloseFlyout);
                    }
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
