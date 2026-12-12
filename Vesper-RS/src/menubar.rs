use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, ShowWindow, IDC_ARROW, IDC_HAND, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::config::{Settings, Theme};
use crate::dock::local_hhmm;
use crate::platform::{
    indonesian_day_name, indonesian_month_short, local_datetime, primary_monitor_rect,
    raise_topmost, SystemSnapshot,
};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

pub const MENUBAR_H: i32 = 28;
const DROPDOWN_MAX_H: i32 = 236;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBarEvent {
    None,
    OpenControlCenter,
    OpenColorPicker,
    OpenSpotlightSearch,
    OpenSpotlightApps,
    ToggleIsland,
    ToggleDock,
    ToggleWidgets,
    ToggleWidgetLock,
    WindowMinimize(isize),
    WindowMaximize(isize),
    WindowClose(isize),
    ReloadSettings,
    QuitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenMenu {
    None,
    Vesper,
    Window,
    View,
}

#[derive(Clone)]
enum BarAction {
    ToggleMenu(OpenMenu),
    Emit(MenuBarEvent),
    CloseMenu,
}

#[derive(Clone)]
struct BarZone {
    rect: D2D_RECT_F,
    action: BarAction,
}

pub struct TopMenuBar {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub visible: bool,
    appbar_registered: bool,
    open_menu: OpenMenu,
    active_app: String,
    active_hwnd: isize,
    zones: Vec<BarZone>,
    hover_idx: Option<usize>,
}

impl TopMenuBar {
    pub fn new(hwnd: HWND, visible: bool) -> Self {
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible,
            appbar_registered: false,
            open_menu: OpenMenu::None,
            active_app: "Vesper".to_string(),
            active_hwnd: 0,
            zones: Vec::new(),
            hover_idx: None,
        }
    }

    fn sync_appbar(&mut self, enable: bool) {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uEdge: ABE_TOP,
            ..Default::default()
        };
        if enable {
            let mon = primary_monitor_rect();
            abd.rc = RECT {
                left: mon.left,
                top: mon.top,
                right: mon.right,
                bottom: mon.top + MENUBAR_H,
            };
            unsafe {
                if !self.appbar_registered {
                    SHAppBarMessage(ABM_NEW, &mut abd);
                    self.appbar_registered = true;
                }
                SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                abd.rc.bottom = abd.rc.top + MENUBAR_H;
                SHAppBarMessage(ABM_SETPOS, &mut abd);
            }
        } else if self.appbar_registered {
            unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut abd);
            }
            self.appbar_registered = false;
        }
    }

    pub fn set_visible(&mut self, vis: bool) {
        self.visible = vis;
        if !vis {
            self.open_menu = OpenMenu::None;
        }
        self.sync_appbar(vis);
        unsafe {
            let _ = ShowWindow(self.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if vis {
            raise_topmost(self.hwnd);
        }
    }

    pub fn set_active_app(&mut self, name: String, hwnd: isize) -> bool {
        if self.active_app != name || self.active_hwnd != hwnd {
            self.active_app = name;
            self.active_hwnd = hwnd;
            return true;
        }
        false
    }

    #[allow(dead_code)]
    pub fn is_menu_open(&self) -> bool {
        self.open_menu != OpenMenu::None
    }

    #[allow(dead_code)]
    pub fn close_menu(&mut self) -> bool {
        if self.open_menu != OpenMenu::None {
            self.open_menu = OpenMenu::None;
            self.hover_idx = None;
            return true;
        }
        false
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

    pub fn on_left_click(&mut self, x: f32, y: f32) -> (bool, MenuBarEvent) {
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    BarAction::ToggleMenu(m) => {
                        self.open_menu = if self.open_menu == m { OpenMenu::None } else { m };
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::Emit(ev) => {
                        self.open_menu = OpenMenu::None;
                        self.hover_idx = None;
                        return (true, ev);
                    }
                    BarAction::CloseMenu => {
                        self.open_menu = OpenMenu::None;
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                }
            }
        }
        if self.open_menu != OpenMenu::None {
            self.open_menu = OpenMenu::None;
            return (true, MenuBarEvent::None);
        }
        (false, MenuBarEvent::None)
    }

    pub fn render(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
    ) {
        if !self.visible {
            return;
        }
        let mon = primary_monitor_rect();
        let mon_w = (mon.right - mon.left).max(640);
        let bar_h = MENUBAR_H;
        let win_h = if self.open_menu != OpenMenu::None {
            bar_h + DROPDOWN_MAX_H
        } else {
            bar_h
        };
        let wf = mon_w as f32;
        let bh = bar_h as f32;

        let open_menu = self.open_menu;
        let hover_idx = self.hover_idx;
        let active_app = self.active_app.clone();
        let active_hwnd = self.active_hwnd;
        let mut zones: Vec<BarZone> = Vec::new();

        self.surface.present(gfx, self.hwnd, mon.left, mon.top, mon_w, win_h, |g| {
            let surf = theme.dock;
            let bar_bg = if surf.solid {
                color_f(surf.rgb, 0.96)
            } else {
                let a = ((surf.alpha as f32) * 0.78).clamp(48.0, 218.0) / 255.0;
                color_f(surf.rgb, a)
            };
            if let Ok(br) = g.brush(bar_bg) {
                let rc = D2D_RECT_F { left: 0.0, top: 0.0, right: wf, bottom: bh };
                unsafe { g.rt.FillRectangle(&rc, &br) };
            }
            let rim_col = if surf.is_light {
                rgba_u8(15, 23, 42, 26)
            } else {
                rgba_u8(255, 255, 255, 26)
            };
            if let Ok(rbr) = g.brush(rim_col) {
                unsafe {
                    g.rt.DrawLine(
                        D2D_POINT_2F { x: 0.0, y: bh - 0.5 },
                        D2D_POINT_2F { x: wf, y: bh - 0.5 },
                        &rbr,
                        1.0,
                        None,
                    );
                }
            }

            // === LEFT CLUSTER ===
            let mut lx = 10.0f32;
            let v_rc = D2D_RECT_F { left: lx, top: 3.0, right: lx + 28.0, bottom: bh - 3.0 };
            let zv = zones.len();
            zones.push(BarZone { rect: v_rc, action: BarAction::ToggleMenu(OpenMenu::Vesper) });
            draw_bar_chip(g, v_rc, hover_idx == Some(zv) || open_menu == OpenMenu::Vesper, surf.is_light, theme.accent);
            g.draw_glyph("vesper", (v_rc.left + v_rc.right) * 0.5, bh * 0.5, 13.0, color_f(surf.accent_text, 0.98));
            lx = v_rc.right + 6.0;

            let app_w = ((active_app.chars().count() as f32) * 7.2 + 16.0).clamp(58.0, 150.0);
            let app_rc = D2D_RECT_F { left: lx, top: 3.0, right: lx + app_w, bottom: bh - 3.0 };
            let za = zones.len();
            zones.push(BarZone { rect: app_rc, action: BarAction::ToggleMenu(OpenMenu::Window) });
            draw_bar_chip(g, app_rc, hover_idx == Some(za), surf.is_light, theme.accent);
            g.draw_text(&active_app, app_rc, 12.0, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.98));
            lx = app_rc.right + 4.0;

            let mut menu_x_map = [(OpenMenu::Vesper, v_rc.left), (OpenMenu::Window, lx), (OpenMenu::View, lx)];
            for (idx, (lbl, mkind)) in [("Window", OpenMenu::Window), ("View", OpenMenu::View)].iter().enumerate() {
                let mw = ((lbl.len() as f32) * 7.0 + 16.0).max(52.0);
                let rc = D2D_RECT_F { left: lx, top: 3.0, right: lx + mw, bottom: bh - 3.0 };
                menu_x_map[idx + 1] = (*mkind, rc.left);
                let zi = zones.len();
                zones.push(BarZone { rect: rc, action: BarAction::ToggleMenu(*mkind) });
                draw_bar_chip(g, rc, hover_idx == Some(zi) || open_menu == *mkind, surf.is_light, theme.accent);
                g.draw_text(lbl, rc, 11.8, 1, false, false, TextAlign::Center, color_f(surf.text_primary, 0.90));
                lx = rc.right + 2.0;
            }

            // === RIGHT STATUS CLUSTER ===
            let mut rx = wf - 10.0;
            let dt = local_datetime();
            let day3: String = indonesian_day_name(dt.weekday).chars().take(3).collect();
            let dt_txt = format!("{day3}, {} {}  {}", dt.day, indonesian_month_short(dt.month), local_hhmm());
            let dt_w = 114.0f32;
            let dt_rc = D2D_RECT_F { left: rx - dt_w, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zdt = zones.len();
            zones.push(BarZone { rect: dt_rc, action: BarAction::Emit(MenuBarEvent::ToggleIsland) });
            draw_bar_chip(g, dt_rc, hover_idx == Some(zdt), surf.is_light, theme.accent);
            g.draw_text(&dt_txt, dt_rc, 11.5, 1, false, false, TextAlign::Center, color_f(surf.text_primary, 0.96));
            rx = dt_rc.left - 4.0;

            // Control Center button
            let cc_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zcc = zones.len();
            zones.push(BarZone { rect: cc_rc, action: BarAction::Emit(MenuBarEvent::OpenControlCenter) });
            draw_bar_chip(g, cc_rc, hover_idx == Some(zcc), surf.is_light, theme.accent);
            draw_cc_toggles_icon(g, (cc_rc.left + cc_rc.right) * 0.5, bh * 0.5, color_f(surf.text_primary, 0.94));
            rx = cc_rc.left - 4.0;

            // Battery / CPU indicator
            let pct = if snap.has_battery { snap.battery_percent } else { snap.cpu_percent.round() as u8 };
            let bat_rc = D2D_RECT_F { left: rx - 60.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            g.draw_text(
                &format!("{pct}%"),
                D2D_RECT_F { left: bat_rc.left + 26.0, top: 3.0, right: bat_rc.right - 2.0, bottom: bh - 3.0 },
                11.0,
                1,
                true,
                false,
                TextAlign::Right,
                color_f(surf.text_primary, 0.94),
            );
            g.draw_battery_icon(
                bat_rc.left + 4.0,
                (bh - 14.0) * 0.5,
                pct,
                snap.has_battery,
                snap.is_charging,
                surf.is_light,
                surf.text_primary,
                theme.ok,
                theme.warn,
                theme.danger,
            );
            rx = bat_rc.left - 4.0;

            // Applications Grid shortcut
            let ap_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zap = zones.len();
            zones.push(BarZone { rect: ap_rc, action: BarAction::Emit(MenuBarEvent::OpenSpotlightApps) });
            draw_bar_chip(g, ap_rc, hover_idx == Some(zap), surf.is_light, theme.accent);
            draw_apps_grid_icon(g, (ap_rc.left + ap_rc.right) * 0.5, bh * 0.5, color_f(surf.text_primary, 0.94));
            rx = ap_rc.left - 4.0;

            // Spotlight Search button
            let sp_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zsp = zones.len();
            zones.push(BarZone { rect: sp_rc, action: BarAction::Emit(MenuBarEvent::OpenSpotlightSearch) });
            draw_bar_chip(g, sp_rc, hover_idx == Some(zsp), surf.is_light, theme.accent);
            g.draw_glyph("search", (sp_rc.left + sp_rc.right) * 0.5, bh * 0.5, 12.0, color_f(surf.text_primary, 0.95));

            // === DROPDOWN MENU ===
            if open_menu != OpenMenu::None {
                let drop_x = menu_x_map
                    .iter()
                    .find(|(m, _)| *m == open_menu)
                    .map(|(_, x)| *x)
                    .unwrap_or(10.0);
                let items: Vec<(String, MenuBarEvent)> = match open_menu {
                    OpenMenu::Vesper => vec![
                        ("Control Center...".into(), MenuBarEvent::OpenControlCenter),
                        ("Spotlight Search (Alt+Space)".into(), MenuBarEvent::OpenSpotlightSearch),
                        ("Daftar Aplikasi".into(), MenuBarEvent::OpenSpotlightApps),
                        ("Color Picker (#HEX)".into(), MenuBarEvent::OpenColorPicker),
                        (
                            if settings.widgets_locked { "Buka Kunci Widget".into() } else { "Kunci Posisi Widget".into() },
                            MenuBarEvent::ToggleWidgetLock,
                        ),
                        ("Muat Ulang Pengaturan".into(), MenuBarEvent::ReloadSettings),
                        ("Keluar Vesper-RS".into(), MenuBarEvent::QuitApp),
                    ],
                    OpenMenu::Window => vec![
                        ("Perkecil Jendela (Minimize)".into(), MenuBarEvent::WindowMinimize(active_hwnd)),
                        ("Perbesar / Pulihkan".into(), MenuBarEvent::WindowMaximize(active_hwnd)),
                        ("Tutup Jendela Aktif".into(), MenuBarEvent::WindowClose(active_hwnd)),
                    ],
                    OpenMenu::View => vec![
                        (
                            if settings.show_island { "[Aktif] Dynamic Island".into() } else { "Dynamic Island".into() },
                            MenuBarEvent::ToggleIsland,
                        ),
                        (
                            if settings.show_dock { "[Aktif] Floating Dock".into() } else { "Floating Dock".into() },
                            MenuBarEvent::ToggleDock,
                        ),
                        (
                            if settings.show_widgets { "[Aktif] Glass Widgets".into() } else { "Glass Widgets".into() },
                            MenuBarEvent::ToggleWidgets,
                        ),
                    ],
                    OpenMenu::None => Vec::new(),
                };

                let row_h = 30.0f32;
                let drop_w = 228.0f32;
                let drop_h = (items.len() as f32) * row_h + 12.0;
                let drc = D2D_RECT_F {
                    left: drop_x,
                    top: bh + 4.0,
                    right: drop_x + drop_w,
                    bottom: bh + 4.0 + drop_h,
                };
                g.draw_liquid_glass_panel(drc, 12.0, surf, theme.accent, theme.glass_sheen, 18, false);

                for (i, (label, ev)) in items.into_iter().enumerate() {
                    let rrc = D2D_RECT_F {
                        left: drc.left + 6.0,
                        top: drc.top + 6.0 + (i as f32) * row_h,
                        right: drc.right - 6.0,
                        bottom: drc.top + 6.0 + ((i + 1) as f32) * row_h - 2.0,
                    };
                    let zi = zones.len();
                    zones.push(BarZone { rect: rrc, action: BarAction::Emit(ev) });
                    if hover_idx == Some(zi) {
                        if let Ok(hbr) = g.brush(color_f(theme.accent, 0.24)) {
                            let rr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &hbr) };
                        }
                    }
                    g.draw_text(
                        &label,
                        D2D_RECT_F { left: rrc.left + 10.0, top: rrc.top, right: rrc.right - 8.0, bottom: rrc.bottom },
                        11.8,
                        1,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_primary, 0.96),
                    );
                }

                // Invisible backdrop zone to close menu cleanly if user clicks elsewhere below bar
                zones.push(BarZone {
                    rect: D2D_RECT_F { left: 0.0, top: bh, right: wf, bottom: bh + DROPDOWN_MAX_H as f32 },
                    action: BarAction::CloseMenu,
                });
            }
        });

        self.zones = zones;
    }
}

impl Drop for TopMenuBar {
    fn drop(&mut self) {
        self.sync_appbar(false);
    }
}

fn draw_bar_chip(g: &GfxEngine, rc: D2D_RECT_F, active: bool, is_light: bool, accent: crate::config::Rgb) {
    if !active {
        return;
    }
    let bg = if is_light {
        color_f(accent, 0.20)
    } else {
        color_f(accent, 0.22)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 6.0, radiusY: 6.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
}

fn draw_apps_grid_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    for r in -1..=1 {
        for c in -1..=1 {
            let x = cx + (c as f32) * 3.8 - 1.1;
            let y = cy + (r as f32) * 3.8 - 1.1;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x, top: y, right: x + 2.2, bottom: y + 2.2 },
                radiusX: 0.8,
                radiusY: 0.8,
            };
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
    }
}

fn draw_cc_toggles_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let top = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 5.5, top: cy - 4.2, right: cx + 5.5, bottom: cy - 0.6 },
        radiusX: 1.8,
        radiusY: 1.8,
    };
    let bot = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 5.5, top: cy + 0.6, right: cx + 5.5, bottom: cy + 4.2 },
        radiusX: 1.8,
        radiusY: 1.8,
    };
    unsafe {
        g.rt.DrawRoundedRectangle(&top, &br, 1.1, None);
        g.rt.FillRoundedRectangle(&bot, &br);
    }
}
