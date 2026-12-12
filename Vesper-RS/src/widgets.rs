use std::collections::HashMap;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetWindowPos, ShowWindow, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    IDC_SIZENWSE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::config::{Rgb, Settings, SurfaceStyle, Theme};
use crate::media::{format_duration, MediaController, MediaSnapshot};
use crate::platform::{
    cursor_pos, days_in_month, first_weekday_monday_based, indonesian_day_name,
    indonesian_month_full, indonesian_month_short, launch_local_exe, local_datetime,
    open_url_default, primary_monitor_rect, set_window_desktop_z, toggle_or_focus_window,
    OpenWindow, SystemSnapshot,
};
use crate::render::{color_f, rgba_u8, DecodedImage, GfxEngine, LayeredSurface, TextAlign};
use crate::weather::{WeatherService, WeatherSnapshot};

const RESIZE_GRIP_PX: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    Clock,
    Weather,
    System,
    Media,
    Battery,
    Calendar,
    Favorites,
    SearchBar,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 8] = [
        WidgetKind::Clock,
        WidgetKind::Weather,
        WidgetKind::System,
        WidgetKind::Media,
        WidgetKind::Battery,
        WidgetKind::Calendar,
        WidgetKind::Favorites,
        WidgetKind::SearchBar,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Weather => "weather",
            Self::System => "system",
            Self::Media => "media",
            Self::Battery => "battery",
            Self::Calendar => "calendar",
            Self::Favorites => "favorites",
            Self::SearchBar => "searchbar",
        }
    }

    pub fn default_size(self) -> (i32, i32) {
        match self {
            Self::Clock => (286, 102),
            Self::Weather => (286, 86),
            Self::System => (286, 134),
            Self::Media => (190, 114),
            Self::Battery => (88, 114),
            Self::Calendar => (316, 412),
            Self::Favorites => (204, 198),
            Self::SearchBar => (368, 92),
        }
    }

    pub fn min_size(self) -> (i32, i32) {
        match self {
            Self::Clock => (220, 88),
            Self::Weather => (210, 74),
            Self::System => (236, 116),
            Self::Media => (176, 106),
            Self::Battery => (82, 98),
            Self::Calendar => (264, 276),
            Self::Favorites => (176, 138),
            Self::SearchBar => (264, 82),
        }
    }

    pub fn max_size(self) -> (i32, i32) {
        match self {
            Self::Clock => (440, 170),
            Self::Weather => (420, 150),
            Self::System => (480, 220),
            Self::Media => (380, 180),
            Self::Battery => (180, 180),
            Self::Calendar => (480, 660),
            Self::Favorites => (360, 340),
            Self::SearchBar => (560, 132),
        }
    }

    pub fn enabled(self, s: &Settings) -> bool {
        if !s.show_widgets {
            return false;
        }
        match self {
            Self::Clock => s.widget_clock,
            Self::Weather => s.widget_weather && s.weather_enabled,
            Self::System => s.widget_system,
            Self::Media => s.widget_media,
            Self::Battery => s.widget_battery,
            Self::Calendar => s.widget_calendar || s.widget_todo,
            Self::Favorites => s.widget_favorites,
            Self::SearchBar => s.widget_search_bar,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetExternalEvent {
    None,
    OpenTodoEditor(String),
    OpenSpotlight,
}

#[derive(Clone)]
enum WidgetAction {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaJump,
    WeatherRefresh,
    LaunchFav(usize),
    CalPrevMonth,
    CalNextMonth,
    CalGoToday,
    CalSelectDay(u32),
    ToggleTodo(String, usize),
    DeleteTodo(String, usize),
    AddTodo(String),
    OpenSearch,
}

#[derive(Clone)]
struct WidgetZone {
    rect: D2D_RECT_F,
    action: WidgetAction,
}

struct WidgetTile {
    kind: WidgetKind,
    hwnd: HWND,
    surface: LayeredSurface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    visible: bool,
    zones: Vec<WidgetZone>,
    hover_idx: Option<usize>,
    hover_resize: bool,
}

impl WidgetTile {
    fn scale_factor(&self) -> f32 {
        let (dw, dh) = self.kind.default_size();
        let sx = (self.w as f32) / (dw.max(1) as f32);
        let sy = (self.h as f32) / (dh.max(1) as f32);
        let sc = if sx >= 1.0 && sy >= 1.0 {
            sx * 0.45 + sy * 0.55
        } else {
            sx.min(sy)
        };
        sc.clamp(0.84, 1.85)
    }

    fn in_resize_corner(&self, x: f32, y: f32) -> bool {
        x >= (self.w as f32) - RESIZE_GRIP_PX && y >= (self.h as f32) - RESIZE_GRIP_PX
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Move,
    Resize,
}

struct DragState {
    kind: WidgetKind,
    mode: DragMode,
    start_cursor_x: i32,
    start_cursor_y: i32,
    orig_x: i32,
    orig_y: i32,
    orig_w: i32,
    orig_h: i32,
    changed: bool,
}

pub struct WidgetManager {
    tiles: Vec<WidgetTile>,
    hwnd_map: HashMap<isize, usize>,
    drag: Option<DragState>,
    cover_key: String,
    cover_img: Option<DecodedImage>,
    cal_year: i32,
    cal_month: u32,
    selected_date: String,
}

fn can_edit(settings: &Settings) -> bool {
    settings.widget_layout_mode != "locked" && !settings.widgets_locked
}

impl WidgetManager {
    pub fn new<F>(settings: &Settings, mut create_hwnd: F) -> Self
    where
        F: FnMut(&str) -> Option<HWND>,
    {
        let dt = local_datetime();
        let mut tiles = Vec::new();
        let mut hwnd_map = HashMap::new();
        let defaults = default_positions();

        for kind in WidgetKind::ALL {
            let Some(hwnd) = create_hwnd(&format!("Vesper-RS Widget {}", kind.id())) else {
                continue;
            };
            let (dw, dh) = kind.default_size();
            let (min_w, min_h) = kind.min_size();
            let (max_w, max_h) = kind.max_size();
            let (dx, dy) = *defaults.get(&kind).unwrap_or(&(24, 56));
            let (x, y, w, h) = match settings.widget_rect(kind.id()) {
                Some((sx, sy, sw, sh)) => (
                    sx,
                    sy,
                    sw.unwrap_or(dw).clamp(min_w, max_w),
                    sh.unwrap_or(dh).clamp(min_h, max_h),
                ),
                None => (dx, dy, dw, dh),
            };
            let (cx, cy) = clamp_to_monitor(x, y, w, h, settings.dock_height_px);
            let idx = tiles.len();
            hwnd_map.insert(hwnd.0 as isize, idx);
            tiles.push(WidgetTile {
                kind,
                hwnd,
                surface: LayeredSurface::new(),
                x: cx,
                y: cy,
                w,
                h,
                visible: false,
                zones: Vec::new(),
                hover_idx: None,
                hover_resize: false,
            });
        }

        let mut mgr = Self {
            tiles,
            hwnd_map,
            drag: None,
            cover_key: String::new(),
            cover_img: None,
            cal_year: dt.year,
            cal_month: dt.month,
            selected_date: format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day),
        };
        mgr.sync_visibility(settings, false);
        mgr
    }

    pub fn owns_hwnd(&self, hwnd: HWND) -> bool {
        self.hwnd_map.contains_key(&(hwnd.0 as isize))
    }

    pub fn kind_of(&self, hwnd: HWND) -> Option<WidgetKind> {
        self.hwnd_map.get(&(hwnd.0 as isize)).map(|&i| self.tiles[i].kind)
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn reset_tile_size(&mut self, kind: WidgetKind, settings: &mut Settings) {
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.kind == kind) {
            let (dw, dh) = kind.default_size();
            tile.w = dw;
            tile.h = dh;
            let (cx, cy) = clamp_to_monitor(tile.x, tile.y, tile.w, tile.h, settings.dock_height_px);
            tile.x = cx;
            tile.y = cy;
            settings.set_widget_rect(kind.id(), tile.x, tile.y, tile.w, tile.h);
            settings.save();
        }
    }

    pub fn reset_all_layouts(&mut self, settings: &mut Settings) {
        let defaults = default_positions();
        settings.widget_layouts.clear();
        for tile in &mut self.tiles {
            let (dw, dh) = tile.kind.default_size();
            let (dx, dy) = *defaults.get(&tile.kind).unwrap_or(&(24, 56));
            let (cx, cy) = clamp_to_monitor(dx, dy, dw, dh, settings.dock_height_px);
            tile.x = cx;
            tile.y = cy;
            tile.w = dw;
            tile.h = dh;
            settings.set_widget_rect(tile.kind.id(), cx, cy, dw, dh);
        }
        settings.save();
    }

    pub fn hide_tile(&mut self, kind: WidgetKind, settings: &mut Settings) {
        match kind {
            WidgetKind::Clock => settings.widget_clock = false,
            WidgetKind::Weather => settings.widget_weather = false,
            WidgetKind::System => settings.widget_system = false,
            WidgetKind::Media => settings.widget_media = false,
            WidgetKind::Battery => settings.widget_battery = false,
            WidgetKind::Calendar => {
                settings.widget_calendar = false;
                settings.widget_todo = false;
            }
            WidgetKind::Favorites => settings.widget_favorites = false,
            WidgetKind::SearchBar => settings.widget_search_bar = false,
        }
        settings.save();
    }

    pub fn reload_positions(&mut self, settings: &Settings) {
        let defaults = default_positions();
        for tile in &mut self.tiles {
            let (dw, dh) = tile.kind.default_size();
            let (min_w, min_h) = tile.kind.min_size();
            let (max_w, max_h) = tile.kind.max_size();
            let (dx, dy) = *defaults.get(&tile.kind).unwrap_or(&(24, 56));
            let (x, y, w, h) = match settings.widget_rect(tile.kind.id()) {
                Some((sx, sy, sw, sh)) => (
                    sx,
                    sy,
                    sw.unwrap_or(dw).clamp(min_w, max_w),
                    sh.unwrap_or(dh).clamp(min_h, max_h),
                ),
                None => (dx, dy, dw, dh),
            };
            let (cx, cy) = clamp_to_monitor(x, y, w, h, settings.dock_height_px);
            tile.x = cx;
            tile.y = cy;
            tile.w = w;
            tile.h = h;
        }
    }

    pub fn sync_visibility(&mut self, settings: &Settings, suppressed_full: bool) {
        if self.drag.is_some() {
            return;
        }
        for tile in &mut self.tiles {
            let want = !suppressed_full && tile.kind.enabled(settings);
            if want != tile.visible {
                tile.visible = want;
                unsafe {
                    let _ = ShowWindow(tile.hwnd, if want { SW_SHOWNOACTIVATE } else { SW_HIDE });
                }
            }
            if want {
                set_window_desktop_z(tile.hwnd, settings.widgets_topmost);
            }
        }
    }

    pub fn apply_cursor(&self, hwnd: HWND, settings: &Settings) -> bool {
        let Some(&idx) = self.hwnd_map.get(&(hwnd.0 as isize)) else {
            return false;
        };
        let tile = &self.tiles[idx];
        let cursor_id = if let Some(d) = &self.drag {
            if d.mode == DragMode::Resize { IDC_SIZENWSE } else { IDC_SIZEALL }
        } else if can_edit(settings) && tile.hover_resize {
            IDC_SIZENWSE
        } else if tile.hover_idx.is_some() {
            IDC_HAND
        } else if can_edit(settings) {
            IDC_SIZEALL
        } else {
            IDC_ARROW
        };
        unsafe {
            if let Ok(cur) = LoadCursorW(None, cursor_id) {
                SetCursor(cur);
            }
        }
        true
    }

    pub fn on_mouse_move(
        &mut self,
        hwnd: HWND,
        x: f32,
        y: f32,
        settings: &Settings,
    ) -> Option<WidgetKind> {
        if let Some(drag) = &mut self.drag {
            let cur = cursor_pos();
            let dx = cur.x - drag.start_cursor_x;
            let dy = cur.y - drag.start_cursor_y;
            if dx.abs() > 2 || dy.abs() > 2 {
                drag.changed = true;
            }
            let kind = drag.kind;
            let mode = drag.mode;
            let (orig_x, orig_y, orig_w, orig_h) = (drag.orig_x, drag.orig_y, drag.orig_w, drag.orig_h);

            // Collect neighbor rects for magnetic snap
            let neighbors: Vec<(i32, i32, i32, i32)> = self
                .tiles
                .iter()
                .filter(|t| t.visible && t.kind != kind)
                .map(|t| (t.x, t.y, t.w, t.h))
                .collect();

            if let Some(tile) = self.tiles.iter_mut().find(|t| t.kind == kind) {
                match mode {
                    DragMode::Move => {
                        let (mut nx, mut ny) = clamp_to_monitor(
                            orig_x + dx,
                            orig_y + dy,
                            tile.w,
                            tile.h,
                            settings.dock_height_px,
                        );
                        if settings.widget_layout_mode == "snap" {
                            (nx, ny) = magnetic_snap_pos(nx, ny, tile.w, tile.h, &neighbors);
                            (nx, ny) = clamp_to_monitor(nx, ny, tile.w, tile.h, settings.dock_height_px);
                        }
                        if nx != tile.x || ny != tile.y {
                            tile.x = nx;
                            tile.y = ny;
                            // Hardware instant move — zero bitmap redraw lag!
                            unsafe {
                                let _ = SetWindowPos(
                                    tile.hwnd,
                                    HWND::default(),
                                    nx,
                                    ny,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                            }
                        }
                        return None;
                    }
                    DragMode::Resize => {
                        let (min_w, min_h) = kind.min_size();
                        let (max_w, max_h) = kind.max_size();
                        let mut nw = (orig_w + dx).clamp(min_w, max_w);
                        let mut nh = (orig_h + dy).clamp(min_h, max_h);
                        if settings.widget_layout_mode == "snap" {
                            nw = ((nw + 4) / 8) * 8;
                            nh = ((nh + 4) / 8) * 8;
                            nw = nw.clamp(min_w, max_w);
                            nh = nh.clamp(min_h, max_h);
                        }
                        if nw != tile.w || nh != tile.h {
                            tile.w = nw;
                            tile.h = nh;
                            return Some(kind);
                        }
                        return None;
                    }
                }
            }
            return None;
        }

        let idx = *self.hwnd_map.get(&(hwnd.0 as isize))?;
        let tile = &mut self.tiles[idx];
        let in_resize = can_edit(settings) && tile.in_resize_corner(x, y);
        let mut hit = None;
        if !in_resize {
            for (i, z) in tile.zones.iter().enumerate() {
                if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                    hit = Some(i);
                    break;
                }
            }
        }
        let dirty = hit != tile.hover_idx || in_resize != tile.hover_resize;
        let kind = tile.kind;
        tile.hover_idx = hit;
        tile.hover_resize = in_resize;
        self.apply_cursor(hwnd, settings);
        if dirty { Some(kind) } else { None }
    }

    pub fn on_mouse_leave(&mut self, hwnd: HWND) -> Option<WidgetKind> {
        let idx = *self.hwnd_map.get(&(hwnd.0 as isize))?;
        let tile = &mut self.tiles[idx];
        if tile.hover_idx.is_some() || tile.hover_resize {
            tile.hover_idx = None;
            tile.hover_resize = false;
            return Some(tile.kind);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_left_down(
        &mut self,
        hwnd: HWND,
        x: f32,
        y: f32,
        settings: &mut Settings,
        media: &MediaSnapshot,
        media_ctrl: &MediaController,
        weather_svc: &WeatherService,
        open_wins: &[OpenWindow],
    ) -> (Option<WidgetKind>, bool, WidgetExternalEvent) {
        let Some(&idx) = self.hwnd_map.get(&(hwnd.0 as isize)) else {
            return (None, false, WidgetExternalEvent::None);
        };

        if can_edit(settings) && self.tiles[idx].in_resize_corner(x, y) {
            let tile = &self.tiles[idx];
            let cur = cursor_pos();
            self.drag = Some(DragState {
                kind: tile.kind,
                mode: DragMode::Resize,
                start_cursor_x: cur.x,
                start_cursor_y: cur.y,
                orig_x: tile.x,
                orig_y: tile.y,
                orig_w: tile.w,
                orig_h: tile.h,
                changed: false,
            });
            unsafe {
                let _ = SetCapture(tile.hwnd);
            }
            self.apply_cursor(hwnd, settings);
            return (None, false, WidgetExternalEvent::None);
        }

        let action = self.tiles[idx]
            .zones
            .iter()
            .find(|z| x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom)
            .map(|z| z.action.clone());

        if let Some(act) = action {
            let kind = self.tiles[idx].kind;
            let mut ext = WidgetExternalEvent::None;
            match act {
                WidgetAction::MediaPrev => media_ctrl.prev_track(),
                WidgetAction::MediaPlayPause => media_ctrl.toggle_play_pause(),
                WidgetAction::MediaNext => media_ctrl.next_track(),
                WidgetAction::MediaJump => {
                    if let Some(sel) = &media.selected {
                        if sel.hwnd != 0 {
                            toggle_or_focus_window(sel.hwnd);
                            return (Some(kind), false, WidgetExternalEvent::None);
                        }
                    }
                    if !settings.music_player_path.trim().is_empty() {
                        let _ = launch_local_exe(&settings.music_player_path, "");
                    }
                }
                WidgetAction::WeatherRefresh => weather_svc.refresh_now(),
                WidgetAction::LaunchFav(fi) => {
                    if let Some(app) = settings.favorite_apps.get(fi) {
                        if !app.url.trim().is_empty() {
                            let _ = open_url_default(&app.url);
                        } else if !app.path.trim().is_empty() {
                            if let Some(stem) = Path::new(&app.path).file_stem().and_then(|s| s.to_str()) {
                                let low = stem.to_lowercase();
                                if let Some(w) = open_wins.iter().find(|w| w.proc_name.to_lowercase() == low) {
                                    toggle_or_focus_window(w.hwnd);
                                    return (Some(kind), false, WidgetExternalEvent::None);
                                }
                            }
                            let _ = launch_local_exe(&app.path, &app.args);
                        }
                    }
                }
                WidgetAction::CalPrevMonth => {
                    if self.cal_month == 1 {
                        self.cal_month = 12;
                        self.cal_year -= 1;
                    } else {
                        self.cal_month -= 1;
                    }
                }
                WidgetAction::CalNextMonth => {
                    if self.cal_month == 12 {
                        self.cal_month = 1;
                        self.cal_year += 1;
                    } else {
                        self.cal_month += 1;
                    }
                }
                WidgetAction::CalGoToday => {
                    let dt = local_datetime();
                    self.cal_year = dt.year;
                    self.cal_month = dt.month;
                    self.selected_date = format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
                }
                WidgetAction::CalSelectDay(d) => {
                    self.selected_date = format!("{:04}-{:02}-{:02}", self.cal_year, self.cal_month, d);
                }
                WidgetAction::ToggleTodo(date_key, item_idx) => {
                    if let Some(list) = settings.todos_by_date.get_mut(&date_key) {
                        if let Some(item) = list.get_mut(item_idx) {
                            item.done = !item.done;
                            settings.save();
                        }
                    }
                }
                WidgetAction::DeleteTodo(date_key, item_idx) => {
                    if let Some(list) = settings.todos_by_date.get_mut(&date_key) {
                        if item_idx < list.len() {
                            list.remove(item_idx);
                            settings.save();
                        }
                    }
                }
                WidgetAction::AddTodo(date_key) => {
                    ext = WidgetExternalEvent::OpenTodoEditor(date_key);
                }
                WidgetAction::OpenSearch => {
                    ext = WidgetExternalEvent::OpenSpotlight;
                }
            }
            return (Some(kind), false, ext);
        }

        if can_edit(settings) {
            let tile = &self.tiles[idx];
            let cur = cursor_pos();
            self.drag = Some(DragState {
                kind: tile.kind,
                mode: DragMode::Move,
                start_cursor_x: cur.x,
                start_cursor_y: cur.y,
                orig_x: tile.x,
                orig_y: tile.y,
                orig_w: tile.w,
                orig_h: tile.h,
                changed: false,
            });
            unsafe {
                let _ = SetCapture(tile.hwnd);
            }
            self.apply_cursor(hwnd, settings);
        }
        (None, false, WidgetExternalEvent::None)
    }

    pub fn on_left_up(&mut self, settings: &mut Settings) -> Option<WidgetKind> {
        let drag = self.drag.take()?;
        unsafe {
            let _ = ReleaseCapture();
        }
        if !drag.changed {
            return None;
        }
        let neighbors: Vec<(i32, i32, i32, i32)> = self
            .tiles
            .iter()
            .filter(|t| t.visible && t.kind != drag.kind)
            .map(|t| (t.x, t.y, t.w, t.h))
            .collect();
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.kind == drag.kind) {
            if settings.widget_layout_mode == "snap" {
                let (sx, sy) = magnetic_snap_pos(tile.x, tile.y, tile.w, tile.h, &neighbors);
                tile.x = ((sx + 4) / 8) * 8;
                tile.y = ((sy + 4) / 8) * 8;
            }
            let (cx, cy) = clamp_to_monitor(tile.x, tile.y, tile.w, tile.h, settings.dock_height_px);
            tile.x = cx;
            tile.y = cy;
            settings.set_widget_rect(tile.kind.id(), tile.x, tile.y, tile.w, tile.h);
            settings.save();
            return Some(tile.kind);
        }
        None
    }

    pub fn render_all(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
    ) {
        self.sync_cover(gfx, media);
        let dragged_kind = self.drag.as_ref().map(|d| d.kind);
        for i in 0..self.tiles.len() {
            if self.tiles[i].visible && Some(self.tiles[i].kind) != dragged_kind {
                self.render_idx(i, gfx, settings, theme, snap, media, weather);
            }
        }
    }

    pub fn render_kind(
        &mut self,
        kind: WidgetKind,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
    ) {
        self.sync_cover(gfx, media);
        if let Some(i) = self.tiles.iter().position(|t| t.kind == kind) {
            if self.tiles[i].visible {
                self.render_idx(i, gfx, settings, theme, snap, media, weather);
            }
        }
    }

    fn sync_cover(&mut self, gfx: &mut GfxEngine, media: &MediaSnapshot) {
        if let Some(sel) = &media.selected {
            let ck = format!("{}|{}|{}|{}", sel.app_id, sel.artist, sel.title, sel.art_bytes.len());
            if ck != self.cover_key {
                let decoded = gfx.decode_image_pixels(&sel.art_bytes);
                if decoded.is_some() || sel.art_bytes.is_empty() {
                    self.cover_key = ck;
                    self.cover_img = decoded;
                }
            }
        } else if !self.cover_key.is_empty() {
            self.cover_key.clear();
            self.cover_img = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_idx(
        &mut self,
        idx: usize,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
    ) {
        let cover_img = self.cover_img.clone();
        let cal_year = self.cal_year;
        let cal_month = self.cal_month;
        let selected_date = self.selected_date.clone();
        let editable = can_edit(settings);

        let tile = &mut self.tiles[idx];
        let surf = theme.widget_surface_for(settings, tile.kind.id());
        let wf = tile.w as f32;
        let hf = tile.h as f32;
        let sc = tile.scale_factor();
        let kind = tile.kind;
        let hover_idx = tile.hover_idx;
        let hover_resize = tile.hover_resize;
        let mut zones = Vec::new();

        tile.surface.present(gfx, tile.hwnd, tile.x, tile.y, tile.w, tile.h, |g| {
            let card_rc = D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 };
            g.draw_liquid_glass_panel(
                card_rc,
                theme.glass_radius,
                surf,
                theme.accent,
                theme.glass_sheen,
                -6,
                hover_resize,
            );

            match kind {
                WidgetKind::Clock => draw_clock_widget(g, wf, hf, sc, surf, theme),
                WidgetKind::Weather => draw_weather_widget(g, wf, hf, sc, surf, theme, weather, &mut zones, hover_idx),
                WidgetKind::System => draw_system_widget(g, wf, hf, sc, surf, theme, snap),
                WidgetKind::Media => draw_media_widget(g, wf, hf, sc, surf, theme, media, cover_img.as_ref(), &mut zones, hover_idx),
                WidgetKind::Battery => draw_battery_widget(g, wf, hf, sc, surf, theme, snap),
                WidgetKind::Calendar => draw_calendar_todo_widget(g, wf, hf, sc, surf, theme, settings, cal_year, cal_month, &selected_date, &mut zones, hover_idx),
                WidgetKind::Favorites => draw_favorites_widget(g, wf, hf, sc, surf, theme, settings, &mut zones, hover_idx),
                WidgetKind::SearchBar => draw_searchbar_widget(g, wf, hf, sc, surf, theme, settings, &mut zones, hover_idx),
            }

            // Visible bottom-right resize grip when unlocked (exact Python Vesper cue!)
            if editable {
                let gcol = if hover_resize {
                    color_f(theme.accent, 0.92)
                } else if surf.is_light {
                    rgba_u8(15, 23, 42, 84)
                } else {
                    rgba_u8(255, 255, 255, 84)
                };
                if let Ok(br) = g.brush(gcol) {
                    unsafe {
                        g.rt.DrawLine(D2D_POINT_2F { x: wf - 12.0, y: hf - 5.0 }, D2D_POINT_2F { x: wf - 5.0, y: hf - 12.0 }, &br, 1.3, None);
                        g.rt.DrawLine(D2D_POINT_2F { x: wf - 7.5, y: hf - 5.0 }, D2D_POINT_2F { x: wf - 5.0, y: hf - 7.5 }, &br, 1.3, None);
                    }
                }
            }
        });

        tile.zones = zones;
    }
}

fn draw_clock_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    let dt = local_datetime();
    let dial_r = ((hf * 0.38).min(wf * 0.16)).clamp(24.0, 48.0);
    let cx = 14.0 + dial_r;
    let cy = hf * 0.5;

    unsafe {
        if let Ok(bg) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 14) } else { rgba_u8(255, 255, 255, 14) }) {
            g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: dial_r, radiusY: dial_r }, &bg);
        }
        if let Ok(rim) = g.brush(color_f(surf.text_secondary, 0.42)) {
            g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: dial_r, radiusY: dial_r }, &rim, 1.3, None);
            for i in 0..12 {
                let a = (i as f32) * (std::f32::consts::TAU / 12.0) - std::f32::consts::FRAC_PI_2;
                let (s, c) = a.sin_cos();
                let r0 = dial_r - if i % 3 == 0 { dial_r * 0.18 } else { dial_r * 0.10 };
                g.rt.DrawLine(
                    D2D_POINT_2F { x: cx + c * r0, y: cy + s * r0 },
                    D2D_POINT_2F { x: cx + c * (dial_r - 1.5), y: cy + s * (dial_r - 1.5) },
                    &rim, if i % 3 == 0 { 1.4 } else { 1.0 }, None,
                );
            }
        }
        let h_ang = (((dt.hour % 12) as f32 + dt.minute as f32 / 60.0) / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let m_ang = ((dt.minute as f32 + dt.second as f32 / 60.0) / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let s_ang = (dt.second as f32 / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        if let Ok(hbr) = g.brush(color_f(surf.text_primary, 0.96)) {
            let (hs, hc) = h_ang.sin_cos();
            let (ms, mc) = m_ang.sin_cos();
            g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + hc * (dial_r * 0.48), y: cy + hs * (dial_r * 0.48) }, &hbr, 2.3, None);
            g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + mc * (dial_r * 0.70), y: cy + ms * (dial_r * 0.70) }, &hbr, 1.6, None);
        }
        if let Ok(abr) = g.brush(color_f(theme.accent, 0.95)) {
            let (ss, scos) = s_ang.sin_cos();
            g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + scos * (dial_r * 0.80), y: cy + ss * (dial_r * 0.80) }, &abr, 1.1, None);
            g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 2.5, radiusY: 2.5 }, &abr);
        }
    }

    let rx = cx + dial_r + 12.0;
    if let Ok(abr) = g.brush(color_f(theme.accent, 0.95)) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: rx + 3.0, y: 17.0 }, radiusX: 3.0, radiusY: 3.0 }, &abr) };
    }
    g.draw_text("LOCAL TIME", D2D_RECT_F { left: rx + 10.0, top: 9.0, right: wf - 14.0, bottom: 25.0 }, (9.5 * sc).clamp(9.0, 13.0), 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));

    let time_txt = format!("{:02}:{:02}", dt.hour, dt.minute);
    let date_txt = format!("{}, {} {}", indonesian_day_name(dt.weekday), dt.day, indonesian_month_short(dt.month));
    g.draw_text(&time_txt, D2D_RECT_F { left: rx, top: 22.0, right: wf - 14.0, bottom: hf * 0.68 }, (28.0 * sc).clamp(22.0, 44.0), 2, true, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
    g.draw_text(&date_txt, D2D_RECT_F { left: rx, top: hf * 0.64, right: wf - 14.0, bottom: hf - 18.0 }, (11.5 * sc).clamp(10.0, 16.0), 1, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.92));

    // Seconds progress bar at bottom
    let bar_y = hf - 13.0;
    let bar_w = (wf - rx - 16.0).max(20.0);
    if let Ok(tbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) }) {
        let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: rx, top: bar_y, right: rx + bar_w, bottom: bar_y + 4.0 }, radiusX: 2.0, radiusY: 2.0 };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    if let Ok(fbr) = g.brush(color_f(theme.accent, 0.92)) {
        let fw = (bar_w * (dt.second as f32 / 60.0)).max(4.0);
        let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: rx, top: bar_y, right: rx + fw, bottom: bar_y + 4.0 }, radiusX: 2.0, radiusY: 2.0 };
        unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_weather_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    weather: &WeatherSnapshot,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let icon_sz = (32.0 * sc).clamp(26.0, 48.0);
    let ic_rc = D2D_RECT_F { left: 12.0, top: (hf - icon_sz) * 0.5, right: 12.0 + icon_sz + 8.0, bottom: (hf + icon_sz) * 0.5 };
    let zi = zones.len();
    zones.push(WidgetZone { rect: ic_rc, action: WidgetAction::WeatherRefresh });
    if hover_idx == Some(zi) {
        if let Ok(br) = g.brush(color_f(theme.accent, 0.18)) {
            let rr = D2D1_ROUNDED_RECT { rect: ic_rc, radiusX: 10.0, radiusY: 10.0 };
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
    }
    let gcol = match weather.glyph {
        "sun" => theme.warn,
        "rain" => Rgb::new(56, 189, 248),
        _ => surf.text_primary,
    };
    g.draw_glyph(weather.glyph, (ic_rc.left + ic_rc.right) * 0.5, (ic_rc.top + ic_rc.bottom) * 0.5, icon_sz * 0.85, color_f(gcol, 0.95));

    let temp_w = (76.0 * sc).clamp(62.0, 112.0);
    let mid_l = ic_rc.right + 8.0;
    let mid_r = wf - temp_w - 10.0;
    let row_h = (hf - 20.0) / 3.0;
    g.draw_text(&weather.city, D2D_RECT_F { left: mid_l, top: 10.0, right: mid_r, bottom: 10.0 + row_h }, (12.5 * sc).clamp(11.0, 18.0), 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.96));
    g.draw_text(&weather.desc, D2D_RECT_F { left: mid_l, top: 10.0 + row_h, right: mid_r, bottom: 10.0 + row_h * 2.0 }, (11.0 * sc).clamp(10.0, 15.0), 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.92));
    let hilo = if weather.loaded { format!("Min {:.0}°  /  Max {:.0}°", weather.low_c, weather.high_c) } else { "Min --° / Max --°".to_string() };
    g.draw_text(&hilo, D2D_RECT_F { left: mid_l, top: 10.0 + row_h * 2.0, right: mid_r, bottom: hf - 8.0 }, (10.0 * sc).clamp(9.0, 14.0), 0, true, false, TextAlign::Left, color_f(surf.text_muted, 0.90));

    let temp_str = if weather.loaded { format!("{:.0}°", weather.temp_c) } else { "--°".to_string() };
    g.draw_text(&temp_str, D2D_RECT_F { left: mid_r, top: 8.0, right: wf - 14.0, bottom: hf - 8.0 }, (28.0 * sc).clamp(22.0, 44.0), 2, true, false, TextAlign::Right, color_f(surf.text_primary, 0.98));
}

fn temp_color(temp_c: f32, theme: &Theme, fallback: Rgb) -> Rgb {
    if temp_c >= 80.0 {
        theme.danger
    } else if temp_c >= 65.0 {
        theme.warn
    } else if temp_c > 0.0 {
        theme.ok
    } else {
        fallback
    }
}

fn draw_system_widget(g: &mut GfxEngine, wf: f32, hf: f32, sc: f32, surf: SurfaceStyle, theme: &Theme, snap: &SystemSnapshot) {
    g.draw_text("SYSTEM MONITOR", D2D_RECT_F { left: 14.0, top: 8.0, right: wf - 14.0, bottom: 24.0 }, (10.0 * sc).clamp(9.5, 14.0), 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));

    let ring_area_top = 26.0;
    let ring_area_bot = hf - 36.0;
    let ring_h = (ring_area_bot - ring_area_top).max(38.0);
    let col_w = (wf - 28.0) / 3.0;
    let rad = ((col_w.min(ring_h) * 0.42)).clamp(19.0, 44.0);
    let stroke = (5.0 * sc).clamp(4.0, 8.5);
    let track = if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) };

    let cpu_col = if snap.cpu_percent >= 80.0 { theme.danger } else if snap.cpu_percent >= 55.0 { theme.warn } else { theme.accent };
    let gpu_pct = snap.gpu_percent.unwrap_or(0.0);
    let gpu_col = if gpu_pct >= 80.0 { theme.danger } else if gpu_pct >= 55.0 { theme.warn } else { Rgb::new(56, 189, 248) };
    let ram_col = if snap.ram_percent >= 85.0 { theme.danger } else if snap.ram_percent >= 70.0 { theme.warn } else { Rgb::new(167, 139, 250) };

    let cpu_lbl = match snap.cpu_temp_c {
        Some(t) => format!("CPU {:.0}°C", t),
        None => "CPU".to_string(),
    };
    let gpu_lbl = match snap.gpu_temp_c {
        Some(t) => format!("GPU {:.0}°C", t),
        None => "GPU".to_string(),
    };
    let cpu_lcol = snap.cpu_temp_c.map_or(surf.text_secondary, |t| temp_color(t, theme, surf.text_secondary));
    let gpu_lcol = snap.gpu_temp_c.map_or(surf.text_secondary, |t| temp_color(t, theme, surf.text_secondary));

    let cols = [
        (snap.cpu_percent, format!("{:.0}%", snap.cpu_percent), cpu_col, cpu_lbl, cpu_lcol),
        (gpu_pct, snap.gpu_percent.map_or("--".to_string(), |v| format!("{:.0}%", v)), gpu_col, gpu_lbl, gpu_lcol),
        (snap.ram_percent, format!("{:.0}%", snap.ram_percent), ram_col, "RAM".to_string(), surf.text_secondary),
    ];

    let cy = ring_area_top + ring_h * 0.5;
    for (i, (pct, val_txt, rcol, lbl, lcol)) in cols.iter().enumerate() {
        let cx = 14.0 + col_w * (i as f32 + 0.5);
        g.draw_arc_ring(cx, cy, rad, stroke, *pct, track, color_f(*rcol, 0.95));
        g.draw_text(
            val_txt,
            D2D_RECT_F { left: cx - rad, top: cy - rad, right: cx + rad, bottom: cy + rad },
            (rad * 0.46).clamp(10.5, 22.0), 2, true, false, TextAlign::Center, color_f(surf.text_primary, 0.98),
        );
        g.draw_text(
            lbl,
            D2D_RECT_F { left: 14.0 + col_w * (i as f32), top: ring_area_bot, right: 14.0 + col_w * (i as f32 + 1.0), bottom: ring_area_bot + 16.0 },
            (10.5 * sc).clamp(9.5, 14.5), 2, false, false, TextAlign::Center, color_f(*lcol, 0.95),
        );
    }

    let ram_line = format!("RAM {:.1} / {:.0} GB", snap.ram_used_gb, snap.ram_total_gb);
    g.draw_text(&ram_line, D2D_RECT_F { left: 14.0, top: hf - 19.0, right: wf - 14.0, bottom: hf - 4.0 }, (10.0 * sc).clamp(9.5, 14.0), 0, true, false, TextAlign::Center, color_f(surf.text_muted, 0.90));
}

#[allow(clippy::too_many_arguments)]
fn draw_media_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    media: &MediaSnapshot,
    cover_img: Option<&DecodedImage>,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let art_sz = (40.0 * sc).clamp(36.0, 68.0);
    let cov_rc = D2D_RECT_F { left: 12.0, top: 12.0, right: 12.0 + art_sz, bottom: 12.0 + art_sz };
    zones.push(WidgetZone { rect: cov_rc, action: WidgetAction::MediaJump });
    if let Some(im) = cover_img {
        g.draw_decoded_image_rounded(im, cov_rc, 8.0);
    } else {
        let cx = (cov_rc.left + cov_rc.right) * 0.5;
        let cy = (cov_rc.top + cov_rc.bottom) * 0.5;
        let r = art_sz * 0.46;
        unsafe {
            if let Ok(bg) = g.brush(rgba_u8(16, 19, 24, 230)) {
                g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &bg);
            }
            if let Ok(rim) = g.brush(color_f(theme.accent, 0.85)) {
                g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r - 1.0, radiusY: r - 1.0 }, &rim, 2.0, None);
                g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r * 0.24, radiusY: r * 0.24 }, &rim);
            }
        }
    }

    let (title, artist, is_play, pos, dur) = if let Some(sel) = &media.selected {
        (
            sel.title.as_str(),
            if sel.artist.is_empty() { sel.app_name.as_str() } else { sel.artist.as_str() },
            sel.is_playing,
            sel.live_position(),
            sel.duration_sec,
        )
    } else {
        ("Musik", "Siap diputar", false, 0.0, 0.0)
    };

    let tx = cov_rc.right + 8.0;
    g.draw_text(title, D2D_RECT_F { left: tx, top: 10.0, right: wf - 12.0, bottom: 28.0 }, (12.5 * sc).clamp(11.0, 18.0), 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
    g.draw_text(artist, D2D_RECT_F { left: tx, top: 28.0, right: wf - 12.0, bottom: 44.0 }, (10.5 * sc).clamp(9.5, 14.5), 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
    let tline = format!("{} / {}", format_duration(pos), if dur > 0.0 { format_duration(dur) } else { "--:--".to_string() });
    g.draw_text(&tline, D2D_RECT_F { left: tx, top: 43.0, right: wf - 12.0, bottom: 56.0 }, (9.5 * sc).clamp(8.5, 13.0), 0, true, false, TextAlign::Left, color_f(surf.text_muted, 0.88));

    // Thin progress bar
    let bar_y = (cov_rc.bottom + 8.0).min(hf - 44.0);
    let bw = wf - 24.0;
    if let Ok(tbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) }) {
        let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: 12.0, top: bar_y, right: 12.0 + bw, bottom: bar_y + 3.0 }, radiusX: 1.5, radiusY: 1.5 };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    if dur > 0.0 {
        let ratio = (pos / dur).clamp(0.0, 1.0) as f32;
        if let Ok(fbr) = g.brush(color_f(theme.accent, 0.95)) {
            let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: 12.0, top: bar_y, right: 12.0 + (bw * ratio).max(3.0), bottom: bar_y + 3.0 }, radiusX: 1.5, radiusY: 1.5 };
            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
        }
    }

    let cy = hf - 22.0;
    let mid = wf * 0.5;
    let b_sm = (24.0 * sc).clamp(22.0, 34.0);
    let b_lg = (28.0 * sc).clamp(26.0, 40.0);
    let gap = (38.0 * sc).clamp(32.0, 56.0);
    let btns = [
        (mid - gap, b_sm, "prev", WidgetAction::MediaPrev, false),
        (mid, b_lg, if is_play { "pause" } else { "play" }, WidgetAction::MediaPlayPause, true),
        (mid + gap, b_sm, "next", WidgetAction::MediaNext, false),
    ];
    for (cx, d, glyph, act, primary) in btns {
        let rc = D2D_RECT_F { left: cx - d * 0.5, top: cy - d * 0.5, right: cx + d * 0.5, bottom: cy + d * 0.5 };
        let zi = zones.len();
        zones.push(WidgetZone { rect: rc, action: act });
        let fill = if primary {
            color_f(theme.accent, if hover_idx == Some(zi) { 0.98 } else { 0.88 })
        } else if hover_idx == Some(zi) {
            if surf.is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 34) }
        } else if surf.is_light {
            rgba_u8(15, 23, 42, 16)
        } else {
            rgba_u8(255, 255, 255, 16)
        };
        if let Ok(br) = g.brush(fill) {
            unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: d * 0.5, radiusY: d * 0.5 }, &br) };
        }
        let gcol = if primary { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_primary, 0.94) };
        g.draw_glyph(glyph, cx, cy, if primary { 12.0 * sc } else { 10.5 * sc }, gcol);
    }
}

fn draw_battery_widget(g: &mut GfxEngine, wf: f32, hf: f32, sc: f32, surf: SurfaceStyle, theme: &Theme, snap: &SystemSnapshot) {
    let pct = if snap.has_battery { snap.battery_percent as f32 } else { 100.0 };
    let bcol = if snap.is_charging { theme.ok } else if pct <= 15.0 { theme.danger } else if pct <= 25.0 { theme.warn } else { theme.accent };
    let rad = ((wf.min(hf * 0.56)) * 0.36).clamp(18.0, 44.0);
    let cx = wf * 0.5;
    let cy = 14.0 + rad;
    let track = if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) };
    g.draw_arc_ring(cx, cy, rad, (4.8 * sc).clamp(4.0, 8.0), pct, track, color_f(bcol, 0.95));
    g.draw_battery_icon(cx - 11.0, cy - 7.0, pct as u8, snap.has_battery, snap.is_charging, surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger);

    let pct_str = if snap.has_battery { format!("{}%", snap.battery_percent) } else { "AC".to_string() };
    g.draw_text(&pct_str, D2D_RECT_F { left: 6.0, top: cy + rad + 4.0, right: wf - 6.0, bottom: hf - 22.0 }, (14.0 * sc).clamp(12.0, 24.0), 2, true, false, TextAlign::Center, color_f(surf.text_primary, 0.98));
    let status = if !snap.has_battery { "AC" } else if snap.is_charging { "Mengisi" } else { "Daya" };
    g.draw_text(status, D2D_RECT_F { left: 6.0, top: hf - 22.0, right: wf - 6.0, bottom: hf - 6.0 }, (10.0 * sc).clamp(9.0, 14.0), 1, false, false, TextAlign::Center, color_f(surf.text_secondary, 0.90));
}

#[allow(clippy::too_many_arguments)]
fn draw_calendar_todo_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    settings: &Settings,
    cal_year: i32,
    cal_month: u32,
    selected_date: &str,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let dt = local_datetime();
    let pad = 12.0f32;
    let nav_h = 26.0f32;

    // Prev / Month Title (click=Today) / Next
    let prev_rc = D2D_RECT_F { left: pad, top: 10.0, right: pad + 26.0, bottom: 10.0 + nav_h };
    let next_rc = D2D_RECT_F { left: wf - pad - 26.0, top: 10.0, right: wf - pad, bottom: 10.0 + nav_h };
    let mid_rc = D2D_RECT_F { left: prev_rc.right + 4.0, top: 10.0, right: next_rc.left - 4.0, bottom: 10.0 + nav_h };

    for (rc, glyph, act) in [
        (prev_rc, "chevron_left", WidgetAction::CalPrevMonth),
        (next_rc, "chevron_right", WidgetAction::CalNextMonth),
    ] {
        let zi = zones.len();
        zones.push(WidgetZone { rect: rc, action: act });
        if hover_idx == Some(zi) {
            if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 22) }) {
                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
        }
        g.draw_glyph(glyph, (rc.left + rc.right) * 0.5, (rc.top + rc.bottom) * 0.5, 11.0, color_f(surf.text_secondary, 0.94));
    }

    let z_mid = zones.len();
    zones.push(WidgetZone { rect: mid_rc, action: WidgetAction::CalGoToday });
    let header = format!("{} {}", indonesian_month_full(cal_month), cal_year);
    g.draw_text(&header, mid_rc, (12.5 * sc).clamp(11.0, 18.0), 2, false, false, TextAlign::Center, color_f(if hover_idx == Some(z_mid) { theme.accent } else { surf.text_primary }, 0.96));

    // Weekday headers
    let days_hdr = ["Sn", "Sl", "Rb", "Km", "Jm", "Sb", "Mg"];
    let cw = (wf - pad * 2.0) / 7.0;
    for (i, d) in days_hdr.iter().enumerate() {
        let l = pad + (i as f32) * cw;
        g.draw_text(d, D2D_RECT_F { left: l, top: 40.0, right: l + cw, bottom: 56.0 }, (10.0 * sc).clamp(9.0, 14.0), 2, false, false, TextAlign::Center, color_f(surf.text_muted, 0.88));
    }

    let first_col = first_weekday_monday_based(cal_year, cal_month);
    let total_days = days_in_month(cal_year, cal_month);
    let cal_h = if settings.widget_todo { (hf * 0.44).clamp(132.0, 210.0) } else { (hf - 68.0).max(132.0) };
    let row_h = (cal_h / 6.0).clamp(21.0, 36.0);

    for day in 1..=total_days {
        let slot = first_col + (day - 1);
        let col = slot % 7;
        let row = slot / 7;
        if row >= 6 {
            break;
        }
        let l = pad + (col as f32) * cw;
        let t = 58.0 + (row as f32) * row_h;
        let rc = D2D_RECT_F { left: l, top: t, right: l + cw, bottom: t + row_h };
        let zi = zones.len();
        zones.push(WidgetZone { rect: rc, action: WidgetAction::CalSelectDay(day) });

        let key = format!("{:04}-{:02}-{:02}", cal_year, cal_month, day);
        let is_today = cal_year == dt.year && cal_month == dt.month && day == dt.day;
        let is_sel = key == selected_date;
        let has_todo = settings.todos_by_date.get(&key).map_or(false, |v| !v.is_empty());

        let cx = l + cw * 0.5;
        let cy = t + row_h * 0.5;
        let pill_r = (row_h * 0.44).min(cw * 0.42);
        if is_today {
            if let Ok(br) = g.brush(color_f(theme.accent, 0.92)) {
                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: pill_r, radiusY: pill_r }, &br) };
            }
        } else if is_sel {
            if let Ok(br) = g.brush(color_f(theme.accent, 0.25)) {
                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: pill_r, radiusY: pill_r }, &br) };
            }
            if let Ok(bd) = g.brush(color_f(theme.accent, 0.78)) {
                unsafe { g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: pill_r, radiusY: pill_r }, &bd, 1.1, None) };
            }
        } else if hover_idx == Some(zi) {
            if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 18) } else { rgba_u8(255, 255, 255, 18) }) {
                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: pill_r, radiusY: pill_r }, &br) };
            }
        }
        let col_txt = if is_today {
            color_f(theme.accent_on, 0.98)
        } else if col == 6 {
            color_f(theme.danger, 0.88)
        } else {
            color_f(surf.text_primary, 0.92)
        };
        g.draw_text(&day.to_string(), rc, (11.0 * sc).clamp(10.0, 15.0), if is_today || is_sel { 2 } else { 0 }, true, false, TextAlign::Center, col_txt);

        if has_todo && !is_today {
            if let Ok(dbr) = g.brush(color_f(theme.warn, 0.95)) {
                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: t + row_h - 3.0 }, radiusX: 2.0, radiusY: 2.0 }, &dbr) };
            }
        }
    }

    if !settings.widget_todo {
        return;
    }

    // Divider + To-Do section for selected_date
    let sep_y = 62.0 + row_h * 6.0;
    if sep_y + 44.0 > hf {
        return;
    }
    if let Ok(sbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 26) }) {
        unsafe { g.rt.DrawLine(D2D_POINT_2F { x: pad, y: sep_y }, D2D_POINT_2F { x: wf - pad, y: sep_y }, &sbr, 1.0, None) };
    }

    let items = settings.todos_by_date.get(selected_date).cloned().unwrap_or_default();
    let done_cnt = items.iter().filter(|it| it.done).count();
    let head_y = sep_y + 8.0;
    g.draw_text(&format!("TUGAS  {selected_date}"), D2D_RECT_F { left: pad, top: head_y, right: wf - 84.0, bottom: head_y + 18.0 }, (10.5 * sc).clamp(9.5, 14.0), 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.94));
    g.draw_text(&format!("{done_cnt}/{}", items.len()), D2D_RECT_F { left: wf - 84.0, top: head_y, right: wf - pad - 28.0, bottom: head_y + 18.0 }, (10.5 * sc).clamp(9.5, 14.0), 1, true, false, TextAlign::Right, color_f(surf.text_muted, 0.90));

    let add_rc = D2D_RECT_F { left: wf - pad - 22.0, top: head_y - 1.0, right: wf - pad, bottom: head_y + 19.0 };
    let z_add = zones.len();
    zones.push(WidgetZone { rect: add_rc, action: WidgetAction::AddTodo(selected_date.to_string()) });
    if let Ok(br) = g.brush(color_f(theme.accent, if hover_idx == Some(z_add) { 0.96 } else { 0.24 })) {
        let rr = D2D1_ROUNDED_RECT { rect: add_rc, radiusX: 6.0, radiusY: 6.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_text(
        "+",
        add_rc,
        13.0,
        2,
        false,
        false,
        TextAlign::Center,
        color_f(if hover_idx == Some(z_add) { theme.accent_on } else { surf.accent_text }, 0.98),
    );

    let mut ty = head_y + 24.0;
    if items.is_empty() {
        let empty_rc = D2D_RECT_F { left: pad, top: ty + 6.0, right: wf - pad, bottom: ty + 32.0 };
        zones.push(WidgetZone { rect: empty_rc, action: WidgetAction::AddTodo(selected_date.to_string()) });
        g.draw_text("Klik + untuk tambah tugas baru", empty_rc, (11.0 * sc).clamp(10.0, 15.0), 0, false, false, TextAlign::Center, color_f(surf.text_muted, 0.80));
        return;
    }
    for (idx, it) in items.iter().enumerate() {
        if ty + 24.0 > hf - 12.0 {
            break;
        }
        let del_rc = D2D_RECT_F { left: wf - pad - 20.0, top: ty + 2.0, right: wf - pad, bottom: ty + 22.0 };
        let z_del = zones.len();
        zones.push(WidgetZone { rect: del_rc, action: WidgetAction::DeleteTodo(selected_date.to_string(), idx) });

        let rc = D2D_RECT_F { left: pad, top: ty, right: del_rc.left - 4.0, bottom: ty + 24.0 };
        let zi = zones.len();
        zones.push(WidgetZone { rect: rc, action: WidgetAction::ToggleTodo(selected_date.to_string(), idx) });
        if hover_idx == Some(zi) {
            if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 16) } else { rgba_u8(255, 255, 255, 16) }) {
                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 6.0, radiusY: 6.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
        }
        let box_rc = D2D_RECT_F { left: pad + 4.0, top: ty + 4.0, right: pad + 20.0, bottom: ty + 20.0 };
        let brr = D2D1_ROUNDED_RECT { rect: box_rc, radiusX: 4.5, radiusY: 4.5 };
        if it.done {
            if let Ok(br) = g.brush(color_f(theme.accent, 0.90)) {
                unsafe { g.rt.FillRoundedRectangle(&brr, &br) };
            }
            g.draw_glyph("check", pad + 12.0, ty + 12.0, 10.0, color_f(theme.accent_on, 0.98));
        } else if let Ok(bd) = g.brush(color_f(surf.text_secondary, 0.65)) {
            unsafe { g.rt.DrawRoundedRectangle(&brr, &bd, 1.3, None) };
        }
        g.draw_text(
            &it.text,
            D2D_RECT_F { left: pad + 28.0, top: ty + 1.0, right: del_rc.left - 6.0, bottom: ty + 23.0 },
            (11.5 * sc).clamp(10.0, 15.0), if it.done { 0 } else { 1 }, false, false, TextAlign::Left,
            color_f(if it.done { surf.text_muted } else { surf.text_primary }, if it.done { 0.72 } else { 0.95 }),
        );
        if hover_idx == Some(z_del) || hover_idx == Some(zi) {
            if hover_idx == Some(z_del) {
                if let Ok(br) = g.brush(color_f(theme.danger, 0.85)) {
                    let rr = D2D1_ROUNDED_RECT { rect: del_rc, radiusX: 6.0, radiusY: 6.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
            }
            g.draw_glyph("close", (del_rc.left + del_rc.right) * 0.5, ty + 12.0, 7.5, color_f(if hover_idx == Some(z_del) { theme.accent_on } else { surf.text_muted }, 0.90));
        }
        ty += 26.0;
    }
}

fn web_badge_style(name: &str, url: &str) -> (Rgb, &'static str) {
    let low = format!("{url} {name}").to_lowercase();
    if low.contains("youtube") {
        (Rgb::new(239, 68, 68), "play")
    } else if low.contains("chatgpt") || low.contains("openai") {
        (Rgb::new(16, 163, 127), "AI")
    } else if low.contains("google") {
        (Rgb::new(245, 158, 11), "G")
    } else if low.contains("spotify") {
        (Rgb::new(34, 197, 94), "S")
    } else if low.contains("github") {
        (Rgb::new(51, 65, 85), "GH")
    } else if low.contains("discord") {
        (Rgb::new(99, 102, 241), "D")
    } else {
        (Rgb::new(56, 189, 248), "")
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_favorites_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    settings: &Settings,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    g.draw_text("FAVORITES", D2D_RECT_F { left: 14.0, top: 8.0, right: wf - 14.0, bottom: 24.0 }, (10.0 * sc).clamp(9.5, 14.0), 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.92));

    let cols = 3usize;
    let rows = 3usize;
    let pad = 12.0f32;
    let gap = 7.0f32;
    let cw = (wf - pad * 2.0 - gap * (cols as f32 - 1.0)) / (cols as f32);
    let ch = (hf - 30.0 - pad - gap * (rows as f32 - 1.0)) / (rows as f32);

    for (i, app) in settings.favorite_apps.iter().take(9).enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x0 = pad + (col as f32) * (cw + gap);
        let y0 = 28.0 + (row as f32) * (ch + gap);
        let rc = D2D_RECT_F { left: x0, top: y0, right: x0 + cw, bottom: y0 + ch };
        let zi = zones.len();
        zones.push(WidgetZone { rect: rc, action: WidgetAction::LaunchFav(i) });

        let bg = if hover_idx == Some(zi) {
            color_f(theme.accent, 0.24)
        } else if surf.is_light {
            rgba_u8(15, 23, 42, 14)
        } else {
            rgba_u8(255, 255, 255, 14)
        };
        if let Ok(br) = g.brush(bg) {
            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 11.0, radiusY: 11.0 };
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
        if hover_idx == Some(zi) {
            if let Ok(bd) = g.brush(color_f(theme.accent, 0.72)) {
                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 11.0, radiusY: 11.0 };
                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
            }
        }

        let ico_s = (cw.min(ch) * 0.56).clamp(18.0, 36.0);
        let ico_rc = D2D_RECT_F {
            left: x0 + (cw - ico_s) * 0.5,
            top: y0 + (ch - ico_s) * 0.5,
            right: x0 + (cw + ico_s) * 0.5,
            bottom: y0 + (ch + ico_s) * 0.5,
        };
        let drew_ico = if !app.path.is_empty() && Path::new(&app.path).is_file() {
            if let Some(bmp) = g.exe_icon_bitmap(&app.path) {
                g.draw_bitmap(&bmp, ico_rc);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !drew_ico {
            let (bcol, tag) = web_badge_style(&app.name, &app.url);
            if let Ok(br) = g.brush(color_f(bcol, 0.92)) {
                let rr = D2D1_ROUNDED_RECT { rect: ico_rc, radiusX: 7.0, radiusY: 7.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            if tag == "play" {
                g.draw_glyph("play", (ico_rc.left + ico_rc.right) * 0.5, (ico_rc.top + ico_rc.bottom) * 0.5, ico_s * 0.48, rgba_u8(255, 255, 255, 245));
            } else {
                let txt = if tag.is_empty() {
                    app.name.chars().take(1).collect::<String>().to_uppercase()
                } else {
                    tag.to_string()
                };
                g.draw_text(&txt, ico_rc, (ico_s * 0.44).clamp(10.0, 18.0), 2, false, false, TextAlign::Center, rgba_u8(255, 255, 255, 248));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_searchbar_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    settings: &Settings,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let uname = if settings.search_greeting_name.trim().is_empty() { "User" } else { settings.search_greeting_name.trim() };
    g.draw_text("Welcome,", D2D_RECT_F { left: 16.0, top: 10.0, right: 94.0, bottom: 32.0 }, (13.0 * sc).clamp(11.5, 18.0), 1, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.94));
    let name_w = ((uname.len() as f32) * 8.0 + 18.0).clamp(52.0, wf - 120.0);
    let name_rc = D2D_RECT_F { left: 88.0, top: 11.0, right: 88.0 + name_w, bottom: 31.0 };
    if let Ok(br) = g.brush(color_f(theme.accent, 0.18)) {
        let rr = D2D1_ROUNDED_RECT { rect: name_rc, radiusX: 10.0, radiusY: 10.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_text(uname, name_rc, (12.0 * sc).clamp(11.0, 17.0), 2, false, false, TextAlign::Center, color_f(surf.accent_text, 0.96));

    let bar_rc = D2D_RECT_F { left: 14.0, top: 40.0, right: wf - 14.0, bottom: hf - 14.0 };
    let zi = zones.len();
    zones.push(WidgetZone { rect: bar_rc, action: WidgetAction::OpenSearch });
    let bg = if hover_idx == Some(zi) {
        if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 22) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 12)
    } else {
        rgba_u8(255, 255, 255, 12)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: bar_rc, radiusX: 12.0, radiusY: 12.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if hover_idx == Some(zi) {
        if let Ok(bd) = g.brush(color_f(theme.accent, 0.72)) {
            let rr = D2D1_ROUNDED_RECT { rect: bar_rc, radiusX: 12.0, radiusY: 12.0 };
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
        }
    }
    g.draw_glyph("search", bar_rc.left + 16.0, (bar_rc.top + bar_rc.bottom) * 0.5, 13.0, color_f(surf.accent_text, 0.94));
    g.draw_text("Cari aplikasi, file, atau web...", D2D_RECT_F { left: bar_rc.left + 34.0, top: bar_rc.top, right: bar_rc.right - 12.0, bottom: bar_rc.bottom }, (12.0 * sc).clamp(11.0, 16.0), 0, false, false, TextAlign::Left, color_f(surf.text_muted, 0.90));
}

fn magnetic_snap_pos(x: i32, y: i32, w: i32, h: i32, neighbors: &[(i32, i32, i32, i32)]) -> (i32, i32) {
    let thr = 12;
    let gap = 10;
    let mut best_x = x;
    let mut best_dx = thr + 1;
    let mut best_y = y;
    let mut best_dy = thr + 1;

    for &(nx, ny, nw, nh) in neighbors {
        for cand_x in [nx, nx + nw - w, nx + nw + gap, nx - w - gap] {
            let d = (cand_x - x).abs();
            if d < best_dx {
                best_dx = d;
                best_x = cand_x;
            }
        }
        for cand_y in [ny, ny + nh - h, ny + nh + gap, ny - h - gap] {
            let d = (cand_y - y).abs();
            if d < best_dy {
                best_dy = d;
                best_y = cand_y;
            }
        }
    }
    (best_x, best_y)
}

fn default_positions() -> HashMap<WidgetKind, (i32, i32)> {
    let mon = primary_monitor_rect();
    let w = (mon.right - mon.left).max(1024);
    let right_x = mon.left + w - 306;
    let left_x = mon.left + 20;
    let center_x = mon.left + (w - 368) / 2;
    let mut map = HashMap::new();

    // Right column (mirrors Python Vesper default stack!)
    map.insert(WidgetKind::Clock, (right_x, mon.top + 52));
    map.insert(WidgetKind::Weather, (right_x, mon.top + 164));
    map.insert(WidgetKind::System, (right_x, mon.top + 260));
    map.insert(WidgetKind::Media, (right_x, mon.top + 404));
    map.insert(WidgetKind::Battery, (right_x + 198, mon.top + 404));

    // Left column
    map.insert(WidgetKind::Calendar, (left_x, mon.top + 52));
    map.insert(WidgetKind::Favorites, (left_x, mon.top + 474));

    // Top-center search bar below island
    map.insert(WidgetKind::SearchBar, (center_x, mon.top + 64));
    map
}

fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32, dock_h: i32) -> (i32, i32) {
    let mon = primary_monitor_rect();
    let min_x = mon.left + 6;
    let max_x = (mon.right - w - 6).max(min_x);
    let min_y = mon.top + 6;
    let max_y = (mon.bottom - dock_h - h - 12).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}
