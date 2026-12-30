use crate::config::AppConfig;
use crate::ipc::{ThemePack, WallpaperAccent};
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWCP_ROUND, DWMWA_BORDER_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId,
    SetForegroundWindow, SetWindowPos, ASFW_ANY, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbColor {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    pub const fn rgb_hex(hex: u32) -> Self {
        Self::rgba(
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
            255,
        )
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self {
            r: m(self.r, other.r),
            g: m(self.g, other.g),
            b: m(self.b, other.b),
            a: m(self.a, other.a),
        }
    }

    pub fn luminance(self) -> f32 {
        let f = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(self.r) + 0.7152 * f(self.g) + 0.0722 * f(self.b)
    }

    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    pub fn hsl(self) -> (f32, f32, f32) {
        let mx = self.r.max(self.g).max(self.b);
        let mn = self.r.min(self.g).min(self.b);
        let l = (mx + mn) * 0.5;
        let d = mx - mn;
        if d < 1e-5 {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5);
        let h = if mx == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if mx == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h * 60.0, s.min(1.0), l)
    }

    pub fn from_hsl(h: f32, s: f32, l: f32) -> Self {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c * 0.5;
        Self {
            r: (r + m).clamp(0.0, 1.0),
            g: (g + m).clamp(0.0, 1.0),
            b: (b + m).clamp(0.0, 1.0),
            a: 1.0,
        }
    }

    pub fn readable_on_dark(mut self) -> Self {
        let dark_bg = Self::rgb_hex(0x131318);
        let white = Self::rgb_hex(0xFFFFFF);
        for _ in 0..8 {
            if self.contrast(dark_bg) >= 5.0 {
                break;
            }
            self = self.mix(white, 0.08);
        }
        self
    }

    pub fn to_colorref(self) -> COLORREF {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        COLORREF(r | (g << 8) | (b << 16))
    }

    pub const fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().trim_start_matches('#');
        let bytes = if s.len() == 6 {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            (r, g, b, 255)
        } else if s.len() == 8 {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            (r, g, b, a)
        } else {
            return None;
        };
        Some(Self::rgba(bytes.0, bytes.1, bytes.2, bytes.3))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub glass_bg: RgbColor,
    pub glass_top: RgbColor,
    pub glass_bottom: RgbColor,
    pub solid: RgbColor,
    pub rim_top: RgbColor,
    pub rim_bottom: RgbColor,
    pub glass_border: RgbColor,
    pub shadow: RgbColor,
    pub surface: RgbColor,
    pub surface_hover: RgbColor,
    pub card_surface: RgbColor,
    pub card_surface_hover: RgbColor,
    pub card_border: RgbColor,
    pub well: RgbColor,
    pub raised: RgbColor,
    pub glow: RgbColor,
    pub control_subtle: RgbColor,
    pub control_hover: RgbColor,
    pub progress_track: RgbColor,
    pub border_subtle: RgbColor,
    pub frame_bg: RgbColor,
    pub text_primary: RgbColor,
    pub text_secondary: RgbColor,
    pub text_muted: RgbColor,
    pub accent: RgbColor,
    pub on_accent: RgbColor,
    pub ok: RgbColor,
    pub warn: RgbColor,
    pub info: RgbColor,
    pub purple: RgbColor,
    pub rose: RgbColor,
    pub danger: RgbColor,
    pub danger_bg: RgbColor,
}

impl ThemePalette {
    pub fn from_vela_config(
        cfg: &AppConfig,
        system_accent: Option<&WallpaperAccent>,
        pack: Option<&ThemePack>,
    ) -> Self {
        let theme_id = pack
            .map(|p| {
                if p.base_theme.is_empty() {
                    cfg.theme.as_str()
                } else {
                    p.base_theme.as_str()
                }
            })
            .unwrap_or(cfg.theme.as_str());

        let is_light = theme_id == "frosted-light";
        let is_oled = theme_id == "intip-black";
        let tint = cfg.glass_tint.clamp(0.30, 1.0) as f32;

        // Determine accent: preserve explicit hex accents verbatim; lift wallpaper accents in dark mode.
        let explicit_hex = pack
            .map(|p| p.accent_color.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if !cfg.accent_color.is_empty() && cfg.accent_color != "windows" {
                    Some(cfg.accent_color.as_str())
                } else {
                    None
                }
            });

        let mut accent = if let Some(c) = explicit_hex.and_then(RgbColor::from_hex) {
            c
        } else if let Some(sa) = system_accent {
            let raw = RgbColor::rgba(sa.accent_r, sa.accent_g, sa.accent_b, 255);
            if is_light {
                raw
            } else {
                let (h, s, l) = raw.hsl();
                RgbColor::from_hsl(h, s.clamp(0.55, 0.85), l.clamp(0.58, 0.68)).readable_on_dark()
            }
        } else {
            RgbColor::rgb_hex(0x83ABFF)
        };

        if is_light && explicit_hex.is_none() {
            let white = RgbColor::rgb_hex(0xFFFFFF);
            let black = RgbColor::rgb_hex(0x000000);
            for _ in 0..8 {
                if accent.contrast(white) >= 4.5 {
                    break;
                }
                accent = accent.mix(black, 0.06);
            }
        }

        let dark_ink = RgbColor::rgb_hex(0x101014);
        let white = RgbColor::rgb_hex(0xFFFFFF);
        let on_accent = if is_light && explicit_hex.is_none() {
            white
        } else if accent.contrast(dark_ink) >= accent.contrast(white) {
            dark_ink
        } else {
            white
        };

        // Optional theme pack --tint-r/g/b override for base hue.
        let pack_tint_hue = pack.and_then(|p| {
            let r = p.vars.get("--tint-r")?.trim().parse::<u8>().ok()?;
            let g = p.vars.get("--tint-g")?.trim().parse::<u8>().ok()?;
            let b = p.vars.get("--tint-b")?.trim().parse::<u8>().ok()?;
            Some(RgbColor::rgba(r, g, b, 255).hsl().0)
        });
        let h = pack_tint_hue.unwrap_or_else(|| accent.hsl().0);

        if is_light {
            // Exact Smooth light glass formula (crates/shapes/src/color.rs):
            // White glass needs more body than black, or a dark wallpaper makes it look dirty.
            let lt_strength = 1.0 - (1.0 - tint) * 0.62;
            let base = RgbColor::from_hsl(h, 0.30, 0.97);
            let glass_top = base.with_alpha(lt_strength);
            let glass_bottom = base
                .mix(RgbColor::from_hsl(h, 0.35, 0.90), 0.6)
                .with_alpha((lt_strength + 0.06).min(1.0));
            let solid = RgbColor::from_hsl(h, 0.16, 0.95);
            let glass_bg = glass_top.mix(glass_bottom, 0.5).with_alpha(lt_strength);
            Self {
                is_dark: false,
                glass_bg,
                glass_top,
                glass_bottom,
                solid,
                rim_top: RgbColor::rgba(255, 255, 255, 179),
                rim_bottom: RgbColor::rgba(255, 255, 255, 54),
                glass_border: RgbColor::rgba(255, 255, 255, 148),
                shadow: RgbColor::rgba(15, 23, 42, 42),
                surface: RgbColor::rgba(255, 255, 255, 117),
                surface_hover: RgbColor::rgba(255, 255, 255, 196),
                card_surface: RgbColor::rgba(255, 255, 255, 117),
                card_surface_hover: RgbColor::rgba(255, 255, 255, 196),
                card_border: RgbColor::rgba(255, 255, 255, 0),
                well: RgbColor::rgba(0, 0, 0, 14),
                raised: RgbColor::rgba(255, 255, 255, 224),
                glow: RgbColor::rgba(0, 0, 0, 11),
                control_subtle: RgbColor::rgba(0, 0, 0, 20),
                control_hover: RgbColor::rgba(0, 0, 0, 33),
                progress_track: RgbColor::rgba(0, 0, 0, 20),
                border_subtle: RgbColor::rgba(0, 0, 0, 20),
                frame_bg: RgbColor::rgba(0, 0, 0, 14),
                text_primary: RgbColor::rgb_hex(0x16161A),
                text_secondary: RgbColor::rgba(0, 0, 0, 173),
                text_muted: RgbColor::rgba(0, 0, 0, 143),
                accent,
                on_accent,
                ok: RgbColor::rgb_hex(0x16A34A),
                warn: RgbColor::rgb_hex(0xB45309),
                info: RgbColor::rgb_hex(0x0284C7),
                purple: RgbColor::rgb_hex(0x7C3AED),
                rose: RgbColor::rgb_hex(0xE11D48),
                danger: RgbColor::rgb_hex(0xDC2626),
                danger_bg: RgbColor::rgba(248, 113, 113, 56),
            }
        } else if is_oled {
            let top_a = tint;
            let bot_a = (tint + 0.08).min(1.0);
            let glass_top = RgbColor::from_hsl(h, 0.12, 0.035).with_alpha(top_a);
            let glass_bottom = RgbColor::rgba(5, 5, 7, 255).with_alpha(bot_a);
            let solid = RgbColor::rgba(8, 8, 10, 255);
            let glass_bg = glass_top.mix(glass_bottom, 0.5).with_alpha(tint);
            Self {
                is_dark: true,
                glass_bg,
                glass_top,
                glass_bottom,
                solid,
                rim_top: RgbColor::rgba(255, 255, 255, 46),
                rim_bottom: RgbColor::rgba(255, 255, 255, 14),
                glass_border: RgbColor::rgba(255, 255, 255, 30),
                shadow: RgbColor::rgba(0, 0, 0, 140),
                surface: RgbColor::rgba(255, 255, 255, 17),
                surface_hover: RgbColor::rgba(255, 255, 255, 28),
                card_surface: RgbColor::rgba(255, 255, 255, 17),
                card_surface_hover: RgbColor::rgba(255, 255, 255, 28),
                card_border: RgbColor::rgba(255, 255, 255, 0),
                well: RgbColor::rgba(255, 255, 255, 17),
                raised: RgbColor::rgba(255, 255, 255, 43),
                glow: RgbColor::rgba(255, 255, 255, 17),
                control_subtle: RgbColor::rgba(255, 255, 255, 31),
                control_hover: RgbColor::rgba(255, 255, 255, 43),
                progress_track: RgbColor::rgba(255, 255, 255, 31),
                border_subtle: RgbColor::rgba(255, 255, 255, 23),
                frame_bg: RgbColor::rgba(0, 0, 0, 140),
                text_primary: RgbColor::rgb_hex(0xF6F6F8),
                text_secondary: RgbColor::rgba(255, 255, 255, 168),
                text_muted: RgbColor::rgba(255, 255, 255, 112),
                accent,
                on_accent,
                ok: RgbColor::rgb_hex(0x4ADE80),
                warn: RgbColor::rgb_hex(0xFBBF24),
                info: RgbColor::rgb_hex(0x38BDF8),
                purple: RgbColor::rgb_hex(0xA78BFA),
                rose: RgbColor::rgb_hex(0xFB7185),
                danger: RgbColor::rgb_hex(0xF87171),
                danger_bg: RgbColor::rgba(248, 113, 113, 64),
            }
        } else {
            // Exact Smooth dark glass formula (crates/shapes/src/color.rs).
            let top_a = tint;
            let bot_a = (tint + 0.08).min(1.0);
            let glass_top = RgbColor::from_hsl(h, 0.16, 0.075).with_alpha(top_a);
            let glass_bottom = RgbColor::from_hsl(h, 0.20, 0.055).with_alpha(bot_a);
            let solid = RgbColor::from_hsl(h, 0.10, 0.09);
            let glass_bg = glass_top.mix(glass_bottom, 0.5).with_alpha(tint);
            Self {
                is_dark: true,
                glass_bg,
                glass_top,
                glass_bottom,
                solid,
                rim_top: RgbColor::rgba(255, 255, 255, 46),
                rim_bottom: RgbColor::rgba(255, 255, 255, 14),
                glass_border: RgbColor::rgba(255, 255, 255, 32),
                shadow: RgbColor::rgba(0, 0, 0, 118),
                surface: RgbColor::rgba(255, 255, 255, 17),
                surface_hover: RgbColor::rgba(255, 255, 255, 28),
                card_surface: RgbColor::rgba(255, 255, 255, 17),
                card_surface_hover: RgbColor::rgba(255, 255, 255, 28),
                card_border: RgbColor::rgba(255, 255, 255, 0),
                well: RgbColor::rgba(255, 255, 255, 17),
                raised: RgbColor::rgba(255, 255, 255, 43),
                glow: RgbColor::rgba(255, 255, 255, 17),
                control_subtle: RgbColor::rgba(255, 255, 255, 31),
                control_hover: RgbColor::rgba(255, 255, 255, 43),
                progress_track: RgbColor::rgba(255, 255, 255, 31),
                border_subtle: RgbColor::rgba(255, 255, 255, 23),
                frame_bg: RgbColor::rgba(0, 0, 0, 72),
                text_primary: RgbColor::rgb_hex(0xF6F6F8),
                text_secondary: RgbColor::rgba(255, 255, 255, 168),
                text_muted: RgbColor::rgba(255, 255, 255, 112),
                accent,
                on_accent,
                ok: RgbColor::rgb_hex(0x4ADE80),
                warn: RgbColor::rgb_hex(0xFBBF24),
                info: RgbColor::rgb_hex(0x38BDF8),
                purple: RgbColor::rgb_hex(0xA78BFA),
                rose: RgbColor::rgb_hex(0xFB7185),
                danger: RgbColor::rgb_hex(0xF87171),
                danger_bg: RgbColor::rgba(248, 113, 113, 64),
            }
        }
    }

    pub fn battery_color(&self, pct: Option<u8>, charging: &str) -> RgbColor {
        if charging == "charging" || charging == "full" {
            return self.ok;
        }
        match pct {
            Some(p) if p <= 15 => self.danger,
            Some(p) if p <= 35 => self.warn,
            Some(_) => self.text_primary,
            None => self.text_muted,
        }
    }
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self::from_vela_config(&AppConfig::default(), None, None)
    }
}

pub fn apply_fluent_backdrop(hwnd: HWND, is_dark: bool, glass_style: &str) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let dark: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            4,
        );

        let corner: i32 = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            4,
        );

        // Only Mica uses DWM system backdrop; Smooth wallpaper glass (`live`) draws its own crisp blurred layer.
        let backdrop: i32 = match glass_style {
            "mica" => DWMSBT_TABBEDWINDOW.0,
            "acrylic" => DWMSBT_TRANSIENTWINDOW.0,
            _ => DWMSBT_NONE.0,
        };

        let margins = if backdrop != DWMSBT_NONE.0 {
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
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const c_void,
            4,
        );
        if glass_style == "mica" && hr.is_err() {
            let fallback: i32 = DWMSBT_MAINWINDOW.0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &fallback as *const _ as *const c_void,
                4,
            );
        }

        // DWMWA_COLOR_NONE lets our Direct2D Smooth top-lit glass rim render cleanly.
        let border = COLORREF(0xFFFFFFFE);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const _ as *const c_void,
            4,
        );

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

pub fn force_foreground_window(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let attached = fg_tid != 0
            && fg_tid != cur_tid
            && AttachThreadInput(fg_tid, cur_tid, true).as_bool();

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));

        if attached {
            let _ = AttachThreadInput(fg_tid, cur_tid, false);
        }
    }
}
