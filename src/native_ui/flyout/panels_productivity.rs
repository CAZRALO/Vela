use crate::native_ui::d2d::D2DContext;
use crate::native_ui::flyout::state::{EditTarget, FlyoutAction, FlyoutState, SliderKind};
use crate::native_ui::theme::{RgbColor, ThemePalette};
use crate::native_ui::ui_kit::{
    draw_bitmap_contain, draw_bitmap_rounded_cover, draw_button, draw_card, draw_icon,
    draw_icon_button, draw_line, draw_pill_slider, draw_progress_bar, draw_round_rect,
    draw_segmented_control, draw_text, draw_toggle_switch, fill_ellipse, fill_round_rect,
    fill_round_rect_gradient, UiRect,
};
use chrono::{Datelike, Duration, Local, NaiveDate, Timelike};
use windows::Win32::Graphics::Direct2D::{ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};

fn is_hov(hover: Option<(f32, f32)>, r: UiRect) -> bool {
    hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
}

fn pretty_app_name(app_id: &str) -> String {
    let low = app_id.to_ascii_lowercase();
    if low.contains("operagx") {
        "Opera GX".to_string()
    } else if low.contains("opera") {
        "Opera".to_string()
    } else if low.contains("spotify") {
        "Spotify".to_string()
    } else if low.contains("msedge") || low.contains("edge") {
        "Edge".to_string()
    } else if low.contains("chrome") {
        "Chrome".to_string()
    } else if low.contains("brave") {
        "Brave".to_string()
    } else if low.contains("firefox") {
        "Firefox".to_string()
    } else {
        app_id.rsplit(['\\', '/', '.']).next().unwrap_or(app_id).to_string()
    }
}

fn home_greeting(name: &str) -> String {
    let hour = Local::now().hour();
    let hello = match hour {
        5..=11 => "Chào buổi sáng",
        12..=17 => "Chào buổi chiều",
        18..=22 => "Chào buổi tối",
        _ => "Khuya rồi",
    };
    let clean = name.trim();
    if clean.is_empty() {
        hello.to_string()
    } else {
        format!("{hello}, {clean}")
    }
}

fn vn_long_date(d: NaiveDate) -> String {
    let wd = match d.weekday().num_days_from_monday() {
        0 => "Thứ Hai",
        1 => "Thứ Ba",
        2 => "Thứ Tư",
        3 => "Thứ Năm",
        4 => "Thứ Sáu",
        5 => "Thứ Bảy",
        _ => "Chủ Nhật",
    };
    format!("{wd}, {} tháng {}", d.day(), d.month())
}

// =====================================================================
// 1. Start Menu (Smooth Image 1: pill search, Pinned + A-Z All Apps, 6 cols)
// =====================================================================
pub fn render_start(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let pad = 18.0;
    let inner_w = w - pad * 2.0;

    // Borderless pill search bar (Smooth Start: 48px tall, 15px radius)
    let search_rc = UiRect::new(pad, 16.0, inner_w, 48.0);
    let searching_focus = matches!(st.edit_target, Some(EditTarget::StartSearch));
    fill_round_rect(rt, search_rc, 15.0, if searching_focus { pal.raised } else { pal.well });
    if searching_focus {
        draw_round_rect(rt, search_rc, 15.0, pal.accent.with_alpha(0.55), 1.2);
    }
    draw_icon(rt, d2d, "\u{E721}", UiRect::new(search_rc.x + 12.0, search_rc.y, 24.0, 48.0), 15.0, pal.text_secondary);
    let q_txt = if st.start_query.is_empty() {
        "Tìm ứng dụng, tệp và web..."
    } else {
        st.start_query.as_str()
    };
    draw_text(
        rt,
        d2d,
        q_txt,
        UiRect::new(search_rc.x + 42.0, search_rc.y, search_rc.w - 54.0, 48.0),
        14.5,
        400,
        if st.start_query.is_empty() { pal.text_muted } else { pal.text_primary },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
    hits.push((
        search_rc,
        FlyoutAction::StartEdit(
            EditTarget::StartSearch,
            UiRect::new(search_rc.x + 40.0, search_rc.y + 10.0, search_rc.w - 52.0, 28.0),
            st.start_query.clone(),
            false,
        ),
    ));

    let q_low = st.start_query.trim().to_lowercase();
    let list_top = 76.0;
    let footer_h = 52.0;
    let cols = 6;
    let gap = 4.0;
    let cw = (inner_w - gap * (cols - 1) as f32) / cols as f32;
    let ch = 92.0;
    let mut y = list_top - st.scroll_y;

    let clip_rc = UiRect::new(0.0, list_top, w, (h - footer_h - list_top).max(1.0));
    unsafe {
        rt.PushAxisAlignedClip(&clip_rc.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }

    let rt_gen = st.rt_gen;
    let draw_app_tile = |rt: &ID2D1RenderTarget,
                         app: &crate::ipc::StartAppItem,
                         rc: UiRect,
                         img_cache: &mut crate::native_ui::d2d::ImageCache,
                         hits: &mut Vec<(UiRect, FlyoutAction)>| {
        if rc.y + rc.h < list_top - 4.0 || rc.y > h - footer_h + 4.0 {
            return;
        }
        if is_hov(hover, rc) {
            fill_round_rect(rt, UiRect::new(rc.x + 2.0, rc.y + 2.0, rc.w - 4.0, rc.h - 4.0), 16.0, pal.glow);
        }
        let ic_rc = UiRect::new(rc.x + (rc.w - 40.0) * 0.5, rc.y + 12.0, 40.0, 40.0);
        let mut drew = false;
        if let Some(uri) = app.icon_data_uri.as_deref() {
            if let Some((bmp, iw_f, ih_f)) = img_cache.get_or_create_bitmap(uri, rt, rt_gen) {
                draw_bitmap_contain(rt, &bmp, iw_f, ih_f, ic_rc, 1.0);
                drew = true;
            }
        }
        if !drew {
            fill_round_rect(rt, ic_rc, 10.0, pal.control_subtle);
            draw_text(rt, d2d, &app.category_letter, ic_rc, 14.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        }
        draw_text(
            rt,
            d2d,
            &app.name,
            UiRect::new(rc.x + 4.0, rc.y + rc.h - 26.0, rc.w - 8.0, 20.0),
            12.0,
            400,
            pal.text_primary,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        hits.push((rc, FlyoutAction::OpenStartApp(app.launch_path.clone())));
    };

    if q_low.is_empty() {
        let mut pinned: Vec<_> = st.start_apps.iter().filter(|a| a.pinned_to_dock).cloned().collect();
        if pinned.is_empty() {
            pinned = st.start_apps.iter().take(6).cloned().collect();
        }
        let all_apps: Vec<_> = st.start_apps.clone();

        if !pinned.is_empty() {
            if y + 26.0 >= list_top - 4.0 && y <= h - footer_h {
                draw_text(rt, d2d, "Đã ghim", UiRect::new(pad + 6.0, y, 160.0, 24.0), 12.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            }
            y += 28.0;
            for (i, app) in pinned.iter().enumerate() {
                let r = i / cols;
                let c = i % cols;
                let rc = UiRect::new(pad + c as f32 * (cw + gap), y + r as f32 * ch, cw, ch);
                draw_app_tile(rt, app, rc, &mut st.img_cache, hits);
            }
            let p_rows = (pinned.len() + cols - 1) / cols;
            y += p_rows as f32 * ch + 10.0;
        }

        if y + 26.0 >= list_top - 4.0 && y <= h - footer_h {
            draw_text(rt, d2d, "Tất cả ứng dụng", UiRect::new(pad + 6.0, y, 200.0, 24.0), 12.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_text(rt, d2d, "A–Z", UiRect::new(w - pad - 56.0, y, 50.0, 24.0), 11.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        }
        y += 28.0;
        for (i, app) in all_apps.iter().enumerate() {
            let r = i / cols;
            let c = i % cols;
            let rc = UiRect::new(pad + c as f32 * (cw + gap), y + r as f32 * ch, cw, ch);
            draw_app_tile(rt, app, rc, &mut st.img_cache, hits);
        }
        let a_rows = (all_apps.len() + cols - 1) / cols;
        y += a_rows as f32 * ch + 12.0;
    } else {
        let filtered: Vec<_> = st
            .start_apps
            .iter()
            .filter(|a| a.name.to_lowercase().contains(&q_low))
            .cloned()
            .collect();
        if filtered.is_empty() {
            draw_text(rt, d2d, "Không tìm thấy ứng dụng", UiRect::new(pad, list_top + 60.0, inner_w, 28.0), 13.0, 500, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        } else {
            for (i, app) in filtered.iter().enumerate() {
                let r = i / cols;
                let c = i % cols;
                let rc = UiRect::new(pad + c as f32 * (cw + gap), y + r as f32 * ch, cw, ch);
                draw_app_tile(rt, app, rc, &mut st.img_cache, hits);
            }
        }
        let rows = (filtered.len() + cols - 1) / cols;
        y += rows as f32 * ch + 12.0;
    }

    unsafe {
        rt.PopAxisAlignedClip();
    }

    st.max_scroll = (y + st.scroll_y - (h - footer_h)).max(0.0);

    // Seamless Smooth glass footer bar
    let fy = h - footer_h;
    draw_line(rt, pad, fy, w - pad, fy, pal.border_subtle, 1.0);

    let av_cx = pad + 15.0;
    let av_cy = fy + footer_h * 0.5;
    fill_ellipse(rt, av_cx, av_cy, 15.0, pal.accent);
    let init = st
        .start_username
        .chars()
        .next()
        .unwrap_or('V')
        .to_uppercase()
        .to_string();
    draw_text(rt, d2d, &init, UiRect::new(av_cx - 15.0, av_cy - 15.0, 30.0, 30.0), 13.0, 600, pal.on_accent, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_text(rt, d2d, &st.start_username, UiRect::new(pad + 40.0, fy, 180.0, footer_h), 13.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

    let btn_y = fy + (footer_h - 36.0) * 0.5;
    let b_pwr = UiRect::new(w - pad - 36.0, btn_y, 36.0, 36.0);
    let b_lck = UiRect::new(b_pwr.x - 40.0, btn_y, 36.0, 36.0);
    let b_set = UiRect::new(b_lck.x - 40.0, btn_y, 36.0, 36.0);
    draw_icon_button(rt, d2d, b_set, "\u{E713}", pal, is_hov(hover, b_set), false);
    draw_icon_button(rt, d2d, b_lck, "\u{E72E}", pal, is_hov(hover, b_lck), false);
    draw_icon_button(rt, d2d, b_pwr, "\u{E7E8}", pal, is_hov(hover, b_pwr), false);
    hits.push((b_set, FlyoutAction::OpenSettings));
    hits.push((b_lck, FlyoutAction::LockScreen));
    hits.push((b_pwr, FlyoutAction::PowerSleep));
}

// =====================================================================
// 2. Home Hub / Calendar (Smooth Image 3: greeting + big clock, media card,
//    segmented tabs, week/month toggle calendar, quick-add input)
// =====================================================================
pub fn render_calendar(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let pad = 18.0;
    let inner_w = w - pad * 2.0;
    let mut y = 16.0 - st.scroll_y;

    // Top drag strip
    hits.push((UiRect::new(0.0, 0.0, w, 56.0), FlyoutAction::DragHeader));

    // Greeting + date left, Big clock + Settings gear right
    let now = Local::now();
    let greet = home_greeting(&st.cfg.greeting_name);
    let date_sub = vn_long_date(now.date_naive());
    let clock_s = if st.cfg.clock_24h {
        format!("{:02}:{:02}", now.hour(), now.minute())
    } else {
        let (pm, h12) = now.hour12();
        format!("{h12}:{:02} {}", now.minute(), if pm { "CH" } else { "SA" })
    };

    let b_set = UiRect::new(w - pad - 32.0, y + 6.0, 32.0, 32.0);
    draw_icon_button(rt, d2d, b_set, "\u{E713}", pal, is_hov(hover, b_set), false);
    hits.push((b_set, FlyoutAction::OpenSettings));

    let clk_w = d2d.measure_text_width(&clock_s, 26.0, 600) + 10.0;
    let clk_rc = UiRect::new(b_set.x - clk_w - 6.0, y + 2.0, clk_w, 40.0);
    draw_text(rt, d2d, &clock_s, clk_rc, 26.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

    let left_w = (clk_rc.x - pad - 10.0).max(120.0);
    draw_text(rt, d2d, &greet, UiRect::new(pad, y + 2.0, left_w, 26.0), 18.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_text(rt, d2d, &date_sub, UiRect::new(pad, y + 28.0, left_w, 18.0), 12.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    y += 56.0;

    // Optional Now Playing Media Card (Smooth horizontal accent gradient)
    if st.media.has_media {
        let mc = UiRect::new(pad, y, inner_w, 98.0);
        fill_round_rect_gradient(
            rt,
            mc,
            18.0,
            pal.accent.with_alpha(if pal.is_dark { 0.24 } else { 0.16 }),
            pal.accent.with_alpha(if pal.is_dark { 0.06 } else { 0.04 }),
            true,
        );
        let art = UiRect::new(mc.x + 12.0, mc.y + 18.0, 62.0, 62.0);
        let mut drew_art = false;
        if let Some(uri) = st.media.thumbnail_data_uri.as_deref() {
            if let Some((bmp, iw_f, ih_f)) = st.img_cache.get_or_create_bitmap(uri, rt, st.rt_gen) {
                draw_bitmap_rounded_cover(rt, d2d, &bmp, iw_f, ih_f, art, 13.0);
                drew_art = true;
            }
        }
        if !drew_art {
            fill_round_rect(rt, art, 13.0, pal.control_subtle);
            draw_icon(rt, d2d, "\u{E8D6}", art, 20.0, pal.accent);
        }

        let mx = art.x + art.w + 14.0;
        let mw = (mc.x + mc.w - mx - 14.0).max(60.0);
        let artist_s = if st.media.artist.is_empty() {
            pretty_app_name(&st.media.app_id)
        } else {
            st.media.artist.clone()
        };
        draw_text(rt, d2d, &st.media.title, UiRect::new(mx, mc.y + 14.0, mw, 20.0), 14.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_text(rt, d2d, &artist_s, UiRect::new(mx, mc.y + 34.0, mw, 16.0), 12.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        if st.media.duration_secs > 0.0 {
            let pct = (st.media.position_secs / st.media.duration_secs).clamp(0.0, 1.0) as f32;
            draw_progress_bar(rt, UiRect::new(mx, mc.y + 55.0, mw, 3.5), pct, pal.accent, pal.progress_track);
        }

        let by = mc.y + 62.0;
        let mid_x = mx + mw * 0.5;
        let bp = UiRect::new(mid_x - 54.0, by, 30.0, 30.0);
        let bt = UiRect::new(mid_x - 15.0, by, 30.0, 30.0);
        let bn = UiRect::new(mid_x + 24.0, by, 30.0, 30.0);
        draw_icon_button(rt, d2d, bp, "\u{F8AC}", pal, is_hov(hover, bp), false);
        fill_ellipse(rt, bt.x + 15.0, bt.y + 15.0, 15.0, pal.text_primary);
        draw_icon(
            rt,
            d2d,
            if st.media.status == "playing" { "\u{F8AE}" } else { "\u{F5B0}" },
            bt,
            13.0,
            if pal.is_dark { RgbColor::rgb_hex(0x111114) } else { RgbColor::rgb_hex(0xFFFFFF) },
        );
        draw_icon_button(rt, d2d, bn, "\u{F8AD}", pal, is_hov(hover, bn), false);
        hits.push((bp, FlyoutAction::MediaPrev));
        hits.push((bt, FlyoutAction::MediaPlayPause));
        hits.push((bn, FlyoutAction::MediaNext));
        y += 108.0;
    }

    // Smooth Segmented Tabs: Mục đã lưu | Việc cần làm | Sự kiện
    let todo_open = st.calendar.todos.iter().filter(|t| !t.done).count();
    let ev_cnt = st.calendar.events.len();
    let lbl_todo = if todo_open > 0 { format!("Việc cần làm  {todo_open}") } else { "Việc cần làm".into() };
    let lbl_ev = if ev_cnt > 0 { format!("Sự kiện  {ev_cnt}") } else { "Sự kiện".into() };
    let tab_idx = match st.cal_tab.as_str() {
        "todo" => 1,
        "events" => 2,
        _ => 0,
    };
    let tab_rects = draw_segmented_control(
        rt,
        d2d,
        UiRect::new(pad, y, inner_w, 36.0),
        &["Mục đã lưu", &lbl_todo, &lbl_ev],
        tab_idx,
        pal,
        hover,
    );
    if tab_rects.len() == 3 {
        hits.push((tab_rects[0], FlyoutAction::CalSetTab("stash".into())));
        hits.push((tab_rects[1], FlyoutAction::CalSetTab("todo".into())));
        hits.push((tab_rects[2], FlyoutAction::CalSetTab("events".into())));
    }
    y += 46.0;

    // Tab body
    match st.cal_tab.as_str() {
        "todo" => {
            let inp = UiRect::new(pad, y, inner_w - 68.0, 34.0);
            fill_round_rect(rt, inp, 12.0, pal.well);
            let txt = if matches!(st.edit_target, Some(EditTarget::CalTodo)) {
                st.edit_text.as_str()
            } else {
                "+ Thêm việc cần làm..."
            };
            draw_text(rt, d2d, txt, UiRect::new(inp.x + 12.0, inp.y, inp.w - 20.0, inp.h), 12.5, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((inp, FlyoutAction::StartEdit(EditTarget::CalTodo, inp, String::new(), false)));
            let b_add = UiRect::new(inp.x + inp.w + 8.0, y, 60.0, 34.0);
            draw_button(rt, d2d, b_add, "Thêm", pal, true, is_hov(hover, b_add));
            hits.push((b_add, FlyoutAction::AddTodo));
            y += 42.0;

            if st.calendar.todos.is_empty() {
                draw_text(rt, d2d, "Đã hoàn thành tất cả", UiRect::new(pad, y + 20.0, inner_w, 24.0), 12.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                y += 72.0;
            } else {
                for td in st.calendar.todos.iter().take(6) {
                    let rc = UiRect::new(pad, y, inner_w, 36.0);
                    if is_hov(hover, rc) {
                        fill_round_rect(rt, rc, 10.0, pal.glow);
                    }
                    let chk = UiRect::new(pad + 8.0, y + 9.0, 18.0, 18.0);
                    if td.done {
                        fill_round_rect(rt, chk, 6.0, pal.accent);
                        draw_icon(rt, d2d, "\u{E73E}", chk, 10.0, pal.on_accent);
                    } else {
                        draw_round_rect(rt, chk, 6.0, pal.text_muted, 1.5);
                    }
                    draw_text(rt, d2d, &td.text, UiRect::new(pad + 36.0, y, inner_w - 72.0, 36.0), 12.5, 400, if td.done { pal.text_muted } else { pal.text_primary }, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    let bd = UiRect::new(w - pad - 30.0, y + 5.0, 26.0, 26.0);
                    draw_icon_button(rt, d2d, bd, "\u{E711}", pal, is_hov(hover, bd), false);
                    hits.push((rc, FlyoutAction::ToggleTodo(td.id.clone())));
                    hits.push((bd, FlyoutAction::DeleteTodo(td.id.clone())));
                    y += 38.0;
                }
                y += 8.0;
            }
        }
        "events" => {
            let b_sync = UiRect::new(w - pad - 30.0, y, 30.0, 30.0);
            let b_wcal = UiRect::new(b_sync.x - 34.0, y, 30.0, 30.0);
            let g_btn = UiRect::new(pad, y, (b_wcal.x - pad - 8.0).max(120.0), 30.0);
            let glbl = if st.calendar.google.connected { "Ngắt Google Calendar" } else { "Liên kết Google Calendar" };
            draw_button(rt, d2d, g_btn, glbl, pal, false, is_hov(hover, g_btn));
            draw_icon_button(rt, d2d, b_wcal, "\u{E787}", pal, is_hov(hover, b_wcal), false);
            draw_icon_button(rt, d2d, b_sync, "\u{E72C}", pal, is_hov(hover, b_sync), false);
            hits.push((g_btn, if st.calendar.google.connected { FlyoutAction::DisconnectGoogleCal } else { FlyoutAction::ConnectGoogleCal }));
            hits.push((b_wcal, FlyoutAction::OpenWinCalendar));
            hits.push((b_sync, FlyoutAction::SyncGoogleCal));
            y += 38.0;

            let day_evs: Vec<_> = st.calendar.events.iter().filter(|e| e.date == st.cal_selected_date || st.cal_selected_date.is_empty()).collect();
            if day_evs.is_empty() {
                draw_text(rt, d2d, "Không có lịch nào", UiRect::new(pad, y + 18.0, inner_w, 24.0), 12.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                y += 66.0;
            } else {
                for ev in day_evs.iter().take(5) {
                    let rc = UiRect::new(pad, y, inner_w, 40.0);
                    draw_card(rt, rc, 11.0, pal, is_hov(hover, rc));
                    fill_round_rect(rt, UiRect::new(rc.x + 8.0, rc.y + 8.0, 3.0, rc.h - 16.0), 1.5, pal.accent);
                    draw_text(rt, d2d, if ev.time.is_empty() { "Cả ngày" } else { &ev.time }, UiRect::new(rc.x + 18.0, rc.y, 60.0, rc.h), 12.0, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    draw_text(rt, d2d, &ev.title, UiRect::new(rc.x + 80.0, rc.y, rc.w - 140.0, rc.h), 12.5, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    let b_ex = UiRect::new(w - pad - 60.0, y + 7.0, 26.0, 26.0);
                    let b_dl = UiRect::new(w - pad - 30.0, y + 7.0, 26.0, 26.0);
                    draw_icon_button(rt, d2d, b_ex, "\u{EDE1}", pal, is_hov(hover, b_ex), false);
                    draw_icon_button(rt, d2d, b_dl, "\u{E711}", pal, is_hov(hover, b_dl), false);
                    hits.push((b_ex, FlyoutAction::ExportCalEvent(ev.id.clone())));
                    hits.push((b_dl, FlyoutAction::DeleteCalEvent(ev.id.clone())));
                    y += 44.0;
                }
                y += 6.0;
            }
        }
        _ => {
            // "Mục đã lưu": combine Stash + recent Clipboard items cleanly (Smooth Image 3)
            let mut count = 0usize;
            for si in st.calendar.stash.iter().take(6) {
                let rc = UiRect::new(pad, y, inner_w, 44.0);
                if is_hov(hover, rc) {
                    fill_round_rect(rt, rc, 12.0, pal.glow);
                }
                let badge = UiRect::new(pad + 6.0, y + 6.0, 32.0, 32.0);
                fill_round_rect(rt, badge, 9.0, pal.control_subtle);
                draw_text(rt, d2d, "AA", badge, 11.0, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                draw_text(rt, d2d, &si.value, UiRect::new(pad + 48.0, y, inner_w - 134.0, 44.0), 12.5, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                draw_text(rt, d2d, &si.created_at, UiRect::new(w - pad - 82.0, y, 48.0, 44.0), 11.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                let bd = UiRect::new(w - pad - 30.0, y + 9.0, 26.0, 26.0);
                draw_icon_button(rt, d2d, bd, "\u{E711}", pal, is_hov(hover, bd), false);
                hits.push((rc, FlyoutAction::CopyText(si.value.clone())));
                hits.push((bd, FlyoutAction::DeleteStash(si.id.clone())));
                y += 46.0;
                count += 1;
            }
            if count < 6 {
                for ci in st.clipboard_items.iter().take(6 - count) {
                    let rc = UiRect::new(pad, y, inner_w, 44.0);
                    if is_hov(hover, rc) {
                        fill_round_rect(rt, rc, 12.0, pal.glow);
                    }
                    let badge = UiRect::new(pad + 6.0, y + 6.0, 32.0, 32.0);
                    fill_round_rect(rt, badge, 9.0, pal.control_subtle);
                    if ci.kind == "image" {
                        draw_icon(rt, d2d, "\u{E8B9}", badge, 14.0, pal.text_secondary);
                    } else {
                        draw_text(rt, d2d, "AA", badge, 11.0, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    }
                    draw_text(rt, d2d, &ci.preview, UiRect::new(pad + 48.0, y, inner_w - 134.0, 44.0), 12.5, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    draw_text(rt, d2d, &ci.subtitle, UiRect::new(w - pad - 86.0, y, 52.0, 44.0), 10.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                    let bd = UiRect::new(w - pad - 30.0, y + 9.0, 26.0, 26.0);
                    draw_icon_button(rt, d2d, bd, "\u{E711}", pal, is_hov(hover, bd), false);
                    hits.push((rc, FlyoutAction::CopyClipItem(ci.id.clone())));
                    hits.push((bd, FlyoutAction::DeleteClipItem(ci.id.clone())));
                    y += 46.0;
                    count += 1;
                }
            }
            if count == 0 {
                draw_text(rt, d2d, "Chưa có mục nào được lưu", UiRect::new(pad, y + 24.0, inner_w, 24.0), 12.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                y += 88.0;
            } else {
                y += 8.0;
            }
        }
    }

    // Calendar section (Smooth: clickable month header toggles 1-week strip vs full month)
    let m_hdr = UiRect::new(pad, y, 168.0, 32.0);
    let m_txt = format!("Tháng {}, {}  {}", st.cal_month, st.cal_year, if st.cal_full_month { "▴" } else { "▾" });
    draw_text(rt, d2d, &m_txt, m_hdr, 13.5, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    hits.push((m_hdr, FlyoutAction::ToggleCalMonth));

    let bn = UiRect::new(w - pad - 28.0, y + 2.0, 28.0, 28.0);
    let bp = UiRect::new(bn.x - 32.0, y + 2.0, 28.0, 28.0);
    draw_icon_button(rt, d2d, bp, "\u{E76B}", pal, is_hov(hover, bp), false);
    draw_icon_button(rt, d2d, bn, "\u{E76C}", pal, is_hov(hover, bn), false);
    hits.push((bp, FlyoutAction::CalPrevMonth));
    hits.push((bn, FlyoutAction::CalNextMonth));
    if !st.calendar.today_lunar.text.is_empty() {
        draw_text(rt, d2d, &st.calendar.today_lunar.text, UiRect::new(pad + 170.0, y, bp.x - (pad + 176.0), 32.0), 10.5, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    }
    y += 34.0;

    let cell_w = inner_w / 7.0;
    for (i, d) in ["T2", "T3", "T4", "T5", "T6", "T7", "CN"].iter().enumerate() {
        draw_text(rt, d2d, d, UiRect::new(pad + i as f32 * cell_w, y, cell_w, 18.0), 11.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    }
    y += 22.0;

    let today_iso = now.format("%Y-%m-%d").to_string();
    if st.cal_full_month {
        if let Some(first) = NaiveDate::from_ymd_opt(st.cal_year, st.cal_month, 1) {
            let start_col = first.weekday().num_days_from_monday() as i32;
            let next_m = if st.cal_month == 12 {
                NaiveDate::from_ymd_opt(st.cal_year + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(st.cal_year, st.cal_month + 1, 1)
            };
            let days_in_month = next_m.map(|n| (n - first).num_days() as i32).unwrap_or(30);
            let cell_h = 38.0;
            let rows = (start_col + days_in_month + 6) / 7;
            for d in 1..=days_in_month {
                let idx = start_col + d - 1;
                let r = idx / 7;
                let c = idx % 7;
                let iso = format!("{:04}-{:02}-{:02}", st.cal_year, st.cal_month, d);
                let cell = UiRect::new(pad + c as f32 * cell_w, y + r as f32 * cell_h, cell_w, cell_h);
                let q = UiRect::new(cell.x + (cell.w - 34.0) * 0.5, cell.y + 2.0, 34.0, 34.0);
                let sel = st.cal_selected_date == iso;
                let is_today = iso == today_iso;
                let has_ev = st.calendar.events.iter().any(|e| e.date == iso);
                if sel {
                    fill_round_rect(rt, q, 11.0, pal.accent);
                } else if is_today {
                    draw_round_rect(rt, q, 11.0, pal.accent, 1.5);
                } else if is_hov(hover, q) {
                    fill_round_rect(rt, q, 11.0, pal.glow);
                }
                draw_text(rt, d2d, &d.to_string(), q, 13.0, 600, if sel { pal.on_accent } else { pal.text_primary }, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                if has_ev {
                    fill_ellipse(rt, q.x + q.w * 0.5, q.y + q.h - 5.5, 1.8, if sel { pal.on_accent } else { pal.accent });
                }
                hits.push((q, FlyoutAction::CalSelectDate(iso)));
            }
            y += rows as f32 * cell_h + 10.0;
        }
    } else {
        // Compact 1-week strip centered on selected date (Smooth Image 3)
        let sel_date = NaiveDate::parse_from_str(&st.cal_selected_date, "%Y-%m-%d")
            .unwrap_or_else(|_| now.date_naive());
        let monday = sel_date - Duration::days(sel_date.weekday().num_days_from_monday() as i64);
        for i in 0..7i64 {
            let d = monday + Duration::days(i);
            let iso = d.format("%Y-%m-%d").to_string();
            let cell = UiRect::new(pad + i as f32 * cell_w, y, cell_w, 38.0);
            let q = UiRect::new(cell.x + (cell.w - 34.0) * 0.5, cell.y + 2.0, 34.0, 34.0);
            let sel = st.cal_selected_date == iso;
            let is_today = iso == today_iso;
            let has_ev = st.calendar.events.iter().any(|e| e.date == iso);
            if sel {
                fill_round_rect(rt, q, 11.0, pal.accent);
            } else if is_today {
                draw_round_rect(rt, q, 11.0, pal.accent, 1.5);
            } else if is_hov(hover, q) {
                fill_round_rect(rt, q, 11.0, pal.glow);
            }
            draw_text(rt, d2d, &d.day().to_string(), q, 13.0, 600, if sel { pal.on_accent } else { pal.text_primary }, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            if has_ev {
                fill_ellipse(rt, q.x + q.w * 0.5, q.y + q.h - 5.5, 1.8, if sel { pal.on_accent } else { pal.accent });
            }
            hits.push((q, FlyoutAction::CalSelectDate(iso)));
        }
        y += 48.0;
    }

    // Bottom quick-add event input (Smooth Image 3)
    let inp = UiRect::new(pad, y, inner_w, 38.0);
    fill_round_rect(rt, inp, 13.0, pal.well);
    draw_icon(rt, d2d, "\u{E710}", UiRect::new(inp.x + 10.0, inp.y, 22.0, 38.0), 13.0, pal.text_secondary);
    let ev_txt = if matches!(st.edit_target, Some(EditTarget::CalEventTitle)) {
        st.edit_text.as_str()
    } else {
        "Thêm vào hôm nay: ăn trưa 12:30"
    };
    draw_text(
        rt,
        d2d,
        ev_txt,
        UiRect::new(inp.x + 36.0, inp.y, inp.w - 104.0, 38.0),
        12.5,
        400,
        if matches!(st.edit_target, Some(EditTarget::CalEventTitle)) { pal.text_primary } else { pal.text_muted },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
    hits.push((inp, FlyoutAction::StartEdit(EditTarget::CalEventTitle, UiRect::new(inp.x + 34.0, inp.y + 6.0, inp.w - 100.0, 26.0), String::new(), false)));
    if matches!(st.edit_target, Some(EditTarget::CalEventTitle)) {
        let b_add = UiRect::new(inp.x + inp.w - 60.0, inp.y + 5.0, 54.0, 28.0);
        draw_button(rt, d2d, b_add, "Lưu", pal, true, is_hov(hover, b_add));
        hits.push((b_add, FlyoutAction::AddCalEvent));
    }
    y += 46.0;

    st.max_scroll = (y + st.scroll_y - h + 14.0).max(0.0);
}

// =====================================================================
// 3. Clipboard Manager (Smooth Image 2: pill search + segments, 2-col split
//    list with accent outline ring + large right preview card)
// =====================================================================
pub fn render_clipboard(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let pad = 18.0;
    let inner_w = w - pad * 2.0;

    // Top bar: Clear button + pill search + segmented filter
    hits.push((UiRect::new(0.0, 0.0, w, 16.0), FlyoutAction::DragHeader));
    let top_y = 16.0;
    let top_h = 40.0;

    let b_clr = UiRect::new(pad, top_y, 40.0, top_h);
    fill_round_rect(rt, b_clr, 12.0, if is_hov(hover, b_clr) { pal.control_hover } else { pal.well });
    draw_icon(rt, d2d, "\u{E74D}", b_clr, 15.0, pal.text_secondary);
    hits.push((b_clr, FlyoutAction::ClearClipboard));

    let b_ref = UiRect::new(b_clr.x + b_clr.w + 6.0, top_y, 40.0, top_h);
    fill_round_rect(rt, b_ref, 12.0, if is_hov(hover, b_ref) { pal.control_hover } else { pal.well });
    draw_icon(rt, d2d, "\u{E72C}", b_ref, 14.5, pal.text_secondary);
    hits.push((b_ref, FlyoutAction::RefreshClipboard));

    let seg_w = (inner_w * 0.42).clamp(240.0, 320.0);
    let seg_rc = UiRect::new(w - pad - seg_w, top_y, seg_w, top_h);
    let f_idx = match st.clip_filter.as_str() {
        "image" => 1,
        "text" => 2,
        "file" => 3,
        _ => 0,
    };
    let s_rects = draw_segmented_control(
        rt,
        d2d,
        seg_rc,
        &["Tất cả", "Hình ảnh", "Văn bản", "Tệp"],
        f_idx,
        pal,
        hover,
    );
    if s_rects.len() == 4 {
        hits.push((s_rects[0], FlyoutAction::SetClipFilter("all".into())));
        hits.push((s_rects[1], FlyoutAction::SetClipFilter("image".into())));
        hits.push((s_rects[2], FlyoutAction::SetClipFilter("text".into())));
        hits.push((s_rects[3], FlyoutAction::SetClipFilter("file".into())));
    }

    let inp_x = b_ref.x + b_ref.w + 8.0;
    let inp_w = (seg_rc.x - inp_x - 10.0).max(120.0);
    let inp = UiRect::new(inp_x, top_y, inp_w, top_h);
    fill_round_rect(rt, inp, 13.0, if matches!(st.edit_target, Some(EditTarget::ClipSearch)) { pal.raised } else { pal.well });
    draw_icon(rt, d2d, "\u{E721}", UiRect::new(inp.x + 10.0, inp.y, 22.0, top_h), 14.0, pal.text_secondary);
    let q_lbl = if st.clip_query.is_empty() { "Tìm kiếm những gì bạn đã sao chép" } else { st.clip_query.as_str() };
    draw_text(rt, d2d, q_lbl, UiRect::new(inp.x + 36.0, inp.y, inp.w - 44.0, top_h), 12.5, 400, if st.clip_query.is_empty() { pal.text_muted } else { pal.text_primary }, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    hits.push((inp, FlyoutAction::StartEdit(EditTarget::ClipSearch, UiRect::new(inp.x + 34.0, inp.y + 6.0, inp.w - 42.0, 28.0), st.clip_query.clone(), false)));

    let ql = st.clip_query.trim().to_lowercase();
    let filtered: Vec<_> = st
        .clipboard_items
        .iter()
        .filter(|it| {
            let match_q = ql.is_empty() || it.preview.to_lowercase().contains(&ql);
            let match_f = match st.clip_filter.as_str() {
                "image" => it.kind == "image",
                "text" => it.kind == "text" || it.kind == "link",
                "file" => it.kind == "file" || it.kind == "files",
                _ => true,
            };
            match_q && match_f
        })
        .cloned()
        .collect();

    if st.clip_selected >= filtered.len() {
        st.clip_selected = filtered.len().saturating_sub(1);
    }

    let body_y = top_y + top_h + 12.0;
    let footer_h = 34.0;
    let body_h = (h - body_y - footer_h - 6.0).max(120.0);
    let list_w = (inner_w - 14.0) * 0.54;
    let prev_x = pad + list_w + 14.0;
    let prev_w = (inner_w - list_w - 14.0).max(180.0);

    // Left list
    let row_h = 54.0;
    let clip_rc = UiRect::new(pad - 2.0, body_y, list_w + 4.0, body_h);
    unsafe {
        rt.PushAxisAlignedClip(&clip_rc.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    let mut y = body_y - st.scroll_y;
    for (i, item) in filtered.iter().enumerate() {
        let rc = UiRect::new(pad, y, list_w, row_h);
        if rc.y + rc.h >= body_y - 2.0 && rc.y <= body_y + body_h + 2.0 {
            let sel = i == st.clip_selected;
            if sel {
                fill_round_rect(rt, rc, 13.0, pal.card_surface_hover);
                draw_round_rect(rt, rc, 13.0, pal.accent, 1.5);
            } else if is_hov(hover, rc) {
                fill_round_rect(rt, rc, 13.0, pal.glow);
            }
            let badge = UiRect::new(rc.x + 8.0, rc.y + 7.0, 40.0, 40.0);
            fill_round_rect(rt, badge, 10.0, pal.control_subtle);
            if item.kind == "image" {
                draw_icon(rt, d2d, "\u{E8B9}", badge, 16.0, pal.text_secondary);
            } else {
                draw_text(rt, d2d, "AA", badge, 12.0, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            }
            draw_text(rt, d2d, &item.preview, UiRect::new(rc.x + 58.0, rc.y + 9.0, rc.w - 86.0, 18.0), 12.5, if item.kind == "text" { 400 } else { 600 }, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            draw_text(rt, d2d, &item.subtitle, UiRect::new(rc.x + 58.0, rc.y + 28.0, rc.w - 86.0, 16.0), 11.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            if item.pinned {
                draw_icon(rt, d2d, "\u{E718}", UiRect::new(rc.x + rc.w - 24.0, rc.y, 18.0, row_h), 12.0, pal.accent);
            }
            hits.push((rc, FlyoutAction::SelectClipItem(i)));
        }
        y += row_h + 2.0;
    }
    unsafe {
        rt.PopAxisAlignedClip();
    }
    st.max_scroll = (y + st.scroll_y - (body_y + body_h)).max(0.0);

    // Right preview card
    let p_rc = UiRect::new(prev_x, body_y, prev_w, body_h);
    draw_card(rt, p_rc, 16.0, pal, false);
    if let Some(sel_item) = filtered.get(st.clip_selected) {
        let p_in = UiRect::new(p_rc.x + 16.0, p_rc.y + 16.0, p_rc.w - 32.0, p_rc.h - 32.0);
        let btn_y = p_in.y + p_in.h - 36.0;
        let b_del = UiRect::new(p_in.x + p_in.w - 34.0, btn_y, 34.0, 34.0);
        let b_pin = UiRect::new(b_del.x - 38.0, btn_y, 34.0, 34.0);
        let b_copy = UiRect::new(p_in.x, btn_y, (b_pin.x - p_in.x - 8.0).max(80.0), 34.0);
        draw_button(rt, d2d, b_copy, "Sao chép", pal, true, is_hov(hover, b_copy));
        draw_icon_button(rt, d2d, b_pin, "\u{E718}", pal, is_hov(hover, b_pin), sel_item.pinned);
        draw_icon_button(rt, d2d, b_del, "\u{E74D}", pal, is_hov(hover, b_del), false);

        let main_act = if sel_item.kind == "image" {
            if let Some(fp) = &sel_item.file_path {
                FlyoutAction::OpenClipImage(fp.clone())
            } else {
                FlyoutAction::CopyClipItem(sel_item.id.clone())
            }
        } else {
            FlyoutAction::CopyClipItem(sel_item.id.clone())
        };
        hits.push((b_copy, main_act));
        hits.push((b_pin, FlyoutAction::PinClipItem(sel_item.id.clone())));
        hits.push((b_del, FlyoutAction::DeleteClipItem(sel_item.id.clone())));

        draw_text(rt, d2d, &sel_item.subtitle, UiRect::new(p_in.x, btn_y - 26.0, p_in.w, 18.0), 11.5, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

        let content_rc = UiRect::new(p_in.x + 6.0, p_in.y + 8.0, p_in.w - 12.0, (btn_y - p_in.y - 42.0).max(40.0));
        if sel_item.kind == "image" {
            let ic_box = UiRect::new(content_rc.x + (content_rc.w - 72.0) * 0.5, content_rc.y + (content_rc.h - 72.0) * 0.5, 72.0, 72.0);
            fill_round_rect(rt, ic_box, 16.0, pal.control_subtle);
            draw_icon(rt, d2d, "\u{E8B9}", ic_box, 28.0, pal.text_secondary);
        } else {
            let short = sel_item.preview.chars().count() <= 100;
            draw_text(
                rt,
                d2d,
                &sel_item.preview,
                content_rc,
                if short { 16.0 } else { 13.0 },
                400,
                pal.text_primary,
                if short { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING },
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                true,
            );
        }
    } else {
        draw_text(rt, d2d, "Chưa có mục nào", p_rc, 13.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    }

    // Bottom keycap footer (Smooth Image 2)
    let fy = h - footer_h + 4.0;
    let keycap = UiRect::new(pad, fy + 2.0, 34.0, 20.0);
    fill_round_rect(rt, keycap, 6.0, pal.control_subtle);
    draw_text(rt, d2d, "Esc", keycap, 10.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
    draw_text(rt, d2d, "Đóng", UiRect::new(keycap.x + keycap.w + 7.0, fy + 2.0, 60.0, 20.0), 11.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

    draw_text(rt, d2d, &format!("{} mục", filtered.len()), UiRect::new(w - pad - 80.0, fy + 2.0, 80.0, 20.0), 11.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
}

// =====================================================================
// 4. Settings (Smooth: clean sidebar, borderless cards, segmented controls,
//    inline pill sliders including 30%-100% Glass Tint & Acrylic/Mica/Solid)
// =====================================================================
pub fn render_settings(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    st: &mut FlyoutState,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    hits: &mut Vec<(UiRect, FlyoutAction)>,
) {
    let hover = st.hover_pt;
    let sidebar_w = 200.0;

    // Sidebar
    hits.push((UiRect::new(0.0, 0.0, w, 40.0), FlyoutAction::DragHeader));
    draw_line(rt, sidebar_w, 16.0, sidebar_w, h - 16.0, pal.border_subtle, 1.0);
    draw_text(rt, d2d, "Vela Settings", UiRect::new(20.0, 18.0, sidebar_w - 32.0, 28.0), 16.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);

    let tabs = [
        ("general", "\u{E713}", "Chung"),
        ("dock", "\u{E8A9}", "Dock"),
        ("appearance", "\u{E790}", "Giao diện"),
        ("modules", "\u{E74C}", "Mô-đun"),
        ("updates", "\u{E895}", "Cập nhật"),
    ];
    let mut ty = 60.0;
    for (id, ic, lbl) in tabs {
        let rc = UiRect::new(12.0, ty, sidebar_w - 24.0, 38.0);
        let active = st.settings_tab == id;
        if active {
            fill_round_rect(rt, rc, 12.0, pal.raised);
        } else if is_hov(hover, rc) {
            fill_round_rect(rt, rc, 12.0, pal.glow);
        }
        draw_icon(rt, d2d, ic, UiRect::new(rc.x + 10.0, rc.y, 24.0, rc.h), 15.0, if active { pal.accent } else { pal.text_secondary });
        draw_text(rt, d2d, lbl, UiRect::new(rc.x + 38.0, rc.y, rc.w - 46.0, rc.h), 13.0, if active { 600 } else { 400 }, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        hits.push((rc, FlyoutAction::SettingsTab(id.into())));
        ty += 42.0;
    }

    let b_quit = UiRect::new(14.0, h - 48.0, sidebar_w - 28.0, 34.0);
    draw_button(rt, d2d, b_quit, "Thoát Vela", pal, false, is_hov(hover, b_quit));
    hits.push((b_quit, FlyoutAction::QuitApp));

    // Close X
    let bx = UiRect::new(w - 46.0, 16.0, 32.0, 32.0);
    draw_icon_button(rt, d2d, bx, "\u{E711}", pal, is_hov(hover, bx), false);
    hits.push((bx, FlyoutAction::Close));

    // Main content column
    let cx = sidebar_w + 24.0;
    let cw = (w - cx - 24.0).max(200.0);
    let mut y = 20.0 - st.scroll_y;

    let toggle_row = |rt: &ID2D1RenderTarget, y: f32, lbl: &str, val: bool, key: &'static str, hits: &mut Vec<(UiRect, FlyoutAction)>| -> f32 {
        let rc = UiRect::new(cx, y, cw, 46.0);
        draw_card(rt, rc, 14.0, pal, is_hov(hover, rc));
        draw_text(rt, d2d, lbl, UiRect::new(cx + 16.0, y, cw - 78.0, 46.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        draw_toggle_switch(rt, UiRect::new(cx + cw - 58.0, y + 11.0, 42.0, 24.0), val, pal);
        hits.push((rc, FlyoutAction::ToggleCfgBool(key)));
        52.0
    };

    let slider_row = |rt: &ID2D1RenderTarget, y: f32, lbl: &str, val_s: &str, frac: f32, kind: SliderKind, hits: &mut Vec<(UiRect, FlyoutAction)>| -> f32 {
        let rc = UiRect::new(cx, y, cw, 48.0);
        draw_card(rt, rc, 14.0, pal, false);
        draw_text(rt, d2d, lbl, UiRect::new(cx + 16.0, y, cw - 230.0, 48.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let sl = UiRect::new(cx + cw - 206.0, y + 10.0, 140.0, 28.0);
        draw_pill_slider(rt, d2d, sl, frac, None, pal, is_hov(hover, sl));
        draw_text(rt, d2d, val_s, UiRect::new(cx + cw - 60.0, y, 44.0, 48.0), 12.5, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        hits.push((sl, FlyoutAction::Slider(kind, sl)));
        54.0
    };

    let seg_row = |rt: &ID2D1RenderTarget, y: f32, lbl: &str, seg_w: f32, items: &[&str], active_idx: usize| -> (f32, Vec<UiRect>) {
        let rc = UiRect::new(cx, y, cw, 50.0);
        draw_card(rt, rc, 14.0, pal, false);
        draw_text(rt, d2d, lbl, UiRect::new(cx + 16.0, y, (cw - seg_w - 36.0).max(80.0), 50.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
        let s_rc = UiRect::new(cx + cw - seg_w - 10.0, y + 8.0, seg_w, 34.0);
        let rects = draw_segmented_control(rt, d2d, s_rc, items, active_idx, pal, hover);
        (56.0, rects)
    };

    match st.settings_tab.as_str() {
        "general" => {
            draw_text(rt, d2d, "Cài đặt chung", UiRect::new(cx, y, cw - 40.0, 30.0), 20.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 42.0;

            let lang_codes = ["vi", "en", "ja", "ko", "zh"];
            let li = lang_codes.iter().position(|&c| c == st.cfg.language).unwrap_or(0);
            let (dy, lr) = seg_row(rt, y, "Ngôn ngữ", 240.0, &["VI", "EN", "JA", "KO", "ZH"], li);
            for (i, r) in lr.into_iter().enumerate() {
                hits.push((r, FlyoutAction::SetLanguage(lang_codes[i].into())));
            }
            y += dy;

            let g_rc = UiRect::new(cx, y, cw, 48.0);
            draw_card(rt, g_rc, 14.0, pal, false);
            draw_text(rt, d2d, "Tên hiển thị", UiRect::new(cx + 16.0, y, 130.0, 48.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let ginp = UiRect::new(cx + cw - 220.0, y + 8.0, 208.0, 32.0);
            fill_round_rect(rt, ginp, 11.0, pal.well);
            let gtxt = if matches!(st.edit_target, Some(EditTarget::SettingsGreeting)) { &st.edit_text } else { &st.cfg.greeting_name };
            draw_text(rt, d2d, gtxt, UiRect::new(ginp.x + 12.0, ginp.y, ginp.w - 24.0, 32.0), 12.5, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((ginp, FlyoutAction::StartEdit(EditTarget::SettingsGreeting, ginp, st.cfg.greeting_name.clone(), false)));
            y += 54.0;

            y += toggle_row(rt, y, "Khởi động cùng Windows", st.cfg.start_with_windows, "start_with_windows", hits);
            y += toggle_row(rt, y, "Ẩn Taskbar gốc Windows", st.cfg.hide_native_taskbar, "hide_native_taskbar", hits);
            y += toggle_row(rt, y, "Đồng hồ 24 giờ", st.cfg.clock_24h, "clock_24h", hits);
            y += toggle_row(rt, y, "Hiện lịch Âm Việt Nam", st.cfg.show_lunar_date, "show_lunar_date", hits);
            y += toggle_row(rt, y, "Chế độ tiết kiệm pin", st.cfg.eco_mode_on_battery, "eco_mode_on_battery", hits);
            y += toggle_row(rt, y, "Tự ẩn khi toàn màn hình", st.cfg.hide_in_fullscreen, "hide_in_fullscreen", hits);
            y += toggle_row(rt, y, "Lưu lịch sử Clipboard", st.cfg.remember_clipboard, "remember_clipboard", hits);
        }
        "dock" => {
            draw_text(rt, d2d, "Cấu hình Dock", UiRect::new(cx, y, cw - 40.0, 30.0), 20.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 42.0;

            y += toggle_row(rt, y, "Bật thanh Dock", st.cfg.dock_enabled, "dock_enabled", hits);
            y += toggle_row(rt, y, "Tự ẩn Dock", st.cfg.dock_auto_hide, "dock_auto_hide", hits);
            y += toggle_row(rt, y, "Khóa kéo thả đảo", st.cfg.dock_lock_drag, "dock_lock_drag", hits);
            y += toggle_row(rt, y, "Phóng to icon (Lens)", st.cfg.magnify_icons, "magnify_icons", hits);
            y += toggle_row(rt, y, "Xem trước cửa sổ (Native D2D)", st.cfg.show_window_previews, "show_window_previews", hits);
            y += toggle_row(rt, y, "Hiện nhãn tên ứng dụng", st.cfg.show_app_labels, "show_app_labels", hits);
            y += toggle_row(rt, y, "Kéo dài toàn chiều ngang", st.cfg.dock_full_width, "dock_full_width", hits);

            let (dy, pr) = seg_row(rt, y, "Vị trí Dock", 160.0, &["Dưới", "Trên"], if st.cfg.dock_position == "top" { 1 } else { 0 });
            if pr.len() == 2 {
                hits.push((pr[0], FlyoutAction::SetDockPosition("bottom".into())));
                hits.push((pr[1], FlyoutAction::SetDockPosition("top".into())));
            }
            y += dy;

            let (dy, sr) = seg_row(rt, y, "Kiểu Dock", 170.0, &["Islands", "Bar"], if st.cfg.dock_shape == "bar" { 1 } else { 0 });
            if sr.len() == 2 {
                hits.push((sr[0], FlyoutAction::SetDockShape("islands".into())));
                hits.push((sr[1], FlyoutAction::SetDockShape("bar".into())));
            }
            y += dy;

            let ai = match st.cfg.dock_alignment.as_str() {
                "left" => 0,
                "right" => 2,
                _ => 1,
            };
            let (dy, ar) = seg_row(rt, y, "Căn lề", 204.0, &["Trái", "Giữa", "Phải"], ai);
            if ar.len() == 3 {
                hits.push((ar[0], FlyoutAction::SetDockAlignment("left".into())));
                hits.push((ar[1], FlyoutAction::SetDockAlignment("center".into())));
                hits.push((ar[2], FlyoutAction::SetDockAlignment("right".into())));
            }
            y += dy;

            let mi = match st.cfg.multi_monitor_mode.as_str() {
                "primary" => 0,
                "active" => 1,
                _ => 2,
            };
            let (dy, mr) = seg_row(rt, y, "Đa màn hình", 220.0, &["Chính", "Active", "Tất cả"], mi);
            if mr.len() == 3 {
                hits.push((mr[0], FlyoutAction::SetMultiMonitor("primary".into())));
                hits.push((mr[1], FlyoutAction::SetMultiMonitor("active".into())));
                hits.push((mr[2], FlyoutAction::SetMultiMonitor("all".into())));
            }
            y += dy;

            y += slider_row(rt, y, "Chiều cao thanh Dock", &format!("{} px", st.cfg.bar_height), (st.cfg.bar_height.clamp(36, 68) - 36) as f32 / 32.0, SliderKind::DockBarHeight, hits);
            y += slider_row(rt, y, "Kích thước icon", &format!("{} px", st.cfg.dock_icon_size), (st.cfg.dock_icon_size.clamp(22, 46) - 22) as f32 / 24.0, SliderKind::DockIconSize, hits);
            y += slider_row(rt, y, "Bo góc đảo", &format!("{} px", st.cfg.dock_corner_radius), (st.cfg.dock_corner_radius.clamp(6, 26) - 6) as f32 / 20.0, SliderKind::DockCornerRadius, hits);
        }
        "appearance" => {
            draw_text(rt, d2d, "Giao diện & Theme", UiRect::new(cx, y, cw - 40.0, 30.0), 20.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 42.0;

            let ti = match st.cfg.theme.as_str() {
                "smooth-dark" => 1,
                "intip-black" => 2,
                "frosted-light" => 3,
                _ => 0,
            };
            let (dy, tr) = seg_row(rt, y, "Theme nền", 312.0, &["Adaptive", "Dark", "OLED", "Light"], ti);
            if tr.len() == 4 {
                hits.push((tr[0], FlyoutAction::SetTheme("adaptive".into())));
                hits.push((tr[1], FlyoutAction::SetTheme("smooth-dark".into())));
                hits.push((tr[2], FlyoutAction::SetTheme("intip-black".into())));
                hits.push((tr[3], FlyoutAction::SetTheme("frosted-light".into())));
            }
            y += dy;

            let gi = match st.cfg.glass_style.as_str() {
                "mica" => 1,
                "solid" => 2,
                _ => 0,
            };
            let (dy, gr) = seg_row(rt, y, "Kính mờ", 240.0, &["Acrylic", "Mica", "Solid"], gi);
            if gr.len() == 3 {
                hits.push((gr[0], FlyoutAction::SetGlassStyle("live".into())));
                hits.push((gr[1], FlyoutAction::SetGlassStyle("mica".into())));
                hits.push((gr[2], FlyoutAction::SetGlassStyle("solid".into())));
            }
            y += dy;

            let tint_frac = ((st.cfg.glass_tint - 0.30) / 0.70).clamp(0.0, 1.0) as f32;
            y += slider_row(
                rt,
                y,
                "Độ đậm nền kính",
                &format!("{}%", (st.cfg.glass_tint * 100.0).round() as i32),
                tint_frac,
                SliderKind::GlassTint,
                hits,
            );
            y += 10.0;

            draw_text(rt, d2d, "Theme Store", UiRect::new(cx + 4.0, y, 160.0, 26.0), 12.5, 600, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let b_tf = UiRect::new(cx + cw - 116.0, y, 116.0, 26.0);
            draw_button(rt, d2d, b_tf, "Mở thư mục", pal, false, is_hov(hover, b_tf));
            hits.push((b_tf, FlyoutAction::OpenThemesFolder));
            y += 34.0;

            for pk in &st.theme_packs {
                let rc = UiRect::new(cx, y, cw, 54.0);
                draw_card(rt, rc, 14.0, pal, false);
                // Preview color swatches from theme pack
                let mut sx = cx + 18.0;
                for hex in pk.preview_colors.iter().take(3) {
                    if let Some(c) = RgbColor::from_hex(hex) {
                        fill_ellipse(rt, sx, y + 27.0, 8.0, c);
                        sx += 13.0;
                    }
                }
                let text_x = if pk.preview_colors.is_empty() { cx + 16.0 } else { sx + 10.0 };
                draw_text(rt, d2d, &pk.name, UiRect::new(text_x, y + 9.0, (cx + cw - 168.0 - text_x).max(60.0), 18.0), 13.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                draw_text(rt, d2d, &pk.description, UiRect::new(text_x, y + 28.0, (cx + cw - 168.0 - text_x).max(60.0), 16.0), 11.0, 400, pal.text_muted, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
                let active = st.active_theme_id == pk.id;
                let ba = UiRect::new(cx + cw - 154.0, y + 12.0, 82.0, 30.0);
                if pk.installed {
                    draw_button(rt, d2d, ba, if active { "Đang dùng" } else { "Áp dụng" }, pal, active, is_hov(hover, ba));
                    hits.push((ba, FlyoutAction::ApplyThemePack(pk.id.clone())));
                    if !pk.builtin {
                        let bu = UiRect::new(cx + cw - 66.0, y + 12.0, 54.0, 30.0);
                        draw_button(rt, d2d, bu, "Gỡ", pal, false, is_hov(hover, bu));
                        hits.push((bu, FlyoutAction::UninstallThemePack(pk.id.clone())));
                    }
                } else {
                    let bi = UiRect::new(cx + cw - 82.0, y + 12.0, 70.0, 30.0);
                    draw_button(rt, d2d, bi, "Cài", pal, true, is_hov(hover, bi));
                    hits.push((bi, FlyoutAction::InstallThemePack(pk.id.clone())));
                }
                y += 60.0;
            }
        }
        "modules" => {
            draw_text(rt, d2d, "Mô-đun & Tích hợp", UiRect::new(cx, y, cw - 40.0, 30.0), 20.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 42.0;
            y += toggle_row(rt, y, "Bật Top Dynamic Notch", st.cfg.notch_enabled, "notch_enabled", hits);
            y += toggle_row(rt, y, "Tự ẩn Notch", st.cfg.notch_auto_hide, "notch_auto_hide", hits);
            y += toggle_row(rt, y, "Hiện Media pill", st.cfg.show_media_pill, "show_media_pill", hits);
            y += toggle_row(rt, y, "Hiện đảo Hình nền", st.cfg.show_wallpaper_island, "show_wallpaper_island", hits);
            y += toggle_row(rt, y, "Hiện Thiết bị ngoại vi trên Dock", st.cfg.show_peripherals_on_dock, "show_peripherals_on_dock", hits);
            y += toggle_row(rt, y, "Quét dongle 2.4GHz HID", st.cfg.enable_24ghz_hid_scan, "enable_24ghz_hid_scan", hits);
            y += toggle_row(rt, y, "Cảnh báo pin yếu thiết bị", st.cfg.peripheral_low_battery_alert, "peripheral_low_battery_alert", hits);
            y += toggle_row(rt, y, "Hiện Hạn mức AI trên Dock", st.cfg.show_ai_limits_on_dock, "show_ai_limits_on_dock", hits);
            y += toggle_row(rt, y, "Hiện Thời tiết trên Dock", st.cfg.show_weather_on_dock, "show_weather_on_dock", hits);
            y += toggle_row(rt, y, "Hiện GitHub trên Dock", st.cfg.show_github_on_dock, "show_github_on_dock", hits);
            y += toggle_row(rt, y, "Theo dõi Screen Time", st.cfg.screen_time_enabled, "screen_time_enabled", hits);

            let w_rc = UiRect::new(cx, y, cw, 48.0);
            draw_card(rt, w_rc, 14.0, pal, false);
            draw_text(rt, d2d, "Thành phố thời tiết", UiRect::new(cx + 16.0, y, 150.0, 48.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let winp = UiRect::new(cx + cw - 220.0, y + 8.0, 208.0, 32.0);
            fill_round_rect(rt, winp, 11.0, pal.well);
            let wt = if matches!(st.edit_target, Some(EditTarget::SettingsWeatherCity)) { &st.edit_text } else { &st.cfg.weather_city };
            draw_text(rt, d2d, if wt.is_empty() { "Tự động theo IP" } else { wt }, UiRect::new(winp.x + 12.0, winp.y, winp.w - 24.0, 32.0), 12.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((winp, FlyoutAction::StartEdit(EditTarget::SettingsWeatherCity, winp, st.cfg.weather_city.clone(), false)));
            y += 54.0;

            let gh_rc = UiRect::new(cx, y, cw, 48.0);
            draw_card(rt, gh_rc, 14.0, pal, false);
            draw_text(rt, d2d, "GitHub username", UiRect::new(cx + 16.0, y, 150.0, 48.0), 13.0, 400, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let ginp = UiRect::new(cx + cw - 220.0, y + 8.0, 208.0, 32.0);
            fill_round_rect(rt, ginp, 11.0, pal.well);
            let gt = if matches!(st.edit_target, Some(EditTarget::SettingsGitHubUser)) { &st.edit_text } else { &st.cfg.github_username };
            draw_text(rt, d2d, if gt.is_empty() { "Nhập username..." } else { gt }, UiRect::new(ginp.x + 12.0, ginp.y, ginp.w - 24.0, 32.0), 12.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            hits.push((ginp, FlyoutAction::StartEdit(EditTarget::SettingsGitHubUser, ginp, st.cfg.github_username.clone(), false)));
            y += 54.0;
        }
        _ => {
            draw_text(rt, d2d, "Cập nhật & Dữ liệu", UiRect::new(cx, y, cw - 40.0, 30.0), 20.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            y += 42.0;
            let u = &st.update_status;
            let ucard = UiRect::new(cx, y, cw, 100.0);
            draw_card(rt, ucard, 16.0, pal, false);
            draw_text(rt, d2d, &format!("Vela v{} (100% Native Direct2D)", env!("CARGO_PKG_VERSION")), UiRect::new(cx + 16.0, y + 14.0, cw - 32.0, 22.0), 14.0, 600, pal.text_primary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let st_txt = match u.state.as_str() {
                "checking" => "Đang kiểm tra bản mới...".to_string(),
                "available" => format!("Có bản mới: {}", u.latest_version),
                "downloading" => "Đang tải bản cập nhật...".to_string(),
                "ready" => "Đã tải xong — sẵn sàng cài đặt".to_string(),
                "up_to_date" => "Bạn đang dùng bản mới nhất".to_string(),
                "error" => u.error.clone().unwrap_or_else(|| "Lỗi kiểm tra cập nhật".into()),
                _ => "Nhấn kiểm tra để tìm bản mới nhất".to_string(),
            };
            draw_text(rt, d2d, &st_txt, UiRect::new(cx + 16.0, y + 36.0, cw - 32.0, 18.0), 12.0, 400, pal.text_secondary, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false);
            let bc = UiRect::new(cx + 16.0, y + 62.0, 120.0, 28.0);
            draw_button(rt, d2d, bc, "Kiểm tra", pal, true, is_hov(hover, bc));
            hits.push((bc, FlyoutAction::CheckUpdates));
            if u.state == "available" || u.state == "ready" {
                let bi = UiRect::new(cx + 144.0, y + 62.0, 110.0, 28.0);
                draw_button(rt, d2d, bi, "Cập nhật", pal, false, is_hov(hover, bi));
                hits.push((bi, FlyoutAction::InstallUpdate));
            }
            y += 112.0;

            let bd = UiRect::new(cx, y, 168.0, 34.0);
            draw_button(rt, d2d, bd, "Mở thư mục dữ liệu", pal, false, is_hov(hover, bd));
            hits.push((bd, FlyoutAction::OpenDataFolder));
            y += 42.0;
        }
    }

    st.max_scroll = (y + st.scroll_y - h + 20.0).max(0.0);
}
