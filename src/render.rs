use std::collections::HashMap;
use std::mem::size_of;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, UpdateLayeredWindow, HICON, ULW_ALPHA,
};

use crate::config::{Rgb, SurfaceStyle};
use crate::peripherals::DeviceKind;
use crate::platform::{find_uwp_logo_png, to_wide};

pub fn color_f(rgb: Rgb, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (rgb.r as f32) / 255.0,
        g: (rgb.g as f32) / 255.0,
        b: (rgb.b as f32) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

pub fn rgba_u8(r: u8, g: u8, b: u8, a: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: (a as f32) / 255.0,
    }
}

#[derive(Clone, Copy)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct GfxEngine {
    pub d2d_factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    pub wic: IWICImagingFactory,
    pub rt: ID2D1DCRenderTarget,
    text_cache: HashMap<(u16, u8, bool, bool, bool), IDWriteTextFormat>,
    icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
}

impl GfxEngine {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: Default::default(),
            };
            let rt = d2d_factory.CreateDCRenderTarget(&props)?;
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            Ok(Self {
                d2d_factory,
                dwrite,
                wic,
                rt,
                text_cache: HashMap::new(),
                icon_cache: HashMap::new(),
            })
        }
    }

    pub fn brush(&self, col: D2D1_COLOR_F) -> windows::core::Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&col, None) }
    }

    pub fn linear_gradient(
        &self,
        start: D2D_POINT_2F,
        end: D2D_POINT_2F,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> windows::core::Result<ID2D1LinearGradientBrush> {
        unsafe {
            let col = self
                .rt
                .CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            self.rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: start,
                    endPoint: end,
                },
                None,
                &col,
            )
        }
    }

    pub fn text_format(
        &mut self,
        size_px: f32,
        weight: u8,
        mono: bool,
        wrap: bool,
    ) -> Option<IDWriteTextFormat> {
        self.text_format_aligned(size_px, weight, mono, wrap, false)
    }

    pub fn text_format_aligned(
        &mut self,
        size_px: f32,
        weight: u8,
        mono: bool,
        wrap: bool,
        top_align: bool,
    ) -> Option<IDWriteTextFormat> {
        let key = ((size_px * 10.0).round() as u16, weight, mono, wrap, top_align);
        if let Some(fmt) = self.text_cache.get(&key) {
            return Some(fmt.clone());
        }
        let fam = if mono { "Cascadia Mono" } else { "Segoe UI" };
        let fam_w = to_wide(fam);
        let loc_w = to_wide("en-us");
        let dw_weight = match weight {
            2 => DWRITE_FONT_WEIGHT_BOLD,
            1 => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            _ => DWRITE_FONT_WEIGHT_MEDIUM,
        };
        unsafe {
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(fam_w.as_ptr()),
                    None,
                    dw_weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_px,
                    PCWSTR(loc_w.as_ptr()),
                )
                .ok()?;
            let _ = fmt.SetParagraphAlignment(if top_align {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if !wrap {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(ellipsis) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&trim, &ellipsis);
                }
            }
            self.text_cache.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    pub fn measure_wrapped_height(&mut self, text: &str, max_w: f32, size_px: f32, weight: u8) -> f32 {
        let min_h = (size_px * 1.32).ceil();
        if text.is_empty() {
            return min_h;
        }
        let Some(fmt) = self.text_format_aligned(size_px, weight, false, true, true) else {
            return min_h;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &fmt, max_w.max(12.0), 4096.0) else {
                return min_h;
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_ok() {
                m.height.ceil().max(min_h)
            } else {
                min_h
            }
        }
    }

    pub fn draw_text_top(
        &mut self,
        text: &str,
        rect: D2D_RECT_F,
        size_px: f32,
        weight: u8,
        mono: bool,
        wrap: bool,
        align: TextAlign,
        col: D2D1_COLOR_F,
    ) {
        if text.is_empty() {
            return;
        }
        let Some(fmt) = self.text_format_aligned(size_px, weight, mono, wrap, true) else {
            return;
        };
        let Ok(br) = self.brush(col) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(match align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.rt
                .DrawText(&wide, &fmt, &rect, &br, Default::default(), Default::default());
        }
    }

    pub fn draw_text(
        &mut self,
        text: &str,
        rect: D2D_RECT_F,
        size_px: f32,
        weight: u8,
        mono: bool,
        wrap: bool,
        align: TextAlign,
        col: D2D1_COLOR_F,
    ) {
        if text.is_empty() {
            return;
        }
        let Some(fmt) = self.text_format(size_px, weight, mono, wrap) else {
            return;
        };
        let Ok(br) = self.brush(col) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(match align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.rt
                .DrawText(&wide, &fmt, &rect, &br, Default::default(), Default::default());
        }
    }

    pub fn draw_liquid_glass_panel(
        &self,
        rect: D2D_RECT_F,
        radius: f32,
        surface: SurfaceStyle,
        accent: Rgb,
        glass_sheen: bool,
        alpha_offset: i16,
        highlighted: bool,
    ) {
        let w = (rect.right - rect.left).max(1.0);
        let h = (rect.bottom - rect.top).max(1.0);
        let rad = radius.min(w * 0.5).min(h * 0.5);
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: rad,
            radiusY: rad,
        };

        let raw_a = surface.alpha as f32;
        let eff_off = (alpha_offset as f32) * (raw_a / 140.0).min(1.0);
        let glass_base = (raw_a * 0.92 + eff_off).round().clamp(0.0, 248.0) as u8;
        let base_a = if surface.solid { 253 } else { glass_base };
        let top_boost = (base_a / 2).min(14);
        let bot_boost = (base_a / 2).min(if surface.is_light { 18 } else { 20 });
        let rgb = surface.rgb;

        let stops = if surface.solid {
            let c0 = rgb.lighten(6);
            let c1 = rgb.lighten(-6);
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color_f(c0, 253.0 / 255.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color_f(c1, 1.0),
                },
            ]
        } else {
            let c0 = rgb.lighten(if surface.is_light { 10 } else { 16 });
            let c1 = rgb.lighten(if surface.is_light { -8 } else { -4 });
            let a0 = base_a.saturating_add(top_boost).clamp(2, 244);
            let a1 = base_a.saturating_add(bot_boost).clamp(2, 248);
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color_f(c0, a0 as f32 / 255.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color_f(c1, a1 as f32 / 255.0),
                },
            ]
        };

        unsafe {
            if let Ok(bg) = self.linear_gradient(
                D2D_POINT_2F { x: rect.left, y: rect.top },
                D2D_POINT_2F { x: rect.left, y: rect.bottom },
                &stops,
            ) {
                self.rt.FillRoundedRectangle(&rr, &bg);
            }

            if !surface.solid && glass_sheen && base_a > 0 {
                let sheen_scale = (base_a as f32 / 110.0).min(1.0);
                let top_a = ((if surface.is_light { 96.0 } else { 46.0 }) * sheen_scale) / 255.0;
                let sheen_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: top_a },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.48,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                    },
                ];
                if let Ok(sh) = self.linear_gradient(
                    D2D_POINT_2F { x: rect.left, y: rect.top },
                    D2D_POINT_2F { x: rect.left, y: rect.bottom },
                    &sheen_stops,
                ) {
                    self.rt.FillRoundedRectangle(&rr, &sh);
                }
            }

            let rim_scale = if surface.solid {
                1.0
            } else {
                (base_a as f32 / 90.0).clamp(0.48, 1.0)
            };
            let rim_stops = if highlighted {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: color_f(accent, 0.90) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: color_f(accent, 0.45) },
                ]
            } else if surface.solid {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: color_f(accent, 0.58) },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: if surface.is_light {
                            rgba_u8(15, 23, 42, 76)
                        } else {
                            rgba_u8(255, 255, 255, 42)
                        },
                    },
                ]
            } else if surface.is_light {
                [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.88 * rim_scale },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a: 0.25 * rim_scale },
                    },
                ]
            } else {
                [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.44 * rim_scale },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.11 * rim_scale },
                    },
                ]
            };
            if let Ok(rim) = self.linear_gradient(
                D2D_POINT_2F { x: rect.left, y: rect.top },
                D2D_POINT_2F { x: rect.left, y: rect.bottom },
                &rim_stops,
            ) {
                self.rt.DrawRoundedRectangle(&rr, &rim, if surface.solid { 1.35 } else { 1.15 }, None);
            }
        }
    }

    pub fn draw_arc_ring(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke: f32,
        percent: f32,
        track_col: D2D1_COLOR_F,
        fill_col: D2D1_COLOR_F,
    ) {
        let pct = percent.clamp(0.0, 100.0);
        unsafe {
            if let Ok(tbr) = self.brush(track_col) {
                let ell = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: radius,
                    radiusY: radius,
                };
                self.rt.DrawEllipse(&ell, &tbr, stroke, None);
            }
            if pct <= 0.5 {
                return;
            }
            let Ok(fbr) = self.brush(fill_col) else { return };
            if pct >= 99.5 {
                let ell = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: radius,
                    radiusY: radius,
                };
                self.rt.DrawEllipse(&ell, &fbr, stroke, None);
                return;
            }
            let start = D2D_POINT_2F { x: cx, y: cy - radius };
            let angle = (pct / 100.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let end = D2D_POINT_2F {
                x: cx + angle.cos() * radius,
                y: cy + angle.sin() * radius,
            };
            if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(
                        start,
                        windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: end,
                        size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                            width: radius,
                            height: radius,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if pct > 50.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    });
                    sink.EndFigure(
                        windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN,
                    );
                    let _ = sink.Close();
                    self.rt.DrawGeometry(&geo, &fbr, stroke, None);
                }
            }
        }
    }

    pub fn draw_battery_icon(
        &self,
        x: f32,
        y: f32,
        pct: u8,
        has_battery: bool,
        charging: bool,
        is_light: bool,
        fg: Rgb,
        ok: Rgb,
        warn: Rgb,
        danger: Rgb,
    ) {
        unsafe {
            if !has_battery {
                if let Ok(br) = self.brush(color_f(fg, 0.88)) {
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: x + 3.0, top: y + 1.5, right: x + 15.0, bottom: y + 12.5 },
                        radiusX: 2.2,
                        radiusY: 2.2,
                    };
                    self.rt.DrawRoundedRectangle(&r, &br, 1.3, None);
                    let inner = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: x + 6.5, top: y + 4.8, right: x + 11.5, bottom: y + 9.2 },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    };
                    self.rt.FillRoundedRectangle(&inner, &br);
                }
                return;
            }
            let body = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x + 1.0, top: y + 1.8, right: x + 18.6, bottom: y + 12.2 },
                radiusX: 2.8,
                radiusY: 2.8,
            };
            if let Ok(rim) = self.brush(color_f(fg, 0.76)) {
                self.rt.DrawRoundedRectangle(&body, &rim, 1.25, None);
                let cap = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: x + 19.6, top: y + 4.6, right: x + 21.7, bottom: y + 9.4 },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                self.rt.FillRoundedRectangle(&cap, &rim);
            }
            let fill_col = if charging {
                if is_light { Rgb::new(5, 150, 105) } else { ok }
            } else if pct <= 15 {
                danger
            } else if pct <= 25 {
                warn
            } else {
                fg
            };
            let max_w = 13.6f32;
            let fw = if pct > 0 { (max_w * (pct as f32 / 100.0)).max(1.8) } else { 0.0 };
            if fw > 0.0 {
                if let Ok(fbr) = self.brush(color_f(fill_col, 0.92)) {
                    let fr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: x + 3.0, top: y + 3.8, right: x + 3.0 + fw, bottom: y + 10.2 },
                        radiusX: 1.3,
                        radiusY: 1.3,
                    };
                    self.rt.FillRoundedRectangle(&fr, &fbr);
                }
            }
        }
    }

    pub fn draw_device_icon(&self, kind: DeviceKind, cx: f32, cy: f32, sz: f32, col: D2D1_COLOR_F) {
        let Ok(br) = self.brush(col) else { return };
        let s = sz.clamp(10.0, 26.0);
        let sw = (s * 0.105).clamp(1.15, 1.85);
        unsafe {
            match kind {
                DeviceKind::Mouse => {
                    let hw = s * 0.30;
                    let hh = s * 0.44;
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh },
                        radiusX: hw,
                        radiusY: hw,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, sw, None);
                    self.rt.DrawLine(
                        D2D_POINT_2F { x: cx, y: cy - hh * 0.58 },
                        D2D_POINT_2F { x: cx, y: cy - hh * 0.10 },
                        &br,
                        sw * 1.15,
                        None,
                    );
                }
                DeviceKind::Headphone => {
                    let r = s * 0.38;
                    let steps = 10;
                    for i in 0..steps {
                        let a0 = std::f32::consts::PI + (std::f32::consts::PI * (i as f32) / (steps as f32));
                        let a1 = std::f32::consts::PI + (std::f32::consts::PI * ((i + 1) as f32) / (steps as f32));
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + a0.cos() * r, y: cy + 0.08 * s + a0.sin() * r },
                            D2D_POINT_2F { x: cx + a1.cos() * r, y: cy + 0.08 * s + a1.sin() * r },
                            &br,
                            sw,
                            None,
                        );
                    }
                    let cup_w = s * 0.18;
                    let cup_h = s * 0.34;
                    let lc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - r - cup_w * 0.35, top: cy + 0.04 * s, right: cx - r + cup_w * 0.65, bottom: cy + 0.04 * s + cup_h },
                        radiusX: cup_w * 0.45,
                        radiusY: cup_w * 0.45,
                    };
                    let rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx + r - cup_w * 0.65, top: cy + 0.04 * s, right: cx + r + cup_w * 0.35, bottom: cy + 0.04 * s + cup_h },
                        radiusX: cup_w * 0.45,
                        radiusY: cup_w * 0.45,
                    };
                    self.rt.FillRoundedRectangle(&lc, &br);
                    self.rt.FillRoundedRectangle(&rc, &br);
                }
                DeviceKind::Keyboard => {
                    let hw = s * 0.46;
                    let hh = s * 0.28;
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh },
                        radiusX: s * 0.10,
                        radiusY: s * 0.10,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, sw, None);
                    for k in -2..=2 {
                        let kx = cx + (k as f32) * (s * 0.15);
                        self.rt.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy - hh * 0.30 }, radiusX: s * 0.045, radiusY: s * 0.045 },
                            &br,
                        );
                    }
                    self.rt.DrawLine(
                        D2D_POINT_2F { x: cx - hw * 0.45, y: cy + hh * 0.36 },
                        D2D_POINT_2F { x: cx + hw * 0.45, y: cy + hh * 0.36 },
                        &br,
                        sw,
                        None,
                    );
                }
                DeviceKind::Gamepad => {
                    let hw = s * 0.46;
                    let hh = s * 0.28;
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh },
                        radiusX: hh * 0.85,
                        radiusY: hh * 0.85,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, sw, None);
                    let lx = cx - hw * 0.46;
                    let arm = s * 0.11;
                    self.rt.DrawLine(D2D_POINT_2F { x: lx - arm, y: cy }, D2D_POINT_2F { x: lx + arm, y: cy }, &br, sw, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: lx, y: cy - arm }, D2D_POINT_2F { x: lx, y: cy + arm }, &br, sw, None);
                    let dr = (s * 0.06).max(1.0);
                    self.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + hw * 0.34, y: cy - hh * 0.24 }, radiusX: dr, radiusY: dr }, &br);
                    self.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + hw * 0.56, y: cy + hh * 0.22 }, radiusX: dr, radiusY: dr }, &br);
                }
                DeviceKind::Other => {
                    let h = s * 0.38;
                    let w = s * 0.24;
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy - h }, D2D_POINT_2F { x: cx, y: cy + h }, &br, sw, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy - h }, D2D_POINT_2F { x: cx + w, y: cy - h * 0.45 }, &br, sw, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + w, y: cy - h * 0.45 }, D2D_POINT_2F { x: cx - w * 0.85, y: cy + h * 0.45 }, &br, sw, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy + h }, D2D_POINT_2F { x: cx + w, y: cy + h * 0.45 }, &br, sw, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + w, y: cy + h * 0.45 }, D2D_POINT_2F { x: cx - w * 0.85, y: cy - h * 0.45 }, &br, sw, None);
                }
            }
        }
    }

    pub fn draw_glyph(&self, kind: &str, cx: f32, cy: f32, sz: f32, col: D2D1_COLOR_F) {
        let Ok(br) = self.brush(col) else { return };
        let h = sz * 0.5;
        unsafe {
            match kind {
                "play" => {
                    if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: cx - h * 0.55, y: cy - h * 0.8 }, Default::default());
                            sink.AddLine(D2D_POINT_2F { x: cx + h * 0.85, y: cy });
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.55, y: cy + h * 0.8 });
                            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.rt.FillGeometry(&geo, &br, None);
                        }
                    }
                }
                "pause" => {
                    let bw = (sz * 0.24).max(2.6);
                    let bh = sz * 0.78;
                    let r1 = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - bw * 1.4, top: cy - bh * 0.5, right: cx - bw * 0.4, bottom: cy + bh * 0.5 },
                        radiusX: 1.0, radiusY: 1.0,
                    };
                    let r2 = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx + bw * 0.4, top: cy - bh * 0.5, right: cx + bw * 1.4, bottom: cy + bh * 0.5 },
                        radiusX: 1.0, radiusY: 1.0,
                    };
                    self.rt.FillRoundedRectangle(&r1, &br);
                    self.rt.FillRoundedRectangle(&r2, &br);
                }
                "prev" => {
                    let bar = D2D_RECT_F { left: cx - h * 0.75, top: cy - h * 0.65, right: cx - h * 0.48, bottom: cy + h * 0.65 };
                    self.rt.FillRectangle(&bar, &br);
                    if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: cx + h * 0.75, y: cy - h * 0.68 }, Default::default());
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.35, y: cy });
                            sink.AddLine(D2D_POINT_2F { x: cx + h * 0.75, y: cy + h * 0.68 });
                            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.rt.FillGeometry(&geo, &br, None);
                        }
                    }
                }
                "next" => {
                    let bar = D2D_RECT_F { left: cx + h * 0.48, top: cy - h * 0.65, right: cx + h * 0.75, bottom: cy + h * 0.65 };
                    self.rt.FillRectangle(&bar, &br);
                    if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: cx - h * 0.75, y: cy - h * 0.68 }, Default::default());
                            sink.AddLine(D2D_POINT_2F { x: cx + h * 0.35, y: cy });
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.75, y: cy + h * 0.68 });
                            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.rt.FillGeometry(&geo, &br, None);
                        }
                    }
                }
                "volume" | "mute" => {
                    if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: cx - h * 0.78, y: cy - h * 0.32 }, Default::default());
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.32, y: cy - h * 0.32 });
                            sink.AddLine(D2D_POINT_2F { x: cx + h * 0.12, y: cy - h * 0.72 });
                            sink.AddLine(D2D_POINT_2F { x: cx + h * 0.12, y: cy + h * 0.72 });
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.32, y: cy + h * 0.32 });
                            sink.AddLine(D2D_POINT_2F { x: cx - h * 0.78, y: cy + h * 0.32 });
                            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.rt.FillGeometry(&geo, &br, None);
                        }
                    }
                    if kind == "mute" {
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + h * 0.32, y: cy - h * 0.36 },
                            D2D_POINT_2F { x: cx + h * 0.85, y: cy + h * 0.36 },
                            &br, 1.5, None,
                        );
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + h * 0.85, y: cy - h * 0.36 },
                            D2D_POINT_2F { x: cx + h * 0.32, y: cy + h * 0.36 },
                            &br, 1.5, None,
                        );
                    } else {
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + h * 0.42, y: cy - h * 0.32 },
                            D2D_POINT_2F { x: cx + h * 0.42, y: cy + h * 0.32 },
                            &br, 1.4, None,
                        );
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + h * 0.74, y: cy - h * 0.56 },
                            D2D_POINT_2F { x: cx + h * 0.74, y: cy + h * 0.56 },
                            &br, 1.4, None,
                        );
                    }
                }
                "lyrics" => {
                    for (dy, rw) in [(-h * 0.5, h * 1.4), (0.0, h * 1.0), (h * 0.5, h * 1.25)] {
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx - h * 0.7, y: cy + dy },
                            D2D_POINT_2F { x: cx - h * 0.7 + rw, y: cy + dy },
                            &br, 1.5, None,
                        );
                    }
                }
                "close" => {
                    let d = h * 0.55;
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - d, y: cy - d }, D2D_POINT_2F { x: cx + d, y: cy + d }, &br, 1.6, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + d, y: cy - d }, D2D_POINT_2F { x: cx - d, y: cy + d }, &br, 1.6, None);
                }
                "folder" => {
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.8, top: cy - h * 0.45, right: cx + h * 0.8, bottom: cy + h * 0.68 },
                        radiusX: 2.0, radiusY: 2.0,
                    };
                    self.rt.DrawRoundedRectangle(&r, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.8, y: cy - h * 0.65 }, D2D_POINT_2F { x: cx - h * 0.1, y: cy - h * 0.65 }, &br, 1.6, None);
                }
                "vesper" => {
                    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: h * 0.88, radiusY: h * 0.88 };
                    self.rt.DrawEllipse(&ell, &br, 1.6, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.42, y: cy - h * 0.38 }, D2D_POINT_2F { x: cx, y: cy + h * 0.48 }, &br, 1.9, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.42, y: cy - h * 0.38 }, D2D_POINT_2F { x: cx, y: cy + h * 0.48 }, &br, 1.9, None);
                }
                "mixer" => {
                    for (dx, ky) in [(-h * 0.52, -h * 0.15), (0.0, h * 0.22), (h * 0.52, -h * 0.25)] {
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + dx, y: cy - h * 0.72 },
                            D2D_POINT_2F { x: cx + dx, y: cy + h * 0.72 },
                            &br, 1.4, None,
                        );
                        let ell = D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: cx + dx, y: cy + ky },
                            radiusX: (sz * 0.13).max(1.8),
                            radiusY: (sz * 0.13).max(1.8),
                        };
                        self.rt.FillEllipse(&ell, &br);
                    }
                }
                "sun" => {
                    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: h * 0.45, radiusY: h * 0.45 };
                    self.rt.FillEllipse(&ell, &br);
                    for i in 0..8 {
                        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                        let (s, c) = a.sin_cos();
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + c * h * 0.62, y: cy + s * h * 0.62 },
                            D2D_POINT_2F { x: cx + c * h * 0.90, y: cy + s * h * 0.90 },
                            &br, 1.5, None,
                        );
                    }
                }
                "cloud" => {
                    let base = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.78, top: cy - h * 0.05, right: cx + h * 0.78, bottom: cy + h * 0.55 },
                        radiusX: h * 0.30, radiusY: h * 0.30,
                    };
                    self.rt.FillRoundedRectangle(&base, &br);
                    let puff1 = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - h * 0.18, y: cy - h * 0.14 }, radiusX: h * 0.42, radiusY: h * 0.42 };
                    let puff2 = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + h * 0.28, y: cy + h * 0.02 }, radiusX: h * 0.32, radiusY: h * 0.32 };
                    self.rt.FillEllipse(&puff1, &br);
                    self.rt.FillEllipse(&puff2, &br);
                }
                "rain" => {
                    let base = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.75, top: cy - h * 0.30, right: cx + h * 0.75, bottom: cy + h * 0.22 },
                        radiusX: h * 0.26, radiusY: h * 0.26,
                    };
                    self.rt.FillRoundedRectangle(&base, &br);
                    let puff = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - h * 0.10, y: cy - h * 0.34 }, radiusX: h * 0.38, radiusY: h * 0.36 };
                    self.rt.FillEllipse(&puff, &br);
                    for dx in [-h * 0.40, 0.0, h * 0.40] {
                        self.rt.DrawLine(
                            D2D_POINT_2F { x: cx + dx, y: cy + h * 0.38 },
                            D2D_POINT_2F { x: cx + dx - h * 0.14, y: cy + h * 0.78 },
                            &br, 1.5, None,
                        );
                    }
                }
                "check" => {
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.55, y: cy + h * 0.02 }, D2D_POINT_2F { x: cx - h * 0.12, y: cy + h * 0.46 }, &br, 1.8, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.12, y: cy + h * 0.46 }, D2D_POINT_2F { x: cx + h * 0.60, y: cy - h * 0.44 }, &br, 1.8, None);
                }
                "lock" => {
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.58, top: cy - h * 0.10, right: cx + h * 0.58, bottom: cy + h * 0.72 },
                        radiusX: 2.0, radiusY: 2.0,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, 1.5, None);
                    let shackle = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.34, top: cy - h * 0.70, right: cx + h * 0.34, bottom: cy - h * 0.08 },
                        radiusX: h * 0.32, radiusY: h * 0.32,
                    };
                    self.rt.DrawRoundedRectangle(&shackle, &br, 1.4, None);
                }
                "unlock" => {
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.58, top: cy - h * 0.06, right: cx + h * 0.58, bottom: cy + h * 0.72 },
                        radiusX: 2.0, radiusY: 2.0,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.32, y: cy - h * 0.06 }, D2D_POINT_2F { x: cx - h * 0.32, y: cy - h * 0.54 }, &br, 1.4, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.32, y: cy - h * 0.54 }, D2D_POINT_2F { x: cx + h * 0.36, y: cy - h * 0.54 }, &br, 1.4, None);
                }
                "timer" => {
                    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + h * 0.10 }, radiusX: h * 0.66, radiusY: h * 0.66 };
                    self.rt.DrawEllipse(&ell, &br, 1.4, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.28, y: cy - h * 0.74 }, D2D_POINT_2F { x: cx + h * 0.28, y: cy - h * 0.74 }, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy + h * 0.10 }, D2D_POINT_2F { x: cx, y: cy - h * 0.30 }, &br, 1.4, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy + h * 0.10 }, D2D_POINT_2F { x: cx + h * 0.34, y: cy + h * 0.10 }, &br, 1.4, None);
                }
                "clipboard" => {
                    let body = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.58, top: cy - h * 0.50, right: cx + h * 0.58, bottom: cy + h * 0.76 },
                        radiusX: 2.0, radiusY: 2.0,
                    };
                    self.rt.DrawRoundedRectangle(&body, &br, 1.4, None);
                    let clip = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.28, top: cy - h * 0.74, right: cx + h * 0.28, bottom: cy - h * 0.36 },
                        radiusX: 1.5, radiusY: 1.5,
                    };
                    self.rt.FillRoundedRectangle(&clip, &br);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.30, y: cy + h * 0.04 }, D2D_POINT_2F { x: cx + h * 0.30, y: cy + h * 0.04 }, &br, 1.2, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.30, y: cy + h * 0.36 }, D2D_POINT_2F { x: cx + h * 0.18, y: cy + h * 0.36 }, &br, 1.2, None);
                }
                "headset" => {
                    if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: cx - h * 0.68, y: cy + h * 0.16 }, windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW);
                            sink.AddArc(&D2D1_ARC_SEGMENT {
                                point: D2D_POINT_2F { x: cx + h * 0.68, y: cy + h * 0.16 },
                                size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F { width: h * 0.68, height: h * 0.74 },
                                rotationAngle: 0.0,
                                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                                arcSize: D2D1_ARC_SIZE_SMALL,
                            });
                            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
                            let _ = sink.Close();
                            self.rt.DrawGeometry(&geo, &br, 1.5, None);
                        }
                    }
                    let lcup = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - h * 0.78, top: cy + h * 0.06, right: cx - h * 0.42, bottom: cy + h * 0.66 }, radiusX: 2.0, radiusY: 2.0 };
                    let rcup = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx + h * 0.42, top: cy + h * 0.06, right: cx + h * 0.78, bottom: cy + h * 0.66 }, radiusX: 2.0, radiusY: 2.0 };
                    self.rt.FillRoundedRectangle(&lcup, &br);
                    self.rt.FillRoundedRectangle(&rcup, &br);
                }
                "mic" => {
                    let cap = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.28, top: cy - h * 0.72, right: cx + h * 0.28, bottom: cy + h * 0.14 },
                        radiusX: h * 0.28, radiusY: h * 0.28,
                    };
                    self.rt.FillRoundedRectangle(&cap, &br);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy + h * 0.34 }, D2D_POINT_2F { x: cx, y: cy + h * 0.72 }, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.34, y: cy + h * 0.72 }, D2D_POINT_2F { x: cx + h * 0.34, y: cy + h * 0.72 }, &br, 1.5, None);
                }
                "external" => {
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - h * 0.66, top: cy - h * 0.36, right: cx + h * 0.36, bottom: cy + h * 0.66 },
                        radiusX: 2.0, radiusY: 2.0,
                    };
                    self.rt.DrawRoundedRectangle(&r, &br, 1.4, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.08, y: cy + h * 0.08 }, D2D_POINT_2F { x: cx + h * 0.66, y: cy - h * 0.66 }, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.20, y: cy - h * 0.66 }, D2D_POINT_2F { x: cx + h * 0.66, y: cy - h * 0.66 }, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.66, y: cy - h * 0.66 }, D2D_POINT_2F { x: cx + h * 0.66, y: cy - h * 0.20 }, &br, 1.5, None);
                }
                "chevron_left" => {
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.26, y: cy - h * 0.56 }, D2D_POINT_2F { x: cx - h * 0.30, y: cy }, &br, 1.6, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.30, y: cy }, D2D_POINT_2F { x: cx + h * 0.26, y: cy + h * 0.56 }, &br, 1.6, None);
                }
                "chevron_right" => {
                    self.rt.DrawLine(D2D_POINT_2F { x: cx - h * 0.26, y: cy - h * 0.56 }, D2D_POINT_2F { x: cx + h * 0.30, y: cy }, &br, 1.6, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.30, y: cy }, D2D_POINT_2F { x: cx - h * 0.26, y: cy + h * 0.56 }, &br, 1.6, None);
                }
                "search" => {
                    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - h * 0.14, y: cy - h * 0.14 }, radiusX: h * 0.48, radiusY: h * 0.48 };
                    self.rt.DrawEllipse(&ell, &br, 1.5, None);
                    self.rt.DrawLine(D2D_POINT_2F { x: cx + h * 0.22, y: cy + h * 0.22 }, D2D_POINT_2F { x: cx + h * 0.68, y: cy + h * 0.68 }, &br, 1.7, None);
                }
                _ => {
                    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: h * 0.55, radiusY: h * 0.55 };
                    self.rt.FillEllipse(&ell, &br);
                }
            }
        }
    }

    pub fn decode_image_pixels(&self, data: &[u8]) -> Option<DecodedImage> {
        if data.is_empty() {
            return None;
        }
        unsafe {
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
            let mut written = 0u32;
            stream
                .Write(data.as_ptr() as *const _, data.len() as u32, Some(&mut written))
                .ok()
                .ok()?;
            let _ = stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None);
            let decoder = self
                .wic
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let conv = self.wic.CreateFormatConverter().ok()?;
            conv.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
            let src: windows::Win32::Graphics::Imaging::IWICBitmapSource = conv.cast().ok()?;
            let mut w = 0u32;
            let mut h = 0u32;
            src.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 || w > 2048 || h > 2048 {
                return None;
            }
            let stride = w * 4;
            let mut buf = vec![0u8; (stride * h) as usize];
            src.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
            Some(DecodedImage { width: w, height: h, bgra: buf })
        }
    }

    pub fn draw_decoded_image_rounded(&self, img: &DecodedImage, rect: D2D_RECT_F, radius: f32) {
        if img.width == 0 || img.height == 0 || img.bgra.is_empty() {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            let Ok(bmp) = self.rt.CreateBitmap(
                windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                    width: img.width,
                    height: img.height,
                },
                Some(img.bgra.as_ptr() as *const _),
                img.width * 4,
                &props,
            ) else {
                return;
            };
            if radius > 0.5 {
                let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
                if let Ok(geo) = self.d2d_factory.CreateRoundedRectangleGeometry(&rr) {
                    if let Ok(layer) = self.rt.CreateLayer(None) {
                        let params = D2D1_LAYER_PARAMETERS {
                            contentBounds: rect,
                            geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: Default::default(),
                        };
                        self.rt.PushLayer(&params, &layer);
                        self.rt.DrawBitmap(&bmp, Some(&rect), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                        self.rt.PopLayer();
                        // Drop manually held COM refs cleanly
                        let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
                        let _ = std::mem::ManuallyDrop::into_inner(params.opacityBrush);
                        return;
                    }
                }
            }
            self.rt.DrawBitmap(&bmp, Some(&rect), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
    }

    pub fn draw_karaoke_text(
        &mut self,
        text: &str,
        rect: D2D_RECT_F,
        size_px: f32,
        sweep_ratio: f32,
        base_col: D2D1_COLOR_F,
        active_col: D2D1_COLOR_F,
        accent_col: D2D1_COLOR_F,
    ) {
        if text.is_empty() {
            return;
        }
        let max_w = (rect.right - rect.left).max(10.0);
        let max_h = (rect.bottom - rect.top).max(12.0);
        let Some(fmt) = self.text_format_aligned(size_px, 2, false, true, true) else {
            return;
        };
        let Ok(base_br) = self.brush(base_col) else { return };
        let Ok(act_br) = self.brush(active_col) else { return };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let origin = D2D_POINT_2F { x: rect.left, y: rect.top };

        unsafe {
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &fmt, max_w, max_h) else {
                self.draw_text(text, rect, size_px, 2, false, true, TextAlign::Left, active_col);
                return;
            };
            self.rt.DrawTextLayout(origin, &layout, &base_br, Default::default());

            let ratio = sweep_ratio.clamp(0.0, 1.0);
            if ratio <= 0.005 {
                return;
            }
            if ratio >= 0.995 {
                self.rt.DrawTextLayout(origin, &layout, &act_br, Default::default());
                return;
            }

            let mut actual = 0u32;
            let _ = layout.HitTestTextRange(0, wide.len() as u32, 0.0, 0.0, None, &mut actual);
            if actual == 0 {
                return;
            }
            let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); actual as usize];
            if layout
                .HitTestTextRange(0, wide.len() as u32, 0.0, 0.0, Some(&mut metrics), &mut actual)
                .is_err()
            {
                return;
            }
            metrics.truncate(actual as usize);
            metrics.sort_by(|a, b| a.top.total_cmp(&b.top).then_with(|| a.left.total_cmp(&b.left)));

            // Merge segments that sit on the exact same visual row
            let mut rows: Vec<(f32, f32, f32, f32)> = Vec::new();
            for m in &metrics {
                if m.width <= 0.2 || m.height <= 0.2 {
                    continue;
                }
                if let Some(last) = rows.last_mut() {
                    if (last.1 - m.top).abs() < 3.0 {
                        let r_end = (last.0 + last.2).max(m.left + m.width);
                        last.0 = last.0.min(m.left);
                        last.2 = r_end - last.0;
                        last.3 = last.3.max(m.height);
                        continue;
                    }
                }
                rows.push((m.left, m.top, m.width, m.height));
            }

            let total_w: f32 = rows.iter().map(|r| r.2).sum();
            if total_w <= 0.5 {
                return;
            }
            let mut rem = total_w * ratio;
            for (lx, ly, lw, lh) in rows {
                if rem <= 0.0 {
                    break;
                }
                let clip_w = rem.min(lw + 2.0);
                let clip_rc = D2D_RECT_F {
                    left: origin.x + lx - 1.0,
                    top: origin.y + ly - 1.0,
                    right: origin.x + lx + clip_w,
                    bottom: origin.y + ly + lh + 1.0,
                };
                self.rt.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                self.rt.DrawTextLayout(origin, &layout, &act_br, Default::default());
                self.rt.PopAxisAlignedClip();

                if rem < lw {
                    if let Ok(gbr) = self.brush(accent_col) {
                        let bar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: (origin.x + lx + clip_w - 14.0).max(origin.x + lx),
                                top: origin.y + ly + lh - 2.0,
                                right: origin.x + lx + clip_w,
                                bottom: origin.y + ly + lh,
                            },
                            radiusX: 1.0,
                            radiusY: 1.0,
                        };
                        self.rt.FillRoundedRectangle(&bar, &gbr);
                    }
                }
                rem -= lw;
            }
        }
    }

    pub fn exe_icon_bitmap(&mut self, exe_path: &str) -> Option<ID2D1Bitmap> {
        if exe_path.is_empty() {
            return None;
        }
        let key = exe_path.to_lowercase();
        if let Some(cached) = self.icon_cache.get(&key) {
            return cached.clone();
        }
        let bmp = self.extract_exe_icon_bitmap(exe_path);
        if self.icon_cache.len() > 256 {
            self.icon_cache.clear();
        }
        self.icon_cache.insert(key, bmp.clone());
        bmp
    }

    fn extract_exe_icon_bitmap(&self, exe_path: &str) -> Option<ID2D1Bitmap> {
        let low = exe_path.trim().to_lowercase();
        if low.starts_with("shell:") {
            return self
                .extract_shell_item_image(exe_path, true)
                .or_else(|| self.extract_shell_item_image(exe_path, false));
        }
        if low.contains(r"\windowsapps\") {
            if let Some(bytes) = find_uwp_logo_png(exe_path) {
                if let Some(dec) = self.decode_image_pixels(&bytes) {
                    if let Some(bmp) = self.bitmap_from_bgra(dec.width, dec.height, &dec.bgra) {
                        return Some(bmp);
                    }
                }
            }
            if let Some(bmp) = self
                .extract_shell_item_image(exe_path, true)
                .or_else(|| self.extract_shell_item_image(exe_path, false))
            {
                return Some(bmp);
            }
        }
        if let Some(bmp) = self.extract_shell_item_image(exe_path, true) {
            return Some(bmp);
        }
        self.extract_shgetfileinfo_bitmap(exe_path)
    }

    fn extract_shell_item_image(&self, path: &str, icon_only: bool) -> Option<ID2D1Bitmap> {
        let wide = to_wide(path.trim());
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let flags = if icon_only {
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK
            } else {
                SIIGBF_BIGGERSIZEOK
            };
            let hbmp = factory.GetImage(SIZE { cx: 64, cy: 64 }, flags).ok()?;
            if hbmp.0.is_null() {
                return None;
            }
            let out = self.hbitmap_to_d2d_bitmap(hbmp);
            let _ = DeleteObject(hbmp);
            out
        }
    }

    fn hbitmap_to_d2d_bitmap(&self, hbmp: HBITMAP) -> Option<ID2D1Bitmap> {
        unsafe {
            let mut bm = BITMAP::default();
            if GetObjectW(hbmp, size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
                return None;
            }
            let w = bm.bmWidth.unsigned_abs();
            let h = bm.bmHeight.unsigned_abs();
            if w == 0 || h == 0 || w > 512 || h > 512 {
                return None;
            }
            let hdc = CreateCompatibleDC(HDC::default());
            if hdc.0.is_null() {
                return None;
            }
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let lines = GetDIBits(
                hdc,
                hbmp,
                0,
                h,
                Some(buf.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(hdc);
            if lines == 0 {
                return None;
            }
            let mut any_alpha = false;
            let mut needs_premul = false;
            for px in buf.chunks_exact(4) {
                if px[3] != 0 {
                    any_alpha = true;
                }
                if px[0] > px[3] || px[1] > px[3] || px[2] > px[3] {
                    needs_premul = true;
                }
            }
            if !any_alpha {
                for px in buf.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            } else if needs_premul {
                for px in buf.chunks_exact_mut(4) {
                    let a = px[3] as u16;
                    px[0] = ((px[0] as u16 * a + 127) / 255) as u8;
                    px[1] = ((px[1] as u16 * a + 127) / 255) as u8;
                    px[2] = ((px[2] as u16 * a + 127) / 255) as u8;
                }
            }
            self.bitmap_from_bgra(w, h, &buf)
        }
    }

    fn bitmap_from_bgra(&self, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            self.rt
                .CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
                    Some(bgra.as_ptr() as *const _),
                    w * 4,
                    &props,
                )
                .ok()
        }
    }

    fn extract_shgetfileinfo_bitmap(&self, exe_path: &str) -> Option<ID2D1Bitmap> {
        let wide = to_wide(exe_path);
        let mut sfi = SHFILEINFOW::default();
        unsafe {
            let res = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                Default::default(),
                Some(&mut sfi),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res == 0 || sfi.hIcon.0.is_null() {
                return None;
            }
            let hicon: HICON = sfi.hIcon;
            let out = (|| -> Option<ID2D1Bitmap> {
                let wic_bmp = self.wic.CreateBitmapFromHICON(hicon).ok()?;
                let conv = self.wic.CreateFormatConverter().ok()?;
                conv.Initialize(
                    &wic_bmp,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
                self.wic_to_d2d_bitmap(&conv)
            })();
            let _ = DestroyIcon(hicon);
            out
        }
    }

    fn wic_to_d2d_bitmap(
        &self,
        source: &impl Interface,
    ) -> Option<ID2D1Bitmap> {
        unsafe {
            let src: windows::Win32::Graphics::Imaging::IWICBitmapSource = source.cast().ok()?;
            let mut w = 0u32;
            let mut h = 0u32;
            src.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 || w > 1024 || h > 1024 {
                return None;
            }
            let stride = w * 4;
            let mut buf = vec![0u8; (stride * h) as usize];
            src.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt
                .CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
                    Some(buf.as_ptr() as *const _),
                    stride,
                    &props,
                )
                .ok()
        }
    }

    pub fn draw_bitmap(&self, bmp: &ID2D1Bitmap, rect: D2D_RECT_F) {
        unsafe {
            self.rt.DrawBitmap(
                bmp,
                Some(&rect),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

pub struct LayeredSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    pub width: i32,
    pub height: i32,
}

impl LayeredSurface {
    pub fn new() -> Self {
        let hdc = unsafe { CreateCompatibleDC(HDC::default()) };
        Self {
            hdc,
            hbmp: HBITMAP::default(),
            old_obj: HGDIOBJ::default(),
            width: 0,
            height: 0,
        }
    }

    pub fn ensure_size(&mut self, w: i32, h: i32) {
        let w = w.max(2);
        let h = h.max(2);
        if self.width == w && self.height == h && !self.hbmp.0.is_null() {
            return;
        }
        unsafe {
            if !self.hbmp.0.is_null() {
                SelectObject(self.hdc, self.old_obj);
                let _ = DeleteObject(self.hbmp);
                self.hbmp = HBITMAP::default();
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(self.hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                self.old_obj = SelectObject(self.hdc, bmp);
                self.hbmp = bmp;
                self.width = w;
                self.height = h;
            }
        }
    }

    pub fn present<F>(&mut self, gfx: &mut GfxEngine, hwnd: HWND, x: i32, y: i32, w: i32, h: i32, draw_fn: F)
    where
        F: FnOnce(&mut GfxEngine),
    {
        self.ensure_size(w, h);
        if self.hbmp.0.is_null() {
            return;
        }
        let rc = RECT { left: 0, top: 0, right: self.width, bottom: self.height };
        unsafe {
            if gfx.rt.BindDC(self.hdc, &rc).is_err() {
                return;
            }
            gfx.rt.BeginDraw();
            gfx.rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        draw_fn(gfx);
        unsafe {
            let _ = gfx.rt.EndDraw(None, None);
            let dst = POINT { x, y };
            let sz = SIZE { cx: self.width, cy: self.height };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                HDC::default(),
                Some(&dst),
                Some(&sz),
                self.hdc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.hbmp.0.is_null() {
                SelectObject(self.hdc, self.old_obj);
                let _ = DeleteObject(self.hbmp);
            }
            if !self.hdc.0.is_null() {
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}
