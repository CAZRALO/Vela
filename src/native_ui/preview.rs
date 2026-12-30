// Native Win32 + Direct2D Window Preview Popover (replaces preview WebView2)
use crate::config::AppConfig;
use crate::ipc::{BackendEvent, FrontendCommand, ThemePack, WallpaperAccent, WindowPreviewItem};
use crate::native_ui::d2d::{D2DContext, DecodedImage, LayeredSurface};
use crate::native_ui::theme::ThemePalette;
use crate::native_ui::to_wide_null;
use crate::native_ui::ui_kit::{
    draw_bitmap_contain, draw_bitmap_rounded_cover, draw_glass_shell, draw_icon, draw_round_rect,
    draw_text, fill_ellipse, fill_round_rect, UiRect,
};
use crate::windows_ui::AppEvent;
use std::cell::RefCell;
use std::rc::Rc;
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, LoadCursorW, RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WM_LBUTTONDOWN,
    WM_KEYDOWN, WM_MOUSEMOVE,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

struct PreviewCard {
    hwnd: isize,
    title: String,
    active: bool,
    minimized: bool,
    thumb: Option<DecodedImage>,
    card_rc: UiRect,
    close_rc: UiRect,
}

struct PreviewInner {
    hwnd: HWND,
    proxy: EventLoopProxy<AppEvent>,
    d2d: Rc<D2DContext>,
    surface: LayeredSurface,
    pal: ThemePalette,
    cfg: AppConfig,
    system_accent: Option<WallpaperAccent>,
    active_pack: Option<ThemePack>,
    app_name: String,
    app_icon: Option<DecodedImage>,
    cards: Vec<PreviewCard>,
    visible: bool,
    x_px: i32,
    y_px: i32,
    w_px: i32,
    h_px: i32,
    scale: f64,
    hover_card: Option<usize>,
    hover_close: Option<usize>,
    mouse_inside: bool,
}

impl PreviewInner {
    fn refresh_palette(&mut self) {
        self.pal = ThemePalette::from_vela_config(
            &self.cfg,
            self.system_accent.as_ref(),
            self.active_pack.as_ref(),
        );
    }

    fn compute_layout(&mut self) {
        let count = self.cards.len();
        if count == 0 {
            return;
        }
        let w_dip = self.w_px as f32 / self.scale as f32;
        let h_dip = self.h_px as f32 / self.scale as f32;
        let outer_pad = 6.0;
        let shell_pad = 10.0;
        let gap = 8.0;

        let cols = count.clamp(1, 4);
        let rows = (count + cols - 1) / cols;
        let grid_x = outer_pad + shell_pad;
        let grid_y = outer_pad + shell_pad;
        let grid_w = (w_dip - (outer_pad + shell_pad) * 2.0).max(40.0);
        let grid_h = (h_dip - (outer_pad + shell_pad) * 2.0).max(40.0);

        let card_w = (grid_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32;
        let max_card_h = 176.0f32;
        let avail_card_h = (grid_h - gap * (rows.saturating_sub(1) as f32)) / rows as f32;
        let card_h = avail_card_h.min(max_card_h);
        let total_grid_h = card_h * rows as f32 + gap * (rows.saturating_sub(1) as f32);
        let start_y = grid_y + ((grid_h - total_grid_h) * 0.5).max(0.0);

        for (i, card) in self.cards.iter_mut().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cx = grid_x + col as f32 * (card_w + gap);
            let cy = start_y + row as f32 * (card_h + gap);
            card.card_rc = UiRect::new(cx, cy, card_w, card_h);
            card.close_rc = UiRect::new(cx + card_w - 7.0 - 18.0, cy + 7.0, 18.0, 18.0);
        }
    }

    fn render(&mut self) {
        if !self.visible || self.w_px <= 0 || self.h_px <= 0 {
            return;
        }
        self.compute_layout();

        let pal = self.pal;
        let cards = &self.cards;
        let app_icon = &self.app_icon;
        let app_name = &self.app_name;
        let hover_card = self.hover_card;
        let hover_close = self.hover_close;
        let d2d = &self.d2d;

        self.surface.render_and_present(
            d2d.as_ref(),
            self.hwnd,
            self.x_px,
            self.y_px,
            self.w_px,
            self.h_px,
            self.scale,
            255,
            |rt, w_dip, h_dip| {
                // Smooth glass rounded shell (gradient + top-lit rim + soft shadow)
                let shell_rc = UiRect::new(6.0, 6.0, (w_dip - 12.0).max(0.0), (h_dip - 12.0).max(0.0));
                draw_glass_shell(rt, shell_rc, 18.0, &pal);

                let icon_bmp = app_icon.as_ref().and_then(|img| img.to_d2d_bitmap(rt));

                for (i, card) in cards.iter().enumerate() {
                    let is_hovered = hover_card == Some(i);
                    let is_close_hov = hover_close == Some(i);
                    let cr = card.card_rc;
                    let cy_off = if is_hovered { -1.0 } else { 0.0 };
                    let draw_cr = UiRect::new(cr.x, cr.y + cy_off, cr.w, cr.h);

                    fill_round_rect(
                        rt,
                        draw_cr,
                        12.0,
                        if is_hovered {
                            pal.surface_hover
                        } else {
                            pal.surface
                        },
                    );
                    if is_hovered || card.active {
                        let border_col = if is_hovered {
                            pal.accent
                        } else {
                            pal.accent.with_alpha(0.55)
                        };
                        draw_round_rect(rt, draw_cr, 12.0, border_col, 1.2);
                    }

                    // Header: app icon + title + active dot + close button
                    let pad = 7.0;
                    let mut tx = draw_cr.x + pad;
                    let hdr_y = draw_cr.y + pad;
                    let hdr_h = 18.0;

                    if let (Some(bmp), Some(src_img)) = (&icon_bmp, app_icon.as_ref()) {
                        let ic_rc = UiRect::new(tx, hdr_y + 1.0, 16.0, 16.0);
                        draw_bitmap_contain(
                            rt,
                            bmp,
                            src_img.width as f32,
                            src_img.height as f32,
                            ic_rc,
                            1.0,
                        );
                        tx += 22.0;
                    }

                    let close_rc = UiRect::new(
                        card.close_rc.x,
                        card.close_rc.y + cy_off,
                        card.close_rc.w,
                        card.close_rc.h,
                    );
                    let mut right_edge = close_rc.x - 4.0;
                    if card.active {
                        fill_ellipse(rt, right_edge - 3.0, hdr_y + hdr_h * 0.5, 3.0, pal.accent);
                        right_edge -= 11.0;
                    }

                    let title_rc = UiRect::new(tx, hdr_y, (right_edge - tx).max(12.0), hdr_h);
                    let label = if card.title.is_empty() {
                        app_name.as_str()
                    } else {
                        card.title.as_str()
                    };
                    draw_text(
                        rt,
                        d2d,
                        label,
                        title_rc,
                        11.0,
                        600,
                        pal.text_primary,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        false,
                    );

                    // Close button
                    if is_close_hov {
                        fill_round_rect(rt, close_rc, 6.0, pal.danger_bg);
                    }
                    let close_fg = if is_close_hov {
                        pal.danger
                    } else {
                        pal.text_muted.with_alpha(0.75)
                    };
                    draw_icon(rt, d2d, "\u{E8BB}", close_rc, 9.0, close_fg);

                    // Thumbnail frame
                    let frame_y = hdr_y + hdr_h + 6.0;
                    let frame_h = (draw_cr.y + draw_cr.h - pad - frame_y).max(24.0);
                    let frame_rc = UiRect::new(draw_cr.x + pad, frame_y, draw_cr.w - pad * 2.0, frame_h);
                    fill_round_rect(rt, frame_rc, 8.0, pal.frame_bg);
                    draw_round_rect(rt, frame_rc, 8.0, pal.border_subtle, 1.0);

                    if let Some(thumb_img) = &card.thumb {
                        if let Some(bmp) = thumb_img.to_d2d_bitmap(rt) {
                            draw_bitmap_rounded_cover(
                                rt,
                                d2d,
                                &bmp,
                                thumb_img.width as f32,
                                thumb_img.height as f32,
                                frame_rc,
                                8.0,
                            );
                        }
                    } else {
                        // Minimized or unavailable placeholder
                        let cx = frame_rc.x + frame_rc.w * 0.5;
                        let cy = frame_rc.y + frame_rc.h * 0.5;
                        if let (Some(bmp), Some(src_img)) = (&icon_bmp, app_icon.as_ref()) {
                            let ic_rc = UiRect::new(cx - 17.0, cy - 26.0, 34.0, 34.0);
                            draw_bitmap_contain(
                                rt,
                                bmp,
                                src_img.width as f32,
                                src_img.height as f32,
                                ic_rc,
                                0.88,
                            );
                        } else {
                            let ic_rc = UiRect::new(cx - 16.0, cy - 24.0, 32.0, 32.0);
                            draw_icon(rt, d2d, "\u{E7F4}", ic_rc, 24.0, pal.text_muted);
                        }
                        let cap = if card.minimized {
                            "Đang thu nhỏ"
                        } else {
                            app_name.as_str()
                        };
                        let cap_rc = UiRect::new(frame_rc.x + 8.0, cy + 12.0, frame_rc.w - 16.0, 18.0);
                        draw_text(
                            rt,
                            d2d,
                            cap,
                            cap_rc,
                            11.0,
                            400,
                            pal.text_muted,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            false,
                        );
                    }
                }
            },
        );
    }

    fn send_cmd(&self, cmd: FrontendCommand) {
        let _ = self.proxy.send_event(AppEvent::Ipc {
            dock_idx: None,
            cmd,
        });
    }

    fn handle_mouse_move(&mut self, px: i32, py: i32) {
        if !self.mouse_inside {
            self.mouse_inside = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.send_cmd(FrontendCommand::PreviewHover { hovered: true });
        }

        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        let mut new_card = None;
        let mut new_close = None;
        for (i, c) in self.cards.iter().enumerate() {
            if c.card_rc.contains(fx, fy) {
                new_card = Some(i);
                if c.close_rc.contains(fx, fy) {
                    new_close = Some(i);
                }
                break;
            }
        }
        if new_card != self.hover_card || new_close != self.hover_close {
            self.hover_card = new_card;
            self.hover_close = new_close;
            self.render();
        }
    }

    fn handle_mouse_leave(&mut self) {
        self.mouse_inside = false;
        let changed = self.hover_card.is_some() || self.hover_close.is_some();
        self.hover_card = None;
        self.hover_close = None;
        if changed {
            self.render();
        }
        self.send_cmd(FrontendCommand::PreviewHover { hovered: false });
    }

    fn handle_click(&mut self, px: i32, py: i32) {
        let fx = px as f32 / self.scale as f32;
        let fy = py as f32 / self.scale as f32;
        for c in &self.cards {
            if c.close_rc.contains(fx, fy) {
                let hwnd = c.hwnd;
                let last = self.cards.len() <= 1;
                self.send_cmd(FrontendCommand::CloseWindow { hwnd });
                if last {
                    self.send_cmd(FrontendCommand::ForceHideWindowPreviews);
                }
                return;
            }
            if c.card_rc.contains(fx, fy) {
                self.send_cmd(FrontendCommand::FocusWindow { hwnd: c.hwnd });
                return;
            }
        }
    }
}

pub struct NativePreviewWindow {
    inner: Rc<RefCell<PreviewInner>>,
}

impl NativePreviewWindow {
    pub fn new(d2d: Rc<D2DContext>, proxy: EventLoopProxy<AppEvent>, cfg: &AppConfig) -> Self {
        let h_inst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cls = to_wide_null("VelaNativePreview");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(preview_wnd_proc),
            hInstance: h_inst.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let title = to_wide_null("Vela Preview");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                280,
                206,
                None,
                None,
                Some(h_inst.into()),
                None,
            )
            .expect("Failed to create native preview window")
        };

        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        let pal = ThemePalette::from_vela_config(cfg, None, None);

        let inner = Rc::new(RefCell::new(PreviewInner {
            hwnd,
            proxy,
            d2d,
            surface: LayeredSurface::new(),
            pal,
            cfg: cfg.clone(),
            system_accent: None,
            active_pack: None,
            app_name: String::new(),
            app_icon: None,
            cards: Vec::new(),
            visible: false,
            x_px: 0,
            y_px: 0,
            w_px: 280,
            h_px: 206,
            scale,
            hover_card: None,
            hover_close: None,
            mouse_inside: false,
        }));

        let ptr = Rc::into_raw(Rc::clone(&inner));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        }

        Self { inner }
    }

    pub fn hwnd_raw(&self) -> isize {
        self.inner.borrow().hwnd.0 as isize
    }

    pub fn is_cursor_inside(&self) -> bool {
        let inner = self.inner.borrow();
        if !inner.visible {
            return false;
        }
        let mut pt = POINT::default();
        let mut pr = RECT::default();
        if unsafe { GetCursorPos(&mut pt).is_err() || GetWindowRect(inner.hwnd, &mut pr).is_err() } {
            return false;
        }
        pt.x >= pr.left && pt.x <= pr.right && pt.y >= pr.top && pt.y <= pr.bottom
    }

    pub fn show_at(&self, x_log: f64, y_log: f64, w_log: f64, h_log: f64, dpi_scale: f64) {
        let mut inner = self.inner.borrow_mut();
        let scale = dpi_scale.max(0.5);
        inner.scale = scale;
        inner.x_px = (x_log * scale).round() as i32;
        inner.y_px = (y_log * scale).round() as i32;
        inner.w_px = (w_log * scale).round().max(1.0) as i32;
        inner.h_px = (h_log * scale).round().max(1.0) as i32;
        inner.visible = true;
        unsafe {
            let _ = SetWindowPos(
                inner.hwnd,
                Some(HWND_TOPMOST),
                inner.x_px,
                inner.y_px,
                inner.w_px,
                inner.h_px,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        if !inner.cards.is_empty() {
            inner.render();
        }
    }

    pub fn hide(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.visible = false;
        inner.mouse_inside = false;
        inner.hover_card = None;
        inner.hover_close = None;
        inner.cards.clear();
        inner.app_icon = None;
        unsafe {
            let _ = ShowWindow(inner.hwnd, SW_HIDE);
        }
    }

    pub fn handle_event(&self, event: &BackendEvent) {
        let mut inner = self.inner.borrow_mut();
        match event {
            BackendEvent::ConfigUpdated { config } => {
                inner.cfg = config.clone();
                inner.refresh_palette();
                if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::System { data } => {
                inner.system_accent = Some(data.accent.clone());
                inner.refresh_palette();
                if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::ActiveTheme { pack } => {
                inner.active_pack = pack.clone();
                inner.refresh_palette();
                if inner.visible {
                    inner.render();
                }
            }
            BackendEvent::WindowPreviews {
                app_name,
                icon_data_uri,
                items,
                ..
            } => {
                if items.is_empty() {
                    let proxy = inner.proxy.clone();
                    drop(inner);
                    let _ = proxy.send_event(AppEvent::Ipc {
                        dock_idx: None,
                        cmd: FrontendCommand::ForceHideWindowPreviews,
                    });
                    return;
                }
                inner.app_name = app_name.clone();
                inner.app_icon = icon_data_uri
                    .as_deref()
                    .and_then(DecodedImage::from_png_data_uri);
                inner.cards = items
                    .iter()
                    .map(|it: &WindowPreviewItem| PreviewCard {
                        hwnd: it.hwnd,
                        title: it.title.clone(),
                        active: it.active,
                        minimized: it.minimized,
                        thumb: it
                            .thumb_data_uri
                            .as_deref()
                            .and_then(DecodedImage::from_png_data_uri),
                        card_rc: UiRect::default(),
                        close_rc: UiRect::default(),
                    })
                    .collect();
                inner.hover_card = None;
                inner.hover_close = None;
                if inner.visible {
                    inner.render();
                }
            }
            _ => {}
        }
    }
}

impl Drop for NativePreviewWindow {
    fn drop(&mut self) {
        let hwnd = self.inner.borrow().hwnd;
        unsafe {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<PreviewInner>;
            let _ = DestroyWindow(hwnd);
            if !ptr.is_null() {
                drop(Rc::from_raw(ptr));
            }
        }
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PreviewInner>;
    if !ptr.is_null() {
        let cell = &*ptr;
        match msg {
            WM_MOUSEMOVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_mouse_move(x, y);
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    inner.handle_mouse_leave();
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    let (x, y) = lparam_xy(lp);
                    inner.handle_click(x, y);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
                if let Ok(inner) = cell.try_borrow() {
                    inner.send_cmd(FrontendCommand::ForceHideWindowPreviews);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
