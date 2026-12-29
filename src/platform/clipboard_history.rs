use crate::config::{app_data_dir, atomic_write_json, local_data_dir, AppConfig};
use crate::ipc::{BackendEvent, ClipboardItem};
use crate::platform::calendar::new_id;
use crate::platform::pill_alerts::{extract_otp_code, make_otp_alert, make_screenshot_alert, record_alert};
use crate::windows_ui::AppEvent;
use base64::Engine;
use chrono::Local;
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use windows::core::w;
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};

const MAX_UNPINNED_ITEMS: usize = 60;
const MAX_CLIP_IMAGES: usize = 15;

fn history_path() -> PathBuf {
    app_data_dir().join("clipboard_history.json")
}

fn clips_dir() -> PathBuf {
    let dir = local_data_dir().join("clips");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn last_internal_hash() -> &'static Mutex<Option<(u64, Instant)>> {
    static H: OnceLock<Mutex<Option<(u64, Instant)>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(None))
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub fn mark_internal_write(text: &str) {
    if let Ok(mut g) = last_internal_hash().lock() {
        *g = Some((hash_bytes(text.as_bytes()), Instant::now()));
    }
}

fn is_internal_echo(bytes: &[u8]) -> bool {
    let h = hash_bytes(bytes);
    if let Ok(g) = last_internal_hash().lock() {
        if let Some((prev, at)) = *g {
            if prev == h && at.elapsed() < Duration::from_millis(1600) {
                return true;
            }
        }
    }
    false
}

/// Checks Windows/password-manager privacy format flags before reading clipboard contents.
fn is_sensitive_clipboard() -> bool {
    unsafe {
        let exclude_fmt = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if exclude_fmt != 0 && IsClipboardFormatAvailable(exclude_fmt).is_ok() {
            return true;
        }
    }
    false
}

pub fn load_history() -> Vec<ClipboardItem> {
    fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_history(items: &[ClipboardItem]) {
    let _ = atomic_write_json(&history_path(), &items.to_vec());
}

fn is_hex_color(s: &str) -> bool {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        return (hex.len() == 3 || hex.len() == 6 || hex.len() == 8)
            && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let lower = t.to_ascii_lowercase();
    lower.starts_with("rgb(") && lower.ends_with(')') && lower.len() <= 32
}

/// Classifies copied text into kind ("color"|"link"|"otp"|"code"|"text"), subtitle, and optional OTP.
pub fn classify_clipboard_text(text: &str) -> (String, String, Option<String>) {
    let trimmed = text.trim();
    if is_hex_color(trimmed) {
        return ("color".to_string(), "Mã màu".to_string(), None);
    }
    if !trimmed.contains('\n')
        && !trimmed.contains(' ')
        && (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
    {
        let host = url::Url::parse(trimmed)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| "Liên kết".to_string());
        return ("link".to_string(), host, None);
    }
    if let Some(otp) = extract_otp_code(trimmed) {
        return ("otp".to_string(), "Mã OTP".to_string(), Some(otp));
    }
    let lines = trimmed.lines().count();
    let looks_like_code = (lines >= 2
        && (trimmed.contains('{')
            || trimmed.contains(';')
            || trimmed.contains("=>")
            || trimmed.contains("->")))
        || trimmed.starts_with("fn ")
        || trimmed.starts_with("const ")
        || trimmed.starts_with("def ")
        || trimmed.starts_with("SELECT ");
    if looks_like_code {
        return ("code".to_string(), format!("{lines} dòng"), None);
    }
    let chars = trimmed.chars().count();
    ("text".to_string(), format!("{chars} ký tự"), None)
}

fn trim_preview(text: &str, max_chars: usize) -> String {
    let single: String = text.lines().take(3).collect::<Vec<_>>().join(" ");
    let clean = single.trim();
    let count = clean.chars().count();
    if count <= max_chars {
        clean.to_string()
    } else {
        let mut s: String = clean.chars().take(max_chars).collect();
        s.push('…');
        s
    }
}

/// Inserts or bumps a text clipboard item, deduplicating by content and capping unpinned count.
pub fn add_text_entry(
    items: &mut Vec<ClipboardItem>,
    text: &str,
    max_unpinned: usize,
) -> Option<(ClipboardItem, Option<String>)> {
    let trimmed = text.trim();
    if trimmed.is_empty() || text.len() > 65536 {
        return None;
    }
    let (kind, subtitle, otp) = classify_clipboard_text(trimmed);
    let now = Local::now().format("%H:%M %d/%m").to_string();

    let was_pinned = if let Some(pos) = items.iter().position(|it| it.kind != "image" && it.content == text) {
        let old = items.remove(pos);
        old.pinned
    } else {
        false
    };

    let item = ClipboardItem {
        id: new_id("cb"),
        kind,
        content: text.to_string(),
        preview: trim_preview(text, 140),
        subtitle,
        thumb_data_uri: None,
        file_path: None,
        pinned: was_pinned,
        created_at: now,
    };
    items.insert(0, item.clone());
    enforce_unpinned_cap(items, max_unpinned);
    Some((item, otp))
}

pub fn enforce_unpinned_cap(items: &mut Vec<ClipboardItem>, max_unpinned: usize) {
    let mut unpinned_seen = 0usize;
    items.retain(|it| {
        if it.pinned {
            true
        } else {
            unpinned_seen += 1;
            unpinned_seen <= max_unpinned
        }
    });
}

fn encode_rgba_png_bytes(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    drop(writer);
    Some(out)
}

fn downscale_rgba(src: &[u8], sw: usize, sh: usize, max_w: usize, max_h: usize) -> (Vec<u8>, u32, u32) {
    let scale = (max_w as f64 / sw.max(1) as f64)
        .min(max_h as f64 / sh.max(1) as f64)
        .min(1.0);
    let tw = ((sw as f64 * scale).round() as usize).max(1);
    let th = ((sh as f64 * scale).round() as usize).max(1);
    let mut dst = vec![0u8; tw * th * 4];
    for y in 0..th {
        let sy = (y * sh / th).min(sh.saturating_sub(1));
        for x in 0..tw {
            let sx = (x * sw / tw).min(sw.saturating_sub(1));
            let si = (sy * sw + sx) * 4;
            let di = (y * tw + x) * 4;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (dst, tw as u32, th as u32)
}

fn prune_clip_images() {
    let dir = clips_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("png")).unwrap_or(false))
        .collect();
    if files.len() <= MAX_CLIP_IMAGES {
        return;
    }
    files.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    let remove_count = files.len().saturating_sub(MAX_CLIP_IMAGES);
    for p in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(p);
    }
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    mark_internal_write(text);
    if let Ok(mut cb) = arboard::Clipboard::new() {
        return cb.set_text(text.to_string()).is_ok();
    }
    false
}

pub fn copy_item_by_id(id: &str) -> bool {
    let items = load_history();
    let Some(item) = items.into_iter().find(|it| it.id == id) else {
        return false;
    };
    if item.kind == "image" {
        if let Some(ref fp) = item.file_path {
            if let Ok(file) = fs::File::open(fp) {
                let decoder = png::Decoder::new(std::io::BufReader::new(file));
                if let Ok(mut reader) = decoder.read_info() {
                    if let Some(sz) = reader.output_buffer_size() {
                        let mut buf = vec![0u8; sz];
                        if let Ok(info) = reader.next_frame(&mut buf) {
                            let bytes = &buf[..info.buffer_size()];
                            mark_internal_write(fp);
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                return cb
                                    .set_image(arboard::ImageData {
                                        width: info.width as usize,
                                        height: info.height as usize,
                                        bytes: Cow::Borrowed(bytes),
                                    })
                                    .is_ok();
                            }
                        }
                    }
                }
            }
        }
        return false;
    }
    copy_text_to_clipboard(&item.content)
}

pub fn toggle_pin(id: &str) -> Vec<ClipboardItem> {
    let mut items = load_history();
    if let Some(item) = items.iter_mut().find(|it| it.id == id) {
        item.pinned = !item.pinned;
    }
    save_history(&items);
    items
}

pub fn delete_item(id: &str) -> Vec<ClipboardItem> {
    let mut items = load_history();
    if let Some(pos) = items.iter().position(|it| it.id == id) {
        let removed = items.remove(pos);
        if let Some(fp) = removed.file_path {
            if Path::new(&fp).starts_with(clips_dir()) {
                let _ = fs::remove_file(fp);
            }
        }
    }
    save_history(&items);
    items
}

pub fn clear_unpinned() -> Vec<ClipboardItem> {
    let mut items = load_history();
    let cdir = clips_dir();
    items.retain(|it| {
        if it.pinned {
            true
        } else {
            if let Some(ref fp) = it.file_path {
                if Path::new(fp).starts_with(&cdir) {
                    let _ = fs::remove_file(fp);
                }
            }
            false
        }
    });
    save_history(&items);
    items
}

pub fn spawn_clipboard_watcher(shared_cfg: Arc<Mutex<AppConfig>>, proxy: EventLoopProxy<AppEvent>) {
    std::thread::spawn(move || {
        let mut last_seq = unsafe { GetClipboardSequenceNumber() };
        let mut last_img_hash: u64 = 0;

        loop {
            std::thread::sleep(Duration::from_millis(350));
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq == last_seq {
                continue;
            }
            last_seq = seq;

            let (enabled, detect_otp, detect_shot) = shared_cfg
                .lock()
                .map(|c| {
                    (
                        c.remember_clipboard,
                        c.detect_otp_on_pill,
                        c.detect_screenshots_on_pill,
                    )
                })
                .unwrap_or((true, true, true));

            if !enabled || is_sensitive_clipboard() {
                continue;
            }

            let Ok(mut cb) = arboard::Clipboard::new() else {
                continue;
            };

            if let Ok(text) = cb.get_text() {
                if !text.trim().is_empty() {
                    if is_internal_echo(text.as_bytes()) {
                        continue;
                    }
                    let mut items = load_history();
                    if let Some((added, opt_otp)) = add_text_entry(&mut items, &text, MAX_UNPINNED_ITEMS) {
                        save_history(&items);
                        let _ = proxy.send_event(AppEvent::Backend(BackendEvent::ClipboardHistory {
                            items,
                            enabled,
                        }));
                        if detect_otp {
                            if let Some(code) = opt_otp {
                                let alert = make_otp_alert("Clipboard", code, added.preview);
                                record_alert(&alert);
                                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                            }
                        }
                    }
                    continue;
                }
            }

            if let Ok(img) = cb.get_image() {
                if img.width == 0 || img.height == 0 || img.bytes.len() > 48 * 1024 * 1024 {
                    continue;
                }
                let img_hash = hash_bytes(&img.bytes[..img.bytes.len().min(65536)]);
                if img_hash == last_img_hash {
                    continue;
                }
                last_img_hash = img_hash;

                let (thumb_rgba, tw, th) = downscale_rgba(&img.bytes, img.width, img.height, 180, 108);
                let thumb_uri = encode_rgba_png_bytes(&thumb_rgba, tw, th).map(|b| {
                    format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(b)
                    )
                });

                let file_path = encode_rgba_png_bytes(&img.bytes, img.width as u32, img.height as u32)
                    .and_then(|png_bytes| {
                        let p = clips_dir().join(format!("{}.png", new_id("clip")));
                        fs::write(&p, png_bytes).ok()?;
                        prune_clip_images();
                        Some(p.to_string_lossy().into_owned())
                    });

                let mut items = load_history();
                let item = ClipboardItem {
                    id: new_id("cb"),
                    kind: "image".to_string(),
                    content: format!("Ảnh {}×{}", img.width, img.height),
                    preview: format!("Ảnh chụp {}×{} px", img.width, img.height),
                    subtitle: format!("{}×{} PNG", img.width, img.height),
                    thumb_data_uri: thumb_uri.clone(),
                    file_path: file_path.clone(),
                    pinned: false,
                    created_at: Local::now().format("%H:%M %d/%m").to_string(),
                };
                items.insert(0, item);
                enforce_unpinned_cap(&mut items, MAX_UNPINNED_ITEMS);
                save_history(&items);
                let _ = proxy.send_event(AppEvent::Backend(BackendEvent::ClipboardHistory {
                    items,
                    enabled,
                }));

                if detect_shot && img.width >= 100 && img.height >= 80 {
                    let alert = make_screenshot_alert(
                        file_path,
                        thumb_uri,
                        format!("Từ Clipboard · {}×{} px", img.width, img.height),
                    );
                    record_alert(&alert);
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                }
            }
        }
    });
}
