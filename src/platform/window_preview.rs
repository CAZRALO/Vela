use crate::ipc::{AppWindowInfo, WindowPreviewItem};
use base64::Engine;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HALFTONE, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow, IsWindowVisible};

const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
const PW_DEFAULT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0);

/// Computes aspect-ratio-preserving thumbnail size clamped to [16, max].
pub fn compute_thumbnail_size(src_w: i32, src_h: i32, max_w: i32, max_h: i32) -> (i32, i32) {
    let sw = src_w.max(1) as f64;
    let sh = src_h.max(1) as f64;
    let mw = max_w.max(16) as f64;
    let mh = max_h.max(16) as f64;
    let scale = (mw / sw).min(mh / sh).min(1.0);
    let tw = (sw * scale).round().clamp(16.0, mw) as i32;
    let th = (sh * scale).round().clamp(16.0, mh) as i32;
    (tw, th)
}

/// Captures a scaled PNG data URI preview of a visible, non-minimized window via PrintWindow.
pub fn capture_window_thumbnail(hwnd_raw: isize, max_w: i32, max_h: i32) -> Option<String> {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
        {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let src_w = rect.right - rect.left;
        let src_h = rect.bottom - rect.top;
        if src_w < 16 || src_h < 16 {
            return None;
        }

        let (tw, th) = compute_thumbnail_size(src_w, src_h, max_w, max_h);

        let screen_dc = GetDC(None);
        if screen_dc.0.is_null() {
            return None;
        }

        let src_dc = CreateCompatibleDC(Some(screen_dc));
        let src_bmp = CreateCompatibleBitmap(screen_dc, src_w, src_h);
        if src_dc.0.is_null() || src_bmp.0.is_null() {
            if !src_bmp.0.is_null() {
                let _ = DeleteObject(src_bmp.into());
            }
            if !src_dc.0.is_null() {
                let _ = DeleteDC(src_dc);
            }
            ReleaseDC(None, screen_dc);
            return None;
        }

        let old_src = SelectObject(src_dc, src_bmp.into());
        let ok = PrintWindow(hwnd, src_dc, PW_RENDERFULLCONTENT).as_bool()
            || PrintWindow(hwnd, src_dc, PW_DEFAULT).as_bool();

        if !ok {
            SelectObject(src_dc, old_src);
            let _ = DeleteObject(src_bmp.into());
            let _ = DeleteDC(src_dc);
            ReleaseDC(None, screen_dc);
            return None;
        }

        let dst_dc = CreateCompatibleDC(Some(screen_dc));
        let dst_bmp = CreateCompatibleBitmap(screen_dc, tw, th);
        ReleaseDC(None, screen_dc);

        if dst_dc.0.is_null() || dst_bmp.0.is_null() {
            if !dst_bmp.0.is_null() {
                let _ = DeleteObject(dst_bmp.into());
            }
            if !dst_dc.0.is_null() {
                let _ = DeleteDC(dst_dc);
            }
            SelectObject(src_dc, old_src);
            let _ = DeleteObject(src_bmp.into());
            let _ = DeleteDC(src_dc);
            return None;
        }

        let old_dst = SelectObject(dst_dc, dst_bmp.into());
        let _ = SetStretchBltMode(dst_dc, HALFTONE);
        let blt_ok = StretchBlt(
            dst_dc,
            0,
            0,
            tw,
            th,
            Some(src_dc),
            0,
            0,
            src_w,
            src_h,
            SRCCOPY,
        )
        .as_bool();

        // Done with source DC/bitmap regardless of StretchBlt outcome.
        SelectObject(src_dc, old_src);
        let _ = DeleteObject(src_bmp.into());
        let _ = DeleteDC(src_dc);

        if !blt_ok {
            SelectObject(dst_dc, old_dst);
            let _ = DeleteObject(dst_bmp.into());
            let _ = DeleteDC(dst_dc);
            return None;
        }

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw,
                biHeight: -th, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; (tw * th * 4) as usize];
        let lines = GetDIBits(
            dst_dc,
            dst_bmp,
            0,
            th as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );

        SelectObject(dst_dc, old_dst);
        let _ = DeleteObject(dst_bmp.into());
        let _ = DeleteDC(dst_dc);

        if lines == 0 {
            return None;
        }

        // Convert BGRA -> opaque RGBA; also skip fully black frames where PrintWindow returned empty.
        let mut rgba = vec![0u8; (tw * th * 4) as usize];
        let mut non_zero = false;
        for i in 0..(tw * th) as usize {
            let b = bgra[i * 4];
            let g = bgra[i * 4 + 1];
            let r = bgra[i * 4 + 2];
            if (r | g | b) != 0 {
                non_zero = true;
            }
            rgba[i * 4] = r;
            rgba[i * 4 + 1] = g;
            rgba[i * 4 + 2] = b;
            rgba[i * 4 + 3] = 255;
        }
        if !non_zero {
            return None;
        }

        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, tw as u32, th as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().ok()?;
            writer.write_image_data(&rgba).ok()?;
        }
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png_bytes)
        ))
    }
}

pub fn capture_app_previews(windows: &[AppWindowInfo]) -> Vec<WindowPreviewItem> {
    windows
        .iter()
        .take(6)
        .map(|w| {
            let thumb_data_uri = if w.minimized {
                None
            } else {
                capture_window_thumbnail(w.hwnd, 240, 140)
            };
            WindowPreviewItem {
                hwnd: w.hwnd,
                title: w.title.clone(),
                active: w.active,
                minimized: w.minimized,
                thumb_data_uri,
            }
        })
        .collect()
}
