use crate::ipc::UpdateStatus;
use chrono::Local;
use serde_json::Value;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const DETACHED_PROCESS: u32 = 0x00000008;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

fn cache() -> &'static Mutex<UpdateStatus> {
    static C: OnceLock<Mutex<UpdateStatus>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(UpdateStatus {
            state: "idle".to_string(),
            current_version: CURRENT_VERSION.to_string(),
            ..Default::default()
        })
    })
}

pub fn latest_status() -> UpdateStatus {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn set_status(status: UpdateStatus) {
    if let Ok(mut g) = cache().lock() {
        *g = status;
    }
}

fn parse_semver(s: &str) -> (u32, u32, u32) {
    let clean = s
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("0");
    let mut parts = clean.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

pub async fn check_latest_release(repo: &str) -> UpdateStatus {
    let clean_repo = repo.trim().trim_matches('/');
    let mut status = UpdateStatus {
        state: "checking".to_string(),
        current_version: CURRENT_VERSION.to_string(),
        checked_at: Local::now().format("%H:%M").to_string(),
        ..Default::default()
    };
    set_status(status.clone());

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Vela-Updater/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            status.state = "error".to_string();
            status.error = Some(e.to_string());
            set_status(status.clone());
            return status;
        }
    };

    let url = format!("https://api.github.com/repos/{clean_repo}/releases/latest");
    let resp = match client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            status.state = "error".to_string();
            status.error = Some(e.to_string());
            set_status(status.clone());
            return status;
        }
    };

    if !resp.status().is_success() {
        status.state = if resp.status().as_u16() == 404 {
            "up_to_date".to_string()
        } else {
            "error".to_string()
        };
        if status.state == "error" {
            status.error = Some(format!("GitHub HTTP {}", resp.status()));
        } else {
            status.latest_version = CURRENT_VERSION.to_string();
            status.notes = "Chưa có bản Release nào trên repo".to_string();
        }
        set_status(status.clone());
        return status;
    }

    let v: Value = match resp.json().await {
        Ok(val) => val,
        Err(e) => {
            status.state = "error".to_string();
            status.error = Some(e.to_string());
            set_status(status.clone());
            return status;
        }
    };

    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .unwrap_or(CURRENT_VERSION)
        .to_string();
    status.latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    status.release_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    status.notes = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .chars()
        .take(500)
        .collect();

    if let Some(assets) = v.get("assets").and_then(|a| a.as_array()) {
        // Prefer .msi installer, fall back to .exe.
        let picked = assets
            .iter()
            .find(|a| {
                a.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.to_ascii_lowercase().ends_with(".msi"))
                    .unwrap_or(false)
            })
            .or_else(|| {
                assets.iter().find(|a| {
                    a.get("name")
                        .and_then(|n| n.as_str())
                        .map(|n| n.to_ascii_lowercase().ends_with(".exe"))
                        .unwrap_or(false)
                })
            });
        if let Some(asset) = picked {
            status.asset_name = asset.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            status.download_url = asset
                .get("browser_download_url")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
        }
    }

    status.state = if is_newer_version(CURRENT_VERSION, &status.latest_version) {
        "available".to_string()
    } else {
        "up_to_date".to_string()
    };
    set_status(status.clone());
    status
}

fn is_allowed_update_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    matches!(
        parsed.host_str().unwrap_or(""),
        "github.com" | "objects.githubusercontent.com" | "github-releases.githubusercontent.com"
    )
}

pub async fn download_and_launch_update(download_url: &str, asset_name: &str) -> Result<String, String> {
    if !is_allowed_update_url(download_url) {
        return Err("URL cập nhật không hợp lệ (chỉ chấp nhận HTTPS từ GitHub)".to_string());
    }
    let clean_name: String = asset_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if clean_name.is_empty() {
        return Err("Tên file cập nhật không hợp lệ".to_string());
    }

    let dir = std::env::temp_dir().join("VelaUpdate");
    let _ = fs::create_dir_all(&dir);
    let dest: PathBuf = dir.join(&clean_name);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent("Vela-Updater/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let bytes = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    fs::write(&dest, &bytes).map_err(|e| e.to_string())?;

    if clean_name.to_ascii_lowercase().ends_with(".msi") {
        Command::new("msiexec.exe")
            .args(["/i", &dest.to_string_lossy(), "/passive"])
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok("Đang chạy trình cài đặt MSI bản mới...".to_string())
    } else if clean_name.to_ascii_lowercase().ends_with(".exe") {
        let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let script = dir.join("apply_update.cmd");
        let cmd_text = format!(
            "@echo off\r\ntimeout /t 2 /nobreak >nul\r\ncopy /Y \"{}\" \"{}\" >nul\r\nstart \"\" \"{}\"\r\n",
            dest.display(),
            cur_exe.display(),
            cur_exe.display()
        );
        fs::write(&script, cmd_text).map_err(|e| e.to_string())?;
        Command::new("cmd.exe")
            .args(["/C", &script.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok("Đang cập nhật vela.exe và khởi động lại...".to_string())
    } else {
        Err("Định dạng gói cập nhật không được hỗ trợ".to_string())
    }
}
