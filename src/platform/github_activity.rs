use crate::config::AppConfig;
use crate::ipc::{BackendEvent, GitHubEventItem, GitHubSnapshot};
use crate::windows_ui::AppEvent;
use chrono::{DateTime, Duration as ChronoDuration, Local, Utc};
use serde_json::Value;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

fn cache() -> &'static Mutex<GitHubSnapshot> {
    static C: OnceLock<Mutex<GitHubSnapshot>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(GitHubSnapshot {
            status: "unconfigured".to_string(),
            ..Default::default()
        })
    })
}

pub fn latest_snapshot() -> GitHubSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn parse_github_events(json: &str) -> Result<(Vec<GitHubEventItem>, u32), String> {
    let arr: Vec<Value> = serde_json::from_str(json).map_err(|e| format!("GitHub JSON lỗi: {e}"))?;
    let cutoff = Utc::now() - ChronoDuration::days(7);
    let mut pushes_7d = 0u32;
    let mut out = Vec::new();

    for ev in arr.iter().take(20) {
        let id = ev.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let kind = ev.get("type").and_then(|x| x.as_str()).unwrap_or("Event").to_string();
        let repo = ev
            .get("repo")
            .and_then(|r| r.get("name"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let created_raw = ev.get("created_at").and_then(|x| x.as_str()).unwrap_or("");
        let is_recent = DateTime::parse_from_rfc3339(created_raw)
            .map(|dt| dt.with_timezone(&Utc) >= cutoff)
            .unwrap_or(false);
        let created_at = DateTime::parse_from_rfc3339(created_raw)
            .map(|dt| dt.with_timezone(&Local).format("%d/%m %H:%M").to_string())
            .unwrap_or_else(|_| created_raw.chars().take(16).collect());

        let payload = ev.get("payload");
        let (summary, url) = match kind.as_str() {
            "PushEvent" => {
                let commits = payload
                    .and_then(|p| p.get("commits"))
                    .and_then(|c| c.as_array())
                    .map(|a| a.len() as u32)
                    .unwrap_or_else(|| {
                        payload
                            .and_then(|p| p.get("size"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(1) as u32
                    });
                if is_recent {
                    pushes_7d = pushes_7d.saturating_add(commits);
                }
                let msg = payload
                    .and_then(|p| p.get("commits"))
                    .and_then(|c| c.as_array())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.as_str())
                    .and_then(|m| m.lines().next())
                    .unwrap_or("Đã đẩy commit");
                (format!("Push ({commits}): {msg}"), format!("https://github.com/{repo}"))
            }
            "PullRequestEvent" => {
                let act = payload.and_then(|p| p.get("action")).and_then(|x| x.as_str()).unwrap_or("updated");
                let title = payload
                    .and_then(|p| p.get("pull_request"))
                    .and_then(|pr| pr.get("title"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("Pull Request");
                let u = payload
                    .and_then(|p| p.get("pull_request"))
                    .and_then(|pr| pr.get("html_url"))
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("https://github.com/{repo}"));
                (format!("PR {act}: {title}"), u)
            }
            "IssuesEvent" => {
                let act = payload.and_then(|p| p.get("action")).and_then(|x| x.as_str()).unwrap_or("updated");
                let title = payload
                    .and_then(|p| p.get("issue"))
                    .and_then(|i| i.get("title"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("Issue");
                let u = payload
                    .and_then(|p| p.get("issue"))
                    .and_then(|i| i.get("html_url"))
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("https://github.com/{repo}"));
                (format!("Issue {act}: {title}"), u)
            }
            "WatchEvent" => ("Đã star repository".to_string(), format!("https://github.com/{repo}")),
            "ForkEvent" => ("Đã fork repository".to_string(), format!("https://github.com/{repo}")),
            "CreateEvent" => {
                let rt = payload.and_then(|p| p.get("ref_type")).and_then(|x| x.as_str()).unwrap_or("ref");
                let rf = payload.and_then(|p| p.get("ref")).and_then(|x| x.as_str()).unwrap_or("");
                (format!("Tạo {rt} {rf}").trim().to_string(), format!("https://github.com/{repo}"))
            }
            "ReleaseEvent" => {
                let tag = payload
                    .and_then(|p| p.get("release"))
                    .and_then(|r| r.get("tag_name"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                (format!("Release {tag}").trim().to_string(), format!("https://github.com/{repo}/releases"))
            }
            _ => (kind.replace("Event", ""), format!("https://github.com/{repo}")),
        };

        out.push(GitHubEventItem {
            id,
            kind,
            repo,
            summary,
            url,
            created_at,
        });
    }
    Ok((out, pushes_7d))
}

pub async fn fetch_github(username: &str, token: &str) -> GitHubSnapshot {
    let user = username.trim().trim_start_matches('@');
    if user.is_empty() {
        let snap = GitHubSnapshot {
            status: "unconfigured".to_string(),
            updated_at: Local::now().format("%H:%M").to_string(),
            ..Default::default()
        };
        if let Ok(mut g) = cache().lock() {
            *g = snap.clone();
        }
        return snap;
    }

    let env_tok = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    let eff_tok = if !token.trim().is_empty() {
        token.trim()
    } else {
        env_tok.trim()
    };

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Vela-Desktop/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return GitHubSnapshot {
                status: "error".to_string(),
                username: user.to_string(),
                error: Some(e.to_string()),
                updated_at: Local::now().format("%H:%M").to_string(),
                ..Default::default()
            };
        }
    };

    let mut prof_req = client
        .get(format!("https://api.github.com/users/{user}"))
        .header("Accept", "application/vnd.github+json");
    let mut ev_req = client
        .get(format!("https://api.github.com/users/{user}/events/public?per_page=20"))
        .header("Accept", "application/vnd.github+json");
    if !eff_tok.is_empty() {
        prof_req = prof_req.bearer_auth(eff_tok);
        ev_req = ev_req.bearer_auth(eff_tok);
    }

    let mut snap = GitHubSnapshot {
        status: "ok".to_string(),
        username: user.to_string(),
        updated_at: Local::now().format("%H:%M").to_string(),
        ..Default::default()
    };

    match prof_req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(v) = resp.json::<Value>().await {
                snap.display_name = v
                    .get("name")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(user)
                    .to_string();
                snap.avatar_url = v.get("avatar_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
                snap.public_repos = v.get("public_repos").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                snap.followers = v.get("followers").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
        Ok(resp) => {
            snap.status = "error".to_string();
            snap.error = Some(format!("GitHub API HTTP {}", resp.status()));
            if let Ok(mut g) = cache().lock() {
                *g = snap.clone();
            }
            return snap;
        }
        Err(e) => {
            snap.status = "error".to_string();
            snap.error = Some(e.to_string());
            if let Ok(mut g) = cache().lock() {
                *g = snap.clone();
            }
            return snap;
        }
    }

    if let Ok(resp) = ev_req.send().await {
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                if let Ok((items, pushes)) = parse_github_events(&text) {
                    snap.events = items;
                    snap.recent_pushes_7d = pushes;
                }
            }
        }
    }

    if !eff_tok.is_empty() {
        if let Ok(resp) = client
            .get("https://api.github.com/notifications?per_page=50")
            .header("Accept", "application/vnd.github+json")
            .bearer_auth(eff_tok)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(arr) = resp.json::<Vec<Value>>().await {
                    snap.unread_notifications = Some(arr.len() as u32);
                }
            }
        }
    }

    if let Ok(mut g) = cache().lock() {
        *g = snap.clone();
    }
    snap
}

pub fn spawn_github_worker(
    cfg: Arc<Mutex<AppConfig>>,
    proxy: EventLoopProxy<AppEvent>,
    rt: tokio::runtime::Handle,
) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2200));
        loop {
            let (enabled, user, token) = cfg
                .lock()
                .map(|c| {
                    (
                        c.show_github_on_dock,
                        c.github_username.clone(),
                        c.github_token.clone(),
                    )
                })
                .unwrap_or((true, String::new(), String::new()));

            if enabled || !user.is_empty() {
                let snap = rt.block_on(fetch_github(&user, &token));
                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::GitHub { data: snap }));
            }

            match rx.recv_timeout(Duration::from_secs(5 * 60)) {
                Ok(()) => while rx.try_recv().is_ok() {},
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}
