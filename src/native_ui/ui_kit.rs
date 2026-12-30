// Ported from Peripheral Battery & Device Hub: crates/app/src/render/ui_kit.rs
use crate::native_ui::d2d::D2DContext;
use crate::native_ui::theme::{RgbColor, ThemePalette};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Debug, Clone, Copy, Default)]
pub struct UiRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl UiRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

pub fn brush(rt: &ID2D1RenderTarget, c: RgbColor) -> Option<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&c.to_d2d(), None).ok() }
}

pub fn fill_round_rect(rt: &ID2D1RenderTarget, rc: UiRect, radius: f32, c: RgbColor) {
    if let Some(b) = brush(rt, c) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rc.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { rt.FillRoundedRectangle(&rr, &b) };
    }
}

pub fn draw_round_rect(rt: &ID2D1RenderTarget, rc: UiRect, radius: f32, c: RgbColor, stroke: f32) {
    if let Some(b) = brush(rt, c) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rc.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { rt.DrawRoundedRectangle(&rr, &b, stroke, None) };
    }
}

pub fn fill_ellipse(rt: &ID2D1RenderTarget, cx: f32, cy: f32, r: f32, c: RgbColor) {
    if let Some(b) = brush(rt, c) {
        let el = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe { rt.FillEllipse(&el, &b) };
    }
}

pub fn draw_line(
    rt: &ID2D1RenderTarget,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    c: RgbColor,
    stroke: f32,
) {
    if let Some(b) = brush(rt, c) {
        unsafe {
            rt.DrawLine(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 }, &b, stroke, None);
        }
    }
}

pub fn fill_round_rect_gradient(
    rt: &ID2D1RenderTarget,
    rc: UiRect,
    radius: f32,
    start_col: RgbColor,
    end_col: RgbColor,
    horizontal: bool,
) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: start_col.to_d2d(),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: end_col.to_d2d(),
        },
    ];
    let end_pt = if horizontal {
        Vector2 {
            X: rc.x + rc.w,
            Y: rc.y,
        }
    } else {
        Vector2 {
            X: rc.x,
            Y: rc.y + rc.h,
        }
    };
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { X: rc.x, Y: rc.y },
        endPoint: end_pt,
    };
    unsafe {
        if let Ok(col) =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        {
            if let Ok(br) = rt.CreateLinearGradientBrush(&props, None, &col) {
                let q = radius.min(rc.w * 0.5).min(rc.h * 0.5).max(0.0);
                let rr = D2D1_ROUNDED_RECT {
                    rect: rc.to_d2d(),
                    radiusX: q,
                    radiusY: q,
                };
                rt.FillRoundedRectangle(&rr, &br);
            }
        }
    }
}

/// Monitor-aligned blurred wallpaper backdrop slice for Smooth-style glass rendering.
pub struct WallpaperBackdrop<'a> {
    pub bmp: &'a ID2D1Bitmap,
    pub bmp_w: f32,
    pub bmp_h: f32,
    pub mon_w: f32,
    pub mon_h: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

pub fn draw_wallpaper_slice_rounded(
    rt: &ID2D1RenderTarget,
    wp: &WallpaperBackdrop<'_>,
    dst: UiRect,
    radius: f32,
) {
    if wp.bmp_w <= 0.0 || wp.bmp_h <= 0.0 || dst.w <= 0.0 || dst.h <= 0.0 {
        return;
    }
    let sx = wp.mon_w / wp.bmp_w.max(1.0);
    let sy = wp.mon_h / wp.bmp_h.max(1.0);
    let q = radius.min(dst.w * 0.5).min(dst.h * 0.5).max(0.0);
    let rr = D2D1_ROUNDED_RECT {
        rect: dst.to_d2d(),
        radiusX: q,
        radiusY: q,
    };
    unsafe {
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let props = D2D1_BRUSH_PROPERTIES {
            opacity: 1.0,
            transform: Matrix3x2 {
                M11: sx,
                M12: 0.0,
                M21: 0.0,
                M22: sy,
                M31: -wp.offset_x,
                M32: -wp.offset_y,
            },
        };
        if let Ok(br) = rt.CreateBitmapBrush(wp.bmp, Some(&bp), Some(&props)) {
            rt.FillRoundedRectangle(&rr, &br);
        }
    }
}

pub fn draw_glass_rim(rt: &ID2D1RenderTarget, rc: UiRect, radius: f32, pal: &ThemePalette) {
    let q = radius.min(rc.w * 0.5).min(rc.h * 0.5).max(0.0);
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: pal.rim_top.to_d2d(),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: pal.rim_bottom.to_d2d(),
        },
    ];
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { X: rc.x, Y: rc.y },
        endPoint: Vector2 {
            X: rc.x,
            Y: rc.y + rc.h,
        },
    };
    unsafe {
        if let Ok(col) =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        {
            if let Ok(br) = rt.CreateLinearGradientBrush(&props, None, &col) {
                let inset = 0.5;
                let inner = UiRect::new(rc.x + inset, rc.y + inset, rc.w - 1.0, rc.h - 1.0);
                let rq = (q - inset).max(0.0);
                let rr = D2D1_ROUNDED_RECT {
                    rect: inner.to_d2d(),
                    radiusX: rq,
                    radiusY: rq,
                };
                rt.DrawRoundedRectangle(&rr, &br, 1.0, None);
            }
        }
    }
}

pub fn draw_glass_shell_backdrop(
    rt: &ID2D1RenderTarget,
    rc: UiRect,
    radius: f32,
    pal: &ThemePalette,
    wp: Option<&WallpaperBackdrop<'_>>,
) {
    let q = radius.min(rc.w * 0.5).min(rc.h * 0.5).max(0.0);
    // Soft wide shadow + tight contact shadow
    fill_round_rect(
        rt,
        UiRect::new(rc.x, rc.y + 3.0, rc.w, rc.h),
        q,
        pal.shadow.with_alpha(pal.shadow.a * 0.28),
    );
    fill_round_rect(
        rt,
        UiRect::new(rc.x, rc.y + 1.0, rc.w, rc.h),
        q,
        pal.shadow.with_alpha(pal.shadow.a * 0.36),
    );
    if let Some(wp) = wp {
        draw_wallpaper_slice_rounded(rt, wp, rc, q);
    }
    // Smooth vertical hue-tinted gradient body
    fill_round_rect_gradient(rt, rc, q, pal.glass_top, pal.glass_bottom, false);
    if pal.is_dark && wp.is_some() {
        let sheen = RgbColor::from_hsl(pal.accent.hsl().0, 0.36, 0.22).with_alpha(0.14);
        fill_round_rect_gradient(rt, rc, q, sheen, sheen.with_alpha(0.0), false);
    }
    // Top-lit subtle rim gradient
    draw_glass_rim(rt, rc, q, pal);
}

pub fn draw_glass_shell(rt: &ID2D1RenderTarget, rc: UiRect, radius: f32, pal: &ThemePalette) {
    draw_glass_shell_backdrop(rt, rc, radius, pal, None);
}

pub fn draw_start_mark(
    rt: &ID2D1RenderTarget,
    rc: UiRect,
    pal: &ThemePalette,
    angle_deg: f32,
    scale: f32,
) {
    let cx = rc.x + rc.w * 0.5;
    let cy = rc.y + rc.h * 0.5;
    let transformed = angle_deg.abs() > 0.01 || (scale - 1.0).abs() > 0.001;
    let mut prev = Matrix3x2::identity();
    if transformed {
        let (s, c) = angle_deg.to_radians().sin_cos();
        let a = c * scale;
        let b = s * scale;
        let local = Matrix3x2 {
            M11: a,
            M12: b,
            M21: -b,
            M22: a,
            M31: cx - a * cx + b * cy,
            M32: cy - b * cx - a * cy,
        };
        unsafe {
            rt.GetTransform(&mut prev);
            let composed = Matrix3x2 {
                M11: local.M11 * prev.M11 + local.M12 * prev.M21,
                M12: local.M11 * prev.M12 + local.M12 * prev.M22,
                M21: local.M21 * prev.M11 + local.M22 * prev.M21,
                M22: local.M21 * prev.M12 + local.M22 * prev.M22,
                M31: local.M31 * prev.M11 + local.M32 * prev.M21 + prev.M31,
                M32: local.M31 * prev.M12 + local.M32 * prev.M22 + prev.M32,
            };
            rt.SetTransform(&composed);
        }
    }
    let s = rc.h * 0.285;
    let r = s * 0.38;
    let secondary = pal.accent.mix(pal.text_primary, 0.55);
    for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let q = UiRect::new(
            cx + if dx < 0.0 { -s - 1.0 } else { 1.0 },
            cy + if dy < 0.0 { -s - 1.0 } else { 1.0 },
            s,
            s,
        );
        let col = if dx * dy > 0.0 { pal.accent } else { secondary };
        fill_round_rect(rt, q, r, col);
    }
    if transformed {
        unsafe {
            rt.SetTransform(&prev);
        }
    }
}

pub fn draw_smooth_chart(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    values: &[f32],
    max_val: f32,
    color: RgbColor,
    fill_area: bool,
) {
    if values.len() < 2 || rc.w <= 2.0 || rc.h <= 2.0 {
        return;
    }
    let peak = max_val.max(1.0);
    let step = rc.w / (values.len() - 1) as f32;
    let pt = |i: usize| {
        let f = (values[i] / peak).clamp(0.0, 1.0);
        Vector2 {
            X: rc.x + i as f32 * step,
            Y: rc.y + rc.h - f * rc.h,
        }
    };
    let build_curve = |sink: &ID2D1GeometrySink| unsafe {
        for i in 1..values.len() {
            let p0 = pt(i - 1);
            let p1 = pt(i);
            let mx = (p0.X + p1.X) * 0.5;
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 { X: mx, Y: p0.Y },
                point2: Vector2 { X: mx, Y: p1.Y },
                point3: p1,
            });
        }
    };
    unsafe {
        if fill_area {
            if let Ok(geom) = d2d.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(
                        Vector2 {
                            X: rc.x,
                            Y: rc.y + rc.h,
                        },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLine(pt(0));
                    build_curve(&sink);
                    sink.AddLine(Vector2 {
                        X: rc.x + rc.w,
                        Y: rc.y + rc.h,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    if sink.Close().is_ok() {
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: color.with_alpha(color.a * 0.35).to_d2d(),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: color.with_alpha(0.0).to_d2d(),
                            },
                        ];
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: Vector2 { X: rc.x, Y: rc.y },
                            endPoint: Vector2 {
                                X: rc.x,
                                Y: rc.y + rc.h,
                            },
                        };
                        if let Ok(col) = rt.CreateGradientStopCollection(
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        ) {
                            if let Ok(br) = rt.CreateLinearGradientBrush(&props, None, &col) {
                                rt.FillGeometry(&geom, &br, None);
                            }
                        }
                    }
                }
            }
        }
        if let Ok(geom) = d2d.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = geom.Open() {
                sink.BeginFigure(pt(0), D2D1_FIGURE_BEGIN_HOLLOW);
                build_curve(&sink);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    if let Some(b) = brush(rt, color) {
                        rt.DrawGeometry(&geom, &b, 1.6, d2d.round_stroke.as_ref());
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_pill_slider(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    frac: f32,
    glyph: Option<&str>,
    pal: &ThemePalette,
    hovered: bool,
) {
    let f = frac.clamp(0.0, 1.0);
    let q = rc.h * 0.5;
    fill_round_rect(
        rt,
        rc,
        q,
        if hovered {
            pal.control_hover
        } else {
            pal.control_subtle
        },
    );
    let fill_w = (rc.h + (rc.w - rc.h).max(0.0) * f).max(rc.h.min(rc.w));
    let fill_col = if hovered {
        RgbColor {
            r: (pal.accent.r * 1.06).min(1.0),
            g: (pal.accent.g * 1.06).min(1.0),
            b: (pal.accent.b * 1.06).min(1.0),
            a: 1.0,
        }
    } else {
        pal.accent
    };
    fill_round_rect(rt, UiRect::new(rc.x, rc.y, fill_w, rc.h), q, fill_col);
    if let Some(gl) = glyph {
        let icon_rc = UiRect::new(rc.x, rc.y, rc.h, rc.h);
        draw_icon(rt, d2d, gl, icon_rc, (rc.h * 0.44).clamp(11.0, 17.0), pal.on_accent);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_control(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    items: &[&str],
    active_idx: usize,
    pal: &ThemePalette,
    hover: Option<(f32, f32)>,
) -> Vec<UiRect> {
    fill_round_rect(rt, rc, 12.0, pal.well);
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let pad = 3.0;
    let gap = 3.0;
    let inner_w = (rc.w - pad * 2.0 - gap * (n.saturating_sub(1) as f32)).max(1.0);
    let cell_w = inner_w / n as f32;
    let cell_h = (rc.h - pad * 2.0).max(1.0);
    let mut rects = Vec::with_capacity(n);
    for (i, label) in items.iter().enumerate() {
        let cr = UiRect::new(rc.x + pad + i as f32 * (cell_w + gap), rc.y + pad, cell_w, cell_h);
        let active = i == active_idx;
        let hov = hover.map(|(x, y)| cr.contains(x, y)).unwrap_or(false);
        if active {
            fill_round_rect(rt, cr, 9.5, pal.raised);
        } else if hov {
            fill_round_rect(rt, cr, 9.5, pal.glow);
        }
        draw_text(
            rt,
            d2d,
            label,
            UiRect::new(cr.x + 4.0, cr.y, (cr.w - 8.0).max(4.0), cr.h),
            12.0,
            if active { 600 } else { 400 },
            if active {
                pal.text_primary
            } else {
                pal.text_secondary
            },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        );
        rects.push(cr);
    }
    rects
}

pub fn draw_card(rt: &ID2D1RenderTarget, rc: UiRect, radius: f32, pal: &ThemePalette, hovered: bool) {
    fill_round_rect(
        rt,
        rc,
        radius,
        if hovered {
            pal.card_surface_hover
        } else {
            pal.card_surface
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    text: &str,
    rc: UiRect,
    size: f32,
    weight: u32,
    color: RgbColor,
    align: DWRITE_TEXT_ALIGNMENT,
    para: DWRITE_PARAGRAPH_ALIGNMENT,
    wrap: bool,
) {
    if let (Some(fmt), Some(b)) = (d2d.text_format(size, weight, align, para, wrap), brush(rt, color)) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            rt.DrawText(
                &wide,
                &fmt,
                &rc.to_d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

pub fn draw_icon(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    glyph: &str,
    rc: UiRect,
    size: f32,
    color: RgbColor,
) {
    if let (Some(fmt), Some(b)) = (d2d.icon_format(size), brush(rt, color)) {
        let wide: Vec<u16> = glyph.encode_utf16().collect();
        unsafe {
            rt.DrawText(
                &wide,
                &fmt,
                &rc.to_d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    label: &str,
    pal: &ThemePalette,
    accent: bool,
    hovered: bool,
) {
    let (bg, fg) = if accent {
        let a = if hovered {
            RgbColor {
                r: (pal.accent.r * 1.08).min(1.0),
                g: (pal.accent.g * 1.08).min(1.0),
                b: (pal.accent.b * 1.08).min(1.0),
                a: 1.0,
            }
        } else {
            pal.accent
        };
        (a, pal.on_accent)
    } else {
        (
            if hovered {
                pal.control_hover
            } else {
                pal.control_subtle
            },
            pal.text_primary,
        )
    };
    let q = (rc.h * 0.5).min(13.0);
    fill_round_rect(rt, rc, q, bg);
    draw_text(
        rt,
        d2d,
        label,
        rc,
        12.0,
        600,
        fg,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_icon_button(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    glyph: &str,
    pal: &ThemePalette,
    hovered: bool,
    active: bool,
) {
    let q = rc.h * 0.5;
    if active {
        fill_round_rect(rt, rc, q, pal.accent.with_alpha(if pal.is_dark { 0.24 } else { 0.16 }));
    } else if hovered {
        fill_round_rect(rt, rc, q, pal.glow);
    }
    let fg = if active {
        pal.accent
    } else if hovered {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    draw_icon(rt, d2d, glyph, rc, (rc.h * 0.46).clamp(10.0, 18.0), fg);
}

pub fn draw_pill_badge(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    label: &str,
    bg: RgbColor,
    fg: RgbColor,
) {
    fill_round_rect(rt, rc, rc.h * 0.5, bg);
    draw_text(
        rt,
        d2d,
        label,
        rc,
        9.5,
        700,
        fg,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
    );
}

pub fn draw_toggle_switch(rt: &ID2D1RenderTarget, rc: UiRect, on: bool, pal: &ThemePalette) {
    let r = rc.h * 0.5;
    let track = if on { pal.accent } else { pal.control_subtle };
    fill_round_rect(rt, rc, r, track);
    let knob_r = (rc.h * 0.5 - 3.5).max(4.0);
    let cx = if on {
        rc.x + rc.w - r
    } else {
        rc.x + r
    };
    let knob_col = if on { pal.on_accent } else { pal.text_secondary };
    fill_ellipse(rt, cx, rc.y + r, knob_r, knob_col);
}

pub fn draw_progress_bar(
    rt: &ID2D1RenderTarget,
    rc: UiRect,
    frac: f32,
    fill_color: RgbColor,
    track_color: RgbColor,
) {
    let r = (rc.h * 0.5).max(1.0);
    fill_round_rect(rt, rc, r, track_color);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.005 {
        let w = (rc.w * f).max(rc.h.min(rc.w));
        fill_round_rect(rt, UiRect::new(rc.x, rc.y, w, rc.h), r, fill_color);
    }
}

pub fn draw_slider(
    rt: &ID2D1RenderTarget,
    rc: UiRect,
    frac: f32,
    pal: &ThemePalette,
    hovered: bool,
) {
    let f = frac.clamp(0.0, 1.0);
    let track_h = 6.0;
    let ty = rc.y + (rc.h - track_h) * 0.5;
    let track_rc = UiRect::new(rc.x, ty, rc.w, track_h);
    draw_progress_bar(rt, track_rc, f, pal.accent, pal.progress_track);

    let knob_r = if hovered { 7.5 } else { 6.5 };
    let cx = rc.x + knob_r + (rc.w - knob_r * 2.0).max(0.0) * f;
    let cy = rc.y + rc.h * 0.5;
    fill_ellipse(rt, cx, cy, knob_r, pal.accent.mix(pal.text_primary, 0.35));
}

pub fn draw_sparkline(
    rt: &ID2D1RenderTarget,
    d2d: &D2DContext,
    rc: UiRect,
    values: &[f32],
    max_val: f32,
    color: RgbColor,
) {
    let pad = 2.0;
    let inner = UiRect::new(
        rc.x + pad,
        rc.y + pad,
        (rc.w - pad * 2.0).max(1.0),
        (rc.h - pad * 2.0).max(1.0),
    );
    draw_smooth_chart(rt, d2d, inner, values, max_val, color, true);
}

pub fn device_glyph(kind: &str) -> &'static str {
    match kind {
        "mouse" => "\u{E962}",
        "keyboard" => "\u{E765}",
        "headset" => "\u{E7F6}",
        "earbuds" => "\u{ED37}",
        "gamepad" => "\u{E7FC}",
        "stylus" => "\u{EDC6}",
        "speaker" => "\u{E7F5}",
        "phone" => "\u{E8EA}",
        _ => "\u{E702}",
    }
}

pub fn fmt_cpu_freq(mhz: u32, compact: bool) -> String {
    let ghz = mhz as f32 / 1000.0;
    if compact {
        if mhz < 1000 {
            format!("{mhz}M")
        } else {
            format!("{ghz:.1}G")
        }
    } else {
        format!("{ghz:.2} GHz")
    }
}

pub fn fmt_speed(bps: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bps as f64;
    if b >= MB {
        format!("{:.1}M", b / MB)
    } else if b >= KB {
        format!("{:.0}K", b / KB)
    } else {
        format!("{bps}B")
    }
}

pub fn fmt_time(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

pub fn fmt_short_dur(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m}m")
    }
}

pub fn fmt_remaining(secs: i64) -> String {
    if secs <= 0 {
        return "--".to_string();
    }
    let hrs = secs / 3600;
    let mins = (secs % 3600) / 60;
    if hrs >= 24 {
        format!("{}d {}h", hrs / 24, hrs % 24)
    } else if hrs > 0 {
        format!("{hrs}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// Draws a bitmap clipped to a rounded rectangle using cover scaling (fills box without distortion).
/// Uses a BitmapBrush with transform instead of CreateLayer/PushLayer for fast software rendering.
pub fn draw_bitmap_rounded_cover(
    rt: &ID2D1RenderTarget,
    _d2d: &D2DContext,
    bmp: &ID2D1Bitmap,
    src_w: f32,
    src_h: f32,
    dst: UiRect,
    radius: f32,
) {
    if src_w <= 0.0 || src_h <= 0.0 || dst.w <= 0.0 || dst.h <= 0.0 {
        return;
    }
    let scale = (dst.w / src_w).max(dst.h / src_h);
    let draw_w = src_w * scale;
    let draw_h = src_h * scale;
    let tx = dst.x - (draw_w - dst.w) * 0.5;
    let ty = dst.y - (draw_h - dst.h) * 0.5;
    let r = radius.min(dst.w * 0.5).min(dst.h * 0.5).max(0.0);
    let dst_rr = D2D1_ROUNDED_RECT {
        rect: dst.to_d2d(),
        radiusX: r,
        radiusY: r,
    };

    unsafe {
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let brush_props = D2D1_BRUSH_PROPERTIES {
            opacity: 1.0,
            transform: Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: tx,
                M32: ty,
            },
        };
        if let Ok(br) = rt.CreateBitmapBrush(bmp, Some(&bp), Some(&brush_props)) {
            rt.FillRoundedRectangle(&dst_rr, &br);
            return;
        }
        rt.DrawBitmap(
            bmp,
            Some(&dst.to_d2d()),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
}

/// Draws a bitmap scaled uniformly inside `dst` (contain).
pub fn draw_bitmap_contain(
    rt: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
    src_w: f32,
    src_h: f32,
    dst: UiRect,
    opacity: f32,
) {
    if src_w <= 0.0 || src_h <= 0.0 || dst.w <= 0.0 || dst.h <= 0.0 {
        return;
    }
    let scale = (dst.w / src_w).min(dst.h / src_h);
    let dw = src_w * scale;
    let dh = src_h * scale;
    let rc = UiRect::new(
        dst.x + (dst.w - dw) * 0.5,
        dst.y + (dst.h - dh) * 0.5,
        dw,
        dh,
    );
    unsafe {
        rt.DrawBitmap(
            bmp,
            Some(&rc.to_d2d()),
            opacity,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
}
