use crate::config::{app_data_dir, atomic_write_json, sanitize_custom_css, sanitize_theme_id};
use crate::ipc::ThemePack;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

pub fn themes_dir() -> PathBuf {
    let dir = app_data_dir().join("themes");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn make_vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

pub fn builtin_theme_packs() -> Vec<ThemePack> {
    vec![
        ThemePack {
            id: "adaptive-glass".into(),
            name: "Adaptive Glass".into(),
            author: "Vela".into(),
            description: "Kính mờ tự động thích ứng theo màu hình nền Windows".into(),
            category: "dark".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#1c1830".into(), "#2d2650".into(), "#a78bfa".into(), "#f8fafc".into()],
            base_theme: "adaptive".into(),
            glass_style: "live".into(),
            glass_tint: 0.82,
            accent_color: "".into(),
            vars: HashMap::new(),
            custom_css: String::new(),
        },
        ThemePack {
            id: "smooth-violet".into(),
            name: "Smooth Violet".into(),
            author: "Vela".into(),
            description: "Phong cách kính tím mượt mà lấy cảm hứng từ Smooth".into(),
            category: "dark".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#18182a".into(), "#2e2856".into(), "#a78bfa".into(), "#f8fafc".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "live".into(),
            glass_tint: 0.80,
            accent_color: "#a78bfa".into(),
            vars: make_vars(&[("--radius-panel", "24px"), ("--radius-tile", "16px")]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "intip-oled".into(),
            name: "inTip OLED Pure".into(),
            author: "Vela".into(),
            description: "Đen tuyệt đối OLED tương phản cao, tiết kiệm pin tối đa".into(),
            category: "oled".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#0a0a0c".into(), "#1b1b22".into(), "#c4b5fd".into(), "#ffffff".into()],
            base_theme: "intip-black".into(),
            glass_style: "solid".into(),
            glass_tint: 0.94,
            accent_color: "#c4b5fd".into(),
            vars: make_vars(&[("--tint-r", "8"), ("--tint-g", "8"), ("--tint-b", "10")]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "frosted-daylight".into(),
            name: "Frosted Daylight".into(),
            author: "Vela".into(),
            description: "Kính sáng ban ngày trong trẻo với chữ xanh đen dễ đọc".into(),
            category: "light".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#f5f6fb".into(), "#e2e8f0".into(), "#4f46e5".into(), "#0f172a".into()],
            base_theme: "frosted-light".into(),
            glass_style: "live".into(),
            glass_tint: 0.84,
            accent_color: "#4f46e5".into(),
            vars: HashMap::new(),
            custom_css: String::new(),
        },
        ThemePack {
            id: "catppuccin-mocha".into(),
            name: "Catppuccin Mocha".into(),
            author: "Community".into(),
            description: "Bảng màu pastel ấm áp được giới dev yêu thích".into(),
            category: "dark".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#1e1e2e".into(), "#313244".into(), "#cba6f7".into(), "#cdd6f4".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "tinted".into(),
            glass_tint: 0.88,
            accent_color: "#cba6f7".into(),
            vars: make_vars(&[
                ("--tint-r", "30"),
                ("--tint-g", "30"),
                ("--tint-b", "46"),
                ("--text", "#cdd6f4"),
                ("--border", "rgba(203, 166, 247, 0.22)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "tokyo-night".into(),
            name: "Tokyo Night Storm".into(),
            author: "Community".into(),
            description: "Tông xanh đêm Tokyo dịu mắt với điểm nhấn neon xanh".into(),
            category: "dark".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#1a1b26".into(), "#24283b".into(), "#7aa2f7".into(), "#c0caf5".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "live".into(),
            glass_tint: 0.86,
            accent_color: "#7aa2f7".into(),
            vars: make_vars(&[
                ("--tint-r", "26"),
                ("--tint-g", "27"),
                ("--tint-b", "38"),
                ("--text", "#c0caf5"),
                ("--border", "rgba(122, 162, 247, 0.24)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "nordic-frost".into(),
            name: "Nordic Frost".into(),
            author: "Community".into(),
            description: "Sắc xanh băng Bắc Âu tối giản, thanh lịch cho làm việc".into(),
            category: "dark".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#2e3440".into(), "#3b4252".into(), "#88c0d0".into(), "#eceff4".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "tinted".into(),
            glass_tint: 0.86,
            accent_color: "#88c0d0".into(),
            vars: make_vars(&[
                ("--tint-r", "46"),
                ("--tint-g", "52"),
                ("--tint-b", "64"),
                ("--text", "#eceff4"),
                ("--border", "rgba(136, 192, 208, 0.22)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "rose-pine-dawn".into(),
            name: "Rosé Pine Dawn".into(),
            author: "Community".into(),
            description: "Giao diện sáng kem hồng tinh tế, nhẹ nhàng cho ban ngày".into(),
            category: "light".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#faf4ed".into(), "#f2e9e1".into(), "#b4637a".into(), "#575279".into()],
            base_theme: "frosted-light".into(),
            glass_style: "tinted".into(),
            glass_tint: 0.90,
            accent_color: "#b4637a".into(),
            vars: make_vars(&[
                ("--tint-r", "250"),
                ("--tint-g", "244"),
                ("--tint-b", "237"),
                ("--text", "#575279"),
                ("--border", "rgba(180, 99, 122, 0.22)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "cyber-neon".into(),
            name: "Cyber Neon 2077".into(),
            author: "Vela Lab".into(),
            description: "Viền phát sáng cyan neon mang phong cách cyberpunk".into(),
            category: "vibrant".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#0b0d1c".into(), "#151936".into(), "#22d3ee".into(), "#f0f9ff".into()],
            base_theme: "intip-black".into(),
            glass_style: "tinted".into(),
            glass_tint: 0.88,
            accent_color: "#22d3ee".into(),
            vars: make_vars(&[
                ("--tint-r", "11"),
                ("--tint-g", "13"),
                ("--tint-b", "28"),
                ("--border", "rgba(34, 211, 238, 0.36)"),
            ]),
            custom_css: ".island, .flyout-shell, .preview-shell { box-shadow: 0 0 18px rgba(34, 211, 238, 0.18), inset 0 1px 0 rgba(34, 211, 238, 0.35); }".into(),
        },
        ThemePack {
            id: "emerald-forest".into(),
            name: "Emerald Forest".into(),
            author: "Vela Lab".into(),
            description: "Xanh ngọc lục bảo thư giãn, cân bằng độ tương phản cao".into(),
            category: "vibrant".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#0e201a".into(), "#17332a".into(), "#34d399".into(), "#ecfdf5".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "live".into(),
            glass_tint: 0.84,
            accent_color: "#34d399".into(),
            vars: make_vars(&[
                ("--tint-r", "14"),
                ("--tint-g", "32"),
                ("--tint-b", "26"),
                ("--text", "#ecfdf5"),
                ("--border", "rgba(52, 211, 153, 0.24)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "dracula-glass".into(),
            name: "Dracula Glass".into(),
            author: "Community".into(),
            description: "Tông tím than huyền thoại kết hợp nhấn hồng rực rỡ".into(),
            category: "vibrant".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#282a36".into(), "#44475a".into(), "#ff79c6".into(), "#f8f8f2".into()],
            base_theme: "smooth-dark".into(),
            glass_style: "tinted".into(),
            glass_tint: 0.86,
            accent_color: "#ff79c6".into(),
            vars: make_vars(&[
                ("--tint-r", "40"),
                ("--tint-g", "42"),
                ("--tint-b", "54"),
                ("--text", "#f8f8f2"),
                ("--border", "rgba(255, 121, 198, 0.22)"),
            ]),
            custom_css: String::new(),
        },
        ThemePack {
            id: "minimal-mono".into(),
            name: "Minimal Mono".into(),
            author: "Vela".into(),
            description: "Đen trắng tối giản với bo góc sắc gọn 12px hiện đại".into(),
            category: "minimal".into(),
            version: "1.0.0".into(),
            builtin: true,
            installed: true,
            preview_colors: vec!["#121214".into(), "#27272a".into(), "#e4e4e7".into(), "#fafafa".into()],
            base_theme: "intip-black".into(),
            glass_style: "solid".into(),
            glass_tint: 0.92,
            accent_color: "#e4e4e7".into(),
            vars: make_vars(&[
                ("--tint-r", "18"),
                ("--tint-g", "18"),
                ("--tint-b", "20"),
                ("--radius-panel", "14px"),
                ("--radius-tile", "10px"),
            ]),
            custom_css: ".island { border-radius: 12px !important; }".into(),
        },
    ]
}

fn is_valid_css_var_name(k: &str) -> bool {
    k.starts_with("--")
        && k.len() >= 3
        && k.len() <= 42
        && k[2..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn sanitize_css_var_value(v: &str) -> String {
    v.chars()
        .filter(|c| !matches!(c, ';' | '{' | '}' | '<' | '>' | '\n' | '\r'))
        .take(120)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn sanitize_theme_pack(pack: &mut ThemePack) -> Result<(), String> {
    pack.id = sanitize_theme_id(&pack.id);
    if pack.id.is_empty() {
        return Err("ID giao diện không hợp lệ (chỉ dùng a-z, 0-9, -, _)".to_string());
    }
    pack.name = pack.name.trim().chars().take(60).collect();
    if pack.name.is_empty() {
        pack.name = pack.id.clone();
    }
    pack.author = pack.author.trim().chars().take(40).collect();
    if pack.author.is_empty() {
        pack.author = "Custom".to_string();
    }
    pack.description = pack.description.trim().chars().take(180).collect();
    if !matches!(
        pack.category.as_str(),
        "dark" | "light" | "oled" | "vibrant" | "minimal" | "custom"
    ) {
        pack.category = "custom".to_string();
    }
    if pack.version.trim().is_empty() {
        pack.version = "1.0.0".to_string();
    }
    if !matches!(
        pack.base_theme.as_str(),
        "adaptive" | "smooth-dark" | "intip-black" | "frosted-light"
    ) {
        pack.base_theme = "smooth-dark".to_string();
    }
    if !matches!(
        pack.glass_style.as_str(),
        "clear" | "live" | "mica" | "tinted" | "solid"
    ) {
        pack.glass_style = "live".to_string();
    }
    pack.glass_tint = pack.glass_tint.clamp(0.30, 1.0);
    if !pack.accent_color.is_empty() && pack.accent_color != "windows" {
        let valid_hex = pack.accent_color.len() == 7
            && pack.accent_color.starts_with('#')
            && pack.accent_color[1..].chars().all(|c| c.is_ascii_hexdigit());
        if !valid_hex {
            pack.accent_color.clear();
        }
    }
    let clean_vars: HashMap<String, String> = pack
        .vars
        .iter()
        .filter(|(k, _)| is_valid_css_var_name(k))
        .map(|(k, v)| (k.clone(), sanitize_css_var_value(v)))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    pack.vars = clean_vars;
    pack.custom_css = sanitize_custom_css(&pack.custom_css);
    if pack.preview_colors.is_empty() {
        let acc = if pack.accent_color.starts_with('#') {
            pack.accent_color.clone()
        } else {
            "#a78bfa".to_string()
        };
        pack.preview_colors = if pack.base_theme == "frosted-light" {
            vec!["#f5f6fb".into(), "#e2e8f0".into(), acc, "#0f172a".into()]
        } else {
            vec!["#18182a".into(), "#27273a".into(), acc, "#f8fafc".into()]
        };
    } else {
        pack.preview_colors.truncate(4);
    }
    pack.installed = true;
    Ok(())
}

pub fn list_theme_packs() -> Vec<ThemePack> {
    let mut packs = builtin_theme_packs();
    let dir = themes_dir();
    if let Ok(rd) = fs::read_dir(&dir) {
        let mut user_packs = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("json")).unwrap_or(false) {
                if let Ok(txt) = fs::read_to_string(&p) {
                    if let Ok(mut pack) = serde_json::from_str::<ThemePack>(&txt) {
                        pack.builtin = false;
                        if sanitize_theme_pack(&mut pack).is_ok() {
                            user_packs.push(pack);
                        }
                    }
                }
            }
        }
        user_packs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        for up in user_packs {
            if let Some(existing) = packs.iter_mut().find(|b| b.id == up.id && !b.builtin) {
                *existing = up;
            } else if !packs.iter().any(|b| b.id == up.id) {
                packs.push(up);
            }
        }
    }
    packs
}

pub fn find_theme_pack(id: &str) -> Option<ThemePack> {
    let clean = sanitize_theme_id(id);
    if clean.is_empty() {
        return None;
    }
    list_theme_packs().into_iter().find(|p| p.id == clean)
}

pub fn save_custom_theme(mut pack: ThemePack) -> Result<ThemePack, String> {
    pack.builtin = false;
    if pack.id.trim().is_empty() {
        pack.id = pack
            .name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>();
    }
    sanitize_theme_pack(&mut pack)?;
    if builtin_theme_packs().iter().any(|b| b.id == pack.id) {
        pack.id = format!("{}-custom", pack.id);
        sanitize_theme_pack(&mut pack)?;
    }
    let path = themes_dir().join(format!("{}.json", pack.id));
    atomic_write_json(&path, &pack).map_err(|e| format!("Lỗi lưu file giao diện: {e}"))?;
    Ok(pack)
}

pub fn delete_custom_theme(id: &str) -> Result<(), String> {
    let clean = sanitize_theme_id(id);
    if builtin_theme_packs().iter().any(|b| b.id == clean) {
        return Err("Không thể xóa giao diện mặc định của hệ thống".to_string());
    }
    let path = themes_dir().join(format!("{clean}.json"));
    if path.exists() {
        fs::remove_file(&path).map_err(|e| format!("Không thể xóa file: {e}"))?;
    }
    Ok(())
}

pub fn import_theme_json(raw: &str) -> Result<ThemePack, String> {
    if raw.len() > 256 * 1024 {
        return Err("File giao diện quá lớn (tối đa 256 KB)".to_string());
    }
    let pack: ThemePack =
        serde_json::from_str(raw.trim()).map_err(|e| format!("JSON không hợp lệ: {e}"))?;
    save_custom_theme(pack)
}

pub fn export_theme_json(id: &str) -> Option<String> {
    let pack = find_theme_pack(id)?;
    serde_json::to_string_pretty(&pack).ok()
}

pub async fn import_catalog_url(url: &str) -> Result<Vec<ThemePack>, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("URL catalog phải bắt đầu bằng https:// hoặc http://".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| format!("Không tải được catalog: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Máy chủ trả về mã lỗi {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Lỗi đọc dữ liệu: {e}"))?;
    if bytes.len() > 512 * 1024 {
        return Err("Catalog vượt quá giới hạn 512 KB".to_string());
    }
    let text = String::from_utf8(bytes.to_vec()).map_err(|_| "Dữ liệu không phải UTF-8".to_string())?;
    let list: Vec<ThemePack> = if let Ok(arr) = serde_json::from_str::<Vec<ThemePack>>(&text) {
        arr
    } else if let Ok(single) = serde_json::from_str::<ThemePack>(&text) {
        vec![single]
    } else {
        return Err("Catalog phải là JSON của 1 ThemePack hoặc mảng ThemePack[]".to_string());
    };
    let mut saved = Vec::new();
    for p in list.into_iter().take(24) {
        if let Ok(sp) = save_custom_theme(p) {
            saved.push(sp);
        }
    }
    if saved.is_empty() {
        return Err("Không tìm thấy giao diện hợp lệ nào trong catalog".to_string());
    }
    Ok(saved)
}
