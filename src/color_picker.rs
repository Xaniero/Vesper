use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST, IDC_ARROW,
    IDC_CROSS, IDC_HAND, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
};

use crate::config::{Rgb, Settings, Theme};
use crate::platform::{cursor_pos, primary_monitor_rect, sample_screen_pixel, set_clipboard_text};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

const WIN_W: i32 = 316;
const WIN_H: i32 = 318;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPickerEvent {
    None,
    ApplyAccent(Rgb),
}

#[derive(Clone)]
enum CpAction {
    Close,
    StartPick,
    SelectColor(Rgb),
    CopyText(String, &'static str),
    ApplyAccent(Rgb),
}

#[derive(Clone)]
struct CpZone {
    rect: D2D_RECT_F,
    action: CpAction,
}

struct CpDrag {
    start_cx: i32,
    start_cy: i32,
    orig_x: i32,
    orig_y: i32,
}

pub struct ColorPickerOverlay {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub visible: bool,
    pub picking: bool,
    pick_armed_at: Instant,
    x: i32,
    y: i32,
    color: Rgb,
    recent: Vec<Rgb>,
    toast: String,
    toast_until: Option<Instant>,
    zones: Vec<CpZone>,
    hover_idx: Option<usize>,
    drag: Option<CpDrag>,
}

impl ColorPickerOverlay {
    pub fn new(hwnd: HWND) -> Self {
        let mon = primary_monitor_rect();
        let x = mon.left + ((mon.right - mon.left) - WIN_W) / 2;
        let y = mon.top + ((mon.bottom - mon.top) - WIN_H) / 2;
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible: false,
            picking: false,
            pick_armed_at: Instant::now(),
            x,
            y,
            color: Rgb::new(16, 242, 160),
            recent: vec![
                Rgb::new(16, 242, 160),
                Rgb::new(56, 189, 248),
                Rgb::new(251, 113, 133),
                Rgb::new(245, 158, 11),
                Rgb::new(167, 139, 250),
                Rgb::new(15, 23, 42),
            ],
            toast: String::new(),
            toast_until: None,
            zones: Vec::new(),
            hover_idx: None,
            drag: None,
        }
    }

    pub fn open(&mut self, start_picking: bool) {
        let mon = primary_monitor_rect();
        self.x = self.x.clamp(mon.left + 12, (mon.right - WIN_W - 12).max(mon.left + 12));
        self.y = self.y.clamp(mon.top + 36, (mon.bottom - WIN_H - 64).max(mon.top + 36));
        self.visible = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, self.x, self.y, 0, 0, SWP_NOSIZE);
        }
        self.set_picking(start_picking);
    }

    pub fn toggle(&mut self) {
        if self.visible {
            self.close();
        } else {
            self.open(false);
        }
    }

    pub fn close(&mut self) {
        if self.picking || self.drag.is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.visible = false;
        self.picking = false;
        self.drag = None;
        self.hover_idx = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn set_picking(&mut self, on: bool) {
        self.picking = on;
        self.pick_armed_at = Instant::now();
        unsafe {
            if on {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetCapture(self.hwnd);
            } else if self.drag.is_none() {
                let _ = ReleaseCapture();
            }
        }
        self.apply_cursor();
    }

    pub fn on_escape(&mut self) -> bool {
        if self.picking {
            self.set_picking(false);
            self.show_toast("Eyedropper dibatalkan");
            return true;
        }
        self.close();
        false
    }

    pub fn on_capture_lost(&mut self) -> bool {
        self.drag = None;
        if self.picking {
            self.picking = false;
            return true;
        }
        false
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some() || self.picking
    }

    pub fn apply_cursor(&self) {
        let cid = if self.picking {
            IDC_CROSS
        } else if self.hover_idx.is_some() {
            IDC_HAND
        } else {
            IDC_ARROW
        };
        unsafe {
            if let Ok(c) = LoadCursorW(None, cid) {
                SetCursor(c);
            }
        }
    }

    fn push_recent(&mut self, col: Rgb) {
        self.recent.retain(|c| c.r != col.r || c.g != col.g || c.b != col.b);
        self.recent.insert(0, col);
        if self.recent.len() > 8 {
            self.recent.truncate(8);
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast = msg.to_string();
        self.toast_until = Some(Instant::now() + Duration::from_millis(1500));
    }

    pub fn tick(&mut self) -> bool {
        let mut dirty = false;
        if let Some(until) = self.toast_until {
            if Instant::now() >= until {
                self.toast_until = None;
                self.toast.clear();
                dirty = true;
            }
        }
        if !self.visible || !self.picking {
            return dirty;
        }
        let pt = cursor_pos();
        let (r, g, b) = sample_screen_pixel(pt.x, pt.y);
        let sampled = Rgb::new(r, g, b);
        if sampled.r != self.color.r || sampled.g != self.color.g || sampled.b != self.color.b {
            self.color = sampled;
            dirty = true;
        }
        dirty
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if let Some(d) = &self.drag {
            let cur = cursor_pos();
            let mon = primary_monitor_rect();
            let nx = (d.orig_x + (cur.x - d.start_cx)).clamp(mon.left + 8, mon.right - WIN_W - 8);
            let ny = (d.orig_y + (cur.y - d.start_cy)).clamp(mon.top + 32, mon.bottom - 80);
            if nx != self.x || ny != self.y {
                self.x = nx;
                self.y = ny;
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            return false;
        }
        let mut hit = None;
        for (i, z) in self.zones.iter().enumerate() {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                hit = Some(i);
                break;
            }
        }
        if hit != self.hover_idx {
            self.hover_idx = hit;
            self.apply_cursor();
            return true;
        }
        false
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        if self.hover_idx.is_some() {
            self.hover_idx = None;
            return true;
        }
        false
    }

    pub fn on_left_down(&mut self, x: f32, y: f32) -> (bool, ColorPickerEvent) {
        if self.picking && self.pick_armed_at.elapsed() >= Duration::from_millis(120) {
            let pt = cursor_pos();
            let (r, g, b) = sample_screen_pixel(pt.x, pt.y);
            let sampled = Rgb::new(r, g, b);
            self.color = sampled;
            self.set_picking(false);
            self.push_recent(sampled);
            let hex = format_hex(sampled);
            let _ = set_clipboard_text(&hex);
            self.show_toast(&format!("{hex} disalin"));
            return (true, ColorPickerEvent::None);
        }
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    CpAction::Close => {
                        self.close();
                        return (false, ColorPickerEvent::None);
                    }
                    CpAction::StartPick => {
                        let next = !self.picking;
                        self.set_picking(next);
                        return (true, ColorPickerEvent::None);
                    }
                    CpAction::SelectColor(c) => {
                        self.color = c;
                        self.set_picking(false);
                        let hex = format_hex(c);
                        let _ = set_clipboard_text(&hex);
                        self.show_toast(&format!("{hex} disalin"));
                        return (true, ColorPickerEvent::None);
                    }
                    CpAction::CopyText(txt, tag) => {
                        let _ = set_clipboard_text(&txt);
                        self.show_toast(&format!("{tag} disalin"));
                        return (true, ColorPickerEvent::None);
                    }
                    CpAction::ApplyAccent(c) => {
                        self.push_recent(c);
                        self.show_toast("Aksen Vesper diperbarui");
                        return (true, ColorPickerEvent::ApplyAccent(c));
                    }
                }
            }
        }
        if y <= 42.0 {
            let cur = cursor_pos();
            self.drag = Some(CpDrag {
                start_cx: cur.x,
                start_cy: cur.y,
                orig_x: self.x,
                orig_y: self.y,
            });
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
        (false, ColorPickerEvent::None)
    }

    pub fn on_left_up(&mut self) {
        if self.drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn render(&mut self, gfx: &mut GfxEngine, _settings: &Settings, theme: &Theme) {
        if !self.visible {
            return;
        }
        let wf = WIN_W as f32;
        let hf = WIN_H as f32;
        let col = self.color;
        let picking = self.picking;
        let recent = self.recent.clone();
        let hover_idx = self.hover_idx;
        let toast = if self.toast_until.is_some() { self.toast.clone() } else { String::new() };
        let mut zones: Vec<CpZone> = Vec::new();

        self.surface.present(gfx, self.hwnd, self.x, self.y, WIN_W, WIN_H, |g| {
            let surf = theme.dock;
            g.draw_liquid_glass_panel(
                D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 },
                18.0,
                surf,
                theme.accent,
                theme.glass_sheen,
                28,
                picking,
            );

            // Header
            g.draw_text(
                "Color Picker",
                D2D_RECT_F { left: 16.0, top: 10.0, right: 146.0, bottom: 36.0 },
                13.5,
                2,
                false,
                false,
                TextAlign::Left,
                color_f(surf.text_primary, 0.98),
            );

            let pick_rc = D2D_RECT_F { left: wf - 134.0, top: 11.0, right: wf - 44.0, bottom: 35.0 };
            let zp = zones.len();
            zones.push(CpZone { rect: pick_rc, action: CpAction::StartPick });
            let p_bg = if picking {
                color_f(theme.accent, 0.94)
            } else if hover_idx == Some(zp) {
                color_f(theme.accent, 0.24)
            } else if surf.is_light {
                rgba_u8(15, 23, 42, 16)
            } else {
                rgba_u8(255, 255, 255, 16)
            };
            if let Ok(br) = g.brush(p_bg) {
                let rr = D2D1_ROUNDED_RECT { rect: pick_rc, radiusX: 10.0, radiusY: 10.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            g.draw_text(
                if picking { "Klik Layar..." } else { "Ambil Layar" },
                pick_rc,
                10.5,
                2,
                false,
                false,
                TextAlign::Center,
                color_f(if picking { theme.accent_on } else { surf.text_primary }, 0.96),
            );

            let cls_rc = D2D_RECT_F { left: wf - 36.0, top: 11.0, right: wf - 12.0, bottom: 35.0 };
            let zc = zones.len();
            zones.push(CpZone { rect: cls_rc, action: CpAction::Close });
            if hover_idx == Some(zc) {
                if let Ok(br) = g.brush(color_f(theme.danger, 0.85)) {
                    let rr = D2D1_ROUNDED_RECT { rect: cls_rc, radiusX: 12.0, radiusY: 12.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
            }
            g.draw_glyph("close", (cls_rc.left + cls_rc.right) * 0.5, (cls_rc.top + cls_rc.bottom) * 0.5, 9.5, color_f(surf.text_primary, 0.94));

            // Large live color swatch
            let sw_rc = D2D_RECT_F { left: 16.0, top: 44.0, right: wf - 16.0, bottom: 102.0 };
            let sw_rr = D2D1_ROUNDED_RECT { rect: sw_rc, radiusX: 12.0, radiusY: 12.0 };
            if let Ok(br) = g.brush(color_f(col, 1.0)) {
                unsafe { g.rt.FillRoundedRectangle(&sw_rr, &br) };
            }
            let lum = 0.2126 * (col.r as f32) + 0.7152 * (col.g as f32) + 0.0722 * (col.b as f32);
            let on_col = if lum > 145.0 { Rgb::new(15, 23, 42) } else { Rgb::new(248, 250, 252) };
            let hex_s = format_hex(col);
            g.draw_text(&hex_s, sw_rc, 20.0, 2, true, false, TextAlign::Center, color_f(on_col, 0.98));

            // 5-step tint/shade strip
            let shades = [col.lighten(-46), col.lighten(-22), col, col.lighten(22), col.lighten(46)];
            let sh_w = (wf - 32.0 - 20.0) / 5.0;
            for (i, sc) in shades.iter().enumerate() {
                let l = 16.0 + (i as f32) * (sh_w + 5.0);
                let rc = D2D_RECT_F { left: l, top: 110.0, right: l + sh_w, bottom: 132.0 };
                let zi = zones.len();
                zones.push(CpZone { rect: rc, action: CpAction::SelectColor(*sc) });
                if let Ok(br) = g.brush(color_f(*sc, 1.0)) {
                    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                if i == 2 || hover_idx == Some(zi) {
                    if let Ok(bd) = g.brush(color_f(surf.text_primary, 0.85)) {
                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                        unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.4, None) };
                    }
                }
            }

            // Copyable HEX / RGB / HSL rows
            let rgb_s = format!("rgb({}, {}, {})", col.r, col.g, col.b);
            let (h_deg, s_pct, l_pct) = rgb_to_hsl(col);
            let hsl_s = format!("hsl({h_deg}, {s_pct}%, {l_pct}%)");
            let rows = [
                ("HEX", hex_s.clone()),
                ("RGB", rgb_s),
                ("HSL", hsl_s),
            ];
            let mut ry = 142.0f32;
            for (tag, val) in rows {
                let rc = D2D_RECT_F { left: 16.0, top: ry, right: wf - 16.0, bottom: ry + 26.0 };
                let zi = zones.len();
                zones.push(CpZone { rect: rc, action: CpAction::CopyText(val.clone(), tag) });
                let bg = if hover_idx == Some(zi) {
                    color_f(theme.accent, 0.22)
                } else if surf.is_light {
                    rgba_u8(15, 23, 42, 12)
                } else {
                    rgba_u8(255, 255, 255, 12)
                };
                if let Ok(br) = g.brush(bg) {
                    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                g.draw_text(tag, D2D_RECT_F { left: 24.0, top: ry, right: 64.0, bottom: ry + 26.0 }, 10.5, 2, true, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
                g.draw_text(&val, D2D_RECT_F { left: 66.0, top: ry, right: wf - 62.0, bottom: ry + 26.0 }, 11.2, 1, true, false, TextAlign::Left, color_f(surf.text_primary, 0.96));
                g.draw_text("Salin", D2D_RECT_F { left: wf - 60.0, top: ry, right: wf - 24.0, bottom: ry + 26.0 }, 10.0, 2, false, false, TextAlign::Right, color_f(surf.accent_text, 0.94));
                ry += 30.0;
            }

            // Apply as Vesper Accent button
            let app_rc = D2D_RECT_F { left: 16.0, top: 234.0, right: wf - 16.0, bottom: 262.0 };
            let za = zones.len();
            zones.push(CpZone { rect: app_rc, action: CpAction::ApplyAccent(col) });
            if let Ok(br) = g.brush(color_f(theme.accent, if hover_idx == Some(za) { 0.98 } else { 0.86 })) {
                let rr = D2D1_ROUNDED_RECT { rect: app_rc, radiusX: 9.0, radiusY: 9.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            g.draw_text(
                "Pakai sebagai Warna Aksen Vesper",
                app_rc,
                11.2,
                2,
                false,
                false,
                TextAlign::Center,
                color_f(theme.accent_on, 0.98),
            );

            // Recent picked colors
            let mut rx = 26.0f32;
            let rcy = 286.0f32;
            for c in recent.iter().take(8) {
                let rc = D2D_RECT_F { left: rx - 10.0, top: rcy - 10.0, right: rx + 10.0, bottom: rcy + 10.0 };
                let zi = zones.len();
                zones.push(CpZone { rect: rc, action: CpAction::SelectColor(*c) });
                if let Ok(br) = g.brush(color_f(*c, 1.0)) {
                    unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: rx, y: rcy }, radiusX: 9.0, radiusY: 9.0 }, &br) };
                }
                if hover_idx == Some(zi) {
                    if let Ok(bd) = g.brush(color_f(surf.text_primary, 0.90)) {
                        unsafe { g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: rx, y: rcy }, radiusX: 10.2, radiusY: 10.2 }, &bd, 1.2, None) };
                    }
                }
                rx += 26.0;
            }

            if !toast.is_empty() {
                let trc = D2D_RECT_F { left: wf - 138.0, top: 274.0, right: wf - 16.0, bottom: 298.0 };
                if let Ok(br) = g.brush(color_f(theme.ok, 0.24)) {
                    let rr = D2D1_ROUNDED_RECT { rect: trc, radiusX: 8.0, radiusY: 8.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                g.draw_text(&toast, trc, 10.0, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.96));
            }
        });

        self.zones = zones;
    }
}

pub fn format_hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub fn rgb_to_hsl(c: Rgb) -> (u16, u8, u8) {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (0, 0, (l * 100.0).round() as u8);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - r).abs() < 1e-5 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-5 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    ((h.round() as i32).rem_euclid(360) as u16, (s * 100.0).round() as u8, (l * 100.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rgb_to_hex_and_hsl_accurately() {
        assert_eq!(format_hex(Rgb::new(16, 242, 160)), "#10F2A0");
        assert_eq!(rgb_to_hsl(Rgb::new(255, 0, 0)), (0, 100, 50));
        assert_eq!(rgb_to_hsl(Rgb::new(0, 255, 0)), (120, 100, 50));
        assert_eq!(rgb_to_hsl(Rgb::new(128, 128, 128)), (0, 0, 50));
    }
}
