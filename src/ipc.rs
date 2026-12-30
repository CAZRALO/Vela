use crate::config::{AppConfig, PinnedApp};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub net_down_bps: u64,
    pub net_up_bps: u64,
    pub net_total_down: u64,
    pub net_total_up: u64,
    pub net_adapter: String,
    pub cpu_pct: f32,
    pub cpu_temp_c: Option<f32>,
    #[serde(default)]
    pub cpu_freq_mhz: Option<u32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub gpu_name: String,
    pub gpu_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    #[serde(default)]
    pub gpu_freq_mhz: Option<u32>,
    pub gpu_vram_used_mb: Option<u64>,
    pub gpu_vram_total_mb: Option<u64>,
    #[serde(default)]
    pub disk_pct: f32,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_down_hist: Vec<u64>,
    pub net_up_hist: Vec<u64>,
    pub cpu_hist: Vec<f32>,
    pub gpu_hist: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowPreviewItem {
    pub hwnd: isize,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub thumb_data_uri: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PillAlert {
    pub id: String,
    pub kind: String, // "notification" | "otp" | "screenshot"
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub otp_code: Option<String>,
    pub thumb_data_uri: Option<String>,
    pub file_path: Option<String>,
    pub timestamp: String,
    pub ttl_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub id: String,
    pub kind: String, // "text" | "link" | "color" | "otp" | "code" | "image"
    pub content: String,
    pub preview: String,
    pub subtitle: String,
    pub thumb_data_uri: Option<String>,
    pub file_path: Option<String>,
    pub pinned: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePack {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub category: String, // "dark" | "light" | "oled" | "vibrant" | "minimal" | "custom"
    pub version: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default = "default_true_ipc")]
    pub installed: bool,
    #[serde(default)]
    pub preview_colors: Vec<String>,
    #[serde(default)]
    pub base_theme: String,
    #[serde(default)]
    pub glass_style: String,
    #[serde(default = "default_tint_ipc")]
    pub glass_tint: f64,
    #[serde(default)]
    pub accent_color: String,
    #[serde(default)]
    pub vars: HashMap<String, String>,
    #[serde(default)]
    pub custom_css: String,
}

fn default_true_ipc() -> bool {
    true
}

fn default_tint_ipc() -> f64 {
    0.82
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockAppItem {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: String,
    pub icon_data_uri: Option<String>,
    pub pinned: bool,
    pub running: bool,
    pub active: bool,
    pub window_count: usize,
    pub primary_hwnd: Option<isize>,
    #[serde(default)]
    pub windows: Vec<AppWindowInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartAppItem {
    pub id: String,
    pub name: String,
    pub launch_path: String,
    pub exe_path: String,
    pub icon_data_uri: Option<String>,
    pub category_letter: String,
    pub pinned_to_dock: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundAppItem {
    pub id: String,
    pub name: String,
    pub tooltip: String,
    pub exe_path: String,
    pub pid: u32,
    pub icon_data_uri: Option<String>,
    pub mem_mb: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyboardLayoutItem {
    pub hkl: isize,
    pub lang_id: u16,
    pub short_code: String,
    pub display_name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImeAppInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
    pub shortcut: String,
    pub icon_data_uri: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyboardState {
    pub active_code: String,
    pub active_name: String,
    pub active_hkl: isize,
    pub layouts: Vec<KeyboardLayoutItem>,
    pub ime_app: Option<ImeAppInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSnapshot {
    pub has_media: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub status: String, // "playing" | "paused" | "stopped"
    pub position_secs: f64,
    pub duration_secs: f64,
    pub thumbnail_data_uri: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAudioSession {
    pub id: String,
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
    pub icon_data_uri: Option<String>,
    pub volume: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSnapshot {
    pub master_volume: u32,
    pub master_muted: bool,
    pub default_device_name: String,
    pub devices: Vec<AudioDevice>,
    pub sessions: Vec<AppAudioSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorBrightness {
    pub id: String,
    pub name: String,
    pub is_primary: bool,
    pub brightness: u32,
    pub method: String, // "wmi" | "ddcci" | "software"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u32,
    pub secured: bool,
    pub connected: bool,
    pub profile_exists: bool,
    #[serde(default)]
    pub profile_name: String,
    #[serde(default)]
    pub auth_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WifiState {
    pub available: bool,
    pub radio_on: bool,
    pub interface_name: String,
    pub connected_ssid: Option<String>,
    pub networks: Vec<WifiNetwork>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BluetoothDevice {
    pub name: String,
    pub address: String,
    pub connected: bool,
    pub authenticated: bool,
    pub device_type: String,
    pub battery_pct: Option<u32>,
    #[serde(default)]
    pub can_toggle: bool,
    #[serde(default)]
    pub is_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeripheralDeviceInfo {
    pub id: String,
    pub name: String,
    pub compact_name: String,
    pub kind: String,      // "mouse" | "keyboard" | "headset" | "earbuds" | "gamepad" | "stylus" | "speaker" | "phone" | "generic"
    pub transport: String, // "2.4ghz" | "ble" | "bt" | "wired" | "xbox" | "unknown"
    pub battery_pct: Option<u8>,
    pub charging_state: String, // "unknown" | "discharging" | "charging" | "full"
    pub voltage_mv: Option<u32>,
    pub connected: bool,
    pub paired: bool,
    pub dual_mode: bool,
    pub can_toggle: bool,
    pub is_audio: bool,
    pub bt_address: Option<String>, // "AA:BB:CC:DD:EE:FF"
    pub provider: String,
    #[serde(default)]
    pub vendor_id: Option<u16>,
    #[serde(default)]
    pub product_id: Option<u16>,
    #[serde(default)]
    pub serial_number: Option<String>,
    #[serde(default)]
    pub container_id: Option<String>,
    #[serde(default)]
    pub estimated_remaining_secs: Option<i64>,
    #[serde(default)]
    pub estimate_confidence: String, // "none" | "low" | "medium" | "high"
    #[serde(default)]
    pub drain_rate_per_hour: Option<f64>,
    #[serde(default)]
    pub recharge_insight: Option<String>,
    #[serde(default)]
    pub last_charged_utc: Option<String>,
    #[serde(default)]
    pub last_known_battery_pct: Option<u8>,
    #[serde(default)]
    pub last_known_reading_utc: Option<String>,
    #[serde(default)]
    pub is_battery_cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeripheralsSnapshot {
    pub devices: Vec<PeripheralDeviceInfo>,
    pub connected_count: usize,
    pub last_scan_time: String, // "HH:MM:SS"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiLimitWindow {
    pub label: String,
    pub used_pct: f32,
    pub remaining_pct: f32,
    pub resets_at: i64,
    pub window_secs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderQuota {
    pub id: String,
    pub name: String,
    pub brand: String, // "claude" | "codex" | "antigravity" | "muse" | "custom"
    pub status: String, // "ok" | "installed" | "missing" | "error"
    pub status_detail: String,
    pub windows: Vec<AiLimitWindow>,
    pub updated_at: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiLimitsSnapshot {
    pub providers: Vec<AiProviderQuota>,
    pub last_scan_time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WeatherHour {
    pub time: String,
    pub temp: f32,
    pub code: i32,
    pub is_day: bool,
    pub precip_prob: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WeatherDay {
    pub date: String,
    pub min_temp: f32,
    pub max_temp: f32,
    pub code: i32,
    pub precip_prob: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WeatherSnapshot {
    pub status: String, // "ok" | "loading" | "error"
    pub city: String,
    pub country: String,
    pub unit: String, // "c" | "f"
    pub temp: f32,
    pub feels_like: f32,
    pub humidity: u8,
    pub wind_kmh: f32,
    pub code: i32,
    pub condition: String,
    pub is_day: bool,
    pub hourly: Vec<WeatherHour>,
    pub daily: Vec<WeatherDay>,
    pub updated_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitHubEventItem {
    pub id: String,
    pub kind: String,
    pub repo: String,
    pub summary: String,
    pub url: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitHubSnapshot {
    pub status: String, // "ok" | "unconfigured" | "error"
    pub username: String,
    pub display_name: String,
    pub avatar_url: String,
    pub public_repos: u32,
    pub followers: u32,
    pub unread_notifications: Option<u32>,
    pub recent_pushes_7d: u32,
    pub events: Vec<GitHubEventItem>,
    pub updated_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScreenTimeApp {
    pub exe_key: String,
    pub name: String,
    pub exe_path: String,
    pub secs: u64,
    pub pct: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScreenTimeDaySummary {
    pub date: String,
    pub label: String,
    pub total_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScreenTimeSnapshot {
    pub enabled: bool,
    pub today_date: String,
    pub total_secs_today: u64,
    pub active_app: String,
    pub is_idle: bool,
    pub apps_today: Vec<ScreenTimeApp>,
    pub last_7_days: Vec<ScreenTimeDaySummary>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateStatus {
    pub state: String, // "idle" | "checking" | "up_to_date" | "available" | "downloading" | "ready" | "error"
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub download_url: String,
    pub asset_name: String,
    pub notes: String,
    pub checked_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BluetoothState {
    pub available: bool,
    pub radio_on: bool,
    pub devices: Vec<BluetoothDevice>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryState {
    pub present: bool,
    pub pct: u32,
    pub charging: bool,
    pub time_remaining_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDrive {
    pub letter: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperAccent {
    pub tint_r: u8,
    pub tint_g: u8,
    pub tint_b: u8,
    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemState {
    pub battery: BatteryState,
    pub power_mode: String, // "saver" | "balanced" | "performance"
    pub dark_mode: bool,
    pub night_light: bool,
    pub quiet_mode: bool,
    pub usb_drives: Vec<UsbDrive>,
    pub accent: WallpaperAccent,
    pub os_info: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LunarDate {
    pub day: u32,
    pub month: u32,
    pub year: i32,
    pub leap: bool,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub date: String, // YYYY-MM-DD
    pub time: String, // HH:MM or ""
    #[serde(default)]
    pub end_time: String,
    #[serde(default)]
    pub meeting_url: String,
    #[serde(default)]
    pub description: String,
    pub source: String, // "local" | "google" | "ics"
    #[serde(default)]
    pub google_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub done: bool,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashItem {
    pub id: String,
    pub kind: String, // "color" | "text" | "note" | "link"
    pub value: String,
    pub subtitle: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAuthStatus {
    pub connected: bool,
    pub has_credentials: bool,
    pub has_ics_url: bool,
    pub last_sync: Option<String>,
    pub email_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarSnapshot {
    pub events: Vec<CalendarEvent>,
    pub todos: Vec<TodoItem>,
    pub stash: Vec<StashItem>,
    pub google: GoogleAuthStatus,
    pub today_lunar: LunarDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperItem {
    pub path: String,
    pub name: String,
    pub thumb_data_uri: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperSnapshot {
    pub current_path: String,
    pub current_thumb: Option<String>,
    pub items: Vec<WallpaperItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum FrontendCommand {
    Ready { window: String },
    SetNotchState { state: String },
    ResizeDock {
        width: f64,
        #[serde(default)]
        content_width: Option<f64>,
    },
    SetDockCapture { active: bool },
    OpenFlyout { panel: String, sub_panel: Option<String>, anchor: Option<String> },
    DragFlyout,
    CloseFlyout,

    // Dock & Apps
    ActivateApp { hwnd: Option<isize>, exe_path: String, args: String },
    LaunchNewWindow { exe_path: String, args: String },
    CloseWindow { hwnd: isize },
    TogglePinApp { app: PinnedApp },
    OpenStartMenu,
    OpenWindowsNativeStart,
    RequestStartApps,
    LaunchStartApp { path: String },
    OpenUserFolder { kind: String },
    RefreshBackgroundApps,
    OpenBackgroundApp { exe_path: String, pid: u32 },
    TerminateBackgroundApp { pid: u32 },
    OpenFileLocation { exe_path: String },
    SwitchKeyboardLayout { hkl: isize },
    CycleKeyboardLayout,
    OpenLanguageSettings,

    // Media
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaSeek { position_secs: f64 },

    // Audio
    RefreshAudio,
    SetMasterVolume { volume: u32 },
    AdjustMasterVolume { delta: i32 },
    SetMasterMute { muted: bool },
    SetDefaultAudioDevice { device_id: String },
    SetAppVolume { pid: u32, volume: u32 },
    SetAppMute { pid: u32, muted: bool },

    // Brightness
    RefreshMonitors,
    SetMonitorBrightness { id: String, brightness: u32 },
    SetAllBrightness { brightness: u32 },

    // Wi-Fi & Bluetooth
    RefreshNetwork,
    SetWifiRadio { on: bool },
    ScanWifi,
    ConnectWifi {
        ssid: String,
        #[serde(default)]
        profile_name: Option<String>,
        password: Option<String>,
        secured: bool,
        #[serde(default)]
        auth_type: Option<String>,
    },
    DisconnectWifi,
    SetBluetoothRadio { on: bool },
    OpenBluetoothSettings,
    OpenNetworkSettings,

    // System Actions
    CyclePowerMode,
    ToggleDarkMode,
    ToggleNightLight,
    ToggleQuietMode,
    ToggleNotch,
    OpenScreenshot,
    OpenCast,
    PickScreenColor,
    EjectUsb { letter: String },
    LockScreen,
    ShowDesktop,
    OpenWindowsSettings,
    PowerAction { action: String }, // "sleep" | "restart" | "shutdown"
    ToggleNativeTaskbar { hide: bool },
    RestoreNativeTaskbar,
    QuitApp,

    // Calendar / Todo / Stash
    RefreshCalendar,
    AddCalendarEvent { event: CalendarEvent, push_google: bool },
    DeleteCalendarEvent { id: String },
    ExportEventToWindowsCalendar { id: String },
    OpenWindowsCalendar,
    OpenExternalUrl { url: String },
    SyncGoogleCalendar,
    ConnectGoogleCalendar,
    DisconnectGoogleCalendar,
    GetLunarDate { date: String },
    AddTodo { text: String },
    ToggleTodo { id: String },
    DeleteTodo { id: String },
    AddStash { kind: String, value: String, subtitle: String },
    DeleteStash { id: String },
    CopyToClipboard { text: String },

    // Wallpaper & Smooth Actions
    RefreshWallpapers,
    SetWallpaper { path: String },
    OpenDataFolder,
    OpenPersonalization,
    OpenWebUrl { url: String },
    ReorderDock { order: Vec<String> },

    // Live Window Preview
    RequestWindowPreviews {
        app_id: String,
        anchor_x_ratio: f64,
        #[serde(default)]
        dock_idx: usize,
    },
    HideWindowPreviews,
    ForceHideWindowPreviews,
    PreviewHover { hovered: bool },
    FocusWindow { hwnd: isize },

    // Pill Alerts (App Notification / OTP / Screenshot)
    DismissPillAlert { id: String },
    CopyOtp { code: String, alert_id: String },
    OpenAlertFile { path: String },
    SaveScreenshotToStash {
        path: String,
        thumb_data_uri: Option<String>,
    },
    TestPillAlert { kind: String },

    // Clipboard History
    RefreshClipboard,
    CopyClipboardItem { id: String },
    TogglePinClipboardItem { id: String },
    DeleteClipboardItem { id: String },
    ClearClipboardHistory,
    OpenClipboardImage { path: String },

    // Theme Store
    RefreshThemeStore,
    ApplyThemePack { id: String },
    InstallThemePack { id: String },
    UninstallThemePack { id: String },
    SaveCustomTheme { pack: ThemePack },
    ImportThemeJson { json: String },
    ImportThemeCatalogUrl { url: String },
    ExportThemeJson { id: String },
    OpenThemesFolder,

    // Peripherals (Device Hub)
    RefreshPeripherals,
    ToggleBluetoothDevice {
        address: String,
        name: String,
        is_audio: bool,
        connect: bool,
    },

    // AI Quotas
    RefreshAiLimits {
        #[serde(default)]
        include_cli: bool,
    },
    AddAiCustomSource {
        source: String,
    },
    RemoveAiCustomSource {
        source: String,
    },
    ImportAiQuotaJson {
        json: String,
    },
    InstallClaudeStatusHook,

    // Weather / GitHub / Screen Time
    RefreshWeather,
    RefreshGitHub,
    RefreshScreenTime,
    ResetScreenTimeToday,

    // Pinned tray apps & Peripheral overrides
    TogglePinTrayApp {
        exe_key: String,
    },
    SetPeripheralOverride {
        device_id: String,
        name: String,
        icon: String,
    },
    ClearPeripheralOverride {
        device_id: String,
    },

    // Auto-updater
    CheckForUpdates,
    InstallUpdate,

    // Config
    UpdateConfig { config: AppConfig },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum BackendEvent {
    ConfigUpdated { config: AppConfig },
    Telemetry { data: TelemetrySnapshot },
    DockApps { apps: Vec<DockAppItem> },
    StartApps { apps: Vec<StartAppItem>, username: String },
    BackgroundApps { apps: Vec<BackgroundAppItem> },
    Keyboard { data: KeyboardState },
    Media { data: MediaSnapshot },
    Audio { data: AudioSnapshot },
    AudioLevel { master_volume: u32, master_muted: bool },
    Monitors { monitors: Vec<MonitorBrightness> },
    Wifi { data: WifiState },
    Bluetooth { data: BluetoothState },
    System { data: SystemState },
    Calendar { data: CalendarSnapshot },
    Wallpapers { data: WallpaperSnapshot },
    LunarDateResult { date: String, lunar: LunarDate },
    FlyoutPanel { panel: String, sub_panel: Option<String> },
    Toast { message: String, kind: String },
    ColorPicked { hex: String, rgb: String },
    WindowPreviews {
        app_id: String,
        app_name: String,
        icon_data_uri: Option<String>,
        items: Vec<WindowPreviewItem>,
    },
    PillAlert { alert: PillAlert },
    PillAlertDismiss { id: String },
    PillAlertsHistory { items: Vec<PillAlert> },
    ClipboardHistory {
        items: Vec<ClipboardItem>,
        enabled: bool,
    },
    ThemeStore {
        active_id: String,
        active_pack: Option<ThemePack>,
        packs: Vec<ThemePack>,
    },
    ActiveTheme { pack: Option<ThemePack> },
    Peripherals { data: PeripheralsSnapshot },
    AiLimits { data: AiLimitsSnapshot },
    Weather { data: WeatherSnapshot },
    GitHub { data: GitHubSnapshot },
    ScreenTime { data: ScreenTimeSnapshot },
    UpdateStatus { data: UpdateStatus },
}

/// Safely serializes a BackendEvent into a JS call invoking `window.__velaReceive(...)`.
#[allow(dead_code)]
pub fn serialize_js_dispatch(event: &BackendEvent) -> String {
    let json = serde_json::to_string(event).unwrap_or_else(|_| "{}".to_string());
    // Escape JS line separators U+2028 and U+2029 inside JSON payloads.
    let safe = json
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!("window.__velaReceive && window.__velaReceive({safe});")
}
