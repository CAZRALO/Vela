use crate::config::AppConfig;
use crate::ipc::{serialize_js_dispatch, BackendEvent, CalendarEvent};
use crate::platform::calendar::{
    build_google_calendar_template_url, export_event_ics, parse_ics, solar_to_lunar_vn,
};
use crate::platform::apps::expand_env_vars;
use crate::platform::audio::adjust_volume_clamped;
use crate::platform::brightness::panel_level_from_ioctl;
use crate::platform::keyboard::locale_info_from_lang_id;
use crate::platform::network::validate_wifi_password;
use crate::platform::start_apps::{category_letter_for, should_include_shortcut};
use crate::platform::telemetry::{format_bytes, format_speed, push_hist};
use crate::platform::tray_apps::normalize_tray_exe_key;
use crate::windows_ui::{compute_dock_hit_rect, compute_flyout_rect, notch_dimensions, panel_dimensions, PhysRect};
use std::collections::VecDeque;

#[test]
fn test_vietnamese_lunar_known_dates() {
    // Tet 2026 (2026-02-17) is Lunar 1/1/2026 (Bính Ngọ)
    let tet2026 = solar_to_lunar_vn(17, 2, 2026);
    assert_eq!(tet2026.day, 1);
    assert_eq!(tet2026.month, 1);
    assert_eq!(tet2026.year, 2026);
    assert!(tet2026.text.contains("Bính Ngọ"), "got: {}", tet2026.text);

    // 2026-12-27 -> Lunar 19/11/2026 (Bính Ngọ)
    let d = solar_to_lunar_vn(27, 12, 2026);
    assert_eq!(d.month, 11);
    assert_eq!(d.year, 2026);
    assert!((18..=20).contains(&d.day), "unexpected day {}", d.day);
}

#[test]
fn test_ics_export_parse_roundtrip() {
    let ev = CalendarEvent {
        id: "ev_test_1".to_string(),
        title: "Họp thiết kế, Sprint 12".to_string(),
        date: "2026-12-28".to_string(),
        time: "14:30".to_string(),
        end_time: "15:30".to_string(),
        meeting_url: "https://meet.google.com/abc-defg-hij".to_string(),
        description: "Review UI\nCheck DPI".to_string(),
        source: "local".to_string(),
        google_id: None,
    };

    let ics = export_event_ics(&ev);
    assert!(ics.contains("BEGIN:VEVENT"));
    assert!(ics.contains("SUMMARY:Họp thiết kế\\, Sprint 12"));

    let parsed = parse_ics(&ics, "ics");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].title, ev.title);
    assert_eq!(parsed[0].date, ev.date);
    assert_eq!(parsed[0].time, ev.time);
    assert_eq!(parsed[0].end_time, ev.end_time);
    assert_eq!(parsed[0].meeting_url, ev.meeting_url);
    assert_eq!(parsed[0].description, ev.description);
}

#[test]
fn test_google_calendar_template_url() {
    let ev = CalendarEvent {
        id: "g1".to_string(),
        title: "Design Sync".to_string(),
        date: "2026-12-27".to_string(),
        time: "16:00".to_string(),
        end_time: "17:00".to_string(),
        meeting_url: "https://meet.google.com/xyz".to_string(),
        description: "Notes".to_string(),
        source: "local".to_string(),
        google_id: None,
    };
    let u = build_google_calendar_template_url(&ev);
    assert!(u.starts_with("https://calendar.google.com/calendar/render?"));
    assert!(u.contains("action=TEMPLATE"));
    assert!(u.contains("Design+Sync"));
    assert!(u.contains("20261227T160000%2F20261227T170000"));
}

#[test]
fn test_telemetry_formatting_and_history() {
    assert_eq!(format_speed(500), "500 B/s");
    assert_eq!(format_speed(2048), "2 KB/s");
    assert_eq!(format_speed(5 * 1024 * 1024), "5.0 MB/s");
    assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");

    let mut q = VecDeque::new();
    for i in 0..70u64 {
        push_hist(&mut q, i);
    }
    assert_eq!(q.len(), 60);
    assert_eq!(q.front().copied(), Some(10));
    assert_eq!(q.back().copied(), Some(69));
}

#[test]
fn test_flyout_position_clamping_dpi() {
    // 2560x1600 @ 150% DPI -> logical 1707x1067
    let r = compute_flyout_rect(0.0, 0.0, 1707.0, 1067.0, 820.0, "quick_settings", Some("right"));
    assert!(r.x >= 12.0 && r.x + r.w <= 1707.0 - 12.0);
    assert!(r.y >= 12.0 && r.y + r.h <= 1067.0 - 12.0);

    // Small screen clamping
    let r_small = compute_flyout_rect(0.0, 0.0, 640.0, 480.0, 800.0, "calendar", Some("right"));
    assert!(r_small.x >= 12.0);
    assert!(r_small.y >= 12.0);

    // Left-anchored Start Menu
    let r_start = compute_flyout_rect(0.0, 0.0, 1707.0, 1067.0, 900.0, "start", Some("left"));
    assert_eq!(r_start.w, 620.0);
    assert_eq!(r_start.h, 620.0);
    assert!(r_start.x >= 12.0 && r_start.x + r_start.w <= 1707.0 - 12.0);
}

#[test]
fn test_start_apps_filter_and_category() {
    assert!(!should_include_shortcut("Uninstall Brave"));
    assert!(!should_include_shortcut("Python 3.12 Manual"));
    assert!(should_include_shortcut("Brave"));
    assert!(should_include_shortcut("Visual Studio Code"));
    assert_eq!(category_letter_for("blender"), "B");
    assert_eq!(category_letter_for("7-Zip File Manager"), "#");
    assert_eq!(category_letter_for("Antigravity"), "A");
}

#[test]
fn test_notch_three_state_dimensions() {
    let (hw, hh) = notch_dimensions("hidden");
    let (pw, ph) = notch_dimensions("peek");
    let (ew, eh) = notch_dimensions("expanded");
    assert!(hw < pw && pw < ew, "widths should grow: {hw} < {pw} < {ew}");
    assert!(hh < ph && ph < eh, "heights should grow: {hh} < {ph} < {eh}");
    assert_eq!((hw, hh), (160.0, 10.0));
    assert_eq!((pw, ph), (408.0, 34.0));
    assert_eq!((ew, eh), (486.0, 204.0));
}

#[test]
fn test_keyboard_and_tray_helpers() {
    assert_eq!(locale_info_from_lang_id(0x0409).0, "ENG");
    assert_eq!(locale_info_from_lang_id(0x042A).0, "VIE");
    assert_eq!(locale_info_from_lang_id(0x0411).0, "JPN");
    assert_eq!(
        normalize_tray_exe_key(r"\Device\HarddiskVolume3\Apps\EVKey64.exe"),
        "evkey64.exe"
    );
    assert_eq!(normalize_tray_exe_key(r"{GUID}\PowerToys.exe"), "powertoys.exe");
    assert_eq!(normalize_tray_exe_key(r"C:\Apps\ollama app.exe"), "ollama app.exe");
    assert_eq!(panel_dimensions("tray_apps"), (376.0, 420.0));
    assert_eq!(panel_dimensions("keyboard"), (324.0, 320.0));
}

#[test]
fn test_ics_utc_timezone_and_wifi_password_validation() {
    let utc_ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u1\r\nSUMMARY:UTC Meeting\r\nDTSTART:20261227T020000Z\r\nDTEND:20261227T030000Z\r\nEND:VEVENT\r\nEND:VCALENDAR";
    let parsed = parse_ics(utc_ics, "ics");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].title, "UTC Meeting");
    assert!(!parsed[0].time.is_empty());

    // Verify conversion matches chrono UTC -> Local for the same instant.
    use chrono::{Local, TimeZone, Utc};
    let expected = Utc
        .with_ymd_and_hms(2026, 12, 27, 2, 0, 0)
        .unwrap()
        .with_timezone(&Local)
        .format("%H:%M")
        .to_string();
    assert_eq!(parsed[0].time, expected);

    assert!(validate_wifi_password(Some("1234"), true).is_err());
    assert!(validate_wifi_password(Some("12345678"), true).is_ok());
    assert!(validate_wifi_password(None, true).is_ok());
    assert!(validate_wifi_password(Some(""), false).is_ok());
}

#[test]
fn test_eco_fullscreen_defaults_and_volume_clamp() {
    let cfg = AppConfig::default();
    assert!(cfg.hide_in_fullscreen);
    assert!(cfg.eco_mode_on_battery);
    assert_eq!(adjust_volume_clamped(98, 5), 100);
    assert_eq!(adjust_volume_clamped(2, -5), 0);
    assert_eq!(adjust_volume_clamped(50, 4), 54);
    assert_eq!(adjust_volume_clamped(50, -4), 46);
}

#[test]
fn test_config_sanitize_and_ipc_escape() {
    let mut cfg = AppConfig::default();
    cfg.language = "jp".to_string();
    cfg.theme = "unknown".to_string();
    cfg.dock_icon_size = 999;
    cfg.dock_magnification = 5.0;
    cfg.sanitize();
    assert_eq!(cfg.language, "vi");
    assert_eq!(cfg.theme, "adaptive");
    assert_eq!(cfg.dock_icon_size, 64);
    assert!((cfg.dock_magnification - 2.0).abs() < f64::EPSILON);

    let js = serialize_js_dispatch(&BackendEvent::Toast {
        message: "a\u{2028}b\u{2029}c".to_string(),
        kind: "info".to_string(),
    });
    assert!(!js.contains('\u{2028}'));
    assert!(!js.contains('\u{2029}'));
    assert!(js.contains("\\u2028"));
}

#[test]
fn expand_env_vars_resolves_windows_vars() {
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let expanded = expand_env_vars(r"%SystemRoot%\System32\imageres.dll");
    assert_eq!(expanded, format!(r"{sysroot}\System32\imageres.dll"));

    let unknown = expand_env_vars(r"%NONEXISTENT_VAR_XYZ%\foo.ico");
    assert_eq!(unknown, r"%NONEXISTENT_VAR_XYZ%\foo.ico");
}

#[test]
fn test_lcd_panel_level_policy_and_settings_centered() {
    assert_eq!(panel_level_from_ioctl([1, 30, 70], Some(true)), 30);
    assert_eq!(panel_level_from_ioctl([2, 30, 70], Some(true)), 70);
    assert_eq!(panel_level_from_ioctl([3, 30, 70], Some(true)), 30);
    assert_eq!(panel_level_from_ioctl([3, 30, 70], Some(false)), 70);
    assert_eq!(panel_level_from_ioctl([1, 150, 20], Some(false)), 100);

    let r = compute_flyout_rect(0.0, 0.0, 1707.0, 1067.0, 900.0, "settings", Some("right"));
    assert_eq!((r.w, r.h), (860.0, 600.0));
    assert!((r.x - (1707.0 - 860.0) / 2.0).abs() < 0.01);
    assert!((r.y - (1067.0 - 600.0) / 2.0).abs() < 0.01);
}

#[test]
fn test_new_smooth_config_defaults_and_sanitize() {
    let mut cfg: AppConfig = serde_json::from_str(
        r#"{"language":"vi","theme":"adaptive","greeting_name":"Test","dock_icon_size":40,"dock_magnification":1.4,"notch_enabled":true,"notch_hover_expand":false,"dock_enabled":true,"hide_native_taskbar":false,"show_lunar_date":true,"start_with_windows":false,"hardware":{"show_net":true,"show_cpu":true,"show_ram":true,"show_gpu":true,"show_temps":true,"show_in_notch":true,"show_in_dock":true},"google_calendar":{},"pinned_apps":[]}"#,
    )
    .expect("old config.json should deserialize cleanly");
    assert!(cfg.show_media_pill);
    assert!(cfg.show_wallpaper_island);
    assert!(cfg.clock_24h);
    assert_eq!(cfg.dock_position, "bottom");
    assert_eq!(cfg.focus_minutes, 25);

    cfg.glass_style = "invalid".to_string();
    cfg.glass_tint = 9.0;
    cfg.accent_color = "not-a-color".to_string();
    cfg.motion_style = "wobbly".to_string();
    cfg.motion_speed = "turbo".to_string();
    cfg.dock_position = "left".to_string();
    cfg.focus_minutes = 99;
    cfg.sanitize();
    assert_eq!(cfg.glass_style, "live");
    assert!((cfg.glass_tint - 0.95).abs() < f64::EPSILON);
    assert_eq!(cfg.accent_color, "");
    assert_eq!(cfg.motion_style, "springy");
    assert_eq!(cfg.motion_speed, "normal");
    assert_eq!(cfg.dock_position, "bottom");
    assert_eq!(cfg.focus_minutes, 25);
}

#[test]
fn test_wallpaper_discovery_does_not_panic() {
    let _ = crate::platform::wallpaper::current_wallpaper_path();
    let list = crate::platform::wallpaper::discover_wallpaper_paths(6);
    assert!(list.len() <= 6);
    for p in list {
        assert!(std::path::Path::new(&p).is_file());
    }
}

#[test]
fn test_dock_order_bar_height_and_translucent_tb_sanitize() {
    let mut cfg = AppConfig::default();
    cfg.bar_height = 120;
    cfg.glass_style = "clear".to_string();
    cfg.native_taskbar_style = "acrylic".to_string();
    cfg.dock_order = vec![
        "clock".to_string(),
        "invalid".to_string(),
        "clock".to_string(),
        "media".to_string(),
    ];
    cfg.sanitize();
    assert_eq!(cfg.bar_height, 68);
    assert_eq!(cfg.glass_style, "clear");
    assert_eq!(cfg.native_taskbar_style, "acrylic");
    assert_eq!(cfg.dock_order[0], "clock");
    assert_eq!(cfg.dock_order[1], "media");
    assert_eq!(cfg.dock_order.len(), 7);
    assert!(!cfg.dock_order.contains(&"invalid".to_string()));

    cfg.bar_height = 10;
    cfg.native_taskbar_style = "bogus".to_string();
    cfg.sanitize();
    assert_eq!(cfg.bar_height, 36);
    assert_eq!(cfg.native_taskbar_style, "default");
}

#[test]
fn test_audio_level_event_serialization() {
    let js = serialize_js_dispatch(&BackendEvent::AudioLevel {
        master_volume: 42,
        master_muted: false,
    });
    assert!(js.contains("\"AudioLevel\""));
    assert!(js.contains("\"master_volume\":42"));
    assert!(js.contains("\"master_muted\":false"));
}

#[test]
fn test_dock_hit_rect_excludes_headroom_and_side_margins() {
    // Bottom dock at 150% DPI: 1170x128 logical -> 1754x192 physical
    let win = PhysRect {
        left: 404,
        top: 1408,
        right: 2158,
        bottom: 1600,
    };
    let hit = compute_dock_hit_rect(win, 40, Some(1106.0), "bottom", 1.5);
    assert_eq!(hit.bottom, 1600);
    assert_eq!(hit.top, 1531); // 1600 - round(46 * 1.5)
    assert!(!hit.contains(1280, 1520)); // above taskbar WorkArea
    assert!(!hit.contains(1280, 1450)); // transparent headroom
    assert!(!hit.contains(410, 1560)); // left transparent margin
    assert!(!hit.contains(2150, 1560)); // right transparent margin
    assert!(hit.contains(1280, 1560)); // inside visible pill

    // Top dock at 150% DPI
    let top_win = PhysRect {
        left: 404,
        top: 0,
        right: 2158,
        bottom: 192,
    };
    let top_hit = compute_dock_hit_rect(top_win, 40, Some(1106.0), "top", 1.5);
    assert_eq!(top_hit.top, 0);
    assert_eq!(top_hit.bottom, 69); // round(46 * 1.5)
    assert!(top_hit.contains(1280, 30));
    assert!(!top_hit.contains(1280, 90));

    // content_width = None falls back to full width; bar_height clamps to [36, 68]
    let fallback = compute_dock_hit_rect(win, 10, None, "bottom", 1.0);
    assert_eq!((fallback.left, fallback.right), (win.left, win.right));
    assert_eq!(fallback.bottom - fallback.top, 42); // 36 + 6

    let clamped_hi = compute_dock_hit_rect(win, 120, None, "bottom", 1.0);
    assert_eq!(clamped_hi.bottom - clamped_hi.top, 74); // 68 + 6
}

#[test]
fn test_otp_extraction_vn_and_en() {
    use crate::platform::pill_alerts::extract_otp_code;
    assert_eq!(
        extract_otp_code("Mã xác thực OTP của bạn là 482910"),
        Some("482910".to_string())
    );
    assert_eq!(
        extract_otp_code("Mã giao dịch: 123-456. Không chia sẻ cho ai."),
        Some("123456".to_string())
    );
    assert_eq!(
        extract_otp_code("Your verification code is 739104"),
        Some("739104".to_string())
    );
    assert_eq!(
        extract_otp_code("Login code: 84 21 90"),
        Some("842190".to_string())
    );
    assert_eq!(extract_otp_code("482910"), Some("482910".to_string()));
    assert_eq!(extract_otp_code("482-910"), Some("482910".to_string()));

    // Negative cases: phone, date, year, currency
    assert_eq!(extract_otp_code("Gọi ngay 0912345678 để được hỗ trợ"), None);
    assert_eq!(extract_otp_code("Hóa đơn ngày 29/12/2026"), None);
    assert_eq!(extract_otp_code("Your order confirmation 2026 is ready"), None);
    assert_eq!(extract_otp_code("Thanh toán code 150.000đ thành công"), None);
    assert_eq!(extract_otp_code("Mã OTP không hợp lệ, thử lại sau"), None);
}

#[test]
fn test_clipboard_classification_and_dedup() {
    use crate::platform::clipboard_history::{add_text_entry, classify_clipboard_text};

    assert_eq!(classify_clipboard_text("#a78bfa").0, "color");
    assert_eq!(classify_clipboard_text("rgb(10, 20, 30)").0, "color");
    assert_eq!(
        classify_clipboard_text("https://github.com/fursonek/smooth").0,
        "link"
    );
    assert_eq!(classify_clipboard_text("Your OTP code is 991122").0, "otp");
    assert_eq!(
        classify_clipboard_text("fn main() {\n  println!(\"hi\");\n}").0,
        "code"
    );
    assert_eq!(classify_clipboard_text("Xin chào Vela").0, "text");

    let mut items = Vec::new();
    add_text_entry(&mut items, "first", 2).unwrap();
    add_text_entry(&mut items, "second", 2).unwrap();
    items[1].pinned = true; // pin "first"
    add_text_entry(&mut items, "third", 2).unwrap();
    add_text_entry(&mut items, "fourth", 2).unwrap();
    // Pinned "first" survives even when unpinned cap is 2.
    assert!(items.iter().any(|x| x.content == "first" && x.pinned));
    let unpinned_count = items.iter().filter(|x| !x.pinned).count();
    assert_eq!(unpinned_count, 2);

    // Duplicate bumps to front without creating duplicate entry.
    add_text_entry(&mut items, "third", 2).unwrap();
    assert_eq!(items[0].content, "third");
    assert_eq!(items.iter().filter(|x| x.content == "third").count(), 1);
}

#[test]
fn test_theme_pack_catalog_and_sanitize() {
    use crate::platform::themes::{builtin_theme_packs, sanitize_theme_pack};

    let builtins = builtin_theme_packs();
    assert!(builtins.len() >= 12);
    for mut p in builtins {
        assert!(sanitize_theme_pack(&mut p).is_ok(), "builtin failed: {}", p.id);
    }

    let mut bad = crate::ipc::ThemePack {
        id: "My Bad/Theme!".to_string(),
        name: "Test".to_string(),
        author: "A".to_string(),
        description: "D".to_string(),
        category: "weird".to_string(),
        version: "1".to_string(),
        builtin: false,
        installed: false,
        preview_colors: vec![],
        base_theme: "bogus".to_string(),
        glass_style: "nope".to_string(),
        glass_tint: 9.0,
        accent_color: "red".to_string(),
        vars: [
            ("--valid-var".to_string(), "#fff; background: red".to_string()),
            ("not-a-var".to_string(), "123".to_string()),
        ]
        .into_iter()
        .collect(),
        custom_css: ".a{color:red}</STYLE><script>alert(1)</script>.b{color:blue}".to_string(),
    };
    sanitize_theme_pack(&mut bad).unwrap();
    assert_eq!(bad.id, "mybadtheme");
    assert_eq!(bad.category, "custom");
    assert_eq!(bad.base_theme, "smooth-dark");
    assert_eq!(bad.glass_style, "live");
    assert!((bad.glass_tint - 0.95).abs() < f64::EPSILON);
    assert_eq!(bad.accent_color, "");
    assert!(bad.vars.contains_key("--valid-var"));
    assert!(!bad.vars.contains_key("not-a-var"));
    assert!(!bad.vars["--valid-var"].contains(';'));
    assert!(!bad.custom_css.to_lowercase().contains("</style"));

    let json = serde_json::to_string(&bad).unwrap();
    let decoded: crate::ipc::ThemePack = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.id, bad.id);
}

#[test]
fn test_multi_monitor_and_preview_geometry() {
    use crate::windows_ui::{compute_preview_rect, monitor_index_for_point, LogicalRect};

    // Secondary monitor placed to the LEFT of primary (negative coordinates!)
    let left_mon = LogicalRect {
        x: -1920.0,
        y: 0.0,
        w: 1920.0,
        h: 1080.0,
    };
    let r = compute_preview_rect(left_mon, -1410.0, 900.0, "bottom", 40, 0.5, 2);
    assert!(r.x >= left_mon.x + 12.0);
    assert!(r.x + r.w <= left_mon.x + left_mon.w - 12.0);
    assert!(r.y >= left_mon.y + 12.0 && r.y + r.h <= left_mon.y + left_mon.h - 40.0);

    // Top dock preview sits below bar
    let rt = compute_preview_rect(left_mon, -1410.0, 900.0, "top", 44, 0.1, 5);
    assert!(rt.y >= left_mon.y + 44.0 + 16.0 - 0.01);
    assert!(rt.h > 300.0); // 2 rows for >4 cards
    assert!(rt.x >= left_mon.x + 12.0);

    // Point-to-monitor hit test with negative coordinates
    let mons = [
        PhysRect { left: 0, top: 0, right: 2560, bottom: 1600 },
        PhysRect { left: -1920, top: 0, right: 0, bottom: 1080 },
    ];
    assert_eq!(monitor_index_for_point(&mons, 500, 500), Some(0));
    assert_eq!(monitor_index_for_point(&mons, -300, 400), Some(1));
    assert_eq!(monitor_index_for_point(&mons, 3000, 500), None);
}

#[test]
fn test_thumbnail_aspect_scaling() {
    use crate::platform::window_preview::compute_thumbnail_size;
    let (w, h) = compute_thumbnail_size(1920, 1080, 240, 140);
    assert!(w <= 240 && h <= 140);
    assert_eq!((w, h), (240, 135));

    let (tw, th) = compute_thumbnail_size(600, 1200, 240, 140);
    assert_eq!((tw, th), (70, 140));

    let (mw, mh) = compute_thumbnail_size(10, 10, 240, 140);
    assert_eq!((mw, mh), (16, 16));
}

#[test]
fn test_new_v03_config_defaults_and_sanitize() {
    let mut cfg: AppConfig = serde_json::from_str(
        r#"{"language":"vi","theme":"adaptive","greeting_name":"Test","dock_icon_size":40,"dock_magnification":1.4,"notch_enabled":true,"notch_hover_expand":false,"dock_enabled":true,"hide_native_taskbar":false,"show_lunar_date":true,"start_with_windows":false,"hardware":{"show_net":true,"show_cpu":true,"show_ram":true,"show_gpu":true,"show_temps":true,"show_in_notch":true,"show_in_dock":true},"google_calendar":{},"pinned_apps":[]}"#,
    )
    .expect("old config.json should deserialize cleanly");
    assert_eq!(cfg.multi_monitor_mode, "all");
    assert!(cfg.show_window_previews);
    assert!(cfg.show_pill_notifications);
    assert!(cfg.detect_otp_on_pill);
    assert!(cfg.detect_screenshots_on_pill);
    assert_eq!(cfg.active_theme_id, "");
    assert_eq!(cfg.custom_css, "");

    cfg.multi_monitor_mode = "invalid".to_string();
    cfg.active_theme_id = "Bad ID!@#".to_string();
    cfg.custom_css = ".x{}</style><script>bad()</script>".to_string();
    cfg.sanitize();
    assert_eq!(cfg.multi_monitor_mode, "all");
    assert_eq!(cfg.active_theme_id, "badid");
    assert!(!cfg.custom_css.to_lowercase().contains("</style"));
}

#[test]
fn test_preview_corridor_hit_detection() {
    use crate::windows_ui::cursor_in_preview_corridor;

    // Bottom dock: preview sits above dock with a 16px gap
    let preview = PhysRect { left: 800, top: 1200, right: 1100, bottom: 1410 };
    let dock_hit = PhysRect { left: 400, top: 1426, right: 1600, bottom: 1480 };

    assert!(cursor_in_preview_corridor(900, 1300, preview, dock_hit)); // inside preview
    assert!(cursor_in_preview_corridor(900, 1450, preview, dock_hit)); // directly under preview on dock
    assert!(cursor_in_preview_corridor(900, 1418, preview, dock_hit)); // bridge gap between preview & dock
    assert!(cursor_in_preview_corridor(785, 1450, preview, dock_hit)); // within -24px side margin
    assert!(cursor_in_preview_corridor(1115, 1450, preview, dock_hit)); // within +24px side margin
    assert!(!cursor_in_preview_corridor(500, 1450, preview, dock_hit)); // far left on dock closes preview
    assert!(!cursor_in_preview_corridor(1400, 1450, preview, dock_hit)); // far right on dock closes preview
    assert!(!cursor_in_preview_corridor(750, 1300, preview, dock_hit)); // left of preview
    assert!(!cursor_in_preview_corridor(1150, 1300, preview, dock_hit)); // right of preview
    assert!(!cursor_in_preview_corridor(900, 1150, preview, dock_hit)); // above preview
    assert!(!cursor_in_preview_corridor(750, 1418, preview, dock_hit)); // left of bridge gap
}

#[test]
fn test_peripheral_protocol_parsers() {
    use crate::platform::peripheral_protocols::*;

    // Logitech HID++ 2.0
    assert_eq!(hidpp_parse_feature_index(&[0x10, 0x01, 0x00, 0x0A, 0x08, 0x00, 0x00]), Some(0x08));
    assert_eq!(hidpp_parse_feature_index(&[0x10, 0x01, 0x8F, 0x00, 0x02, 0x00, 0x00]), None);
    let ub = hidpp_parse_unified_battery(&[0x10, 0x01, 0x08, 0x1A, 78, 0x04, 0x01]).unwrap();
    assert_eq!(ub.percent, 78);
    assert_eq!(ub.charging, ChargingKind::Charging);
    let bs = hidpp_parse_battery_status(&[0x10, 0x01, 0x06, 0x0A, 45, 20, 0x00]).unwrap();
    assert_eq!(bs.percent, 45);
    assert_eq!(bs.charging, ChargingKind::Discharging);
    let bv = hidpp_parse_battery_voltage(&[0x10, 0x01, 0x07, 0x0A, 0x0F, 0xD2, 0x00]).unwrap(); // 4050mV
    assert_eq!(bv.voltage_mv, Some(4050));
    assert_eq!(bv.percent, 85);

    // Razer 90B
    let req = razer_build_feature_report(0x1F, RAZER_CMD_CLASS_POWER, RAZER_CMD_GET_BATTERY);
    assert_eq!(req[88], razer_checksum(&req));
    let mut r_resp = [0u8; RAZER_REPORT_LEN];
    r_resp[0] = 0x02;
    r_resp[6] = RAZER_CMD_CLASS_POWER;
    r_resp[7] = RAZER_CMD_GET_BATTERY;
    r_resp[9] = 128; // ~50%
    assert_eq!(razer_parse_battery(&r_resp), Some(50));
    let mut r_chg = [0u8; RAZER_REPORT_LEN];
    r_chg[0] = 0x02;
    r_chg[6] = RAZER_CMD_CLASS_POWER;
    r_chg[7] = RAZER_CMD_GET_CHARGING;
    r_chg[9] = 1;
    assert_eq!(razer_parse_charging(&r_chg), ChargingKind::Charging);

    // SteelSeries, Corsair, HyperX, ASUS ROG, QMK, CompX/Nordic
    let ss = steelseries_parse_response(&[0xB0, 0x00, 3, 3]).unwrap();
    assert_eq!((ss.percent, ss.charging), (75, ChargingKind::Charging));
    let cor = corsair_parse_response(&[0x00, 0x08, 0x02, 0x0F, 0x6C, 0x02, 0x00]).unwrap(); // 620 permille = 62%
    assert_eq!(cor.percent, 62);
    let hx = hyperx_parse_response(&[0x06, 0xFF, 0xBB, 0x02, 0, 0, 1, 88]).unwrap();
    assert_eq!((hx.percent, hx.charging), (88, ChargingKind::Charging));
    let asus = asus_rog_parse_response(&[0x00, 0x12, 0x07, 0x00, 0x00, 64]).unwrap();
    assert_eq!(asus.percent, 64);
    let qmk = qmk_parse_battery_response(&[0x00, 0xA4, 91, 0x00, 0x10, 0x01]).unwrap(); // 4096mV charging
    assert_eq!((qmk.percent, qmk.charging, qmk.voltage_mv), (91, ChargingKind::Charging, Some(4096)));
    let cx = compx_nordic_parse_response(&[0x08, 0x04, 0, 0, 0, 0, 72, 0]).unwrap();
    assert_eq!((cx.percent, cx.charging), (72, ChargingKind::Discharging));

    // Xenta / Beken passive (AULA SC650)
    let xb = xenta_beken_parse_passive_frame(&[0x03, 0x8E, 0x40, 0x01, 76]).unwrap();
    assert_eq!((xb.percent, xb.charging), (76, ChargingKind::Discharging));
    let xb_chg = xenta_beken_parse_passive_frame(&[0x03, 0x8E, 0x40, 0x03, 82]).unwrap();
    assert_eq!((xb_chg.percent, xb_chg.charging), (82, ChargingKind::Charging));
    assert!(xenta_beken_parse_passive_frame(&[0x03, 0x8E, 0x40, 0x01, 0]).is_none());

    // Gamepads
    let mut ds = [0u8; 55];
    ds[0] = 0x31;
    ds[54] = 0x16; // charging, level 6 -> 65%
    let ds_r = parse_dualsense_report(&ds).unwrap();
    assert_eq!((ds_r.percent, ds_r.charging), (65, ChargingKind::Charging));
    let mut ds4 = [0u8; 33];
    ds4[0] = 0x01;
    ds4[30] = 0x04; // discharging, level 4 -> 45%
    assert_eq!(parse_dualshock4_report(&ds4).unwrap().percent, 45);
    let sw = parse_switch_pro_report(&[0x30, 0x00, 0x70, 0x00]).unwrap(); // level 3 + charging
    assert_eq!((sw.percent, sw.charging), (75, ChargingKind::Charging));
}

#[test]
fn test_peripheral_classifier_and_name_formatter() {
    use crate::platform::peripheral_protocols::*;

    assert_eq!(classify_device("AULA SC650", None, None, None, None, None, None), DeviceKind::Mouse);
    assert_eq!(classify_device("AULA NOVA75", None, None, None, None, None, None), DeviceKind::Keyboard);
    assert_eq!(classify_device("UGREEN HiTune Max5c", None, None, None, None, None, None), DeviceKind::Earbuds);
    assert_eq!(classify_device("soundcore Liberty 5", None, None, None, None, None, None), DeviceKind::Earbuds);
    assert_eq!(classify_device("Lenovo Xiaoxin Pad Pro 12.7", None, None, None, None, None, None), DeviceKind::Phone);
    assert!(is_generic_usb_name("2.4G Wireless Mouse"));
    assert!(!is_generic_usb_name("AULA SC650"));
    assert!(are_equivalent_model_names("AULA-SC650", "AULA SC650"));
    assert_eq!(format_compact_dock_name("AULA SC650", DeviceKind::Mouse, 10), "SC650");
    assert_eq!(format_compact_dock_name("soundcore Liberty 5", DeviceKind::Earbuds, 10), "Liberty 5");
}

#[test]
fn test_peripheral_aggregator_dual_mode_and_dedup() {
    use crate::platform::peripheral_protocols::*;

    let candidates = vec![
        // Connected generic 2.4GHz mouse dongle
        RawPeripheralCandidate {
            id: "hid:1D57:FA60:1".to_string(),
            container_id: Some("cid-mouse".to_string()),
            bt_address: None,
            vendor_id: Some(0x1D57),
            product_id: Some(0xFA60),
            serial: None,
            native_name: "2.4G Mouse".to_string(),
            kind: DeviceKind::Mouse,
            transport: TransportKind::Dongle24GHz,
            battery_pct: Some(76),
            charging: ChargingKind::Discharging,
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: false,
            is_audio: false,
            provider: "2.4GHz Passive HID".to_string(),
            priority: 50,
        },
        // Offline paired BT sibling of same mouse -> should lend its name & collapse as dual_mode
        RawPeripheralCandidate {
            id: "bt:AABBCCDDEEFF".to_string(),
            container_id: Some("cid-bt-mouse".to_string()),
            bt_address: Some(0xAA_BB_CC_DD_EE_FF),
            vendor_id: None,
            product_id: None,
            serial: None,
            native_name: "AULA-SC650".to_string(),
            kind: DeviceKind::Mouse,
            transport: TransportKind::BluetoothClassic,
            battery_pct: None,
            charging: ChargingKind::Unknown,
            voltage_mv: None,
            connected: false,
            paired: true,
            dual_mode: false,
            can_toggle: true,
            is_audio: false,
            provider: "Bluetooth PnP".to_string(),
            priority: 20,
        },
        // Connected BT headset split across WinRT PnP (no battery) and BLE GATT (90%)
        RawPeripheralCandidate {
            id: "aep:dev1".to_string(),
            container_id: Some("cid-buds".to_string()),
            bt_address: Some(0x11_22_33_44_55_66),
            vendor_id: None,
            product_id: None,
            serial: None,
            native_name: "UGREEN HiTune Max5c".to_string(),
            kind: DeviceKind::Earbuds,
            transport: TransportKind::BluetoothClassic,
            battery_pct: None,
            charging: ChargingKind::Unknown,
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: true,
            is_audio: true,
            provider: "Bluetooth PnP".to_string(),
            priority: 22,
        },
        RawPeripheralCandidate {
            id: "bt:112233445566".to_string(),
            container_id: None,
            bt_address: Some(0x11_22_33_44_55_66),
            vendor_id: None,
            product_id: None,
            serial: None,
            native_name: "UGREEN HiTune Max5c".to_string(),
            kind: DeviceKind::Earbuds,
            transport: TransportKind::BluetoothLE,
            battery_pct: Some(15),
            charging: ChargingKind::Discharging,
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: true,
            is_audio: true,
            provider: "BLE GATT".to_string(),
            priority: 35,
        },
    ];

    let out = aggregate_peripherals(candidates);
    assert_eq!(out.len(), 2, "dual-mode sibling and duplicate MAC should collapse");
    // Sorted connected + lowest battery first -> earbuds (15%) before mouse (76%)
    assert_eq!(out[0].name, "UGREEN HiTune Max5c");
    assert_eq!(out[0].battery_pct, Some(15));
    assert!(out[0].can_toggle);
    assert_eq!(out[1].name, "AULA SC650");
    assert_eq!(out[1].battery_pct, Some(76));
    assert!(out[1].dual_mode);
}

#[test]
fn test_peripheral_config_defaults_and_panel_dimensions() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"language":"vi","theme":"adaptive","greeting_name":"Test","dock_icon_size":40,"dock_magnification":1.4,"notch_enabled":true,"notch_hover_expand":false,"dock_enabled":true,"hide_native_taskbar":false,"show_lunar_date":true,"start_with_windows":false,"hardware":{"show_net":true,"show_cpu":true,"show_ram":true,"show_gpu":true,"show_temps":true,"show_in_notch":true,"show_in_dock":true},"google_calendar":{},"pinned_apps":[]}"#,
    )
    .expect("old config.json should deserialize cleanly with peripheral defaults");
    assert!(cfg.show_peripherals_on_dock);
    assert!(cfg.enable_24ghz_hid_scan);
    assert!(cfg.enable_ble_gatt_probe);
    assert!(cfg.peripheral_low_battery_alert);
    assert_eq!(panel_dimensions("peripherals"), (396.0, 520.0));
}

#[test]
fn test_ai_quota_parsers_all_five_providers() {
    use crate::platform::ai_limits::*;

    // Claude status-line JSON
    let claude_ws = parse_claude_status_json(
        r#"{"rate_limits":{"five_hour":{"used_percentage":34.5,"resets_at":1800000000},"seven_day":{"used_percentage":61,"resets_at":"2027-01-06T00:00:00Z"}}}"#,
    )
    .unwrap();
    assert_eq!(claude_ws.len(), 2);
    assert_eq!(claude_ws[0].label, "5h");
    assert!((claude_ws[0].used_pct - 34.5).abs() < 0.1);
    assert!((claude_ws[0].remaining_pct - 65.5).abs() < 0.1);

    // Claude cachedUsageUtilization
    let cache = r#"{"oauthAccount":{"accountUuid":"acc-1"},"cachedUsageUtilization":{"accountUuid":"acc-1","fetchedAtMs":1800000000000,"utilization":{"five_hour":{"utilization":22,"resets_at":"2027-01-01T08:00:00Z"}}}}"#;
    let cw = parse_claude_cache_json(cache, 1_800_000_060).unwrap();
    assert_eq!(cw[0].used_pct, 22.0);
    assert!(parse_claude_cache_json(&cache.replacen("acc-1", "other", 1), 1_800_000_060).is_none());

    // Codex session JSONL
    let codex_jsonl = "{\"msg\":\"hello\"}\n{\"payload\":{\"rate_limits\":{\"primary\":{\"used_percent\":40,\"window_minutes\":300,\"resets_in_seconds\":3600},\"secondary\":{\"used_percent\":12,\"window_minutes\":10080,\"resets_in_seconds\":86400}}}}\n";
    let cx = parse_codex_jsonl(codex_jsonl, 1000).unwrap();
    assert_eq!(cx.len(), 2);
    assert_eq!(cx[0].label, "5h");
    assert_eq!(cx[0].used_pct, 40.0);
    assert_eq!(cx[1].label, "7d");

    // Antigravity CLI usage JSON
    let agy_json = r#"{"command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"5h","remaining_fraction":0.75,"reset_time":"2027-01-01T10:00:00Z"}]},{"name":"Claude and GPT models","buckets":[{"window":"weekly","remaining_count":80,"total_count":100}]}]}}}"#;
    let agy = parse_antigravity_usage_json(agy_json).unwrap();
    assert_eq!(agy.len(), 2);
    assert_eq!(agy[0].label, "Gemini · 5h");
    assert_eq!(agy[0].used_pct, 25.0);
    assert_eq!(agy[1].label, "Claude & GPT · 7d");
    assert_eq!(agy[1].used_pct, 20.0);

    // Muse AI JSON & text output
    let muse_json = parse_muse_usage_output(r#"{"daily_tokens_used":75000,"daily_tokens_limit":250000}"#).unwrap();
    assert_eq!(muse_json[0].used_pct, 30.0);
    let muse_txt = parse_muse_usage_output("Daily remaining: 62%\nWeekly used: 45%").unwrap();
    assert_eq!(muse_txt[0].used_pct, 38.0);
    assert_eq!(muse_txt[1].used_pct, 45.0);

    // Custom JSON format
    let custom = parse_custom_quota_json(
        r#"{"accounts":[{"name":"My Muse","windows":[{"label":"Daily","used":40,"of":100}]}]}"#,
        "test.json",
    );
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].brand, "muse");
    assert_eq!(custom[0].windows[0].used_pct, 40.0);
}

#[test]
fn test_win_key_machine_bare_tap_vs_combos() {
    use crate::platform::system_actions::WinKeyMachine;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LWIN;

    // Bare Win tap -> sends mask key + opens Vela Start
    let mut m = WinKeyMachine::default();
    let v1 = m.step(VK_LWIN.0, true, true, false, false, false, false);
    assert!(!v1.swallow && !v1.send_mask && v1.trigger_panel.is_none());
    let v2 = m.step(VK_LWIN.0, false, true, false, false, false, false);
    assert!(v2.send_mask && v2.trigger_panel == Some("start"));

    // Win+D combo -> never masks, never opens Vela Start
    let mut m2 = WinKeyMachine::default();
    m2.step(VK_LWIN.0, true, true, false, false, false, false);
    let vd = m2.step(b'D' as u16, true, true, false, false, false, false);
    assert!(!vd.swallow && vd.trigger_panel.is_none());
    m2.step(b'D' as u16, false, true, false, false, false, false);
    let vu = m2.step(VK_LWIN.0, false, true, false, false, false, false);
    assert!(!vu.send_mask && vu.trigger_panel.is_none());

    // Win+V when enabled -> swallows V, masks Win release, opens Clipboard
    let mut m3 = WinKeyMachine::default();
    m3.step(VK_LWIN.0, true, true, true, false, false, false);
    let vv = m3.step(b'V' as u16, true, true, true, false, false, false);
    assert!(vv.swallow && vv.trigger_panel == Some("clipboard"));
    let vv_up = m3.step(b'V' as u16, false, true, true, false, false, false);
    assert!(vv_up.swallow);
    let win_up = m3.step(VK_LWIN.0, false, true, true, false, false, false);
    assert!(win_up.send_mask && win_up.trigger_panel.is_none());
}

#[test]
fn test_8_languages_and_expanded_dock_layout_sanitize() {
    for code in ["vi", "zh", "ko", "ja", "en", "es", "fr", "ru"] {
        let mut cfg = AppConfig::default();
        cfg.language = code.to_string();
        cfg.sanitize();
        assert_eq!(cfg.language, code);
    }
    let mut bad = AppConfig::default();
    bad.language = "xx".to_string();
    bad.dock_shape = "blob".to_string();
    bad.dock_alignment = "middle".to_string();
    bad.dock_island_gap = 99;
    bad.dock_icon_gap = 0;
    bad.dock_corner_radius = 50;
    bad.ai_dock_style = "weird".to_string();
    bad.ai_panel_layout = "grid".to_string();
    bad.ai_count_mode = "pct".to_string();
    bad.sanitize();
    assert_eq!(bad.language, "vi");
    assert_eq!(bad.dock_shape, "islands");
    assert_eq!(bad.dock_alignment, "center");
    assert_eq!(bad.dock_island_gap, 20);
    assert_eq!(bad.dock_icon_gap, 2);
    assert_eq!(bad.dock_corner_radius, 24);
    assert_eq!(bad.ai_dock_style, "logo_pct");
    assert_eq!(bad.ai_panel_layout, "bars");
    assert_eq!(bad.ai_count_mode, "left");
    assert_eq!(panel_dimensions("ai_limits"), (416.0, 540.0));
}

#[test]
fn test_weather_and_github_parsers() {
    let w_json = r#"{
        "current":{"temperature_2m":27.4,"apparent_temperature":30.1,"relative_humidity_2m":78,"wind_speed_10m":12.5,"weather_code":2,"is_day":1},
        "hourly":{"time":["2026-12-29T10:00","2026-12-29T11:00"],"temperature_2m":[27.0,28.5],"weather_code":[2,1],"is_day":[1,1],"precipitation_probability":[10,5]},
        "daily":{"time":["2026-12-29","2026-12-30"],"temperature_2m_min":[22.0,21.5],"temperature_2m_max":[29.0,28.0],"weather_code":[2,61],"precipitation_probability_max":[20,75]}
    }"#;
    let w = crate::platform::weather::parse_open_meteo_response(w_json, "Hà Nội", "VN", "c").unwrap();
    assert_eq!(w.status, "ok");
    assert_eq!(w.city, "Hà Nội");
    assert_eq!(w.humidity, 78);
    assert_eq!(w.daily.len(), 2);
    assert_eq!(w.daily[1].precip_prob, 75);

    let now_rfc = chrono::Utc::now().to_rfc3339();
    let gh_json = format!(
        r#"[{{"id":"1","type":"PushEvent","repo":{{"name":"CAZRALO/Vela"}},"created_at":"{now_rfc}","payload":{{"commits":[{{"message":"feat: weather"}},{{"message":"fix: taskbar"}}]}}}},{{"id":"2","type":"WatchEvent","repo":{{"name":"rust-lang/rust"}},"created_at":"{now_rfc}","payload":{{}}}}]"#
    );
    let (evs, pushes) = crate::platform::github_activity::parse_github_events(&gh_json).unwrap();
    assert_eq!(evs.len(), 2);
    assert_eq!(pushes, 2);
    assert!(evs[0].summary.contains("feat: weather"));
}

#[test]
fn test_screen_time_recording_and_summary() {
    use crate::platform::screen_time::*;
    let mut store = ScreenTimeStore::default();
    record_sample(&mut store, "2026-12-29", r"C:\Program Files\Code\Code.exe", 60);
    record_sample(&mut store, "2026-12-29", r"C:\Program Files\Code\Code.exe", 30);
    record_sample(&mut store, "2026-12-29", r"C:\Apps\Vela.exe", 120); // excluded
    let snap = build_snapshot(&store, true, "2026-12-29", "Code", false);
    assert_eq!(snap.total_secs_today, 90);
    assert_eq!(snap.apps_today.len(), 1);
    assert_eq!(snap.apps_today[0].name, "Code");
    assert_eq!(snap.last_7_days.len(), 7);
    assert_eq!(snap.last_7_days[6].total_secs, 90);
}

#[test]
fn test_peripheral_overrides_tray_pins_and_updater_semver() {
    use crate::config::{sanitize_tray_exe_list, PeripheralOverride};
    use crate::ipc::PeripheralDeviceInfo;
    use crate::platform::peripherals::apply_peripheral_overrides;
    use crate::platform::updater::is_newer_version;
    use std::collections::HashMap;

    let mut devs = vec![PeripheralDeviceInfo {
        id: "bt:AABBCCDDEEFF".to_string(),
        name: "Unknown BT Audio".to_string(),
        compact_name: "Audio".to_string(),
        kind: "generic".to_string(),
        transport: "bt".to_string(),
        battery_pct: Some(80),
        charging_state: "discharging".to_string(),
        voltage_mv: None,
        connected: true,
        paired: true,
        dual_mode: false,
        can_toggle: true,
        is_audio: true,
        bt_address: Some("AA:BB:CC:DD:EE:FF".to_string()),
        provider: "Bluetooth PnP".to_string(),
    }];
    let mut ov = HashMap::new();
    ov.insert(
        "bt:AABBCCDDEEFF".to_string(),
        PeripheralOverride {
            name: "Tai nghe Sony".to_string(),
            icon: "headset".to_string(),
        },
    );
    apply_peripheral_overrides(&mut devs, &ov);
    assert_eq!(devs[0].name, "Tai nghe Sony");
    assert_eq!(devs[0].kind, "headset");

    let pins = sanitize_tray_exe_list(&[
        r"C:\Tools\EVKey64.exe".to_string(),
        "evkey64.exe".to_string(),
        "Discord.exe".to_string(),
    ]);
    assert_eq!(pins, vec!["evkey64.exe", "discord.exe"]);

    assert!(is_newer_version("0.1.0", "v0.2.0"));
    assert!(is_newer_version("0.1.9", "0.1.10"));
    assert!(!is_newer_version("0.2.0", "0.2.0"));
    assert!(!is_newer_version("0.3.0", "v0.2.9"));
    assert_eq!(panel_dimensions("weather"), (396.0, 520.0));
    assert_eq!(panel_dimensions("github"), (410.0, 540.0));
    assert_eq!(panel_dimensions("screen_time"), (416.0, 540.0));
}

#[test]
fn test_updater_package_validation() {
    use crate::platform::updater::validate_package_bytes;

    let mut exe = vec![0u8; 8192];
    exe[0] = b'M';
    exe[1] = b'Z';
    assert!(validate_package_bytes("vela.exe", &exe).is_ok());
    assert!(validate_package_bytes("Vela-1.0.0-x64.msi", &exe).is_err());

    let mut msi = vec![0u8; 8192];
    msi[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    assert!(validate_package_bytes("Vela-1.0.0-x64.msi", &msi).is_ok());
    assert!(validate_package_bytes("vela.exe", &msi).is_err());

    assert!(validate_package_bytes("vela.exe", b"<html>404</html>").is_err());
    assert!(validate_package_bytes("vela.zip", &exe).is_err());
}
