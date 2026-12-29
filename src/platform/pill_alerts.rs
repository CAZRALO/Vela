use crate::ipc::PillAlert;
use crate::platform::calendar::new_id;
use crate::platform::wallpaper;
use chrono::Local;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn ensure_winrt() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn listener_status() -> &'static Mutex<String> {
    static STATUS: OnceLock<Mutex<String>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new("not_initialized".to_string()))
}

pub fn get_notification_listener_status() -> String {
    listener_status()
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| "unknown".to_string())
}

fn alerts_history() -> &'static Mutex<VecDeque<PillAlert>> {
    static HIST: OnceLock<Mutex<VecDeque<PillAlert>>> = OnceLock::new();
    HIST.get_or_init(|| Mutex::new(VecDeque::with_capacity(16)))
}

pub fn record_alert(alert: &PillAlert) {
    if let Ok(mut g) = alerts_history().lock() {
        g.retain(|a| a.id != alert.id);
        g.push_front(alert.clone());
        while g.len() > 15 {
            g.pop_back();
        }
    }
}

pub fn get_recent_alerts() -> Vec<PillAlert> {
    alerts_history()
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn dismiss_recent_alert(id: &str) {
    if let Ok(mut g) = alerts_history().lock() {
        g.retain(|a| a.id != id);
    }
}

const OTP_KEYWORDS: &[&str] = &[
    "otp",
    "mã xác",
    "ma xac",
    "mã bảo mật",
    "ma bao mat",
    "xác thực",
    "xac thuc",
    "mã đăng nhập",
    "ma dang nhap",
    "mã giao dịch",
    "ma giao dich",
    "mã kích hoạt",
    "ma kich hoat",
    "mã pin",
    "verification",
    "verify",
    "passcode",
    "security code",
    "login code",
    "sign-in code",
    "signin code",
    "auth code",
    "authentication",
    "one-time",
    "one time",
    "2fa",
    "mfa",
    "code",
];

fn is_likely_year(digits: &str) -> bool {
    if digits.len() == 4 {
        if let Ok(y) = digits.parse::<u32>() {
            return (1990..=2099).contains(&y);
        }
    }
    false
}

/// Extracts a 4..=8 digit OTP code from Vietnamese/English notifications or bare clipboard codes.
pub fn extract_otp_code(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 600 {
        return None;
    }

    // Allow bare 6-digit numeric strings (e.g. user copied "482910" or "482 910" / "482-910").
    let compact: String = trimmed
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '\u{00A0}'))
        .collect();
    if (compact.len() == 6 || compact.len() == 8)
        && compact.chars().all(|c| c.is_ascii_digit())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '\u{00A0}'))
    {
        return Some(compact);
    }

    let lower = trimmed.to_lowercase();
    let has_keyword = OTP_KEYWORDS.iter().any(|kw| lower.contains(kw));
    if !has_keyword {
        return None;
    }

    // Skip date-like substrings (dd/mm/yyyy) and currency suffixes by scanning digit groups with context.
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0usize;
    let mut best: Option<(u8, String)> = None;

    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            // Reject if directly preceded by '+', '/', '.' (currency/date/phone prefix).
            let prev = if start > 0 { Some(chars[start - 1]) } else { None };
            let mut buf = String::new();
            let mut j = i;
            let mut saw_group_sep = false;

            while j < chars.len() {
                let c = chars[j];
                if c.is_ascii_digit() {
                    buf.push(c);
                    j += 1;
                } else if (c == '-' || c == ' ')
                    && buf.len() >= 2
                    && buf.len() <= 4
                    && !saw_group_sep
                    && j + 1 < chars.len()
                    && chars[j + 1].is_ascii_digit()
                {
                    // Support split OTP formats like "123-456" or "123 456" (also "84 21 90").
                    let next_digit_run_len = chars[j + 1..]
                        .iter()
                        .take_while(|ch| ch.is_ascii_digit())
                        .count();
                    if (2..=4).contains(&next_digit_run_len) && buf.len() + next_digit_run_len <= 8
                    {
                        saw_group_sep = true;
                        j += 1;
                        continue;
                    }
                    // Handle 2-2-2 format like "84 21 90".
                    break;
                } else if (c == ' ' || c == '-')
                    && buf.len() == 4
                    && saw_group_sep
                    && j + 1 < chars.len()
                    && chars[j + 1].is_ascii_digit()
                {
                    let next_run = chars[j + 1..]
                        .iter()
                        .take_while(|ch| ch.is_ascii_digit())
                        .count();
                    if next_run == 2 {
                        j += 1;
                        continue;
                    }
                    break;
                } else {
                    break;
                }
            }

            // Look ahead for third chunk in "84 21 90" pattern.
            if buf.len() == 4
                && j + 1 < chars.len()
                && (chars[j] == ' ' || chars[j] == '-')
                && chars[j + 1].is_ascii_digit()
            {
                let mut k = j + 1;
                let mut tail = String::new();
                while k < chars.len() && chars[k].is_ascii_digit() {
                    tail.push(chars[k]);
                    k += 1;
                }
                if tail.len() == 2 {
                    buf.push_str(&tail);
                    j = k;
                }
            }

            let next = if j < chars.len() { Some(chars[j]) } else { None };
            i = j;

            // Reject numbers attached to currency, dates, phone prefixes, or alphanumerics.
            // Allow sentence-ending punctuation ('.' or ',') when NOT followed by another digit.
            let prev_bad = matches!(prev, Some('+' | '/'))
                || (matches!(prev, Some(',' | '.'))
                    && start >= 2
                    && chars[start - 2].is_ascii_digit())
                || prev.map(|c| c.is_ascii_alphanumeric()).unwrap_or(false);
            let next_lower = next.map(|c| c.to_ascii_lowercase());
            let next_is_sep_num = matches!(next, Some('.' | ','))
                && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit());
            let next_bad = matches!(next_lower, Some('/' | 'đ' | '₫' | '%'))
                || next_is_sep_num
                || next.map(|c| c.is_ascii_alphanumeric()).unwrap_or(false);

            if prev_bad || next_bad {
                continue;
            }

            // Reject 10-digit phone numbers & outside 4..=8 range.
            if !(4..=8).contains(&buf.len()) {
                continue;
            }
            if buf.len() == 8 && buf.starts_with("20") && is_likely_year(&buf[..4]) {
                // Skip YYYYMMDD date integers.
                continue;
            }

            // Check if a currency suffix like "vnd" / "usd" follows shortly.
            let tail_slice: String = chars[j..chars.len().min(j + 6)]
                .iter()
                .collect::<String>()
                .to_lowercase();
            let tail_trim = tail_slice.trim_start();
            if tail_trim.starts_with("vnd")
                || tail_trim.starts_with("usd")
                || tail_trim.starts_with("đ")
                || tail_trim.starts_with("₫")
            {
                continue;
            }

            // Skip standalone years like 2026 unless preceded closely by ":" / "is" / "là".
            if is_likely_year(&buf) {
                let ctx_start = start.saturating_sub(10);
                let pre_ctx: String = chars[ctx_start..start]
                    .iter()
                    .collect::<String>()
                    .to_lowercase();
                let directly_prompted = pre_ctx.contains(':')
                    || pre_ctx.contains("is ")
                    || pre_ctx.contains("là ")
                    || pre_ctx.contains("la ");
                if !directly_prompted {
                    continue;
                }
            }

            // Prefer 6-digit codes, then 4/5/7/8.
            let score = match buf.len() {
                6 => 3,
                4 | 8 => 2,
                _ => 1,
            };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, buf));
            }
        } else {
            i += 1;
        }
    }

    best.map(|(_, code)| code)
}

fn now_hhmm() -> String {
    Local::now().format("%H:%M").to_string()
}

pub fn classify_notification_alert(app_name: &str, title: &str, body: &str) -> PillAlert {
    let combined = format!("{title} {body}");
    let otp = extract_otp_code(&combined);
    let clean_app = if app_name.trim().is_empty() {
        "Thông báo".to_string()
    } else {
        app_name.trim().to_string()
    };
    if let Some(code) = otp {
        PillAlert {
            id: new_id("otp"),
            kind: "otp".to_string(),
            app_name: clean_app,
            title: if title.trim().is_empty() {
                "Mã xác thực OTP".to_string()
            } else {
                title.trim().to_string()
            },
            body: body.trim().to_string(),
            otp_code: Some(code),
            thumb_data_uri: None,
            file_path: None,
            timestamp: now_hhmm(),
            ttl_secs: 45,
        }
    } else {
        PillAlert {
            id: new_id("notif"),
            kind: "notification".to_string(),
            app_name: clean_app,
            title: title.trim().to_string(),
            body: body.trim().to_string(),
            otp_code: None,
            thumb_data_uri: None,
            file_path: None,
            timestamp: now_hhmm(),
            ttl_secs: 12,
        }
    }
}

pub fn make_otp_alert(source: &str, code: String, snippet: String) -> PillAlert {
    PillAlert {
        id: new_id("otp"),
        kind: "otp".to_string(),
        app_name: source.to_string(),
        title: "Phát hiện mã OTP".to_string(),
        body: snippet.chars().take(120).collect(),
        otp_code: Some(code),
        thumb_data_uri: None,
        file_path: None,
        timestamp: now_hhmm(),
        ttl_secs: 45,
    }
}

pub fn make_screenshot_alert(
    path: Option<String>,
    thumb_data_uri: Option<String>,
    subtitle: String,
) -> PillAlert {
    let title = path
        .as_deref()
        .and_then(|p| Path::new(p).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Ảnh chụp màn hình mới".to_string());
    PillAlert {
        id: new_id("shot"),
        kind: "screenshot".to_string(),
        app_name: "Screenshot".to_string(),
        title,
        body: subtitle,
        otp_code: None,
        thumb_data_uri,
        file_path: path,
        timestamp: now_hhmm(),
        ttl_secs: 20,
    }
}

pub struct NotificationPoller {
    listener: Option<UserNotificationListener>,
    allowed: bool,
    seen_ids: HashSet<u32>,
    seeded: bool,
}

impl NotificationPoller {
    pub fn new() -> Self {
        ensure_winrt();
        let mut allowed = false;
        let listener = match UserNotificationListener::Current() {
            Ok(l) => match l.RequestAccessAsync().and_then(|op| op.get()) {
                Ok(status) => {
                    if status == UserNotificationListenerAccessStatus::Allowed {
                        allowed = true;
                        set_listener_status("allowed");
                    } else if status == UserNotificationListenerAccessStatus::Denied {
                        set_listener_status("denied");
                    } else {
                        set_listener_status("unspecified");
                    }
                    Some(l)
                }
                Err(_) => {
                    set_listener_status("unavailable_unpackaged");
                    None
                }
            },
            Err(_) => {
                set_listener_status("unavailable");
                None
            }
        };

        let mut poller = Self {
            listener,
            allowed,
            seen_ids: HashSet::new(),
            seeded: false,
        };
        // Seed currently active notifications so startup never floods the Notch.
        let _ = poller.poll_new(true);
        poller
    }

    pub fn poll_new(&mut self, allow_emit: bool) -> Vec<PillAlert> {
        if !self.allowed {
            return Vec::new();
        }
        let Some(ref listener) = self.listener else {
            return Vec::new();
        };
        ensure_winrt();
        let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
            return Vec::new();
        };
        let Ok(list) = op.get() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut current_ids = HashSet::new();

        let Ok(binding_name) = KnownNotificationBindings::ToastGeneric() else {
            return Vec::new();
        };

        let count = list.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(un) = list.GetAt(i) else {
                continue;
            };
            let Ok(id) = un.Id() else {
                continue;
            };
            current_ids.insert(id);
            if self.seen_ids.contains(&id) {
                continue;
            }
            self.seen_ids.insert(id);
            if !self.seeded || !allow_emit {
                continue;
            }

            let app_name = un
                .AppInfo()
                .and_then(|ai| ai.DisplayInfo())
                .and_then(|di| di.DisplayName())
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|_| "Windows".to_string());

            let mut lines: Vec<String> = Vec::new();
            if let Ok(notif) = un.Notification() {
                if let Ok(visual) = notif.Visual() {
                    if let Ok(binding) = visual.GetBinding(&binding_name) {
                        if let Ok(texts) = binding.GetTextElements() {
                            let tc = texts.Size().unwrap_or(0);
                            for t_idx in 0..tc {
                                if let Ok(el) = texts.GetAt(t_idx) {
                                    if let Ok(txt) = el.Text() {
                                        let s = txt.to_string_lossy().trim().to_string();
                                        if !s.is_empty() {
                                            lines.push(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if lines.is_empty() {
                continue;
            }
            let title = lines.remove(0);
            let body = lines.join(" · ");
            out.push(classify_notification_alert(&app_name, &title, &body));
        }

        // Trim seen_ids to keep memory bounded while remembering current toasts.
        if self.seen_ids.len() > 256 {
            self.seen_ids = current_ids;
        }
        self.seeded = true;
        out
    }
}

fn set_listener_status(s: &str) {
    if let Ok(mut g) = listener_status().lock() {
        *g = s.to_string();
    }
}

fn screenshot_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push(Path::new(&profile).join(r"Pictures\Screenshots"));
    }
    for var in ["OneDrive", "OneDriveConsumer"] {
        if let Some(od) = std::env::var_os(var) {
            let p = Path::new(&od).join(r"Pictures\Screenshots");
            if !dirs.iter().any(|d| d == &p) {
                dirs.push(p);
            }
        }
    }
    dirs
}

pub struct ScreenshotWatcher {
    dirs: Vec<PathBuf>,
    seen: HashMap<PathBuf, Option<SystemTime>>,
}

impl ScreenshotWatcher {
    pub fn new() -> Self {
        let dirs = screenshot_dirs();
        let mut seen = HashMap::new();
        for dir in &dirs {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if is_image_file(&p) {
                        let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
                        seen.insert(p, mtime);
                    }
                }
            }
        }
        Self { dirs, seen }
    }

    pub fn poll_new(&mut self, allow_emit: bool) -> Vec<PillAlert> {
        let mut out = Vec::new();
        let now = SystemTime::now();
        for dir in &self.dirs {
            let Ok(rd) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if !is_image_file(&p) {
                    continue;
                }
                let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
                if let Some(prev) = self.seen.get(&p) {
                    if *prev == mtime {
                        continue;
                    }
                }
                self.seen.insert(p.clone(), mtime);
                if !allow_emit {
                    continue;
                }
                let fresh = mtime
                    .and_then(|mt| now.duration_since(mt).ok())
                    .map(|d| d <= Duration::from_secs(15))
                    .unwrap_or(false);
                if !fresh {
                    continue;
                }
                let path_str = p.to_string_lossy().into_owned();
                let size_kb = entry.metadata().ok().map(|m| m.len() / 1024).unwrap_or(0);
                let thumb = wallpaper::thumb_data_uri(&path_str, 200, 120);
                out.push(make_screenshot_alert(
                    Some(path_str),
                    thumb,
                    format!("Đã lưu vào Screenshots · {size_kb} KB"),
                ));
            }
        }
        if self.seen.len() > 2000 {
            self.seen.retain(|p, _| p.exists());
        }
        out
    }
}

fn is_image_file(p: &Path) -> bool {
    p.is_file()
        && p.extension()
            .and_then(|s| s.to_str())
            .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
            .unwrap_or(false)
}
