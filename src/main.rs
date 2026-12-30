#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod ipc;
mod native_ui;
mod platform;
mod tray;
mod windows_ui;

use config::{AppConfig, CURRENT_PINS_VERSION};
use ipc::{BackendEvent, DockAppItem, FrontendCommand, StartAppItem};
use platform::{
    ai_limits, apps, audio, brightness, calendar, clipboard_history, github_activity, keyboard,
    media, network, peripherals, pill_alerts, screen_time, start_apps, system_actions,
    taskbar_guard, telemetry, themes, tray_apps, updater, wallpaper, weather, window_preview,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tray_icon::TrayIcon;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows_ui::{AppEvent, ShellWindows};

// Separate Smooth-style coalescing workers live in audio.rs and brightness.rs.

fn run_diagnostics() {
    let mut cfg = AppConfig::load();
    if cfg.pins_version < CURRENT_PINS_VERSION || cfg.pinned_apps.is_empty() {
        cfg.pinned_apps = apps::default_pinned_apps();
        cfg.pins_version = CURRENT_PINS_VERSION;
    }
    let mut tel = telemetry::TelemetryEngine::new();
    std::thread::sleep(Duration::from_millis(600));
    let telemetry = tel.sample();
    let audio_state = audio::get_audio_snapshot();
    let monitors = brightness::list_monitors();
    let wifi = network::get_wifi_state();
    let periph = peripherals::scan_peripherals(cfg.enable_24ghz_hid_scan, cfg.enable_ble_gatt_probe);
    let ai_snap = ai_limits::scan_ai_limits_fast(&cfg);
    let st_store = screen_time::load_store();
    let st_today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let st_snap = screen_time::build_snapshot(&st_store, cfg.screen_time_enabled, &st_today, "", false);
    let bt = network::get_bluetooth_state();
    let system = system_actions::get_system_state();
    let running_apps = apps::enumerate_running_apps(&cfg.pinned_apps);
    let start_list = start_apps::scan_start_menu_apps(&cfg.pinned_apps);
    let kb_state = keyboard::get_keyboard_state();
    let bg_apps = tray_apps::enumerate_background_apps();
    let media_state = media::get_media_snapshot();
    let cal_snapshot = calendar::build_snapshot(&cfg.google_calendar);
    let theme_packs = themes::list_theme_packs();
    let clip_items = clipboard_history::load_history();
    let _notif_probe = pill_alerts::NotificationPoller::new();
    let notif_status = pill_alerts::get_notification_listener_status();
    let monitor_count = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
        GetSystemMetrics(SM_CMONITORS).max(1)
    };

    let report = serde_json::json!({
        "os": system.os_info,
        "monitor_count": monitor_count,
        "theme_pack_count": theme_packs.len(),
        "clipboard_count": clip_items.len(),
        "notification_listener_status": notif_status,
        "native_taskbar_visible": taskbar_guard::is_native_taskbar_visible(),
        "telemetry": {
            "net_adapter": telemetry.net_adapter,
            "net_down_bps": telemetry.net_down_bps,
            "net_up_bps": telemetry.net_up_bps,
            "cpu_pct": telemetry.cpu_pct,
            "cpu_temp_c": telemetry.cpu_temp_c,
            "cpu_freq_mhz": telemetry.cpu_freq_mhz,
            "ram_used_gb": telemetry.ram_used_gb,
            "ram_total_gb": telemetry.ram_total_gb,
            "ram_pct": telemetry.ram_pct,
            "gpu_name": telemetry.gpu_name,
            "gpu_pct": telemetry.gpu_pct,
            "gpu_temp_c": telemetry.gpu_temp_c,
            "gpu_freq_mhz": telemetry.gpu_freq_mhz,
            "gpu_vram_used_mb": telemetry.gpu_vram_used_mb,
            "gpu_vram_total_mb": telemetry.gpu_vram_total_mb,
            "disk_pct": telemetry.disk_pct,
        },
        "audio": {
            "master_volume": audio_state.master_volume,
            "master_muted": audio_state.master_muted,
            "default_device_name": audio_state.default_device_name,
            "device_count": audio_state.devices.len(),
            "devices": audio_state.devices,
            "session_count": audio_state.sessions.len(),
            "sessions": audio_state.sessions.iter().map(|s| serde_json::json!({
                "pid": s.pid, "name": s.name, "volume": s.volume, "muted": s.muted, "has_icon": s.icon_data_uri.is_some()
            })).collect::<Vec<_>>(),
        },
        "monitors": monitors,
        "wifi": {
            "available": wifi.available,
            "radio_on": wifi.radio_on,
            "interface_name": wifi.interface_name,
            "connected_ssid": wifi.connected_ssid,
            "network_count": wifi.networks.len(),
            "top_networks": wifi.networks.iter().take(5).collect::<Vec<_>>(),
            "error": wifi.error,
        },
        "bluetooth": {
            "available": bt.available,
            "radio_on": bt.radio_on,
            "device_count": bt.devices.len(),
            "devices": bt.devices,
        },
        "peripherals": {
            "total": periph.devices.len(),
            "connected_count": periph.connected_count,
            "last_scan_time": periph.last_scan_time,
            "devices": periph.devices,
        },
        "ai_limits": {
            "provider_count": ai_snap.providers.len(),
            "last_scan_time": ai_snap.last_scan_time,
            "providers": ai_snap.providers,
        },
        "screen_time": {
            "enabled": st_snap.enabled,
            "total_secs_today": st_snap.total_secs_today,
            "apps_count": st_snap.apps_today.len(),
        },
        "update_current_version": updater::CURRENT_VERSION,
        "system": {
            "battery": system.battery,
            "power_mode": system.power_mode,
            "dark_mode": system.dark_mode,
            "night_light": system.night_light,
            "quiet_mode": system.quiet_mode,
            "usb_drives": system.usb_drives,
            "accent": system.accent,
        },
        "dock_apps": {
            "total": running_apps.len(),
            "with_icons": running_apps.iter().filter(|a| a.icon_data_uri.is_some()).count(),
            "items": running_apps.iter().map(|a| serde_json::json!({
                "name": a.name, "pinned": a.pinned, "running": a.running, "active": a.active,
                "window_count": a.window_count, "windows": a.windows.len(),
                "has_icon": a.icon_data_uri.is_some()
            })).collect::<Vec<_>>(),
        },
        "start_apps": {
            "total": start_list.len(),
            "with_icons": start_list.iter().filter(|a| a.icon_data_uri.is_some()).count(),
            "sample": start_list.iter().take(12).map(|a| a.name.clone()).collect::<Vec<_>>(),
        },
        "keyboard": kb_state,
        "background_apps": {
            "total": bg_apps.len(),
            "with_icons": bg_apps.iter().filter(|a| a.icon_data_uri.is_some()).count(),
            "items": bg_apps.iter().map(|a| serde_json::json!({
                "name": a.name, "pid": a.pid, "mem_mb": a.mem_mb, "tooltip": a.tooltip, "has_icon": a.icon_data_uri.is_some()
            })).collect::<Vec<_>>(),
        },
        "media": {
            "has_media": media_state.has_media,
            "title": media_state.title,
            "artist": media_state.artist,
            "status": media_state.status,
            "has_thumbnail": media_state.thumbnail_data_uri.is_some(),
        },
        "calendar": {
            "today_lunar": cal_snapshot.today_lunar,
            "event_count": cal_snapshot.events.len(),
            "todo_count": cal_snapshot.todos.len(),
            "stash_count": cal_snapshot.stash.len(),
        }
    });

    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Vela {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Vela v{} — Windows 11 Floating Dock, Dynamic Notch & Desktop Hub\n\
             \n\
             Usage: vela.exe [OPTION]\n\
               --try          Chạy thử cạnh taskbar gốc của Windows\n\
               --replace      Thay thế taskbar gốc (tự bật watchdog khôi phục)\n\
               --restore      Khôi phục khẩn cấp taskbar gốc Windows\n\
               --diagnostics  Xuất báo cáo chẩn đoán cảm biến & API dạng JSON\n\
               --version, -V  Hiển thị phiên bản\n\
               --help, -h     Hiển thị hướng dẫn này",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }

    if let Some(idx) = args.iter().position(|a| a == "--watchdog") {
        if let Some(pid_str) = args.get(idx + 1) {
            if let Ok(pid) = pid_str.parse::<u32>() {
                taskbar_guard::run_watchdog(pid);
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--restore") {
        taskbar_guard::restore_native_taskbar();
        return;
    }

    if args.iter().any(|a| a == "--diagnostics") {
        run_diagnostics();
        return;
    }

    if args.iter().any(|a| a == "--test-brightness") {
        let mons = brightness::list_monitors();
        if let Some(m) = mons.first() {
            let orig = m.brightness;
            let probe = if orig < 100 { orig + 1 } else { orig - 1 };
            let set_ok = brightness::set_monitor_brightness(&m.id, probe);
            std::thread::sleep(Duration::from_millis(150));
            let after_set = brightness::list_monitors()
                .first()
                .map(|x| x.brightness)
                .unwrap_or(orig);
            let restore_ok = brightness::set_monitor_brightness(&m.id, orig);
            std::thread::sleep(Duration::from_millis(150));
            let after_restore = brightness::list_monitors()
                .first()
                .map(|x| x.brightness)
                .unwrap_or(orig);
            let out = serde_json::json!({
                "id": m.id,
                "method": m.method,
                "orig": orig,
                "probe": probe,
                "set_ok": set_ok,
                "after_set": after_set,
                "restore_ok": restore_ok,
                "after_restore": after_restore,
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        } else {
            println!("{{\"error\":\"no monitors found\"}}");
        }
        return;
    }

    // Single-instance guard so launching vela.exe twice never creates duplicate docks/trays.
    let _instance_mutex = unsafe {
        let h = CreateMutexW(None, false, w!("Local\\Vela_SingleInstance_Mutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        h.ok()
    };

    let force_try = args.iter().any(|a| a == "--try");
    let force_replace = args.iter().any(|a| a == "--replace");

    let mut cfg = AppConfig::load();
    cfg.sanitize();
    if cfg.pins_version < CURRENT_PINS_VERSION || cfg.pinned_apps.is_empty() {
        cfg.pinned_apps = apps::default_pinned_apps();
        cfg.pins_version = CURRENT_PINS_VERSION;
        cfg.dock_icon_size = cfg.dock_icon_size.min(42);
        let _ = cfg.save();
    }

    let hide_taskbar_on_start = if force_try {
        false
    } else if force_replace {
        true
    } else {
        cfg.hide_native_taskbar
    };

    // Ensure native Windows taskbar is restored even on unexpected panic.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if taskbar_guard::is_hidden_active()
            || taskbar_guard::has_hidden_marker()
            || !taskbar_guard::is_native_taskbar_visible()
        {
            taskbar_guard::restore_native_taskbar();
        }
        prev_hook(info);
    }));

    if hide_taskbar_on_start {
        taskbar_guard::hide_native_taskbar_with_secondary(cfg.multi_monitor_mode == "all");
    } else if taskbar_guard::has_hidden_marker() || !taskbar_guard::is_native_taskbar_visible() {
        // Recover cleanly if a previous Vela run left native taskbar hidden.
        taskbar_guard::restore_native_taskbar();
    }

    let shared_cfg = Arc::new(Mutex::new(cfg.clone()));
    let start_cache: Arc<Mutex<Vec<StartAppItem>>> = Arc::new(Mutex::new(Vec::new()));
    let dock_apps_cache: Arc<Mutex<Vec<DockAppItem>>> = Arc::new(Mutex::new(Vec::new()));
    let preview_active_flag = Arc::new(AtomicBool::new(false));
    let audio_tx = audio::spawn_audio_worker();
    let brightness_tx = brightness::spawn_brightness_worker();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Failed to start Tokio runtime");
    let rt_handle = rt.handle().clone();

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let peripherals_tx = peripherals::spawn_peripherals_worker(Arc::clone(&shared_cfg), proxy.clone());
    let ai_limits_tx = ai_limits::spawn_ai_limits_worker(Arc::clone(&shared_cfg), proxy.clone());
    let weather_tx = weather::spawn_weather_worker(Arc::clone(&shared_cfg), proxy.clone(), rt_handle.clone());
    let github_tx = github_activity::spawn_github_worker(Arc::clone(&shared_cfg), proxy.clone(), rt_handle.clone());
    let screen_time_tx = screen_time::spawn_screen_time_worker(Arc::clone(&shared_cfg), proxy.clone());
    system_actions::sync_win_key_hook(cfg.intercept_win_key, cfg.intercept_win_v);

    // Optional silent update check after startup.
    if cfg.auto_check_updates {
        let p_upd = proxy.clone();
        let repo_upd = cfg.update_repo.clone();
        let rt_upd = rt_handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
            let st = rt_upd.block_on(updater::check_latest_release(&repo_upd));
            let _ = p_upd.send_event(AppEvent::Backend(BackendEvent::UpdateStatus { data: st }));
        });
    }

    let _tray: Option<TrayIcon> = tray::create_tray(proxy.clone());
    let mut shell = ShellWindows::new(&event_loop, proxy.clone(), &cfg);

    if !cfg.notch_enabled {
        shell.set_notch_visible(false);
    } else if !cfg.notch_auto_hide {
        shell.set_notch_state("peek");
    }
    shell.set_dock_bar_height(cfg.bar_height);
    shell.apply_visibility();
    windows_ui::spawn_dock_hit_watcher(
        Arc::clone(&shell.dock_hit_entries),
        Arc::clone(&shell.monitors_phys),
        Arc::clone(&shell.multi_monitor_mode),
        Arc::clone(&shell.preview_watch),
        proxy.clone(),
    );
    clipboard_history::spawn_clipboard_watcher(Arc::clone(&shared_cfg), proxy.clone());
    shell.apply_flyout_backdrop(&cfg.glass_style, &cfg.theme);
    if !hide_taskbar_on_start && cfg.native_taskbar_style != "default" {
        taskbar_guard::apply_native_taskbar_style(&cfg.native_taskbar_style);
    }

    // Pre-warm Start Menu apps cache in background so clicking Start is instant.
    {
        let proxy_st = proxy.clone();
        let cfg_st = Arc::clone(&shared_cfg);
        let cache_st = Arc::clone(&start_cache);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1200));
            let pinned = cfg_st
                .lock()
                .map(|c| c.pinned_apps.clone())
                .unwrap_or_default();
            let list = start_apps::scan_start_menu_apps(&pinned);
            if let Ok(mut g) = cache_st.lock() {
                *g = list.clone();
            }
            let username = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
            let _ = proxy_st.send_event(AppEvent::Backend(BackendEvent::StartApps {
                apps: list,
                username,
            }));
        });
    }

    // Register non-conflicting global hotkeys (Alt+Shift+A/C/S/H/T/V/P/Q) and Windows key hook.
    {
        let proxy_hk = proxy.clone();
        system_actions::start_global_hotkeys(move |panel| {
            let _ = proxy_hk.send_event(AppEvent::GlobalHotkey(panel));
        });
        let proxy_wk = proxy.clone();
        system_actions::start_win_key_hook(move |panel| {
            let _ = proxy_wk.send_event(AppEvent::GlobalHotkey(panel));
        });
    }

    // Spawn 1Hz (2Hz-saver on battery Eco Mode) background polling loop with change deduplication.
    {
        let proxy_poll = proxy.clone();
        let cfg_poll = Arc::clone(&shared_cfg);
        let dock_cache_poll = Arc::clone(&dock_apps_cache);
        let prev_active_poll = Arc::clone(&preview_active_flag);
        std::thread::spawn(move || {
            let mut tel = telemetry::TelemetryEngine::new();
            let mut notif_poller = pill_alerts::NotificationPoller::new();
            let mut shot_watcher = pill_alerts::ScreenshotWatcher::new();
            let mut tick = 0u64;
            let mut last_dock = String::new();
            let mut last_media = String::new();
            let mut last_kb = String::new();
            let mut last_sys = String::new();
            let mut last_bg = String::new();
            let mut last_aud = String::new();
            let mut last_vol_level: Option<(u32, bool)> = None;
            let mut last_wifi = String::new();
            let mut last_fs_mon: Option<windows_ui::PhysRect> = None;

            macro_rules! send_if_changed {
                ($last:ident, $ev:expr) => {{
                    let ev = $ev;
                    if let Ok(ser) = serde_json::to_string(&ev) {
                        if ser != $last {
                            $last = ser;
                            let _ = proxy_poll.send_event(AppEvent::Backend(ev));
                        }
                    }
                }};
            }

            loop {
                let (pinned, hide_fs, eco_bat, hide_tb, tb_style, show_notifs, detect_shots) =
                    cfg_poll
                        .lock()
                        .map(|c| {
                            (
                                c.pinned_apps.clone(),
                                c.hide_in_fullscreen,
                                c.eco_mode_on_battery,
                                c.hide_native_taskbar,
                                c.native_taskbar_style.clone(),
                                c.show_pill_notifications,
                                c.detect_screenshots_on_pill,
                            )
                        })
                        .unwrap_or_default();

                if !hide_tb && tb_style != "default" {
                    taskbar_guard::apply_native_taskbar_style(&tb_style);
                }

                let fs_now = if hide_fs {
                    apps::fullscreen_monitor_rect()
                } else {
                    None
                };
                if fs_now != last_fs_mon {
                    last_fs_mon = fs_now;
                    let _ = proxy_poll.send_event(AppEvent::FullscreenMonitorChanged(fs_now));
                }

                let t = tel.sample();
                let _ = proxy_poll.send_event(AppEvent::Backend(BackendEvent::Telemetry { data: t }));

                let dock_apps = apps::enumerate_running_apps(&pinned);
                if let Ok(mut g) = dock_cache_poll.lock() {
                    *g = dock_apps.clone();
                }
                send_if_changed!(last_dock, BackendEvent::DockApps { apps: dock_apps });

                if prev_active_poll.load(Ordering::Relaxed) {
                    let _ = proxy_poll.send_event(AppEvent::PreviewRefreshTick);
                }

                let m = media::get_media_snapshot();
                send_if_changed!(last_media, BackendEvent::Media { data: m });

                let kb = keyboard::get_keyboard_state();
                send_if_changed!(last_kb, BackendEvent::Keyboard { data: kb });

                if tick % 2 == 0 {
                    if show_notifs {
                        for alert in notif_poller.poll_new(true) {
                            pill_alerts::record_alert(&alert);
                            let _ = proxy_poll
                                .send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                        }
                    }
                    if detect_shots {
                        for alert in shot_watcher.poll_new(true) {
                            pill_alerts::record_alert(&alert);
                            let _ = proxy_poll
                                .send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                        }
                    }
                }

                let mut on_battery = false;
                if tick % 3 == 0 {
                    let sys = system_actions::get_system_state();
                    on_battery = sys.battery.present && !sys.battery.charging;
                    send_if_changed!(last_sys, BackendEvent::System { data: sys });
                    let bg = tray_apps::enumerate_background_apps();
                    send_if_changed!(last_bg, BackendEvent::BackgroundApps { apps: bg });
                } else if eco_bat {
                    let bat = system_actions::get_battery_state();
                    on_battery = bat.present && !bat.charging;
                }
                if tick % 2 == 0 {
                    let aud = audio::get_audio_snapshot();
                    last_vol_level = Some((aud.master_volume, aud.master_muted));
                    send_if_changed!(last_aud, BackendEvent::Audio { data: aud });
                } else if let Some(pair) = audio::get_master_volume_state() {
                    if last_vol_level != Some(pair) {
                        last_vol_level = Some(pair);
                        let _ = proxy_poll.send_event(AppEvent::Backend(BackendEvent::AudioLevel {
                            master_volume: pair.0,
                            master_muted: pair.1,
                        }));
                    }
                }
                if tick % 5 == 0 {
                    let wifi = network::get_wifi_state();
                    send_if_changed!(last_wifi, BackendEvent::Wifi { data: wifi });
                }
                if tick == 4 {
                    windows_ui::trim_working_set();
                }

                tick = tick.wrapping_add(1);
                let sleep_ms = if eco_bat && on_battery { 2000 } else { 1000 };
                std::thread::sleep(Duration::from_millis(sleep_ms));
            }
        });
    }

    let mut taskbar_hidden_by_us = hide_taskbar_on_start;
    let _tb_guard = taskbar_guard::TaskbarRestoreGuard;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(app_event) => match app_event {
                AppEvent::FlyoutFocusLost => {
                    shell.close_flyout();
                }
                AppEvent::DockPassThroughChanged {
                    dock_idx,
                    pass_through,
                } => {
                    shell.set_dock_pass_through(dock_idx, pass_through);
                }
                AppEvent::DockAutoHideReveal { dock_idx, revealed } => {
                    shell.set_dock_auto_hide_reveal(dock_idx, revealed);
                }
                AppEvent::ActiveMonitorChanged(mon_idx) => {
                    shell.move_primary_dock_to_active_monitor(mon_idx);
                }
                AppEvent::PreviewHideCheck => {
                    if let Some(deadline) = shell.preview_hide_deadline {
                        if Instant::now() >= deadline && !shell.is_cursor_in_preview() {
                            shell.hide_preview();
                            preview_active_flag.store(false, Ordering::Relaxed);
                        }
                    }
                }
                AppEvent::PreviewAutoHide => {
                    shell.hide_preview();
                    preview_active_flag.store(false, Ordering::Relaxed);
                }
                AppEvent::PreviewRefreshTick => {
                    if shell.preview_visible && !shell.preview_app_id.is_empty() {
                        let target_app_id = shell.preview_app_id.clone();
                        let app_opt = dock_apps_cache
                            .lock()
                            .ok()
                            .and_then(|list| list.iter().find(|a| a.id == target_app_id).cloned());
                        match app_opt {
                            Some(app) if app.running && !app.windows.is_empty() => {
                                let p = proxy.clone();
                                std::thread::spawn(move || {
                                    let items = window_preview::capture_app_previews(&app.windows);
                                    let _ = p.send_event(AppEvent::Backend(BackendEvent::WindowPreviews {
                                        app_id: app.id,
                                        app_name: app.name,
                                        icon_data_uri: app.icon_data_uri,
                                        items,
                                    }));
                                });
                            }
                            _ => {
                                shell.hide_preview();
                                preview_active_flag.store(false, Ordering::Relaxed);
                            }
                        }
                    }
                }
                AppEvent::GlobalHotkey(panel) => {
                    let anchor = if matches!(panel, "start" | "clipboard") {
                        Some("center")
                    } else {
                        Some("right")
                    };
                    let d_idx = if shell.docks.len() > 1 {
                        shell.active_monitor_idx.min(shell.docks.len() - 1)
                    } else {
                        0
                    };
                    shell.open_flyout_on(d_idx, panel, None, anchor);
                    if panel == "start" {
                        let cached = start_cache.lock().map(|g| g.clone()).unwrap_or_default();
                        if !cached.is_empty() {
                            let username = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
                            shell.send_flyout(&BackendEvent::StartApps { apps: cached, username });
                        }
                    } else if panel == "clipboard" {
                        let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
                        shell.send_flyout(&BackendEvent::ClipboardHistory {
                            items: clipboard_history::load_history(),
                            enabled,
                        });
                    } else if panel == "peripherals" {
                        shell.send_flyout(&BackendEvent::Peripherals {
                            data: peripherals::latest_snapshot(),
                        });
                        let _ = peripherals_tx.send(());
                    } else if panel == "ai_limits" {
                        shell.send_flyout(&BackendEvent::AiLimits {
                            data: ai_limits::latest_snapshot(),
                        });
                        let _ = ai_limits_tx.send(true);
                    }
                }
                AppEvent::FullscreenMonitorChanged(fs_mon) => {
                    shell.fullscreen_mon = fs_mon;
                    shell.apply_visibility();
                }
                AppEvent::Backend(ev) => {
                    shell.dispatch(&ev);
                }
                AppEvent::TrayMenu(id) => match id.as_str() {
                    tray::ID_QUICK_SETTINGS => {
                        shell.open_flyout_on(0, "quick_settings", None, Some("right"));
                    }
                    tray::ID_CALENDAR => {
                        shell.open_flyout_on(0, "calendar", None, Some("right"));
                    }
                    tray::ID_CLIPBOARD => {
                        shell.open_flyout_on(0, "clipboard", None, Some("right"));
                        let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
                        shell.send_flyout(&BackendEvent::ClipboardHistory {
                            items: clipboard_history::load_history(),
                            enabled,
                        });
                    }
                    tray::ID_PERIPHERALS => {
                        shell.open_flyout_on(0, "peripherals", None, Some("right"));
                        shell.send_flyout(&BackendEvent::Peripherals {
                            data: peripherals::latest_snapshot(),
                        });
                        let _ = peripherals_tx.send(());
                    }
                    tray::ID_AI_LIMITS => {
                        shell.open_flyout_on(0, "ai_limits", None, Some("right"));
                        shell.send_flyout(&BackendEvent::AiLimits {
                            data: ai_limits::latest_snapshot(),
                        });
                        let _ = ai_limits_tx.send(true);
                    }
                    tray::ID_THEME_STORE => {
                        shell.open_flyout_on(0, "settings", Some("themes".to_string()), Some("center"));
                        let active_id = shared_cfg.lock().map(|c| c.active_theme_id.clone()).unwrap_or_default();
                        let packs = themes::list_theme_packs();
                        let active_pack = packs.iter().find(|p| p.id == active_id).cloned();
                        shell.send_flyout(&BackendEvent::ThemeStore {
                            active_id,
                            active_pack,
                            packs,
                        });
                    }
                    tray::ID_SETTINGS => {
                        shell.open_flyout_on(0, "settings", None, Some("right"));
                    }
                    tray::ID_TOGGLE_NOTCH => {
                        let cfg_out = {
                            let mut c = shared_cfg.lock().unwrap();
                            c.notch_enabled = !c.notch_enabled;
                            let _ = c.save();
                            c.clone()
                        };
                        shell.set_notch_enabled(cfg_out.notch_enabled, &proxy);
                        if cfg_out.notch_enabled && !cfg_out.notch_auto_hide {
                            shell.set_notch_state("peek");
                        }
                        shell.broadcast(&BackendEvent::ConfigUpdated { config: cfg_out });
                    }
                    tray::ID_TOGGLE_DOCK => {
                        let mut c = shared_cfg.lock().unwrap();
                        c.dock_enabled = !c.dock_enabled;
                        shell.dock_enabled = c.dock_enabled;
                        shell.apply_visibility();
                        let _ = c.save();
                        shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
                    }
                    tray::ID_TOGGLE_TASKBAR => {
                        let multi_all = shared_cfg
                            .lock()
                            .map(|c| c.multi_monitor_mode == "all")
                            .unwrap_or(true);
                        if taskbar_guard::is_native_taskbar_visible() {
                            taskbar_guard::hide_native_taskbar_with_secondary(multi_all);
                            taskbar_hidden_by_us = true;
                        } else {
                            taskbar_guard::restore_native_taskbar();
                            taskbar_hidden_by_us = false;
                        }
                        let mut c = shared_cfg.lock().unwrap();
                        c.hide_native_taskbar = taskbar_hidden_by_us;
                        let _ = c.save();
                        shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
                    }
                    tray::ID_RESTORE_TASKBAR => {
                        taskbar_guard::restore_native_taskbar();
                        taskbar_hidden_by_us = false;
                        let mut c = shared_cfg.lock().unwrap();
                        c.hide_native_taskbar = false;
                        let _ = c.save();
                        shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
                        shell.broadcast(&BackendEvent::Toast {
                            message: "Đã khôi phục Taskbar gốc Windows".to_string(),
                            kind: "success".to_string(),
                        });
                    }
                    tray::ID_QUIT => {
                        if taskbar_hidden_by_us
                            || taskbar_guard::has_hidden_marker()
                            || !taskbar_guard::is_native_taskbar_visible()
                        {
                            taskbar_guard::restore_native_taskbar();
                        }
                        *control_flow = ControlFlow::Exit;
                    }
                    _ => {}
                },
                AppEvent::Ipc { dock_idx, cmd } => handle_ipc(
                    cmd,
                    dock_idx.unwrap_or(0),
                    &mut shell,
                    target,
                    &shared_cfg,
                    &start_cache,
                    &dock_apps_cache,
                    &preview_active_flag,
                    &audio_tx,
                    &brightness_tx,
                    &peripherals_tx,
                    &ai_limits_tx,
                    &weather_tx,
                    &github_tx,
                    &screen_time_tx,
                    &proxy,
                    &rt_handle,
                    &mut taskbar_hidden_by_us,
                    control_flow,
                ),
            },
            Event::LoopDestroyed => {
                if taskbar_hidden_by_us
                    || taskbar_guard::has_hidden_marker()
                    || !taskbar_guard::is_native_taskbar_visible()
                {
                    taskbar_guard::restore_native_taskbar();
                }
            }
            _ => {}
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_ipc(
    cmd: FrontendCommand,
    dock_idx: usize,
    shell: &mut ShellWindows,
    target: &EventLoopWindowTarget<AppEvent>,
    shared_cfg: &Arc<Mutex<AppConfig>>,
    start_cache: &Arc<Mutex<Vec<StartAppItem>>>,
    dock_apps_cache: &Arc<Mutex<Vec<DockAppItem>>>,
    preview_active_flag: &Arc<AtomicBool>,
    audio_tx: &Sender<audio::AudioSliderCmd>,
    brightness_tx: &Sender<(String, u32)>,
    peripherals_tx: &Sender<()>,
    ai_limits_tx: &Sender<bool>,
    weather_tx: &Sender<()>,
    github_tx: &Sender<()>,
    screen_time_tx: &Sender<screen_time::ScreenTimeCmd>,
    proxy: &tao::event_loop::EventLoopProxy<AppEvent>,
    rt: &tokio::runtime::Handle,
    taskbar_hidden_by_us: &mut bool,
    control_flow: &mut ControlFlow,
) {
    match cmd {
        FrontendCommand::Ready { window } => {
            let cfg_clone = shared_cfg.lock().unwrap().clone();
            let ev_cfg = BackendEvent::ConfigUpdated {
                config: cfg_clone.clone(),
            };
            let active_pack = if cfg_clone.active_theme_id.is_empty() {
                None
            } else {
                themes::find_theme_pack(&cfg_clone.active_theme_id)
            };
            let ev_theme = BackendEvent::ActiveTheme { pack: active_pack };
            let ev_periph = BackendEvent::Peripherals {
                data: peripherals::latest_snapshot(),
            };
            let ev_ai = BackendEvent::AiLimits {
                data: ai_limits::latest_snapshot(),
            };
            let ev_weather = BackendEvent::Weather {
                data: weather::latest_snapshot(),
            };
            let ev_github = BackendEvent::GitHub {
                data: github_activity::latest_snapshot(),
            };
            let ev_st = BackendEvent::ScreenTime {
                data: screen_time::latest_snapshot(),
            };
            let ev_upd = BackendEvent::UpdateStatus {
                data: updater::latest_status(),
            };
            match window.as_str() {
                "notch" => {
                    shell.send_notch(&ev_cfg);
                    shell.send_notch(&ev_theme);
                    shell.send_notch(&ev_periph);
                    shell.send_notch(&ev_ai);
                    shell.send_notch(&BackendEvent::PillAlertsHistory {
                        items: pill_alerts::get_recent_alerts(),
                    });
                }
                "dock" => {
                    shell.send_dock(dock_idx, &ev_cfg);
                    shell.send_dock(dock_idx, &ev_theme);
                    shell.send_dock(dock_idx, &ev_periph);
                    shell.send_dock(dock_idx, &ev_ai);
                    shell.send_dock(dock_idx, &ev_weather);
                    shell.send_dock(dock_idx, &ev_github);
                    shell.send_dock(dock_idx, &ev_st);
                }
                "preview" => {
                    shell.send_preview(&ev_cfg);
                    shell.send_preview(&ev_theme);
                }
                _ => {
                    shell.send_flyout(&ev_cfg);
                    shell.send_flyout(&ev_theme);
                    shell.send_flyout(&ev_periph);
                    shell.send_flyout(&ev_ai);
                    shell.send_flyout(&ev_weather);
                    shell.send_flyout(&ev_github);
                    shell.send_flyout(&ev_st);
                    shell.send_flyout(&ev_upd);
                    shell.send_flyout(&BackendEvent::ClipboardHistory {
                        items: clipboard_history::load_history(),
                        enabled: cfg_clone.remember_clipboard,
                    });
                    let packs = themes::list_theme_packs();
                    let act = packs.iter().find(|p| p.id == cfg_clone.active_theme_id).cloned();
                    shell.send_flyout(&BackendEvent::ThemeStore {
                        active_id: cfg_clone.active_theme_id.clone(),
                        active_pack: act,
                        packs,
                    });
                }
            }
            let p = proxy.clone();
            std::thread::spawn(move || {
                let sys = system_actions::get_system_state();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System { data: sys }));
                let aud = audio::get_audio_snapshot();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio { data: aud }));
                let mons = brightness::list_monitors();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Monitors { monitors: mons }));
                let wifi = network::get_wifi_state();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi { data: wifi }));
                let bt = network::get_bluetooth_state();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Bluetooth { data: bt }));
                let cal = calendar::build_snapshot(&cfg_clone.google_calendar);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar { data: cal }));
                let kb = keyboard::get_keyboard_state();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Keyboard { data: kb }));
                let bg = tray_apps::enumerate_background_apps();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::BackgroundApps { apps: bg }));
                let wp = wallpaper::get_wallpaper_snapshot(false);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wallpapers { data: wp }));
                let med = media::get_media_snapshot();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Media { data: med }));
            });
        }
        FrontendCommand::SetNotchState { state } => {
            shell.set_notch_state(&state);
        }
        FrontendCommand::ResizeDock {
            width,
            content_width,
        } => {
            shell.resize_dock(dock_idx, width, content_width);
        }
        FrontendCommand::SetDockCapture { active } => {
            shell.set_dock_capture(dock_idx, active);
        }
        FrontendCommand::OpenFlyout {
            panel,
            sub_panel,
            anchor,
        } => {
            let target_dock = if dock_idx < shell.docks.len() {
                dock_idx
            } else {
                shell.active_flyout_dock_idx
            };
            shell.open_flyout_on(target_dock, &panel, sub_panel, anchor.as_deref());
            if panel == "peripherals" {
                let _ = peripherals_tx.send(());
            } else if panel == "ai_limits" {
                shell.send_flyout(&BackendEvent::AiLimits {
                    data: ai_limits::latest_snapshot(),
                });
                let _ = ai_limits_tx.send(true);
            } else if panel == "weather" {
                shell.send_flyout(&BackendEvent::Weather {
                    data: weather::latest_snapshot(),
                });
                let _ = weather_tx.send(());
            } else if panel == "github" {
                shell.send_flyout(&BackendEvent::GitHub {
                    data: github_activity::latest_snapshot(),
                });
                let _ = github_tx.send(());
            } else if panel == "screen_time" {
                shell.send_flyout(&BackendEvent::ScreenTime {
                    data: screen_time::latest_snapshot(),
                });
                let _ = screen_time_tx.send(screen_time::ScreenTimeCmd::Refresh);
            } else if panel == "settings" {
                shell.send_flyout(&BackendEvent::UpdateStatus {
                    data: updater::latest_status(),
                });
            }
            // Trigger fresh data for opened panel.
            let p = proxy.clone();
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            let rem_clip = shared_cfg.lock().unwrap().remember_clipboard;
            let active_tid = shared_cfg.lock().unwrap().active_theme_id.clone();
            std::thread::spawn(move || match panel.as_str() {
                "quick_settings" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                        data: audio::get_audio_snapshot(),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Monitors {
                        monitors: brightness::list_monitors(),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                        data: network::get_wifi_state(),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Bluetooth {
                        data: network::get_bluetooth_state(),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                        data: system_actions::get_system_state(),
                    }));
                }
                "calendar" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                        data: calendar::build_snapshot(&gcfg),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Media {
                        data: media::get_media_snapshot(),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::ClipboardHistory {
                        items: clipboard_history::load_history(),
                        enabled: rem_clip,
                    }));
                }
                "clipboard" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::ClipboardHistory {
                        items: clipboard_history::load_history(),
                        enabled: rem_clip,
                    }));
                }
                "peripherals" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Peripherals {
                        data: peripherals::latest_snapshot(),
                    }));
                }
                "settings" => {
                    let packs = themes::list_theme_packs();
                    let active_pack = packs.iter().find(|x| x.id == active_tid).cloned();
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::ThemeStore {
                        active_id: active_tid,
                        active_pack,
                        packs,
                    }));
                }
                "tray_apps" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::BackgroundApps {
                        apps: tray_apps::enumerate_background_apps(),
                    }));
                }
                "keyboard" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Keyboard {
                        data: keyboard::get_keyboard_state(),
                    }));
                }
                "wallpaper" => {
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Wallpapers {
                        data: wallpaper::get_wallpaper_snapshot(true),
                    }));
                }
                _ => {}
            });
        }
        FrontendCommand::DragFlyout => {
            shell.flyout.begin_drag();
        }
        FrontendCommand::CloseFlyout => shell.close_flyout(),

        FrontendCommand::ActivateApp {
            hwnd,
            exe_path,
            args,
        } => {
            shell.hide_preview();
            preview_active_flag.store(false, Ordering::Relaxed);
            apps::activate_or_toggle_window(hwnd, &exe_path, &args);
        }
        FrontendCommand::LaunchNewWindow { exe_path, args } => {
            apps::launch_app(&exe_path, &args);
        }
        FrontendCommand::CloseWindow { hwnd } => {
            apps::close_window(hwnd);
            if shell.preview_visible {
                let p = proxy.clone();
                let cfg_c = Arc::clone(shared_cfg);
                let cache_c = Arc::clone(dock_apps_cache);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(220));
                    let pinned = cfg_c.lock().map(|c| c.pinned_apps.clone()).unwrap_or_default();
                    let list = apps::enumerate_running_apps(&pinned);
                    if let Ok(mut g) = cache_c.lock() {
                        *g = list.clone();
                    }
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::DockApps { apps: list }));
                    let _ = p.send_event(AppEvent::PreviewRefreshTick);
                });
            }
        }
        FrontendCommand::TogglePinApp { app } => {
            let mut c = shared_cfg.lock().unwrap();
            let target = app.path.to_lowercase();
            if let Some(pos) = c.pinned_apps.iter().position(|p| p.path.to_lowercase() == target) {
                c.pinned_apps.remove(pos);
            } else {
                c.pinned_apps.push(app);
            }
            let _ = c.save();
            let pinned = c.pinned_apps.clone();
            shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::DockApps {
                    apps: apps::enumerate_running_apps(&pinned),
                }));
            });
        }
        FrontendCommand::OpenStartMenu => {
            shell.open_flyout_on(dock_idx, "start", None, Some("center"));
            let cached = start_cache.lock().map(|g| g.clone()).unwrap_or_default();
            let username = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
            if !cached.is_empty() {
                shell.send_flyout(&BackendEvent::StartApps {
                    apps: cached,
                    username,
                });
            } else {
                let p = proxy.clone();
                let pinned = shared_cfg.lock().unwrap().pinned_apps.clone();
                let cache_clone = Arc::clone(start_cache);
                std::thread::spawn(move || {
                    let list = start_apps::scan_start_menu_apps(&pinned);
                    if let Ok(mut g) = cache_clone.lock() {
                        *g = list.clone();
                    }
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::StartApps {
                        apps: list,
                        username,
                    }));
                });
            }
        }
        FrontendCommand::OpenWindowsNativeStart => {
            shell.close_flyout();
            apps::open_start_menu();
        }
        FrontendCommand::RequestStartApps => {
            let p = proxy.clone();
            let pinned = shared_cfg.lock().unwrap().pinned_apps.clone();
            let cache_clone = Arc::clone(start_cache);
            std::thread::spawn(move || {
                let list = start_apps::scan_start_menu_apps(&pinned);
                if let Ok(mut g) = cache_clone.lock() {
                    *g = list.clone();
                }
                let username = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
                let _ = p.send_event(AppEvent::Backend(BackendEvent::StartApps {
                    apps: list,
                    username,
                }));
            });
        }
        FrontendCommand::LaunchStartApp { path } => {
            shell.close_flyout();
            start_apps::launch_shortcut(&path);
        }
        FrontendCommand::OpenUserFolder { kind } => {
            shell.close_flyout();
            start_apps::open_user_folder(&kind);
        }
        FrontendCommand::RefreshBackgroundApps => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::BackgroundApps {
                    apps: tray_apps::enumerate_background_apps(),
                }));
            });
        }
        FrontendCommand::OpenBackgroundApp { exe_path, pid } => {
            shell.close_flyout();
            tray_apps::open_background_app(&exe_path, pid);
        }
        FrontendCommand::TerminateBackgroundApp { pid } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let ok = tray_apps::terminate_background_app(pid);
                std::thread::sleep(Duration::from_millis(250));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::BackgroundApps {
                    apps: tray_apps::enumerate_background_apps(),
                }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                    message: if ok {
                        "Đã thoát tiến trình chạy ngầm".to_string()
                    } else {
                        "Không thể thoát tiến trình (cần quyền Admin)".to_string()
                    },
                    kind: if ok { "success" } else { "error" }.to_string(),
                }));
            });
        }
        FrontendCommand::OpenFileLocation { exe_path } => {
            tray_apps::open_file_location(&exe_path);
        }
        FrontendCommand::SwitchKeyboardLayout { hkl } => {
            shell.close_flyout();
            keyboard::switch_keyboard_layout(hkl);
            let p = proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Keyboard {
                    data: keyboard::get_keyboard_state(),
                }));
            });
        }
        FrontendCommand::CycleKeyboardLayout => {
            keyboard::cycle_keyboard_layout();
            let p = proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Keyboard {
                    data: keyboard::get_keyboard_state(),
                }));
            });
        }
        FrontendCommand::OpenLanguageSettings => {
            let _ = open::that("ms-settings:regionlanguage");
        }

        FrontendCommand::MediaPlayPause => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                media::media_play_pause();
                std::thread::sleep(Duration::from_millis(120));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Media {
                    data: media::get_media_snapshot(),
                }));
            });
        }
        FrontendCommand::MediaNext => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                media::media_next();
                std::thread::sleep(Duration::from_millis(180));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Media {
                    data: media::get_media_snapshot(),
                }));
            });
        }
        FrontendCommand::MediaPrev => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                media::media_prev();
                std::thread::sleep(Duration::from_millis(180));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Media {
                    data: media::get_media_snapshot(),
                }));
            });
        }
        FrontendCommand::MediaSeek { position_secs } => {
            std::thread::spawn(move || {
                media::media_seek(position_secs);
            });
        }

        FrontendCommand::RefreshAudio => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                    data: audio::get_audio_snapshot(),
                }));
            });
        }
        FrontendCommand::SetMasterVolume { volume } => {
            let v = volume.min(100);
            let _ = audio_tx.send(audio::AudioSliderCmd::Master(v));
            shell.send_all_docks(&BackendEvent::AudioLevel {
                master_volume: v,
                master_muted: v == 0,
            });
        }
        FrontendCommand::AdjustMasterVolume { delta } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let cur = audio::get_audio_snapshot().master_volume;
                let next = audio::adjust_volume_clamped(cur, delta);
                audio::set_master_volume(next);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                    data: audio::get_audio_snapshot(),
                }));
            });
        }
        FrontendCommand::SetMasterMute { muted } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                audio::set_master_mute(muted);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                    data: audio::get_audio_snapshot(),
                }));
            });
        }
        FrontendCommand::SetDefaultAudioDevice { device_id } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                audio::set_default_output_device(&device_id);
                std::thread::sleep(Duration::from_millis(150));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                    data: audio::get_audio_snapshot(),
                }));
            });
        }
        FrontendCommand::SetAppVolume { pid, volume } => {
            let _ = audio_tx.send(audio::AudioSliderCmd::App(pid, volume));
        }
        FrontendCommand::SetAppMute { pid, muted } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                audio::set_app_mute(pid, muted);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Audio {
                    data: audio::get_audio_snapshot(),
                }));
            });
        }

        FrontendCommand::RefreshMonitors => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Monitors {
                    monitors: brightness::list_monitors(),
                }));
            });
        }
        FrontendCommand::SetMonitorBrightness { id, brightness: br } => {
            let _ = brightness_tx.send((id, br));
        }
        FrontendCommand::SetAllBrightness { brightness: br } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let mons = brightness::set_all_brightness(br);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Monitors { monitors: mons }));
            });
        }

        FrontendCommand::RefreshNetwork => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                    data: network::get_wifi_state(),
                }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Bluetooth {
                    data: network::get_bluetooth_state(),
                }));
            });
        }
        FrontendCommand::SetWifiRadio { on } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                network::set_wifi_radio(on);
                std::thread::sleep(Duration::from_millis(600));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                    data: network::get_wifi_state(),
                }));
            });
        }
        FrontendCommand::ScanWifi => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                network::scan_wifi();
                std::thread::sleep(Duration::from_millis(1200));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                    data: network::get_wifi_state(),
                }));
            });
        }
        FrontendCommand::ConnectWifi {
            ssid,
            profile_name,
            password,
            secured,
            auth_type,
        } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let res = network::connect_wifi(
                    &ssid,
                    profile_name.as_deref(),
                    password.as_deref(),
                    secured,
                    auth_type.as_deref(),
                );
                match res {
                    Ok(()) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: format!("Đang kết nối tới {ssid}..."),
                            kind: "info".to_string(),
                        }));
                    }
                    Err(e) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: e,
                            kind: "error".to_string(),
                        }));
                    }
                }
                std::thread::sleep(Duration::from_millis(1500));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                    data: network::get_wifi_state(),
                }));
            });
        }
        FrontendCommand::DisconnectWifi => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                network::disconnect_wifi();
                std::thread::sleep(Duration::from_millis(500));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wifi {
                    data: network::get_wifi_state(),
                }));
            });
        }
        FrontendCommand::SetBluetoothRadio { on } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                network::set_bluetooth_radio(on);
                std::thread::sleep(Duration::from_millis(600));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Bluetooth {
                    data: network::get_bluetooth_state(),
                }));
            });
        }
        FrontendCommand::OpenBluetoothSettings => {
            let _ = open::that("ms-settings:bluetooth");
        }
        FrontendCommand::OpenNetworkSettings => {
            let _ = open::that("ms-settings:network-wifi");
        }

        FrontendCommand::CyclePowerMode => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = system_actions::cycle_power_mode();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                    data: system_actions::get_system_state(),
                }));
            });
        }
        FrontendCommand::ToggleDarkMode => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                system_actions::toggle_dark_mode();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                    data: system_actions::get_system_state(),
                }));
            });
        }
        FrontendCommand::ToggleNightLight => system_actions::open_night_light_settings(),
        FrontendCommand::ToggleQuietMode => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                system_actions::toggle_quiet_mode();
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                    data: system_actions::get_system_state(),
                }));
            });
        }
        FrontendCommand::ToggleNotch => {
            let cfg_out = {
                let mut c = shared_cfg.lock().unwrap();
                c.notch_enabled = !c.notch_enabled;
                let _ = c.save();
                c.clone()
            };
            shell.set_notch_enabled(cfg_out.notch_enabled, proxy);
            if cfg_out.notch_enabled && !cfg_out.notch_auto_hide {
                shell.set_notch_state("peek");
            }
            shell.broadcast(&BackendEvent::ConfigUpdated { config: cfg_out });
        }
        FrontendCommand::OpenScreenshot => {
            shell.close_flyout();
            system_actions::open_screenshot();
        }
        FrontendCommand::OpenCast => system_actions::open_cast(),
        FrontendCommand::PickScreenColor => {
            shell.close_flyout();
            let p = proxy.clone();
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            std::thread::spawn(move || {
                // Brief delay so user can point at target pixel after clicking.
                std::thread::sleep(Duration::from_millis(1200));
                if let Some((hex, rgb)) = system_actions::pick_color_at_cursor() {
                    let mut stash = calendar::load_stash();
                    stash.insert(
                        0,
                        ipc::StashItem {
                            id: calendar::new_id("col"),
                            kind: "color".to_string(),
                            value: hex.clone(),
                            subtitle: rgb.clone(),
                            created_at: chrono::Local::now().format("%H:%M").to_string(),
                        },
                    );
                    stash.truncate(40);
                    calendar::save_stash(&stash);
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::ColorPicked {
                        hex: hex.clone(),
                        rgb,
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                        data: calendar::build_snapshot(&gcfg),
                    }));
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                        message: format!("Đã copy màu {hex} vào Clipboard & Stash"),
                        kind: "success".to_string(),
                    }));
                }
            });
        }
        FrontendCommand::EjectUsb { letter } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let ok = system_actions::eject_usb_drive(&letter);
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                    message: if ok {
                        format!("Đã ngắt kết nối an toàn ổ {letter}")
                    } else {
                        format!("Không thể rút ổ {letter} (đang sử dụng)")
                    },
                    kind: if ok { "success" } else { "error" }.to_string(),
                }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                    data: system_actions::get_system_state(),
                }));
            });
        }
        FrontendCommand::LockScreen => system_actions::lock_screen(),
        FrontendCommand::ShowDesktop => system_actions::show_desktop(),
        FrontendCommand::OpenWindowsSettings => {
            let _ = open::that("ms-settings:");
        }
        FrontendCommand::PowerAction { action } => {
            if *taskbar_hidden_by_us && action != "sleep" {
                taskbar_guard::restore_native_taskbar();
            }
            system_actions::power_action(&action);
        }
        FrontendCommand::ToggleNativeTaskbar { hide } => {
            if hide {
                taskbar_guard::hide_native_taskbar();
                *taskbar_hidden_by_us = true;
            } else {
                taskbar_guard::restore_native_taskbar();
                *taskbar_hidden_by_us = false;
            }
            let mut c = shared_cfg.lock().unwrap();
            c.hide_native_taskbar = hide;
            let _ = c.save();
            shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
        }
        FrontendCommand::RestoreNativeTaskbar => {
            taskbar_guard::restore_native_taskbar();
            *taskbar_hidden_by_us = false;
            let mut c = shared_cfg.lock().unwrap();
            c.hide_native_taskbar = false;
            let _ = c.save();
            shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
        }
        FrontendCommand::QuitApp => {
            if *taskbar_hidden_by_us
                || taskbar_guard::has_hidden_marker()
                || !taskbar_guard::is_native_taskbar_visible()
            {
                taskbar_guard::restore_native_taskbar();
            }
            *control_flow = ControlFlow::Exit;
        }

        FrontendCommand::RefreshCalendar => {
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
        }
        FrontendCommand::AddCalendarEvent {
            mut event,
            push_google,
        } => {
            if event.id.is_empty() {
                event.id = calendar::new_id("ev");
            }
            if event.source.is_empty() {
                event.source = "local".to_string();
            }
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            let has_tokens = calendar::load_google_tokens().is_some();

            if push_google && has_tokens {
                let p = proxy.clone();
                let ev_clone = event.clone();
                rt.spawn(async move {
                    match calendar::push_google_event(&gcfg, &ev_clone).await {
                        Ok(gid) => {
                            let mut saved = ev_clone;
                            saved.source = "google".to_string();
                            saved.google_id = Some(gid);
                            let mut list = calendar::load_events();
                            list.push(saved);
                            list.sort_by(|a, b| a.date.cmp(&b.date).then(a.time.cmp(&b.time)));
                            calendar::save_events(&list);
                            let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                                data: calendar::build_snapshot(&gcfg),
                            }));
                            let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                                message: "Đã thêm thẳng vào Google Calendar".to_string(),
                                kind: "success".to_string(),
                            }));
                        }
                        Err(e) => {
                            let mut list = calendar::load_events();
                            list.push(ev_clone);
                            calendar::save_events(&list);
                            let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                                data: calendar::build_snapshot(&gcfg),
                            }));
                            let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                                message: format!("Đã lưu local (Google lỗi: {e})"),
                                kind: "error".to_string(),
                            }));
                        }
                    }
                });
            } else {
                let mut list = calendar::load_events();
                list.push(event.clone());
                list.sort_by(|a, b| a.date.cmp(&b.date).then(a.time.cmp(&b.time)));
                calendar::save_events(&list);
                shell.broadcast(&BackendEvent::Calendar {
                    data: calendar::build_snapshot(&gcfg),
                });
                if push_google {
                    let url = calendar::build_google_calendar_template_url(&event);
                    let _ = open::that(url);
                }
            }
        }
        FrontendCommand::DeleteCalendarEvent { id } => {
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            let mut list = calendar::load_events();
            let removed_gid = list
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.google_id.clone());
            list.retain(|e| e.id != id);
            calendar::save_events(&list);
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
            if let Some(gid) = removed_gid {
                rt.spawn(async move {
                    let _ = calendar::delete_google_event(&gcfg, &gid).await;
                });
            }
        }
        FrontendCommand::ExportEventToWindowsCalendar { id } => {
            if let Some(ev) = calendar::load_events().into_iter().find(|e| e.id == id) {
                match calendar::open_event_in_windows_calendar(&ev) {
                    Ok(()) => shell.broadcast(&BackendEvent::Toast {
                        message: "Đã mở tệp .ics trong Lịch Windows".to_string(),
                        kind: "success".to_string(),
                    }),
                    Err(e) => shell.broadcast(&BackendEvent::Toast {
                        message: format!("Không xuất được .ics: {e}"),
                        kind: "error".to_string(),
                    }),
                }
            }
        }
        FrontendCommand::OpenWindowsCalendar => calendar::open_windows_calendar(),
        FrontendCommand::OpenExternalUrl { url } => {
            if url.starts_with("http://") || url.starts_with("https://") {
                let _ = open::that(url);
            }
        }
        FrontendCommand::SyncGoogleCalendar => {
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            let p = proxy.clone();
            rt.spawn(async move {
                match calendar::sync_all_external(&gcfg).await {
                    Ok(count) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                            data: calendar::build_snapshot(&gcfg),
                        }));
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: format!("Đã đồng bộ {count} sự kiện từ Google / ICS"),
                            kind: "success".to_string(),
                        }));
                    }
                    Err(e) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: format!("Đồng bộ thất bại: {e}"),
                            kind: "error".to_string(),
                        }));
                    }
                }
            });
        }
        FrontendCommand::ConnectGoogleCalendar => {
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            let p = proxy.clone();
            rt.spawn(async move {
                match calendar::connect_google_oauth(&gcfg).await {
                    Ok(_) => {
                        let _ = calendar::sync_all_external(&gcfg).await;
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Calendar {
                            data: calendar::build_snapshot(&gcfg),
                        }));
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: "Đã liên kết Google Calendar thành công!".to_string(),
                            kind: "success".to_string(),
                        }));
                    }
                    Err(e) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: e,
                            kind: "error".to_string(),
                        }));
                    }
                }
            });
        }
        FrontendCommand::DisconnectGoogleCalendar => {
            calendar::clear_google_tokens();
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã ngắt liên kết Google Calendar".to_string(),
                kind: "info".to_string(),
            });
        }
        FrontendCommand::GetLunarDate { date } => {
            if let Ok(d) = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
                use chrono::Datelike;
                let lunar = calendar::solar_to_lunar_vn(d.day(), d.month(), d.year());
                shell.send_flyout(&BackendEvent::LunarDateResult { date, lunar });
            }
        }
        FrontendCommand::AddTodo { text } => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let mut list = calendar::load_todos();
                list.insert(
                    0,
                    ipc::TodoItem {
                        id: calendar::new_id("td"),
                        text: trimmed.to_string(),
                        done: false,
                        created_at: chrono::Local::now().format("%H:%M %d/%m").to_string(),
                    },
                );
                calendar::save_todos(&list);
                let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
                shell.broadcast(&BackendEvent::Calendar {
                    data: calendar::build_snapshot(&gcfg),
                });
            }
        }
        FrontendCommand::ToggleTodo { id } => {
            let mut list = calendar::load_todos();
            if let Some(item) = list.iter_mut().find(|t| t.id == id) {
                item.done = !item.done;
            }
            calendar::save_todos(&list);
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
        }
        FrontendCommand::DeleteTodo { id } => {
            let mut list = calendar::load_todos();
            list.retain(|t| t.id != id);
            calendar::save_todos(&list);
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
        }
        FrontendCommand::AddStash {
            kind,
            value,
            subtitle,
        } => {
            let mut list = calendar::load_stash();
            list.insert(
                0,
                ipc::StashItem {
                    id: calendar::new_id("st"),
                    kind,
                    value,
                    subtitle,
                    created_at: chrono::Local::now().format("%H:%M").to_string(),
                },
            );
            list.truncate(40);
            calendar::save_stash(&list);
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
        }
        FrontendCommand::DeleteStash { id } => {
            let mut list = calendar::load_stash();
            list.retain(|s| s.id != id);
            calendar::save_stash(&list);
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
        }
        FrontendCommand::CopyToClipboard { text } => {
            clipboard_history::copy_text_to_clipboard(&text);
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã sao chép vào Clipboard".to_string(),
                kind: "info".to_string(),
            });
        }

        FrontendCommand::RefreshWallpapers => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wallpapers {
                    data: wallpaper::get_wallpaper_snapshot(true),
                }));
            });
        }
        FrontendCommand::SetWallpaper { path } => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let ok = wallpaper::set_wallpaper(&path);
                std::thread::sleep(Duration::from_millis(120));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Wallpapers {
                    data: wallpaper::get_wallpaper_snapshot(true),
                }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::System {
                    data: system_actions::get_system_state(),
                }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                    message: if ok {
                        "Đã đổi hình nền".to_string()
                    } else {
                        "Không thể đổi hình nền".to_string()
                    },
                    kind: if ok { "success" } else { "error" }.to_string(),
                }));
            });
        }
        FrontendCommand::OpenDataFolder => {
            let _ = open::that(config::app_data_dir());
        }
        FrontendCommand::OpenPersonalization => {
            let _ = open::that("ms-settings:personalization-background");
        }
        FrontendCommand::OpenWebUrl { url } => {
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = open::that(url);
            }
        }

        FrontendCommand::ReorderDock { order } => {
            let mut c = shared_cfg.lock().unwrap();
            c.dock_order = config::sanitize_dock_order(&order);
            let _ = c.save();
            shell.broadcast(&BackendEvent::ConfigUpdated { config: c.clone() });
        }

        // ==================== Live Window Preview ====================
        FrontendCommand::RequestWindowPreviews {
            app_id,
            anchor_x_ratio,
            dock_idx: req_dock_idx,
        } => {
            let show = shared_cfg.lock().map(|c| c.show_window_previews).unwrap_or(true);
            let bar_h = shared_cfg.lock().map(|c| c.bar_height).unwrap_or(40);
            if !show {
                return;
            }
            let effective_dock = if dock_idx < shell.docks.len() {
                dock_idx
            } else {
                req_dock_idx
            };
            // Drop stale hover requests if the cursor already moved away from this Dock.
            if !shell.is_cursor_in_dock(effective_dock) {
                return;
            }
            let app_opt = dock_apps_cache
                .lock()
                .ok()
                .and_then(|list| list.iter().find(|a| a.id == app_id).cloned());
            if let Some(app) = app_opt {
                if !app.running || app.windows.is_empty() {
                    return;
                }
                let card_count = app.windows.len().min(6);
                shell.show_preview(effective_dock, app.id.clone(), anchor_x_ratio, card_count, bar_h);
                preview_active_flag.store(true, Ordering::Relaxed);
                // Push placeholder list immediately so popover feels instantaneous, then thumbnails.
                let placeholder_items = app
                    .windows
                    .iter()
                    .take(6)
                    .map(|w| ipc::WindowPreviewItem {
                        hwnd: w.hwnd,
                        title: w.title.clone(),
                        active: w.active,
                        minimized: w.minimized,
                        thumb_data_uri: None,
                    })
                    .collect();
                shell.send_preview(&BackendEvent::WindowPreviews {
                    app_id: app.id.clone(),
                    app_name: app.name.clone(),
                    icon_data_uri: app.icon_data_uri.clone(),
                    items: placeholder_items,
                });
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let items = window_preview::capture_app_previews(&app.windows);
                    let _ = p.send_event(AppEvent::Backend(BackendEvent::WindowPreviews {
                        app_id: app.id,
                        app_name: app.name,
                        icon_data_uri: app.icon_data_uri,
                        items,
                    }));
                });
            }
        }
        FrontendCommand::ForceHideWindowPreviews => {
            shell.hide_preview();
            preview_active_flag.store(false, Ordering::Relaxed);
        }
        FrontendCommand::HideWindowPreviews => {
            if shell.preview_visible && !shell.is_cursor_in_preview() {
                if !shell.is_cursor_in_dock(shell.preview_dock_idx) {
                    shell.hide_preview();
                    preview_active_flag.store(false, Ordering::Relaxed);
                } else {
                    shell.preview_hide_deadline = Some(Instant::now() + Duration::from_millis(180));
                    let p = proxy.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(200));
                        let _ = p.send_event(AppEvent::PreviewHideCheck);
                    });
                }
            }
        }
        FrontendCommand::PreviewHover { hovered } => {
            shell.preview_hovered = hovered;
            if hovered {
                shell.preview_hide_deadline = None;
            } else {
                shell.preview_hide_deadline = Some(Instant::now() + Duration::from_millis(160));
                let p = proxy.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(180));
                    let _ = p.send_event(AppEvent::PreviewHideCheck);
                });
            }
        }
        FrontendCommand::FocusWindow { hwnd } => {
            shell.hide_preview();
            preview_active_flag.store(false, Ordering::Relaxed);
            apps::focus_window(hwnd);
        }

        // ==================== Pill Alerts ====================
        FrontendCommand::DismissPillAlert { id } => {
            pill_alerts::dismiss_recent_alert(&id);
            let ev = BackendEvent::PillAlertDismiss { id };
            shell.send_notch(&ev);
            shell.send_all_docks(&ev);
        }
        FrontendCommand::CopyOtp { code, alert_id } => {
            clipboard_history::copy_text_to_clipboard(&code);
            let dismiss = BackendEvent::PillAlertDismiss { id: alert_id };
            shell.send_notch(&dismiss);
            shell.send_all_docks(&dismiss);
            shell.broadcast(&BackendEvent::Toast {
                message: format!("Đã copy mã OTP: {code}"),
                kind: "success".to_string(),
            });
        }
        FrontendCommand::OpenAlertFile { path } => {
            if std::path::Path::new(&path).exists() {
                let _ = open::that(path);
            }
        }
        FrontendCommand::SaveScreenshotToStash {
            path,
            thumb_data_uri: _,
        } => {
            let mut list = calendar::load_stash();
            let file_name = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            list.insert(
                0,
                ipc::StashItem {
                    id: calendar::new_id("st"),
                    kind: "link".to_string(),
                    value: path,
                    subtitle: format!("Screenshot · {file_name}"),
                    created_at: chrono::Local::now().format("%H:%M").to_string(),
                },
            );
            list.truncate(40);
            calendar::save_stash(&list);
            let gcfg = shared_cfg.lock().unwrap().google_calendar.clone();
            shell.broadcast(&BackendEvent::Calendar {
                data: calendar::build_snapshot(&gcfg),
            });
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã lưu ảnh chụp vào Stash".to_string(),
                kind: "success".to_string(),
            });
        }
        FrontendCommand::TestPillAlert { kind } => {
            let alert = match kind.as_str() {
                "otp" => pill_alerts::make_otp_alert(
                    "Demo OTP",
                    "482910".to_string(),
                    "Mã xác thực OTP của bạn là 482910 (hiệu lực 5 phút)".to_string(),
                ),
                "screenshot" => pill_alerts::make_screenshot_alert(
                    None,
                    None,
                    "Ảnh chụp màn hình thử nghiệm 1920×1080".to_string(),
                ),
                _ => pill_alerts::classify_notification_alert(
                    "Discord",
                    "Minh Anh",
                    "Tối nay 20:00 review bản Vela v1.0 nhé!",
                ),
            };
            pill_alerts::record_alert(&alert);
            let ev = BackendEvent::PillAlert { alert };
            shell.send_notch(&ev);
            shell.send_all_docks(&ev);
            shell.send_notch(&BackendEvent::PillAlertsHistory {
                items: pill_alerts::get_recent_alerts(),
            });
        }

        // ==================== Clipboard History ====================
        FrontendCommand::RefreshClipboard => {
            let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
            shell.send_flyout(&BackendEvent::ClipboardHistory {
                items: clipboard_history::load_history(),
                enabled,
            });
        }
        FrontendCommand::CopyClipboardItem { id } => {
            let ok = clipboard_history::copy_item_by_id(&id);
            shell.broadcast(&BackendEvent::Toast {
                message: if ok {
                    "Đã sao chép từ lịch sử Clipboard".to_string()
                } else {
                    "Không thể sao chép mục này".to_string()
                },
                kind: if ok { "success" } else { "error" }.to_string(),
            });
        }
        FrontendCommand::TogglePinClipboardItem { id } => {
            let items = clipboard_history::toggle_pin(&id);
            let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
            shell.send_flyout(&BackendEvent::ClipboardHistory { items, enabled });
        }
        FrontendCommand::DeleteClipboardItem { id } => {
            let items = clipboard_history::delete_item(&id);
            let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
            shell.send_flyout(&BackendEvent::ClipboardHistory { items, enabled });
        }
        FrontendCommand::ClearClipboardHistory => {
            let items = clipboard_history::clear_unpinned();
            let enabled = shared_cfg.lock().map(|c| c.remember_clipboard).unwrap_or(true);
            shell.send_flyout(&BackendEvent::ClipboardHistory { items, enabled });
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã xóa các mục Clipboard chưa ghim".to_string(),
                kind: "info".to_string(),
            });
        }
        FrontendCommand::OpenClipboardImage { path } => {
            if std::path::Path::new(&path).exists() {
                let _ = open::that(path);
            }
        }

        // ==================== Theme Store ====================
        FrontendCommand::RefreshThemeStore => {
            let active_id = shared_cfg.lock().map(|c| c.active_theme_id.clone()).unwrap_or_default();
            let packs = themes::list_theme_packs();
            let active_pack = packs.iter().find(|p| p.id == active_id).cloned();
            shell.send_flyout(&BackendEvent::ThemeStore {
                active_id,
                active_pack,
                packs,
            });
        }
        FrontendCommand::ApplyThemePack { id } | FrontendCommand::InstallThemePack { id } => {
            if let Some(pack) = themes::find_theme_pack(&id) {
                let mut c = shared_cfg.lock().unwrap();
                c.active_theme_id = pack.id.clone();
                c.theme = pack.base_theme.clone();
                c.glass_style = pack.glass_style.clone();
                c.glass_tint = pack.glass_tint;
                c.accent_color = pack.accent_color.clone();
                c.sanitize();
                let _ = c.save();
                shell.apply_flyout_backdrop(&c.glass_style, &c.theme);
                let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
                drop(c);
                shell.broadcast(&BackendEvent::ActiveTheme { pack: Some(pack.clone()) });
                shell.broadcast(&cfg_ev);
                let packs = themes::list_theme_packs();
                shell.send_flyout(&BackendEvent::ThemeStore {
                    active_id: pack.id.clone(),
                    active_pack: Some(pack.clone()),
                    packs,
                });
                shell.broadcast(&BackendEvent::Toast {
                    message: format!("Đã áp dụng giao diện {}", pack.name),
                    kind: "success".to_string(),
                });
            }
        }
        FrontendCommand::UninstallThemePack { id } => {
            match themes::delete_custom_theme(&id) {
                Ok(()) => {
                    let mut cleared = false;
                    {
                        let mut c = shared_cfg.lock().unwrap();
                        if c.active_theme_id == id {
                            c.active_theme_id.clear();
                            let _ = c.save();
                            cleared = true;
                        }
                    }
                    if cleared {
                        let c = shared_cfg.lock().unwrap().clone();
                        shell.broadcast(&BackendEvent::ActiveTheme { pack: None });
                        shell.broadcast(&BackendEvent::ConfigUpdated { config: c });
                    }
                    let active_id = shared_cfg.lock().map(|c| c.active_theme_id.clone()).unwrap_or_default();
                    let packs = themes::list_theme_packs();
                    let active_pack = packs.iter().find(|p| p.id == active_id).cloned();
                    shell.send_flyout(&BackendEvent::ThemeStore {
                        active_id,
                        active_pack,
                        packs,
                    });
                    shell.broadcast(&BackendEvent::Toast {
                        message: "Đã gỡ giao diện tùy chỉnh".to_string(),
                        kind: "info".to_string(),
                    });
                }
                Err(e) => {
                    shell.broadcast(&BackendEvent::Toast {
                        message: e,
                        kind: "error".to_string(),
                    });
                }
            }
        }
        FrontendCommand::SaveCustomTheme { pack } => {
            match themes::save_custom_theme(pack) {
                Ok(saved) => {
                    let mut c = shared_cfg.lock().unwrap();
                    c.active_theme_id = saved.id.clone();
                    c.theme = saved.base_theme.clone();
                    c.glass_style = saved.glass_style.clone();
                    c.glass_tint = saved.glass_tint;
                    c.accent_color = saved.accent_color.clone();
                    c.sanitize();
                    let _ = c.save();
                    shell.apply_flyout_backdrop(&c.glass_style, &c.theme);
                    let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
                    drop(c);
                    shell.broadcast(&BackendEvent::ActiveTheme { pack: Some(saved.clone()) });
                    shell.broadcast(&cfg_ev);
                    let packs = themes::list_theme_packs();
                    shell.send_flyout(&BackendEvent::ThemeStore {
                        active_id: saved.id.clone(),
                        active_pack: Some(saved.clone()),
                        packs,
                    });
                    shell.broadcast(&BackendEvent::Toast {
                        message: format!("Đã lưu & áp dụng {}", saved.name),
                        kind: "success".to_string(),
                    });
                }
                Err(e) => {
                    shell.broadcast(&BackendEvent::Toast {
                        message: e,
                        kind: "error".to_string(),
                    });
                }
            }
        }
        FrontendCommand::ImportThemeJson { json } => {
            match themes::import_theme_json(&json) {
                Ok(saved) => {
                    let active_id = shared_cfg.lock().map(|c| c.active_theme_id.clone()).unwrap_or_default();
                    let packs = themes::list_theme_packs();
                    let active_pack = packs.iter().find(|p| p.id == active_id).cloned();
                    shell.send_flyout(&BackendEvent::ThemeStore {
                        active_id,
                        active_pack,
                        packs,
                    });
                    shell.broadcast(&BackendEvent::Toast {
                        message: format!("Đã nhập giao diện {}", saved.name),
                        kind: "success".to_string(),
                    });
                }
                Err(e) => {
                    shell.broadcast(&BackendEvent::Toast {
                        message: e,
                        kind: "error".to_string(),
                    });
                }
            }
        }
        FrontendCommand::ImportThemeCatalogUrl { url } => {
            let p = proxy.clone();
            let active_id = shared_cfg.lock().map(|c| c.active_theme_id.clone()).unwrap_or_default();
            rt.spawn(async move {
                match themes::import_catalog_url(&url).await {
                    Ok(saved) => {
                        let packs = themes::list_theme_packs();
                        let active_pack = packs.iter().find(|x| x.id == active_id).cloned();
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::ThemeStore {
                            active_id,
                            active_pack,
                            packs,
                        }));
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: format!("Đã tải {} giao diện từ catalog", saved.len()),
                            kind: "success".to_string(),
                        }));
                    }
                    Err(e) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: e,
                            kind: "error".to_string(),
                        }));
                    }
                }
            });
        }
        FrontendCommand::ExportThemeJson { id } => {
            if let Some(json) = themes::export_theme_json(&id) {
                clipboard_history::copy_text_to_clipboard(&json);
                shell.broadcast(&BackendEvent::Toast {
                    message: "Đã copy JSON giao diện vào Clipboard".to_string(),
                    kind: "success".to_string(),
                });
            }
        }
        FrontendCommand::OpenThemesFolder => {
            let _ = open::that(themes::themes_dir());
        }

        FrontendCommand::RefreshPeripherals => {
            let _ = peripherals_tx.send(());
        }
        FrontendCommand::RefreshAiLimits { include_cli } => {
            let _ = ai_limits_tx.send(include_cli);
        }
        FrontendCommand::AddAiCustomSource { source } => {
            let trimmed = source.trim().to_string();
            if !trimmed.is_empty() {
                let mut c = shared_cfg.lock().unwrap();
                if !c.ai_custom_sources.contains(&trimmed) {
                    c.ai_custom_sources.push(trimmed);
                    c.sanitize();
                    let _ = c.save();
                }
                let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
                drop(c);
                shell.broadcast(&cfg_ev);
                let _ = ai_limits_tx.send(true);
                shell.broadcast(&BackendEvent::Toast {
                    message: "Đã thêm nguồn hạn mức AI".to_string(),
                    kind: "success".to_string(),
                });
            }
        }
        FrontendCommand::RemoveAiCustomSource { source } => {
            let mut c = shared_cfg.lock().unwrap();
            c.ai_custom_sources.retain(|s| s != &source);
            let _ = c.save();
            let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
            drop(c);
            shell.broadcast(&cfg_ev);
            let _ = ai_limits_tx.send(false);
        }
        FrontendCommand::ImportAiQuotaJson { json } => {
            match ai_limits::save_imported_quota_json(&json) {
                Ok(n) => {
                    let _ = ai_limits_tx.send(false);
                    shell.broadcast(&BackendEvent::Toast {
                        message: format!("Đã nhập {n} tài khoản hạn mức AI"),
                        kind: "success".to_string(),
                    });
                }
                Err(e) => {
                    shell.broadcast(&BackendEvent::Toast {
                        message: e,
                        kind: "error".to_string(),
                    });
                }
            }
        }
        FrontendCommand::InstallClaudeStatusHook => {
            let cmd = ai_limits::claude_status_hook_snippet();
            clipboard_history::copy_text_to_clipboard(&cmd);
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã copy lệnh Status Line Claude Code vào Clipboard!".to_string(),
                kind: "success".to_string(),
            });
        }
        FrontendCommand::RefreshWeather => {
            let _ = weather_tx.send(());
        }
        FrontendCommand::RefreshGitHub => {
            let _ = github_tx.send(());
        }
        FrontendCommand::RefreshScreenTime => {
            let _ = screen_time_tx.send(screen_time::ScreenTimeCmd::Refresh);
        }
        FrontendCommand::ResetScreenTimeToday => {
            let _ = screen_time_tx.send(screen_time::ScreenTimeCmd::ResetToday);
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã đặt lại thống kê Screen Time hôm nay".to_string(),
                kind: "info".to_string(),
            });
        }
        FrontendCommand::TogglePinTrayApp { exe_key } => {
            let norm = tray_apps::normalize_tray_exe_key(&exe_key);
            if !norm.is_empty() {
                let mut c = shared_cfg.lock().unwrap();
                let msg = if let Some(pos) = c.pinned_tray_apps.iter().position(|x| x == &norm) {
                    c.pinned_tray_apps.remove(pos);
                    "Đã bỏ ghim icon khay khỏi Dock"
                } else {
                    c.pinned_tray_apps.push(norm);
                    c.pinned_tray_apps = config::sanitize_tray_exe_list(&c.pinned_tray_apps);
                    "Đã ghim icon khay lên Dock"
                };
                let _ = c.save();
                let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
                drop(c);
                shell.broadcast(&cfg_ev);
                shell.broadcast(&BackendEvent::Toast {
                    message: msg.to_string(),
                    kind: "success".to_string(),
                });
            }
        }
        FrontendCommand::SetPeripheralOverride {
            device_id,
            name,
            icon,
        } => {
            let mut c = shared_cfg.lock().unwrap();
            let clean_name: String = name.trim().chars().take(48).collect();
            let clean_icon = config::sanitize_peripheral_icon(&icon);
            if clean_name.is_empty() && clean_icon.is_empty() {
                c.peripheral_overrides.remove(device_id.trim());
            } else {
                c.peripheral_overrides.insert(
                    device_id.trim().to_string(),
                    config::PeripheralOverride {
                        name: clean_name,
                        icon: clean_icon,
                    },
                );
            }
            c.sanitize();
            let _ = c.save();
            let ov = c.peripheral_overrides.clone();
            let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
            drop(c);
            let snap = peripherals::apply_overrides_to_cached(&ov);
            shell.broadcast(&BackendEvent::Peripherals { data: snap });
            shell.broadcast(&cfg_ev);
            let _ = peripherals_tx.send(());
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã lưu tên & icon thiết bị".to_string(),
                kind: "success".to_string(),
            });
        }
        FrontendCommand::ClearPeripheralOverride { device_id } => {
            let mut c = shared_cfg.lock().unwrap();
            c.peripheral_overrides.remove(device_id.trim());
            let _ = c.save();
            let cfg_ev = BackendEvent::ConfigUpdated { config: c.clone() };
            drop(c);
            shell.broadcast(&cfg_ev);
            let _ = peripherals_tx.send(());
            shell.broadcast(&BackendEvent::Toast {
                message: "Đã khôi phục tên & icon gốc của thiết bị".to_string(),
                kind: "info".to_string(),
            });
        }
        FrontendCommand::CheckForUpdates => {
            let repo = shared_cfg.lock().map(|c| c.update_repo.clone()).unwrap_or_default();
            let p = proxy.clone();
            let rt_c = rt.clone();
            std::thread::spawn(move || {
                let st = rt_c.block_on(updater::check_latest_release(&repo));
                let msg = match st.state.as_str() {
                    "available" => format!("Đã có bản mới v{}!", st.latest_version),
                    "up_to_date" => format!("Bạn đang dùng bản mới nhất (v{})", st.current_version),
                    _ => format!("Không kiểm tra được bản mới: {}", st.error.as_deref().unwrap_or("lỗi mạng")),
                };
                let kind = if st.state == "error" { "error" } else { "success" };
                let _ = p.send_event(AppEvent::Backend(BackendEvent::UpdateStatus { data: st }));
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                    message: msg,
                    kind: kind.to_string(),
                }));
            });
        }
        FrontendCommand::InstallUpdate => {
            let cur = updater::latest_status();
            if cur.download_url.is_empty() {
                if !cur.release_url.is_empty() {
                    let _ = open::that(&cur.release_url);
                }
                return;
            }
            let p = proxy.clone();
            let rt_c = rt.clone();
            let should_restore = *taskbar_hidden_by_us
                || taskbar_guard::has_hidden_marker()
                || !taskbar_guard::is_native_taskbar_visible();
            if should_restore {
                taskbar_guard::restore_native_taskbar();
            }
            std::thread::spawn(move || {
                match rt_c.block_on(updater::download_and_launch_update(&cur.download_url, &cur.asset_name)) {
                    Ok(msg) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: msg,
                            kind: "success".to_string(),
                        }));
                        std::thread::sleep(Duration::from_millis(600));
                        std::process::exit(0);
                    }
                    Err(e) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: format!("Lỗi tải bản cập nhật: {e}"),
                            kind: "error".to_string(),
                        }));
                    }
                }
            });
        }
        FrontendCommand::ToggleBluetoothDevice {
            address,
            name,
            is_audio,
            connect,
        } => {
            let p = proxy.clone();
            let ptx = peripherals_tx.clone();
            std::thread::spawn(move || {
                match peripherals::toggle_bluetooth_device(&address, &name, is_audio, connect) {
                    Ok(msg) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: msg,
                            kind: "success".to_string(),
                        }));
                    }
                    Err(msg) => {
                        let _ = p.send_event(AppEvent::Backend(BackendEvent::Toast {
                            message: msg,
                            kind: "error".to_string(),
                        }));
                    }
                }
                std::thread::sleep(Duration::from_millis(650));
                let _ = ptx.send(());
                let _ = p.send_event(AppEvent::Backend(BackendEvent::Bluetooth {
                    data: network::get_bluetooth_state(),
                }));
            });
        }

        FrontendCommand::UpdateConfig { mut config } => {
            config.sanitize();
            let prev_hide = *taskbar_hidden_by_us;
            let prev_cfg = shared_cfg.lock().unwrap().clone();
            let prev_mode = prev_cfg.multi_monitor_mode.clone();
            let weather_changed = prev_cfg.weather_city != config.weather_city
                || prev_cfg.weather_unit != config.weather_unit
                || (!prev_cfg.show_weather_on_dock && config.show_weather_on_dock);
            let github_changed = prev_cfg.github_username != config.github_username
                || prev_cfg.github_token != config.github_token
                || (!prev_cfg.show_github_on_dock && config.show_github_on_dock);
            let st_changed = prev_cfg.screen_time_enabled != config.screen_time_enabled;
            let new_hide = config.hide_native_taskbar;
            if new_hide != prev_hide || (new_hide && prev_mode != config.multi_monitor_mode) {
                if new_hide {
                    taskbar_guard::hide_native_taskbar_with_secondary(
                        config.multi_monitor_mode == "all",
                    );
                } else {
                    taskbar_guard::restore_native_taskbar();
                }
                *taskbar_hidden_by_us = new_hide;
            }
            if config.notch_enabled != prev_cfg.notch_enabled {
                shell.set_notch_enabled(config.notch_enabled, proxy);
            }
            if config.notch_enabled && !config.notch_auto_hide && shell.notch_state == "hidden" {
                shell.set_notch_state("peek");
            }
            if config.start_with_windows != prev_cfg.start_with_windows {
                system_actions::set_start_with_windows(config.start_with_windows);
            }
            shell.set_dock_bar_height(config.bar_height);
            shell.set_dock_position(&config.dock_position);
            shell.apply_dock_layout_config(&config);
            system_actions::sync_win_key_hook(config.intercept_win_key, config.intercept_win_v);
            shell.sync_multi_monitor(target, proxy, &config);
            shell.apply_flyout_backdrop(&config.glass_style, &config.theme);
            if !config.hide_native_taskbar {
                taskbar_guard::apply_native_taskbar_style(&config.native_taskbar_style);
            }
            let _ = config.save();
            *shared_cfg.lock().unwrap() = config.clone();
            if weather_changed {
                let _ = weather_tx.send(());
            }
            if github_changed {
                let _ = github_tx.send(());
            }
            if st_changed {
                let _ = screen_time_tx.send(screen_time::ScreenTimeCmd::Refresh);
            }
            let active_pack = if config.active_theme_id.is_empty() {
                None
            } else {
                themes::find_theme_pack(&config.active_theme_id)
            };
            shell.broadcast(&BackendEvent::ActiveTheme { pack: active_pack });
            shell.broadcast(&BackendEvent::ConfigUpdated { config });
        }
    }
}
