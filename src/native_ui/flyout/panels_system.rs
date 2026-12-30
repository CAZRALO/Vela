use crate::native_ui::d2d::D2DContext;
use crate::native_ui::flyout::state::{EditTarget, FlyoutAction, FlyoutState, SliderKind};
use crate::native_ui::theme::ThemePalette;
use crate::native_ui::ui_kit::{
    draw_bitmap_contain, draw_bitmap_rounded_cover, draw_button, draw_card, draw_icon,
    draw_icon_button, draw_pill_badge, draw_pill_slider, draw_round_rect, draw_slider,
    draw_sparkline, draw_text, draw_toggle_switch, fill_ellipse, fill_round_rect, fmt_cpu_freq,
    fmt_speed, UiRect,
};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};

fn is_hov(hover: Option<(f32, f32)>, r: UiRect) -> bool {
    hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
}

pub fn draw_header(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    w: f32,
    pal: &ThemePalette,
    hover: Option<(f32, f32)>,
    glyph: &str,
    title: &str,
    back_to_qs: bool,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) -> f32 {
    let hdr = UiRect::new(0.0, 0.0, w, 48.0);
    hits.push((hdr, FlyoutAction::DragHeader));

    let x = if back_to_qs {
        let br = UiRect::new(14.0, 10.0, 32.0, 32.0);
        draw_icon_button(rt, d2d, br, "\u{E72B}", pal, is_hov(hover, br), false);
        hits.push((br, FlyoutAction::SetSubPanel(None)));
        52.0
    } else {
        draw_icon(rt, d2d, glyph, UiRect::new(16.0, 12.0, 22.0, 26.0), 15.0, pal.accent);
        44.0
    };
    draw_text(
        rt,
        d2d,
        title,
        UiRect::new(x, 10.0, w - x - 48.0, 30.0),
        15.0,
        600,
        pal.text_primary,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
    56.0
}

pub fn render_quick_settings(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    match st.sub_panel.as_deref() {
        Some("wifi") => return render_wifi_sub(rt, d2d, st, w, h, pal, hits),
        Some("bluetooth") => return render_bt_sub(rt, d2d, st, w, h, pal, hits),
        Some("audio") => return render_audio_sub(rt, d2d, st, w, h, pal, hits),
        Some("monitors") => return render_monitors_sub(rt, d2d, st, w, h, pal, hits),
        _ => {}
    }

    let pad = 16.0;
    let inner_w = w - pad * 2.0;
    let mut y = 16.0 - st.scroll_y;

    // Thin top drag zone (no cluttered title header like Smooth Image 4)
    hits.push((UiRect::new(0.0, 0.0, w, 16.0), FlyoutAction::DragHeader));

    // 2x2 Primary wide tiles: Wi-Fi, Bluetooth, Sound, Power
    let gap = 8.0;
    let tw = (inner_w - gap) * 0.5;
    let th = 62.0;
    let wifi_sub = st
        .wifi
        .connected_ssid
        .as_deref()
        .unwrap_or(if st.wifi.radio_on { "Đang bật" } else { "Đã tắt" });
    let bt_conn = st.bt.devices.iter().find(|d| d.connected).map(|d| d.name.as_str());
    let bt_sub = bt_conn.unwrap_or(if st.bt.radio_on { "Bật" } else { "Tắt" });
    let sys = st.system.as_ref();
    let power_sub = sys
        .map(|s| match s.power_mode.as_str() {
            "efficiency" | "best_power_efficiency" => "Tiết kiệm",
            "performance" | "best_performance" => "Hiệu năng",
            _ => "Cân bằng",
        })
        .unwrap_or("Cân bằng");

    let tiles = [
        (
            "Wi-Fi",
            wifi_sub,
            if st.wifi.radio_on { "\u{E701}" } else { "\u{EB5E}" },
            st.wifi.radio_on,
            FlyoutAction::ToggleWifi,
            Some(FlyoutAction::SetSubPanel(Some("wifi".into()))),
        ),
        (
            "Bluetooth",
            bt_sub,
            "\u{E702}",
            st.bt.radio_on,
            FlyoutAction::ToggleBt,
            Some(FlyoutAction::SetSubPanel(Some("bluetooth".into()))),
        ),
        (
            "Âm thanh",
            st.audio.default_device_name.as_str(),
            if st.audio.master_muted { "\u{E74F}" } else { "\u{E767}" },
            !st.audio.master_muted,
            FlyoutAction::ToggleMasterMute,
            Some(FlyoutAction::SetSubPanel(Some("audio".into()))),
        ),
        (
            "Nguồn điện",
            power_sub,
            "\u{EC4A}",
            false,
            FlyoutAction::CyclePowerMode,
            None,
        ),
    ];

    for (i, (title, sub, ic, active, act, more_act)) in tiles.into_iter().enumerate() {
        let r = i / 2;
        let c = i % 2;
        let rc = UiRect::new(pad + c as f32 * (tw + gap), y + r as f32 * (th + gap), tw, th);
        let hov = is_hov(hover, rc);
        let tile_bg = if active {
            pal.accent.with_alpha(if hov { 0.30 } else { 0.24 })
        } else if hov {
            pal.card_surface_hover
        } else {
            pal.card_surface
        };
        fill_round_rect(rt, rc, 17.0, tile_bg);

        let badge_cx = rc.x + 11.0 + 18.0;
        let badge_cy = rc.y + rc.h * 0.5;
        fill_ellipse(
            rt,
            badge_cx,
            badge_cy,
            18.0,
            if active { pal.accent } else { pal.control_subtle },
        );
        draw_icon(
            rt,
            d2d,
            ic,
            UiRect::new(badge_cx - 18.0, badge_cy - 18.0, 36.0, 36.0),
            16.0,
            if active { pal.on_accent } else { pal.text_primary },
        );

        let right_cut = if more_act.is_some() { 26.0 } else { 10.0 };
        draw_text(
            rt,
            d2d,
            title,
            UiRect::new(rc.x + 56.0, rc.y + 13.0, rc.w - 56.0 - right_cut, 18.0),
            13.0,
            600,
            pal.text_primary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        draw_text(
            rt,
            d2d,
            sub,
            UiRect::new(rc.x + 56.0, rc.y + 32.0, rc.w - 56.0 - right_cut, 16.0),
            11.5,
            400,
            pal.text_secondary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        hits.push((rc, act));
        if let Some(mact) = more_act {
            let mrc = UiRect::new(rc.x + rc.w - 28.0, rc.y + 4.0, 24.0, rc.h - 8.0);
            draw_icon(rt, d2d, "\u{E76C}", mrc, 11.0, pal.text_secondary);
            hits.push((mrc, mact));
        }
    }
    y += th * 2.0 + gap + 12.0;

    // Thick pill sliders: Brightness & Volume (Smooth Image 4)
    let bri_pct = st.monitors.first().map(|m| m.brightness).unwrap_or(80);
    let bri_sl = UiRect::new(pad, y, inner_w - 44.0, 38.0);
    draw_pill_slider(rt, d2d, bri_sl, bri_pct as f32 / 100.0, Some("\u{E706}"), pal, is_hov(hover, bri_sl));
    let bri_kind = if st.monitors.len() > 1 {
        SliderKind::AllBri
    } else {
        SliderKind::MonitorBri(0)
    };
    hits.push((bri_sl, FlyoutAction::Slider(bri_kind, bri_sl)));
    let m_btn = UiRect::new(pad + inner_w - 38.0, y, 38.0, 38.0);
    draw_icon_button(rt, d2d, m_btn, "\u{E76C}", pal, is_hov(hover, m_btn), false);
    hits.push((m_btn, FlyoutAction::SetSubPanel(Some("monitors".into()))));
    y += 48.0;

    let vol_sl = UiRect::new(pad, y, inner_w - 44.0, 38.0);
    let vol_frac = if st.audio.master_muted {
        0.0
    } else {
        st.audio.master_volume as f32 / 100.0
    };
    let vol_ic = if st.audio.master_muted { "\u{E74F}" } else { "\u{E767}" };
    draw_pill_slider(rt, d2d, vol_sl, vol_frac, Some(vol_ic), pal, is_hov(hover, vol_sl));
    hits.push((vol_sl, FlyoutAction::Slider(SliderKind::MasterVol, vol_sl)));
    let a_btn = UiRect::new(pad + inner_w - 38.0, y, 38.0, 38.0);
    draw_icon_button(rt, d2d, a_btn, "\u{E70D}", pal, is_hov(hover, a_btn), false);
    hits.push((a_btn, FlyoutAction::SetSubPanel(Some("audio".into()))));
    y += 50.0;

    // 4x2 Shortcut Tiles: active = solid accent pill + on_accent ink (Smooth Image 4)
    let dark_on = sys.map(|s| s.dark_mode).unwrap_or(pal.is_dark);
    let quiet_on = sys.map(|s| s.quiet_mode).unwrap_or(false);
    let night_on = sys.map(|s| s.night_light).unwrap_or(false);
    let usb_letter = sys.and_then(|s| s.usb_drives.first().map(|u| u.letter.clone()));
    let acts = [
        ("Yên tĩnh", "\u{EA8F}", quiet_on, FlyoutAction::ToggleQuietMode),
        ("Notch", "\u{F272}", st.cfg.notch_enabled, FlyoutAction::ToggleNotch),
        (if dark_on { "Tối" } else { "Sáng" }, "\u{E771}", dark_on, FlyoutAction::ToggleDarkMode),
        ("Chụp MH", "\u{E8B9}", false, FlyoutAction::OpenScreenshot),
        ("Chọn màu", "\u{EF3C}", false, FlyoutAction::PickScreenColor),
        ("Ánh sáng đêm", "\u{F08C}", night_on, FlyoutAction::ToggleNightLight),
        ("Truyền", "\u{EC15}", false, FlyoutAction::OpenCast),
        (
            usb_letter.as_deref().map(|_| "Tháo USB").unwrap_or("Không USB"),
            "\u{E88E}",
            usb_letter.is_some(),
            usb_letter.map(FlyoutAction::EjectUsb).unwrap_or(FlyoutAction::RefreshAudio),
        ),
    ];

    let cw = (inner_w - gap * 3.0) / 4.0;
    let ch = 64.0;
    for (i, (lbl, ic, on, act)) in acts.into_iter().enumerate() {
        let r = i / 4;
        let c = i % 4;
        let rc = UiRect::new(pad + c as f32 * (cw + gap), y + r as f32 * (ch + gap), cw, ch);
        let bg = if on {
            pal.accent
        } else if is_hov(hover, rc) {
            pal.card_surface_hover
        } else {
            pal.card_surface
        };
        fill_round_rect(rt, rc, 15.0, bg);
        draw_icon(
            rt,
            d2d,
            ic,
            UiRect::new(rc.x, rc.y + 9.0, rc.w, 24.0),
            16.5,
            if on { pal.on_accent } else { pal.text_primary },
        );
        draw_text(
            rt,
            d2d,
            lbl,
            UiRect::new(rc.x + 2.0, rc.y + 37.0, rc.w - 4.0, 16.0),
            10.5,
            if on { 600 } else { 400 },
            if on { pal.on_accent } else { pal.text_secondary },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        hits.push((rc, act));
    }
    y += ch * 2.0 + gap + 12.0;

    // Background tray apps grid (Smooth "Chạy nền" + "Ghim biểu tượng")
    if !st.bg_apps.is_empty() {
        draw_text(
            rt,
            d2d,
            "Chạy nền",
            UiRect::new(pad + 4.0, y, 140.0, 26.0),
            12.5,
            600,
            pal.text_secondary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        let pin_btn = UiRect::new(w - pad - 122.0, y, 122.0, 26.0);
        draw_button(rt, d2d, pin_btn, "Ghim biểu tượng", pal, false, is_hov(hover, pin_btn));
        hits.push((pin_btn, FlyoutAction::OpenTrayApps));
        y += 30.0;

        let cols = 8;
        let cell_w = inner_w / cols as f32;
        let max_show = st.bg_apps.len().min(16);
        let apps_slice: Vec<_> = st.bg_apps.iter().take(max_show).cloned().collect();
        for (i, app) in apps_slice.iter().enumerate() {
            let r = i / cols;
            let c = i % cols;
            let crc = UiRect::new(pad + c as f32 * cell_w + (cell_w - 34.0) * 0.5, y + r as f32 * 40.0, 34.0, 34.0);
            if is_hov(hover, crc) {
                fill_round_rect(rt, crc, 10.0, pal.glow);
            }
            let ic_rc = UiRect::new(crc.x + 6.0, crc.y + 6.0, 22.0, 22.0);
            let mut drew = false;
            if let Some(uri) = app.icon_data_uri.as_deref() {
                if let Some((bmp, iw_f, ih_f)) = st.img_cache.get_or_create_bitmap(uri, rt, st.rt_gen) {
                    draw_bitmap_contain(rt, &bmp, iw_f, ih_f, ic_rc, 1.0);
                    drew = true;
                }
            }
            if !drew {
                draw_icon(rt, d2d, "\u{E71D}", ic_rc, 14.0, pal.text_secondary);
            }
            hits.push((crc, FlyoutAction::OpenBgApp(app.exe_path.clone(), app.pid)));
        }
        let rows = (max_show + cols - 1) / cols;
        y += rows as f32 * 40.0 + 8.0;
    }

    // Clean 36px footer pinned near bottom when content fits
    let foot_y = y.max(h - 48.0);
    if let Some(s) = sys {
        if s.battery.present {
            draw_icon(rt, d2d, if s.battery.charging { "\u{E83E}" } else { "\u{E83F}" }, UiRect::new(pad, foot_y, 22.0, 34.0), 16.0, pal.text_primary);
            draw_text(
                rt,
                d2d,
                &format!("{}%", s.battery.pct),
                UiRect::new(pad + 26.0, foot_y, 120.0, 34.0),
                12.5,
                400,
                pal.text_secondary,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
            );
        }
    }
    let b_pwr = UiRect::new(w - pad - 34.0, foot_y, 34.0, 34.0);
    let b_set = UiRect::new(b_pwr.x - 36.0, foot_y, 34.0, 34.0);
    let b_lck = UiRect::new(b_set.x - 36.0, foot_y, 34.0, 34.0);
    draw_icon_button(rt, d2d, b_lck, "\u{E72E}", pal, is_hov(hover, b_lck), false);
    draw_icon_button(rt, d2d, b_set, "\u{E713}", pal, is_hov(hover, b_set), false);
    draw_icon_button(rt, d2d, b_pwr, "\u{E7E8}", pal, is_hov(hover, b_pwr), false);
    hits.push((b_lck, FlyoutAction::LockScreen));
    hits.push((b_set, FlyoutAction::OpenSettings));
    hits.push((b_pwr, FlyoutAction::PowerSleep));

    st.max_scroll = (foot_y + 42.0 + st.scroll_y - h).max(0.0);
}

fn render_wifi_sub(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E701}", "Wi-Fi", true, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let sw_rc = UiRect::new(pad, y, inner_w, 40.0);
    draw_card(rt, sw_rc, 10.0, pal, false);
    draw_text(
        rt,
        d2d,
        "Bật Wi-Fi",
        UiRect::new(pad + 12.0, y, 160.0, 40.0),
        12.5,
        600,
        pal.text_primary,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
    let tog_rc = UiRect::new(w - pad - 54.0, y + 9.0, 42.0, 22.0);
    draw_toggle_switch(rt, tog_rc, st.wifi.radio_on, pal);
    hits.push((sw_rc, FlyoutAction::ToggleWifi));
    y += 48.0;

    let b_scan = UiRect::new(pad, y, 110.0, 28.0);
    let b_set = UiRect::new(w - pad - 110.0, y, 110.0, 28.0);
    draw_button(rt, d2d, b_scan, "Quét mạng", pal, false, is_hov(hover, b_scan));
    draw_button(rt, d2d, b_set, "Cài đặt", pal, false, is_hov(hover, b_set));
    hits.push((b_scan, FlyoutAction::ScanWifi));
    hits.push((b_set, FlyoutAction::OpenNetworkSettings));
    y += 38.0;

    if let Some(ssid) = st.wifi_pw_ssid.clone() {
        let box_rc = UiRect::new(pad, y, inner_w, 78.0);
        draw_card(rt, box_rc, 10.0, pal, false);
        draw_text(
            rt,
            d2d,
            &format!("Mật khẩu cho {ssid}"),
            UiRect::new(pad + 10.0, y + 6.0, inner_w - 20.0, 18.0),
            11.0,
            600,
            pal.text_primary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        let inp_rc = UiRect::new(pad + 10.0, y + 28.0, inner_w - 92.0, 28.0);
        fill_round_rect(rt, inp_rc, 6.0, pal.control_subtle);
        draw_round_rect(rt, inp_rc, 6.0, pal.accent.with_alpha(0.6), 1.0);
        let masked: String = if matches!(st.edit_target, Some(EditTarget::WifiPassword(_))) {
            "•".repeat(st.edit_text.chars().count())
        } else {
            "Bấm để nhập mật khẩu...".into()
        };
        draw_text(
            rt,
            d2d,
            &masked,
            UiRect::new(inp_rc.x + 8.0, inp_rc.y, inp_rc.w - 16.0, inp_rc.h),
            11.5,
            400,
            pal.text_secondary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        hits.push((
            inp_rc,
            FlyoutAction::StartEdit(EditTarget::WifiPassword(ssid.clone()), inp_rc, String::new(), true),
        ));
        let ok_btn = UiRect::new(inp_rc.x + inp_rc.w + 6.0, y + 28.0, 66.0, 28.0);
        draw_button(rt, d2d, ok_btn, "Kết nối", pal, true, is_hov(hover, ok_btn));
        hits.push((ok_btn, FlyoutAction::SubmitWifiPw(ssid)));
        y += 88.0;
    }

    for net in &st.wifi.networks {
        let rc = UiRect::new(pad, y, inner_w, 46.0);
        draw_card(rt, rc, 10.0, pal, is_hov(hover, rc));
        draw_icon(
            rt,
            d2d,
            "\u{E701}",
            UiRect::new(pad + 10.0, y, 22.0, 46.0),
            14.0,
            if net.connected { pal.accent } else { pal.text_secondary },
        );
        draw_text(
            rt,
            d2d,
            &net.ssid,
            UiRect::new(pad + 38.0, y + 6.0, inner_w - 130.0, 18.0),
            12.0,
            600,
            pal.text_primary,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        let sub = format!(
            "{}%{}",
            net.signal,
            if net.connected {
                " · Đã kết nối"
            } else if net.secured {
                " · Bảo mật"
            } else {
                ""
            }
        );
        draw_text(
            rt,
            d2d,
            &sub,
            UiRect::new(pad + 38.0, y + 24.0, inner_w - 130.0, 16.0),
            10.0,
            400,
            pal.text_muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        let btn = UiRect::new(w - pad - 82.0, y + 10.0, 72.0, 26.0);
        draw_button(
            rt,
            d2d,
            btn,
            if net.connected { "Ngắt" } else { "Kết nối" },
            pal,
            !net.connected,
            is_hov(hover, btn),
        );
        let act = if net.connected {
            FlyoutAction::DisconnectWifi
        } else {
            FlyoutAction::ConnectWifi(
                net.ssid.clone(),
                if net.profile_name.is_empty() { None } else { Some(net.profile_name.clone()) },
                net.secured && !net.profile_exists,
                if net.auth_type.is_empty() { None } else { Some(net.auth_type.clone()) },
            )
        };
        hits.push((btn, act));
        y += 52.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

fn render_bt_sub(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E702}", "Bluetooth", true, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let sw_rc = UiRect::new(pad, y, inner_w, 40.0);
    draw_card(rt, sw_rc, 10.0, pal, false);
    draw_text(rt, d2d, "Bật Bluetooth", UiRect::new(pad + 12.0, y, 160.0, 40.0), 12.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_toggle_switch(rt, UiRect::new(w - pad - 54.0, y + 9.0, 42.0, 22.0), st.bt.radio_on, pal);
    hits.push((sw_rc, FlyoutAction::ToggleBt));
    y += 48.0;

    let b_set = UiRect::new(w - pad - 140.0, y, 140.0, 26.0);
    draw_button(rt, d2d, b_set, "Cài đặt Bluetooth", pal, false, is_hov(hover, b_set));
    hits.push((b_set, FlyoutAction::OpenBtSettings));
    y += 36.0;

    for dev in &st.bt.devices {
        let rc = UiRect::new(pad, y, inner_w, 50.0);
        draw_card(rt, rc, 10.0, pal, is_hov(hover, rc));
        draw_icon(rt, d2d, "\u{E702}", UiRect::new(pad + 10.0, y, 22.0, 50.0), 14.0, if dev.connected { pal.accent } else { pal.text_muted });
        draw_text(rt, d2d, &dev.name, UiRect::new(pad + 38.0, y + 8.0, inner_w - 134.0, 18.0), 12.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let sub = match (dev.connected, dev.battery_pct) {
            (true, Some(p)) => format!("Đã kết nối · {p}%"),
            (true, None) => "Đã kết nối".into(),
            (false, _) => "Chưa kết nối".into(),
        };
        draw_text(rt, d2d, &sub, UiRect::new(pad + 38.0, y + 26.0, inner_w - 134.0, 16.0), 10.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        if dev.can_toggle {
            let btn = UiRect::new(w - pad - 86.0, y + 12.0, 76.0, 26.0);
            draw_button(rt, d2d, btn, if dev.connected { "Ngắt" } else { "Kết nối" }, pal, !dev.connected, is_hov(hover, btn));
            hits.push((
                btn,
                FlyoutAction::ToggleBtDevice {
                    address: dev.address.clone(),
                    name: dev.name.clone(),
                    is_audio: dev.is_audio,
                    connect: !dev.connected,
                },
            ));
        }
        y += 56.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

fn render_audio_sub(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E767}", "Âm thanh", true, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    draw_text(rt, d2d, "Thiết bị đầu ra", UiRect::new(pad, y, inner_w, 18.0), 11.0, 700, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    y += 22.0;
    for dev in &st.audio.devices {
        let rc = UiRect::new(pad, y, inner_w, 36.0);
        draw_card(rt, rc, 9.0, pal, is_hov(hover, rc));
        if dev.is_default {
            draw_round_rect(rt, rc, 9.0, pal.accent.with_alpha(0.6), 1.2);
        }
        draw_text(rt, d2d, &dev.name, UiRect::new(pad + 12.0, y, inner_w - 60.0, 36.0), 11.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        if dev.is_default {
            draw_icon(rt, d2d, "\u{E73E}", UiRect::new(w - pad - 30.0, y, 22.0, 36.0), 13.0, pal.accent);
        }
        hits.push((rc, FlyoutAction::SetDefaultAudio(dev.id.clone())));
        y += 42.0;
    }

    y += 8.0;
    draw_text(rt, d2d, "Bộ trộn ứng dụng", UiRect::new(pad, y, inner_w, 18.0), 11.0, 700, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    y += 22.0;
    for s in &st.audio.sessions {
        let rc = UiRect::new(pad, y, inner_w, 54.0);
        draw_card(rt, rc, 10.0, pal, false);
        let mb = UiRect::new(pad + 8.0, y + 6.0, 24.0, 24.0);
        draw_icon_button(rt, d2d, mb, if s.muted { "\u{E74F}" } else { "\u{E767}" }, pal, is_hov(hover, mb), s.muted);
        hits.push((mb, FlyoutAction::ToggleAppMute(s.pid, !s.muted)));
        draw_text(rt, d2d, &s.name, UiRect::new(pad + 38.0, y + 7.0, inner_w - 92.0, 20.0), 11.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{}%", s.volume), UiRect::new(w - pad - 48.0, y + 7.0, 38.0, 20.0), 11.0, 700, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let sl = UiRect::new(pad + 12.0, y + 32.0, inner_w - 24.0, 16.0);
        draw_slider(rt, sl, s.volume as f32 / 100.0, pal, is_hov(hover, sl));
        hits.push((sl, FlyoutAction::Slider(SliderKind::AppVol(s.pid), sl)));
        y += 60.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

fn render_monitors_sub(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E706}", "Độ sáng màn hình", true, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_ref = UiRect::new(w - pad - 96.0, y, 96.0, 26.0);
    draw_button(rt, d2d, b_ref, "Làm mới", pal, false, is_hov(hover, b_ref));
    hits.push((b_ref, FlyoutAction::RefreshMonitors));
    y += 34.0;

    for (i, m) in st.monitors.iter().enumerate() {
        let rc = UiRect::new(pad, y, inner_w, 56.0);
        draw_card(rt, rc, 10.0, pal, false);
        draw_text(rt, d2d, &m.name, UiRect::new(pad + 12.0, y + 6.0, inner_w - 70.0, 20.0), 12.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{}%", m.brightness), UiRect::new(w - pad - 54.0, y + 6.0, 42.0, 20.0), 11.5, 700, pal.accent, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let sl = UiRect::new(pad + 12.0, y + 31.0, inner_w - 24.0, 18.0);
        draw_slider(rt, sl, m.brightness as f32 / 100.0, pal, is_hov(hover, sl));
        hits.push((sl, FlyoutAction::Slider(SliderKind::MonitorBri(i), sl)));
        y += 64.0;
    }

    if st.monitors.len() > 1 {
        let avg = st.monitors[0].brightness;
        let rc = UiRect::new(pad, y, inner_w, 56.0);
        draw_card(rt, rc, 10.0, pal, false);
        draw_text(rt, d2d, "Tất cả màn hình", UiRect::new(pad + 12.0, y + 6.0, inner_w - 70.0, 20.0), 12.0, 700, pal.accent, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let sl = UiRect::new(pad + 12.0, y + 31.0, inner_w - 24.0, 18.0);
        draw_slider(rt, sl, avg as f32 / 100.0, pal, is_hov(hover, sl));
        hits.push((sl, FlyoutAction::Slider(SliderKind::AllBri, sl)));
        y += 64.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_hardware(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E950}", "Giám sát phần cứng", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    // TrafficMonitor-style customizable Dock metric chips (borderless Smooth style)
    let hc = &st.cfg.hardware;
    let chips: [(&str, &'static str, bool); 10] = [
        ("CPU %", "hw_cpu", hc.show_cpu),
        ("Nhiệt CPU", "hw_cpu_temp", hc.show_cpu_temp),
        ("Xung CPU", "hw_cpu_freq", hc.show_cpu_freq),
        ("GPU %", "hw_gpu", hc.show_gpu),
        ("Nhiệt GPU", "hw_gpu_temp", hc.show_gpu_temp),
        ("Xung GPU", "hw_gpu_freq", hc.show_gpu_freq),
        ("RAM %", "hw_ram", hc.show_ram),
        ("SSD/HDD", "hw_disk", hc.show_disk),
        ("Mạng ↑↓", "hw_net", hc.show_net),
        ("Biểu đồ", "hw_cpu_graph", hc.show_cpu_graph),
    ];
    let panel_rc = UiRect::new(pad, y, inner_w, 108.0);
    draw_card(rt, panel_rc, 12.0, pal, false);
    draw_text(
        rt,
        d2d,
        "Hiển thị trên Dock",
        UiRect::new(pad + 12.0, y + 7.0, inner_w - 24.0, 16.0),
        10.5,
        600,
        pal.text_muted,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
    let cols = 5usize;
    let gap = 5.0;
    let chip_w = (inner_w - 20.0 - gap * (cols - 1) as f32) / cols as f32;
    let chip_h = 30.0;
    for (i, (label, key, on)) in chips.iter().enumerate() {
        let r = i / cols;
        let c = i % cols;
        let crc = UiRect::new(
            pad + 10.0 + c as f32 * (chip_w + gap),
            y + 30.0 + r as f32 * (chip_h + gap),
            chip_w,
            chip_h,
        );
        let bg = if *on {
            pal.accent
        } else if is_hov(hover, crc) {
            pal.control_hover
        } else {
            pal.control_subtle
        };
        let fg = if *on { pal.on_accent } else { pal.text_secondary };
        fill_round_rect(rt, crc, 8.0, bg);
        draw_text(
            rt,
            d2d,
            label,
            crc,
            9.5,
            600,
            fg,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        hits.push((crc, FlyoutAction::ToggleCfgBool(key)));
    }
    y += 118.0;

    if let Some(t) = &st.telemetry {
        let net_max = t
            .net_down_hist
            .iter()
            .chain(t.net_up_hist.iter())
            .copied()
            .max()
            .unwrap_or(1024)
            .max(1024) as f32;
        let down_f: Vec<f32> = t.net_down_hist.iter().map(|&v| v as f32).collect();
        let up_f: Vec<f32> = t.net_up_hist.iter().map(|&v| v as f32).collect();

        let mut cpu_parts = vec![format!("{}%", t.cpu_pct.round() as i32)];
        if let Some(mhz) = t.cpu_freq_mhz {
            cpu_parts.push(fmt_cpu_freq(mhz, false));
        }
        if st.cfg.hardware.show_temps {
            if let Some(c) = t.cpu_temp_c {
                cpu_parts.push(format!("{}°C", c.round() as i32));
            }
        }
        let cpu_val = cpu_parts.join(" · ");

        let gpu_val = if let Some(g) = t.gpu_pct {
            let mut gpu_parts = vec![format!("{}%", g.round() as i32)];
            if let Some(mhz) = t.gpu_freq_mhz {
                gpu_parts.push(if mhz < 1000 {
                    format!("{mhz} MHz")
                } else {
                    fmt_cpu_freq(mhz, false)
                });
            }
            if st.cfg.hardware.show_temps {
                if let Some(c) = t.gpu_temp_c {
                    gpu_parts.push(format!("{}°C", c.round() as i32));
                }
            }
            gpu_parts.join(" · ")
        } else {
            t.gpu_name.clone()
        };

        let cards = [
            ("CPU", cpu_val, pal.accent, t.cpu_hist.as_slice(), 100.0),
            ("GPU", gpu_val, pal.purple, t.gpu_hist.as_slice(), 100.0),
            (
                "Download",
                format!("{}/s · {}", fmt_speed(t.net_down_bps), t.net_adapter),
                pal.info,
                down_f.as_slice(),
                net_max,
            ),
            (
                "Upload",
                format!("{}/s", fmt_speed(t.net_up_bps)),
                pal.rose,
                up_f.as_slice(),
                net_max,
            ),
        ];

        for (title, val, col, hist, peak) in cards {
            let rc = UiRect::new(pad, y, inner_w, 78.0);
            draw_card(rt, rc, 12.0, pal, false);
            draw_text(rt, d2d, title, UiRect::new(pad + 12.0, y + 7.0, 90.0, 18.0), 11.5, 700, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_text(rt, d2d, &val, UiRect::new(pad + 96.0, y + 7.0, inner_w - 108.0, 18.0), 11.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_sparkline(rt, d2d, UiRect::new(pad + 12.0, y + 30.0, inner_w - 24.0, 38.0), hist, peak, col);
            y += 86.0;
        }

        let half_w = (inner_w - 8.0) * 0.5;
        let ram_rc = UiRect::new(pad, y, half_w, 50.0);
        let disk_rc = UiRect::new(pad + half_w + 8.0, y, half_w, 50.0);
        draw_card(rt, ram_rc, 12.0, pal, false);
        draw_card(rt, disk_rc, 12.0, pal, false);
        draw_text(rt, d2d, "RAM", UiRect::new(ram_rc.x + 12.0, ram_rc.y + 8.0, 60.0, 14.0), 9.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{}%", t.ram_pct.round() as i32), UiRect::new(ram_rc.x + 60.0, ram_rc.y + 8.0, ram_rc.w - 72.0, 14.0), 11.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{:.1} / {:.1} GB", t.ram_used_gb, t.ram_total_gb), UiRect::new(ram_rc.x + 12.0, ram_rc.y + 26.0, ram_rc.w - 24.0, 16.0), 10.5, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        draw_text(rt, d2d, "SSD / HDD", UiRect::new(disk_rc.x + 12.0, disk_rc.y + 8.0, 76.0, 14.0), 9.5, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{}%", t.disk_pct.round() as i32), UiRect::new(disk_rc.x + 80.0, disk_rc.y + 8.0, disk_rc.w - 92.0, 14.0), 11.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("R {}/s · W {}/s", fmt_speed(t.disk_read_bps), fmt_speed(t.disk_write_bps)), UiRect::new(disk_rc.x + 12.0, disk_rc.y + 26.0, disk_rc.w - 24.0, 16.0), 10.0, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        y += 58.0;
        if st.cfg.hardware.show_temps && t.cpu_temp_c.is_none() {
            draw_text(
                rt,
                d2d,
                "Nhiệt CPU: cần HWiNFO64 (Shared Memory), LHM hoặc quyền Admin.",
                UiRect::new(pad + 6.0, y, inner_w - 12.0, 22.0),
                10.0,
                400,
                pal.text_muted,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
            );
            y += 26.0;
        }
    } else {
        draw_text(rt, d2d, "Đang thu thập dữ liệu phần cứng...", UiRect::new(pad, y + 40.0, inner_w, 28.0), 12.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    }

    st.max_scroll = (y + st.scroll_y - h + 12.0).max(0.0);
}

pub fn render_keyboard(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E765}", "Bàn phím & Ngôn ngữ", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    if let Some(kb) = &st.keyboard {
        for lay in &kb.layouts {
            let rc = UiRect::new(pad, y, inner_w, 46.0);
            draw_card(rt, rc, 10.0, pal, is_hov(hover, rc));
            if lay.active {
                draw_round_rect(rt, rc, 10.0, pal.accent.with_alpha(0.65), 1.2);
            }
            draw_pill_badge(
                rt,
                d2d,
                UiRect::new(pad + 10.0, y + 12.0, 42.0, 22.0),
                &lay.short_code,
                if lay.active { pal.accent } else { pal.control_subtle },
                if lay.active { pal.on_accent } else { pal.text_primary },
            );
            draw_text(rt, d2d, &lay.display_name, UiRect::new(pad + 60.0, y, inner_w - 72.0, 46.0), 12.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((rc, FlyoutAction::SwitchKeyboard(lay.hkl)));
            y += 52.0;
        }
        if let Some(ime) = &kb.ime_app {
            y += 6.0;
            let rc = UiRect::new(pad, y, inner_w, 44.0);
            draw_card(rt, rc, 10.0, pal, false);
            draw_text(rt, d2d, &format!("Bộ gõ: {} ({})", ime.name, ime.shortcut), UiRect::new(pad + 12.0, y, inner_w - 24.0, 44.0), 11.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 52.0;
        }
    }

    let b_set = UiRect::new(pad, y + 4.0, inner_w, 30.0);
    draw_button(rt, d2d, b_set, "Mở cài đặt ngôn ngữ Windows", pal, false, is_hov(hover, b_set));
    hits.push((b_set, FlyoutAction::OpenLanguageSettings));
    y += 42.0;

    st.max_scroll = (y + st.scroll_y - h + 12.0).max(0.0);
}

pub fn render_tray_apps(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E70E}", "Ứng dụng chạy ngầm", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_ref = UiRect::new(w - pad - 92.0, y, 92.0, 26.0);
    draw_button(rt, d2d, b_ref, "Làm mới", pal, false, is_hov(hover, b_ref));
    hits.push((b_ref, FlyoutAction::RefreshBgApps));
    y += 34.0;

    for app in &st.bg_apps {
        let rc = UiRect::new(pad, y, inner_w, 46.0);
        draw_card(rt, rc, 10.0, pal, is_hov(hover, rc));
        let ic_rc = UiRect::new(pad + 10.0, y + 11.0, 24.0, 24.0);
        let mut drew = false;
        if let Some(uri) = app.icon_data_uri.as_deref() {
            if let Some((bmp, iw_f, ih_f)) = st.img_cache.get_or_create_bitmap(uri, rt, st.rt_gen) {
                draw_bitmap_contain(rt, &bmp, iw_f, ih_f, ic_rc, 1.0);
                drew = true;
            }
        }
        if !drew {
            draw_icon(rt, d2d, "\u{E71D}", ic_rc, 14.0, pal.text_muted);
        }

        draw_text(rt, d2d, &app.name, UiRect::new(pad + 42.0, y + 6.0, inner_w - 130.0, 18.0), 12.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{:.0} MB", app.mem_mb), UiRect::new(pad + 42.0, y + 24.0, inner_w - 130.0, 14.0), 10.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        let exe_key = app.exe_path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
        let is_pin = st.cfg.pinned_tray_apps.iter().any(|p| p.eq_ignore_ascii_case(&exe_key));
        let b_pin = UiRect::new(w - pad - 64.0, y + 10.0, 26.0, 26.0);
        let b_kill = UiRect::new(w - pad - 34.0, y + 10.0, 26.0, 26.0);
        draw_icon_button(rt, d2d, b_pin, "\u{E718}", pal, is_hov(hover, b_pin), is_pin);
        draw_icon_button(rt, d2d, b_kill, "\u{E8BB}", pal, is_hov(hover, b_kill), false);
        hits.push((rc, FlyoutAction::OpenBgApp(app.exe_path.clone(), app.pid)));
        hits.push((b_pin, FlyoutAction::TogglePinTrayApp(exe_key)));
        hits.push((b_kill, FlyoutAction::TerminateBgApp(app.pid)));
        y += 52.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_wallpaper(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{EB9F}", "Hình nền", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_ref = UiRect::new(pad, y, 100.0, 26.0);
    let b_win = UiRect::new(w - pad - 140.0, y, 140.0, 26.0);
    draw_button(rt, d2d, b_ref, "Làm mới", pal, false, is_hov(hover, b_ref));
    draw_button(rt, d2d, b_win, "Cá nhân hóa Win", pal, false, is_hov(hover, b_win));
    hits.push((b_ref, FlyoutAction::RefreshWallpapers));
    hits.push((b_win, FlyoutAction::OpenPersonalization));
    y += 36.0;

    let gap = 8.0;
    let cols = 2;
    let cw = (inner_w - gap) / cols as f32;
    let ch = 104.0;
    let items = st.wallpapers.items.clone();
    for (i, item) in items.iter().enumerate() {
        let r = i / cols;
        let c = i % cols;
        let rc = UiRect::new(pad + c as f32 * (cw + gap), y + r as f32 * (ch + gap), cw, ch);
        draw_card(rt, rc, 10.0, pal, is_hov(hover, rc));
        if let Some(uri) = item.thumb_data_uri.as_deref() {
            if let Some((bmp, iw_f, ih_f)) = st.img_cache.get_or_create_bitmap(uri, rt, st.rt_gen) {
                draw_bitmap_rounded_cover(rt, d2d, &bmp, iw_f, ih_f, UiRect::new(rc.x + 3.0, rc.y + 3.0, rc.w - 6.0, rc.h - 24.0), 7.0);
            }
        }
        if item.active {
            draw_round_rect(rt, rc, 10.0, pal.accent, 2.0);
        }
        draw_text(rt, d2d, &item.name, UiRect::new(rc.x + 6.0, rc.y + rc.h - 21.0, rc.w - 12.0, 18.0), 10.0, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        hits.push((rc, FlyoutAction::SetWallpaper(item.path.clone())));
    }
    let rows = (items.len() + cols - 1) / cols;
    y += rows as f32 * (ch + gap) + 8.0;
    st.max_scroll = (y + st.scroll_y - h + 12.0).max(0.0);
}
