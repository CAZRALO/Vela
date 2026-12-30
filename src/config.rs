use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PeripheralOverride {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedApp {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareBarConfig {
    pub show_net: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_gpu: bool,
    pub show_temps: bool,
    pub show_in_notch: bool,
    pub show_in_dock: bool,
    #[serde(default = "default_true")]
    pub show_disk: bool,
    #[serde(default = "default_true")]
    pub show_cpu_temp: bool,
    #[serde(default = "default_true")]
    pub show_gpu_temp: bool,
    #[serde(default = "default_true")]
    pub show_cpu_freq: bool,
    #[serde(default = "default_true")]
    pub show_gpu_freq: bool,
    #[serde(default)]
    pub show_cpu_graph: bool,
}

impl Default for HardwareBarConfig {
    fn default() -> Self {
        Self {
            show_net: true,
            show_cpu: true,
            show_ram: true,
            show_gpu: true,
            show_temps: true,
            show_in_notch: true,
            show_in_dock: true,
            show_disk: true,
            show_cpu_temp: true,
            show_gpu_temp: true,
            show_cpu_freq: true,
            show_gpu_freq: true,
            show_cpu_graph: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GoogleCalendarConfig {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub ics_url: String,
    #[serde(default)]
    pub enabled: bool,
}

pub const CURRENT_PINS_VERSION: u32 = 2;

fn default_true() -> bool {
    true
}

fn default_glass_style() -> String {
    "live".to_string()
}

fn default_glass_tint() -> f64 {
    0.62
}

fn default_motion_style() -> String {
    "springy".to_string()
}

fn default_motion_speed() -> String {
    "normal".to_string()
}

fn default_dock_position() -> String {
    "bottom".to_string()
}

fn default_focus_minutes() -> u32 {
    25
}

fn default_bar_height() -> u32 {
    40
}

fn default_native_taskbar_style() -> String {
    "default".to_string()
}

fn default_multi_monitor_mode() -> String {
    "all".to_string()
}

fn default_dock_shape() -> String {
    "islands".to_string()
}

fn default_dock_alignment() -> String {
    "center".to_string()
}

fn default_dock_island_gap() -> u32 {
    8
}

fn default_dock_icon_gap() -> u32 {
    6
}

fn default_dock_corner_radius() -> u32 {
    14
}

fn default_ai_dock_style() -> String {
    "logo_pct".to_string()
}

fn default_ai_panel_layout() -> String {
    "bars".to_string()
}

fn default_ai_count_mode() -> String {
    "left".to_string()
}

fn default_weather_unit() -> String {
    "c".to_string()
}

fn default_update_repo() -> String {
    "CAZRALO/Vela".to_string()
}

pub fn sanitize_tray_exe_list(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        let key = raw.trim().trim_matches('"').to_ascii_lowercase();
        let norm = key.rsplit(['\\', '/']).next().unwrap_or(&key).to_string();
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
        if out.len() >= 24 {
            break;
        }
    }
    out
}

pub fn sanitize_peripheral_icon(icon: &str) -> String {
    match icon.trim().to_ascii_lowercase().as_str() {
        "mouse" | "keyboard" | "headset" | "earbuds" | "gamepad" | "stylus" | "speaker"
        | "phone" | "generic" => icon.trim().to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn sanitize_custom_css(css: &str) -> String {
    // Strip </style> (case-insensitive) to prevent escaping the injected <style> element.
    let mut out = String::with_capacity(css.len().min(65536));
    let lower = css.to_ascii_lowercase();
    let mut i = 0usize;
    while i < css.len() {
        if let Some(rel) = lower[i..].find("</style") {
            let end = i + rel;
            out.push_str(&css[i..end]);
            i = end + "</style".len();
            if let Some(gt) = lower[i..].find('>') {
                i += gt + 1;
            }
        } else {
            out.push_str(&css[i..]);
            break;
        }
    }
    if out.len() > 65536 {
        let mut cut = 65536;
        while !out.is_char_boundary(cut) && cut > 0 {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

pub fn sanitize_theme_id(id: &str) -> String {
    let cleaned: String = id
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    cleaned
}

pub const DEFAULT_DOCK_ORDER: &[&str] = &[
    "apps",
    "media",
    "wallpaper",
    "hw",
    "insights",
    "sys",
    "clock",
];

fn default_dock_order() -> Vec<String> {
    DEFAULT_DOCK_ORDER.iter().map(|s| (*s).to_string()).collect()
}

pub fn sanitize_dock_order(order: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(DEFAULT_DOCK_ORDER.len());
    for item in order {
        if DEFAULT_DOCK_ORDER.contains(&item.as_str()) && !out.contains(item) {
            out.push(item.clone());
        }
    }
    for &id in DEFAULT_DOCK_ORDER {
        if !out.iter().any(|x| x == id) {
            out.push(id.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub language: String,
    pub theme: String,
    pub greeting_name: String,
    pub dock_icon_size: u32,
    pub dock_magnification: f64,
    pub notch_enabled: bool,
    pub notch_hover_expand: bool,
    #[serde(default = "default_true")]
    pub notch_auto_hide: bool,
    #[serde(default = "default_true")]
    pub hide_in_fullscreen: bool,
    #[serde(default = "default_true")]
    pub eco_mode_on_battery: bool,
    pub dock_enabled: bool,
    pub hide_native_taskbar: bool,
    pub show_lunar_date: bool,
    pub start_with_windows: bool,
    #[serde(default)]
    pub pins_version: u32,
    // Smooth parity preferences
    #[serde(default = "default_true")]
    pub clock_24h: bool,
    #[serde(default = "default_true")]
    pub week_starts_monday: bool,
    #[serde(default = "default_glass_style")]
    pub glass_style: String,
    #[serde(default = "default_glass_tint")]
    pub glass_tint: f64,
    #[serde(default)]
    pub accent_color: String,
    #[serde(default = "default_motion_style")]
    pub motion_style: String,
    #[serde(default = "default_motion_speed")]
    pub motion_speed: String,
    #[serde(default = "default_true")]
    pub marquee_titles: bool,
    #[serde(default = "default_true")]
    pub album_color: bool,
    #[serde(default = "default_dock_position")]
    pub dock_position: String,
    #[serde(default = "default_true")]
    pub show_media_pill: bool,
    #[serde(default = "default_true")]
    pub show_wallpaper_island: bool,
    #[serde(default = "default_true")]
    pub show_tray_pill: bool,
    #[serde(default = "default_true")]
    pub show_lang_pill: bool,
    #[serde(default = "default_true")]
    pub show_desktop_btn: bool,
    #[serde(default = "default_true")]
    pub magnify_icons: bool,
    #[serde(default = "default_true")]
    pub show_app_labels: bool,
    #[serde(default)]
    pub middle_click_closes: bool,
    #[serde(default = "default_focus_minutes")]
    pub focus_minutes: u32,
    #[serde(default = "default_true")]
    pub remember_clipboard: bool,
    #[serde(default = "default_bar_height")]
    pub bar_height: u32,
    #[serde(default = "default_native_taskbar_style")]
    pub native_taskbar_style: String,
    #[serde(default = "default_dock_order")]
    pub dock_order: Vec<String>,
    // v0.3 features: Multi-monitor, Live Window Preview, Pill Alerts, Theme Store
    #[serde(default = "default_multi_monitor_mode")]
    pub multi_monitor_mode: String,
    #[serde(default = "default_true")]
    pub show_window_previews: bool,
    #[serde(default = "default_true")]
    pub show_pill_notifications: bool,
    #[serde(default = "default_true")]
    pub detect_otp_on_pill: bool,
    #[serde(default = "default_true")]
    pub detect_screenshots_on_pill: bool,
    #[serde(default)]
    pub active_theme_id: String,
    #[serde(default)]
    pub custom_css: String,
    // Peripheral Battery & Device Hub integration
    #[serde(default = "default_true")]
    pub show_peripherals_on_dock: bool,
    #[serde(default = "default_true")]
    pub enable_24ghz_hid_scan: bool,
    #[serde(default = "default_true")]
    pub enable_ble_gatt_probe: bool,
    #[serde(default = "default_true")]
    pub peripheral_low_battery_alert: bool,
    // Win-key hook
    #[serde(default = "default_true")]
    pub intercept_win_key: bool,
    #[serde(default)]
    pub intercept_win_v: bool,
    // Expanded Taskbar layout
    #[serde(default = "default_dock_shape")]
    pub dock_shape: String,
    #[serde(default = "default_dock_alignment")]
    pub dock_alignment: String,
    #[serde(default)]
    pub dock_full_width: bool,
    #[serde(default)]
    pub dock_pin_system_right: bool,
    #[serde(default = "default_dock_island_gap")]
    pub dock_island_gap: u32,
    #[serde(default = "default_dock_icon_gap")]
    pub dock_icon_gap: u32,
    #[serde(default = "default_dock_corner_radius")]
    pub dock_corner_radius: u32,
    #[serde(default)]
    pub dock_lock_drag: bool,
    #[serde(default)]
    pub dock_auto_hide: bool,
    // AI Quota limits
    #[serde(default = "default_true")]
    pub show_ai_limits_on_dock: bool,
    #[serde(default = "default_ai_dock_style")]
    pub ai_dock_style: String,
    #[serde(default = "default_ai_panel_layout")]
    pub ai_panel_layout: String,
    #[serde(default = "default_ai_count_mode")]
    pub ai_count_mode: String,
    #[serde(default = "default_true")]
    pub ai_enable_antigravity_cli: bool,
    #[serde(default = "default_true")]
    pub ai_enable_muse_cli: bool,
    #[serde(default = "default_true")]
    pub ai_low_quota_alert: bool,
    #[serde(default)]
    pub ai_custom_sources: Vec<String>,
    // Weather / GitHub / Screen Time
    #[serde(default = "default_true")]
    pub show_weather_on_dock: bool,
    #[serde(default)]
    pub weather_city: String,
    #[serde(default = "default_weather_unit")]
    pub weather_unit: String,
    #[serde(default = "default_true")]
    pub show_github_on_dock: bool,
    #[serde(default)]
    pub github_username: String,
    #[serde(default)]
    pub github_token: String,
    #[serde(default = "default_true")]
    pub show_screen_time_on_dock: bool,
    #[serde(default = "default_true")]
    pub screen_time_enabled: bool,
    // Pinned native tray apps & Bluetooth/peripheral overrides
    #[serde(default)]
    pub pinned_tray_apps: Vec<String>,
    #[serde(default)]
    pub peripheral_overrides: HashMap<String, PeripheralOverride>,
    // Auto-updater
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_update_repo")]
    pub update_repo: String,
    pub hardware: HardwareBarConfig,
    pub google_calendar: GoogleCalendarConfig,
    pub pinned_apps: Vec<PinnedApp>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: "vi".to_string(),
            theme: "adaptive".to_string(),
            greeting_name: std::env::var("USERNAME").unwrap_or_else(|_| "Bạn".to_string()),
            dock_icon_size: 32,
            dock_magnification: 1.4,
            notch_enabled: true,
            notch_hover_expand: false,
            notch_auto_hide: true,
            hide_in_fullscreen: true,
            eco_mode_on_battery: true,
            dock_enabled: true,
            hide_native_taskbar: false,
            show_lunar_date: true,
            start_with_windows: false,
            pins_version: CURRENT_PINS_VERSION,
            clock_24h: true,
            week_starts_monday: true,
            glass_style: default_glass_style(),
            glass_tint: default_glass_tint(),
            accent_color: String::new(),
            motion_style: default_motion_style(),
            motion_speed: default_motion_speed(),
            marquee_titles: true,
            album_color: true,
            dock_position: default_dock_position(),
            show_media_pill: true,
            show_wallpaper_island: true,
            show_tray_pill: true,
            show_lang_pill: true,
            show_desktop_btn: true,
            magnify_icons: true,
            show_app_labels: true,
            middle_click_closes: false,
            focus_minutes: default_focus_minutes(),
            remember_clipboard: true,
            bar_height: default_bar_height(),
            native_taskbar_style: default_native_taskbar_style(),
            dock_order: default_dock_order(),
            multi_monitor_mode: default_multi_monitor_mode(),
            show_window_previews: true,
            show_pill_notifications: true,
            detect_otp_on_pill: true,
            detect_screenshots_on_pill: true,
            active_theme_id: String::new(),
            custom_css: String::new(),
            show_peripherals_on_dock: true,
            enable_24ghz_hid_scan: true,
            enable_ble_gatt_probe: true,
            peripheral_low_battery_alert: true,
            intercept_win_key: true,
            intercept_win_v: false,
            dock_shape: default_dock_shape(),
            dock_alignment: default_dock_alignment(),
            dock_full_width: false,
            dock_pin_system_right: false,
            dock_island_gap: default_dock_island_gap(),
            dock_icon_gap: default_dock_icon_gap(),
            dock_corner_radius: default_dock_corner_radius(),
            dock_lock_drag: false,
            dock_auto_hide: false,
            show_ai_limits_on_dock: true,
            ai_dock_style: default_ai_dock_style(),
            ai_panel_layout: default_ai_panel_layout(),
            ai_count_mode: default_ai_count_mode(),
            ai_enable_antigravity_cli: true,
            ai_enable_muse_cli: true,
            ai_low_quota_alert: true,
            ai_custom_sources: Vec::new(),
            show_weather_on_dock: true,
            weather_city: String::new(),
            weather_unit: default_weather_unit(),
            show_github_on_dock: true,
            github_username: String::new(),
            github_token: String::new(),
            show_screen_time_on_dock: true,
            screen_time_enabled: true,
            pinned_tray_apps: Vec::new(),
            peripheral_overrides: HashMap::new(),
            auto_check_updates: true,
            update_repo: default_update_repo(),
            hardware: HardwareBarConfig::default(),
            google_calendar: GoogleCalendarConfig::default(),
            pinned_apps: Vec::new(),
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Vela");
    if !dir.exists() {
        let legacy = base.join("inMood");
        if legacy.exists() {
            let _ = fs::rename(&legacy, &dir);
        }
    }
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn local_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Vela");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn atomic_write_json<T: Serialize>(path: &PathBuf, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<AppConfig>(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        atomic_write_json(&config_path(), self)
    }

    pub fn sanitize(&mut self) {
        if !matches!(
            self.language.as_str(),
            "vi" | "zh" | "ko" | "ja" | "en" | "es" | "fr" | "ru"
        ) {
            self.language = "vi".to_string();
        }
        if !matches!(
            self.theme.as_str(),
            "adaptive" | "smooth-dark" | "intip-black" | "frosted-light"
        ) {
            self.theme = "adaptive".to_string();
        }
        if !matches!(
            self.glass_style.as_str(),
            "clear" | "live" | "mica" | "tinted" | "solid"
        ) {
            self.glass_style = "live".to_string();
        }
        self.glass_tint = self.glass_tint.clamp(0.30, 1.0);
        if !self.accent_color.is_empty() && self.accent_color != "windows" {
            let valid_hex = self.accent_color.len() == 7
                && self.accent_color.starts_with('#')
                && self.accent_color[1..].chars().all(|c| c.is_ascii_hexdigit());
            if !valid_hex {
                self.accent_color.clear();
            }
        }
        if !matches!(self.motion_style.as_str(), "springy" | "calm") {
            self.motion_style = "springy".to_string();
        }
        if !matches!(self.motion_speed.as_str(), "relaxed" | "normal" | "snappy") {
            self.motion_speed = "normal".to_string();
        }
        if !matches!(self.dock_position.as_str(), "bottom" | "top") {
            self.dock_position = "bottom".to_string();
        }
        if !matches!(self.focus_minutes, 15 | 25 | 45 | 60 | 90) {
            self.focus_minutes = 25;
        }
        self.bar_height = self.bar_height.clamp(36, 68);
        if !matches!(
            self.native_taskbar_style.as_str(),
            "default" | "clear" | "blur" | "acrylic"
        ) {
            self.native_taskbar_style = "default".to_string();
        }
        self.dock_order = sanitize_dock_order(&self.dock_order);
        if !matches!(self.multi_monitor_mode.as_str(), "all" | "active" | "primary") {
            self.multi_monitor_mode = "all".to_string();
        }
        self.active_theme_id = sanitize_theme_id(&self.active_theme_id);
        self.custom_css = sanitize_custom_css(&self.custom_css);
        self.dock_icon_size = self.dock_icon_size.clamp(24, 64);
        self.dock_magnification = self.dock_magnification.clamp(1.0, 2.0);
        if !matches!(self.dock_shape.as_str(), "islands" | "joined" | "divided") {
            self.dock_shape = "islands".to_string();
        }
        if !matches!(self.dock_alignment.as_str(), "center" | "left" | "right") {
            self.dock_alignment = "center".to_string();
        }
        self.dock_island_gap = self.dock_island_gap.clamp(2, 20);
        self.dock_icon_gap = self.dock_icon_gap.clamp(2, 14);
        self.dock_corner_radius = self.dock_corner_radius.clamp(0, 24);
        if !matches!(
            self.ai_dock_style.as_str(),
            "logo_pct" | "bars" | "rings" | "name_pct"
        ) {
            self.ai_dock_style = "logo_pct".to_string();
        }
        if !matches!(self.ai_panel_layout.as_str(), "bars" | "rings" | "compact") {
            self.ai_panel_layout = "bars".to_string();
        }
        if !matches!(self.ai_count_mode.as_str(), "left" | "used") {
            self.ai_count_mode = "left".to_string();
        }
        self.ai_custom_sources.retain(|s| !s.trim().is_empty());
        self.ai_custom_sources.truncate(16);
        self.weather_city = self.weather_city.trim().chars().take(64).collect();
        if !matches!(self.weather_unit.as_str(), "c" | "f") {
            self.weather_unit = "c".to_string();
        }
        self.github_username = self
            .github_username
            .trim()
            .trim_start_matches('@')
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(39)
            .collect();
        self.github_token = self.github_token.trim().chars().take(160).collect();
        self.pinned_tray_apps = sanitize_tray_exe_list(&self.pinned_tray_apps);
        let mut clean_ov = HashMap::new();
        for (k, v) in &self.peripheral_overrides {
            let key = k.trim().to_string();
            let name: String = v.name.trim().chars().take(48).collect();
            let icon = sanitize_peripheral_icon(&v.icon);
            if !key.is_empty() && (!name.is_empty() || !icon.is_empty()) {
                clean_ov.insert(key, PeripheralOverride { name, icon });
            }
        }
        self.peripheral_overrides = clean_ov;
        let repo = self.update_repo.trim();
        let valid_repo = repo.split('/').count() == 2
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
        if !valid_repo {
            self.update_repo = default_update_repo();
        }
    }
}
