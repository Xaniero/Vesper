use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetWindowPos, ShowWindow, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
};

use crate::config::{self, DockAppEntry, Rgb, Settings, SurfaceStyle, Theme, TodoItem};
use crate::platform::{
    cursor_pos, is_autostart_enabled, local_datetime, primary_monitor_rect, scan_installed_apps,
    set_autostart_enabled, set_taskbar_autohide, set_taskbar_hidden, InstalledApp,
};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

const WIN_W: i32 = 740;
const WIN_H: i32 = 524;
const SIDEBAR_W: f32 = 176.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    ThemeGlass,
    DockTaskbar,
    Island,
    Widgets,
    AppsTodo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSideEffect {
    None,
    VisualOnly,
    SyncAll,
    ResetWidgetLayouts,
    ReloadFromFile,
    RestoreTaskbar,
    OpenColorPicker,
}

#[derive(Clone, Copy)]
enum SliderKind {
    GlobalOpacity,
    WidgetOpacity,
    GlassRadius,
    DockWidth,
    DockHeight,
}

#[derive(Clone)]
enum UiAction {
    Close,
    SelectTab(SettingsTab),
    SetPreset(&'static str),
    SetSurface(&'static str, &'static str),
    Slider(SliderKind, f32, f32),
    WidgetOpacityInherit,
    Toggle(&'static str),
    SetDockStyle(&'static str),
    SetWidgetMode(&'static str),
    LyricOffsetDelta(i32),
    LyricOffsetReset,
    ResetWidgets,
    RestoreTaskbar,
    OpenJson,
    ReloadJson,
    OpenColorPicker,
    ExportProfile,
    ImportProfile,
    SetAppTarget(bool), // true = Dock, false = Favorites
    RemoveApp(usize),
    MoveAppUp(usize),
    AddInstalledApp(usize),
    FocusTodoInput,
    AddTodoSubmit,
    ToggleTodoItem(usize),
    DeleteTodoItem(usize),
}

#[derive(Clone)]
struct UiZone {
    rect: D2D_RECT_F,
    action: UiAction,
}

struct WindowDrag {
    start_cx: i32,
    start_cy: i32,
    orig_x: i32,
    orig_y: i32,
}

pub struct ControlCenter {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub visible: bool,
    tab: SettingsTab,
    x: i32,
    y: i32,
    zones: Vec<UiZone>,
    hover_idx: Option<usize>,
    win_drag: Option<WindowDrag>,
    slider_drag: Option<(SliderKind, f32, f32)>,
    autostart_cached: bool,
    app_target_dock: bool,
    installed_apps: Vec<InstalledApp>,
    apps_loaded: bool,
    app_scroll: f32,
    app_max_scroll: f32,
    todo_date: String,
    todo_draft: String,
    todo_focused: bool,
    status_msg: String,
    status_until: Option<Instant>,
}

impl ControlCenter {
    pub fn new(hwnd: HWND) -> Self {
        let mon = primary_monitor_rect();
        let x = mon.left + ((mon.right - mon.left) - WIN_W) / 2;
        let y = mon.top + ((mon.bottom - mon.top) - WIN_H) / 2;
        let dt = local_datetime();
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible: false,
            tab: SettingsTab::ThemeGlass,
            x,
            y,
            zones: Vec::new(),
            hover_idx: None,
            win_drag: None,
            slider_drag: None,
            autostart_cached: is_autostart_enabled(),
            app_target_dock: true,
            installed_apps: Vec::new(),
            apps_loaded: false,
            app_scroll: 0.0,
            app_max_scroll: 0.0,
            todo_date: format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day),
            todo_draft: String::new(),
            todo_focused: false,
            status_msg: String::new(),
            status_until: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.win_drag.is_some() || self.slider_drag.is_some()
    }

    pub fn open(&mut self) {
        self.autostart_cached = is_autostart_enabled();
        let mon = primary_monitor_rect();
        self.x = self.x.clamp(mon.left + 12, (mon.right - WIN_W - 12).max(mon.left + 12));
        self.y = self.y.clamp(mon.top + 12, (mon.bottom - WIN_H - 12).max(mon.top + 12));
        self.visible = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, self.x, self.y, 0, 0, SWP_NOSIZE);
        }
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.win_drag = None;
        self.slider_drag = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn open_tab(&mut self, tab: SettingsTab) {
        self.tab = tab;
        self.hover_idx = None;
        if tab == SettingsTab::AppsTodo && !self.apps_loaded {
            self.installed_apps = scan_installed_apps();
            self.apps_loaded = true;
        }
        self.open();
    }

    pub fn open_todo_for_date(&mut self, date: String) {
        self.todo_date = date;
        self.todo_focused = true;
        self.open_tab(SettingsTab::AppsTodo);
    }

    pub fn on_char(&mut self, ch: char, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        if !self.visible || self.tab != SettingsTab::AppsTodo || !self.todo_focused {
            return (false, SettingsSideEffect::None);
        }
        if ch == '\x08' {
            if !self.todo_draft.is_empty() {
                self.todo_draft.pop();
                return (true, SettingsSideEffect::None);
            }
            return (false, SettingsSideEffect::None);
        }
        if ch == '\r' || ch == '\n' {
            return self.commit_todo_draft(settings);
        }
        if !ch.is_control() && self.todo_draft.chars().count() < 64 {
            self.todo_draft.push(ch);
            return (true, SettingsSideEffect::None);
        }
        (false, SettingsSideEffect::None)
    }

    pub fn on_mouse_wheel(&mut self, delta: i16) -> bool {
        if !self.visible || self.tab != SettingsTab::AppsTodo || self.app_max_scroll <= 1.0 {
            return false;
        }
        let step = if delta > 0 { -34.0 } else { 34.0 };
        let next = (self.app_scroll + step).clamp(0.0, self.app_max_scroll);
        if (next - self.app_scroll).abs() > 0.5 {
            self.app_scroll = next;
            return true;
        }
        false
    }

    fn commit_todo_draft(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let txt = self.todo_draft.trim().to_string();
        if txt.is_empty() {
            return (false, SettingsSideEffect::None);
        }
        let list = settings.todos_by_date.entry(self.todo_date.clone()).or_default();
        list.push(TodoItem {
            text: txt,
            done: false,
            icon: String::new(),
        });
        settings.save();
        self.todo_draft.clear();
        self.set_status("Tugas ditambahkan");
        (true, SettingsSideEffect::VisualOnly)
    }

    fn set_status(&mut self, msg: &str) {
        self.status_msg = msg.to_string();
        self.status_until = Some(Instant::now() + Duration::from_millis(2400));
    }

    pub fn toggle(&mut self) {
        if self.visible {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn apply_cursor(&self) {
        let cid = if self.hover_idx.is_some() || self.slider_drag.is_some() {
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

    pub fn on_mouse_move(&mut self, x: f32, y: f32, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        if let Some(d) = &self.win_drag {
            let cur = cursor_pos();
            let nx = d.orig_x + (cur.x - d.start_cx);
            let ny = d.orig_y + (cur.y - d.start_cy);
            let mon = primary_monitor_rect();
            let cx = nx.clamp(mon.left - WIN_W + 120, mon.right - 120);
            let cy = ny.clamp(mon.top, mon.bottom - 60);
            if cx != self.x || cy != self.y {
                self.x = cx;
                self.y = cy;
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND::default(),
                        cx,
                        cy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            return (false, SettingsSideEffect::None);
        }

        if let Some((kind, l, r)) = self.slider_drag {
            let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
            let eff = apply_slider_ratio(kind, ratio, settings);
            return (true, eff);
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
        (dirty, SettingsSideEffect::None)
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        if self.hover_idx.is_some() {
            self.hover_idx = None;
            return true;
        }
        false
    }

    pub fn on_left_down(&mut self, x: f32, y: f32, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    UiAction::Close => {
                        self.close();
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::SelectTab(t) => {
                        self.tab = t;
                        self.hover_idx = None;
                        self.todo_focused = false;
                        if t == SettingsTab::AppsTodo && !self.apps_loaded {
                            self.installed_apps = scan_installed_apps();
                            self.apps_loaded = true;
                        }
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::SetPreset(p) => {
                        settings.theme_preset = p.to_string();
                        settings.custom_accent.clear();
                        settings.save();
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetSurface(target, style) => {
                        match target {
                            "dock" => settings.dock_surface_style = style.to_string(),
                            "island" => settings.island_surface_style = style.to_string(),
                            "widget" => settings.widget_surface_style = style.to_string(),
                            _ => {}
                        }
                        settings.save();
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::Slider(kind, l, r) => {
                        self.slider_drag = Some((kind, l, r));
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let eff = apply_slider_ratio(kind, ratio, settings);
                        return (true, eff);
                    }
                    UiAction::WidgetOpacityInherit => {
                        settings.widget_opacity = -1;
                        settings.save();
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetDockStyle(st) => {
                        settings.dock_style = st.to_string();
                        settings.save();
                        return (true, SettingsSideEffect::SyncAll);
                    }
                    UiAction::SetWidgetMode(m) => {
                        settings.widget_layout_mode = m.to_string();
                        if m != "locked" {
                            settings.widgets_locked = false;
                        }
                        settings.save();
                        return (true, SettingsSideEffect::SyncAll);
                    }
                    UiAction::LyricOffsetDelta(delta) => {
                        settings.lyrics_offset_ms = (settings.lyrics_offset_ms + delta).clamp(-2000, 2000);
                        settings.save();
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::LyricOffsetReset => {
                        settings.lyrics_offset_ms = 0;
                        settings.save();
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::ResetWidgets => {
                        return (true, SettingsSideEffect::ResetWidgetLayouts);
                    }
                    UiAction::RestoreTaskbar => {
                        settings.dock_replace_win_taskbar = false;
                        settings.dock_auto_hide_win_taskbar = false;
                        settings.save();
                        set_taskbar_hidden(false);
                        set_taskbar_autohide(false);
                        return (true, SettingsSideEffect::RestoreTaskbar);
                    }
                    UiAction::OpenJson => {
                        let p = config::settings_path();
                        if !p.is_file() {
                            settings.save();
                        }
                        let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::ReloadJson => {
                        self.set_status("Config dimuat ulang");
                        return (true, SettingsSideEffect::ReloadFromFile);
                    }
                    UiAction::OpenColorPicker => {
                        return (false, SettingsSideEffect::OpenColorPicker);
                    }
                    UiAction::ExportProfile => {
                        if let Some(p) = desktop_profile_path() {
                            if let Ok(json) = serde_json::to_string_pretty(settings) {
                                if std::fs::write(&p, json).is_ok() {
                                    self.set_status("Profil disimpan ke Desktop");
                                    return (true, SettingsSideEffect::None);
                                }
                            }
                        }
                        self.set_status("Gagal ekspor profil");
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::ImportProfile => {
                        if let Some(p) = desktop_profile_path() {
                            if let Ok(raw) = std::fs::read_to_string(&p) {
                                if let Ok(loaded) = serde_json::from_str::<Settings>(&raw) {
                                    *settings = loaded;
                                    settings.save();
                                    self.set_status("Profil Desktop diterapkan");
                                    return (true, SettingsSideEffect::SyncAll);
                                }
                            }
                        }
                        self.set_status("File vesper_profile.json tidak ada");
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::SetAppTarget(is_dock) => {
                        self.app_target_dock = is_dock;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::RemoveApp(idx) => {
                        let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                        if idx < list.len() {
                            list.remove(idx);
                            settings.save();
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::MoveAppUp(idx) => {
                        let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                        if idx > 0 && idx < list.len() {
                            list.swap(idx, idx - 1);
                            settings.save();
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::AddInstalledApp(idx) => {
                        if let Some(app) = self.installed_apps.get(idx) {
                            let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                            let dup = list.iter().any(|e| e.name.eq_ignore_ascii_case(&app.name));
                            if !dup {
                                list.push(DockAppEntry {
                                    name: app.name.clone(),
                                    path: app.path.clone(),
                                    ..Default::default()
                                });
                                settings.save();
                                self.set_status("Aplikasi ditambahkan");
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::FocusTodoInput => {
                        self.todo_focused = true;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::AddTodoSubmit => {
                        return self.commit_todo_draft(settings);
                    }
                    UiAction::ToggleTodoItem(idx) => {
                        if let Some(list) = settings.todos_by_date.get_mut(&self.todo_date) {
                            if let Some(it) = list.get_mut(idx) {
                                it.done = !it.done;
                                settings.save();
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::DeleteTodoItem(idx) => {
                        if let Some(list) = settings.todos_by_date.get_mut(&self.todo_date) {
                            if idx < list.len() {
                                list.remove(idx);
                                settings.save();
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::Toggle(key) => {
                        let eff = apply_toggle(key, settings, &mut self.autostart_cached);
                        settings.save();
                        return (true, eff);
                    }
                }
            }
        }

        // Titlebar drag
        if y <= 50.0 {
            let cur = cursor_pos();
            self.win_drag = Some(WindowDrag {
                start_cx: cur.x,
                start_cy: cur.y,
                orig_x: self.x,
                orig_y: self.y,
            });
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
        (false, SettingsSideEffect::None)
    }

    pub fn on_left_up(&mut self, settings: &Settings) {
        let had_slider = self.slider_drag.take().is_some();
        let had_drag = self.win_drag.take().is_some();
        if had_slider || had_drag {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if had_slider {
            settings.save();
        }
    }

    pub fn render(&mut self, gfx: &mut GfxEngine, settings: &Settings, theme: &Theme) {
        if !self.visible {
            return;
        }
        let wf = WIN_W as f32;
        let hf = WIN_H as f32;
        let tab = self.tab;
        let hover_idx = self.hover_idx;
        let autostart = self.autostart_cached;
        let mut zones = Vec::new();

        // Always keep Control Center cleanly readable (minimum alpha 228)
        let mut panel_surf = theme.dock;
        panel_surf.alpha = panel_surf.alpha.max(228);

        self.surface.present(gfx, self.hwnd, self.x, self.y, WIN_W, WIN_H, |g| {
            let win_rc = D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 };
            g.draw_liquid_glass_panel(win_rc, 20.0, panel_surf, theme.accent, theme.glass_sheen, 18, false);

            // Sidebar background tint
            let sb_rc = D2D_RECT_F { left: 2.0, top: 2.0, right: SIDEBAR_W, bottom: hf - 2.0 };
            let sb_bg = if panel_surf.is_light { rgba_u8(15, 23, 42, 12) } else { rgba_u8(255, 255, 255, 8) };
            if let Ok(br) = g.brush(sb_bg) {
                let rr = D2D1_ROUNDED_RECT { rect: sb_rc, radiusX: 18.0, radiusY: 18.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            let div_col = if panel_surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 24) };
            if let Ok(dbr) = g.brush(div_col) {
                unsafe {
                    g.rt.DrawLine(D2D_POINT_2F { x: SIDEBAR_W, y: 14.0 }, D2D_POINT_2F { x: SIDEBAR_W, y: hf - 14.0 }, &dbr, 1.0, None);
                    g.rt.DrawLine(D2D_POINT_2F { x: SIDEBAR_W + 16.0, y: 50.0 }, D2D_POINT_2F { x: wf - 18.0, y: 50.0 }, &dbr, 1.0, None);
                }
            }

            // Brand header on sidebar
            g.draw_glyph("vesper", 30.0, 29.0, 20.0, color_f(panel_surf.accent_text, 0.96));
            g.draw_text("Vesper-RS", D2D_RECT_F { left: 48.0, top: 12.0, right: SIDEBAR_W - 10.0, bottom: 32.0 }, 15.0, 2, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.98));
            g.draw_text("Control Center", D2D_RECT_F { left: 48.0, top: 30.0, right: SIDEBAR_W - 10.0, bottom: 46.0 }, 10.5, 0, false, false, TextAlign::Left, color_f(panel_surf.text_muted, 0.90));

            // Sidebar tabs
            let nav = [
                (SettingsTab::ThemeGlass, "Tema & Kaca"),
                (SettingsTab::DockTaskbar, "Taskbar & Dock"),
                (SettingsTab::Island, "Dynamic Island"),
                (SettingsTab::Widgets, "Glass Widgets"),
                (SettingsTab::AppsTodo, "Aplikasi & To-Do"),
            ];
            let mut ny = 68.0f32;
            for (t, lbl) in nav {
                let rc = D2D_RECT_F { left: 14.0, top: ny, right: SIDEBAR_W - 14.0, bottom: ny + 36.0 };
                let zi = zones.len();
                zones.push(UiZone { rect: rc, action: UiAction::SelectTab(t) });
                let active = tab == t;
                let bg = if active {
                    color_f(theme.accent, 0.24)
                } else if hover_idx == Some(zi) {
                    if panel_surf.is_light { rgba_u8(15, 23, 42, 16) } else { rgba_u8(255, 255, 255, 16) }
                } else {
                    rgba_u8(0, 0, 0, 0)
                };
                if bg.a > 0.0 {
                    if let Ok(br) = g.brush(bg) {
                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                }
                if active {
                    if let Ok(abr) = g.brush(color_f(theme.accent, 0.95)) {
                        let ind = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: rc.left + 3.0, top: rc.top + 8.0, right: rc.left + 6.5, bottom: rc.bottom - 8.0 }, radiusX: 1.8, radiusY: 1.8 };
                        unsafe { g.rt.FillRoundedRectangle(&ind, &abr) };
                    }
                }
                g.draw_text(
                    lbl,
                    D2D_RECT_F { left: rc.left + 14.0, top: rc.top, right: rc.right - 8.0, bottom: rc.bottom },
                    12.5, if active { 2 } else { 1 }, false, false, TextAlign::Left,
                    color_f(if active { panel_surf.accent_text } else { panel_surf.text_primary }, if active { 0.98 } else { 0.86 }),
                );
                ny += 42.0;
            }

            // Bottom utility links on sidebar
            let cp_rc = D2D_RECT_F { left: 14.0, top: hf - 150.0, right: SIDEBAR_W - 14.0, bottom: hf - 122.0 };
            let z_cp = zones.len();
            zones.push(UiZone { rect: cp_rc, action: UiAction::OpenColorPicker });
            draw_btn(g, cp_rc, "Color Picker (#HEX)", hover_idx == Some(z_cp), false, panel_surf, theme);

            let exp_w = (SIDEBAR_W - 28.0 - 6.0) * 0.5;
            let exp_rc = D2D_RECT_F { left: 14.0, top: hf - 116.0, right: 14.0 + exp_w, bottom: hf - 88.0 };
            let z_ex = zones.len();
            zones.push(UiZone { rect: exp_rc, action: UiAction::ExportProfile });
            draw_btn(g, exp_rc, "Ekspor", hover_idx == Some(z_ex), false, panel_surf, theme);

            let imp_rc = D2D_RECT_F { left: 14.0 + exp_w + 6.0, top: hf - 116.0, right: SIDEBAR_W - 14.0, bottom: hf - 88.0 };
            let z_im = zones.len();
            zones.push(UiZone { rect: imp_rc, action: UiAction::ImportProfile });
            draw_btn(g, imp_rc, "Impor", hover_idx == Some(z_im), false, panel_surf, theme);

            let open_rc = D2D_RECT_F { left: 14.0, top: hf - 82.0, right: SIDEBAR_W - 14.0, bottom: hf - 52.0 };
            let z_op = zones.len();
            zones.push(UiZone { rect: open_rc, action: UiAction::OpenJson });
            draw_btn(g, open_rc, "Edit settings.json", hover_idx == Some(z_op), false, panel_surf, theme);

            let rel_rc = D2D_RECT_F { left: 14.0, top: hf - 44.0, right: SIDEBAR_W - 14.0, bottom: hf - 14.0 };
            let z_rl = zones.len();
            zones.push(UiZone { rect: rel_rc, action: UiAction::ReloadJson });
            draw_btn(g, rel_rc, "Muat Ulang Config", hover_idx == Some(z_rl), false, panel_surf, theme);

            // Top right title + Close button
            let page_title = match tab {
                SettingsTab::ThemeGlass => "Tema, Warna & Transparansi Kaca",
                SettingsTab::DockTaskbar => "Taskbar Windows & Floating Dock",
                SettingsTab::Island => "Dynamic Island, Media & Lirik",
                SettingsTab::Widgets => "Desktop Glass Widgets",
                SettingsTab::AppsTodo => "Pengelola Aplikasi & To-Do",
            };
            let cx0 = SIDEBAR_W + 22.0;
            let cx1 = wf - 22.0;
            let cw = cx1 - cx0;

            g.draw_text(page_title, D2D_RECT_F { left: cx0, top: 14.0, right: cx1 - 36.0, bottom: 42.0 }, 15.5, 2, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.98));

            let close_rc = D2D_RECT_F { left: wf - 44.0, top: 14.0, right: wf - 16.0, bottom: 42.0 };
            let z_cl = zones.len();
            zones.push(UiZone { rect: close_rc, action: UiAction::Close });
            if let Ok(br) = g.brush(if hover_idx == Some(z_cl) { color_f(theme.danger, 0.85) } else if panel_surf.is_light { rgba_u8(15, 23, 42, 16) } else { rgba_u8(255, 255, 255, 16) }) {
                let rr = D2D1_ROUNDED_RECT { rect: close_rc, radiusX: 14.0, radiusY: 14.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            g.draw_glyph("close", (close_rc.left + close_rc.right) * 0.5, (close_rc.top + close_rc.bottom) * 0.5, 11.0, color_f(panel_surf.text_primary, 0.95));

            // === TAB CONTENT ===
            let mut y = 64.0f32;
            match tab {
                SettingsTab::ThemeGlass => {
                    draw_section_hdr(g, cx0, y, cw, "PRESET WARNA", panel_surf);
                    y += 22.0;
                    let presets: [(&str, &str, Rgb); 6] = [
                        ("acid_mint", "Acid Mint", Rgb::new(16, 242, 160)),
                        ("cobalt_ice", "Cobalt Ice", Rgb::new(56, 189, 248)),
                        ("sunset_coral", "Sunset", Rgb::new(251, 113, 133)),
                        ("amber_gold", "Amber", Rgb::new(245, 158, 11)),
                        ("violet_pulse", "Violet", Rgb::new(167, 139, 250)),
                        ("mono_frost", "Mono", Rgb::new(226, 232, 240)),
                    ];
                    let sw_w = (cw - 25.0) / 6.0;
                    for (i, (id, lbl, col)) in presets.iter().enumerate() {
                        let sx = cx0 + (i as f32) * (sw_w + 5.0);
                        let rc = D2D_RECT_F { left: sx, top: y, right: sx + sw_w, bottom: y + 48.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetPreset(id) });
                        let active = settings.theme_preset == *id && settings.custom_accent.is_empty();
                        let bg = if active { color_f(*col, 0.24) } else if hover_idx == Some(zi) { rgba_u8(255, 255, 255, 18) } else { rgba_u8(255, 255, 255, 10) };
                        if let Ok(br) = g.brush(bg) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if active {
                            if let Ok(bd) = g.brush(color_f(*col, 0.92)) {
                                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.4, None) };
                            }
                        }
                        if let Ok(dot) = g.brush(color_f(*col, 0.98)) {
                            unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx + sw_w * 0.5, y: y + 17.0 }, radiusX: 8.0, radiusY: 8.0 }, &dot) };
                        }
                        g.draw_text(lbl, D2D_RECT_F { left: sx + 2.0, top: y + 29.0, right: sx + sw_w - 2.0, bottom: y + 45.0 }, 10.0, if active { 2 } else { 1 }, false, false, TextAlign::Center, color_f(panel_surf.text_primary, 0.94));
                    }
                    y += 62.0;

                    draw_section_hdr(g, cx0, y, cw, "GAYA PERMUKAAN (GLASS / SOLID)", panel_surf);
                    y += 22.0;
                    let col3 = (cw - 16.0) / 3.0;
                    for (i, (key, title, cur)) in [
                        ("dock", "Dock", settings.dock_surface_style.as_str()),
                        ("island", "Island", settings.island_surface_style.as_str()),
                        ("widget", "Widgets", settings.widget_surface_style.as_str()),
                    ].iter().enumerate() {
                        let bx = cx0 + (i as f32) * (col3 + 8.0);
                        g.draw_text(title, D2D_RECT_F { left: bx, top: y, right: bx + col3, bottom: y + 16.0 }, 10.5, 1, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));
                        let hw = (col3 - 4.0) * 0.5;
                        for (j, (st, slbl)) in [("glass", "Glass"), ("solid", "Solid")].iter().enumerate() {
                            let rc = D2D_RECT_F { left: bx + (j as f32) * (hw + 4.0), top: y + 19.0, right: bx + (j as f32) * (hw + 4.0) + hw, bottom: y + 45.0 };
                            let zi = zones.len();
                            zones.push(UiZone { rect: rc, action: UiAction::SetSurface(key, st) });
                            draw_btn(g, rc, slbl, hover_idx == Some(zi), *cur == *st, panel_surf, theme);
                        }
                    }
                    y += 60.0;

                    draw_section_hdr(g, cx0, y, cw, "TRANSPARANSI & EFEK KACA (0% - 100%)", panel_surf);
                    y += 22.0;
                    let g_pct = ((settings.glass_opacity as f32) * 100.0 / 255.0).round() as i32;
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Transparansi Global", &format!("{g_pct}%"), settings.glass_opacity as f32 / 255.0, SliderKind::GlobalOpacity, panel_surf, theme);
                    y += 42.0;

                    let w_eff = if settings.widget_opacity >= 0 { settings.widget_opacity } else { settings.glass_opacity };
                    let w_pct = ((w_eff as f32) * 100.0 / 255.0).round() as i32;
                    let w_lbl = if settings.widget_opacity < 0 { format!("Ikuti ({w_pct}%)") } else { format!("{w_pct}%") };
                    draw_slider_row(g, &mut zones, cx0, y, cw - 92.0, "Transparansi Widget", &w_lbl, w_eff as f32 / 255.0, SliderKind::WidgetOpacity, panel_surf, theme);
                    let inh_rc = D2D_RECT_F { left: cx1 - 84.0, top: y + 10.0, right: cx1, bottom: y + 34.0 };
                    let z_in = zones.len();
                    zones.push(UiZone { rect: inh_rc, action: UiAction::WidgetOpacityInherit });
                    draw_btn(g, inh_rc, "Ikuti Global", hover_idx == Some(z_in), settings.widget_opacity < 0, panel_surf, theme);
                    y += 44.0;

                    let rad_ratio = ((settings.glass_radius - 8) as f32 / 18.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Kelengkungan Sudut (Radius)", &format!("{} px", settings.glass_radius), rad_ratio, SliderKind::GlassRadius, panel_surf, theme);
                    y += 46.0;

                    let half_w = (cw - 12.0) * 0.5;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half_w, "Efek Kilau Kaca (Sheen)", settings.glass_sheen, "glass_sheen", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half_w + 12.0, y, half_w, "Animasi UI Halus", settings.ui_animations, "ui_animations", panel_surf, theme);
                }
                SettingsTab::DockTaskbar => {
                    draw_section_hdr(g, cx0, y, cw, "GAYA FLOATING DOCK", panel_surf);
                    y += 20.0;
                    let bw = (cw - 18.0) / 4.0;
                    for (i, (st, lbl)) in [
                        ("modular", "Modular"),
                        ("pills", "Pills"),
                        ("capsule", "Capsule"),
                        ("bar", "Bar"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let rc = D2D_RECT_F {
                            left: cx0 + (i as f32) * (bw + 6.0),
                            top: y,
                            right: cx0 + (i as f32) * (bw + 6.0) + bw,
                            bottom: y + 30.0,
                        };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetDockStyle(st) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), settings.dock_style == *st, panel_surf, theme);
                    }
                    y += 40.0;

                    let w_ratio = ((settings.dock_width_percent - 50) as f32 / 50.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Lebar Dock (Pills / Bar)", &format!("{}%", settings.dock_width_percent), w_ratio, SliderKind::DockWidth, panel_surf, theme);
                    y += 38.0;

                    let h_ratio = ((settings.dock_height_px - 44) as f32 / 34.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Tinggi Dock", &format!("{} px", settings.dock_height_px), h_ratio, SliderKind::DockHeight, panel_surf, theme);
                    y += 44.0;

                    draw_section_hdr(g, cx0, y, cw, "MODUL & EFEK INTERAKTIF DOCK", panel_surf);
                    y += 20.0;
                    let half = (cw - 12.0) * 0.5;
                    let mod_rows = [
                        ("Zoom Gelombang Hover", settings.dock_magnification, "dock_magnification"),
                        ("Mini Media Player", settings.dock_show_media, "dock_show_media"),
                        ("Mini Cuaca Live", settings.dock_show_weather, "dock_show_weather"),
                        ("Ring Baterai / CPU", settings.dock_show_battery_ring, "dock_show_battery_ring"),
                        ("Jam Digital", settings.dock_show_clock, "dock_show_clock"),
                        ("Aplikasi Berjalan", settings.dock_show_running_apps, "dock_show_running_apps"),
                    ];
                    for (i, (lbl, on, key)) in mod_rows.iter().enumerate() {
                        let col = i % 2;
                        let row = i / 2;
                        draw_toggle_row(
                            g,
                            &mut zones,
                            hover_idx,
                            cx0 + (col as f32) * (half + 12.0),
                            y + (row as f32) * 35.0,
                            half,
                            lbl,
                            *on,
                            key,
                            panel_surf,
                            theme,
                        );
                    }
                    y += 114.0;

                    draw_section_hdr(g, cx0, y, cw, "PERILAKU TASKBAR & SISTEM", panel_surf);
                    y += 20.0;
                    let sys_rows = [
                        ("Tampilkan Floating Dock", settings.show_dock, "show_dock"),
                        ("Timpa Taskbar Windows", settings.dock_replace_win_taskbar, "dock_replace_win_taskbar"),
                        ("Auto-Hide (Dodge)", settings.dock_dodge_windows, "dock_dodge_windows"),
                        ("Autostart Windows", autostart, "autostart"),
                    ];
                    for (i, (lbl, on, key)) in sys_rows.iter().enumerate() {
                        let col = i % 2;
                        let row = i / 2;
                        draw_toggle_row(
                            g,
                            &mut zones,
                            hover_idx,
                            cx0 + (col as f32) * (half + 12.0),
                            y + (row as f32) * 35.0,
                            half,
                            lbl,
                            *on,
                            key,
                            panel_surf,
                            theme,
                        );
                    }
                    y += 78.0;
                    let rst_rc = D2D_RECT_F { left: cx0, top: y, right: cx0 + 230.0, bottom: y + 32.0 };
                    let z_rt = zones.len();
                    zones.push(UiZone { rect: rst_rc, action: UiAction::RestoreTaskbar });
                    draw_btn(g, rst_rc, "Pulihkan Taskbar Windows", hover_idx == Some(z_rt), false, panel_surf, theme);
                }
                SettingsTab::Island => {
                    draw_section_hdr(g, cx0, y, cw, "DYNAMIC ISLAND & MENU BAR", panel_surf);
                    y += 20.0;
                    let half = (cw - 12.0) * 0.5;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Aktifkan Dynamic Island", settings.show_island, "show_island", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half + 12.0, y, half, "Menu Bar Atas (macOS)", settings.show_menubar, "show_menubar", panel_surf, theme);
                    y += 42.0;

                    draw_section_hdr(g, cx0, y, cw, "MEDIA & LIRIK SINKRON", panel_surf);
                    y += 20.0;
                    let rows = [
                        ("Tampilkan Panel Lirik Sinkron", settings.island_show_lyrics, "island_show_lyrics"),
                        ("Animasi Running Lyrics (Karaoke Sweep)", settings.lyrics_animations, "lyrics_animations"),
                        ("Klik Baris Lirik untuk Seek / Resync", settings.lyrics_click_seek, "lyrics_click_seek"),
                        ("Ambil Cover Album & Lirik Online (iTunes / LRCLIB)", settings.online_media_enrichment, "online_media_enrichment"),
                        ("Deteksi Media dari Browser (YouTube / Web)", settings.detect_web_media, "detect_web_media"),
                        ("Sembunyikan Otomatis Saat Aplikasi Fullscreen", settings.auto_hide_fullscreen, "auto_hide_fullscreen"),
                    ];
                    for (lbl, on, key) in rows {
                        draw_toggle_row(g, &mut zones, hover_idx, cx0, y, cw, lbl, on, key, panel_surf, theme);
                        y += 35.0;
                    }

                    y += 8.0;
                    draw_section_hdr(g, cx0, y, cw, "KALIBRASI OFFSET WAKTU LIRIK", panel_surf);
                    y += 20.0;
                    let off_txt = format!("Offset saat ini: {:+} ms", settings.lyrics_offset_ms);
                    g.draw_text(&off_txt, D2D_RECT_F { left: cx0, top: y, right: cx0 + 220.0, bottom: y + 30.0 }, 12.0, 2, true, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.96));
                    let btns = [
                        (cx1 - 246.0, cx1 - 168.0, "-100 ms", UiAction::LyricOffsetDelta(-100)),
                        (cx1 - 160.0, cx1 - 86.0, "Reset 0", UiAction::LyricOffsetReset),
                        (cx1 - 78.0, cx1, "+100 ms", UiAction::LyricOffsetDelta(100)),
                    ];
                    for (l, r, lbl, act) in btns {
                        let rc = D2D_RECT_F { left: l, top: y, right: r, bottom: y + 30.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: act });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), false, panel_surf, theme);
                    }
                }
                SettingsTab::Widgets => {
                    draw_section_hdr(g, cx0, y, cw, "KONTROL & TATA LETAK WIDGET", panel_surf);
                    y += 22.0;
                    let half = (cw - 12.0) * 0.5;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Aktifkan Glass Widgets", settings.show_widgets, "show_widgets", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half + 12.0, y, half, "Pin Widget di Atas", settings.widgets_topmost, "widgets_topmost", panel_surf, theme);
                    y += 38.0;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, cw, "Kunci Posisi & Ukuran Semua Widget", settings.widgets_locked, "widgets_locked", panel_surf, theme);
                    y += 42.0;

                    let bw = (cw - 12.0) / 3.0;
                    for (i, (m, lbl)) in [("snap", "Magnetic Snap"), ("free", "Bebas + Lock"), ("locked", "Terkunci Rapi")].iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (i as f32) * (bw + 6.0), top: y, right: cx0 + (i as f32) * (bw + 6.0) + bw, bottom: y + 30.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetWidgetMode(m) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), settings.widget_layout_mode == *m, panel_surf, theme);
                    }
                    y += 44.0;

                    draw_section_hdr(g, cx0, y, cw, "PILIH WIDGET YANG DITAMPILKAN", panel_surf);
                    y += 22.0;
                    let wtoggles = [
                        ("Jam Analog & Digital", settings.widget_clock, "widget_clock"),
                        ("Cuaca Open-Meteo", settings.widget_weather, "widget_weather"),
                        ("Monitor Sistem & Suhu", settings.widget_system, "widget_system"),
                        ("Media Mini Player", settings.widget_media, "widget_media"),
                        ("Indikator Baterai", settings.widget_battery, "widget_battery"),
                        ("Kalender Bulanan", settings.widget_calendar, "widget_calendar"),
                        ("Daftar Agenda To-Do", settings.widget_todo, "widget_todo"),
                        ("Favorites Launcher", settings.widget_favorites, "widget_favorites"),
                        ("Search Bar + Greeting", settings.widget_search_bar, "widget_search_bar"),
                    ];
                    for (i, (lbl, on, key)) in wtoggles.iter().enumerate() {
                        let col = i % 2;
                        let row = i / 2;
                        let tx = cx0 + (col as f32) * (half + 12.0);
                        let ty = y + (row as f32) * 36.0;
                        draw_toggle_row(g, &mut zones, hover_idx, tx, ty, half, lbl, *on, key, panel_surf, theme);
                    }

                    let rst_y = hf - 48.0;
                    let rst_rc = D2D_RECT_F { left: cx0, top: rst_y, right: cx0 + 230.0, bottom: rst_y + 32.0 };
                    let z_rs = zones.len();
                    zones.push(UiZone { rect: rst_rc, action: UiAction::ResetWidgets });
                    draw_btn(g, rst_rc, "Rapikan Semua Posisi Widget", hover_idx == Some(z_rs), false, panel_surf, theme);
                }
                SettingsTab::AppsTodo => {
                    draw_section_hdr(g, cx0, y, cw, "KELOLA APLIKASI DOCK & FAVORITES", panel_surf);
                    y += 20.0;
                    let sw_w = 142.0f32;
                    let dk_rc = D2D_RECT_F { left: cx0, top: y, right: cx0 + sw_w, bottom: y + 28.0 };
                    let z_dk = zones.len();
                    zones.push(UiZone { rect: dk_rc, action: UiAction::SetAppTarget(true) });
                    draw_btn(g, dk_rc, "Aplikasi Dock", hover_idx == Some(z_dk), self.app_target_dock, panel_surf, theme);

                    let fv_rc = D2D_RECT_F { left: cx0 + sw_w + 8.0, top: y, right: cx0 + sw_w * 2.0 + 8.0, bottom: y + 28.0 };
                    let z_fv = zones.len();
                    zones.push(UiZone { rect: fv_rc, action: UiAction::SetAppTarget(false) });
                    draw_btn(g, fv_rc, "Widget Favorites", hover_idx == Some(z_fv), !self.app_target_dock, panel_surf, theme);
                    y += 36.0;

                    let col_w = (cw - 12.0) * 0.5;
                    let list_top = y + 18.0;
                    let list_bot = y + 196.0;
                    let list_h = list_bot - list_top;

                    // Left: currently pinned apps
                    g.draw_text("Tersemat Saat Ini", D2D_RECT_F { left: cx0, top: y, right: cx0 + col_w, bottom: y + 16.0 }, 10.5, 2, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));
                    let cur_list = if self.app_target_dock { &settings.dock_apps } else { &settings.favorite_apps };
                    for (i, app) in cur_list.iter().take(6).enumerate() {
                        let ry = list_top + (i as f32) * 29.0;
                        let rrc = D2D_RECT_F { left: cx0, top: ry, right: cx0 + col_w, bottom: ry + 26.0 };
                        if let Ok(br) = g.brush(if panel_surf.is_light { rgba_u8(15, 23, 42, 10) } else { rgba_u8(255, 255, 255, 10) }) {
                            let rr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        g.draw_text(&app.name, D2D_RECT_F { left: rrc.left + 8.0, top: ry, right: rrc.right - 52.0, bottom: ry + 26.0 }, 11.0, 1, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.95));

                        if i > 0 {
                            let up_rc = D2D_RECT_F { left: rrc.right - 48.0, top: ry + 3.0, right: rrc.right - 26.0, bottom: ry + 23.0 };
                            let zu = zones.len();
                            zones.push(UiZone { rect: up_rc, action: UiAction::MoveAppUp(i) });
                            draw_btn(g, up_rc, "^", hover_idx == Some(zu), false, panel_surf, theme);
                        }
                        let rm_rc = D2D_RECT_F { left: rrc.right - 24.0, top: ry + 3.0, right: rrc.right - 3.0, bottom: ry + 23.0 };
                        let zr = zones.len();
                        zones.push(UiZone { rect: rm_rc, action: UiAction::RemoveApp(i) });
                        draw_btn(g, rm_rc, "x", hover_idx == Some(zr), false, panel_surf, theme);
                    }

                    // Right: scrollable installed apps picker
                    let rx0 = cx0 + col_w + 12.0;
                    g.draw_text("Tambah Aplikasi (Scroll)", D2D_RECT_F { left: rx0, top: y, right: cx1, bottom: y + 16.0 }, 10.5, 2, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));
                    let total_h = (self.installed_apps.len() as f32) * 29.0;
                    self.app_max_scroll = (total_h - list_h).max(0.0);
                    self.app_scroll = self.app_scroll.clamp(0.0, self.app_max_scroll);

                    let clip = D2D_RECT_F { left: rx0, top: list_top, right: cx1, bottom: list_bot };
                    unsafe { g.rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                    for (i, app) in self.installed_apps.iter().enumerate() {
                        let ry = list_top + (i as f32) * 29.0 - self.app_scroll;
                        if ry + 26.0 < list_top || ry > list_bot {
                            continue;
                        }
                        let rrc = D2D_RECT_F { left: rx0, top: ry, right: cx1 - 6.0, bottom: ry + 26.0 };
                        let hit = D2D_RECT_F { left: rrc.left, top: rrc.top.max(list_top), right: rrc.right, bottom: rrc.bottom.min(list_bot) };
                        let zi = zones.len();
                        zones.push(UiZone { rect: hit, action: UiAction::AddInstalledApp(i) });
                        let bg = if hover_idx == Some(zi) {
                            color_f(theme.accent, 0.24)
                        } else if panel_surf.is_light {
                            rgba_u8(15, 23, 42, 10)
                        } else {
                            rgba_u8(255, 255, 255, 10)
                        };
                        if let Ok(br) = g.brush(bg) {
                            let rr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        g.draw_text(&app.name, D2D_RECT_F { left: rrc.left + 8.0, top: ry, right: rrc.right - 26.0, bottom: ry + 26.0 }, 11.0, 1, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.95));
                        g.draw_text("+", D2D_RECT_F { left: rrc.right - 22.0, top: ry, right: rrc.right - 4.0, bottom: ry + 26.0 }, 12.5, 2, false, false, TextAlign::Center, color_f(panel_surf.accent_text, 0.96));
                    }
                    unsafe { g.rt.PopAxisAlignedClip() };

                    // Bottom: Interactive To-Do Editor
                    let ty0 = list_bot + 14.0;
                    draw_section_hdr(g, cx0, ty0, cw, &format!("TO-DO TANGGAL {}", self.todo_date), panel_surf);
                    let in_y = ty0 + 20.0;
                    let in_rc = D2D_RECT_F { left: cx0, top: in_y, right: cx1 - 86.0, bottom: in_y + 30.0 };
                    zones.push(UiZone { rect: in_rc, action: UiAction::FocusTodoInput });
                    let in_bg = if panel_surf.is_light { rgba_u8(15, 23, 42, 14) } else { rgba_u8(255, 255, 255, 14) };
                    if let Ok(br) = g.brush(in_bg) {
                        let rr = D2D1_ROUNDED_RECT { rect: in_rc, radiusX: 8.0, radiusY: 8.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if self.todo_focused {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.88)) {
                            let rr = D2D1_ROUNDED_RECT { rect: in_rc, radiusX: 8.0, radiusY: 8.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.3, None) };
                        }
                    }
                    let txt = if self.todo_draft.is_empty() {
                        if self.todo_focused { "|".to_string() } else { "Klik di sini & ketik tugas baru (Enter)...".to_string() }
                    } else if self.todo_focused {
                        format!("{}|", self.todo_draft)
                    } else {
                        self.todo_draft.clone()
                    };
                    g.draw_text(
                        &txt,
                        D2D_RECT_F { left: in_rc.left + 10.0, top: in_rc.top, right: in_rc.right - 8.0, bottom: in_rc.bottom },
                        11.5,
                        1,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(if self.todo_draft.is_empty() { panel_surf.text_muted } else { panel_surf.text_primary }, 0.95),
                    );

                    let add_rc = D2D_RECT_F { left: cx1 - 78.0, top: in_y, right: cx1, bottom: in_y + 30.0 };
                    let za = zones.len();
                    zones.push(UiZone { rect: add_rc, action: UiAction::AddTodoSubmit });
                    draw_btn(g, add_rc, "+ Tambah", hover_idx == Some(za), true, panel_surf, theme);

                    let todos = settings.todos_by_date.get(&self.todo_date).cloned().unwrap_or_default();
                    let mut ry = in_y + 36.0;
                    for (i, item) in todos.iter().take(4).enumerate() {
                        let row_rc = D2D_RECT_F { left: cx0, top: ry, right: cx1 - 30.0, bottom: ry + 26.0 };
                        let zt = zones.len();
                        zones.push(UiZone { rect: row_rc, action: UiAction::ToggleTodoItem(i) });
                        if let Ok(br) = g.brush(if hover_idx == Some(zt) { color_f(theme.accent, 0.20) } else if panel_surf.is_light { rgba_u8(15, 23, 42, 10) } else { rgba_u8(255, 255, 255, 10) }) {
                            let rr = D2D1_ROUNDED_RECT { rect: row_rc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        let prefix = if item.done { "[v] " } else { "[ ] " };
                        g.draw_text(&format!("{prefix}{}", item.text), D2D_RECT_F { left: row_rc.left + 8.0, top: ry, right: row_rc.right - 6.0, bottom: ry + 26.0 }, 11.2, if item.done { 0 } else { 1 }, false, false, TextAlign::Left, color_f(if item.done { panel_surf.text_muted } else { panel_surf.text_primary }, 0.95));

                        let del_rc = D2D_RECT_F { left: cx1 - 24.0, top: ry + 2.0, right: cx1, bottom: ry + 24.0 };
                        let zd = zones.len();
                        zones.push(UiZone { rect: del_rc, action: UiAction::DeleteTodoItem(i) });
                        draw_btn(g, del_rc, "x", hover_idx == Some(zd), false, panel_surf, theme);
                        ry += 29.0;
                    }
                }
            }

            if let Some(until) = self.status_until {
                if Instant::now() < until && !self.status_msg.is_empty() {
                    let s_rc = D2D_RECT_F { left: cx1 - 210.0, top: hf - 42.0, right: cx1, bottom: hf - 16.0 };
                    if let Ok(br) = g.brush(color_f(theme.ok, 0.24)) {
                        let rr = D2D1_ROUNDED_RECT { rect: s_rc, radiusX: 8.0, radiusY: 8.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    g.draw_text(&self.status_msg, s_rc, 10.5, 2, false, false, TextAlign::Center, color_f(panel_surf.text_primary, 0.96));
                }
            }
        });

        self.zones = zones;
    }
}

fn desktop_profile_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(home).join("Desktop").join("vesper_profile.json"))
}

fn apply_slider_ratio(kind: SliderKind, ratio: f32, s: &mut Settings) -> SettingsSideEffect {
    match kind {
        SliderKind::GlobalOpacity => {
            s.glass_opacity = (ratio * 255.0).round().clamp(0.0, 255.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::WidgetOpacity => {
            s.widget_opacity = (ratio * 255.0).round().clamp(0.0, 255.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::GlassRadius => {
            s.glass_radius = (8.0 + ratio * 18.0).round().clamp(8.0, 26.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::DockWidth => {
            s.dock_width_percent = (50.0 + ratio * 50.0).round().clamp(50.0, 100.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::DockHeight => {
            s.dock_height_px = (44.0 + ratio * 34.0).round().clamp(44.0, 78.0) as i32;
            SettingsSideEffect::VisualOnly
        }
    }
}

fn apply_toggle(key: &str, s: &mut Settings, autostart_cached: &mut bool) -> SettingsSideEffect {
    match key {
        "glass_sheen" => { s.glass_sheen = !s.glass_sheen; SettingsSideEffect::VisualOnly }
        "ui_animations" => { s.ui_animations = !s.ui_animations; SettingsSideEffect::VisualOnly }
        "show_dock" => { s.show_dock = !s.show_dock; SettingsSideEffect::SyncAll }
        "dock_replace_win_taskbar" => { s.dock_replace_win_taskbar = !s.dock_replace_win_taskbar; SettingsSideEffect::SyncAll }
        "dock_dodge_windows" => { s.dock_dodge_windows = !s.dock_dodge_windows; SettingsSideEffect::SyncAll }
        "dock_show_running_apps" => { s.dock_show_running_apps = !s.dock_show_running_apps; SettingsSideEffect::VisualOnly }
        "dock_show_clock" => { s.dock_show_clock = !s.dock_show_clock; SettingsSideEffect::VisualOnly }
        "dock_magnification" => { s.dock_magnification = !s.dock_magnification; SettingsSideEffect::VisualOnly }
        "dock_show_media" => { s.dock_show_media = !s.dock_show_media; SettingsSideEffect::VisualOnly }
        "dock_show_weather" => { s.dock_show_weather = !s.dock_show_weather; SettingsSideEffect::VisualOnly }
        "dock_show_battery_ring" => { s.dock_show_battery_ring = !s.dock_show_battery_ring; SettingsSideEffect::VisualOnly }
        "autostart" => {
            let next = !*autostart_cached;
            if set_autostart_enabled(next) {
                *autostart_cached = next;
            }
            SettingsSideEffect::None
        }
        "show_island" => { s.show_island = !s.show_island; SettingsSideEffect::SyncAll }
        "show_menubar" => { s.show_menubar = !s.show_menubar; SettingsSideEffect::SyncAll }
        "island_show_lyrics" => { s.island_show_lyrics = !s.island_show_lyrics; SettingsSideEffect::SyncAll }
        "lyrics_animations" => { s.lyrics_animations = !s.lyrics_animations; SettingsSideEffect::VisualOnly }
        "lyrics_click_seek" => { s.lyrics_click_seek = !s.lyrics_click_seek; SettingsSideEffect::VisualOnly }
        "online_media_enrichment" => { s.online_media_enrichment = !s.online_media_enrichment; SettingsSideEffect::SyncAll }
        "detect_web_media" => { s.detect_web_media = !s.detect_web_media; SettingsSideEffect::SyncAll }
        "auto_hide_fullscreen" => { s.auto_hide_fullscreen = !s.auto_hide_fullscreen; SettingsSideEffect::SyncAll }
        "show_widgets" => { s.show_widgets = !s.show_widgets; SettingsSideEffect::SyncAll }
        "widgets_topmost" => { s.widgets_topmost = !s.widgets_topmost; SettingsSideEffect::SyncAll }
        "widgets_locked" => {
            if s.widget_layout_mode == "locked" {
                s.widget_layout_mode = "snap".to_string();
                s.widgets_locked = false;
            } else {
                s.widgets_locked = !s.widgets_locked;
            }
            SettingsSideEffect::SyncAll
        }
        "widget_clock" => { s.widget_clock = !s.widget_clock; SettingsSideEffect::SyncAll }
        "widget_weather" => { s.widget_weather = !s.widget_weather; SettingsSideEffect::SyncAll }
        "widget_system" => { s.widget_system = !s.widget_system; SettingsSideEffect::SyncAll }
        "widget_media" => { s.widget_media = !s.widget_media; SettingsSideEffect::SyncAll }
        "widget_battery" => { s.widget_battery = !s.widget_battery; SettingsSideEffect::SyncAll }
        "widget_calendar" => { s.widget_calendar = !s.widget_calendar; SettingsSideEffect::SyncAll }
        "widget_todo" => { s.widget_todo = !s.widget_todo; SettingsSideEffect::SyncAll }
        "widget_favorites" => { s.widget_favorites = !s.widget_favorites; SettingsSideEffect::SyncAll }
        "widget_search_bar" => { s.widget_search_bar = !s.widget_search_bar; SettingsSideEffect::SyncAll }
        _ => SettingsSideEffect::None,
    }
}

fn draw_section_hdr(g: &mut GfxEngine, x: f32, y: f32, w: f32, txt: &str, surf: SurfaceStyle) {
    g.draw_text(
        txt,
        D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 16.0 },
        10.5, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.90),
    );
}

fn draw_btn(g: &mut GfxEngine, rc: D2D_RECT_F, label: &str, hovered: bool, active: bool, surf: SurfaceStyle, theme: &Theme) {
    let bg = if active {
        color_f(theme.accent, if hovered { 0.98 } else { 0.88 })
    } else if hovered {
        if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 26) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 13)
    } else {
        rgba_u8(255, 255, 255, 13)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.5, radiusY: 8.5 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let fg = if active { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_primary, 0.94) };
    g.draw_text(label, rc, 11.5, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
}

#[allow(clippy::too_many_arguments)]
fn draw_slider_row(
    g: &mut GfxEngine,
    zones: &mut Vec<UiZone>,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    val_txt: &str,
    ratio: f32,
    kind: SliderKind,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    g.draw_text(label, D2D_RECT_F { left: x, top: y, right: x + w - 84.0, bottom: y + 18.0 }, 12.0, 1, false, false, TextAlign::Left, color_f(surf.text_primary, 0.94));
    g.draw_text(val_txt, D2D_RECT_F { left: x + w - 92.0, top: y, right: x + w, bottom: y + 18.0 }, 11.5, 2, true, false, TextAlign::Right, color_f(surf.accent_text, 0.96));

    let bar_l = x;
    let bar_r = x + w;
    let bar_cy = y + 27.0;
    zones.push(UiZone {
        rect: D2D_RECT_F { left: bar_l, top: bar_cy - 11.0, right: bar_r, bottom: bar_cy + 11.0 },
        action: UiAction::Slider(kind, bar_l, bar_r),
    });
    let track = if surf.is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 30) };
    if let Ok(tbr) = g.brush(track) {
        let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.5, right: bar_r, bottom: bar_cy + 3.5 }, radiusX: 3.5, radiusY: 3.5 };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    let r = ratio.clamp(0.0, 1.0);
    let fx = bar_l + (bar_r - bar_l) * r;
    if let Ok(fbr) = g.brush(color_f(theme.accent, 0.94)) {
        if r > 0.0 {
            let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.5, right: fx.max(bar_l + 4.0), bottom: bar_cy + 3.5 }, radiusX: 3.5, radiusY: 3.5 };
            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
        }
    }
    if let Ok(kbr) = g.brush(color_f(surf.text_primary, 0.98)) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: fx, y: bar_cy }, radiusX: 7.0, radiusY: 7.0 }, &kbr) };
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_toggle_row(
    g: &mut GfxEngine,
    zones: &mut Vec<UiZone>,
    hover_idx: Option<usize>,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    on: bool,
    key: &'static str,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    let rc = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 32.0 };
    let zi = zones.len();
    zones.push(UiZone { rect: rc, action: UiAction::Toggle(key) });
    let bg = if hover_idx == Some(zi) {
        if surf.is_light { rgba_u8(15, 23, 42, 18) } else { rgba_u8(255, 255, 255, 18) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 8)
    } else {
        rgba_u8(255, 255, 255, 8)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_text(label, D2D_RECT_F { left: x + 10.0, top: y, right: x + w - 50.0, bottom: y + 32.0 }, 11.8, 1, false, false, TextAlign::Left, color_f(surf.text_primary, 0.94));

    // Pill switch on right
    let sw_l = x + w - 42.0;
    let sw_t = y + 7.0;
    let sw_rc = D2D_RECT_F { left: sw_l, top: sw_t, right: sw_l + 32.0, bottom: sw_t + 18.0 };
    let sw_bg = if on {
        color_f(theme.accent, 0.92)
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 42)
    } else {
        rgba_u8(255, 255, 255, 36)
    };
    if let Ok(br) = g.brush(sw_bg) {
        let rr = D2D1_ROUNDED_RECT { rect: sw_rc, radiusX: 9.0, radiusY: 9.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let knob_x = if on { sw_l + 23.0 } else { sw_l + 9.0 };
    if let Ok(kbr) = g.brush(if on { color_f(theme.accent_on, 0.98) } else { rgba_u8(255, 255, 255, 240) }) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: sw_t + 9.0 }, radiusX: 6.5, radiusY: 6.5 }, &kbr) };
    }
}
