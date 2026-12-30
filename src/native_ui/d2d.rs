// Ported from Peripheral Battery & Device Hub: crates/app/src/render/d2d.rs (adapted to windows 0.61.3)
use crate::native_ui::theme::RgbColor;
use crate::native_ui::to_wide_null;
use base64::Engine;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct FontKey {
    family: u8, // 0=UI, 1=Icon
    size_tenths: u32,
    weight: u32,
    align: u8,
    para: u8,
    wrap: bool,
}

pub struct D2DContext {
    pub d2d_factory: ID2D1Factory1,
    pub dwrite_factory: IDWriteFactory,
    pub ui_font_name: String,
    pub display_font_name: String,
    pub icon_font_name: String,
    pub round_stroke: Option<ID2D1StrokeStyle>,
    fmt_cache: RefCell<HashMap<FontKey, IDWriteTextFormat>>,
}

impl D2DContext {
    pub fn new() -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let ui_font_name = if font_exists(&dwrite_factory, "Segoe UI Variable Text") {
            "Segoe UI Variable Text".to_string()
        } else {
            "Segoe UI".to_string()
        };
        let display_font_name = if font_exists(&dwrite_factory, "Segoe UI Variable Display") {
            "Segoe UI Variable Display".to_string()
        } else {
            ui_font_name.clone()
        };
        let icon_font_name = if font_exists(&dwrite_factory, "Segoe Fluent Icons") {
            "Segoe Fluent Icons".to_string()
        } else {
            "Segoe MDL2 Assets".to_string()
        };

        let cap = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 1.0,
            ..Default::default()
        };
        let round_stroke = unsafe { ID2D1Factory::CreateStrokeStyle(&d2d_factory, &cap, None) }.ok();

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            ui_font_name,
            display_font_name,
            icon_font_name,
            round_stroke,
            fmt_cache: RefCell::new(HashMap::new()),
        })
    }

    pub fn text_format(
        &self,
        size: f32,
        weight: u32,
        align: DWRITE_TEXT_ALIGNMENT,
        para: DWRITE_PARAGRAPH_ALIGNMENT,
        wrap: bool,
    ) -> Option<IDWriteTextFormat> {
        let key = FontKey {
            family: 0,
            size_tenths: (size * 10.0).round() as u32,
            weight,
            align: align.0 as u8,
            para: para.0 as u8,
            wrap,
        };
        self.get_or_create_fmt(key, size, align, para, wrap)
    }

    pub fn icon_format(&self, size: f32) -> Option<IDWriteTextFormat> {
        let key = FontKey {
            family: 1,
            size_tenths: (size * 10.0).round() as u32,
            weight: 400,
            align: DWRITE_TEXT_ALIGNMENT_CENTER.0 as u8,
            para: DWRITE_PARAGRAPH_ALIGNMENT_CENTER.0 as u8,
            wrap: false,
        };
        self.get_or_create_fmt(
            key,
            size,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        )
    }

    fn get_or_create_fmt(
        &self,
        key: FontKey,
        size: f32,
        align: DWRITE_TEXT_ALIGNMENT,
        para: DWRITE_PARAGRAPH_ALIGNMENT,
        wrap: bool,
    ) -> Option<IDWriteTextFormat> {
        if let Some(f) = self.fmt_cache.borrow().get(&key) {
            return Some(f.clone());
        }
        let fname = to_wide_null(if key.family == 1 {
            &self.icon_font_name
        } else if size >= 18.0 {
            &self.display_font_name
        } else {
            &self.ui_font_name
        });
        let locale = to_wide_null("en-US");
        let fmt = unsafe {
            self.dwrite_factory
                .CreateTextFormat(
                    PCWSTR(fname.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(key.weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    PCWSTR(locale.as_ptr()),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(para);
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if !wrap {
                if let Ok(trim) = self.dwrite_factory.CreateEllipsisTrimmingSign(&fmt) {
                    let opts = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = fmt.SetTrimming(&opts, &trim);
                }
            }
        }
        self.fmt_cache.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }

    pub fn measure_text_width(&self, text: &str, size: f32, weight: u32) -> f32 {
        let Some(fmt) = self.text_format(
            size,
            weight,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        ) else {
            return text.chars().count() as f32 * size * 0.55;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.dwrite_factory
                .CreateTextLayout(&wide, &fmt, 2000.0, 100.0)
        }) else {
            return text.chars().count() as f32 * size * 0.55;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.widthIncludingTrailingWhitespace
        } else {
            text.chars().count() as f32 * size * 0.55
        }
    }
}

fn font_exists(factory: &IDWriteFactory, name: &str) -> bool {
    unsafe {
        let mut coll = None;
        if factory.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let w = to_wide_null(name);
        let mut idx = 0u32;
        let mut exists = BOOL(0);
        coll.FindFamilyName(PCWSTR(w.as_ptr()), &mut idx, &mut exists)
            .is_ok()
            && exists.as_bool()
    }
}

/// Premultiplied BGRA32 bitmap decoded from PNG (e.g. data:image/png;base64,...).
#[derive(Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Vec<u8>,
}

impl DecodedImage {
    pub fn from_png_data_uri(uri: &str) -> Option<Self> {
        let b64 = uri
            .strip_prefix("data:image/png;base64,")
            .or_else(|| uri.split_once(";base64,").map(|(_, d)| d))?;
        let raw_png = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        let mut decoder = png::Decoder::new(Cursor::new(raw_png));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let mut buf = vec![0u8; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        let src = &buf[..info.buffer_size()];
        let pixel_count = (info.width * info.height) as usize;
        let mut bgra = vec![0u8; pixel_count * 4];

        match info.color_type {
            png::ColorType::Rgba => {
                for i in 0..pixel_count {
                    let r = src[i * 4] as u32;
                    let g = src[i * 4 + 1] as u32;
                    let b = src[i * 4 + 2] as u32;
                    let a = src[i * 4 + 3] as u32;
                    bgra[i * 4] = ((b * a + 127) / 255) as u8;
                    bgra[i * 4 + 1] = ((g * a + 127) / 255) as u8;
                    bgra[i * 4 + 2] = ((r * a + 127) / 255) as u8;
                    bgra[i * 4 + 3] = a as u8;
                }
            }
            png::ColorType::Rgb => {
                for i in 0..pixel_count {
                    bgra[i * 4] = src[i * 3 + 2];
                    bgra[i * 4 + 1] = src[i * 3 + 1];
                    bgra[i * 4 + 2] = src[i * 3];
                    bgra[i * 4 + 3] = 255;
                }
            }
            _ => return None,
        }

        Some(Self {
            width: info.width,
            height: info.height,
            bgra_premul: bgra,
        })
    }

    pub fn to_d2d_bitmap(&self, rt: &ID2D1RenderTarget) -> Option<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            rt.CreateBitmap(
                D2D_SIZE_U {
                    width: self.width,
                    height: self.height,
                },
                Some(self.bgra_premul.as_ptr() as *const _),
                self.width * 4,
                &props,
            )
            .ok()
        }
    }
}

/// Bounded cache mapping PNG data URIs to decoded premultiplied BGRA32 images + cached D2D bitmaps.
pub struct ImageCache {
    map: HashMap<String, Option<DecodedImage>>,
    bmps: HashMap<String, (u64, ID2D1Bitmap)>,
    max_entries: usize,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new(160)
    }
}

impl ImageCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::new(),
            bmps: HashMap::new(),
            max_entries: max_entries.max(16),
        }
    }

    /// Returns a cached `ID2D1Bitmap` bound to `rt` (generation `rt_gen`), avoiding per-frame uploads.
    pub fn get_or_create_bitmap(
        &mut self,
        uri: &str,
        rt: &ID2D1RenderTarget,
        rt_gen: u64,
    ) -> Option<(ID2D1Bitmap, f32, f32)> {
        if uri.is_empty() {
            return None;
        }
        if !self.map.contains_key(uri) {
            if self.map.len() >= self.max_entries {
                self.map.clear();
                self.bmps.clear();
            }
            let decoded = DecodedImage::from_png_data_uri(uri);
            self.map.insert(uri.to_string(), decoded);
        }
        let img = self.map.get(uri).and_then(|o| o.as_ref())?;
        let (w, h) = (img.width as f32, img.height as f32);
        if let Some((gen, bmp)) = self.bmps.get(uri) {
            if *gen == rt_gen {
                return Some((bmp.clone(), w, h));
            }
        }
        let bmp = img.to_d2d_bitmap(rt)?;
        self.bmps.insert(uri.to_string(), (rt_gen, bmp.clone()));
        Some((bmp, w, h))
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.map.clear();
        self.bmps.clear();
    }
}

/// Premultiplied BGRA32 DIB + ID2D1DCRenderTarget for per-pixel alpha layered windows.
/// Reuses the DIB section & memory DC across frames (only reallocating on resize).
pub struct LayeredSurface {
    rt: Option<ID2D1DCRenderTarget>,
    rt_gen: u64,
    mem_dc: HDC,
    h_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    buf_w: i32,
    buf_h: i32,
}

impl Default for LayeredSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release_dib();
    }
}

impl LayeredSurface {
    pub fn new() -> Self {
        Self {
            rt: None,
            rt_gen: 0,
            mem_dc: HDC::default(),
            h_bmp: HBITMAP::default(),
            old_bmp: HGDIOBJ::default(),
            buf_w: 0,
            buf_h: 0,
        }
    }

    fn release_dib(&mut self) {
        unsafe {
            if !self.mem_dc.0.is_null() {
                if !self.old_bmp.0.is_null() {
                    SelectObject(self.mem_dc, self.old_bmp);
                    self.old_bmp = HGDIOBJ::default();
                }
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
            if !self.h_bmp.0.is_null() {
                let _ = DeleteObject(self.h_bmp.into());
                self.h_bmp = HBITMAP::default();
            }
            self.buf_w = 0;
            self.buf_h = 0;
        }
    }

    fn ensure_dib(&mut self, w_px: i32, h_px: i32) -> bool {
        if self.buf_w == w_px && self.buf_h == h_px && !self.mem_dc.0.is_null() && !self.h_bmp.0.is_null() {
            return true;
        }
        self.release_dib();
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w_px,
                    biHeight: -h_px,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(h_bmp) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                return false;
            };
            if h_bmp.0.is_null() || bits.is_null() {
                return false;
            }
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.0.is_null() {
                let _ = DeleteObject(h_bmp.into());
                return false;
            }
            let old_bmp = SelectObject(mem_dc, h_bmp.into());
            self.mem_dc = mem_dc;
            self.h_bmp = h_bmp;
            self.old_bmp = old_bmp;
            self.buf_w = w_px;
            self.buf_h = h_px;
            true
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_and_present<F>(
        &mut self,
        d2d: &D2DContext,
        hwnd: HWND,
        x_px: i32,
        y_px: i32,
        w_px: i32,
        h_px: i32,
        dpi_scale: f64,
        alpha: u8,
        draw: F,
    ) where
        F: FnOnce(&ID2D1RenderTarget, f32, f32),
    {
        self.render_and_present_gen(d2d, hwnd, x_px, y_px, w_px, h_px, dpi_scale, alpha, |rt, w, h, _| {
            draw(rt, w, h)
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_and_present_gen<F>(
        &mut self,
        d2d: &D2DContext,
        hwnd: HWND,
        x_px: i32,
        y_px: i32,
        w_px: i32,
        h_px: i32,
        dpi_scale: f64,
        alpha: u8,
        draw: F,
    ) where
        F: FnOnce(&ID2D1RenderTarget, f32, f32, u64),
    {
        if hwnd.0.is_null() || w_px <= 0 || h_px <= 0 {
            return;
        }

        if self.rt.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            if let Ok(new_rt) = unsafe { d2d.d2d_factory.CreateDCRenderTarget(&props) } {
                self.rt = Some(new_rt);
                self.rt_gen = self.rt_gen.wrapping_add(1);
            }
        }
        if !self.ensure_dib(w_px, h_px) {
            return;
        }
        let rt_gen = self.rt_gen;
        let Some(ref rt) = self.rt else { return };

        unsafe {
            let rc = RECT {
                left: 0,
                top: 0,
                right: w_px,
                bottom: h_px,
            };
            let dpi = (dpi_scale * 96.0).max(96.0) as f32;
            rt.SetDpi(dpi, dpi);
            if rt.BindDC(self.mem_dc, &rc).is_ok() {
                if let Ok(base_rt) = windows::core::Interface::cast::<ID2D1RenderTarget>(rt) {
                    base_rt.BeginDraw();
                    base_rt.Clear(Some(&RgbColor::rgba(0, 0, 0, 0).to_d2d()));
                    draw(
                        &base_rt,
                        w_px as f32 / dpi_scale as f32,
                        h_px as f32 / dpi_scale as f32,
                        rt_gen,
                    );
                    if base_rt.EndDraw(None, None).is_err() {
                        self.rt = None;
                    }
                }
            }

            let screen_dc = GetDC(None);
            let pt_dst = POINT { x: x_px, y: y_px };
            let size = SIZE { cx: w_px, cy: h_px };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen_dc),
                Some(&pt_dst),
                Some(&size),
                Some(self.mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen_dc);
        }
    }
}

/// Premultiplied alpha ID2D1HwndRenderTarget for DWM Acrylic/Mica Flyout windows.
pub struct HwndD2DSurface {
    rt: Option<ID2D1HwndRenderTarget>,
    rt_gen: u64,
    last_w: u32,
    last_h: u32,
}

impl Default for HwndD2DSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl HwndD2DSurface {
    pub fn new() -> Self {
        Self {
            rt: None,
            rt_gen: 0,
            last_w: 0,
            last_h: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_gen<F>(
        &mut self,
        d2d: &D2DContext,
        hwnd: HWND,
        w_px: u32,
        h_px: u32,
        dpi_scale: f64,
        clear: RgbColor,
        f: F,
    ) where
        F: FnOnce(&ID2D1RenderTarget, f32, f32, u64),
    {
        if hwnd.0.is_null() || w_px == 0 || h_px == 0 {
            return;
        }
        unsafe {
            if self.rt.is_none() {
                let sw_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: w_px,
                        height: h_px,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                let created = d2d
                    .d2d_factory
                    .CreateHwndRenderTarget(&sw_props, &hwnd_props)
                    .ok()
                    .or_else(|| {
                        let def_props = D2D1_RENDER_TARGET_PROPERTIES {
                            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                            ..sw_props
                        };
                        d2d.d2d_factory
                            .CreateHwndRenderTarget(&def_props, &hwnd_props)
                            .ok()
                    });
                if created.is_some() {
                    self.rt = created;
                    self.rt_gen = self.rt_gen.wrapping_add(1);
                    self.last_w = w_px;
                    self.last_h = h_px;
                }
            }
            let rt_gen = self.rt_gen;
            let Some(ref rt) = self.rt else { return };
            if self.last_w != w_px || self.last_h != h_px {
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: w_px,
                    height: h_px,
                });
                self.last_w = w_px;
                self.last_h = h_px;
            }
            let dpi = (dpi_scale * 96.0).max(96.0) as f32;
            rt.SetDpi(dpi, dpi);

            let Ok(base_rt) = windows::core::Interface::cast::<ID2D1RenderTarget>(rt) else {
                return;
            };
            base_rt.BeginDraw();
            base_rt.Clear(Some(&clear.to_d2d()));
            f(
                &base_rt,
                w_px as f32 / dpi_scale as f32,
                h_px as f32 / dpi_scale as f32,
                rt_gen,
            );
            if base_rt.EndDraw(None, None).is_err() {
                self.rt = None;
                self.last_w = 0;
                self.last_h = 0;
            }
        }
    }
}
