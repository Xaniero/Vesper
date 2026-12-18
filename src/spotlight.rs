use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ROUNDED_RECT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, SWP_NOSIZE, SW_HIDE, SW_SHOW,
};

use crate::config::{Settings, Theme};
use crate::platform::{
    open_shell_item, open_url_with_browser, primary_monitor_rect, scan_installed_apps,
    search_user_files, set_clipboard_text, FileSearchResult, InstalledApp,
};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

const SPOT_W: i32 = 620;
const SPOT_H_COMPACT: i32 = 62;
const SPOT_H_EXPANDED: i32 = 432;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightMode {
    Search,
    Apps,
    Files,
    Clipboard,
}

#[derive(Clone)]
enum ResultEntry {
    App { name: String, path: String, category: String },
    File { name: String, path: String, folder: String, is_dir: bool },
    Clip { label: String, content: String },
    Calc { #[allow(dead_code)] expr: String, value: String },
    WebSearch { query: String },
}

#[derive(Clone)]
enum SpotAction {
    SetMode(SpotlightMode),
    ClearQuery,
    Execute(ResultEntry),
}

#[derive(Clone)]
struct SpotZone {
    rect: D2D_RECT_F,
    action: SpotAction,
}

pub struct SpotlightOverlay {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub visible: bool,
    mode: SpotlightMode,
    query: String,
    apps_cache: Vec<InstalledApp>,
    apps_loaded: bool,
    files_cache: Vec<FileSearchResult>,
    files_query_cached: String,
    selected_idx: usize,
    scroll_px: f32,
    max_scroll_px: f32,
    zones: Vec<SpotZone>,
    hover_idx: Option<usize>,
    last_results: Vec<ResultEntry>,
    browser_path: String,
}

impl SpotlightOverlay {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible: false,
            mode: SpotlightMode::Search,
            query: String::new(),
            apps_cache: Vec::new(),
            apps_loaded: false,
            files_cache: Vec::new(),
            files_query_cached: String::from("\0"),
            selected_idx: 0,
            scroll_px: 0.0,
            max_scroll_px: 0.0,
            zones: Vec::new(),
            hover_idx: None,
            last_results: Vec::new(),
            browser_path: String::new(),
        }
    }

    pub fn ensure_apps_loaded(&mut self) {
        if !self.apps_loaded {
            self.apps_cache = scan_installed_apps();
            self.apps_loaded = true;
        }
    }

    pub fn open(&mut self, mode: SpotlightMode) {
        self.ensure_apps_loaded();
        self.mode = mode;
        self.query.clear();
        self.selected_idx = 0;
        self.scroll_px = 0.0;
        self.hover_idx = None;
        self.files_query_cached = String::from("\0");
        self.visible = true;
        let mon = primary_monitor_rect();
        let x = mon.left + ((mon.right - mon.left) - SPOT_W) / 2;
        let y = mon.top + ((mon.bottom - mon.top) / 5).clamp(76, 170);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn toggle(&mut self, mode: SpotlightMode) {
        if self.visible && self.mode == mode {
            self.close();
        } else {
            self.open(mode);
        }
    }

    pub fn close(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.hover_idx = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn apply_cursor(&self) {
        let cid = if self.hover_idx.is_some() { IDC_HAND } else { IDC_ARROW };
        unsafe {
            if let Ok(c) = LoadCursorW(None, cid) {
                SetCursor(c);
            }
        }
    }

    pub fn on_char(&mut self, ch: char) -> bool {
        if !self.visible {
            return false;
        }
        if ch == '\x08' {
            if !self.query.is_empty() {
                self.query.pop();
                self.selected_idx = 0;
                self.scroll_px = 0.0;
                return true;
            }
            return false;
        }
        if ch.is_control() {
            return false;
        }
        if self.query.chars().count() < 64 {
            self.query.push(ch);
            self.selected_idx = 0;
            self.scroll_px = 0.0;
            return true;
        }
        false
    }

    pub fn on_key_down(&mut self, vk: usize) -> bool {
        if !self.visible {
            return false;
        }
        match vk {
            0x1B => {
                // ESC
                if !self.query.is_empty() {
                    self.query.clear();
                    self.selected_idx = 0;
                    self.scroll_px = 0.0;
                    return true;
                }
                self.close();
                false
            }
            0x0D => {
                // ENTER
                if let Some(entry) = self.last_results.get(self.selected_idx).cloned() {
                    execute_result(&entry, &self.browser_path);
                    self.close();
                }
                false
            }
            0x26 => {
                // UP
                if self.selected_idx > 0 {
                    let step = if self.mode == SpotlightMode::Apps { 5 } else { 1 };
                    self.selected_idx = self.selected_idx.saturating_sub(step);
                    return true;
                }
                false
            }
            0x28 => {
                // DOWN
                if !self.last_results.is_empty() {
                    let step = if self.mode == SpotlightMode::Apps { 5 } else { 1 };
                    self.selected_idx = (self.selected_idx + step).min(self.last_results.len() - 1);
                    return true;
                }
                false
            }
            0x25 if self.mode == SpotlightMode::Apps => {
                // LEFT
                if self.selected_idx > 0 {
                    self.selected_idx -= 1;
                    return true;
                }
                false
            }
            0x27 if self.mode == SpotlightMode::Apps => {
                // RIGHT
                if self.selected_idx + 1 < self.last_results.len() {
                    self.selected_idx += 1;
                    return true;
                }
                false
            }
            0x09 => {
                // TAB cycles mode
                self.mode = match self.mode {
                    SpotlightMode::Search => SpotlightMode::Apps,
                    SpotlightMode::Apps => SpotlightMode::Files,
                    SpotlightMode::Files => SpotlightMode::Clipboard,
                    SpotlightMode::Clipboard => SpotlightMode::Search,
                };
                self.selected_idx = 0;
                self.scroll_px = 0.0;
                true
            }
            _ => false,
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

    pub fn on_mouse_wheel(&mut self, delta: i16) -> bool {
        if !self.visible || self.max_scroll_px <= 1.0 {
            return false;
        }
        let step = if delta > 0 { -44.0 } else { 44.0 };
        let next = (self.scroll_px + step).clamp(0.0, self.max_scroll_px);
        if (next - self.scroll_px).abs() > 0.5 {
            self.scroll_px = next;
            return true;
        }
        false
    }

    pub fn on_left_click(&mut self, x: f32, y: f32) -> bool {
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    SpotAction::SetMode(m) => {
                        self.mode = m;
                        self.selected_idx = 0;
                        self.scroll_px = 0.0;
                        self.hover_idx = None;
                        return true;
                    }
                    SpotAction::ClearQuery => {
                        self.query.clear();
                        self.selected_idx = 0;
                        self.scroll_px = 0.0;
                        return true;
                    }
                    SpotAction::Execute(entry) => {
                        execute_result(&entry, &self.browser_path);
                        self.close();
                        return false;
                    }
                }
            }
        }
        false
    }

    fn build_results(&mut self, settings: &Settings) -> Vec<ResultEntry> {
        let q = self.query.trim().to_lowercase();
        let mut out = Vec::new();

        match self.mode {
            SpotlightMode::Apps => {
                for app in &self.apps_cache {
                    if q.is_empty() || app.name.to_lowercase().contains(&q) {
                        out.push(ResultEntry::App {
                            name: app.name.clone(),
                            path: app.path.clone(),
                            category: app.category.clone(),
                        });
                    }
                }
            }
            SpotlightMode::Files => {
                if self.files_query_cached != q {
                    self.files_cache = search_user_files(&q, 24);
                    self.files_query_cached = q.clone();
                }
                for f in &self.files_cache {
                    out.push(ResultEntry::File {
                        name: f.name.clone(),
                        path: f.path.clone(),
                        folder: f.folder.clone(),
                        is_dir: f.is_dir,
                    });
                }
            }
            SpotlightMode::Clipboard => {
                for item in &settings.clipboard_items {
                    let lbl = if item.label.is_empty() { &item.content } else { &item.label };
                    if q.is_empty()
                        || lbl.to_lowercase().contains(&q)
                        || item.content.to_lowercase().contains(&q)
                    {
                        out.push(ResultEntry::Clip {
                            label: lbl.to_string(),
                            content: item.content.clone(),
                        });
                    }
                }
            }
            SpotlightMode::Search => {
                if q.is_empty() {
                    return out;
                }
                if let Some(val) = eval_simple_math(&q) {
                    out.push(ResultEntry::Calc {
                        expr: self.query.trim().to_string(),
                        value: val,
                    });
                }
                // Prefix matches first, then substring matches
                let mut prefix = Vec::new();
                let mut substr = Vec::new();
                for app in &self.apps_cache {
                    let low = app.name.to_lowercase();
                    if low.starts_with(&q) {
                        prefix.push(app);
                    } else if low.contains(&q) {
                        substr.push(app);
                    }
                }
                for app in prefix.into_iter().chain(substr).take(6) {
                    out.push(ResultEntry::App {
                        name: app.name.clone(),
                        path: app.path.clone(),
                        category: app.category.clone(),
                    });
                }
                if self.files_query_cached != q {
                    self.files_cache = search_user_files(&q, 5);
                    self.files_query_cached = q.clone();
                }
                for f in self.files_cache.iter().take(4) {
                    out.push(ResultEntry::File {
                        name: f.name.clone(),
                        path: f.path.clone(),
                        folder: f.folder.clone(),
                        is_dir: f.is_dir,
                    });
                }
                out.push(ResultEntry::WebSearch {
                    query: self.query.trim().to_string(),
                });
            }
        }
        out
    }

    pub fn render(&mut self, gfx: &mut GfxEngine, settings: &Settings, theme: &Theme) {
        if !self.visible {
            return;
        }
        self.browser_path = settings.preferred_browser_path.clone();
        self.ensure_apps_loaded();
        let results = self.build_results(settings);
        self.last_results = results.clone();
        if !results.is_empty() && self.selected_idx >= results.len() {
            self.selected_idx = results.len() - 1;
        }

        let expanded = self.mode != SpotlightMode::Search || !self.query.trim().is_empty();
        let win_h = if expanded { SPOT_H_EXPANDED } else { SPOT_H_COMPACT };
        let mon = primary_monitor_rect();
        let win_x = mon.left + ((mon.right - mon.left) - SPOT_W) / 2;
        let win_y = mon.top + ((mon.bottom - mon.top) / 5).clamp(76, 170);

        let wf = SPOT_W as f32;
        let hf = win_h as f32;
        let mode = self.mode;
        let query = self.query.clone();
        let sel_idx = self.selected_idx;
        let hover_idx = self.hover_idx;

        let body_top = 66.0f32;
        let body_bot = hf - 14.0;
        let view_h = (body_bot - body_top).max(40.0);
        let content_h = if mode == SpotlightMode::Apps {
            let rows = (results.len() + 4) / 5;
            (rows as f32) * 86.0 + 10.0
        } else {
            (results.len() as f32) * 44.0 + 8.0
        };
        self.max_scroll_px = if expanded { (content_h - view_h).max(0.0) } else { 0.0 };
        self.scroll_px = self.scroll_px.clamp(0.0, self.max_scroll_px);
        let scroll_px = self.scroll_px;
        let max_scroll = self.max_scroll_px;

        let mut zones: Vec<SpotZone> = Vec::new();

        self.surface.present(gfx, self.hwnd, win_x, win_y, SPOT_W, win_h, |g| {
            let surf = theme.dock;
            g.draw_liquid_glass_panel(
                D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 },
                if expanded { 20.0 } else { 26.0 },
                surf,
                theme.accent,
                theme.glass_sheen,
                20,
                false,
            );

            // === TOP SEARCH INPUT BAR ===
            g.draw_glyph("search", 26.0, 31.0, 15.0, color_f(surf.accent_text, 0.96));

            // 4 Mode buttons on the right (matching abra. Spotlight bar)
            let mode_specs = [
                (SpotlightMode::Search, "Cari"),
                (SpotlightMode::Apps, "Aplikasi"),
                (SpotlightMode::Files, "File"),
                (SpotlightMode::Clipboard, "Klip"),
            ];
            let mut mx = wf - 14.0;
            let mut mode_rects = Vec::new();
            for (m, lbl) in mode_specs.iter().rev() {
                let mw = match m {
                    SpotlightMode::Apps => 60.0,
                    _ => 46.0,
                };
                let rc = D2D_RECT_F { left: mx - mw, top: 16.0, right: mx, bottom: 46.0 };
                mode_rects.push((*m, *lbl, rc));
                mx -= mw + 5.0;
            }
            for (m, lbl, rc) in mode_rects {
                let zi = zones.len();
                zones.push(SpotZone { rect: rc, action: SpotAction::SetMode(m) });
                let active = mode == m;
                let hov = hover_idx == Some(zi);
                let bg = if active {
                    color_f(theme.accent, 0.90)
                } else if hov {
                    if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 22) }
                } else if surf.is_light {
                    rgba_u8(15, 23, 42, 11)
                } else {
                    rgba_u8(255, 255, 255, 11)
                };
                if let Ok(br) = g.brush(bg) {
                    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 12.0, radiusY: 12.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                let fg = if active { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_secondary, 0.94) };
                g.draw_text(lbl, rc, 10.8, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
            }

            let mut text_r = mx - 6.0;
            if !query.is_empty() {
                let clr_rc = D2D_RECT_F { left: text_r - 22.0, top: 20.0, right: text_r, bottom: 42.0 };
                let zc = zones.len();
                zones.push(SpotZone { rect: clr_rc, action: SpotAction::ClearQuery });
                if hover_idx == Some(zc) {
                    if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 22) }) {
                        let rr = D2D1_ROUNDED_RECT { rect: clr_rc, radiusX: 11.0, radiusY: 11.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                }
                g.draw_glyph("close", (clr_rc.left + clr_rc.right) * 0.5, 31.0, 9.5, color_f(surf.text_secondary, 0.92));
                text_r = clr_rc.left - 6.0;
            }

            let placeholder = match mode {
                SpotlightMode::Search => "Spotlight Search  (ketik nama aplikasi, file, atau hitungan...)",
                SpotlightMode::Apps => "Cari semua aplikasi terpasang...",
                SpotlightMode::Files => "Cari file di Desktop, Documents, Downloads...",
                SpotlightMode::Clipboard => "Filter riwayat Clipboard Shelf...",
            };
            let display_txt = if query.is_empty() {
                placeholder.to_string()
            } else {
                format!("{query}|")
            };
            let display_col = if query.is_empty() {
                color_f(surf.text_secondary, 0.72)
            } else {
                color_f(surf.text_primary, 0.98)
            };
            g.draw_text(
                &display_txt,
                D2D_RECT_F { left: 46.0, top: 10.0, right: text_r, bottom: 52.0 },
                if query.is_empty() { 13.0 } else { 15.0 },
                if query.is_empty() { 0 } else { 1 },
                false,
                false,
                TextAlign::Left,
                display_col,
            );

            if !expanded {
                return;
            }

            // Divider line under search bar
            if let Ok(dbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 24) } else { rgba_u8(255, 255, 255, 24) }) {
                unsafe {
                    g.rt.DrawLine(D2D_POINT_2F { x: 16.0, y: 60.0 }, D2D_POINT_2F { x: wf - 16.0, y: 60.0 }, &dbr, 1.0, None);
                }
            }

            let clip_rc = D2D_RECT_F { left: 10.0, top: body_top, right: wf - 10.0, bottom: body_bot };
            unsafe { g.rt.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };

            if results.is_empty() {
                let empty_msg = match mode {
                    SpotlightMode::Clipboard => "Clipboard Shelf masih kosong. Simpan teks dari Dynamic Island.",
                    SpotlightMode::Files => "Tidak ada file cocok di Desktop / Documents / Downloads.",
                    _ => "Tidak ada hasil yang cocok.",
                };
                g.draw_text(
                    empty_msg,
                    D2D_RECT_F { left: 24.0, top: body_top + 40.0, right: wf - 24.0, bottom: body_top + 80.0 },
                    12.5,
                    0,
                    false,
                    false,
                    TextAlign::Center,
                    color_f(surf.text_secondary, 0.78),
                );
            } else if mode == SpotlightMode::Apps {
                // 5-column macOS Tahoe Applications Launchpad Grid
                let cols = 5usize;
                let pad_x = 16.0f32;
                let gap = 8.0f32;
                let cell_w = ((wf - pad_x * 2.0 - gap * ((cols - 1) as f32)) / (cols as f32)).floor();
                let cell_h = 78.0f32;

                for (i, entry) in results.iter().enumerate() {
                    let col = i % cols;
                    let row = i / cols;
                    let cx = pad_x + (col as f32) * (cell_w + gap);
                    let cy = body_top + 4.0 + (row as f32) * (cell_h + 8.0) - scroll_px;
                    if cy + cell_h < body_top || cy > body_bot {
                        continue;
                    }
                    let rc = D2D_RECT_F { left: cx, top: cy, right: cx + cell_w, bottom: cy + cell_h };
                    let hit_rc = D2D_RECT_F {
                        left: rc.left,
                        top: rc.top.max(body_top),
                        right: rc.right,
                        bottom: rc.bottom.min(body_bot),
                    };
                    let zi = zones.len();
                    zones.push(SpotZone { rect: hit_rc, action: SpotAction::Execute(entry.clone()) });
                    let active = hover_idx == Some(zi) || sel_idx == i;
                    let bg = if active {
                        color_f(theme.accent, 0.24)
                    } else if surf.is_light {
                        rgba_u8(15, 23, 42, 10)
                    } else {
                        rgba_u8(255, 255, 255, 10)
                    };
                    if let Ok(br) = g.brush(bg) {
                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 12.0, radiusY: 12.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if active {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.72)) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 12.0, radiusY: 12.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
                        }
                    }
                    if let ResultEntry::App { name, path, .. } = entry {
                        let ico_sz = 34.0f32;
                        let ico_rc = D2D_RECT_F {
                            left: cx + (cell_w - ico_sz) * 0.5,
                            top: cy + 10.0,
                            right: cx + (cell_w + ico_sz) * 0.5,
                            bottom: cy + 10.0 + ico_sz,
                        };
                        if let Some(bmp) = g.exe_icon_bitmap(path) {
                            g.draw_bitmap(&bmp, ico_rc);
                        } else {
                            let ch = name.chars().next().unwrap_or('A').to_uppercase().to_string();
                            g.draw_text(&ch, ico_rc, 16.0, 2, false, false, TextAlign::Center, color_f(surf.accent_text, 0.96));
                        }
                        g.draw_text(
                            name,
                            D2D_RECT_F { left: cx + 4.0, top: cy + 48.0, right: cx + cell_w - 4.0, bottom: cy + cell_h - 4.0 },
                            10.5,
                            1,
                            false,
                            false,
                            TextAlign::Center,
                            color_f(surf.text_primary, 0.96),
                        );
                    }
                }
            } else {
                // List view (Search / Files / Clipboard)
                for (i, entry) in results.iter().enumerate() {
                    let ry = body_top + 4.0 + (i as f32) * 44.0 - scroll_px;
                    if ry + 40.0 < body_top || ry > body_bot {
                        continue;
                    }
                    let rc = D2D_RECT_F { left: 16.0, top: ry, right: wf - 18.0, bottom: ry + 40.0 };
                    let hit_rc = D2D_RECT_F {
                        left: rc.left,
                        top: rc.top.max(body_top),
                        right: rc.right,
                        bottom: rc.bottom.min(body_bot),
                    };
                    let zi = zones.len();
                    zones.push(SpotZone { rect: hit_rc, action: SpotAction::Execute(entry.clone()) });
                    let active = hover_idx == Some(zi) || sel_idx == i;
                    let bg = if active {
                        color_f(theme.accent, 0.24)
                    } else if surf.is_light {
                        rgba_u8(15, 23, 42, 8)
                    } else {
                        rgba_u8(255, 255, 255, 8)
                    };
                    if let Ok(br) = g.brush(bg) {
                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if active {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.68)) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
                        }
                    }

                    let ico_rc = D2D_RECT_F { left: rc.left + 9.0, top: ry + 7.0, right: rc.left + 35.0, bottom: ry + 33.0 };
                    let (title, badge) = match entry {
                        ResultEntry::App { name, path, category } => {
                            if let Some(bmp) = g.exe_icon_bitmap(path) {
                                g.draw_bitmap(&bmp, ico_rc);
                            } else {
                                g.draw_glyph("vesper", rc.left + 22.0, ry + 20.0, 14.0, color_f(surf.accent_text, 0.95));
                            }
                            (name.as_str(), category.as_str())
                        }
                        ResultEntry::File { name, folder, is_dir, .. } => {
                            g.draw_glyph(
                                if *is_dir { "folder" } else { "clipboard" },
                                rc.left + 22.0,
                                ry + 20.0,
                                14.0,
                                color_f(surf.accent_text, 0.95),
                            );
                            (name.as_str(), folder.as_str())
                        }
                        ResultEntry::Clip { label, .. } => {
                            g.draw_glyph("clipboard", rc.left + 22.0, ry + 20.0, 14.0, color_f(surf.accent_text, 0.95));
                            (label.as_str(), "Salin")
                        }
                        ResultEntry::Calc { value, .. } => {
                            g.draw_glyph("vesper", rc.left + 22.0, ry + 20.0, 14.0, color_f(theme.ok, 0.96));
                            (value.as_str(), "Hasil (Enter = Salin)")
                        }
                        ResultEntry::WebSearch { query } => {
                            g.draw_glyph("search", rc.left + 22.0, ry + 20.0, 14.0, color_f(surf.accent_text, 0.95));
                            (query.as_str(), "Cari di Web")
                        }
                    };
                    g.draw_text(
                        title,
                        D2D_RECT_F { left: rc.left + 44.0, top: ry + 2.0, right: rc.right - 130.0, bottom: ry + 38.0 },
                        12.5,
                        1,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_primary, 0.96),
                    );
                    g.draw_text(
                        badge,
                        D2D_RECT_F { left: rc.right - 128.0, top: ry + 2.0, right: rc.right - 12.0, bottom: ry + 38.0 },
                        10.5,
                        1,
                        false,
                        false,
                        TextAlign::Right,
                        color_f(surf.text_secondary, 0.85),
                    );
                }
            }

            if max_scroll > 4.0 {
                let thumb_h = (view_h * (view_h / content_h).clamp(0.16, 0.72)).max(22.0);
                let thumb_y = body_top + (view_h - thumb_h) * (scroll_px / max_scroll).clamp(0.0, 1.0);
                let s_col = if surf.is_light { rgba_u8(15, 23, 42, 60) } else { rgba_u8(255, 255, 255, 60) };
                if let Ok(sbr) = g.brush(s_col) {
                    let sb = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: wf - 8.0, top: thumb_y, right: wf - 5.0, bottom: thumb_y + thumb_h },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    };
                    unsafe { g.rt.FillRoundedRectangle(&sb, &sbr) };
                }
            }

            unsafe { g.rt.PopAxisAlignedClip() };
        });

        self.zones = zones;
    }
}

fn execute_result(entry: &ResultEntry, browser_path: &str) {
    match entry {
        ResultEntry::App { path, .. } | ResultEntry::File { path, .. } => {
            let _ = open_shell_item(path);
        }
        ResultEntry::Clip { content, .. } => {
            let _ = set_clipboard_text(content);
        }
        ResultEntry::Calc { value, .. } => {
            let _ = set_clipboard_text(value);
        }
        ResultEntry::WebSearch { query } => {
            let encoded = query.replace(' ', "+");
            let url = format!("https://www.google.com/search?q={encoded}");
            let _ = open_url_with_browser(&url, browser_path);
        }
    }
}

fn eval_simple_math(expr: &str) -> Option<String> {
    let clean: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() < 3 {
        return None;
    }
    for (op_idx, op) in ['+', '-', '*', '/'].into_iter().enumerate() {
        if let Some(pos) = clean[1..].find(op).map(|i| i + 1) {
            let lhs: f64 = clean[..pos].parse().ok()?;
            let rhs: f64 = clean[pos + 1..].parse().ok()?;
            let val = match op_idx {
                0 => lhs + rhs,
                1 => lhs - rhs,
                2 => lhs * rhs,
                _ => {
                    if rhs.abs() < 1e-12 {
                        return None;
                    }
                    lhs / rhs
                }
            };
            if !val.is_finite() {
                return None;
            }
            if (val - val.round()).abs() < 1e-9 {
                return Some(format!("= {}", val.round() as i64));
            }
            return Some(format!("= {:.4}", val).trim_end_matches('0').trim_end_matches('.').to_string());
        }
    }
    None
}
