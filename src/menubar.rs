use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetWindowPos, ShowWindow, IDC_ARROW, IDC_HAND,
    IDC_SIZEALL, IDC_SIZENWSE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_APP,
};

use crate::audio::{capture_audio_snapshot, set_master_volume, toggle_master_mute};
use crate::config::{default_quick_panel_tiles, QuickPanelTile, Rgb, Settings, Theme};
use crate::dock::local_hhmm;
use crate::media::MediaSnapshot;
use crate::peripherals::{DeviceKind, PeripheralSnapshot};
use crate::platform::{
    capture_blurred_screen_region, cursor_pos, get_display_brightness, indonesian_day_name,
    indonesian_month_short, is_foreground_overlapping_top_bar, list_running_tray_apps,
    local_datetime, open_shell_item, primary_dpi_scale, primary_monitor_rect,
    primary_work_area_rect, raise_topmost, set_display_brightness, SystemSnapshot, TrayAppItem,
    TrayItemKind,
};
use crate::render::{color_f, rgba_u8, DecodedImage, GfxEngine, LayeredSurface, TextAlign};

pub const MENUBAR_H: i32 = 28;
const DROPDOWN_MAX_H: i32 = 640;
const QP_CELL_W: f32 = 73.0;
const QP_CELL_H: f32 = 58.0;
const QP_GAP: f32 = 10.0;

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
    TriggerTrayItem(usize),
    OpenQuickSettings,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    RefreshPeripherals,
    ReloadSettings,
    QuitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenMenu {
    None,
    Vesper,
    Window,
    View,
    TrayOverflow,
    QuickControlCenter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CcSlider {
    Brightness,
    Volume,
}

#[derive(Debug, Clone, Copy)]
enum QpDrag {
    Move { tile_idx: usize },
    Resize { tile_idx: usize, start_x: f32, start_y: f32, orig_w: u8, orig_h: u8, moved: bool },
}

#[derive(Clone)]
enum BarAction {
    ToggleMenu(OpenMenu),
    Emit(MenuBarEvent),
    EmitKeepOpen(MenuBarEvent),
    Slider(CcSlider, f32, f32),
    ToggleMute,
    OpenUrl(&'static str),
    ToggleQpEditMode,
    QpResetDefault,
    QpRemoveTile(usize),
    QpAddTile(&'static str),
    QpResizeTile(usize),
    QpMoveTile(usize),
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
    dodged: bool,
    dodge_y_offset: f32,
    target_dodge_y: f32,
    last_x: i32,
    last_y: i32,
    open_menu: OpenMenu,
    active_app: String,
    active_hwnd: isize,
    tray_items: Vec<TrayAppItem>,
    tray_icons: Vec<Option<DecodedImage>>,
    tray_icons_dirty: bool,
    cc_brightness: u8,
    cc_volume: u8,
    cc_muted: bool,
    cc_slider_drag: Option<(CcSlider, f32, f32)>,
    cc_edit_mode: bool,
    qp_drag: Option<QpDrag>,
    qp_tile_rects: Vec<(usize, D2D_RECT_F)>,
    cc_cover_key: String,
    cc_cover_img: Option<DecodedImage>,
    cc_blur_img: Option<DecodedImage>,
    cc_blur_rect: (i32, i32, i32, i32),
    zones: Vec<BarZone>,
    hover_idx: Option<usize>,
}

impl TopMenuBar {
    pub fn new(hwnd: HWND, visible: bool) -> Self {
        let mon = primary_monitor_rect();
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            visible,
            appbar_registered: false,
            dodged: false,
            dodge_y_offset: 0.0,
            target_dodge_y: 0.0,
            last_x: mon.left,
            last_y: mon.top,
            open_menu: OpenMenu::None,
            active_app: "Vesper".to_string(),
            active_hwnd: 0,
            tray_items: Vec::new(),
            tray_icons: Vec::new(),
            tray_icons_dirty: false,
            cc_brightness: 80,
            cc_volume: 65,
            cc_muted: false,
            cc_slider_drag: None,
            cc_edit_mode: false,
            qp_drag: None,
            qp_tile_rects: Vec::new(),
            cc_cover_key: String::new(),
            cc_cover_img: None,
            cc_blur_img: None,
            cc_blur_rect: (0, 0, 0, 0),
            zones: Vec::new(),
            hover_idx: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.cc_slider_drag.is_some() || self.qp_drag.is_some()
    }

    pub fn tray_item(&self, idx: usize) -> Option<&TrayAppItem> {
        self.tray_items.get(idx)
    }

    pub fn tray_item_at(&self, x: f32, y: f32) -> Option<TrayAppItem> {
        if self.open_menu != OpenMenu::TrayOverflow {
            return None;
        }
        for z in &self.zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                if let BarAction::Emit(MenuBarEvent::TriggerTrayItem(idx)) = z.action {
                    return self.tray_items.get(idx).cloned();
                }
            }
        }
        None
    }

    pub fn refresh_tray(&mut self, own_pid: u32) {
        if self.open_menu == OpenMenu::TrayOverflow {
            self.tray_items = list_running_tray_apps(own_pid);
            self.tray_icons_dirty = true;
            self.hover_idx = None;
        }
    }

    fn sync_appbar(&mut self, enable: bool) {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: WM_APP + 21,
            uEdge: ABE_TOP,
            ..Default::default()
        };
        if enable {
            let mon = primary_monitor_rect();
            let scale = primary_dpi_scale();
            let phys_h = ((MENUBAR_H as f32) * scale).round() as i32;
            abd.rc = RECT {
                left: ((mon.left as f32) * scale).round() as i32,
                top: ((mon.top as f32) * scale).round() as i32,
                right: ((mon.right as f32) * scale).round() as i32,
                bottom: ((mon.top as f32) * scale).round() as i32 + phys_h,
            };
            unsafe {
                if !self.appbar_registered {
                    SHAppBarMessage(ABM_NEW, &mut abd);
                    self.appbar_registered = true;
                }
                SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                abd.rc.bottom = abd.rc.top + phys_h;
                SHAppBarMessage(ABM_SETPOS, &mut abd);
            }
        } else if self.appbar_registered {
            unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut abd);
            }
            self.appbar_registered = false;
        }
    }

    pub fn set_appbar_enabled(&mut self, enable: bool) {
        if enable != self.appbar_registered {
            self.sync_appbar(enable);
        }
    }

    pub fn set_visible(&mut self, vis: bool) {
        let changed = self.visible != vis;
        self.visible = vis;
        if !vis {
            self.open_menu = OpenMenu::None;
            self.dodged = false;
            self.dodge_y_offset = 0.0;
            self.target_dodge_y = 0.0;
        }
        if !changed {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if vis {
            raise_topmost(self.hwnd);
        }
    }

    pub fn update_dodge(&mut self, own_pid: u32) -> bool {
        if !self.visible || self.open_menu != OpenMenu::None {
            if self.dodged {
                self.dodged = false;
                self.target_dodge_y = 0.0;
                return true;
            }
            return false;
        }
        let mon = primary_monitor_rect();
        let pt = cursor_pos();
        let overlapped = is_foreground_overlapping_top_bar(MENUBAR_H, own_pid);
        let in_close_corner = pt.x >= mon.right - 200 && pt.y <= mon.top + 48;
        let peek_top_left = pt.y <= mon.top + 2 && pt.x >= mon.left && pt.x <= mon.left + 260;
        let inside_bar = !self.dodged
            && !in_close_corner
            && pt.y >= mon.top
            && pt.y <= mon.top + MENUBAR_H + 4
            && pt.x >= mon.left
            && pt.x <= mon.right;

        let want_dodge = overlapped && !peek_top_left && !inside_bar;
        if want_dodge != self.dodged {
            self.dodged = want_dodge;
            self.target_dodge_y = if want_dodge { -(MENUBAR_H as f32) - 4.0 } else { 0.0 };
            if !want_dodge {
                raise_topmost(self.hwnd);
            }
            return true;
        }
        false
    }

    pub fn step_animation(&mut self, animate: bool) {
        let diff = self.target_dodge_y - self.dodge_y_offset;
        if diff.abs() < 0.8 {
            if self.dodge_y_offset != self.target_dodge_y {
                self.dodge_y_offset = self.target_dodge_y;
                self.reposition_only();
            }
        } else {
            if animate {
                self.dodge_y_offset += diff * 0.45;
            } else {
                self.dodge_y_offset = self.target_dodge_y;
            }
            self.reposition_only();
        }
    }

    fn reposition_only(&self) {
        if !self.visible || self.hwnd.0.is_null() {
            return;
        }
        let draw_y = self.last_y + self.dodge_y_offset.round() as i32;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND::default(),
                self.last_x,
                draw_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }

    pub fn set_active_app(&mut self, name: String, hwnd: isize) -> bool {
        if self.active_app != name || self.active_hwnd != hwnd {
            self.active_app = name;
            self.active_hwnd = hwnd;
            if self.open_menu != OpenMenu::None && !self.cc_edit_mode {
                self.open_menu = OpenMenu::None;
                self.qp_drag = None;
                self.hover_idx = None;
            }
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
            self.cc_edit_mode = false;
            self.qp_drag = None;
            self.hover_idx = None;
            return true;
        }
        false
    }

    pub fn apply_cursor(&self) {
        let cid = match self.qp_drag {
            Some(QpDrag::Resize { .. }) => IDC_SIZENWSE,
            Some(QpDrag::Move { .. }) => IDC_SIZEALL,
            None => {
                if let Some(hi) = self.hover_idx {
                    match self.zones.get(hi).map(|z| &z.action) {
                        Some(BarAction::QpResizeTile(_)) => IDC_SIZENWSE,
                        Some(BarAction::QpMoveTile(_)) => IDC_SIZEALL,
                        Some(BarAction::CloseMenu) => IDC_ARROW,
                        _ => IDC_HAND,
                    }
                } else if self.cc_slider_drag.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                }
            }
        };
        unsafe {
            if let Ok(c) = LoadCursorW(None, cid) {
                SetCursor(c);
            }
        }
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32, settings: &mut Settings) -> bool {
        if let Some((kind, l, r)) = self.cc_slider_drag {
            let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
            let pct = (ratio * 100.0).round() as u8;
            match kind {
                CcSlider::Brightness => {
                    let b = pct.clamp(5, 100);
                    if b != self.cc_brightness {
                        self.cc_brightness = b;
                        set_display_brightness(b);
                        return true;
                    }
                }
                CcSlider::Volume => {
                    if pct != self.cc_volume || self.cc_muted {
                        self.cc_volume = pct;
                        self.cc_muted = pct == 0;
                        set_master_volume(pct);
                        return true;
                    }
                }
            }
            return false;
        }
        if let Some(drag) = self.qp_drag {
            match drag {
                QpDrag::Move { tile_idx } => {
                    for &(other_idx, rc) in &self.qp_tile_rects {
                        if other_idx != tile_idx
                            && x >= rc.left
                            && x <= rc.right
                            && y >= rc.top
                            && y <= rc.bottom
                            && tile_idx < settings.quick_panel_tiles.len()
                            && other_idx < settings.quick_panel_tiles.len()
                        {
                            let item = settings.quick_panel_tiles.remove(tile_idx);
                            settings.quick_panel_tiles.insert(other_idx, item);
                            self.qp_drag = Some(QpDrag::Move { tile_idx: other_idx });
                            return true;
                        }
                    }
                    return false;
                }
                QpDrag::Resize { tile_idx, start_x, start_y, orig_w, orig_h, .. } => {
                    let dx = x - start_x;
                    let dy = y - start_y;
                    if dx.abs() > 6.0 || dy.abs() > 6.0 {
                        self.qp_drag = Some(QpDrag::Resize {
                            tile_idx,
                            start_x,
                            start_y,
                            orig_w,
                            orig_h,
                            moved: true,
                        });
                    }
                    if let Some(tile) = settings.quick_panel_tiles.get_mut(tile_idx) {
                        let allowed = allowed_sizes_for(&tile.id);
                        let dw_cells = (dx / (QP_CELL_W * 0.6)).round() as i32;
                        let dh_cells = (dy / (QP_CELL_H * 0.65)).round() as i32;
                        let want_w = (orig_w as i32 + dw_cells).clamp(1, 4) as u8;
                        let want_h = (orig_h as i32 + dh_cells).clamp(1, 2) as u8;
                        let best = allowed
                            .iter()
                            .copied()
                            .min_by_key(|&(aw, ah)| {
                                (aw as i32 - want_w as i32).abs() * 2 + (ah as i32 - want_h as i32).abs() * 3
                            })
                            .unwrap_or((orig_w, orig_h));
                        if tile.span_w != best.0 || tile.span_h != best.1 {
                            tile.span_w = best.0;
                            tile.span_h = best.1;
                            return true;
                        }
                    }
                    return false;
                }
            }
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

    pub fn on_left_down(&mut self, x: f32, y: f32, settings: &mut Settings) -> bool {
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    BarAction::Slider(kind, l, r) => {
                        self.cc_slider_drag = Some((kind, l, r));
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u8;
                        match kind {
                            CcSlider::Brightness => {
                                let b = pct.clamp(5, 100);
                                self.cc_brightness = b;
                                set_display_brightness(b);
                            }
                            CcSlider::Volume => {
                                self.cc_volume = pct;
                                self.cc_muted = pct == 0;
                                set_master_volume(pct);
                            }
                        }
                        return true;
                    }
                    BarAction::QpResizeTile(idx) => {
                        if let Some(t) = settings.quick_panel_tiles.get(idx) {
                            self.qp_drag = Some(QpDrag::Resize {
                                tile_idx: idx,
                                start_x: x,
                                start_y: y,
                                orig_w: t.span_w,
                                orig_h: t.span_h,
                                moved: false,
                            });
                            unsafe {
                                let _ = SetCapture(self.hwnd);
                            }
                            self.apply_cursor();
                            return true;
                        }
                    }
                    BarAction::QpMoveTile(idx) => {
                        self.qp_drag = Some(QpDrag::Move { tile_idx: idx });
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        self.apply_cursor();
                        return true;
                    }
                    BarAction::CloseMenu => {
                        if self.cc_edit_mode {
                            settings.save();
                        }
                        self.open_menu = OpenMenu::None;
                        self.cc_edit_mode = false;
                        self.qp_drag = None;
                        self.hover_idx = None;
                        return true;
                    }
                    _ => break,
                }
            }
        }
        false
    }

    pub fn on_left_up(&mut self, settings: &mut Settings) -> bool {
        if self.cc_slider_drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            return true;
        }
        if let Some(drag) = self.qp_drag.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if let QpDrag::Resize { tile_idx, moved: false, .. } = drag {
                if let Some(tile) = settings.quick_panel_tiles.get_mut(tile_idx) {
                    let allowed = allowed_sizes_for(&tile.id);
                    let pos = allowed.iter().position(|&(w, h)| w == tile.span_w && h == tile.span_h).unwrap_or(0);
                    let next = allowed[(pos + 1) % allowed.len()];
                    tile.span_w = next.0;
                    tile.span_h = next.1;
                }
            }
            settings.save();
            self.apply_cursor();
            return true;
        }
        false
    }

    pub fn on_left_click(&mut self, x: f32, y: f32, own_pid: u32, settings: &mut Settings) -> (bool, MenuBarEvent) {
        if self.on_left_up(settings) {
            return (true, MenuBarEvent::None);
        }
        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    BarAction::ToggleMenu(m) => {
                        self.open_menu = if self.open_menu == m { OpenMenu::None } else { m };
                        self.cc_edit_mode = false;
                        self.qp_drag = None;
                        if self.open_menu == OpenMenu::TrayOverflow {
                            self.tray_items = list_running_tray_apps(own_pid);
                            self.tray_icons_dirty = true;
                        } else if self.open_menu == OpenMenu::QuickControlCenter {
                            self.cc_brightness = get_display_brightness();
                            let aud = capture_audio_snapshot();
                            self.cc_volume = aud.master_pct;
                            self.cc_muted = aud.master_muted;
                            let mon = primary_monitor_rect();
                            let mon_w = (mon.right - mon.left).max(640);
                            let cap_w = 640i32.min(mon_w);
                            let cap_x = (mon.right - cap_w).max(mon.left);
                            let cap_y = mon.top + MENUBAR_H;
                            let cap_h = DROPDOWN_MAX_H.min((mon.bottom - cap_y).max(200));
                            self.cc_blur_img = capture_blurred_screen_region(cap_x, cap_y, cap_w, cap_h)
                                .map(|(width, height, bgra)| DecodedImage { width, height, bgra });
                            self.cc_blur_rect = (cap_x - mon.left, MENUBAR_H, cap_w, cap_h);
                        }
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::Emit(ev) => {
                        self.open_menu = OpenMenu::None;
                        self.cc_edit_mode = false;
                        self.hover_idx = None;
                        return (true, ev);
                    }
                    BarAction::EmitKeepOpen(ev) => {
                        return (true, ev);
                    }
                    BarAction::Slider(_, _, _) | BarAction::QpMoveTile(_) | BarAction::QpResizeTile(_) => {
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::ToggleMute => {
                        toggle_master_mute();
                        let aud = capture_audio_snapshot();
                        self.cc_volume = aud.master_pct;
                        self.cc_muted = aud.master_muted;
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::OpenUrl(uri) => {
                        let _ = open_shell_item(uri);
                        self.open_menu = OpenMenu::None;
                        self.cc_edit_mode = false;
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::ToggleQpEditMode => {
                        self.cc_edit_mode = !self.cc_edit_mode;
                        if !self.cc_edit_mode {
                            settings.save();
                        }
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::QpResetDefault => {
                        settings.quick_panel_tiles = default_quick_panel_tiles();
                        settings.save();
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::QpRemoveTile(idx) => {
                        if settings.quick_panel_tiles.len() > 1 && idx < settings.quick_panel_tiles.len() {
                            settings.quick_panel_tiles.remove(idx);
                            settings.save();
                        }
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::QpAddTile(id) => {
                        if !settings.quick_panel_tiles.iter().any(|t| t.id == id) {
                            let (dw, dh) = default_size_for(id);
                            settings.quick_panel_tiles.push(QuickPanelTile {
                                id: id.to_string(),
                                span_w: dw,
                                span_h: dh,
                            });
                            if id == "battery_hub" && !settings.show_peripheral_battery {
                                settings.show_peripheral_battery = true;
                            }
                            settings.save();
                            if id == "battery_hub" {
                                return (true, MenuBarEvent::RefreshPeripherals);
                            }
                        }
                        return (true, MenuBarEvent::None);
                    }
                    BarAction::CloseMenu => {
                        if self.cc_edit_mode {
                            settings.save();
                        }
                        self.open_menu = OpenMenu::None;
                        self.cc_edit_mode = false;
                        self.hover_idx = None;
                        return (true, MenuBarEvent::None);
                    }
                }
            }
        }
        if self.open_menu != OpenMenu::None {
            if self.cc_edit_mode {
                settings.save();
            }
            self.open_menu = OpenMenu::None;
            self.cc_edit_mode = false;
            return (true, MenuBarEvent::None);
        }
        (false, MenuBarEvent::None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        periph: &PeripheralSnapshot,
    ) {
        if !self.visible {
            return;
        }
        if self.tray_icons_dirty {
            self.tray_icons = self
                .tray_items
                .iter()
                .map(|it| {
                    if it.icon_png.is_empty() {
                        None
                    } else {
                        gfx.decode_image_pixels(&it.icon_png)
                    }
                })
                .collect();
            self.tray_icons_dirty = false;
        }
        if let Some(sel) = &media.selected {
            let ck = format!("{}|{}|{}|{}", sel.app_id, sel.artist, sel.title, sel.art_bytes.len());
            if ck != self.cc_cover_key {
                let dec = gfx.decode_image_pixels(&sel.art_bytes);
                if dec.is_some() || sel.art_bytes.is_empty() {
                    self.cc_cover_key = ck;
                    self.cc_cover_img = dec;
                }
            }
        } else if !self.cc_cover_key.is_empty() {
            self.cc_cover_key.clear();
            self.cc_cover_img = None;
        }
        let mon = primary_monitor_rect();
        let work = primary_work_area_rect();
        let bar_left = if settings.dock_replace_win_taskbar { mon.left } else { work.left };
        let bar_right = if settings.dock_replace_win_taskbar { mon.right } else { work.right };
        let mon_w = (bar_right - bar_left).max(640);
        let bar_h = MENUBAR_H;
        let mon_h = (mon.bottom - mon.top).max(bar_h + DROPDOWN_MAX_H);
        let win_h = if self.open_menu != OpenMenu::None {
            mon_h
        } else {
            bar_h
        };
        let wf = mon_w as f32;
        let bh = bar_h as f32;
        let win_hf = win_h as f32;

        let open_menu = self.open_menu;
        let hover_idx = self.hover_idx;
        let active_app = self.active_app.clone();
        let active_hwnd = self.active_hwnd;
        let tray_items = self.tray_items.clone();
        let tray_icons = self.tray_icons.clone();
        let cc_brightness = self.cc_brightness;
        let cc_volume = self.cc_volume;
        let cc_muted = self.cc_muted;
        let cc_edit_mode = self.cc_edit_mode;
        let qp_dragging_idx = match self.qp_drag {
            Some(QpDrag::Move { tile_idx }) | Some(QpDrag::Resize { tile_idx, .. }) => Some(tile_idx),
            None => None,
        };
        let cc_cover = self.cc_cover_img.clone();
        let cc_blur = self.cc_blur_img.clone();
        let cc_blur_rect = self.cc_blur_rect;
        let mut zones: Vec<BarZone> = Vec::new();
        let mut new_tile_rects: Vec<(usize, D2D_RECT_F)> = Vec::new();

        let draw_y = mon.top + self.dodge_y_offset.round() as i32;
        self.last_x = bar_left;
        self.last_y = mon.top;
        self.surface.present(gfx, self.hwnd, bar_left, draw_y, mon_w, win_h, |g| {
            if open_menu != OpenMenu::None {
                if let Ok(dbr) = g.brush(rgba_u8(0, 0, 0, 1)) {
                    let dismiss_rc = D2D_RECT_F { left: 0.0, top: bh, right: wf, bottom: win_hf };
                    unsafe { g.rt.FillRectangle(&dismiss_rc, &dbr) };
                }
            }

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
            draw_bar_chip(g, app_rc, hover_idx == Some(za) || open_menu == OpenMenu::Window, surf.is_light, theme.accent);
            g.draw_text(&active_app, app_rc, 12.0, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.98));
            lx = app_rc.right + 4.0;

            let view_rc = D2D_RECT_F { left: lx, top: 3.0, right: lx + 52.0, bottom: bh - 3.0 };
            let zvw = zones.len();
            zones.push(BarZone { rect: view_rc, action: BarAction::ToggleMenu(OpenMenu::View) });
            draw_bar_chip(g, view_rc, hover_idx == Some(zvw) || open_menu == OpenMenu::View, surf.is_light, theme.accent);
            g.draw_text("View", view_rc, 11.8, 1, false, false, TextAlign::Center, color_f(surf.text_primary, 0.90));
            let menu_x_map = [
                (OpenMenu::Vesper, v_rc.left),
                (OpenMenu::Window, app_rc.left),
                (OpenMenu::View, view_rc.left),
            ];

            // === RIGHT STATUS CLUSTER ===
            let mut rx = wf - 10.0;

            // Direct Power / Quit Vesper button
            let pw_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zpw = zones.len();
            zones.push(BarZone { rect: pw_rc, action: BarAction::Emit(MenuBarEvent::QuitApp) });
            let pw_hov = hover_idx == Some(zpw);
            if pw_hov {
                if let Ok(br) = g.brush(color_f(theme.danger, 0.85)) {
                    let rr = D2D1_ROUNDED_RECT { rect: pw_rc, radiusX: 6.0, radiusY: 6.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
            }
            draw_power_icon(
                g,
                (pw_rc.left + pw_rc.right) * 0.5,
                bh * 0.5,
                if pw_hov { rgba_u8(255, 255, 255, 250) } else { color_f(theme.danger, 0.90) },
            );
            rx = pw_rc.left - 4.0;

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

            // Control Center button (opens macOS-style Quick Control Center popover!)
            let cc_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let zcc = zones.len();
            zones.push(BarZone { rect: cc_rc, action: BarAction::ToggleMenu(OpenMenu::QuickControlCenter) });
            draw_bar_chip(g, cc_rc, hover_idx == Some(zcc) || open_menu == OpenMenu::QuickControlCenter, surf.is_light, theme.accent);
            draw_cc_toggles_icon(g, (cc_rc.left + cc_rc.right) * 0.5, bh * 0.5, color_f(surf.text_primary, 0.94));
            let cc_anchor_x = (cc_rc.left + cc_rc.right) * 0.5;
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

            // System Tray Overflow (^) button
            let tr_rc = D2D_RECT_F { left: rx - 26.0, top: 3.0, right: rx, bottom: bh - 3.0 };
            let ztr = zones.len();
            zones.push(BarZone { rect: tr_rc, action: BarAction::ToggleMenu(OpenMenu::TrayOverflow) });
            draw_bar_chip(g, tr_rc, hover_idx == Some(ztr) || open_menu == OpenMenu::TrayOverflow, surf.is_light, theme.accent);
            draw_chevron_icon(
                g,
                (tr_rc.left + tr_rc.right) * 0.5,
                bh * 0.5,
                open_menu == OpenMenu::TrayOverflow,
                color_f(surf.text_primary, 0.94),
            );
            let tray_anchor_x = (tr_rc.left + tr_rc.right) * 0.5;
            rx = tr_rc.left - 4.0;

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

            // === DROPDOWN MENU / SYSTEM TRAY POPOVER ===
            if open_menu == OpenMenu::TrayOverflow {
                let cols = 5usize;
                let cell = 44.0f32;
                let gap = 6.0f32;
                let pad = 12.0f32;
                let rows = ((tray_items.len().max(1) + cols - 1) / cols).clamp(1, 3);
                let pop_w = pad * 2.0 + (cols as f32) * cell + ((cols - 1) as f32) * gap;
                let pop_h = 26.0 + (rows as f32) * cell + ((rows - 1) as f32) * gap + 42.0;
                let pop_l = (tray_anchor_x - pop_w * 0.5).clamp(12.0, wf - pop_w - 12.0);
                let drc = D2D_RECT_F {
                    left: pop_l,
                    top: bh + 6.0,
                    right: pop_l + pop_w,
                    bottom: bh + 6.0 + pop_h,
                };
                let mut tray_surf = surf;
                tray_surf.alpha = tray_surf.alpha.max(226);
                g.draw_liquid_glass_panel(drc, 14.0, tray_surf, theme.accent, theme.glass_sheen, 18, false);

                let mut hovered_tip = "Ikon Tersembunyi (Klik kanan: Tutup)".to_string();
                let grid_top = drc.top + 28.0;
                let base_zi = zones.len();
                for (i, item) in tray_items.iter().take(15).enumerate() {
                    if hover_idx == Some(base_zi + i) {
                        hovered_tip = format!("{}  (Klik kanan: Tutup)", item.name);
                    }
                }
                g.draw_text(
                    &hovered_tip,
                    D2D_RECT_F { left: drc.left + pad, top: drc.top + 6.0, right: drc.right - pad, bottom: drc.top + 24.0 },
                    10.8,
                    2,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(tray_surf.text_secondary, 0.94),
                );

                for (i, item) in tray_items.iter().take(15).enumerate() {
                    let c = i % cols;
                    let r = i / cols;
                    let x0 = drc.left + pad + (c as f32) * (cell + gap);
                    let y0 = grid_top + (r as f32) * (cell + gap);
                    let rc = D2D_RECT_F { left: x0, top: y0, right: x0 + cell, bottom: y0 + cell };
                    let zi = zones.len();
                    zones.push(BarZone { rect: rc, action: BarAction::Emit(MenuBarEvent::TriggerTrayItem(i)) });
                    let hov = hover_idx == Some(zi);
                    let bg = if hov {
                        color_f(theme.accent, 0.26)
                    } else if tray_surf.is_light {
                        rgba_u8(15, 23, 42, 12)
                    } else {
                        rgba_u8(255, 255, 255, 10)
                    };
                    if let Ok(br) = g.brush(bg) {
                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if hov {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.78)) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
                        }
                    }

                    let ico_rc = D2D_RECT_F { left: x0 + 10.0, top: y0 + 10.0, right: x0 + cell - 10.0, bottom: y0 + cell - 10.0 };
                    let mut drew = false;
                    if let Some(Some(dec)) = tray_icons.get(i) {
                        g.draw_decoded_image_rounded(dec, ico_rc, 5.0);
                        drew = true;
                    }
                    if !drew && !item.exe_path.is_empty() {
                        if let Some(bmp) = g.exe_icon_bitmap(&item.exe_path) {
                            g.draw_bitmap(&bmp, ico_rc);
                            drew = true;
                        }
                    }
                    if !drew {
                        match item.kind {
                            TrayItemKind::SafeRemoveUsb => {
                                draw_usb_icon(g, x0 + cell * 0.5, y0 + cell * 0.5, color_f(tray_surf.text_primary, 0.94));
                            }
                            TrayItemKind::WindowsSecurity => {
                                draw_shield_icon(g, x0 + cell * 0.5, y0 + cell * 0.5, color_f(theme.accent, 0.95));
                            }
                            _ => {
                                let ch = item.name.chars().take(1).collect::<String>().to_uppercase();
                                g.draw_text(&ch, rc, 15.0, 2, false, false, TextAlign::Center, color_f(tray_surf.text_primary, 0.96));
                            }
                        }
                    }
                }

                let foot_y = drc.bottom - 32.0;
                let qs_rc = D2D_RECT_F { left: drc.left + pad, top: foot_y, right: drc.right - pad, bottom: drc.bottom - 8.0 };
                let zqs = zones.len();
                zones.push(BarZone { rect: qs_rc, action: BarAction::Emit(MenuBarEvent::OpenQuickSettings) });
                draw_cc_mini_btn(g, qs_rc, "Quick Settings Windows (Wi-Fi / Bluetooth)", hover_idx == Some(zqs), false, tray_surf, theme);

                zones.push(BarZone {
                    rect: D2D_RECT_F { left: 0.0, top: bh, right: wf, bottom: win_hf },
                    action: BarAction::CloseMenu,
                });
            } else if open_menu == OpenMenu::QuickControlCenter {
                let grid_w = 4.0 * QP_CELL_W + 3.0 * QP_GAP; // 322px
                let pop_l = (cc_anchor_x - grid_w * 0.72).clamp(274.0, wf - grid_w - 14.0);
                let top_y = bh + 10.0;
                let x1 = pop_l + grid_w;
                let mac_blue = Rgb::new(10, 132, 255);

                let (packed, grid_h) = pack_qp_tiles(
                    &settings.quick_panel_tiles,
                    pop_l,
                    top_y,
                    settings.show_peripheral_battery,
                    cc_edit_mode,
                );
                for pt in &packed {
                    new_tile_rects.push((pt.idx, pt.rect));
                }

                // === REAL FROSTED BLUR BACKDROP BEHIND QUICK PANEL ===
                let bot_y = top_y + grid_h + QP_GAP;
                let qp_bg_rc = D2D_RECT_F {
                    left: pop_l - 12.0,
                    top: top_y - 10.0,
                    right: x1 + 12.0,
                    bottom: bot_y + 42.0,
                };
                draw_frosted_blur_backdrop(g, qp_bg_rc, 26.0, cc_blur.as_ref(), cc_blur_rect, surf);

                // === EDIT MODE: LEFT SIDE "TAMBAH KONTROL" LIBRARY PANEL (like ABRA 0.4.0!) ===
                if cc_edit_mode {
                    let lib_w = 252.0f32;
                    let lib_l = (pop_l - lib_w - 22.0).max(12.0);
                    let lib_h = (grid_h + 52.0).clamp(320.0, 480.0);
                    let lib_rc = D2D_RECT_F {
                        left: lib_l,
                        top: top_y - 10.0,
                        right: lib_l + lib_w,
                        bottom: top_y - 10.0 + lib_h,
                    };
                    draw_frosted_blur_backdrop(g, lib_rc, 24.0, cc_blur.as_ref(), cc_blur_rect, surf);
                    let lib_surf = surf;

                    g.draw_text(
                        "Atur Quick Panel",
                        D2D_RECT_F { left: lib_l + 16.0, top: top_y + 12.0, right: lib_l + lib_w - 14.0, bottom: top_y + 30.0 },
                        13.0,
                        2,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(lib_surf.text_primary, 0.98),
                    );
                    g.draw_text(
                        "Seret ubin untuk ubah urutan, sudut untuk ukuran",
                        D2D_RECT_F { left: lib_l + 16.0, top: top_y + 30.0, right: lib_l + lib_w - 14.0, bottom: top_y + 44.0 },
                        9.2,
                        0,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(lib_surf.text_muted, 0.92),
                    );

                    let all_catalog: [(&str, &str); 12] = [
                        ("media", "Now Playing"),
                        ("wifi", "Wi-Fi"),
                        ("bluetooth", "Bluetooth"),
                        ("quick_panel", "Quick Panel"),
                        ("island", "Dynamic Island"),
                        ("widgets", "Glass Widgets"),
                        ("color_picker", "Color Picker"),
                        ("screenshot", "Screenshot"),
                        ("focus_lock", "Kunci Widget"),
                        ("display", "Display"),
                        ("sound", "Sound"),
                        ("battery_hub", "Baterai Perangkat"),
                    ];
                    let bw = (lib_w - 28.0 - 8.0) * 0.5;
                    let mut ly = top_y + 52.0;
                    for (ci, (id, lbl)) in all_catalog.iter().enumerate() {
                        let col = ci % 2;
                        let row = ci / 2;
                        let bx = lib_l + 14.0 + (col as f32) * (bw + 8.0);
                        let by = ly + (row as f32) * 34.0;
                        let brc = D2D_RECT_F { left: bx, top: by, right: bx + bw, bottom: by + 28.0 };
                        let active_in_panel = settings.quick_panel_tiles.iter().any(|t| t.id == *id);
                        let zb = zones.len();
                        if !active_in_panel {
                            zones.push(BarZone { rect: brc, action: BarAction::QpAddTile(id) });
                        }
                        let hov = !active_in_panel && hover_idx == Some(zb);
                        let bg = if active_in_panel {
                            if lib_surf.is_light { rgba_u8(15, 23, 42, 10) } else { rgba_u8(255, 255, 255, 10) }
                        } else if hov {
                            color_f(mac_blue, 0.34)
                        } else if lib_surf.is_light {
                            rgba_u8(15, 23, 42, 20)
                        } else {
                            rgba_u8(255, 255, 255, 20)
                        };
                        if let Ok(br) = g.brush(bg) {
                            let rr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 10.0, radiusY: 10.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        let prefix = if active_in_panel { "v " } else { "+ " };
                        g.draw_text(
                            &format!("{prefix}{lbl}"),
                            D2D_RECT_F { left: brc.left + 8.0, top: brc.top, right: brc.right - 6.0, bottom: brc.bottom },
                            10.2,
                            if active_in_panel { 0 } else { 2 },
                            false,
                            false,
                            TextAlign::Left,
                            color_f(if active_in_panel { lib_surf.text_muted } else { lib_surf.text_primary }, if active_in_panel { 0.72 } else { 0.96 }),
                        );
                    }
                    ly = lib_rc.bottom - 76.0;

                    // Settings & Reset row inside library panel
                    let set_rc = D2D_RECT_F { left: lib_l + 14.0, top: ly, right: lib_l + lib_w - 86.0, bottom: ly + 28.0 };
                    let zst = zones.len();
                    zones.push(BarZone { rect: set_rc, action: BarAction::Emit(MenuBarEvent::OpenControlCenter) });
                    draw_cc_mini_btn(g, set_rc, "Pengaturan Vesper...", hover_idx == Some(zst), false, lib_surf, theme);

                    let rst_rc = D2D_RECT_F { left: set_rc.right + 6.0, top: ly, right: lib_l + lib_w - 14.0, bottom: ly + 28.0 };
                    let zrs = zones.len();
                    zones.push(BarZone { rect: rst_rc, action: BarAction::QpResetDefault });
                    draw_cc_mini_btn(g, rst_rc, "Reset", hover_idx == Some(zrs), false, lib_surf, theme);

                    let dn_rc = D2D_RECT_F { left: lib_l + 14.0, top: ly + 34.0, right: lib_l + lib_w - 14.0, bottom: ly + 64.0 };
                    let zdn = zones.len();
                    zones.push(BarZone { rect: dn_rc, action: BarAction::ToggleQpEditMode });
                    if let Ok(br) = g.brush(color_f(mac_blue, if hover_idx == Some(zdn) { 1.0 } else { 0.92 })) {
                        let rr = D2D1_ROUNDED_RECT { rect: dn_rc, radiusX: 15.0, radiusY: 15.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    g.draw_text("Selesai (Simpan)", dn_rc, 11.4, 2, false, false, TextAlign::Center, rgba_u8(255, 255, 255, 252));
                }

                // === RENDER MODULAR 4-COLUMN QUICK PANEL TILES ===
                for pt in &packed {
                    let tile = &settings.quick_panel_tiles[pt.idx];
                    let rc = pt.rect;
                    let is_dragged = qp_dragging_idx == Some(pt.idx);
                    let rad = if pt.span_h >= 2 { 24.0 } else { 26.0 };

                    if cc_edit_mode {
                        // In Edit Mode: top-left (-) remove button, bottom-right resize handle, body = drag to rearrange!
                        let rm_rc = D2D_RECT_F { left: rc.left - 3.0, top: rc.top - 3.0, right: rc.left + 17.0, bottom: rc.top + 17.0 };
                        let zrm = zones.len();
                        zones.push(BarZone { rect: rm_rc, action: BarAction::QpRemoveTile(pt.idx) });

                        let has_resize = allowed_sizes_for(&tile.id).len() > 1;
                        let mut zrs_opt = None;
                        let rs_rc = D2D_RECT_F { left: rc.right - 22.0, top: rc.bottom - 22.0, right: rc.right + 2.0, bottom: rc.bottom + 2.0 };
                        if has_resize {
                            let zrs = zones.len();
                            zones.push(BarZone { rect: rs_rc, action: BarAction::QpResizeTile(pt.idx) });
                            zrs_opt = Some(zrs);
                        }

                        let zmv = zones.len();
                        zones.push(BarZone { rect: rc, action: BarAction::QpMoveTile(pt.idx) });
                        let hov_body = hover_idx == Some(zmv) || is_dragged;

                        draw_qp_tile_content(
                            g,
                            rc,
                            rad,
                            tile,
                            settings,
                            theme,
                            surf,
                            snap,
                            media,
                            periph,
                            cc_cover.as_ref(),
                            cc_brightness,
                            cc_volume,
                            cc_muted,
                            mac_blue,
                            hov_body,
                            None,
                            None,
                        );

                        if is_dragged {
                            if let Ok(bd) = g.brush(color_f(mac_blue, 0.96)) {
                                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: rad, radiusY: rad };
                                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 2.2, None) };
                            }
                        }

                        // Top-left (-) remove badge
                        let rm_hov = hover_idx == Some(zrm);
                        let rm_cx = (rm_rc.left + rm_rc.right) * 0.5;
                        let rm_cy = (rm_rc.top + rm_rc.bottom) * 0.5;
                        if let Ok(br) = g.brush(if rm_hov { color_f(theme.danger, 0.96) } else { rgba_u8(226, 232, 240, 235) }) {
                            unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: rm_cx, y: rm_cy }, radiusX: 8.5, radiusY: 8.5 }, &br) };
                        }
                        if let Ok(mbr) = g.brush(if rm_hov { rgba_u8(255, 255, 255, 252) } else { rgba_u8(15, 23, 42, 230) }) {
                            unsafe { g.rt.DrawLine(D2D_POINT_2F { x: rm_cx - 4.0, y: rm_cy }, D2D_POINT_2F { x: rm_cx + 4.0, y: rm_cy }, &mbr, 1.8, None) };
                        }

                        // Bottom-right curved resize corner arc (like ABRA 0.4.0!)
                        if has_resize {
                            let r_hov = zrs_opt.map_or(false, |z| hover_idx == Some(z));
                            draw_corner_resize_arc(g, rc, rad, if r_hov { color_f(mac_blue, 1.0) } else { rgba_u8(255, 255, 255, 235) });
                        }
                    } else {
                        draw_qp_tile_content(
                            g,
                            rc,
                            rad,
                            tile,
                            settings,
                            theme,
                            surf,
                            snap,
                            media,
                            periph,
                            cc_cover.as_ref(),
                            cc_brightness,
                            cc_volume,
                            cc_muted,
                            mac_blue,
                            false,
                            Some(&mut zones),
                            hover_idx,
                        );
                    }
                }

                // === BOTTOM FLOATING PILLS ===
                let qt_rc = D2D_RECT_F { left: pop_l, top: bot_y, right: pop_l + 112.0, bottom: bot_y + 32.0 };
                let zqt = zones.len();
                zones.push(BarZone { rect: qt_rc, action: BarAction::Emit(MenuBarEvent::QuitApp) });
                let qh = hover_idx == Some(zqt);
                if qh {
                    if let Ok(br) = g.brush(color_f(theme.danger, 0.92)) {
                        let rr = D2D1_ROUNDED_RECT { rect: qt_rc, radiusX: 16.0, radiusY: 16.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                } else {
                    draw_tahoe_pill(g, qt_rc, 16.0, surf, theme, false, false);
                }
                draw_power_icon(g, qt_rc.left + 20.0, (qt_rc.top + qt_rc.bottom) * 0.5, if qh { rgba_u8(255, 255, 255, 252) } else { color_f(theme.danger, 0.95) });
                g.draw_text("Matikan", D2D_RECT_F { left: qt_rc.left + 32.0, top: qt_rc.top, right: qt_rc.right - 10.0, bottom: qt_rc.bottom }, 11.2, 2, false, false, TextAlign::Center, if qh { rgba_u8(255, 255, 255, 252) } else { color_f(surf.text_primary, 0.96) });

                let ed_rc = D2D_RECT_F { left: x1 - 144.0, top: bot_y, right: x1, bottom: bot_y + 32.0 };
                let zed = zones.len();
                zones.push(BarZone { rect: ed_rc, action: BarAction::ToggleQpEditMode });
                if cc_edit_mode {
                    if let Ok(br) = g.brush(color_f(mac_blue, if hover_idx == Some(zed) { 1.0 } else { 0.90 })) {
                        let rr = D2D1_ROUNDED_RECT { rect: ed_rc, radiusX: 16.0, radiusY: 16.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    g.draw_text("Selesai", ed_rc, 11.4, 2, false, false, TextAlign::Center, rgba_u8(255, 255, 255, 252));
                } else {
                    draw_tahoe_pill(g, ed_rc, 16.0, surf, theme, hover_idx == Some(zed), false);
                    g.draw_text("Edit Controls...", ed_rc, 11.2, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.98));
                }

                zones.push(BarZone {
                    rect: D2D_RECT_F { left: 0.0, top: bh, right: wf, bottom: win_hf },
                    action: BarAction::CloseMenu,
                });
            } else if open_menu != OpenMenu::None {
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
                        ("Matikan Vesper".into(), MenuBarEvent::QuitApp),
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
                    OpenMenu::None | OpenMenu::TrayOverflow | OpenMenu::QuickControlCenter => Vec::new(),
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
                    rect: D2D_RECT_F { left: 0.0, top: bh, right: wf, bottom: win_hf },
                    action: BarAction::CloseMenu,
                });
            }
        });

        self.zones = zones;
        self.qp_tile_rects = new_tile_rects;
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

fn draw_chevron_icon(g: &GfxEngine, cx: f32, cy: f32, open: bool, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let dy = if open { -2.2 } else { 2.2 };
    unsafe {
        g.rt.DrawLine(D2D_POINT_2F { x: cx - 4.2, y: cy + dy }, D2D_POINT_2F { x: cx, y: cy - dy }, &br, 1.5, None);
        g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy - dy }, D2D_POINT_2F { x: cx + 4.2, y: cy + dy }, &br, 1.5, None);
    }
}

fn draw_power_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let r = 5.0f32;
    unsafe {
        g.rt.DrawEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + 0.6 }, radiusX: r, radiusY: r },
            &br,
            1.4,
            None,
        );
        g.rt.DrawLine(
            D2D_POINT_2F { x: cx, y: cy - 6.2 },
            D2D_POINT_2F { x: cx, y: cy - 0.6 },
            &br,
            1.6,
            None,
        );
    }
}

fn draw_usb_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 5.5, top: cy - 2.0, right: cx + 5.5, bottom: cy + 9.0 },
        radiusX: 2.0,
        radiusY: 2.0,
    };
    let plug = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 3.5, top: cy - 8.5, right: cx + 3.5, bottom: cy - 2.0 },
        radiusX: 1.0,
        radiusY: 1.0,
    };
    unsafe {
        g.rt.DrawRoundedRectangle(&body, &br, 1.3, None);
        g.rt.DrawRoundedRectangle(&plug, &br, 1.3, None);
    }
}

fn draw_shield_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 7.0, top: cy - 8.0, right: cx + 7.0, bottom: cy + 7.0 },
        radiusX: 4.5,
        radiusY: 4.5,
    };
    unsafe {
        g.rt.DrawRoundedRectangle(&rr, &br, 1.6, None);
        g.rt.DrawLine(D2D_POINT_2F { x: cx - 3.0, y: cy }, D2D_POINT_2F { x: cx - 0.5, y: cy + 2.8 }, &br, 1.5, None);
        g.rt.DrawLine(D2D_POINT_2F { x: cx - 0.5, y: cy + 2.8 }, D2D_POINT_2F { x: cx + 3.8, y: cy - 2.6 }, &br, 1.5, None);
    }
}

fn draw_tahoe_pill(
    g: &GfxEngine,
    rc: D2D_RECT_F,
    radius: f32,
    surf: crate::config::SurfaceStyle,
    theme: &Theme,
    hovered: bool,
    active: bool,
) {
    let mut tile_surf = surf;
    tile_surf.alpha = if surf.solid {
        244
    } else {
        tile_surf.alpha.clamp(115, 196)
    };
    if active {
        if let Ok(br) = g.brush(color_f(theme.accent, if hovered { 0.94 } else { 0.82 })) {
            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: radius, radiusY: radius };
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
        if let Ok(rim) = g.brush(rgba_u8(255, 255, 255, 150)) {
            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: radius, radiusY: radius };
            unsafe { g.rt.DrawRoundedRectangle(&rr, &rim, 1.15, None) };
        }
        return;
    }
    g.draw_liquid_glass_panel(rc, radius, tile_surf, theme.accent, true, if hovered { 18 } else { 8 }, hovered);
}

fn draw_tahoe_thin_slider(g: &GfxEngine, rc: D2D_RECT_F, ratio: f32, surf: crate::config::SurfaceStyle) {
    let r = ratio.clamp(0.0, 1.0);
    let cy = (rc.top + rc.bottom) * 0.5;
    let th = 5.5f32;
    let track = if surf.is_light { rgba_u8(15, 23, 42, 42) } else { rgba_u8(255, 255, 255, 58) };
    if let Ok(tbr) = g.brush(track) {
        let tr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: rc.left, top: cy - th * 0.5, right: rc.right, bottom: cy + th * 0.5 },
            radiusX: th * 0.5,
            radiusY: th * 0.5,
        };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    let kx = rc.left + (rc.right - rc.left) * r;
    if r > 0.005 {
        if let Ok(fbr) = g.brush(rgba_u8(255, 255, 255, 246)) {
            let fr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: rc.left, top: cy - th * 0.5, right: kx.max(rc.left + th), bottom: cy + th * 0.5 },
                radiusX: th * 0.5,
                radiusY: th * 0.5,
            };
            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
        }
    }
    if let Ok(kbr) = g.brush(rgba_u8(255, 255, 255, 254)) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: 6.2, radiusY: 6.2 }, &kbr) };
    }
    if let Ok(kbd) = g.brush(rgba_u8(15, 23, 42, 48)) {
        unsafe { g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: 6.2, radiusY: 6.2 }, &kbd, 0.85, None) };
    }
}

fn draw_tahoe_end_badge(g: &GfxEngine, rc: D2D_RECT_F, hovered: bool, surf: crate::config::SurfaceStyle, kind: u8) {
    let bg = if hovered {
        if surf.is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 54) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 18)
    } else {
        rgba_u8(255, 255, 255, 28)
    };
    let cx = (rc.left + rc.right) * 0.5;
    let cy = (rc.top + rc.bottom) * 0.5;
    if let Ok(br) = g.brush(bg) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 12.5, radiusY: 12.5 }, &br) };
    }
    let fg = color_f(surf.text_primary, 0.92);
    if kind == 0 {
        // Monitor icon
        if let Ok(br) = g.brush(fg) {
            let mon = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - 6.0, top: cy - 4.8, right: cx + 6.0, bottom: cy + 2.8 }, radiusX: 1.5, radiusY: 1.5 };
            unsafe {
                g.rt.DrawRoundedRectangle(&mon, &br, 1.2, None);
                g.rt.DrawLine(D2D_POINT_2F { x: cx - 3.0, y: cy + 5.2 }, D2D_POINT_2F { x: cx + 3.0, y: cy + 5.2 }, &br, 1.2, None);
            }
        }
    } else {
        g.draw_glyph("audio_hub", cx, cy, 11.5, fg);
    }
}

fn draw_tahoe_palette_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    unsafe {
        g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 9.0, radiusY: 8.0 }, &br, 1.5, None);
        for (dx, dy) in [(-3.8, -2.5), (0.5, -3.8), (4.2, -1.2), (-2.2, 2.8)] {
            g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + dx, y: cy + dy }, radiusX: 1.5, radiusY: 1.5 }, &br);
        }
    }
}

fn draw_tahoe_camera_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 9.0, top: cy - 5.5, right: cx + 9.0, bottom: cy + 7.0 },
        radiusX: 2.8,
        radiusY: 2.8,
    };
    let top = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 4.0, top: cy - 8.2, right: cx + 4.0, bottom: cy - 5.5 },
        radiusX: 1.2,
        radiusY: 1.2,
    };
    unsafe {
        g.rt.DrawRoundedRectangle(&body, &br, 1.5, None);
        g.rt.DrawRoundedRectangle(&top, &br, 1.3, None);
        g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + 0.8 }, radiusX: 3.4, radiusY: 3.4 }, &br, 1.4, None);
    }
}

fn draw_mac_wifi_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    unsafe {
        g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + 4.4 }, radiusX: 1.5, radiusY: 1.5 }, &br);
        for (rad, spread) in [(4.2f32, 0.72f32), (7.4, 0.75), (10.6, 0.78)] {
            let steps = 8;
            let a0 = -std::f32::consts::FRAC_PI_2 - spread;
            let a1 = -std::f32::consts::FRAC_PI_2 + spread;
            let base_y = cy + 5.2;
            for i in 0..steps {
                let t0 = a0 + (a1 - a0) * (i as f32 / steps as f32);
                let t1 = a0 + (a1 - a0) * ((i + 1) as f32 / steps as f32);
                g.rt.DrawLine(
                    D2D_POINT_2F { x: cx + t0.cos() * rad, y: base_y + t0.sin() * rad },
                    D2D_POINT_2F { x: cx + t1.cos() * rad, y: base_y + t1.sin() * rad },
                    &br,
                    1.55,
                    None,
                );
            }
        }
    }
}

fn draw_mac_bluetooth_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    unsafe {
        let p_top = D2D_POINT_2F { x: cx, y: cy - 6.8 };
        let p_bot = D2D_POINT_2F { x: cx, y: cy + 6.8 };
        let p_rt = D2D_POINT_2F { x: cx + 4.2, y: cy - 3.0 };
        let p_rb = D2D_POINT_2F { x: cx + 4.2, y: cy + 3.0 };
        let p_lt = D2D_POINT_2F { x: cx - 3.6, y: cy - 3.2 };
        let p_lb = D2D_POINT_2F { x: cx - 3.6, y: cy + 3.2 };
        g.rt.DrawLine(p_top, p_bot, &br, 1.45, None);
        g.rt.DrawLine(p_top, p_rt, &br, 1.45, None);
        g.rt.DrawLine(p_rt, p_lb, &br, 1.45, None);
        g.rt.DrawLine(p_bot, p_rb, &br, 1.45, None);
        g.rt.DrawLine(p_rb, p_lt, &br, 1.45, None);
    }
}

fn draw_mac_airdrop_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    unsafe {
        g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + 2.5 }, radiusX: 1.5, radiusY: 1.5 }, &br);
        for rad in [4.2f32, 7.2] {
            let steps = 12;
            let a0 = 0.65f32;
            let a1 = std::f32::consts::TAU - 0.65;
            for i in 0..steps {
                let t0 = std::f32::consts::FRAC_PI_2 + a0 + (a1 - a0) * (i as f32 / steps as f32);
                let t1 = std::f32::consts::FRAC_PI_2 + a0 + (a1 - a0) * ((i + 1) as f32 / steps as f32);
                g.rt.DrawLine(
                    D2D_POINT_2F { x: cx + t0.cos() * rad, y: cy + t0.sin() * rad },
                    D2D_POINT_2F { x: cx + t1.cos() * rad, y: cy + t1.sin() * rad },
                    &br,
                    1.4,
                    None,
                );
            }
        }
    }
}

fn draw_mac_sun_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    unsafe {
        g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 2.7, radiusY: 2.7 }, &br);
        for i in 0..8 {
            let a = (i as f32) * (std::f32::consts::TAU / 8.0);
            let (s, c) = a.sin_cos();
            g.rt.DrawLine(
                D2D_POINT_2F { x: cx + c * 4.3, y: cy + s * 4.3 },
                D2D_POINT_2F { x: cx + c * 6.4, y: cy + s * 6.4 },
                &br,
                1.25,
                None,
            );
        }
    }
}

fn draw_mac_island_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: cx - 12.5, top: cy - 5.5, right: cx + 12.5, bottom: cy + 5.5 },
        radiusX: 5.5,
        radiusY: 5.5,
    };
    unsafe {
        g.rt.DrawRoundedRectangle(&rr, &br, 1.6, None);
        g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 6.5, y: cy }, radiusX: 2.0, radiusY: 2.0 }, &br);
    }
}

fn draw_mac_widgets_icon(g: &GfxEngine, cx: f32, cy: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let rects = [
        D2D_RECT_F { left: cx - 9.0, top: cy - 8.5, right: cx - 1.5, bottom: cy - 1.0 },
        D2D_RECT_F { left: cx + 1.5, top: cy - 8.5, right: cx + 9.0, bottom: cy - 1.0 },
        D2D_RECT_F { left: cx - 9.0, top: cy + 1.5, right: cx - 1.5, bottom: cy + 9.0 },
        D2D_RECT_F { left: cx + 1.5, top: cy + 1.5, right: cx + 9.0, bottom: cy + 9.0 },
    ];
    for rc in rects {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 2.2, radiusY: 2.2 };
        unsafe { g.rt.DrawRoundedRectangle(&rr, &br, 1.45, None) };
    }
}

fn draw_cc_mini_btn(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    label: &str,
    hovered: bool,
    active: bool,
    surf: crate::config::SurfaceStyle,
    theme: &Theme,
) {
    let bg = if active {
        color_f(theme.warn, if hovered { 0.95 } else { 0.82 })
    } else if hovered {
        color_f(theme.accent, 0.28)
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 14)
    } else {
        rgba_u8(255, 255, 255, 14)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let fg = if active { rgba_u8(12, 16, 22, 250) } else { color_f(surf.text_primary, 0.95) };
    g.draw_text(label, rc, 10.6, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
}

fn allowed_sizes_for(id: &str) -> &'static [(u8, u8)] {
    match id {
        "media" => &[(4, 1), (4, 2), (2, 2)],
        "battery_hub" => &[(4, 1), (4, 2), (2, 1)],
        "display" | "sound" => &[(4, 1), (2, 1)],
        _ => &[(1, 1), (2, 1)],
    }
}

fn default_size_for(id: &str) -> (u8, u8) {
    match id {
        "media" | "display" | "sound" | "battery_hub" => (4, 1),
        "wifi" | "bluetooth" | "quick_panel" | "focus_lock" => (2, 1),
        _ => (1, 1),
    }
}

struct PackedTile {
    idx: usize,
    rect: D2D_RECT_F,
    span_h: u8,
}

fn pack_qp_tiles(
    tiles: &[QuickPanelTile],
    x0: f32,
    y0: f32,
    show_periph: bool,
    edit_mode: bool,
) -> (Vec<PackedTile>, f32) {
    const COLS: usize = 4;
    let mut grid: Vec<[bool; COLS]> = Vec::new();
    let mut out = Vec::with_capacity(tiles.len());
    let mut max_row = 0usize;

    for (idx, t) in tiles.iter().enumerate() {
        if t.id == "battery_hub" && !show_periph && !edit_mode {
            continue;
        }
        let sw = (t.span_w as usize).clamp(1, COLS);
        let sh = (t.span_h as usize).clamp(1, 2);
        let mut placed = None;
        let mut r = 0usize;
        while placed.is_none() && r < 24 {
            while grid.len() < r + sh {
                grid.push([false; COLS]);
            }
            for c in 0..=(COLS - sw) {
                let mut fits = true;
                'chk: for dr in 0..sh {
                    for dc in 0..sw {
                        if grid[r + dr][c + dc] {
                            fits = false;
                            break 'chk;
                        }
                    }
                }
                if fits {
                    for dr in 0..sh {
                        for dc in 0..sw {
                            grid[r + dr][c + dc] = true;
                        }
                    }
                    placed = Some((r, c));
                    break;
                }
            }
            r += 1;
        }
        if let Some((pr, pc)) = placed {
            max_row = max_row.max(pr + sh);
            let left = x0 + (pc as f32) * (QP_CELL_W + QP_GAP);
            let top = y0 + (pr as f32) * (QP_CELL_H + QP_GAP);
            let w = (sw as f32) * QP_CELL_W + ((sw - 1) as f32) * QP_GAP;
            let h = (sh as f32) * QP_CELL_H + ((sh - 1) as f32) * QP_GAP;
            out.push(PackedTile {
                idx,
                rect: D2D_RECT_F { left, top, right: left + w, bottom: top + h },
                span_h: sh as u8,
            });
        }
    }
    let total_h = if max_row == 0 {
        QP_CELL_H
    } else {
        (max_row as f32) * QP_CELL_H + ((max_row - 1) as f32) * QP_GAP
    };
    (out, total_h)
}

fn draw_corner_resize_arc(g: &GfxEngine, rc: D2D_RECT_F, rad: f32, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let Ok(br) = g.brush(col) else { return };
    let r = (rad - 3.5).clamp(10.0, 22.0);
    let cx = rc.right - rad + 0.5;
    let cy = rc.bottom - rad + 0.5;
    let steps = 8;
    let a0 = 0.14f32;
    let a1 = std::f32::consts::FRAC_PI_2 - 0.14;
    unsafe {
        for i in 0..steps {
            let t0 = a0 + (a1 - a0) * (i as f32 / steps as f32);
            let t1 = a0 + (a1 - a0) * ((i + 1) as f32 / steps as f32);
            g.rt.DrawLine(
                D2D_POINT_2F { x: cx + t0.cos() * r, y: cy + t0.sin() * r },
                D2D_POINT_2F { x: cx + t1.cos() * r, y: cy + t1.sin() * r },
                &br,
                2.8,
                None,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_qp_tile_content(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    rad: f32,
    tile: &QuickPanelTile,
    settings: &Settings,
    theme: &Theme,
    surf: crate::config::SurfaceStyle,
    snap: &SystemSnapshot,
    media: &MediaSnapshot,
    periph: &PeripheralSnapshot,
    cc_cover: Option<&DecodedImage>,
    cc_brightness: u8,
    cc_volume: u8,
    cc_muted: bool,
    mac_blue: Rgb,
    force_hover: bool,
    mut zones: Option<&mut Vec<BarZone>>,
    hover_idx: Option<usize>,
) {
    let is_wide = tile.span_w >= 2;
    let is_full = tile.span_w >= 4;
    let is_tall = tile.span_h >= 2;

    match tile.id.as_str() {
        "media" => {
            draw_tahoe_pill(g, rc, rad, surf, theme, force_hover, false);
            let (m_title, m_artist, m_playing, pos, dur) = match &media.selected {
                Some(sel) => (sel.title.as_str(), sel.artist.as_str(), sel.is_playing, sel.live_position(), sel.duration_sec),
                None => ("Not Playing", "Putar musik...", false, 0.0, 0.0),
            };
            let mbtns = [
                ("prev", MenuBarEvent::MediaPrev),
                (if m_playing { "pause" } else { "play" }, MenuBarEvent::MediaPlayPause),
                ("next", MenuBarEvent::MediaNext),
            ];
            if is_full && !is_tall {
                // 4x1 sleek compact bar (exact ABRA 0.4.0 00:24!)
                let art_rc = D2D_RECT_F { left: rc.left + 11.0, top: rc.top + 10.0, right: rc.left + 49.0, bottom: rc.bottom - 10.0 };
                draw_qp_cover(g, art_rc, 10.0, cc_cover, surf);
                g.draw_text(m_title, D2D_RECT_F { left: art_rc.right + 11.0, top: rc.top + 11.0, right: rc.right - 98.0, bottom: rc.top + 29.0 }, 12.0, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
                g.draw_text(m_artist, D2D_RECT_F { left: art_rc.right + 11.0, top: rc.top + 30.0, right: rc.right - 98.0, bottom: rc.bottom - 10.0 }, 10.0, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
                for (bi, (gl, ev)) in mbtns.into_iter().enumerate() {
                    let bx = rc.right - 92.0 + (bi as f32) * 28.0;
                    let brc = D2D_RECT_F { left: bx, top: rc.top + 15.0, right: bx + 26.0, bottom: rc.bottom - 15.0 };
                    let mut hov = false;
                    if let Some(zs) = zones.as_deref_mut() {
                        let zb = zs.len();
                        zs.push(BarZone { rect: brc, action: BarAction::EmitKeepOpen(ev) });
                        hov = hover_idx == Some(zb);
                    }
                    if hov {
                        if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 28) }) {
                            let rr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 12.0, radiusY: 12.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                    }
                    g.draw_glyph(gl, (brc.left + brc.right) * 0.5, (brc.top + brc.bottom) * 0.5, if bi == 1 { 13.0 } else { 11.0 }, color_f(surf.text_primary, 0.96));
                }
            } else if is_full && is_tall {
                // 4x2 rich album card (exact ABRA 0.4.0 00:27!)
                let art_rc = D2D_RECT_F { left: rc.left + 14.0, top: rc.top + 14.0, right: rc.left + 112.0, bottom: rc.bottom - 14.0 };
                draw_qp_cover(g, art_rc, 14.0, cc_cover, surf);
                let tx = art_rc.right + 14.0;
                g.draw_text(m_title, D2D_RECT_F { left: tx, top: rc.top + 18.0, right: rc.right - 14.0, bottom: rc.top + 38.0 }, 13.5, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
                g.draw_text(m_artist, D2D_RECT_F { left: tx, top: rc.top + 39.0, right: rc.right - 14.0, bottom: rc.top + 56.0 }, 10.6, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
                let prog_rc = D2D_RECT_F { left: tx, top: rc.top + 66.0, right: rc.right - 16.0, bottom: rc.top + 71.0 };
                let ratio = if dur > 0.5 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
                if let Ok(tbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 48) }) {
                    let tr = D2D1_ROUNDED_RECT { rect: prog_rc, radiusX: 2.5, radiusY: 2.5 };
                    unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
                }
                if ratio > 0.01 {
                    if let Ok(fbr) = g.brush(rgba_u8(255, 255, 255, 240)) {
                        let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: prog_rc.left, top: prog_rc.top, right: prog_rc.left + (prog_rc.right - prog_rc.left) * ratio, bottom: prog_rc.bottom }, radiusX: 2.5, radiusY: 2.5 };
                        unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
                    }
                }
                let span = (rc.right - 16.0 - tx) / 3.0;
                for (bi, (gl, ev)) in mbtns.into_iter().enumerate() {
                    let bx = tx + (bi as f32) * span;
                    let brc = D2D_RECT_F { left: bx, top: rc.bottom - 42.0, right: bx + span, bottom: rc.bottom - 12.0 };
                    let mut hov = false;
                    if let Some(zs) = zones.as_deref_mut() {
                        let zb = zs.len();
                        zs.push(BarZone { rect: brc, action: BarAction::EmitKeepOpen(ev) });
                        hov = hover_idx == Some(zb);
                    }
                    if hov {
                        if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 28) }) {
                            let rr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 12.0, radiusY: 12.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                    }
                    g.draw_glyph(gl, (brc.left + brc.right) * 0.5, (brc.top + brc.bottom) * 0.5, if bi == 1 { 15.0 } else { 12.5 }, color_f(surf.text_primary, 0.98));
                }
            } else {
                // 2x2 square macOS Tahoe media card
                let art_rc = D2D_RECT_F { left: rc.left + 12.0, top: rc.top + 11.0, right: rc.left + 52.0, bottom: rc.top + 51.0 };
                draw_qp_cover(g, art_rc, 10.0, cc_cover, surf);
                g.draw_text(m_title, D2D_RECT_F { left: rc.left + 12.0, top: rc.top + 56.0, right: rc.right - 10.0, bottom: rc.top + 73.0 }, 11.6, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
                g.draw_text(m_artist, D2D_RECT_F { left: rc.left + 12.0, top: rc.top + 73.0, right: rc.right - 10.0, bottom: rc.top + 88.0 }, 9.8, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.88));
                let span = (rc.right - rc.left - 24.0) / 3.0;
                for (bi, (gl, ev)) in mbtns.into_iter().enumerate() {
                    let bx = rc.left + 12.0 + (bi as f32) * span;
                    let brc = D2D_RECT_F { left: bx, top: rc.bottom - 30.0, right: bx + span, bottom: rc.bottom - 6.0 };
                    let mut hov = false;
                    if let Some(zs) = zones.as_deref_mut() {
                        let zb = zs.len();
                        zs.push(BarZone { rect: brc, action: BarAction::EmitKeepOpen(ev) });
                        hov = hover_idx == Some(zb);
                    }
                    if hov {
                        if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 28) }) {
                            let rr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 11.0, radiusY: 11.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                    }
                    g.draw_glyph(gl, (brc.left + brc.right) * 0.5, (brc.top + brc.bottom) * 0.5, if bi == 1 { 13.5 } else { 11.5 }, color_f(surf.text_primary, 0.96));
                }
            }
        }
        "wifi" | "bluetooth" | "quick_panel" | "focus_lock" | "island" | "widgets" | "color_picker" | "screenshot" => {
            let locked = settings.widgets_locked || settings.widget_layout_mode == "locked";
            let (title, sub, active_on, white_badge, action) = match tile.id.as_str() {
                "wifi" => ("Wi-Fi", "Pengaturan", false, true, BarAction::OpenUrl("ms-settings:network-wifi")),
                "bluetooth" => ("Bluetooth", "Perangkat", false, true, BarAction::OpenUrl("ms-settings:bluetooth")),
                "quick_panel" => ("Quick Panel", "Win + A", false, false, BarAction::Emit(MenuBarEvent::OpenQuickSettings)),
                "focus_lock" => ("Kunci Widget", if locked { "Terkunci" } else { "Bebas" }, locked, locked, BarAction::EmitKeepOpen(MenuBarEvent::ToggleWidgetLock)),
                "island" => ("Island", if settings.show_island { "Aktif" } else { "Mati" }, settings.show_island, settings.show_island, BarAction::EmitKeepOpen(MenuBarEvent::ToggleIsland)),
                "widgets" => ("Widgets", if settings.show_widgets { "Aktif" } else { "Mati" }, settings.show_widgets, settings.show_widgets, BarAction::EmitKeepOpen(MenuBarEvent::ToggleWidgets)),
                "color_picker" => ("Color Picker", "Ambil #HEX", false, false, BarAction::Emit(MenuBarEvent::OpenColorPicker)),
                _ => ("Screenshot", "Snipping", false, false, BarAction::OpenUrl("ms-screenclip:")),
            };
            let mut hov = force_hover;
            if let Some(zs) = zones.as_deref_mut() {
                let zi = zs.len();
                zs.push(BarZone { rect: rc, action });
                hov = hov || hover_idx == Some(zi);
            }
            let pill_active = !is_wide && active_on;
            draw_tahoe_pill(g, rc, rad, surf, theme, hov, pill_active);

            let (dcx, dcy) = if is_wide {
                (rc.left + 28.0, (rc.top + rc.bottom) * 0.5)
            } else {
                ((rc.left + rc.right) * 0.5, (rc.top + rc.bottom) * 0.5)
            };
            if is_wide {
                let bbg = if white_badge {
                    rgba_u8(255, 255, 255, 246)
                } else if surf.is_light {
                    rgba_u8(15, 23, 42, 34)
                } else {
                    rgba_u8(10, 14, 24, 96)
                };
                if let Ok(br) = g.brush(bbg) {
                    unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dcx, y: dcy }, radiusX: 19.0, radiusY: 19.0 }, &br) };
                }
            }
            let ic_col = if is_wide && white_badge {
                if tile.id == "focus_lock" {
                    color_f(Rgb::new(94, 92, 230), 0.98)
                } else {
                    color_f(mac_blue, 0.98)
                }
            } else if pill_active {
                color_f(theme.accent_on, 0.98)
            } else if is_wide {
                rgba_u8(255, 255, 255, 244)
            } else {
                color_f(surf.text_primary, 0.96)
            };
            match tile.id.as_str() {
                "wifi" => draw_mac_wifi_icon(g, dcx, dcy + 1.0, ic_col),
                "bluetooth" => draw_mac_bluetooth_icon(g, dcx, dcy, ic_col),
                "quick_panel" => draw_mac_airdrop_icon(g, dcx, dcy + 0.5, ic_col),
                "focus_lock" => g.draw_glyph(if locked { "lock" } else { "unlock" }, dcx, dcy, 13.0, ic_col),
                "island" => draw_mac_island_icon(g, dcx, dcy, ic_col),
                "widgets" => draw_mac_widgets_icon(g, dcx, dcy, ic_col),
                "color_picker" => draw_tahoe_palette_icon(g, dcx, dcy, ic_col),
                _ => draw_tahoe_camera_icon(g, dcx, dcy, ic_col),
            }
            if is_wide {
                g.draw_text(title, D2D_RECT_F { left: rc.left + 54.0, top: rc.top + 12.0, right: rc.right - 10.0, bottom: rc.top + 29.0 }, 11.8, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
                g.draw_text(sub, D2D_RECT_F { left: rc.left + 54.0, top: rc.top + 29.5, right: rc.right - 10.0, bottom: rc.bottom - 10.0 }, 9.8, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
            }
        }
        "display" => {
            draw_tahoe_pill(g, rc, rad, surf, theme, force_hover, false);
            g.draw_text("Display", D2D_RECT_F { left: rc.left + 16.0, top: rc.top + 7.0, right: rc.right - 56.0, bottom: rc.top + 23.0 }, 11.2, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.96));
            g.draw_text(&format!("{cc_brightness}%"), D2D_RECT_F { left: rc.right - 56.0, top: rc.top + 7.0, right: rc.right - 16.0, bottom: rc.top + 23.0 }, 10.2, 1, true, false, TextAlign::Right, color_f(surf.text_secondary, 0.90));
            let cy = rc.top + 39.0;
            let bar_l = if is_full { rc.left + 38.0 } else { rc.left + 16.0 };
            let bar_r = if is_full { rc.right - 66.0 } else { rc.right - 16.0 };
            if is_full {
                draw_mac_sun_icon(g, rc.left + 23.0, cy, color_f(surf.text_secondary, 0.90));
                draw_mac_sun_icon(g, rc.right - 51.0, cy, color_f(surf.text_primary, 0.96));
            }
            let bar = D2D_RECT_F { left: bar_l, top: cy - 10.0, right: bar_r, bottom: cy + 10.0 };
            if let Some(zs) = zones.as_deref_mut() {
                zs.push(BarZone { rect: bar, action: BarAction::Slider(CcSlider::Brightness, bar.left, bar.right) });
            }
            draw_tahoe_thin_slider(g, bar, (cc_brightness as f32) / 100.0, surf);
            if is_full {
                let ds_rc = D2D_RECT_F { left: rc.right - 36.0, top: cy - 12.5, right: rc.right - 11.0, bottom: cy + 12.5 };
                let mut hov = false;
                if let Some(zs) = zones.as_deref_mut() {
                    let zds = zs.len();
                    zs.push(BarZone { rect: ds_rc, action: BarAction::OpenUrl("ms-settings:display") });
                    hov = hover_idx == Some(zds);
                }
                draw_tahoe_end_badge(g, ds_rc, hov, surf, 0);
            }
        }
        "sound" => {
            draw_tahoe_pill(g, rc, rad, surf, theme, force_hover, false);
            g.draw_text("Sound", D2D_RECT_F { left: rc.left + 16.0, top: rc.top + 7.0, right: rc.right - 68.0, bottom: rc.top + 23.0 }, 11.2, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.96));
            let v_txt = if cc_muted { "Bisukan".to_string() } else { format!("{cc_volume}%") };
            g.draw_text(&v_txt, D2D_RECT_F { left: rc.right - 68.0, top: rc.top + 7.0, right: rc.right - 16.0, bottom: rc.top + 23.0 }, 10.2, 1, true, false, TextAlign::Right, color_f(if cc_muted { theme.warn } else { surf.text_secondary }, 0.92));
            let cy = rc.top + 39.0;
            let mute_rc = D2D_RECT_F { left: rc.left + 11.0, top: cy - 11.0, right: rc.left + 35.0, bottom: cy + 11.0 };
            let mut mhov = false;
            if let Some(zs) = zones.as_deref_mut() {
                let zmt = zs.len();
                zs.push(BarZone { rect: mute_rc, action: BarAction::ToggleMute });
                mhov = hover_idx == Some(zmt);
            }
            if mhov {
                if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 26) }) {
                    let rr = D2D1_ROUNDED_RECT { rect: mute_rc, radiusX: 11.0, radiusY: 11.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
            }
            g.draw_glyph(if cc_muted { "mute" } else { "volume" }, rc.left + 23.0, cy, 11.5, color_f(if cc_muted { theme.warn } else { surf.text_secondary }, 0.94));
            let bar_r = if is_full { rc.right - 66.0 } else { rc.right - 16.0 };
            let bar = D2D_RECT_F { left: rc.left + 38.0, top: cy - 10.0, right: bar_r, bottom: cy + 10.0 };
            if let Some(zs) = zones.as_deref_mut() {
                zs.push(BarZone { rect: bar, action: BarAction::Slider(CcSlider::Volume, bar.left, bar.right) });
            }
            draw_tahoe_thin_slider(g, bar, if cc_muted { 0.0 } else { (cc_volume as f32) / 100.0 }, surf);
            if is_full {
                g.draw_glyph("volume", rc.right - 51.0, cy, 12.2, color_f(surf.text_primary, 0.96));
                let sn_rc = D2D_RECT_F { left: rc.right - 36.0, top: cy - 12.5, right: rc.right - 11.0, bottom: cy + 12.5 };
                let mut hov = false;
                if let Some(zs) = zones.as_deref_mut() {
                    let zsn = zs.len();
                    zs.push(BarZone { rect: sn_rc, action: BarAction::OpenUrl("ms-settings:sound") });
                    hov = hover_idx == Some(zsn);
                }
                draw_tahoe_end_badge(g, sn_rc, hov, surf, 1);
            }
        }
        "battery_hub" => {
            let mut hov = force_hover;
            if let Some(zs) = zones.as_deref_mut() {
                let zi = zs.len();
                zs.push(BarZone { rect: rc, action: BarAction::EmitKeepOpen(MenuBarEvent::RefreshPeripherals) });
                hov = hov || hover_idx == Some(zi);
            }
            draw_tahoe_pill(g, rc, rad, surf, theme, hov, false);
            let track = if surf.is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 42) };

            if !settings.show_peripheral_battery {
                g.draw_text(
                    "Baterai Perangkat nonaktif",
                    rc,
                    10.8,
                    1,
                    false,
                    false,
                    TextAlign::Center,
                    color_f(surf.text_muted, 0.90),
                );
                return;
            }

            struct HubEntry {
                name: String,
                pct: u8,
                kind: Option<DeviceKind>,
                charging: bool,
            }
            let mut list: Vec<HubEntry> = Vec::new();
            for d in &periph.devices {
                list.push(HubEntry {
                    name: d.name.clone(),
                    pct: d.percent,
                    kind: Some(d.kind),
                    charging: d.charging,
                });
            }
            if snap.has_battery && (list.is_empty() || (is_full && list.len() < 4)) {
                list.insert(
                    0,
                    HubEntry {
                        name: if snap.is_charging { "Mengisi".into() } else { "Laptop".into() },
                        pct: snap.battery_percent,
                        kind: None,
                        charging: snap.is_charging,
                    },
                );
            }

            if periph.devices.is_empty() {
                let cy = (rc.top + rc.bottom) * 0.5;
                let rx = rc.left + 28.0;
                if snap.has_battery {
                    let bcol = if snap.is_charging { theme.ok } else if snap.battery_percent <= 20 { theme.danger } else { theme.accent };
                    g.draw_arc_ring(rx, cy, 15.0, 3.2, snap.battery_percent as f32, track, color_f(bcol, 0.96));
                    g.draw_battery_icon(rx - 10.5, cy - 6.8, snap.battery_percent, true, snap.is_charging, surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger);
                } else {
                    g.draw_device_icon(DeviceKind::Headphone, rx, cy, 16.0, color_f(surf.text_secondary, 0.90));
                }
                g.draw_text(
                    "Baterai Perangkat",
                    D2D_RECT_F { left: rc.left + 52.0, top: rc.top + 11.0, right: rc.right - 14.0, bottom: rc.top + 28.0 },
                    11.4,
                    2,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(surf.text_primary, 0.96),
                );
                g.draw_text(
                    if is_full { "Tidak ada mouse/headset Bluetooth - Klik pindai" } else { "Klik untuk pindai" },
                    D2D_RECT_F { left: rc.left + 52.0, top: rc.top + 28.0, right: rc.right - 14.0, bottom: rc.bottom - 10.0 },
                    9.4,
                    0,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(surf.text_secondary, 0.88),
                );
                return;
            }

            if is_full && is_tall {
                let count = list.len().min(6);
                let cols = if count <= 2 { count } else { 3 };
                let rows = (count + cols - 1) / cols;
                let cw = (rc.right - rc.left - 20.0) / (cols as f32);
                let ch = (rc.bottom - rc.top - 16.0) / (rows as f32);
                for (i, e) in list.iter().take(count).enumerate() {
                    let col = i % cols;
                    let row = i / cols;
                    let x0 = rc.left + 10.0 + (col as f32) * cw;
                    let y0 = rc.top + 8.0 + (row as f32) * ch;
                    let cx = x0 + cw * 0.5;
                    let rad = (cw.min(ch - 22.0) * 0.34).clamp(13.0, 20.0);
                    let cy = y0 + rad + 2.0;
                    let rcol = if e.charging { theme.ok } else if e.pct <= 20 { theme.danger } else if e.pct <= 45 { theme.warn } else { theme.ok };
                    g.draw_arc_ring(cx, cy, rad, 3.2, e.pct as f32, track, color_f(rcol, 0.96));
                    if let Some(dk) = e.kind {
                        g.draw_device_icon(dk, cx, cy, 13.5, color_f(surf.text_primary, 0.95));
                    } else {
                        g.draw_battery_icon(cx - 10.5, cy - 6.8, e.pct, true, e.charging, surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger);
                    }
                    g.draw_text(
                        &format!("{}% {}", e.pct, e.name),
                        D2D_RECT_F { left: x0 + 2.0, top: cy + rad + 2.0, right: x0 + cw - 2.0, bottom: y0 + ch },
                        9.2,
                        1,
                        false,
                        false,
                        TextAlign::Center,
                        color_f(surf.text_primary, 0.95),
                    );
                }
            } else {
                let max_n = if is_full { 4 } else { 2 };
                let count = list.len().min(max_n);
                let cw = (rc.right - rc.left - 16.0) / (count as f32);
                let cy = (rc.top + rc.bottom) * 0.5;
                for (i, e) in list.iter().take(count).enumerate() {
                    let x0 = rc.left + 8.0 + (i as f32) * cw;
                    let rcol = if e.charging { theme.ok } else if e.pct <= 20 { theme.danger } else if e.pct <= 45 { theme.warn } else { theme.ok };
                    let rx = x0 + 18.0;
                    g.draw_arc_ring(rx, cy, 14.5, 3.1, e.pct as f32, track, color_f(rcol, 0.96));
                    if let Some(dk) = e.kind {
                        g.draw_device_icon(dk, rx, cy, 13.0, color_f(surf.text_primary, 0.95));
                    } else {
                        g.draw_battery_icon(rx - 10.5, cy - 6.8, e.pct, true, e.charging, surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger);
                    }
                    g.draw_text(
                        &format!("{}%", e.pct),
                        D2D_RECT_F { left: rx + 18.0, top: rc.top + 11.0, right: x0 + cw - 2.0, bottom: rc.top + 28.0 },
                        11.2,
                        2,
                        true,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_primary, 0.98),
                    );
                    g.draw_text(
                        &e.name,
                        D2D_RECT_F { left: rx + 18.0, top: rc.top + 28.0, right: x0 + cw - 2.0, bottom: rc.bottom - 9.0 },
                        8.8,
                        0,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_secondary, 0.88),
                    );
                }
            }
        }
        _ => {}
    }
}

fn draw_qp_cover(g: &GfxEngine, art_rc: D2D_RECT_F, rad: f32, cc_cover: Option<&DecodedImage>, surf: crate::config::SurfaceStyle) {
    if let Some(dec) = cc_cover {
        g.draw_decoded_image_rounded(dec, art_rc, rad);
        return;
    }
    let abg = if surf.is_light { rgba_u8(15, 23, 42, 20) } else { rgba_u8(255, 255, 255, 22) };
    if let Ok(br) = g.brush(abg) {
        let rr = D2D1_ROUNDED_RECT { rect: art_rc, radiusX: rad, radiusY: rad };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_glyph("music", (art_rc.left + art_rc.right) * 0.5, (art_rc.top + art_rc.bottom) * 0.5, 16.0, color_f(surf.text_primary, 0.88));
}

fn draw_frosted_blur_backdrop(
    g: &GfxEngine,
    rc: D2D_RECT_F,
    rad: f32,
    blur_img: Option<&DecodedImage>,
    blur_rect: (i32, i32, i32, i32),
    surf: crate::config::SurfaceStyle,
) {
    if let Some(img) = blur_img {
        let (bx, by, bw, bh) = blur_rect;
        if bw > 16 && bh > 16 && img.width > 4 && img.height > 4 {
            let sx = (img.width as f32) / (bw as f32);
            let sy = (img.height as f32) / (bh as f32);
            let cx0 = (((rc.left - bx as f32) * sx).floor() as i32).clamp(0, img.width as i32 - 2) as u32;
            let cy0 = (((rc.top - by as f32) * sy).floor() as i32).clamp(0, img.height as i32 - 2) as u32;
            let cx1 = (((rc.right - bx as f32) * sx).ceil() as i32).clamp(cx0 as i32 + 1, img.width as i32) as u32;
            let cy1 = (((rc.bottom - by as f32) * sy).ceil() as i32).clamp(cy0 as i32 + 1, img.height as i32) as u32;
            let cw = cx1 - cx0;
            let ch = cy1 - cy0;
            let mut sub = vec![0u8; (cw * ch * 4) as usize];
            for row in 0..ch {
                let src_off = (((cy0 + row) * img.width + cx0) * 4) as usize;
                let dst_off = ((row * cw) * 4) as usize;
                let len = (cw * 4) as usize;
                if src_off + len <= img.bgra.len() && dst_off + len <= sub.len() {
                    sub[dst_off..dst_off + len].copy_from_slice(&img.bgra[src_off..src_off + len]);
                }
            }
            let cropped = DecodedImage { width: cw, height: ch, bgra: sub };
            g.draw_decoded_image_rounded(&cropped, rc, rad);
        }
    }
    let veil = if surf.is_light {
        color_f(surf.rgb, 0.56)
    } else {
        color_f(surf.rgb, 0.54)
    };
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: rad, radiusY: rad };
    if let Ok(br) = g.brush(veil) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let rim = if surf.is_light {
        rgba_u8(15, 23, 42, 34)
    } else {
        rgba_u8(255, 255, 255, 58)
    };
    if let Ok(bd) = g.brush(rim) {
        unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.15, None) };
    }
}
