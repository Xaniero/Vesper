use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
};

use crate::config::{Settings, SurfaceStyle, Theme};
use crate::platform::{
    cursor_pos, detect_display_profile, primary_work_area_rect, DisplayProfile, TaskbarEdge,
};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

const WIZ_W: i32 = 560;
const WIZ_H: i32 = 486;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingEvent {
    None,
    Completed { open_widget_gallery: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutPreset {
    Minimal,
    Balanced,
    BuildOwn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeChoice {
    DarkMint,
    DarkCobalt,
    LightFrost,
}

#[derive(Clone, Copy)]
enum WizAction {
    SetReplaceTaskbar(bool),
    SetPreset(LayoutPreset),
    SetTheme(ThemeChoice),
    Finish,
    Skip,
}

struct WizZone {
    rect: D2D_RECT_F,
    action: WizAction,
}

struct WizDrag {
    start_cx: i32,
    start_cy: i32,
    orig_x: i32,
    orig_y: i32,
}

pub struct OnboardingWizard {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub visible: bool,
    x: i32,
    y: i32,
    profile: DisplayProfile,
    replace_taskbar: bool,
    preset: LayoutPreset,
    theme_choice: ThemeChoice,
    zones: Vec<WizZone>,
    hover_idx: Option<usize>,
    drag: Option<WizDrag>,
}

impl OnboardingWizard {
    pub fn new(hwnd: HWND) -> Self {
        let profile = detect_display_profile();
        let work = primary_work_area_rect();
        let x = work.left + ((work.right - work.left) - WIZ_W) / 2;
        let y = work.top + ((work.bottom - work.top) - WIZ_H) / 2;
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible: false,
            x,
            y,
            profile,
            replace_taskbar: false,
            preset: LayoutPreset::Balanced,
            theme_choice: ThemeChoice::DarkMint,
            zones: Vec::new(),
            hover_idx: None,
            drag: None,
        }
    }

    pub fn open(&mut self, settings: &Settings) {
        self.profile = detect_display_profile();
        let work = self.profile.work_rect;
        self.x = work.left + ((work.right - work.left) - WIZ_W) / 2;
        self.y = work.top + ((work.bottom - work.top) - WIZ_H) / 2;
        self.replace_taskbar = settings.dock_replace_win_taskbar
            && !matches!(self.profile.taskbar.edge, TaskbarEdge::Left | TaskbarEdge::Right);
        self.preset = if self.profile.logical_w < 1320 || self.profile.logical_h < 740 {
            LayoutPreset::Minimal
        } else {
            LayoutPreset::Balanced
        };
        self.theme_choice = if settings.dock_bg_color.eq_ignore_ascii_case("#F1F5F9") {
            ThemeChoice::LightFrost
        } else if settings.theme_preset == "cobalt_ice" {
            ThemeChoice::DarkCobalt
        } else {
            ThemeChoice::DarkMint
        };
        self.visible = true;
        self.hover_idx = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, self.x, self.y, 0, 0, SWP_NOSIZE);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.drag = None;
        self.hover_idx = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn apply_cursor(&self) {
        let cid = if self.hover_idx.is_some() { IDC_HAND } else { IDC_ARROW };
        unsafe {
            if let Ok(c) = LoadCursorW(None, cid) {
                SetCursor(c);
            }
        }
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if let Some(d) = &self.drag {
            let cur = cursor_pos();
            let nx = d.orig_x + (cur.x - d.start_cx);
            let ny = d.orig_y + (cur.y - d.start_cy);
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
        let dirty = hit != self.hover_idx;
        self.hover_idx = hit;
        self.apply_cursor();
        dirty
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        if self.hover_idx.is_some() {
            self.hover_idx = None;
            return true;
        }
        false
    }

    pub fn on_left_down(&mut self, x: f32, y: f32, settings: &mut Settings) -> (bool, OnboardingEvent) {
        let act = self
            .zones
            .iter()
            .find(|z| x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom)
            .map(|z| z.action);
        if let Some(action) = act {
            match action {
                WizAction::SetReplaceTaskbar(v) => {
                    self.replace_taskbar = v;
                    return (true, OnboardingEvent::None);
                }
                WizAction::SetPreset(p) => {
                    self.preset = p;
                    return (true, OnboardingEvent::None);
                }
                WizAction::SetTheme(t) => {
                    self.theme_choice = t;
                    return (true, OnboardingEvent::None);
                }
                WizAction::Skip => {
                    settings.onboarding_done = true;
                    settings.save();
                    self.close();
                    return (false, OnboardingEvent::Completed { open_widget_gallery: false });
                }
                WizAction::Finish => {
                    self.apply_to_settings(settings);
                    self.close();
                    let open_gallery = self.preset == LayoutPreset::BuildOwn;
                    return (false, OnboardingEvent::Completed { open_widget_gallery: open_gallery });
                }
            }
        }
        if y <= 58.0 {
            let cur = cursor_pos();
            self.drag = Some(WizDrag {
                start_cx: cur.x,
                start_cy: cur.y,
                orig_x: self.x,
                orig_y: self.y,
            });
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
        (false, OnboardingEvent::None)
    }

    pub fn on_left_up(&mut self) {
        if self.drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    fn apply_to_settings(&self, s: &mut Settings) {
        s.dock_replace_win_taskbar = self.replace_taskbar;
        s.dock_auto_hide_win_taskbar = self.replace_taskbar;
        s.show_dock = true;
        s.show_island = true;
        s.show_menubar = true;
        s.dock_follow_cursor = true;

        match self.preset {
            LayoutPreset::Minimal => {
                s.show_widgets = false;
            }
            LayoutPreset::Balanced => {
                s.show_widgets = true;
                s.widget_clock = true;
                s.widget_weather = true;
                s.widget_system = true;
                s.widget_media = true;
                s.widget_battery = self.profile.is_laptop;
                s.widget_battery_hub = true;
                // Keep left desktop column clean for user's desktop icons
                s.widget_calendar = false;
                s.widget_todo = false;
                s.widget_favorites = false;
                s.widget_search_bar = false;
            }
            LayoutPreset::BuildOwn => {
                s.show_widgets = true;
                s.widget_clock = false;
                s.widget_weather = false;
                s.widget_system = false;
                s.widget_media = false;
                s.widget_battery = false;
                s.widget_battery_hub = false;
                s.widget_calendar = false;
                s.widget_todo = false;
                s.widget_favorites = false;
                s.widget_search_bar = false;
            }
        }

        match self.theme_choice {
            ThemeChoice::DarkMint => {
                s.theme_preset = "acid_mint".into();
                s.custom_accent.clear();
                s.dock_bg_color.clear();
                s.widget_bg_color.clear();
                s.island_bg_color.clear();
            }
            ThemeChoice::DarkCobalt => {
                s.theme_preset = "cobalt_ice".into();
                s.custom_accent.clear();
                s.dock_bg_color.clear();
                s.widget_bg_color.clear();
                s.island_bg_color.clear();
            }
            ThemeChoice::LightFrost => {
                s.theme_preset = "cobalt_ice".into();
                s.custom_accent.clear();
                s.dock_bg_color = "#F1F5F9".into();
                s.widget_bg_color = "#F1F5F9".into();
                s.island_bg_color = "#F1F5F9".into();
            }
        }

        s.widget_layouts.clear();
        s.onboarding_done = true;
        s.save();
    }

    pub fn render(&mut self, gfx: &mut GfxEngine, theme: &Theme) {
        if !self.visible {
            return;
        }
        let wf = WIZ_W as f32;
        let hf = WIZ_H as f32;
        let prof = self.profile;
        let replace_tb = self.replace_taskbar;
        let preset = self.preset;
        let tchoice = self.theme_choice;
        let hover_idx = self.hover_idx;
        let mut zones = Vec::new();

        let mut surf = theme.dock;
        surf.alpha = surf.alpha.max(238);

        self.surface.present(gfx, self.hwnd, self.x, self.y, WIZ_W, WIZ_H, |g| {
            let win_rc = D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 };
            g.draw_liquid_glass_panel(win_rc, 20.0, surf, theme.accent, theme.glass_sheen, 18, false);

            let pad = 24.0f32;
            let cw = wf - pad * 2.0;

            g.draw_glyph("vesper", pad + 14.0, 32.0, 22.0, color_f(surf.accent_text, 0.98));
            g.draw_text(
                "Setup Awal Vesper-RS",
                D2D_RECT_F { left: pad + 36.0, top: 14.0, right: wf - pad, bottom: 36.0 },
                16.5,
                2,
                false,
                false,
                TextAlign::Left,
                color_f(surf.text_primary, 0.98),
            );
            g.draw_text(
                "Tata letak dan margin disesuaikan otomatis dengan perangkat Anda",
                D2D_RECT_F { left: pad + 36.0, top: 35.0, right: wf - pad, bottom: 52.0 },
                10.6,
                0,
                false,
                false,
                TextAlign::Left,
                color_f(surf.text_secondary, 0.90),
            );

            // Hardware / Display profile card
            let card_rc = D2D_RECT_F { left: pad, top: 64.0, right: wf - pad, bottom: 132.0 };
            let card_bg = if surf.is_light { rgba_u8(15, 23, 42, 12) } else { rgba_u8(255, 255, 255, 11) };
            if let Ok(br) = g.brush(card_bg) {
                let rr = D2D1_ROUNDED_RECT { rect: card_rc, radiusX: 12.0, radiusY: 12.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            if let Ok(bd) = g.brush(color_f(theme.accent, 0.35)) {
                let rr = D2D1_ROUNDED_RECT { rect: card_rc, radiusX: 12.0, radiusY: 12.0 };
                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
            }

            let dev_type = if prof.is_laptop { "Laptop (Baterai)" } else { "Desktop PC" };
            let dpi_pct = (prof.dpi_scale * 100.0).round() as i32;
            let disp_str = format!("{}x{} ({}%)", prof.physical_w, prof.physical_h, dpi_pct);
            let tb_px = match prof.taskbar.edge {
                TaskbarEdge::Left | TaskbarEdge::Right => (prof.taskbar.rect.right - prof.taskbar.rect.left).abs(),
                TaskbarEdge::Top | TaskbarEdge::Bottom => (prof.taskbar.rect.bottom - prof.taskbar.rect.top).abs(),
                TaskbarEdge::None => 0,
            };
            let tb_str = if tb_px > 0 {
                format!("{} ({}px)", prof.taskbar.edge.label_id(), tb_px)
            } else {
                prof.taskbar.edge.label_id().to_string()
            };

            let col3 = (cw - 24.0) / 3.0;
            for (ci, (lbl, val)) in [
                ("TIPE PERANGKAT", dev_type),
                ("LAYAR & SKALA", disp_str.as_str()),
                ("TASKBAR ASLI", tb_str.as_str()),
            ]
            .iter()
            .enumerate()
            {
                let x0 = pad + 12.0 + (ci as f32) * col3;
                g.draw_text(
                    lbl,
                    D2D_RECT_F { left: x0, top: card_rc.top + 11.0, right: x0 + col3 - 6.0, bottom: card_rc.top + 26.0 },
                    9.2,
                    2,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(surf.accent_text, 0.92),
                );
                g.draw_text(
                    val,
                    D2D_RECT_F { left: x0, top: card_rc.top + 28.0, right: x0 + col3 - 6.0, bottom: card_rc.bottom - 10.0 },
                    12.2,
                    2,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(surf.text_primary, 0.98),
                );
            }

            let mut y = 148.0f32;

            // Section 1: Taskbar behavior
            g.draw_text("1. PERILAKU TASKBAR WINDOWS", D2D_RECT_F { left: pad, top: y, right: wf - pad, bottom: y + 16.0 }, 10.2, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));
            y += 20.0;
            let half = (cw - 10.0) * 0.5;
            let tb_opts = [
                (false, "Biarkan Taskbar Asli", "Aman untuk taskbar kiri/bawah", !replace_tb),
                (true, "Timpa dengan Vesper Dock", "Sembunyikan taskbar bawaan", replace_tb),
            ];
            for (i, (val, title, sub, active)) in tb_opts.iter().enumerate() {
                let rc = D2D_RECT_F { left: pad + (i as f32) * (half + 10.0), top: y, right: pad + (i as f32) * (half + 10.0) + half, bottom: y + 54.0 };
                let zi = zones.len();
                zones.push(WizZone { rect: rc, action: WizAction::SetReplaceTaskbar(*val) });
                draw_choice_card(g, rc, title, sub, hover_idx == Some(zi), *active, surf, theme);
            }
            y += 68.0;

            // Section 2: Initial layout preset
            g.draw_text("2. PRESET TATA LETAK AWAL (AUTO-MARGIN)", D2D_RECT_F { left: pad, top: y, right: wf - pad, bottom: y + 16.0 }, 10.2, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));
            y += 20.0;
            let third = (cw - 16.0) / 3.0;
            let presets = [
                (LayoutPreset::Minimal, "Minimalis", "Dock + Island saja"),
                (LayoutPreset::Balanced, "Seimbang", "Widget rapi di kanan"),
                (LayoutPreset::BuildOwn, "Bangun Sendiri", "Seret widget sendiri"),
            ];
            for (i, (p, title, sub)) in presets.iter().enumerate() {
                let rc = D2D_RECT_F { left: pad + (i as f32) * (third + 8.0), top: y, right: pad + (i as f32) * (third + 8.0) + third, bottom: y + 58.0 };
                let zi = zones.len();
                zones.push(WizZone { rect: rc, action: WizAction::SetPreset(*p) });
                draw_choice_card(g, rc, title, sub, hover_idx == Some(zi), preset == *p, surf, theme);
            }
            y += 72.0;

            // Section 3: Initial theme
            g.draw_text("3. TEMA WARNA AWAL", D2D_RECT_F { left: pad, top: y, right: wf - pad, bottom: y + 16.0 }, 10.2, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));
            y += 20.0;
            let themes = [
                (ThemeChoice::DarkMint, "Gelap - Acid Mint"),
                (ThemeChoice::DarkCobalt, "Gelap - Cobalt Ice"),
                (ThemeChoice::LightFrost, "Terang - Frost Glass"),
            ];
            for (i, (tc, title)) in themes.iter().enumerate() {
                let rc = D2D_RECT_F { left: pad + (i as f32) * (third + 8.0), top: y, right: pad + (i as f32) * (third + 8.0) + third, bottom: y + 36.0 };
                let zi = zones.len();
                zones.push(WizZone { rect: rc, action: WizAction::SetTheme(*tc) });
                draw_choice_pill(g, rc, title, hover_idx == Some(zi), tchoice == *tc, surf, theme);
            }

            // Footer divider + buttons
            let div_y = hf - 64.0;
            if let Ok(dbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 24) } else { rgba_u8(255, 255, 255, 24) }) {
                unsafe {
                    g.rt.DrawLine(D2D_POINT_2F { x: pad, y: div_y }, D2D_POINT_2F { x: wf - pad, y: div_y }, &dbr, 1.0, None);
                }
            }

            let skip_rc = D2D_RECT_F { left: pad, top: div_y + 14.0, right: pad + 116.0, bottom: hf - 16.0 };
            let zsk = zones.len();
            zones.push(WizZone { rect: skip_rc, action: WizAction::Skip });
            draw_choice_pill(g, skip_rc, "Lewati", hover_idx == Some(zsk), false, surf, theme);

            let go_rc = D2D_RECT_F { left: wf - pad - 168.0, top: div_y + 14.0, right: wf - pad, bottom: hf - 16.0 };
            let zgo = zones.len();
            zones.push(WizZone { rect: go_rc, action: WizAction::Finish });
            draw_choice_pill(g, go_rc, "Mulai Vesper", hover_idx == Some(zgo), true, surf, theme);
        });

        self.zones = zones;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_choice_card(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    title: &str,
    sub: &str,
    hovered: bool,
    active: bool,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    let bg = if active {
        color_f(theme.accent, if hovered { 0.28 } else { 0.20 })
    } else if hovered {
        if surf.is_light { rgba_u8(15, 23, 42, 20) } else { rgba_u8(255, 255, 255, 20) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 10)
    } else {
        rgba_u8(255, 255, 255, 10)
    };
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 11.0, radiusY: 11.0 };
    if let Ok(br) = g.brush(bg) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if active || hovered {
        let rim = if active { color_f(theme.accent, 0.92) } else { color_f(surf.text_muted, 0.55) };
        if let Ok(bd) = g.brush(rim) {
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, if active { 1.5 } else { 1.0 }, None) };
        }
    }
    g.draw_text(
        title,
        D2D_RECT_F { left: rc.left + 12.0, top: rc.top + 8.0, right: rc.right - 10.0, bottom: rc.top + 28.0 },
        11.8,
        2,
        false,
        false,
        TextAlign::Left,
        color_f(if active { surf.accent_text } else { surf.text_primary }, 0.98),
    );
    g.draw_text(
        sub,
        D2D_RECT_F { left: rc.left + 12.0, top: rc.top + 29.0, right: rc.right - 10.0, bottom: rc.bottom - 8.0 },
        9.8,
        0,
        false,
        false,
        TextAlign::Left,
        color_f(surf.text_secondary, 0.90),
    );
}

fn draw_choice_pill(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    label: &str,
    hovered: bool,
    active: bool,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    let bg = if active {
        color_f(theme.accent, if hovered { 0.98 } else { 0.88 })
    } else if hovered {
        if surf.is_light { rgba_u8(15, 23, 42, 24) } else { rgba_u8(255, 255, 255, 24) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 12)
    } else {
        rgba_u8(255, 255, 255, 12)
    };
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
    if let Ok(br) = g.brush(bg) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let fg = if active { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_primary, 0.96) };
    g.draw_text(label, rc, 11.4, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
}
