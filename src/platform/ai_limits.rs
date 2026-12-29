use crate::config::{app_data_dir, AppConfig};
use crate::ipc::{AiLimitWindow, AiLimitsSnapshot, AiProviderQuota, BackendEvent, PillAlert};
use crate::platform::pill_alerts;
use crate::windows_ui::AppEvent;
use chrono::{DateTime, Local, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tao::event_loop::EventLoopProxy;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FIVE_HOURS: i64 = 5 * 3600;
const SEVEN_DAYS: i64 = 7 * 86_400;

fn now_unix() -> i64 {
    Utc::now().timestamp()
}

fn now_hms() -> String {
    Local::now().format("%H:%M:%S").to_string()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn imported_quota_path() -> PathBuf {
    app_data_dir().join("imported-ai-quota.json")
}

// ============================================================================
// Pure parsers (unit-testable)
// ============================================================================

fn json_num(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|k| v.get(*k))
        .and_then(|x| x.as_f64().or_else(|| x.as_str()?.trim().parse::<f64>().ok()))
        .filter(|n| n.is_finite())
}

pub fn parse_iso_or_unix_ts(v: &Value) -> i64 {
    if let Some(n) = v
        .as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
    {
        if n.is_finite() && n > 0.0 {
            let secs = if n > 1e11 { n / 1000.0 } else { n };
            return secs.clamp(0.0, 1e11) as i64;
        }
    }
    if let Some(s) = v.as_str() {
        if let Ok(dt) = DateTime::parse_from_rfc3339(s.trim()) {
            return dt.timestamp();
        }
    }
    0
}

fn make_window(label: String, used_pct: f64, resets_at: i64, window_secs: i64) -> AiLimitWindow {
    let used = used_pct.clamp(0.0, 100.0) as f32;
    let remaining = (100.0 - used).clamp(0.0, 100.0);
    AiLimitWindow {
        label,
        used_pct: (used * 10.0).round() / 10.0,
        remaining_pct: (remaining * 10.0).round() / 10.0,
        resets_at,
        window_secs,
    }
}

fn parse_claude_limits_obj(limits: &Value, field: &str) -> Option<Vec<AiLimitWindow>> {
    let mut windows = Vec::new();
    for (key, lbl, secs) in [
        ("five_hour", "5h", FIVE_HOURS),
        ("seven_day", "7d", SEVEN_DAYS),
    ] {
        let Some(w) = limits.get(key) else { continue };
        let Some(used) = json_num(w, &[field, "used_percentage", "utilization", "used_percent"])
            .filter(|n| (0.0..=100.0).contains(n))
        else {
            continue;
        };
        let resets_at = w.get("resets_at").map(parse_iso_or_unix_ts).unwrap_or(0);
        windows.push(make_window(lbl.to_string(), used, resets_at, secs));
    }
    (!windows.is_empty()).then_some(windows)
}

pub fn parse_claude_status_json(json: &str) -> Option<Vec<AiLimitWindow>> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let limits = v.get("rate_limits").unwrap_or(&v);
    parse_claude_limits_obj(limits, "used_percentage")
}

pub fn parse_claude_cache_json(json: &str, now_secs: i64) -> Option<Vec<AiLimitWindow>> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let oauth_uuid = v.pointer("/oauthAccount/accountUuid")?.as_str()?.trim();
    let cache = v.get("cachedUsageUtilization")?;
    let cache_uuid = cache.get("accountUuid")?.as_str()?.trim();
    if oauth_uuid.is_empty() || oauth_uuid != cache_uuid {
        return None;
    }
    let fetched_ms = cache.get("fetchedAtMs")?.as_i64()?;
    let seen = fetched_ms / 1000;
    // Allow up to 6h old cached reading so users see recent /usage snapshots instead of empty.
    if seen <= 0 || now_secs.saturating_sub(seen) > 6 * 3600 {
        return None;
    }
    parse_claude_limits_obj(cache.get("utilization")?, "utilization")
}

pub fn parse_codex_jsonl(jsonl: &str, fallback_now: i64) -> Option<Vec<AiLimitWindow>> {
    for line in jsonl.lines().rev() {
        if !line.contains("rate_limits") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(limits) = v.pointer("/payload/rate_limits").or_else(|| v.get("rate_limits")) else {
            continue;
        };
        let mut windows = Vec::new();
        for (k, default_lbl, default_secs) in [
            ("primary", "5h", FIVE_HOURS),
            ("secondary", "7d", SEVEN_DAYS),
        ] {
            let Some(w) = limits.get(k).filter(|x| x.is_object()) else {
                continue;
            };
            let Some(used) = json_num(w, &["used_percent", "usedPercent", "used_percentage"]) else {
                continue;
            };
            let window_secs = json_num(w, &["window_minutes"])
                .map(|m| (m * 60.0).clamp(0.0, 1e9) as i64)
                .unwrap_or(default_secs);
            let lbl = if window_secs == FIVE_HOURS {
                "5h".to_string()
            } else if window_secs == SEVEN_DAYS {
                "7d".to_string()
            } else if window_secs >= 86_400 {
                format!("{}d", window_secs / 86_400)
            } else if window_secs >= 3600 {
                format!("{}h", window_secs / 3600)
            } else {
                default_lbl.to_string()
            };
            let resets_at = ["resets_at", "resetsAt", "reset_at"]
                .iter()
                .find_map(|rk| w.get(*rk))
                .map(parse_iso_or_unix_ts)
                .filter(|&t| t > 0)
                .or_else(|| {
                    json_num(w, &["resets_in_seconds"]).map(|s| fallback_now + s.max(0.0) as i64)
                })
                .unwrap_or(0);
            windows.push(make_window(lbl, used, resets_at, window_secs));
        }
        if !windows.is_empty() {
            return Some(windows);
        }
    }
    None
}

pub fn parse_antigravity_usage_json(json: &str) -> Option<Vec<AiLimitWindow>> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let cmd = v.get("command")?;
    if cmd.get("name")?.as_str()? != "usage" {
        return None;
    }
    let groups = cmd.pointer("/data/groups")?.as_array()?;
    let mut windows = Vec::new();
    for g in groups {
        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        let gname = match g.get("name").and_then(Value::as_str).map(str::trim) {
            Some("Gemini Models") => "Gemini",
            Some("Claude and GPT models") => "Claude & GPT",
            Some(s) if !s.is_empty() => s,
            _ => continue,
        };
        for b in buckets {
            let (period, wsecs) = match b.get("window").and_then(Value::as_str) {
                Some("5h") => ("5h", FIVE_HOURS),
                Some("weekly") => ("7d", SEVEN_DAYS),
                Some("daily") => ("24h", 86_400),
                Some(s) if !s.is_empty() => (s, 0),
                _ => continue,
            };
            let fraction = json_num(b, &["remaining_fraction"]).or_else(|| {
                let total = json_num(b, &["total_count"]).filter(|&t| t > 0.0)?;
                let rem = json_num(b, &["remaining_count"])?;
                Some(rem / total)
            });
            let Some(left) = fraction.filter(|f| (0.0..=1.0).contains(f)) else {
                continue;
            };
            let resets_at = b.get("reset_time").map(parse_iso_or_unix_ts).unwrap_or(0);
            windows.push(make_window(
                format!("{gname} · {period}"),
                (1.0 - left) * 100.0,
                resets_at,
                wsecs,
            ));
        }
    }
    (!windows.is_empty()).then_some(windows)
}

fn parse_pct_from_line(line: &str) -> Option<f64> {
    let idx = line.find('%')?;
    let before = line[..idx].trim_end();
    let num_str: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    num_str.parse::<f64>().ok().filter(|n| (0.0..=100.0).contains(n))
}

pub fn parse_muse_usage_output(text: &str) -> Option<Vec<AiLimitWindow>> {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    // 1. Try JSON payload first.
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            if let Some(arr) = v.get("windows").and_then(Value::as_array) {
                let mut windows = Vec::new();
                for w in arr {
                    let lbl = w
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("Quota")
                        .to_string();
                    let of = json_num(w, &["of", "limit"]).filter(|&o| o > 0.0).unwrap_or(100.0);
                    let used_pct = if let Some(u) = json_num(w, &["used", "used_percent", "used_percentage"]) {
                        u / of * 100.0
                    } else if let Some(rem) = json_num(w, &["remaining_fraction"]) {
                        (1.0 - rem) * 100.0
                    } else {
                        continue;
                    };
                    let resets_at = w
                        .get("resets_at")
                        .or_else(|| w.get("reset_time"))
                        .map(parse_iso_or_unix_ts)
                        .unwrap_or(0);
                    let secs = json_num(w, &["minutes"]).map(|m| (m * 60.0) as i64).unwrap_or(0);
                    windows.push(make_window(lbl, used_pct, resets_at, secs));
                }
                if !windows.is_empty() {
                    return Some(windows);
                }
            }
            if let Some(limits) = v.get("rate_limits") {
                if let Some(ws) = parse_claude_limits_obj(limits, "used_percentage") {
                    return Some(ws);
                }
            }
            if let (Some(used), Some(limit)) = (
                json_num(&v, &["daily_tokens_used", "tokens_used", "used"]),
                json_num(&v, &["daily_tokens_limit", "tokens_limit", "limit"]).filter(|&l| l > 0.0),
            ) {
                let resets_at = v.get("resets_at").map(parse_iso_or_unix_ts).unwrap_or(0);
                return Some(vec![make_window("Daily".to_string(), used / limit * 100.0, resets_at, 86_400)]);
            }
        }
    }

    // 2. Fallback: parse CLI text lines like "Daily: 42% used" or "Session remaining: 68%".
    let mut windows = Vec::new();
    for line in trimmed.lines() {
        let Some(pct) = parse_pct_from_line(line) else {
            continue;
        };
        let low = line.to_lowercase();
        let is_remaining = low.contains("remain") || low.contains("left") || low.contains("còn");
        let used = if is_remaining { 100.0 - pct } else { pct };
        let lbl = if low.contains("5h") || low.contains("session") {
            "5h"
        } else if low.contains("week") || low.contains("7d") {
            "7d"
        } else if low.contains("month") {
            "Monthly"
        } else {
            "Daily"
        };
        windows.push(make_window(lbl.to_string(), used, 0, 0));
    }
    (!windows.is_empty()).then_some(windows)
}

fn infer_brand(name: &str, id: &str) -> &'static str {
    let comb = format!("{} {}", name.to_lowercase(), id.to_lowercase());
    if comb.contains("claude") || comb.contains("anthropic") {
        "claude"
    } else if comb.contains("codex") || comb.contains("openai") || comb.contains("chatgpt") {
        "codex"
    } else if comb.contains("antigravity") || comb.contains("agy") {
        "antigravity"
    } else if comb.contains("muse") {
        "muse"
    } else {
        "custom"
    }
}

pub fn parse_custom_quota_json(json: &str, source_label: &str) -> Vec<AiProviderQuota> {
    let clean = json.trim_start_matches('\u{feff}');
    if let Some(ws) = parse_antigravity_usage_json(clean) {
        return vec![AiProviderQuota {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            brand: "antigravity".to_string(),
            status: "ok".to_string(),
            status_detail: "OK".to_string(),
            windows: ws,
            updated_at: now_hms(),
            source: source_label.to_string(),
        }];
    }
    let Ok(v) = serde_json::from_str::<Value>(clean) else {
        return Vec::new();
    };
    // T3 Code usageLimits schema
    if let Some(limits) = v.get("usageLimits") {
        if let Some(arr) = limits.get("windows").and_then(Value::as_array) {
            let name = v
                .get("displayName")
                .or_else(|| v.get("driver"))
                .and_then(Value::as_str)
                .unwrap_or("Custom AI")
                .to_string();
            let id = v
                .get("instanceId")
                .or_else(|| v.get("driver"))
                .and_then(Value::as_str)
                .unwrap_or(&name)
                .to_string();
            let windows: Vec<AiLimitWindow> = arr
                .iter()
                .filter_map(|w| {
                    let used = json_num(w, &["usedPercent", "used_percent"])?;
                    let lbl = w
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("Limit")
                        .to_string();
                    let resets_at = w.get("resetsAt").map(parse_iso_or_unix_ts).unwrap_or(0);
                    let secs = json_num(w, &["windowDurationMins"])
                        .map(|m| (m * 60.0) as i64)
                        .unwrap_or(0);
                    Some(make_window(lbl, used, resets_at, secs))
                })
                .collect();
            if !windows.is_empty() {
                let brand = infer_brand(&name, &id).to_string();
                return vec![AiProviderQuota {
                    id: format!("custom:{id}"),
                    name,
                    brand,
                    status: "ok".to_string(),
                    status_detail: "OK".to_string(),
                    windows,
                    updated_at: now_hms(),
                    source: source_label.to_string(),
                }];
            }
        }
    }

    // Smooth Pro custom schema: single object or array or { "accounts": [...] }
    let items: Vec<&Value> = if let Some(arr) = v.get("accounts").and_then(Value::as_array) {
        arr.iter().collect()
    } else if let Some(arr) = v.as_array() {
        arr.iter().collect()
    } else {
        vec![&v]
    };

    let mut out = Vec::new();
    for item in items {
        let Some(name) = item.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(w_arr) = item.get("windows").and_then(Value::as_array) else {
            continue;
        };
        let windows: Vec<AiLimitWindow> = w_arr
            .iter()
            .filter_map(|w| {
                let of = json_num(w, &["of", "limit"]).filter(|&o| o > 0.0).unwrap_or(100.0);
                let used = json_num(w, &["used", "used_percent", "used_percentage"])?;
                let lbl = w
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("Limit")
                    .to_string();
                let resets_at = w
                    .get("resets_at")
                    .or_else(|| w.get("resetsAt"))
                    .map(parse_iso_or_unix_ts)
                    .unwrap_or(0);
                let secs = json_num(w, &["minutes"]).map(|m| (m * 60.0) as i64).unwrap_or(0);
                Some(make_window(lbl, used / of * 100.0, resets_at, secs))
            })
            .collect();
        if windows.is_empty() {
            continue;
        }
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("custom:{}", name.to_lowercase().replace(' ', "_")));
        let brand = infer_brand(name, &id).to_string();
        out.push(AiProviderQuota {
            id,
            name: name.to_string(),
            brand,
            status: "ok".to_string(),
            status_detail: "OK".to_string(),
            windows,
            updated_at: now_hms(),
            source: source_label.to_string(),
        });
    }
    out
}

// ============================================================================
// Safe CLI helper (strict timeout + kill, no console window)
// ============================================================================

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let token = s
        .split_whitespace()
        .find(|t| t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))?;
    let mut parts = token
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>());
    let maj = parts.next()?.parse().ok()?;
    let min = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let pat = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    Some((maj, min, pat))
}

fn find_exe(name: &str, extra_paths: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.is_absolute() {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    extra_paths.iter().find(|p| p.is_file()).cloned()
}

fn run_cli_bounded(exe: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(app_data_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;

    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout.take(256 * 1024).read_to_string(&mut buf);
        let _ = tx.send(buf);
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return rx.recv_timeout(Duration::from_millis(800)).ok();
                }
                return None;
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
}

fn read_tail_text(path: &Path, max_bytes: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > max_bytes {
        let _ = f.seek(SeekFrom::Start(len - max_bytes));
    }
    let mut buf = String::new();
    let _ = f.read_to_string(&mut buf);
    Some(buf)
}

// ============================================================================
// Provider Probers
// ============================================================================

fn probe_claude_code(now: i64) -> AiProviderQuota {
    let home = home_dir();
    let vela_path = app_data_dir().join("claude-usage.json");
    let dot_claude = home.as_ref().map(|h| h.join(".claude"));
    let dot_claude_usage = dot_claude.as_ref().map(|d| d.join("usage.json"));
    let dot_claude_json = home.as_ref().map(|h| h.join(".claude.json"));

    if let Ok(text) = fs::read_to_string(&vela_path) {
        if let Some(ws) = parse_claude_status_json(&text) {
            return AiProviderQuota {
                id: "claude_code".to_string(),
                name: "Claude Code".to_string(),
                brand: "claude".to_string(),
                status: "ok".to_string(),
                status_detail: "Status line".to_string(),
                windows: ws,
                updated_at: now_hms(),
                source: "claude-usage.json".to_string(),
            };
        }
    }
    if let Some(ref p) = dot_claude_usage {
        if let Ok(text) = fs::read_to_string(p) {
            if let Some(ws) = parse_claude_status_json(&text) {
                return AiProviderQuota {
                    id: "claude_code".to_string(),
                    name: "Claude Code".to_string(),
                    brand: "claude".to_string(),
                    status: "ok".to_string(),
                    status_detail: "Local usage".to_string(),
                    windows: ws,
                    updated_at: now_hms(),
                    source: "~/.claude/usage.json".to_string(),
                };
            }
        }
    }
    if let Some(ref p) = dot_claude_json {
        if let Ok(text) = fs::read_to_string(p) {
            if let Some(ws) = parse_claude_cache_json(&text, now) {
                return AiProviderQuota {
                    id: "claude_code".to_string(),
                    name: "Claude Code".to_string(),
                    brand: "claude".to_string(),
                    status: "ok".to_string(),
                    status_detail: "Cached /usage".to_string(),
                    windows: ws,
                    updated_at: now_hms(),
                    source: "~/.claude.json".to_string(),
                };
            }
        }
    }

    let installed = dot_claude.map(|d| d.is_dir()).unwrap_or(false)
        || find_exe("claude.exe", &[]).is_some();
    AiProviderQuota {
        id: "claude_code".to_string(),
        name: "Claude Code".to_string(),
        brand: "claude".to_string(),
        status: if installed { "installed" } else { "missing" }.to_string(),
        status_detail: if installed {
            "Chạy /usage trong Claude Code hoặc gắn Status Hook"
        } else {
            "Chưa cài Claude Code"
        }
        .to_string(),
        windows: Vec::new(),
        updated_at: now_hms(),
        source: "Local".to_string(),
    }
}

fn probe_claude_web(claude_code: &AiProviderQuota) -> AiProviderQuota {
    let web_path = app_data_dir().join("claude-web-usage.json");
    if let Ok(text) = fs::read_to_string(&web_path) {
        if let Some(ws) = parse_claude_status_json(&text) {
            return AiProviderQuota {
                id: "claude".to_string(),
                name: "Claude".to_string(),
                brand: "claude".to_string(),
                status: "ok".to_string(),
                status_detail: "Web / JSON".to_string(),
                windows: ws,
                updated_at: now_hms(),
                source: "claude-web-usage.json".to_string(),
            };
        }
    }
    if claude_code.status == "ok" && !claude_code.windows.is_empty() {
        return AiProviderQuota {
            id: "claude".to_string(),
            name: "Claude".to_string(),
            brand: "claude".to_string(),
            status: "ok".to_string(),
            status_detail: "Dùng chung hạn mức gói Claude".to_string(),
            windows: claude_code.windows.clone(),
            updated_at: claude_code.updated_at.clone(),
            source: format!("Claude Account (via {})", claude_code.source),
        };
    }
    let has_desktop = std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Claude").is_dir())
        .unwrap_or(false);
    AiProviderQuota {
        id: "claude".to_string(),
        name: "Claude".to_string(),
        brand: "claude".to_string(),
        status: if has_desktop || claude_code.status == "installed" {
            "installed"
        } else {
            "missing"
        }
        .to_string(),
        status_detail: if has_desktop {
            "Thêm claude-web-usage.json hoặc dùng Claude Code /usage"
        } else {
            "Chưa có dữ liệu Claude.ai"
        }
        .to_string(),
        windows: Vec::new(),
        updated_at: now_hms(),
        source: "Local".to_string(),
    }
}

fn collect_recent_jsonl(dir: &Path, depth: usize, out: &mut Vec<(SystemTime, PathBuf)>) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_recent_jsonl(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("jsonl"))
            .unwrap_or(false)
        {
            if let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) {
                out.push((mtime, p));
            }
        }
    }
}

fn probe_codex(now: i64) -> AiProviderQuota {
    let Some(home) = home_dir() else {
        return AiProviderQuota {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            brand: "codex".to_string(),
            status: "missing".to_string(),
            status_detail: "Chưa cài Codex".to_string(),
            windows: Vec::new(),
            updated_at: now_hms(),
            source: "Local".to_string(),
        };
    };
    let codex_dir = home.join(".codex");
    let direct_usage = codex_dir.join("usage.json");
    if let Ok(text) = fs::read_to_string(&direct_usage) {
        if let Some(ws) = parse_codex_jsonl(&text, now) {
            return AiProviderQuota {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                brand: "codex".to_string(),
                status: "ok".to_string(),
                status_detail: "Local usage".to_string(),
                windows: ws,
                updated_at: now_hms(),
                source: "~/.codex/usage.json".to_string(),
            };
        }
    }

    let sessions_dir = codex_dir.join("sessions");
    let mut files = Vec::new();
    collect_recent_jsonl(&sessions_dir, 0, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().take(5) {
        if let Some(text) = read_tail_text(&path, 256 * 1024) {
            if let Some(ws) = parse_codex_jsonl(&text, now) {
                return AiProviderQuota {
                    id: "codex".to_string(),
                    name: "Codex".to_string(),
                    brand: "codex".to_string(),
                    status: "ok".to_string(),
                    status_detail: "Session log".to_string(),
                    windows: ws,
                    updated_at: now_hms(),
                    source: "~/.codex/sessions".to_string(),
                };
            }
        }
    }

    let has_auth = codex_dir.join("auth.json").is_file() || codex_dir.is_dir();
    AiProviderQuota {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        brand: "codex".to_string(),
        status: if has_auth { "installed" } else { "missing" }.to_string(),
        status_detail: if has_auth {
            "Đã đăng nhập Codex · chờ phiên tiếp theo"
        } else {
            "Chưa cài Codex"
        }
        .to_string(),
        windows: Vec::new(),
        updated_at: now_hms(),
        source: "Local".to_string(),
    }
}

fn agy_cache() -> &'static Mutex<Option<(AiProviderQuota, Instant)>> {
    static C: OnceLock<Mutex<Option<(AiProviderQuota, Instant)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn probe_antigravity(include_cli: bool, enabled: bool) -> AiProviderQuota {
    // Instant local override / cache file first.
    let local_override = app_data_dir().join("antigravity-usage.json");
    if let Ok(text) = fs::read_to_string(&local_override) {
        if let Some(ws) = parse_antigravity_usage_json(&text) {
            return AiProviderQuota {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                brand: "antigravity".to_string(),
                status: "ok".to_string(),
                status_detail: "Local JSON".to_string(),
                windows: ws,
                updated_at: now_hms(),
                source: "antigravity-usage.json".to_string(),
            };
        }
    }

    let mut extras = Vec::new();
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(la).join(r"agy\bin\agy.exe"));
    }
    let Some(exe) = find_exe("agy.exe", &extras) else {
        return AiProviderQuota {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            brand: "antigravity".to_string(),
            status: "missing".to_string(),
            status_detail: "Chưa tìm thấy agy.exe".to_string(),
            windows: Vec::new(),
            updated_at: now_hms(),
            source: "CLI".to_string(),
        };
    };

    if let Ok(g) = agy_cache().lock() {
        if let Some((ref cached, ts)) = *g {
            if !include_cli || ts.elapsed() < Duration::from_secs(300) {
                return cached.clone();
            }
        }
    }

    if !include_cli || !enabled {
        return AiProviderQuota {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            brand: "antigravity".to_string(),
            status: "installed".to_string(),
            status_detail: if enabled {
                "Bấm Làm mới để đọc hạn mức từ agy CLI"
            } else {
                "Đang tắt truy vấn agy CLI trong Cài đặt"
            }
            .to_string(),
            windows: Vec::new(),
            updated_at: now_hms(),
            source: "agy CLI".to_string(),
        };
    }

    let ver_str = run_cli_bounded(&exe, &["--version"], Duration::from_secs(4)).unwrap_or_default();
    let ver = parse_semver(&ver_str);
    let args: &[&str] = match ver {
        Some(v) if v >= (1, 5, 22) => &["usage", "--json"],
        Some(v) if v >= (1, 4, 8) => &["-p", "/usage", "--output-format", "json", "--print-timeout", "10s"],
        _ => {
            return AiProviderQuota {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                brand: "antigravity".to_string(),
                status: "error".to_string(),
                status_detail: format!("Phiên bản agy CLI không hỗ trợ ({})", ver_str.trim()),
                windows: Vec::new(),
                updated_at: now_hms(),
                source: "agy CLI".to_string(),
            };
        }
    };

    let result = if let Some(out) = run_cli_bounded(&exe, args, Duration::from_secs(12)) {
        if let Some(ws) = parse_antigravity_usage_json(&out) {
            AiProviderQuota {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                brand: "antigravity".to_string(),
                status: "ok".to_string(),
                status_detail: format!("agy {}", ver_str.trim()),
                windows: ws,
                updated_at: now_hms(),
                source: "agy CLI".to_string(),
            }
        } else {
            AiProviderQuota {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                brand: "antigravity".to_string(),
                status: "installed".to_string(),
                status_detail: "agy CLI chưa trả về dữ liệu hạn mức".to_string(),
                windows: Vec::new(),
                updated_at: now_hms(),
                source: "agy CLI".to_string(),
            }
        }
    } else {
        AiProviderQuota {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            brand: "antigravity".to_string(),
            status: "error".to_string(),
            status_detail: "agy CLI timeout hoặc chưa đăng nhập".to_string(),
            windows: Vec::new(),
            updated_at: now_hms(),
            source: "agy CLI".to_string(),
        }
    };

    if let Ok(mut g) = agy_cache().lock() {
        *g = Some((result.clone(), Instant::now()));
    }
    result
}

fn muse_cache() -> &'static Mutex<Option<(AiProviderQuota, Instant)>> {
    static C: OnceLock<Mutex<Option<(AiProviderQuota, Instant)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn probe_muse_ai(include_cli: bool, enabled: bool) -> AiProviderQuota {
    let mut candidates = vec![app_data_dir().join("muse-usage.json")];
    if let Some(home) = home_dir() {
        candidates.push(home.join(r".muse\usage.json"));
        candidates.push(home.join(r".local\share\muse\usage.json"));
    }
    for p in &candidates {
        if let Ok(text) = fs::read_to_string(p) {
            if let Some(ws) = parse_muse_usage_output(&text) {
                return AiProviderQuota {
                    id: "muse_ai".to_string(),
                    name: "Muse AI".to_string(),
                    brand: "muse".to_string(),
                    status: "ok".to_string(),
                    status_detail: "Local usage".to_string(),
                    windows: ws,
                    updated_at: now_hms(),
                    source: p.file_name().unwrap_or_default().to_string_lossy().to_string(),
                };
            }
        }
    }

    let has_api_key = std::env::var("MODEL_API_KEY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    let muse_exe = find_exe("muse.exe", &[]);

    if let Some(exe) = muse_exe {
        if let Ok(g) = muse_cache().lock() {
            if let Some((ref cached, ts)) = *g {
                if !include_cli || ts.elapsed() < Duration::from_secs(300) {
                    return cached.clone();
                }
            }
        }
        if include_cli && enabled {
            if let Some(out) = run_cli_bounded(&exe, &["usage", "--json"], Duration::from_secs(6))
                .or_else(|| run_cli_bounded(&exe, &["usage"], Duration::from_secs(6)))
            {
                if let Some(ws) = parse_muse_usage_output(&out) {
                    let q = AiProviderQuota {
                        id: "muse_ai".to_string(),
                        name: "Muse AI".to_string(),
                        brand: "muse".to_string(),
                        status: "ok".to_string(),
                        status_detail: "muse CLI".to_string(),
                        windows: ws,
                        updated_at: now_hms(),
                        source: "muse usage".to_string(),
                    };
                    if let Ok(mut g) = muse_cache().lock() {
                        *g = Some((q.clone(), Instant::now()));
                    }
                    return q;
                }
            }
        }
        return AiProviderQuota {
            id: "muse_ai".to_string(),
            name: "Muse AI".to_string(),
            brand: "muse".to_string(),
            status: "installed".to_string(),
            status_detail: "Đã phát hiện muse CLI · bấm Làm mới".to_string(),
            windows: Vec::new(),
            updated_at: now_hms(),
            source: "muse CLI".to_string(),
        };
    }

    AiProviderQuota {
        id: "muse_ai".to_string(),
        name: "Muse AI".to_string(),
        brand: "muse".to_string(),
        status: if has_api_key { "installed" } else { "missing" }.to_string(),
        status_detail: if has_api_key {
            "Có MODEL_API_KEY · thêm nguồn JSON để xem hạn mức"
        } else {
            "Chưa cài Muse CLI / chưa có muse-usage.json"
        }
        .to_string(),
        windows: Vec::new(),
        updated_at: now_hms(),
        source: "Local".to_string(),
    }
}

fn load_custom_sources(cfg: &AppConfig, allow_network: bool) -> Vec<AiProviderQuota> {
    let mut out = Vec::new();
    if let Ok(text) = fs::read_to_string(imported_quota_path()) {
        out.extend(parse_custom_quota_json(&text, "Imported JSON"));
    }
    for src in &cfg.ai_custom_sources {
        let trimmed = src.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("https://") {
            if !allow_network {
                continue;
            }
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                let res = rt.block_on(async {
                    let client = reqwest::Client::builder()
                        .timeout(Duration::from_secs(5))
                        .build()
                        .ok()?;
                    client.get(trimmed).send().await.ok()?.text().await.ok()
                });
                if let Some(body) = res {
                    out.extend(parse_custom_quota_json(&body, trimmed));
                }
            }
        } else if Path::new(trimmed).is_file() {
            if let Ok(text) = fs::read_to_string(trimmed) {
                out.extend(parse_custom_quota_json(&text, trimmed));
            }
        }
    }
    out
}

// ============================================================================
// Cache, Public Entrypoints & Background Worker
// ============================================================================

fn snapshot_cache() -> &'static Mutex<AiLimitsSnapshot> {
    static C: OnceLock<Mutex<AiLimitsSnapshot>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(AiLimitsSnapshot::default()))
}

pub fn latest_snapshot() -> AiLimitsSnapshot {
    snapshot_cache()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn scan_ai_limits_fast(cfg: &AppConfig) -> AiLimitsSnapshot {
    scan_ai_limits_inner(cfg, false, false)
}

pub fn scan_ai_limits(cfg: &AppConfig, include_cli: bool) -> AiLimitsSnapshot {
    scan_ai_limits_inner(cfg, include_cli, include_cli)
}

fn scan_ai_limits_inner(
    cfg: &AppConfig,
    include_cli: bool,
    allow_network: bool,
) -> AiLimitsSnapshot {
    let now = now_unix();
    let claude_code = probe_claude_code(now);
    let claude = probe_claude_web(&claude_code);
    let codex = probe_codex(now);
    let antigravity = probe_antigravity(include_cli, cfg.ai_enable_antigravity_cli);
    let muse = probe_muse_ai(include_cli, cfg.ai_enable_muse_cli);

    let mut providers = vec![claude, claude_code, codex, antigravity, muse];
    for custom in load_custom_sources(cfg, allow_network) {
        if let Some(existing) = providers.iter_mut().find(|p| p.id == custom.id) {
            *existing = custom;
        } else {
            providers.push(custom);
        }
    }

    let snap = AiLimitsSnapshot {
        providers,
        last_scan_time: now_hms(),
    };
    if let Ok(mut g) = snapshot_cache().lock() {
        *g = snap.clone();
    }
    snap
}

pub fn save_imported_quota_json(json: &str) -> Result<usize, String> {
    let parsed = parse_custom_quota_json(json, "Imported JSON");
    if parsed.is_empty() {
        return Err("JSON không đúng định dạng hạn mức AI (cần name/windows hoặc usage report)".to_string());
    }
    fs::write(imported_quota_path(), json.as_bytes())
        .map_err(|e| format!("Không thể lưu file: {e}"))?;
    Ok(parsed.len())
}

pub fn claude_status_hook_snippet() -> String {
    let target = app_data_dir().join("claude-usage.json");
    let escaped = target.to_string_lossy().replace('\\', "\\\\");
    format!(
        "powershell -NoProfile -Command \"$in = [Console]::In.ReadToEnd(); Set-Content -Path '{escaped}' -Value $in -Encoding UTF8\""
    )
}

pub fn spawn_ai_limits_worker(
    cfg: Arc<Mutex<AppConfig>>,
    proxy: EventLoopProxy<AppEvent>,
) -> mpsc::Sender<bool> {
    let (tx, rx) = mpsc::channel::<bool>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1400));
        let mut last_json = String::new();
        let mut alerted: HashMap<String, bool> = HashMap::new();
        let mut first_run = true;

        loop {
            let include_cli = if first_run {
                first_run = false;
                true
            } else {
                false
            };
            let cfg_snap = cfg.lock().map(|c| c.clone()).unwrap_or_default();
            let snap = scan_ai_limits(&cfg_snap, include_cli);

            if cfg_snap.ai_low_quota_alert {
                for p in &snap.providers {
                    for w in &p.windows {
                        let key = format!("{}:{}", p.id, w.label);
                        if w.used_pct >= 90.0 {
                            if alerted.insert(key.clone(), true) != Some(true) {
                                let alert = PillAlert {
                                    id: format!("ai_quota_{}_{}", p.id, w.label),
                                    kind: "notification".to_string(),
                                    app_name: "AI Limits".to_string(),
                                    title: format!("{} sắp hết hạn mức ({:.0}%)", p.name, w.used_pct),
                                    body: format!("Cửa sổ {} đã dùng {:.0}%", w.label, w.used_pct),
                                    otp_code: None,
                                    thumb_data_uri: None,
                                    file_path: None,
                                    timestamp: Local::now().format("%H:%M").to_string(),
                                    ttl_secs: 10,
                                };
                                pill_alerts::record_alert(&alert);
                                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                            }
                        } else if w.used_pct < 75.0 {
                            alerted.remove(&key);
                        }
                    }
                }
            }

            if let Ok(ser) = serde_json::to_string(&snap.providers) {
                if ser != last_json {
                    last_json = ser;
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::AiLimits { data: snap }));
                }
            }

            match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(mut force_cli) => {
                    while let Ok(more) = rx.try_recv() {
                        force_cli |= more;
                    }
                    let cfg_now = cfg.lock().map(|c| c.clone()).unwrap_or_default();
                    let fresh = scan_ai_limits(&cfg_now, force_cli);
                    if let Ok(ser) = serde_json::to_string(&fresh.providers) {
                        last_json = ser;
                    }
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::AiLimits { data: fresh }));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}
