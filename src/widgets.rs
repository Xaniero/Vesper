use std::collections::HashMap;
use std::path::Path;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetWindowPos, ShowWindow, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    IDC_SIZENWSE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::calendar_sync::{days_between_iso, CalendarSnapshot};
use crate::config::{parse_hex_rgb, Rgb, Settings, SurfaceStyle, Theme};
use crate::media::{format_duration, MediaController, MediaSnapshot};
use crate::peripherals::{DeviceKind, PeripheralSnapshot};
use crate::platform::{
    cursor_pos, days_in_month, first_weekday_monday_based, indonesian_day_name,
    indonesian_month_full, indonesian_month_short, launch_local_exe, local_datetime,
    open_url_with_browser, primary_monitor_rect, primary_work_area_rect, set_window_desktop_z,
    toggle_or_focus_window, OpenWindow, SystemSnapshot,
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
    BatteryHub,
    Calendar,
    Favorites,
    SearchBar,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 9] = [
        WidgetKind::Clock,
        WidgetKind::Weather,
        WidgetKind::System,
        WidgetKind::Media,
        WidgetKind::Battery,
        WidgetKind::BatteryHub,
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
            Self::BatteryHub => "battery_hub",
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
            Self::BatteryHub => (286, 114),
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
            Self::Media => (164, 100),
            Self::Battery => (78, 96),
            Self::BatteryHub => (180, 92),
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
            Self::BatteryHub => (480, 260),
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
            Self::BatteryHub => s.widget_battery_hub,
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
    RefreshPeripherals,
}

#[derive(Clone)]
enum WidgetAction {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaJump,
    WeatherRefresh,
    PeripheralRefresh,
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
        let defaults = default_layout_rects(settings);

        for kind in WidgetKind::ALL {
            let Some(hwnd) = create_hwnd(&format!("Vesper-RS Widget {}", kind.id())) else {
                continue;
            };
            let (min_w, min_h) = kind.min_size();
            let (max_w, max_h) = kind.max_size();
            let (dx, dy, dw, dh) = *defaults.get(&kind).unwrap_or(&(24, 56, 260, 100));
            let (x, y, w, h) = match settings.widget_rect(kind.id()) {
                Some((sx, sy, sw, sh)) => (
                    sx,
                    sy,
                    sw.unwrap_or(dw).clamp(min_w, max_w),
                    sh.unwrap_or(dh).clamp(min_h, max_h),
                ),
                None => (dx, dy, dw, dh),
            };
            let (cx, cy) = clamp_to_monitor(x, y, w, h, settings);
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
        let defaults = default_layout_rects(settings);
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.kind == kind) {
            let (_, _, dw, dh) = *defaults.get(&kind).unwrap_or(&(0, 0, kind.default_size().0, kind.default_size().1));
            tile.w = dw;
            tile.h = dh;
            let (cx, cy) = clamp_to_monitor(tile.x, tile.y, tile.w, tile.h, settings);
            tile.x = cx;
            tile.y = cy;
            settings.set_widget_rect(kind.id(), tile.x, tile.y, tile.w, tile.h);
            settings.save();
        }
    }

    pub fn reset_all_layouts(&mut self, settings: &mut Settings) {
        let defaults = default_layout_rects(settings);
        settings.widget_layouts.clear();
        for tile in &mut self.tiles {
            let (dx, dy, dw, dh) = *defaults.get(&tile.kind).unwrap_or(&(24, 56, tile.kind.default_size().0, tile.kind.default_size().1));
            let (cx, cy) = clamp_to_monitor(dx, dy, dw, dh, settings);
            tile.x = cx;
            tile.y = cy;
            tile.w = dw;
            tile.h = dh;
            settings.set_widget_rect(tile.kind.id(), cx, cy, dw, dh);
        }
    }

    pub fn hide_tile(&mut self, kind: WidgetKind, settings: &mut Settings) {
        match kind {
            WidgetKind::Clock => settings.widget_clock = false,
            WidgetKind::Weather => settings.widget_weather = false,
            WidgetKind::System => settings.widget_system = false,
            WidgetKind::Media => settings.widget_media = false,
            WidgetKind::Battery => settings.widget_battery = false,
            WidgetKind::BatteryHub => settings.widget_battery_hub = false,
            WidgetKind::Calendar => {
                settings.widget_calendar = false;
                settings.widget_todo = false;
            }
            WidgetKind::Favorites => settings.widget_favorites = false,
            WidgetKind::SearchBar => settings.widget_search_bar = false,
        }
        settings.save();
    }

    pub fn place_widget_by_id(&mut self, id: &str, screen_x: i32, screen_y: i32, settings: &mut Settings) -> Option<WidgetKind> {
        let kind = WidgetKind::ALL.iter().copied().find(|k| k.id() == id)?;
        settings.show_widgets = true;
        match kind {
            WidgetKind::Clock => settings.widget_clock = true,
            WidgetKind::Weather => {
                settings.widget_weather = true;
                settings.weather_enabled = true;
            }
            WidgetKind::System => settings.widget_system = true,
            WidgetKind::Media => settings.widget_media = true,
            WidgetKind::Battery => settings.widget_battery = true,
            WidgetKind::BatteryHub => settings.widget_battery_hub = true,
            WidgetKind::Calendar => settings.widget_calendar = true,
            WidgetKind::Favorites => settings.widget_favorites = true,
            WidgetKind::SearchBar => settings.widget_search_bar = true,
        }
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.kind == kind) {
            let (cx, cy) = clamp_to_monitor(
                screen_x - tile.w / 2,
                screen_y - tile.h / 2,
                tile.w,
                tile.h,
                settings,
            );
            tile.x = cx;
            tile.y = cy;
            settings.set_widget_rect(kind.id(), cx, cy, tile.w, tile.h);
        }
        Some(kind)
    }

    pub fn reload_positions(&mut self, settings: &Settings) {
        let defaults = default_layout_rects(settings);
        for tile in &mut self.tiles {
            let (min_w, min_h) = tile.kind.min_size();
            let (max_w, max_h) = tile.kind.max_size();
            let (dx, dy, dw, dh) = *defaults.get(&tile.kind).unwrap_or(&(24, 56, tile.kind.default_size().0, tile.kind.default_size().1));
            let (x, y, w, h) = match settings.widget_rect(tile.kind.id()) {
                Some((sx, sy, sw, sh)) => (
                    sx,
                    sy,
                    sw.unwrap_or(dw).clamp(min_w, max_w),
                    sh.unwrap_or(dh).clamp(min_h, max_h),
                ),
                None => (dx, dy, dw, dh),
            };
            let (cx, cy) = clamp_to_monitor(x, y, w, h, settings);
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
                            settings,
                        );
                        if settings.widget_layout_mode == "snap" {
                            (nx, ny) = magnetic_snap_pos(nx, ny, tile.w, tile.h, &neighbors);
                            (nx, ny) = clamp_to_monitor(nx, ny, tile.w, tile.h, settings);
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
                WidgetAction::PeripheralRefresh => {
                    ext = WidgetExternalEvent::RefreshPeripherals;
                }
                WidgetAction::LaunchFav(fi) => {
                    if let Some(app) = settings.favorite_apps.get(fi) {
                        if !app.url.trim().is_empty() {
                            let _ = open_url_with_browser(&app.url, &settings.preferred_browser_path);
                        } else if !app.path.trim().is_empty() {
                            if let Some(w) = open_wins.iter().find(|w| {
                                (!w.exe_path.is_empty() && w.exe_path.eq_ignore_ascii_case(&app.path))
                                    || Path::new(&app.path)
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .map_or(false, |st| w.proc_name.eq_ignore_ascii_case(st))
                            }) {
                                toggle_or_focus_window(w.hwnd);
                                return (Some(kind), false, WidgetExternalEvent::None);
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
            let (cx, cy) = clamp_to_monitor(tile.x, tile.y, tile.w, tile.h, settings);
            tile.x = cx;
            tile.y = cy;
            settings.set_widget_rect(tile.kind.id(), tile.x, tile.y, tile.w, tile.h);
            settings.save();
            return Some(tile.kind);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_all(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
        periph: &PeripheralSnapshot,
        cal: &CalendarSnapshot,
    ) {
        self.sync_cover(gfx, media);
        let dragged_kind = self.drag.as_ref().map(|d| d.kind);
        for i in 0..self.tiles.len() {
            if self.tiles[i].visible && Some(self.tiles[i].kind) != dragged_kind {
                self.render_idx(i, gfx, settings, theme, snap, media, weather, periph, cal);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_kind(
        &mut self,
        kind: WidgetKind,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
        periph: &PeripheralSnapshot,
        cal: &CalendarSnapshot,
    ) {
        self.sync_cover(gfx, media);
        if let Some(i) = self.tiles.iter().position(|t| t.kind == kind) {
            if self.tiles[i].visible {
                self.render_idx(i, gfx, settings, theme, snap, media, weather, periph, cal);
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
        periph: &PeripheralSnapshot,
        cal: &CalendarSnapshot,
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
                WidgetKind::BatteryHub => draw_battery_hub_widget(g, wf, hf, sc, surf, theme, periph, &mut zones, hover_idx),
                WidgetKind::Calendar => draw_calendar_todo_widget(g, wf, hf, sc, surf, theme, settings, cal, cal_year, cal_month, &selected_date, &mut zones, hover_idx),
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

fn draw_battery_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    snap: &SystemSnapshot,
) {
    let track = if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) };
    let pct = if snap.has_battery { snap.battery_percent as f32 } else { 100.0 };
    let bcol = if snap.is_charging {
        theme.ok
    } else if pct <= 15.0 {
        theme.danger
    } else if pct <= 25.0 {
        theme.warn
    } else {
        theme.accent
    };
    let rad = ((wf.min(hf * 0.56)) * 0.36).clamp(18.0, 44.0);
    let cx = wf * 0.5;
    let cy = 14.0 + rad;
    g.draw_arc_ring(cx, cy, rad, (4.8 * sc).clamp(4.0, 8.0), pct, track, color_f(bcol, 0.95));
    g.draw_battery_icon(cx - 11.0, cy - 7.0, pct as u8, snap.has_battery, snap.is_charging, surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger);

    let pct_str = if snap.has_battery { format!("{}%", snap.battery_percent) } else { "AC".to_string() };
    g.draw_text(&pct_str, D2D_RECT_F { left: 6.0, top: cy + rad + 4.0, right: wf - 6.0, bottom: hf - 22.0 }, (14.0 * sc).clamp(12.0, 24.0), 2, true, false, TextAlign::Center, color_f(surf.text_primary, 0.98));
    let status = if !snap.has_battery { "AC" } else if snap.is_charging { "Mengisi" } else { "Daya" };
    g.draw_text(status, D2D_RECT_F { left: 6.0, top: hf - 22.0, right: wf - 6.0, bottom: hf - 6.0 }, (10.0 * sc).clamp(9.0, 14.0), 1, false, false, TextAlign::Center, color_f(surf.text_secondary, 0.90));
}

#[allow(clippy::too_many_arguments)]
fn draw_battery_hub_widget(
    g: &mut GfxEngine,
    wf: f32,
    hf: f32,
    sc: f32,
    surf: SurfaceStyle,
    theme: &Theme,
    periph: &PeripheralSnapshot,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let track = if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 28) };
    let hdr_h = 26.0f32;
    g.draw_text(
        "BATTERYHUB",
        D2D_RECT_F { left: 12.0, top: 7.0, right: wf - 66.0, bottom: hdr_h },
        (9.4 * sc).clamp(9.0, 12.0),
        2,
        false,
        false,
        TextAlign::Left,
        color_f(surf.accent_text, 0.92),
    );

    let ref_rc = D2D_RECT_F { left: wf - 62.0, top: 6.0, right: wf - 10.0, bottom: 24.0 };
    let zrf = zones.len();
    zones.push(WidgetZone { rect: ref_rc, action: WidgetAction::PeripheralRefresh });
    let rf_bg = if hover_idx == Some(zrf) {
        color_f(theme.accent, 0.28)
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 14)
    } else {
        rgba_u8(255, 255, 255, 16)
    };
    if let Ok(br) = g.brush(rf_bg) {
        let rr = D2D1_ROUNDED_RECT { rect: ref_rc, radiusX: 8.0, radiusY: 8.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_text(
        "Pindai",
        ref_rc,
        9.4,
        1,
        false,
        false,
        TextAlign::Center,
        color_f(if hover_idx == Some(zrf) { surf.accent_text } else { surf.text_secondary }, 0.94),
    );

    if periph.devices.is_empty() {
        let mid_y = hdr_h + (hf - hdr_h) * 0.5;
        let ic_x = 34.0f32;
        g.draw_arc_ring(ic_x, mid_y, 17.0, 3.2, 0.0, track, color_f(theme.accent, 0.35));
        g.draw_device_icon(DeviceKind::Mouse, ic_x, mid_y, 15.0, color_f(surf.text_muted, 0.90));
        g.draw_text(
            "Belum ada perangkat",
            D2D_RECT_F { left: 60.0, top: mid_y - 16.0, right: wf - 12.0, bottom: mid_y + 1.0 },
            (11.4 * sc).clamp(10.5, 14.0),
            2,
            false,
            false,
            TextAlign::Left,
            color_f(surf.text_primary, 0.94),
        );
        g.draw_text(
            "Bluetooth / Dongle HID - Klik Pindai",
            D2D_RECT_F { left: 60.0, top: mid_y + 1.0, right: wf - 12.0, bottom: mid_y + 18.0 },
            (9.4 * sc).clamp(8.8, 12.0),
            0,
            false,
            false,
            TextAlign::Left,
            color_f(surf.text_secondary, 0.88),
        );
        return;
    }

    let max_items = if hf >= 180.0 { 6 } else if wf >= 240.0 { 3 } else { 2 };
    let count = periph.devices.len().min(max_items);
    let rows = if hf >= 180.0 && count > 3 { 2 } else { 1 };
    let cols = (count + rows - 1) / rows;
    let pad_x = 10.0f32;
    let body_top = hdr_h + 2.0;
    let cell_w = (wf - pad_x * 2.0) / (cols as f32);
    let cell_h = (hf - body_top - 8.0) / (rows as f32);

    if count == 1 && wf >= 210.0 && rows == 1 {
        let d = &periph.devices[0];
        let mid_y = body_top + cell_h * 0.5;
        let rad = (cell_h * 0.38).clamp(18.0, 30.0);
        let cx = 18.0 + rad;
        let rcol = if d.charging { theme.ok } else if d.percent <= 20 { theme.danger } else if d.percent <= 45 { theme.warn } else { theme.ok };
        g.draw_arc_ring(cx, mid_y, rad, (rad * 0.19).clamp(3.6, 5.2), d.percent as f32, track, color_f(rcol, 0.96));
        g.draw_device_icon(d.kind, cx, mid_y, (rad * 0.92).clamp(14.0, 22.0), color_f(surf.text_primary, 0.96));
        let tx = cx + rad + 14.0;
        g.draw_text(
            &d.name,
            D2D_RECT_F { left: tx, top: mid_y - 22.0, right: wf - 12.0, bottom: mid_y - 4.0 },
            (12.2 * sc).clamp(11.0, 16.0),
            2,
            false,
            false,
            TextAlign::Left,
            color_f(surf.text_primary, 0.98),
        );
        let pct_line = if d.charging { format!("{}%  Mengisi", d.percent) } else { format!("{}%", d.percent) };
        g.draw_text(
            &pct_line,
            D2D_RECT_F { left: tx, top: mid_y - 3.0, right: wf - 12.0, bottom: mid_y + 19.0 },
            (14.5 * sc).clamp(12.5, 20.0),
            2,
            true,
            false,
            TextAlign::Left,
            color_f(rcol, 0.98),
        );
        return;
    }

    for (i, d) in periph.devices.iter().take(count).enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x0 = pad_x + (col as f32) * cell_w;
        let y0 = body_top + (row as f32) * cell_h;
        let cx = x0 + cell_w * 0.5;
        let rad = (cell_w.min(cell_h - 30.0) * 0.34).clamp(14.0, 26.0);
        let cy = y0 + rad + 2.0;
        let rcol = if d.charging {
            theme.ok
        } else if d.percent <= 20 {
            theme.danger
        } else if d.percent <= 45 {
            theme.warn
        } else {
            theme.ok
        };
        g.draw_arc_ring(cx, cy, rad, (rad * 0.19).clamp(3.0, 4.8), d.percent as f32, track, color_f(rcol, 0.96));
        g.draw_device_icon(d.kind, cx, cy, (rad * 0.92).clamp(12.0, 20.0), color_f(surf.text_primary, 0.95));
        g.draw_text(
            &format!("{}%", d.percent),
            D2D_RECT_F { left: x0 + 2.0, top: cy + rad + 2.0, right: x0 + cell_w - 2.0, bottom: cy + rad + 17.0 },
            (11.0 * sc).clamp(10.0, 14.0),
            2,
            true,
            false,
            TextAlign::Center,
            color_f(surf.text_primary, 0.98),
        );
        g.draw_text(
            &d.name,
            D2D_RECT_F { left: x0 + 2.0, top: cy + rad + 16.0, right: x0 + cell_w - 2.0, bottom: y0 + cell_h },
            (9.0 * sc).clamp(8.5, 11.2),
            0,
            false,
            false,
            TextAlign::Center,
            color_f(surf.text_secondary, 0.90),
        );
    }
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
    cal: &CalendarSnapshot,
    cal_year: i32,
    cal_month: u32,
    selected_date: &str,
    zones: &mut Vec<WidgetZone>,
    hover_idx: Option<usize>,
) {
    let dt = local_datetime();
    let today_iso = format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
    let ext_col = parse_hex_rgb(&settings.ext_cal_color).unwrap_or(Rgb::new(45, 212, 191));
    let c_far = parse_hex_rgb(&settings.todo_color_far).unwrap_or(Rgb::new(56, 189, 248));
    let c_soon = parse_hex_rgb(&settings.todo_color_soon).unwrap_or(Rgb::new(245, 158, 11));
    let c_urg = parse_hex_rgb(&settings.todo_color_urgent).unwrap_or(Rgb::new(244, 63, 94));
    let show_lower = settings.widget_todo || (settings.ext_cal_enabled && !cal.events_by_date.is_empty());
    let pad = 12.0f32;
    let nav_h = 26.0f32;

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

    let days_hdr = ["Sn", "Sl", "Rb", "Km", "Jm", "Sb", "Mg"];
    let cw = (wf - pad * 2.0) / 7.0;
    for (i, d) in days_hdr.iter().enumerate() {
        let l = pad + (i as f32) * cw;
        g.draw_text(d, D2D_RECT_F { left: l, top: 40.0, right: l + cw, bottom: 56.0 }, (10.0 * sc).clamp(9.0, 14.0), 2, false, false, TextAlign::Center, color_f(surf.text_muted, 0.88));
    }

    let first_col = first_weekday_monday_based(cal_year, cal_month);
    let total_days = days_in_month(cal_year, cal_month);
    let cal_h = if show_lower { (hf * 0.44).clamp(132.0, 210.0) } else { (hf - 68.0).max(132.0) };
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
        let todo_list = settings.todos_by_date.get(&key);
        let has_todo = todo_list.map_or(false, |v| !v.is_empty());
        let has_ext = settings.ext_cal_enabled
            && cal.events_by_date.get(&key).map_or(false, |v| !v.is_empty());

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

        if (has_todo || has_ext) && !is_today {
            let dot_y = t + row_h - 3.0;
            if has_todo && has_ext {
                let todo_col = todo_deadline_dot_color(todo_list, &today_iso, &key, settings, theme, c_far, c_soon, c_urg);
                if let Ok(dbr) = g.brush(color_f(todo_col, 0.96)) {
                    unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.0, y: dot_y }, radiusX: 1.9, radiusY: 1.9 }, &dbr) };
                }
                if let Ok(ebr) = g.brush(color_f(ext_col, 0.96)) {
                    unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 3.0, y: dot_y }, radiusX: 1.9, radiusY: 1.9 }, &ebr) };
                }
            } else if has_todo {
                let todo_col = todo_deadline_dot_color(todo_list, &today_iso, &key, settings, theme, c_far, c_soon, c_urg);
                if let Ok(dbr) = g.brush(color_f(todo_col, 0.96)) {
                    unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: dot_y }, radiusX: 2.1, radiusY: 2.1 }, &dbr) };
                }
            } else if let Ok(ebr) = g.brush(color_f(ext_col, 0.96)) {
                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: dot_y }, radiusX: 2.1, radiusY: 2.1 }, &ebr) };
            }
        }
    }

    if !show_lower {
        return;
    }

    let sep_y = 62.0 + row_h * 6.0;
    if sep_y + 44.0 > hf {
        return;
    }
    if let Ok(sbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 26) } else { rgba_u8(255, 255, 255, 26) }) {
        unsafe { g.rt.DrawLine(D2D_POINT_2F { x: pad, y: sep_y }, D2D_POINT_2F { x: wf - pad, y: sep_y }, &sbr, 1.0, None) };
    }

    let items = settings.todos_by_date.get(selected_date).cloned().unwrap_or_default();
    let ext_events = if settings.ext_cal_enabled {
        cal.events_by_date.get(selected_date).cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    let done_cnt = items.iter().filter(|it| it.done).count();
    let head_y = sep_y + 8.0;
    let hdr_lbl = if !ext_events.is_empty() && !settings.widget_todo {
        format!("JADWAL  {selected_date}")
    } else {
        format!("AGENDA  {selected_date}")
    };
    g.draw_text(&hdr_lbl, D2D_RECT_F { left: pad, top: head_y, right: wf - 84.0, bottom: head_y + 18.0 }, (10.5 * sc).clamp(9.5, 14.0), 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.94));

    if settings.widget_todo {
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
    }

    let mut ty = head_y + 24.0;
    for ev in &ext_events {
        if ty + 23.0 > hf - 10.0 {
            break;
        }
        let row_rc = D2D_RECT_F { left: pad, top: ty, right: wf - pad, bottom: ty + 22.0 };
        if let Ok(br) = g.brush(color_f(ext_col, 0.14)) {
            let rr = D2D1_ROUNDED_RECT { rect: row_rc, radiusX: 6.0, radiusY: 6.0 };
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
        if let Ok(bar) = g.brush(color_f(ext_col, 0.96)) {
            let brc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: pad + 2.0, top: ty + 3.0, right: pad + 5.2, bottom: ty + 19.0 },
                radiusX: 1.6,
                radiusY: 1.6,
            };
            unsafe { g.rt.FillRoundedRectangle(&brc, &bar) };
        }
        let time_w = if ev.all_day { 52.0 } else { 38.0 };
        g.draw_text(
            &ev.time_label,
            D2D_RECT_F { left: pad + 9.0, top: ty, right: pad + 9.0 + time_w, bottom: ty + 22.0 },
            (9.6 * sc).clamp(9.0, 12.5),
            2,
            !ev.all_day,
            false,
            TextAlign::Left,
            color_f(ext_col, 0.98),
        );
        g.draw_text(
            &ev.title,
            D2D_RECT_F { left: pad + 12.0 + time_w, top: ty, right: wf - pad - 6.0, bottom: ty + 22.0 },
            (11.0 * sc).clamp(10.0, 14.5),
            1,
            false,
            false,
            TextAlign::Left,
            color_f(surf.text_primary, 0.96),
        );
        ty += 25.0;
    }

    if !settings.widget_todo {
        return;
    }

    if items.is_empty() && ext_events.is_empty() {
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

#[allow(clippy::too_many_arguments)]
fn todo_deadline_dot_color(
    todos: Option<&Vec<crate::config::TodoItem>>,
    today_iso: &str,
    date_iso: &str,
    settings: &Settings,
    theme: &Theme,
    c_far: Rgb,
    c_soon: Rgb,
    c_urg: Rgb,
) -> Rgb {
    let any_pending = todos.map_or(false, |v| v.iter().any(|t| !t.done));
    if !any_pending {
        return theme.ok;
    }
    match days_between_iso(today_iso, date_iso) {
        Some(d) if d <= settings.todo_urgent_days => c_urg,
        Some(d) if d <= settings.todo_soon_days => c_soon,
        _ => c_far,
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
    } else if low.contains("gmail") || low.contains("mail.google") {
        (Rgb::new(234, 67, 53), "M")
    } else if low.contains("netflix") {
        (Rgb::new(220, 38, 38), "N")
    } else if low.contains("twitch") {
        (Rgb::new(145, 70, 255), "TW")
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
        let drew_ico = if !app.path.is_empty() {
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

fn active_widget_work_rect(settings: &Settings) -> RECT {
    if settings.dock_replace_win_taskbar {
        primary_monitor_rect()
    } else {
        primary_work_area_rect()
    }
}

fn compute_responsive_layout(
    work: RECT,
    show_menubar: bool,
    show_dock: bool,
    dock_h: i32,
    dock_margin: i32,
) -> HashMap<WidgetKind, (i32, i32, i32, i32)> {
    let margin_x = 14;
    let safe_left = work.left + margin_x;
    let safe_right = work.right - margin_x;
    let safe_top = work.top + if show_menubar { 36 } else { 18 };
    let dock_reserve = if show_dock { dock_h.clamp(44, 78) + dock_margin.clamp(0, 28) + 12 } else { 14 };
    let safe_bot = work.bottom - dock_reserve;
    let avail_w = (safe_right - safe_left).max(640);
    let avail_h = (safe_bot - safe_top).max(480);
    let gap = if avail_h < 680 { 8 } else { 10 };

    let mut map = HashMap::new();

    // Right column: Clock, Weather, System, Media+Battery, BatteryHub
    let rw = if avail_w < 1220 { 262 } else { 286 };
    let rx = safe_right - rw;
    let mut clock_h = 102;
    let mut weather_h = 86;
    let mut sys_h = 134;
    let mut media_h = 114;
    let mut bhub_h = 114;
    let total_r = clock_h + weather_h + sys_h + media_h + bhub_h + gap * 4;
    if total_r > avail_h {
        let scale = ((avail_h - gap * 4) as f32 / (total_r - gap * 4) as f32).clamp(0.78, 1.0);
        clock_h = ((clock_h as f32) * scale).round() as i32;
        weather_h = ((weather_h as f32) * scale).round() as i32;
        sys_h = ((sys_h as f32) * scale).round() as i32;
        media_h = ((media_h as f32) * scale).round() as i32;
        bhub_h = ((bhub_h as f32) * scale).round() as i32;
        clock_h = clock_h.clamp(88, 102);
        weather_h = weather_h.clamp(74, 86);
        sys_h = sys_h.clamp(116, 134);
        media_h = media_h.clamp(100, 114);
        bhub_h = bhub_h.clamp(92, 114);
    }

    let mut ry = safe_top;
    map.insert(WidgetKind::Clock, (rx, ry, rw, clock_h));
    ry += clock_h + gap;
    map.insert(WidgetKind::Weather, (rx, ry, rw, weather_h));
    ry += weather_h + gap;
    map.insert(WidgetKind::System, (rx, ry, rw, sys_h));
    ry += sys_h + gap;
    let bat_w = if rw < 274 { 80 } else { 88 };
    let med_w = (rw - bat_w - gap).max(164);
    map.insert(WidgetKind::Media, (rx, ry, med_w, media_h));
    map.insert(WidgetKind::Battery, (rx + med_w + gap, ry, bat_w, media_h));
    ry += media_h + gap;
    let bhub_final_h = bhub_h.min((safe_bot - ry).max(92));
    map.insert(WidgetKind::BatteryHub, (rx, ry, rw, bhub_final_h));

    // Left column: Calendar + Favorites (scaled so they never touch Dock)
    let lw = if avail_w < 1220 { 274 } else { 308 };
    let fav_w = if avail_w < 1220 { 196 } else { 208 };
    let fav_h = ((avail_h as f32) * 0.28).round().clamp(146.0, 198.0) as i32;
    let cal_h = (avail_h - fav_h - gap).clamp(276, 404);
    map.insert(WidgetKind::Calendar, (safe_left, safe_top, lw, cal_h));
    let fav_y = (safe_top + cal_h + gap).min(safe_bot - fav_h);
    map.insert(WidgetKind::Favorites, (safe_left, fav_y, fav_w, fav_h));

    // Top-center SearchBar centered cleanly in the middle corridor below Island
    let mid_l = safe_left + lw + 12;
    let mid_r = rx - 12;
    let mid_avail = mid_r - mid_l;
    let sb_w = if mid_avail >= 264 { mid_avail.min(368) } else { 300 };
    let sb_x = if mid_avail >= 264 {
        mid_l + (mid_avail - sb_w) / 2
    } else {
        safe_left + (avail_w - sb_w) / 2
    };
    let sb_y = safe_top + 26;
    map.insert(WidgetKind::SearchBar, (sb_x, sb_y, sb_w, 88));
    map
}

fn default_layout_rects(settings: &Settings) -> HashMap<WidgetKind, (i32, i32, i32, i32)> {
    let work = active_widget_work_rect(settings);
    compute_responsive_layout(
        work,
        settings.show_menubar,
        settings.show_dock,
        settings.dock_height_px,
        settings.dock_bottom_margin,
    )
}

fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32, settings: &Settings) -> (i32, i32) {
    let work = active_widget_work_rect(settings);
    let min_x = work.left + 6;
    let max_x = (work.right - w - 6).max(min_x);
    let min_y = work.top + if settings.show_menubar { 30 } else { 6 };
    let dock_pad = if settings.show_dock {
        settings.dock_height_px.clamp(44, 78) + settings.dock_bottom_margin.clamp(0, 28) + 8
    } else {
        8
    };
    let max_y = (work.bottom - dock_pad - h).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
        a.0 < b.0 + b.2 && a.0 + a.2 > b.0 && a.1 < b.1 + b.3 && a.1 + a.3 > b.1
    }

    #[test]
    fn responsive_default_layout_never_overlaps() {
        let cases = [
            RECT { left: 0, top: 0, right: 1280, bottom: 720 },
            RECT { left: 0, top: 0, right: 1366, bottom: 768 },
            RECT { left: 64, top: 0, right: 1536, bottom: 864 },
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
        ];
        for work in cases {
            let layout = compute_responsive_layout(work, true, true, 54, 6);
            let dock_top = work.bottom - 54 - 6 - 12;
            let entries: Vec<(WidgetKind, (i32, i32, i32, i32))> = layout.into_iter().collect();
            for &(k, r) in &entries {
                assert!(r.0 >= work.left + 10, "{:?} out of left margin on {:?}", k, work);
                assert!(r.0 + r.2 <= work.right - 10, "{:?} out of right margin on {:?}", k, work);
                assert!(r.1 + r.3 <= dock_top + 4, "{:?} collides with dock on {:?}: bot={} dock={}", k, work, r.1 + r.3, dock_top);
            }
            for i in 0..entries.len() {
                for j in (i + 1)..entries.len() {
                    assert!(
                        !rects_overlap(entries[i].1, entries[j].1),
                        "Overlap between {:?} and {:?} on {:?}",
                        entries[i].0,
                        entries[j].0,
                        work
                    );
                }
            }
        }
    }
}
