use crate::config::{app_data_dir, atomic_write_json, GoogleCalendarConfig};
use crate::ipc::{CalendarEvent, CalendarSnapshot, GoogleAuthStatus, LunarDate, StashItem, TodoItem};
use base64::Engine;
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use url::Url;

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

fn events_path() -> PathBuf {
    app_data_dir().join("calendar.json")
}
fn todos_path() -> PathBuf {
    app_data_dir().join("todos.json")
}
fn stash_path() -> PathBuf {
    app_data_dir().join("stash.json")
}
fn google_auth_path() -> PathBuf {
    app_data_dir().join("google_auth.json")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GoogleTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: i64,
    pub last_sync: Option<String>,
    pub email_hint: Option<String>,
}

pub fn load_events() -> Vec<CalendarEvent> {
    fs::read_to_string(events_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn save_events(events: &[CalendarEvent]) {
    let _ = atomic_write_json(&events_path(), &events);
}

pub fn load_todos() -> Vec<TodoItem> {
    fs::read_to_string(todos_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn save_todos(todos: &[TodoItem]) {
    let _ = atomic_write_json(&todos_path(), &todos);
}

pub fn load_stash() -> Vec<StashItem> {
    fs::read_to_string(stash_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn save_stash(stash: &[StashItem]) {
    let _ = atomic_write_json(&stash_path(), &stash);
}

pub fn load_google_tokens() -> Option<GoogleTokens> {
    fs::read_to_string(google_auth_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}
pub fn save_google_tokens(tokens: &GoogleTokens) {
    let _ = atomic_write_json(&google_auth_path(), tokens);
}
pub fn clear_google_tokens() {
    let _ = fs::remove_file(google_auth_path());
}

pub fn build_snapshot(gcfg: &GoogleCalendarConfig) -> CalendarSnapshot {
    let tokens = load_google_tokens();
    let now = Local::now().date_naive();
    let today_lunar = solar_to_lunar_vn(now.day(), now.month(), now.year());
    CalendarSnapshot {
        events: load_events(),
        todos: load_todos(),
        stash: load_stash(),
        google: GoogleAuthStatus {
            connected: tokens
                .as_ref()
                .map(|t| !t.access_token.is_empty() || t.refresh_token.is_some())
                .unwrap_or(false),
            has_credentials: !gcfg.client_id.trim().is_empty()
                && !gcfg.client_secret.trim().is_empty(),
            has_ics_url: !gcfg.ics_url.trim().is_empty(),
            last_sync: tokens.as_ref().and_then(|t| t.last_sync.clone()),
            email_hint: tokens.and_then(|t| t.email_hint),
        },
        today_lunar,
    }
}

pub fn new_id(prefix: &str) -> String {
    let ts = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    format!("{prefix}_{ts:x}")
}

// =====================================================================
// Vietnamese Lunar Calendar (Ho Ngoc Duc algorithm, UTC+7)
// =====================================================================

const PI: f64 = std::f64::consts::PI;

fn jd_from_date(dd: i32, mm: i32, yy: i32) -> i32 {
    let a = (14 - mm) / 12;
    let y = yy + 4800 - a;
    let m = mm + 12 * a - 3;
    let mut jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    if jd < 2299161 {
        jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083;
    }
    jd
}

fn new_moon(k: i32) -> f64 {
    let kf = k as f64;
    let t = kf / 1236.85;
    let t2 = t * t;
    let t3 = t2 * t;
    let dr = PI / 180.0;
    let mut jd1 = 2415020.75933 + 29.53058868 * kf + 0.0001178 * t2 - 0.000000155 * t3;
    jd1 += 0.00033 * ((166.56 + 132.87 * t - 0.009173 * t2) * dr).sin();
    let m = 359.2242 + 29.10535608 * kf - 0.0000333 * t2 - 0.00000347 * t3;
    let mpr = 306.0253 + 385.81691806 * kf + 0.0107306 * t2 + 0.00001236 * t3;
    let f = 21.2964 + 390.67050646 * kf - 0.0016528 * t2 - 0.00000239 * t3;
    let mut c1 = (0.1734 - 0.000393 * t) * (m * dr).sin() + 0.0021 * (2.0 * dr * m).sin();
    c1 = c1 - 0.4068 * (mpr * dr).sin() + 0.0161 * (dr * 2.0 * mpr).sin();
    c1 -= 0.0004 * (dr * 3.0 * mpr).sin();
    c1 = c1 + 0.0104 * (dr * 2.0 * f).sin() - 0.0051 * (dr * (m + mpr)).sin();
    c1 = c1 - 0.0074 * (dr * (m - mpr)).sin() + 0.0004 * (dr * (2.0 * f + m)).sin();
    c1 = c1 - 0.0004 * (dr * (2.0 * f - m)).sin() - 0.0006 * (dr * (2.0 * f + mpr)).sin();
    c1 = c1 + 0.0010 * (dr * (2.0 * f - mpr)).sin() + 0.0005 * (dr * (2.0 * mpr + m)).sin();
    let deltat = if t < -11.0 {
        0.001 + 0.000839 * t + 0.0002261 * t2 - 0.00000845 * t3 - 0.000000081 * t * t3
    } else {
        -0.000278 + 0.000265 * t + 0.000262 * t2
    };
    jd1 + c1 - deltat
}

fn get_new_moon_day(k: i32, tz: f64) -> i32 {
    (new_moon(k) + 0.5 + tz / 24.0).floor() as i32
}

fn sun_longitude(jdn: f64) -> f64 {
    let t = (jdn - 2451545.0) / 36525.0;
    let t2 = t * t;
    let dr = PI / 180.0;
    let m = 357.52910 + 35999.05030 * t - 0.0001559 * t2 - 0.00000048 * t * t2;
    let l0 = 280.46645 + 36000.76983 * t + 0.0003032 * t2;
    let mut dl = (1.914600 - 0.004817 * t - 0.000014 * t2) * (dr * m).sin();
    dl += (0.019993 - 0.000101 * t) * (dr * 2.0 * m).sin() + 0.000290 * (dr * 3.0 * m).sin();
    let mut l = (l0 + dl) * dr;
    l -= (PI * 2.0) * (l / (PI * 2.0)).floor();
    l
}

fn get_sun_longitude(day_number: i32, tz: f64) -> i32 {
    (sun_longitude(day_number as f64 - 0.5 - tz / 24.0) / PI * 6.0).floor() as i32
}

fn get_lunar_month_11(yy: i32, tz: f64) -> i32 {
    let off = jd_from_date(31, 12, yy) - 2415021;
    let k = (off as f64 / 29.530588853).floor() as i32;
    let mut nm = get_new_moon_day(k, tz);
    let sun_long = get_sun_longitude(nm, tz);
    if sun_long >= 9 {
        nm = get_new_moon_day(k - 1, tz);
    }
    nm
}

fn get_leap_month_offset(a11: i32, tz: f64) -> i32 {
    let k = ((a11 as f64 - 2415021.076998695) / 29.530588853 + 0.5).floor() as i32;
    let mut last;
    let mut i = 1;
    let mut arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
    loop {
        last = arc;
        i += 1;
        arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
        if !(arc != last && i < 14) {
            break;
        }
    }
    i - 1
}

pub fn solar_to_lunar_vn(dd: u32, mm: u32, yy: i32) -> LunarDate {
    let tz = 7.0;
    let day_number = jd_from_date(dd as i32, mm as i32, yy);
    let k = ((day_number as f64 - 2415021.076998695) / 29.530588853).floor() as i32;
    let mut month_start = get_new_moon_day(k + 1, tz);
    if month_start > day_number {
        month_start = get_new_moon_day(k, tz);
    }
    let mut a11 = get_lunar_month_11(yy, tz);
    let mut b11 = a11;
    let mut lunar_year;
    if a11 >= month_start {
        lunar_year = yy;
        a11 = get_lunar_month_11(yy - 1, tz);
    } else {
        lunar_year = yy + 1;
        b11 = get_lunar_month_11(yy + 1, tz);
    }
    let lunar_day = (day_number - month_start + 1) as u32;
    let diff = ((month_start - a11) as f64 / 29.0).floor() as i32;
    let mut lunar_leap = false;
    let mut lunar_month = diff + 11;
    if b11 - a11 > 365 {
        let leap_off = get_leap_month_offset(a11, tz);
        if diff >= leap_off {
            lunar_month = diff + 10;
            if diff == leap_off {
                lunar_leap = true;
            }
        }
    }
    if lunar_month > 12 {
        lunar_month -= 12;
    }
    if lunar_month >= 11 && diff < 4 {
        lunar_year -= 1;
    }

    let can = ["Canh", "Tân", "Nhâm", "Quý", "Giáp", "Ất", "Bính", "Đinh", "Mậu", "Kỷ"];
    let chi = [
        "Thân", "Dậu", "Tuất", "Hợi", "Tý", "Sửu", "Dần", "Mão", "Thìn", "Tỵ", "Ngọ", "Mùi",
    ];
    let can_chi = format!(
        "{} {}",
        can[(lunar_year.rem_euclid(10)) as usize],
        chi[(lunar_year.rem_euclid(12)) as usize]
    );
    let leap_str = if lunar_leap { " nhuận" } else { "" };
    let text = format!("{lunar_day} tháng {lunar_month}{leap_str} Âm lịch · {can_chi}");

    LunarDate {
        day: lunar_day,
        month: lunar_month as u32,
        year: lunar_year,
        leap: lunar_leap,
        text,
    }
}

// =====================================================================
// RFC 5545 .ics parser & exporter (Windows Calendar + Google ICS feeds)
// =====================================================================

pub fn parse_ics(content: &str, source: &str) -> Vec<CalendarEvent> {
    // Unfold RFC 5545 continuation lines starting with space or tab.
    let mut unfolded = String::with_capacity(content.len());
    for line in content.lines() {
        let line = line.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t')) && !unfolded.is_empty() {
            unfolded.push_str(&line[1..]);
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(line);
        }
    }

    let mut events = Vec::new();
    let mut in_event = false;
    let (mut uid, mut title, mut date, mut time, mut end_time, mut desc, mut url_val) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );

    for line in unfolded.lines() {
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            uid.clear();
            title.clear();
            date.clear();
            time.clear();
            end_time.clear();
            desc.clear();
            url_val.clear();
            continue;
        }
        if line.eq_ignore_ascii_case("END:VEVENT") {
            if in_event && !title.is_empty() && !date.is_empty() {
                let id = if uid.is_empty() {
                    new_id(source)
                } else {
                    format!("{source}_{uid}")
                };
                events.push(CalendarEvent {
                    id,
                    title: unescape_ics(&title),
                    date: date.clone(),
                    time: time.clone(),
                    end_time: end_time.clone(),
                    meeting_url: url_val.clone(),
                    description: unescape_ics(&desc),
                    source: source.to_string(),
                    google_id: None,
                });
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((raw_key, val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key
            .split(';')
            .next()
            .unwrap_or(raw_key)
            .to_ascii_uppercase();
        match key.as_str() {
            "UID" => uid = val.trim().to_string(),
            "SUMMARY" => title = val.trim().to_string(),
            "DESCRIPTION" => desc = val.trim().to_string(),
            "URL" => url_val = val.trim().to_string(),
            "LOCATION" => {
                if url_val.is_empty() && (val.starts_with("http://") || val.starts_with("https://"))
                {
                    url_val = val.trim().to_string();
                }
            }
            "DTSTART" => {
                let (d, t) = parse_ics_datetime(val.trim());
                date = d;
                time = t;
            }
            "DTEND" => {
                let (_, t) = parse_ics_datetime(val.trim());
                end_time = t;
            }
            _ => {}
        }
    }
    events
}

fn parse_ics_datetime(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    let is_utc = trimmed.ends_with('Z') || trimmed.ends_with('z');
    let clean = trimmed.trim_end_matches(['Z', 'z']);
    if clean.len() >= 8 {
        if let Some(t_pos) = clean.find('T') {
            let tp = &clean[t_pos + 1..];
            if tp.len() >= 4 {
                let secs = if tp.len() >= 6 { &tp[4..6] } else { "00" };
                let stamp = format!("{}T{}{}{}", &clean[0..8], &tp[0..2], &tp[2..4], secs);
                if let Ok(naive) = NaiveDateTime::parse_from_str(&stamp, "%Y%m%dT%H%M%S") {
                    if is_utc {
                        let utc_dt: DateTime<Utc> = Utc.from_utc_datetime(&naive);
                        let local_dt = utc_dt.with_timezone(&Local);
                        return (
                            local_dt.format("%Y-%m-%d").to_string(),
                            local_dt.format("%H:%M").to_string(),
                        );
                    }
                    return (
                        naive.format("%Y-%m-%d").to_string(),
                        naive.format("%H:%M").to_string(),
                    );
                }
            }
        }
        let y = &clean[0..4];
        let m = &clean[4..6];
        let d = &clean[6..8];
        return (format!("{y}-{m}-{d}"), String::new());
    }
    (String::new(), String::new())
}

fn unescape_ics(s: &str) -> String {
    s.replace("\\n", "\n")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

fn escape_ics(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

pub fn export_event_ics(event: &CalendarEvent) -> String {
    let date_compact = event.date.replace('-', "");
    let (dtstart, dtend) = if !event.time.is_empty() {
        let t = event.time.replace(':', "");
        let t_start = format!("{}T{}00", date_compact, &t[..t.len().min(4)]);
        let end_hm = if !event.end_time.is_empty() {
            event.end_time.replace(':', "")
        } else if let Ok(nt) = NaiveTime::parse_from_str(&event.time, "%H:%M") {
            let plus = nt + chrono::Duration::hours(1);
            plus.format("%H%M").to_string()
        } else {
            t.clone()
        };
        let t_end = format!("{}T{}00", date_compact, &end_hm[..end_hm.len().min(4)]);
        (format!("DTSTART:{t_start}"), format!("DTEND:{t_end}"))
    } else {
        let next_day = NaiveDate::parse_from_str(&event.date, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.succ_opt())
            .map(|d| d.format("%Y%m%d").to_string())
            .unwrap_or_else(|| date_compact.clone());
        (
            format!("DTSTART;VALUE=DATE:{date_compact}"),
            format!("DTEND;VALUE=DATE:{next_day}"),
        )
    };

    let dtstamp = Utc::now().format("%Y%m%dT%H%M%SZ");
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Vela//Windows Calendar Bridge//VI".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}@vela.local", escape_ics(&event.id)),
        format!("DTSTAMP:{dtstamp}"),
        dtstart,
        dtend,
        format!("SUMMARY:{}", escape_ics(&event.title)),
    ];
    if !event.description.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape_ics(&event.description)));
    }
    if !event.meeting_url.is_empty() {
        lines.push(format!("URL:{}", event.meeting_url));
        lines.push(format!("LOCATION:{}", escape_ics(&event.meeting_url)));
    }
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    lines.join("\r\n")
}

pub fn open_event_in_windows_calendar(event: &CalendarEvent) -> Result<(), String> {
    let ics = export_event_ics(event);
    let tmp_path = std::env::temp_dir().join(format!("vela_{}.ics", event.id.replace([':', '/'], "_")));
    fs::write(&tmp_path, ics).map_err(|e| e.to_string())?;
    open::that(&tmp_path).map_err(|e| e.to_string())
}

pub fn open_windows_calendar() {
    if open::that("outlookcal:").is_err() {
        let _ = open::that("ms-calendar:");
    }
}

pub fn build_google_calendar_template_url(event: &CalendarEvent) -> String {
    let date_compact = event.date.replace('-', "");
    let dates = if !event.time.is_empty() {
        let t = event.time.replace(':', "");
        let end_hm = if !event.end_time.is_empty() {
            event.end_time.replace(':', "")
        } else if let Ok(nt) = NaiveTime::parse_from_str(&event.time, "%H:%M") {
            (nt + chrono::Duration::hours(1)).format("%H%M").to_string()
        } else {
            t.clone()
        };
        format!("{date_compact}T{t}00/{date_compact}T{end_hm}00")
    } else {
        let next_day = NaiveDate::parse_from_str(&event.date, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.succ_opt())
            .map(|d| d.format("%Y%m%d").to_string())
            .unwrap_or_else(|| date_compact.clone());
        format!("{date_compact}/{next_day}")
    };
    let mut url = Url::parse("https://calendar.google.com/calendar/render").unwrap();
    {
        let mut qp = url.query_pairs_mut();
        qp.append_pair("action", "TEMPLATE");
        qp.append_pair("text", &event.title);
        qp.append_pair("dates", &dates);
        if !event.description.is_empty() {
            qp.append_pair("details", &event.description);
        }
        if !event.meeting_url.is_empty() {
            qp.append_pair("location", &event.meeting_url);
        }
    }
    url.to_string()
}

// =====================================================================
// Google Calendar OAuth 2.0 PKCE + REST API + ICS Feed Sync
// =====================================================================

pub async fn connect_google_oauth(gcfg: &GoogleCalendarConfig) -> Result<GoogleTokens, String> {
    let client_id = gcfg.client_id.trim();
    let client_secret = gcfg.client_secret.trim();
    if client_id.is_empty() || client_secret.is_empty() {
        return Err("Chưa nhập Google Client ID / Client Secret trong Cài đặt".to_string());
    }

    // Generate PKCE verifier + S256 challenge + CSRF state token.
    let entropy_addr = &client_id as *const _ as usize;
    let verifier_raw = format!(
        "vela-{}-{}-{entropy_addr:x}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0),
        std::process::id(),
    );
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier_raw.as_bytes()));
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state_expected = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(format!("state-{verifier_raw}").as_bytes()))
        .chars()
        .take(24)
        .collect::<String>();

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let mut auth_url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("client_id", client_id);
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("response_type", "code");
        qp.append_pair("scope", "https://www.googleapis.com/auth/calendar.events");
        qp.append_pair("access_type", "offline");
        qp.append_pair("prompt", "consent");
        qp.append_pair("state", &state_expected);
        qp.append_pair("code_challenge", &challenge);
        qp.append_pair("code_challenge_method", "S256");
    }

    open::that(auth_url.as_str()).map_err(|e| format!("Không mở được trình duyệt: {e}"))?;

    // Wait up to 120 seconds using non-blocking accept so abandoned tabs never leak threads.
    let expected_state_cb = state_expected.clone();
    let code = tokio::task::spawn_blocking(move || -> Result<String, String> {
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Không thiết lập được timeout OAuth: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut stream = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("Hết thời gian chờ Google OAuth (120s)".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("Lỗi kết nối Google OAuth: {e}")),
            }
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");
        let full = Url::parse(&format!("http://127.0.0.1{path}")).map_err(|e| e.to_string())?;
        let state_got = full
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.to_string());
        let code = full
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.to_string());
        let state_ok = state_got.as_deref() == Some(expected_state_cb.as_str());

        let html = if code.is_some() && state_ok {
            "<html><meta charset='utf-8'><body style='background:#18182a;color:#fff;font-family:sans-serif;text-align:center;padding-top:80px'><h2>Đã kết nối Google Calendar với Vela!</h2><p>Bạn có thể đóng tab này và quay lại ứng dụng.</p></body></html>"
        } else {
            "<html><meta charset='utf-8'><body style='background:#18182a;color:#fff;font-family:sans-serif;text-align:center;padding-top:80px'><h2>Kết nối chưa thành công</h2><p>Mã xác thực hoặc trạng thái CSRF không hợp lệ. Vui lòng thử lại trong Vela.</p></body></html>"
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes());
        if !state_ok {
            return Err("Trạng thái bảo mật OAuth (state) không khớp".to_string());
        }
        code.ok_or_else(|| "Không nhận được mã xác thực từ Google".to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let client = http_client()?;
    let res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        return Err(format!("Đổi token thất bại: {body}"));
    }

    let json: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    let access_token = json["access_token"].as_str().unwrap_or("").to_string();
    let refresh_token = json["refresh_token"].as_str().map(|s| s.to_string());
    let expires_in = json["expires_in"].as_i64().unwrap_or(3600);
    let tokens = GoogleTokens {
        access_token,
        refresh_token,
        expires_at_unix: Utc::now().timestamp() + expires_in - 60,
        last_sync: Some(Local::now().format("%H:%M %d/%m").to_string()),
        email_hint: Some("Google Calendar".to_string()),
    };
    save_google_tokens(&tokens);
    Ok(tokens)
}

async fn ensure_valid_access_token(gcfg: &GoogleCalendarConfig) -> Result<GoogleTokens, String> {
    let mut tokens = load_google_tokens().ok_or_else(|| "Chưa đăng nhập Google".to_string())?;
    if !tokens.access_token.is_empty() && Utc::now().timestamp() < tokens.expires_at_unix {
        return Ok(tokens);
    }
    let Some(refresh) = tokens.refresh_token.clone() else {
        return Err("Token đã hết hạn, vui lòng kết nối lại Google".to_string());
    };
    let client = http_client()?;
    let res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", gcfg.client_id.trim()),
            ("client_secret", gcfg.client_secret.trim()),
            ("refresh_token", refresh.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err("Không làm mới được Google token".to_string());
    }
    let json: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    tokens.access_token = json["access_token"].as_str().unwrap_or("").to_string();
    let expires_in = json["expires_in"].as_i64().unwrap_or(3600);
    tokens.expires_at_unix = Utc::now().timestamp() + expires_in - 60;
    save_google_tokens(&tokens);
    Ok(tokens)
}

pub async fn sync_all_external(gcfg: &GoogleCalendarConfig) -> Result<usize, String> {
    let mut events = load_events();
    let mut imported = 0usize;
    let mut synced_any = false;
    let mut last_err: Option<String> = None;

    // 1. Sync Google OAuth Calendar if connected.
    if load_google_tokens().is_some() {
        match ensure_valid_access_token(gcfg).await {
            Ok(mut tokens) => {
                let now = Utc::now();
                let time_min = (now - chrono::Duration::days(30)).to_rfc3339();
                let time_max = (now + chrono::Duration::days(120)).to_rfc3339();
                let mut url = Url::parse("https://www.googleapis.com/calendar/v3/calendars/primary/events").unwrap();
                url.query_pairs_mut()
                    .append_pair("singleEvents", "true")
                    .append_pair("orderBy", "startTime")
                    .append_pair("maxResults", "100")
                    .append_pair("timeMin", &time_min)
                    .append_pair("timeMax", &time_max);

                let client = http_client()?;
                let res = client
                    .get(url)
                    .bearer_auth(&tokens.access_token)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if res.status().is_success() {
                    let json: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
                    events.retain(|e| e.source != "google");
                    if let Some(items) = json["items"].as_array() {
                        for item in items {
                            let gid = item["id"].as_str().unwrap_or("").to_string();
                            let title = item["summary"].as_str().unwrap_or("Untitled").to_string();
                            let start_dt = item["start"]["dateTime"].as_str();
                            let start_d = item["start"]["date"].as_str();
                            let (date, time) = if let Some(dt) = start_dt {
                                if dt.len() >= 16 {
                                    (dt[0..10].to_string(), dt[11..16].to_string())
                                } else {
                                    (dt[0..dt.len().min(10)].to_string(), String::new())
                                }
                            } else if let Some(d) = start_d {
                                (d.to_string(), String::new())
                            } else {
                                continue;
                            };
                            let meeting_url = item["hangoutLink"]
                                .as_str()
                                .or_else(|| item["location"].as_str())
                                .unwrap_or("")
                                .to_string();
                            events.push(CalendarEvent {
                                id: format!("google_{gid}"),
                                title,
                                date,
                                time,
                                end_time: String::new(),
                                meeting_url,
                                description: item["description"].as_str().unwrap_or("").to_string(),
                                source: "google".to_string(),
                                google_id: Some(gid),
                            });
                            imported += 1;
                        }
                    }
                    tokens.last_sync = Some(Local::now().format("%H:%M %d/%m").to_string());
                    save_google_tokens(&tokens);
                    synced_any = true;
                } else {
                    last_err = Some(format!("Google Calendar trả về HTTP {}", res.status()));
                }
            }
            Err(e) => last_err = Some(e),
        }
    }

    // 2. Sync zero-config secret ICS feed if provided.
    let ics_url = gcfg.ics_url.trim();
    if !ics_url.is_empty() {
        let client = http_client()?;
        let res = client.get(ics_url).send().await.map_err(|e| e.to_string())?;
        if res.status().is_success() {
            let body = res.text().await.map_err(|e| e.to_string())?;
            let parsed = parse_ics(&body, "ics");
            events.retain(|e| e.source != "ics");
            imported += parsed.len();
            events.extend(parsed);
            synced_any = true;
        } else {
            last_err = Some(format!("ICS feed trả về HTTP {}", res.status()));
        }
    }

    if !synced_any {
        if let Some(err) = last_err {
            return Err(err);
        }
    }

    events.sort_by(|a, b| a.date.cmp(&b.date).then(a.time.cmp(&b.time)));
    save_events(&events);
    Ok(imported)
}

pub async fn push_google_event(
    gcfg: &GoogleCalendarConfig,
    event: &CalendarEvent,
) -> Result<String, String> {
    let tokens = ensure_valid_access_token(gcfg).await?;
    let body = if !event.time.is_empty() {
        let end_hm = if !event.end_time.is_empty() {
            event.end_time.clone()
        } else if let Ok(nt) = NaiveTime::parse_from_str(&event.time, "%H:%M") {
            (nt + chrono::Duration::hours(1)).format("%H:%M").to_string()
        } else {
            event.time.clone()
        };
        let local_offset = Local::now().offset().to_string();
        serde_json::json!({
            "summary": event.title,
            "description": event.description,
            "location": event.meeting_url,
            "start": { "dateTime": format!("{}T{}:00{local_offset}", event.date, event.time) },
            "end": { "dateTime": format!("{}T{}:00{local_offset}", event.date, end_hm) }
        })
    } else {
        let next_day = NaiveDate::parse_from_str(&event.date, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.succ_opt())
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| event.date.clone());
        serde_json::json!({
            "summary": event.title,
            "description": event.description,
            "location": event.meeting_url,
            "start": { "date": event.date },
            "end": { "date": next_day }
        })
    };

    let client = http_client()?;
    let res = client
        .post("https://www.googleapis.com/calendar/v3/calendars/primary/events")
        .bearer_auth(&tokens.access_token)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        let err_txt = res.text().await.unwrap_or_default();
        return Err(format!("Tạo sự kiện Google lỗi: {err_txt}"));
    }
    let json: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    Ok(json["id"].as_str().unwrap_or("").to_string())
}

pub async fn delete_google_event(gcfg: &GoogleCalendarConfig, google_id: &str) -> Result<(), String> {
    let tokens = ensure_valid_access_token(gcfg).await?;
    let client = http_client()?;
    let url = format!("https://www.googleapis.com/calendar/v3/calendars/primary/events/{google_id}");
    let _ = client
        .delete(url)
        .bearer_auth(&tokens.access_token)
        .send()
        .await;
    Ok(())
}
