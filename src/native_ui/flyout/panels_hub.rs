use crate::native_ui::d2d::D2DContext;
use crate::native_ui::flyout::panels_system::draw_header;
use crate::native_ui::flyout::state::{EditTarget, FlyoutAction, FlyoutState};
use crate::native_ui::theme::ThemePalette;
use crate::native_ui::ui_kit::{
    device_glyph, draw_button, draw_card, draw_icon, draw_icon_button, draw_pill_badge,
    draw_progress_bar, draw_round_rect, draw_text, fill_round_rect, fmt_remaining, fmt_short_dur,
    UiRect,
};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};

fn is_hov(hover: Option<(f32, f32)>, r: UiRect) -> bool {
    hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
}

pub fn render_peripherals(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(
        rt,
        d2d,
        w,
        pal,
        hover,
        "\u{E7F6}",
        &format!("Thiết bị ({})", st.peripherals.connected_count),
        false,
        hits,
    ) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    // Filter chips + refresh
    let filters = [("all", "Tất cả"), ("connected", "Online"), ("2.4ghz", "2.4G"), ("bt", "BT")];
    let mut fx = pad;
    for (id, lbl) in filters {
        let b = UiRect::new(fx, y, 56.0, 24.0);
        draw_button(rt, d2d, b, lbl, pal, st.periph_filter == id, is_hov(hover, b));
        hits.push((b, FlyoutAction::SetPeriphFilter(id.into())));
        fx += 60.0;
    }
    let b_ref = UiRect::new(w - pad - 28.0, y - 1.0, 26.0, 26.0);
    draw_icon_button(rt, d2d, b_ref, "\u{E72C}", pal, is_hov(hover, b_ref), false);
    hits.push((b_ref, FlyoutAction::RefreshPeripherals));
    y += 34.0;

    let filtered: Vec<_> = st
        .peripherals
        .devices
        .iter()
        .filter(|d| match st.periph_filter.as_str() {
            "connected" => d.connected,
            "2.4ghz" => d.transport == "2.4ghz",
            "bt" => d.transport == "bt" || d.transport == "ble",
            _ => true,
        })
        .cloned()
        .collect();
    let connected: Vec<_> = filtered.iter().filter(|d| d.connected).collect();
    let offline: Vec<_> = filtered.iter().filter(|d| !d.connected).collect();

    if connected.is_empty() && offline.is_empty() {
        draw_text(rt, d2d, "Chưa phát hiện thiết bị ngoại vi", UiRect::new(pad, y + 36.0, inner_w, 26.0), 12.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        y += 80.0;
    }

    let draw_dev_card = |rt: &ID2D1RenderTarget,
                         d: &crate::ipc::PeripheralDeviceInfo,
                         cy: f32,
                         editing: bool,
                         hits: &mut Vec<(UiRect, FlyoutAction)>|
     -> f32 {
        let has_bat = d.battery_pct.is_some() || d.last_known_battery_pct.is_some();
        let has_est = d.estimated_remaining_secs.is_some() || d.drain_rate_per_hour.is_some() || d.is_battery_cached;
        let card_h = 56.0
            + if has_bat { 22.0 } else { 0.0 }
            + if has_est { 16.0 } else { 0.0 }
            + if editing { 40.0 } else { 0.0 };
        let rc = UiRect::new(pad, cy, inner_w, card_h);
        draw_card(rt, rc, 12.0, pal, is_hov(hover, rc));

        let col = pal.battery_color(d.battery_pct.or(d.last_known_battery_pct), &d.charging_state);
        let ic_box = UiRect::new(pad + 10.0, cy + 10.0, 34.0, 34.0);
        fill_round_rect(rt, ic_box, 9.0, col.with_alpha(if d.connected { 0.2 } else { 0.1 }));
        draw_icon(rt, d2d, device_glyph(&d.kind), ic_box, 16.0, if d.connected { col } else { pal.text_muted });

        let mut right_edge = w - pad - 10.0;
        if d.can_toggle {
            if let Some(addr) = &d.bt_address {
                let tb = UiRect::new(right_edge - 62.0, cy + 14.0, 62.0, 26.0);
                draw_button(rt, d2d, tb, if d.connected { "Ngắt" } else { "Kết nối" }, pal, !d.connected, is_hov(hover, tb));
                hits.push((
                    tb,
                    FlyoutAction::ToggleBtDevice {
                        address: addr.clone(),
                        name: d.name.clone(),
                        is_audio: d.is_audio,
                        connect: !d.connected,
                    },
                ));
                right_edge = tb.x - 6.0;
            }
        }
        let eb = UiRect::new(right_edge - 26.0, cy + 14.0, 26.0, 26.0);
        draw_icon_button(rt, d2d, eb, "\u{E70F}", pal, is_hov(hover, eb), editing);
        hits.push((eb, FlyoutAction::EditPeriph(d.id.clone())));
        right_edge = eb.x - 6.0;

        let text_w = (right_edge - (pad + 52.0)).max(60.0);
        draw_text(rt, d2d, &d.name, UiRect::new(pad + 52.0, cy + 9.0, text_w, 18.0), 12.0, 700, if d.connected { pal.text_primary } else { pal.text_muted }, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        let mut sub = format!("{} · {}", d.transport.to_uppercase(), d.provider);
        if let Some(mv) = d.voltage_mv {
            sub.push_str(&format!(" · {mv}mV"));
        }
        if let (Some(v), Some(p)) = (d.vendor_id, d.product_id) {
            sub.push_str(&format!(" · {v:04X}:{p:04X}"));
        }
        draw_text(rt, d2d, &sub, UiRect::new(pad + 52.0, cy + 28.0, text_w, 15.0), 9.5, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        let mut row_y = cy + 50.0;
        if let Some(pct) = d.battery_pct.or(d.last_known_battery_pct) {
            let bar = UiRect::new(pad + 12.0, row_y + 7.0, inner_w - 76.0, 6.0);
            draw_progress_bar(rt, bar, pct as f32 / 100.0, col, pal.progress_track);
            let chg_mark = if d.charging_state == "charging" || d.charging_state == "full" { "⚡" } else { "" };
            draw_text(rt, d2d, &format!("{chg_mark}{pct}%"), UiRect::new(w - pad - 60.0, row_y, 48.0, 18.0), 11.5, 700, col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            row_y += 22.0;
        }
        if has_est {
            let mut parts = Vec::new();
            if d.is_battery_cached {
                parts.push("Pin cache".to_string());
            }
            if let Some(rem) = d.estimated_remaining_secs {
                parts.push(format!("Còn ~{}", fmt_remaining(rem)));
            }
            if let Some(dr) = d.drain_rate_per_hour {
                parts.push(format!("{dr:.1}%/h"));
            }
            if let Some(ins) = &d.recharge_insight {
                parts.push(format!("Chu kỳ sạc {ins}"));
            }
            draw_text(rt, d2d, &parts.join(" · "), UiRect::new(pad + 12.0, row_y, inner_w - 24.0, 15.0), 9.5, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            row_y += 16.0;
        }
        if editing {
            let inp = UiRect::new(pad + 10.0, row_y + 4.0, inner_w - 170.0, 26.0);
            fill_round_rect(rt, inp, 6.0, pal.control_subtle);
            draw_round_rect(rt, inp, 6.0, pal.accent.with_alpha(0.6), 1.0);
            let show_txt = if matches!(&st.edit_target, Some(EditTarget::PeriphRename(id)) if id == &d.id) {
                st.edit_text.as_str()
            } else {
                d.name.as_str()
            };
            draw_text(rt, d2d, show_txt, UiRect::new(inp.x + 6.0, inp.y, inp.w - 12.0, inp.h), 11.0, 500, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((inp, FlyoutAction::StartEdit(EditTarget::PeriphRename(d.id.clone()), inp, d.name.clone(), false)));

            let b_ic = UiRect::new(inp.x + inp.w + 4.0, row_y + 4.0, 56.0, 26.0);
            let b_sv = UiRect::new(b_ic.x + 60.0, row_y + 4.0, 44.0, 26.0);
            let b_rs = UiRect::new(b_sv.x + 48.0, row_y + 4.0, 42.0, 26.0);
            draw_button(rt, d2d, b_ic, &st.editing_periph_icon, pal, false, is_hov(hover, b_ic));
            draw_button(rt, d2d, b_sv, "Lưu", pal, true, is_hov(hover, b_sv));
            draw_button(rt, d2d, b_rs, "Gốc", pal, false, is_hov(hover, b_rs));
            hits.push((b_ic, FlyoutAction::CyclePeriphIcon(d.id.clone(), st.editing_periph_icon.clone())));
            hits.push((b_sv, FlyoutAction::SavePeriphOverride(d.id.clone())));
            hits.push((b_rs, FlyoutAction::ClearPeriphOverride(d.id.clone())));
        }

        card_h + 8.0
    };

    for d in &connected {
        let ed = st.editing_periph_id.as_deref() == Some(d.id.as_str());
        y += draw_dev_card(rt, d, y, ed, hits);
    }

    if !offline.is_empty() {
        let tog = UiRect::new(pad, y + 2.0, inner_w, 24.0);
        let arrow = if st.show_offline_periph { "▾" } else { "▸" };
        draw_text(rt, d2d, &format!("{arrow} Ngoại tuyến ({})", offline.len()), tog, 11.0, 700, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        hits.push((tog, FlyoutAction::ToggleOfflinePeriph));
        y += 28.0;
        if st.show_offline_periph {
            for d in &offline {
                let ed = st.editing_periph_id.as_deref() == Some(d.id.as_str());
                y += draw_dev_card(rt, d, y, ed, hits);
            }
        }
    }

    let b_bt = UiRect::new(pad, y + 6.0, inner_w, 28.0);
    draw_button(rt, d2d, b_bt, "Cài đặt Bluetooth Windows", pal, false, is_hov(hover, b_bt));
    hits.push((b_bt, FlyoutAction::OpenBtSettings));
    y += 42.0;

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_ai_limits(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E9D9}", "Hạn mức AI", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_mode = UiRect::new(pad, y, 108.0, 26.0);
    let b_add = UiRect::new(pad + 114.0, y, 86.0, 26.0);
    let b_hk = UiRect::new(w - pad - 96.0, y, 64.0, 26.0);
    let b_ref = UiRect::new(w - pad - 26.0, y, 26.0, 26.0);
    draw_button(rt, d2d, b_mode, if st.cfg.ai_count_mode == "used" { "Đã dùng" } else { "Còn lại" }, pal, false, is_hov(hover, b_mode));
    draw_button(rt, d2d, b_add, "+ Nguồn", pal, st.ai_show_add, is_hov(hover, b_add));
    draw_button(rt, d2d, b_hk, "Hook", pal, false, is_hov(hover, b_hk));
    draw_icon_button(rt, d2d, b_ref, "\u{E72C}", pal, is_hov(hover, b_ref), false);
    hits.push((b_mode, FlyoutAction::ToggleAiCountMode));
    hits.push((b_add, FlyoutAction::ToggleAiAddForm));
    hits.push((b_hk, FlyoutAction::InstallClaudeHook));
    hits.push((b_ref, FlyoutAction::RefreshAiLimits));
    y += 34.0;

    if st.ai_show_add {
        let inp = UiRect::new(pad, y, inner_w - 72.0, 28.0);
        fill_round_rect(rt, inp, 6.0, pal.control_subtle);
        draw_round_rect(rt, inp, 6.0, pal.accent.with_alpha(0.6), 1.0);
        let txt = if matches!(st.edit_target, Some(EditTarget::AiCustomSource)) {
            st.edit_text.as_str()
        } else {
            "Đường dẫn JSON hoặc URL..."
        };
        draw_text(rt, d2d, txt, UiRect::new(inp.x + 8.0, inp.y, inp.w - 16.0, inp.h), 11.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        hits.push((inp, FlyoutAction::StartEdit(EditTarget::AiCustomSource, inp, String::new(), false)));
        let b_ok = UiRect::new(inp.x + inp.w + 6.0, y, 66.0, 28.0);
        draw_button(rt, d2d, b_ok, "Thêm", pal, true, is_hov(hover, b_ok));
        hits.push((b_ok, FlyoutAction::AddAiSource));
        y += 36.0;
    }

    for p in &st.ai_limits.providers {
        let rows = p.windows.len().max(1);
        let ch = 40.0 + rows as f32 * 26.0;
        let rc = UiRect::new(pad, y, inner_w, ch);
        draw_card(rt, rc, 12.0, pal, false);
        draw_text(rt, d2d, &p.name, UiRect::new(pad + 12.0, y + 8.0, inner_w - 100.0, 18.0), 12.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let st_col = match p.status.as_str() {
            "ok" => pal.ok,
            "error" => pal.danger,
            _ => pal.text_muted,
        };
        draw_pill_badge(rt, d2d, UiRect::new(w - pad - 76.0, y + 8.0, 64.0, 18.0), &p.status.to_uppercase(), st_col.with_alpha(0.18), st_col);

        let mut wy = y + 32.0;
        if p.windows.is_empty() {
            draw_text(rt, d2d, &p.status_detail, UiRect::new(pad + 12.0, wy, inner_w - 24.0, 18.0), 10.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        } else {
            for win in &p.windows {
                let val = if st.cfg.ai_count_mode == "used" { win.used_pct } else { win.remaining_pct };
                let bar_col = if win.remaining_pct <= 20.0 { pal.danger } else if win.remaining_pct <= 45.0 { pal.warn } else { pal.accent };
                draw_text(rt, d2d, &win.label, UiRect::new(pad + 12.0, wy, 70.0, 18.0), 10.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                draw_progress_bar(rt, UiRect::new(pad + 86.0, wy + 6.0, inner_w - 144.0, 6.0), (val / 100.0).clamp(0.0, 1.0), bar_col, pal.progress_track);
                draw_text(rt, d2d, &format!("{}%", val.round() as i32), UiRect::new(w - pad - 52.0, wy, 40.0, 18.0), 10.5, 700, bar_col, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                wy += 24.0;
            }
        }
        y += ch + 8.0;
    }

    for src in &st.cfg.ai_custom_sources {
        let rc = UiRect::new(pad, y, inner_w, 28.0);
        draw_card(rt, rc, 8.0, pal, false);
        draw_text(rt, d2d, src, UiRect::new(pad + 8.0, y, inner_w - 40.0, 28.0), 10.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let bd = UiRect::new(w - pad - 28.0, y + 3.0, 22.0, 22.0);
        draw_icon_button(rt, d2d, bd, "\u{E74D}", pal, is_hov(hover, bd), false);
        hits.push((bd, FlyoutAction::RemoveAiSource(src.clone())));
        y += 32.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_weather(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E706}", "Thời tiết", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_unit = UiRect::new(w - pad - 76.0, y, 42.0, 26.0);
    let b_ref = UiRect::new(w - pad - 28.0, y, 26.0, 26.0);
    draw_button(rt, d2d, b_unit, if st.cfg.weather_unit == "f" { "°F" } else { "°C" }, pal, false, is_hov(hover, b_unit));
    draw_icon_button(rt, d2d, b_ref, "\u{E72C}", pal, is_hov(hover, b_ref), false);
    hits.push((b_unit, FlyoutAction::ToggleWeatherUnit));
    hits.push((b_ref, FlyoutAction::RefreshWeather));
    y += 34.0;

    let wx = &st.weather;
    let hero = UiRect::new(pad, y, inner_w, 96.0);
    draw_card(rt, hero, 14.0, pal, false);
    if wx.status == "ok" {
        draw_text(rt, d2d, &format!("{}°", wx.temp.round() as i32), UiRect::new(pad + 16.0, y + 12.0, 120.0, 50.0), 38.0, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("{}, {}", wx.city, wx.country), UiRect::new(pad + 140.0, y + 18.0, inner_w - 154.0, 20.0), 13.0, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &wx.condition, UiRect::new(pad + 140.0, y + 40.0, inner_w - 154.0, 18.0), 11.5, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &format!("Cảm giác {}° · Ẩm {}% · Gió {:.0} km/h", wx.feels_like.round() as i32, wx.humidity, wx.wind_kmh), UiRect::new(pad + 16.0, y + 66.0, inner_w - 32.0, 18.0), 10.5, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    } else {
        draw_text(rt, d2d, wx.error.as_deref().unwrap_or("Đang tải thời tiết..."), hero, 12.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, true);
    }
    y += 106.0;

    if !wx.daily.is_empty() {
        draw_text(rt, d2d, "7 ngày tới", UiRect::new(pad, y, inner_w, 18.0), 11.0, 700, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        y += 22.0;
        for d in &wx.daily {
            let rc = UiRect::new(pad, y, inner_w, 32.0);
            draw_card(rt, rc, 8.0, pal, false);
            draw_text(rt, d2d, &d.date, UiRect::new(pad + 10.0, y, 100.0, 32.0), 11.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_text(rt, d2d, &format!("{}% mưa", d.precip_prob), UiRect::new(pad + 120.0, y, 80.0, 32.0), 10.5, 500, pal.info, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_text(rt, d2d, &format!("{}° / {}°", d.min_temp.round() as i32, d.max_temp.round() as i32), UiRect::new(w - pad - 100.0, y, 88.0, 32.0), 11.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 37.0;
        }
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_github(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E774}", "GitHub Activity", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_ref = UiRect::new(w - pad - 28.0, y, 26.0, 26.0);
    draw_icon_button(rt, d2d, b_ref, "\u{E72C}", pal, is_hov(hover, b_ref), false);
    hits.push((b_ref, FlyoutAction::RefreshGitHub));
    y += 34.0;

    let g = &st.github;
    if g.status != "ok" {
        draw_text(rt, d2d, g.error.as_deref().unwrap_or("Chưa cấu hình GitHub username trong Cài đặt"), UiRect::new(pad, y + 20.0, inner_w, 44.0), 12.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, true);
        st.max_scroll = 0.0;
        return;
    }

    let prof = UiRect::new(pad, y, inner_w, 68.0);
    draw_card(rt, prof, 12.0, pal, is_hov(hover, prof));
    draw_text(rt, d2d, if g.display_name.is_empty() { &g.username } else { &g.display_name }, UiRect::new(pad + 14.0, y + 10.0, inner_w - 28.0, 20.0), 13.5, 700, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_text(rt, d2d, &format!("@{} · {} repos · {} followers · {} push/7d", g.username, g.public_repos, g.followers, g.recent_pushes_7d), UiRect::new(pad + 14.0, y + 34.0, inner_w - 28.0, 18.0), 10.5, 500, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    hits.push((prof, FlyoutAction::OpenWebUrl(format!("https://github.com/{}", g.username))));
    y += 78.0;

    for ev in &g.events {
        let rc = UiRect::new(pad, y, inner_w, 46.0);
        draw_card(rt, rc, 9.0, pal, is_hov(hover, rc));
        draw_text(rt, d2d, &ev.repo, UiRect::new(pad + 10.0, y + 6.0, inner_w - 20.0, 16.0), 11.0, 700, pal.accent, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &ev.summary, UiRect::new(pad + 10.0, y + 23.0, inner_w - 20.0, 16.0), 10.5, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        if !ev.url.is_empty() {
            hits.push((rc, FlyoutAction::OpenWebUrl(ev.url.clone())));
        }
        y += 52.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

pub fn render_screen_time(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let mut y = draw_header(rt, d2d, w, pal, hover, "\u{E916}", "Thời gian dùng máy", false, hits) - st.scroll_y;
    let pad = 14.0;
    let inner_w = w - pad * 2.0;

    let b_rst = UiRect::new(w - pad - 116.0, y, 82.0, 26.0);
    let b_ref = UiRect::new(w - pad - 28.0, y, 26.0, 26.0);
    draw_button(rt, d2d, b_rst, "Đặt lại", pal, false, is_hov(hover, b_rst));
    draw_icon_button(rt, d2d, b_ref, "\u{E72C}", pal, is_hov(hover, b_ref), false);
    hits.push((b_rst, FlyoutAction::ResetScreenTime));
    hits.push((b_ref, FlyoutAction::RefreshScreenTime));
    y += 34.0;

    let sc = &st.screen_time;
    let hero = UiRect::new(pad, y, inner_w, 66.0);
    draw_card(rt, hero, 12.0, pal, false);
    draw_text(rt, d2d, "Hôm nay", UiRect::new(pad + 14.0, y + 10.0, 120.0, 16.0), 11.0, 600, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_text(rt, d2d, &fmt_short_dur(sc.total_secs_today), UiRect::new(pad + 14.0, y + 26.0, 200.0, 30.0), 22.0, 700, pal.purple, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    y += 76.0;

    // 7-day bar chart
    if !sc.last_7_days.is_empty() {
        let chart = UiRect::new(pad, y, inner_w, 86.0);
        draw_card(rt, chart, 12.0, pal, false);
        let peak = sc.last_7_days.iter().map(|d| d.total_secs).max().unwrap_or(1).max(1) as f32;
        let bw = (inner_w - 28.0) / sc.last_7_days.len() as f32;
        for (i, d) in sc.last_7_days.iter().enumerate() {
            let frac = (d.total_secs as f32 / peak).clamp(0.05, 1.0);
            let bh = 46.0 * frac;
            let bx = pad + 14.0 + i as f32 * bw + bw * 0.2;
            fill_round_rect(rt, UiRect::new(bx, y + 58.0 - bh, (bw * 0.6).max(6.0), bh), 4.0, pal.purple.with_alpha(0.8));
            draw_text(rt, d2d, &d.label, UiRect::new(pad + 14.0 + i as f32 * bw, y + 62.0, bw, 16.0), 9.5, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        }
        y += 96.0;
    }

    for app in sc.apps_today.iter().take(12) {
        let rc = UiRect::new(pad, y, inner_w, 38.0);
        draw_card(rt, rc, 9.0, pal, false);
        draw_text(rt, d2d, &app.name, UiRect::new(pad + 10.0, y + 4.0, inner_w - 90.0, 16.0), 11.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &fmt_short_dur(app.secs), UiRect::new(w - pad - 76.0, y + 4.0, 66.0, 16.0), 11.0, 700, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_progress_bar(rt, UiRect::new(pad + 10.0, y + 25.0, inner_w - 20.0, 5.0), (app.pct / 100.0).clamp(0.0, 1.0), pal.purple, pal.progress_track);
        y += 44.0;
    }

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}
