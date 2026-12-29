use crate::config::AppConfig;
use crate::ipc::{BackendEvent, WeatherDay, WeatherHour, WeatherSnapshot};
use crate::windows_ui::AppEvent;
use chrono::Local;
use serde_json::Value;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

fn cache() -> &'static Mutex<WeatherSnapshot> {
    static C: OnceLock<Mutex<WeatherSnapshot>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(WeatherSnapshot {
            status: "loading".to_string(),
            unit: "c".to_string(),
            ..Default::default()
        })
    })
}

pub fn latest_snapshot() -> WeatherSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn weather_code_label(code: i32) -> &'static str {
    match code {
        0 => "Trời quang",
        1 => "Ít mây",
        2 => "Mây rải rác",
        3 => "Nhiều mây",
        45 | 48 => "Sương mù",
        51 | 53 | 55 => "Mưa phùn",
        56 | 57 => "Mưa phùn lạnh",
        61 => "Mưa nhẹ",
        63 => "Mưa vừa",
        65 => "Mưa to",
        66 | 67 => "Mưa đá lạnh",
        71 | 73 | 75 | 77 => "Tuyết rơi",
        80 | 81 => "Mưa rào",
        82 => "Mưa rào lớn",
        85 | 86 => "Mưa tuyết",
        95 => "Dông",
        96 | 99 => "Dông kèm mưa đá",
        _ => "Không rõ",
    }
}

pub fn parse_open_meteo_response(
    json: &str,
    city: &str,
    country: &str,
    unit: &str,
) -> Result<WeatherSnapshot, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("Weather JSON lỗi: {e}"))?;
    let cur = v
        .get("current")
        .ok_or_else(|| "Thiếu dữ liệu thời tiết hiện tại".to_string())?;

    let code = cur.get("weather_code").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    let temp = cur.get("temperature_2m").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    let feels_like = cur
        .get("apparent_temperature")
        .and_then(|x| x.as_f64())
        .unwrap_or(temp as f64) as f32;
    let humidity = cur
        .get("relative_humidity_2m")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min(100) as u8;
    let wind_kmh = cur
        .get("wind_speed_10m")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0) as f32;
    let is_day = cur.get("is_day").and_then(|x| x.as_i64()).unwrap_or(1) != 0;

    let mut hourly = Vec::new();
    if let Some(h) = v.get("hourly") {
        let times = h.get("time").and_then(|x| x.as_array());
        let temps = h.get("temperature_2m").and_then(|x| x.as_array());
        let codes = h.get("weather_code").and_then(|x| x.as_array());
        let days = h.get("is_day").and_then(|x| x.as_array());
        let probs = h.get("precipitation_probability").and_then(|x| x.as_array());
        if let (Some(ts), Some(tps)) = (times, temps) {
            let now_hour = Local::now().format("%Y-%m-%dT%H").to_string();
            let start = ts
                .iter()
                .position(|x| x.as_str().unwrap_or("") >= now_hour.as_str())
                .unwrap_or(0);
            for i in start..(start + 12).min(ts.len()).min(tps.len()) {
                let raw_t = ts[i].as_str().unwrap_or("");
                let hhmm = raw_t.split('T').nth(1).unwrap_or(raw_t).chars().take(5).collect();
                hourly.push(WeatherHour {
                    time: hhmm,
                    temp: tps[i].as_f64().unwrap_or(0.0) as f32,
                    code: codes
                        .and_then(|a| a.get(i))
                        .and_then(|x| x.as_i64())
                        .unwrap_or(code as i64) as i32,
                    is_day: days
                        .and_then(|a| a.get(i))
                        .and_then(|x| x.as_i64())
                        .unwrap_or(if is_day { 1 } else { 0 })
                        != 0,
                    precip_prob: probs
                        .and_then(|a| a.get(i))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0)
                        .min(100) as u8,
                });
            }
        }
    }

    let mut daily = Vec::new();
    if let Some(d) = v.get("daily") {
        let dates = d.get("time").and_then(|x| x.as_array());
        let mins = d.get("temperature_2m_min").and_then(|x| x.as_array());
        let maxs = d.get("temperature_2m_max").and_then(|x| x.as_array());
        let codes = d.get("weather_code").and_then(|x| x.as_array());
        let probs = d
            .get("precipitation_probability_max")
            .and_then(|x| x.as_array());
        if let (Some(ds), Some(mns), Some(mxs)) = (dates, mins, maxs) {
            for i in 0..ds.len().min(mns.len()).min(mxs.len()).min(7) {
                daily.push(WeatherDay {
                    date: ds[i].as_str().unwrap_or("").to_string(),
                    min_temp: mns[i].as_f64().unwrap_or(0.0) as f32,
                    max_temp: mxs[i].as_f64().unwrap_or(0.0) as f32,
                    code: codes
                        .and_then(|a| a.get(i))
                        .and_then(|x| x.as_i64())
                        .unwrap_or(0) as i32,
                    precip_prob: probs
                        .and_then(|a| a.get(i))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0)
                        .min(100) as u8,
                });
            }
        }
    }

    Ok(WeatherSnapshot {
        status: "ok".to_string(),
        city: city.to_string(),
        country: country.to_string(),
        unit: if unit == "f" { "f" } else { "c" }.to_string(),
        temp,
        feels_like,
        humidity,
        wind_kmh,
        code,
        condition: weather_code_label(code).to_string(),
        is_day,
        hourly,
        daily,
        updated_at: Local::now().format("%H:%M").to_string(),
        error: None,
    })
}

async fn resolve_coords(client: &reqwest::Client, city_query: &str) -> (f64, f64, String, String) {
    let trimmed = city_query.trim();
    if !trimmed.is_empty() {
        let mut u = url::Url::parse("https://geocoding-api.open-meteo.com/v1/search").unwrap();
        u.query_pairs_mut()
            .append_pair("name", trimmed)
            .append_pair("count", "1")
            .append_pair("language", "vi")
            .append_pair("format", "json");
        if let Ok(resp) = client.get(u).send().await {
            if let Ok(v) = resp.json::<Value>().await {
                if let Some(first) = v.get("results").and_then(|r| r.as_array()).and_then(|a| a.first()) {
                    let lat = first.get("latitude").and_then(|x| x.as_f64()).unwrap_or(21.0285);
                    let lon = first.get("longitude").and_then(|x| x.as_f64()).unwrap_or(105.8542);
                    let name = first.get("name").and_then(|x| x.as_str()).unwrap_or(trimmed).to_string();
                    let country = first.get("country").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    return (lat, lon, name, country);
                }
            }
        }
    }

    if let Ok(resp) = client.get("https://ipwho.is/").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if v.get("success").and_then(|x| x.as_bool()).unwrap_or(false) {
                let lat = v.get("latitude").and_then(|x| x.as_f64()).unwrap_or(21.0285);
                let lon = v.get("longitude").and_then(|x| x.as_f64()).unwrap_or(105.8542);
                let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("Hà Nội").to_string();
                let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("VN").to_string();
                return (lat, lon, city, country);
            }
        }
    }

    (21.0285, 105.8542, "Hà Nội".to_string(), "Việt Nam".to_string())
}

pub async fn fetch_weather(city: &str, unit: &str) -> WeatherSnapshot {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Vela-Desktop/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return WeatherSnapshot {
                status: "error".to_string(),
                city: city.to_string(),
                unit: unit.to_string(),
                error: Some(e.to_string()),
                updated_at: Local::now().format("%H:%M").to_string(),
                ..Default::default()
            };
        }
    };

    let (lat, lon, name, country) = resolve_coords(&client, city).await;
    let temp_unit = if unit == "f" { "fahrenheit" } else { "celsius" };
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,is_day,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=auto&forecast_days=7&temperature_unit={temp_unit}"
    );

    let snap = match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(text) => parse_open_meteo_response(&text, &name, &country, unit).unwrap_or_else(|e| {
                WeatherSnapshot {
                    status: "error".to_string(),
                    city: name.clone(),
                    country: country.clone(),
                    unit: unit.to_string(),
                    error: Some(e),
                    updated_at: Local::now().format("%H:%M").to_string(),
                    ..Default::default()
                }
            }),
            Err(e) => WeatherSnapshot {
                status: "error".to_string(),
                city: name,
                country,
                unit: unit.to_string(),
                error: Some(e.to_string()),
                updated_at: Local::now().format("%H:%M").to_string(),
                ..Default::default()
            },
        },
        Ok(resp) => WeatherSnapshot {
            status: "error".to_string(),
            city: name,
            country,
            unit: unit.to_string(),
            error: Some(format!("HTTP {}", resp.status())),
            updated_at: Local::now().format("%H:%M").to_string(),
            ..Default::default()
        },
        Err(e) => WeatherSnapshot {
            status: "error".to_string(),
            city: name,
            country,
            unit: unit.to_string(),
            error: Some(e.to_string()),
            updated_at: Local::now().format("%H:%M").to_string(),
            ..Default::default()
        },
    };

    if let Ok(mut g) = cache().lock() {
        *g = snap.clone();
    }
    snap
}

pub fn spawn_weather_worker(
    cfg: Arc<Mutex<AppConfig>>,
    proxy: EventLoopProxy<AppEvent>,
    rt: tokio::runtime::Handle,
) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1600));
        let mut first = true;
        loop {
            let (enabled, city, unit) = cfg
                .lock()
                .map(|c| (c.show_weather_on_dock, c.weather_city.clone(), c.weather_unit.clone()))
                .unwrap_or((true, String::new(), "c".to_string()));

            if enabled || !first {
                let snap = rt.block_on(fetch_weather(&city, &unit));
                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::Weather { data: snap }));
            }
            first = false;

            match rx.recv_timeout(Duration::from_secs(20 * 60)) {
                Ok(()) => while rx.try_recv().is_ok() {},
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}
