use std::collections::HashSet;
use std::f32::consts::PI;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, SetWindowPos, ShowWindow, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::config::{DockAppEntry, Rgb, Settings, SurfaceStyle, Theme};
use crate::media::MediaSnapshot;
use crate::peripherals::{DeviceKind, PeripheralSnapshot};
use crate::platform::{
    cursor_pos, indonesian_day_name, indonesian_month_short, is_foreground_overlapping_rect,
    launch_local_exe, local_datetime, monitor_rect_at_point, monitor_work_area_at_point,
    open_explorer, open_url_with_browser, primary_monitor_rect, raise_topmost,
    toggle_or_focus_window, OpenWindow, SystemSnapshot,
};
use crate::render::{color_f, rgba_u8, DecodedImage, GfxEngine, LayeredSurface, TextAlign};
use crate::weather::WeatherSnapshot;

const TOP_HEADROOM: i32 = 42;
const SIDE_PAD: i32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockClickEvent {
    None,
    OpenVMenu,
    OpenDockModules,
    OpenSpotlightApps,
    ToggleWidgetLock,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleIslandMedia,
    RefreshPeripherals,
    Redraw,
    QuitApp,
}

#[derive(Clone)]
enum HitAction {
    Explorer,
    PinnedApp(usize),
    RunningWin(isize),
    ScrollApps(i32),
    OpenVMenu,
    OpenDockModules,
    OpenSpotlightApps,
    ToggleWidgetLock,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleIslandMedia,
    RefreshPeripherals,
    QuitApp,
}

#[derive(Clone)]
struct HitZone {
    rect: D2D_RECT_F,
    action: HitAction,
    tooltip: Option<String>,
}

enum IconKind {
    Vesper,
    AppsGrid,
    Explorer,
    Pinned(usize),
    ScrollLeft(usize),
    Running(usize),
    ScrollRight(usize),
    BatteryHub,
    Lock,
    Modules,
    Power,
}

struct DockIconItem {
    kind: IconKind,
    tooltip: String,
    sep_before: bool,
}

pub struct FloatingDock {
    pub hwnd: HWND,
    surface: LayeredSurface,
    hit_zones: Vec<HitZone>,
    hover_idx: Option<usize>,
    mouse_x: Option<f32>,
    mouse_in_icons: bool,
    hover_weight: f32,
    mag_focus_x: f32,
    icon_band_x0: f32,
    icon_band_x1: f32,
    running_order: Vec<isize>,
    running_scroll: usize,
    running_max_scroll: usize,
    cover_key: String,
    cover_img: Option<DecodedImage>,
    pub visible: bool,
    pub dodged: bool,
    dodge_y_offset: f32,
    target_dodge_y: f32,
    active_monitor: RECT,
    edge_dwell_mon: Option<RECT>,
    edge_dwell_since: Option<Instant>,
    last_w: i32,
    last_h: i32,
    last_x: i32,
    last_y: i32,
}

fn rect_eq(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

impl FloatingDock {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            hit_zones: Vec::new(),
            hover_idx: None,
            mouse_x: None,
            mouse_in_icons: false,
            hover_weight: 0.0,
            mag_focus_x: 0.0,
            icon_band_x0: 0.0,
            icon_band_x1: 0.0,
            running_order: Vec::new(),
            running_scroll: 0,
            running_max_scroll: 0,
            cover_key: String::new(),
            cover_img: None,
            visible: true,
            dodged: false,
            dodge_y_offset: 0.0,
            target_dodge_y: 0.0,
            active_monitor: primary_monitor_rect(),
            edge_dwell_mon: None,
            edge_dwell_since: None,
            last_w: 840,
            last_h: 54 + TOP_HEADROOM,
            last_x: 0,
            last_y: 0,
        }
    }

    fn target_monitor_rect(&mut self, settings: &Settings) -> RECT {
        if !settings.dock_follow_cursor {
            self.active_monitor = primary_monitor_rect();
            return self.active_monitor;
        }
        let cx = (self.active_monitor.left + self.active_monitor.right) / 2;
        let cy = (self.active_monitor.top + self.active_monitor.bottom) / 2;
        let live = monitor_rect_at_point(cx, cy);
        if !rect_eq(live, self.active_monitor) {
            self.active_monitor = primary_monitor_rect();
        }
        self.active_monitor
    }

    pub fn update_active_monitor(&mut self, settings: &Settings) -> bool {
        if !self.visible {
            return false;
        }
        if !settings.dock_follow_cursor {
            self.edge_dwell_mon = None;
            self.edge_dwell_since = None;
            let prim = primary_monitor_rect();
            if !rect_eq(self.active_monitor, prim) {
                self.active_monitor = prim;
                return true;
            }
            return false;
        }
        let pt = cursor_pos();
        let cur_mon = monitor_rect_at_point(pt.x, pt.y);
        if rect_eq(cur_mon, self.active_monitor) {
            self.edge_dwell_mon = None;
            self.edge_dwell_since = None;
            return false;
        }
        if pt.y >= cur_mon.bottom - 6 {
            if self.edge_dwell_mon.map_or(false, |m| rect_eq(m, cur_mon)) {
                if self.edge_dwell_since.map_or(false, |t| t.elapsed() >= Duration::from_millis(160)) {
                    self.active_monitor = cur_mon;
                    self.edge_dwell_mon = None;
                    self.edge_dwell_since = None;
                    self.dodged = false;
                    self.target_dodge_y = 0.0;
                    self.dodge_y_offset = if settings.ui_animations { 26.0 } else { 0.0 };
                    self.hover_idx = None;
                    self.mouse_in_icons = false;
                    return true;
                }
            } else {
                self.edge_dwell_mon = Some(cur_mon);
                self.edge_dwell_since = Some(Instant::now());
            }
        } else {
            self.edge_dwell_mon = None;
            self.edge_dwell_since = None;
        }
        false
    }

    pub fn set_visible(&mut self, vis: bool) {
        self.visible = vis;
        unsafe {
            let _ = ShowWindow(self.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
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

    pub fn update_dodge(&mut self, settings: &Settings, own_pid: u32) -> bool {
        if !self.visible || !settings.dock_dodge_windows {
            if self.dodged {
                self.dodged = false;
                self.target_dodge_y = 0.0;
                return true;
            }
            return false;
        }
        let mon = self.target_monitor_rect(settings);
        let pt = cursor_pos();
        let bar_top = self.last_y + TOP_HEADROOM;
        let bar_h = (self.last_h - TOP_HEADROOM).max(40);
        let near_bottom = pt.y >= mon.bottom - 12 && pt.x >= mon.left && pt.x <= mon.right;
        let inside_dock = !self.dodged
            && pt.x >= self.last_x + SIDE_PAD - 8
            && pt.x <= self.last_x + self.last_w - SIDE_PAD + 8
            && pt.y >= bar_top - 10
            && pt.y <= mon.bottom;

        let dock_rect = RECT {
            left: self.last_x + SIDE_PAD,
            top: bar_top,
            right: self.last_x + self.last_w - SIDE_PAD,
            bottom: bar_top + bar_h,
        };
        let overlapped = is_foreground_overlapping_rect(dock_rect, own_pid);
        let want_dodge = overlapped && !near_bottom && !inside_dock;
        if want_dodge != self.dodged {
            self.dodged = want_dodge;
            self.target_dodge_y = if want_dodge { (bar_h + 18) as f32 } else { 0.0 };
            if !want_dodge {
                raise_topmost(self.hwnd);
            }
            return true;
        }
        false
    }

    pub fn step_animation(&mut self, animate: bool) -> bool {
        let mut need_redraw = false;

        let diff = self.target_dodge_y - self.dodge_y_offset;
        if diff.abs() < 0.8 {
            if self.dodge_y_offset != self.target_dodge_y {
                self.dodge_y_offset = self.target_dodge_y;
                self.reposition_only();
            }
        } else {
            if animate {
                self.dodge_y_offset += diff * 0.42;
            } else {
                self.dodge_y_offset = self.target_dodge_y;
            }
            self.reposition_only();
        }

        let target_w = if self.mouse_in_icons { 1.0 } else { 0.0 };
        let w_diff = target_w - self.hover_weight;
        if w_diff.abs() < 0.015 {
            if self.hover_weight != target_w {
                self.hover_weight = target_w;
                need_redraw = true;
            }
        } else {
            if animate {
                self.hover_weight += w_diff * 0.26;
            } else {
                self.hover_weight = target_w;
            }
            need_redraw = true;
        }

        if let Some(mx) = self.mouse_x {
            let x_diff = mx - self.mag_focus_x;
            if x_diff.abs() < 0.6 {
                if self.mag_focus_x != mx {
                    self.mag_focus_x = mx;
                    need_redraw = true;
                }
            } else {
                if animate {
                    self.mag_focus_x += x_diff * 0.36;
                } else {
                    self.mag_focus_x = mx;
                }
                need_redraw = true;
            }
        }

        need_redraw
    }

    fn reposition_only(&self) {
        if !self.visible || self.hwnd.0.is_null() {
            return;
        }
        let draw_y = self.last_y + self.dodge_y_offset.round() as i32;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                if !self.dodged { HWND_TOPMOST } else { HWND::default() },
                self.last_x,
                draw_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | if self.dodged { SWP_NOZORDER } else { Default::default() },
            );
        }
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        let in_bar_y = y >= (TOP_HEADROOM as f32) - 8.0;
        let mut hit = None;
        if in_bar_y {
            for (i, z) in self.hit_zones.iter().enumerate() {
                if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                    hit = Some(i);
                    break;
                }
            }
        }

        let in_icons = in_bar_y && x >= self.icon_band_x0 - 8.0 && x <= self.icon_band_x1 + 8.0;
        let mut dirty = hit != self.hover_idx || in_icons != self.mouse_in_icons;
        self.hover_idx = hit;
        self.mouse_in_icons = in_icons;
        if in_icons {
            if self.mouse_x.is_none() {
                self.mag_focus_x = x;
            }
            if self.mouse_x.map_or(true, |prev| (prev - x).abs() > 0.5) {
                self.mouse_x = Some(x);
                dirty = true;
            }
        }
        self.apply_cursor();
        dirty
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        let dirty = self.hover_idx.is_some() || self.mouse_in_icons || self.hover_weight > 0.0;
        self.hover_idx = None;
        self.mouse_in_icons = false;
        self.mouse_x = None;
        dirty
    }

    pub fn on_mouse_wheel(&mut self, delta: i16) -> bool {
        if self.running_max_scroll == 0 {
            return false;
        }
        let step: i32 = if delta > 0 { -2 } else { 2 };
        let next = ((self.running_scroll as i32) + step).clamp(0, self.running_max_scroll as i32) as usize;
        if next != self.running_scroll {
            self.running_scroll = next;
            return true;
        }
        false
    }

    pub fn on_left_click(&mut self, x: f32, y: f32, settings: &Settings, open_wins: &[OpenWindow]) -> DockClickEvent {
        let hit_action = self
            .hit_zones
            .iter()
            .find(|z| x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom)
            .map(|z| z.action.clone());
        if let Some(action) = hit_action {
            match action {
                HitAction::Explorer => {
                    open_explorer();
                    return DockClickEvent::None;
                }
                HitAction::PinnedApp(idx) => {
                    if let Some(app) = settings.dock_apps.get(idx) {
                        launch_or_focus_entry(app, open_wins, &settings.preferred_browser_path);
                    }
                    return DockClickEvent::None;
                }
                HitAction::RunningWin(hwnd) => {
                    toggle_or_focus_window(hwnd);
                    return DockClickEvent::None;
                }
                HitAction::ScrollApps(delta) => {
                    let next = ((self.running_scroll as i32) + delta)
                        .clamp(0, self.running_max_scroll as i32) as usize;
                    if next != self.running_scroll {
                        self.running_scroll = next;
                        return DockClickEvent::Redraw;
                    }
                    return DockClickEvent::None;
                }
                HitAction::OpenVMenu => return DockClickEvent::OpenVMenu,
                HitAction::OpenDockModules => return DockClickEvent::OpenDockModules,
                HitAction::OpenSpotlightApps => return DockClickEvent::OpenSpotlightApps,
                HitAction::ToggleWidgetLock => return DockClickEvent::ToggleWidgetLock,
                HitAction::MediaPrev => return DockClickEvent::MediaPrev,
                HitAction::MediaPlayPause => return DockClickEvent::MediaPlayPause,
                HitAction::MediaNext => return DockClickEvent::MediaNext,
                HitAction::ToggleIslandMedia => return DockClickEvent::ToggleIslandMedia,
                HitAction::RefreshPeripherals => return DockClickEvent::RefreshPeripherals,
                HitAction::QuitApp => return DockClickEvent::QuitApp,
            }
        }
        DockClickEvent::None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
        weather: &WeatherSnapshot,
        periph: &PeripheralSnapshot,
        open_wins: &[OpenWindow],
        running_procs: &HashSet<String>,
    ) {
        if !self.visible {
            return;
        }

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

        let mon = self.target_monitor_rect(settings);
        let work = monitor_work_area_at_point((mon.left + mon.right) / 2, (mon.top + mon.bottom) / 2);
        let anchor_rect = if settings.dock_replace_win_taskbar || settings.dock_auto_hide_win_taskbar {
            mon
        } else {
            work
        };
        let mon_w = (anchor_rect.right - anchor_rect.left).max(640);
        let h = settings.dock_height_px.clamp(44, 78);
        let pad_bottom = settings.dock_bottom_margin.clamp(0, 28);

        let pinned_paths: HashSet<String> = settings
            .dock_apps
            .iter()
            .filter(|a| !a.path.is_empty())
            .map(|a| a.path.to_lowercase())
            .collect();
        let pinned_procs: HashSet<String> = settings
            .dock_apps
            .iter()
            .filter_map(|a| {
                if a.path.is_empty() || a.path.to_lowercase().starts_with("shell:") {
                    None
                } else {
                    Path::new(&a.path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_lowercase())
                }
            })
            .collect();

        // Maintain stable insertion order for running apps so Dock icons NEVER shuffle on focus change!
        let unpinned_all: Vec<&OpenWindow> = if settings.dock_show_running_apps {
            let unpinned_map: Vec<&OpenWindow> = open_wins
                .iter()
                .filter(|w| {
                    !pinned_procs.contains(&w.proc_name.to_lowercase())
                        && !pinned_paths.contains(&w.exe_path.to_lowercase())
                })
                .collect();
            let alive_hwnds: HashSet<isize> = unpinned_map.iter().map(|w| w.hwnd).collect();
            self.running_order.retain(|h| alive_hwnds.contains(h));
            for w in &unpinned_map {
                if !self.running_order.contains(&w.hwnd) {
                    self.running_order.push(w.hwnd);
                }
            }
            self.running_order
                .iter()
                .filter_map(|h| unpinned_map.iter().copied().find(|w| w.hwnd == *h))
                .take(24)
                .collect()
        } else {
            self.running_order.clear();
            Vec::new()
        };

        let icon_slot = (h - 10).clamp(32, 48) as f32;
        let slot_gap = settings.dock_icon_gap.clamp(2, 14) as f32;
        let style = settings.dock_style.as_str();
        let is_modular = style == "modular";
        let is_capsule = style == "capsule";
        let is_bar = style == "bar";
        let widgets_locked = settings.widgets_locked || settings.widget_layout_mode == "locked";

        let mut mod_clock = is_modular && settings.dock_show_clock;
        // Keep media slot stable when enabled so Dock never violently jumps width between tracks
        let mod_media = is_modular && settings.dock_show_media;
        let mut mod_weather = is_modular && settings.dock_show_weather;
        let mod_ring = is_modular && settings.dock_show_battery_ring;
        let mod_bhub = is_modular && settings.dock_show_battery_hub;

        let clock_w = if mod_clock { 68.0f32 } else { 0.0 };
        let media_w = if mod_media { 202.0f32 } else { 0.0 };
        let mut weather_w = if mod_weather { 96.0f32 } else { 0.0 };
        let ring_w = if mod_ring { 44.0f32 } else { 0.0 };
        let bhub_w = if mod_bhub {
            if periph.devices.len() >= 2 { 104.0f32 } else { 64.0f32 }
        } else {
            0.0
        };
        let bhub_tip = format_periph_tooltip(periph);

        let total_running = unpinned_all.len();
        let build_icon_items = |unpin_slice: &[&OpenWindow], left_hidden: usize, right_hidden: usize| -> Vec<DockIconItem> {
            let mut items = Vec::new();
            items.push(DockIconItem {
                kind: IconKind::Vesper,
                tooltip: "Vesper Control Center".to_string(),
                sep_before: false,
            });
            if settings.dock_show_apps_btn {
                items.push(DockIconItem {
                    kind: IconKind::AppsGrid,
                    tooltip: "Aplikasi & Spotlight".to_string(),
                    sep_before: false,
                });
            }
            if (is_modular || is_capsule) && settings.dock_show_explorer {
                items.push(DockIconItem {
                    kind: IconKind::Explorer,
                    tooltip: "File Explorer".to_string(),
                    sep_before: false,
                });
            }
            for (i, app) in settings.dock_apps.iter().enumerate() {
                items.push(DockIconItem {
                    kind: IconKind::Pinned(i),
                    tooltip: if app.name.is_empty() { "Aplikasi".to_string() } else { app.name.clone() },
                    sep_before: false,
                });
            }
            let mut started_running = false;
            if left_hidden > 0 {
                items.push(DockIconItem {
                    kind: IconKind::ScrollLeft(left_hidden),
                    tooltip: format!("Geser kiri ({left_hidden} aplikasi) - atau scroll mouse"),
                    sep_before: true,
                });
                started_running = true;
            }
            for (i, w) in unpin_slice.iter().enumerate() {
                let lbl: String = if w.title.is_empty() {
                    w.proc_name.clone()
                } else {
                    w.title.chars().take(24).collect()
                };
                items.push(DockIconItem {
                    kind: IconKind::Running(i),
                    tooltip: lbl,
                    sep_before: !started_running && i == 0,
                });
            }
            if right_hidden > 0 {
                items.push(DockIconItem {
                    kind: IconKind::ScrollRight(right_hidden),
                    tooltip: format!("Geser kanan (+{right_hidden} aplikasi lainnya) - atau scroll mouse"),
                    sep_before: false,
                });
            }
            if is_modular || is_capsule {
                let mut added_sep = false;
                if is_capsule && settings.dock_show_battery_hub {
                    items.push(DockIconItem {
                        kind: IconKind::BatteryHub,
                        tooltip: bhub_tip.clone(),
                        sep_before: true,
                    });
                    added_sep = true;
                }
                if settings.dock_show_lock_btn {
                    items.push(DockIconItem {
                        kind: IconKind::Lock,
                        tooltip: if widgets_locked { "Buka Kunci Widget".to_string() } else { "Kunci Widget".to_string() },
                        sep_before: !added_sep,
                    });
                    added_sep = true;
                }
                items.push(DockIconItem {
                    kind: IconKind::Modules,
                    tooltip: "Atur Modul Dock".to_string(),
                    sep_before: !added_sep,
                });
                if settings.dock_show_power_btn {
                    items.push(DockIconItem {
                        kind: IconKind::Power,
                        tooltip: "Matikan Vesper".to_string(),
                        sep_before: false,
                    });
                }
            }
            items
        };

        let calc_icons_w = |items: &[DockIconItem]| -> f32 {
            let seps = items.iter().filter(|it| it.sep_before).count() as f32;
            (items.len() as f32) * (icon_slot + slot_gap) - slot_gap + seps * 12.0
        };

        let max_bar_w = (mon_w - 20 - SIDE_PAD * 2).max(460) as f32;
        let calc_mod_w = |cw: f32, mw: f32, ww: f32, rw: f32, bw: f32| -> f32 {
            let mut sum = 0.0f32;
            let mut cnt = 0usize;
            for v in [cw, mw, ww, rw, bw] {
                if v > 0.0 {
                    sum += v;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                sum + ((cnt - 1) as f32) * 6.0 + 14.0
            } else {
                0.0
            }
        };

        let base_fixed_items = build_icon_items(&[], 0, 0);
        let base_fixed_w = calc_icons_w(&base_fixed_items);
        let slot_stride = icon_slot + slot_gap;

        if is_modular {
            let need_min_apps = total_running.min(4) as f32 * slot_stride + if total_running > 0 { 12.0 } else { 0.0 };
            let cur_cw = if mod_clock { clock_w } else { 0.0 };
            if calc_mod_w(cur_cw, media_w, weather_w, ring_w, bhub_w) + base_fixed_w + need_min_apps + 28.0 > max_bar_w && mod_weather {
                mod_weather = false;
                weather_w = 0.0;
            }
            if calc_mod_w(if mod_clock { clock_w } else { 0.0 }, media_w, weather_w, ring_w, bhub_w) + base_fixed_w + need_min_apps + 28.0 > max_bar_w && mod_clock {
                mod_clock = false;
            }
        }

        let eff_clock_w = if mod_clock { clock_w } else { 0.0 };
        let mod_blocks: Vec<f32> = [eff_clock_w, media_w, weather_w, ring_w, bhub_w]
            .into_iter()
            .filter(|&w| w > 0.0)
            .collect();
        let left_mod_total = if mod_blocks.is_empty() {
            0.0
        } else {
            mod_blocks.iter().sum::<f32>() + ((mod_blocks.len() - 1) as f32) * 6.0 + 14.0
        };

        let icons_budget = if is_modular {
            (max_bar_w - left_mod_total - 28.0).max(base_fixed_w + slot_stride * 2.0)
        } else if is_capsule {
            (max_bar_w - 26.0).max(base_fixed_w + slot_stride * 2.0)
        } else {
            (max_bar_w * 0.48).max(base_fixed_w + slot_stride * 2.0)
        };
        let avail_for_running = (icons_budget - base_fixed_w - 12.0).max(0.0);
        let raw_cap = (avail_for_running / slot_stride).floor() as usize;

        let (unpinned, left_hidden, right_hidden): (Vec<&OpenWindow>, usize, usize) = if total_running == 0 {
            self.running_scroll = 0;
            self.running_max_scroll = 0;
            (Vec::new(), 0, 0)
        } else if total_running <= raw_cap.max(1) && raw_cap >= total_running {
            self.running_scroll = 0;
            self.running_max_scroll = 0;
            (unpinned_all, 0, 0)
        } else {
            // Reserve up to 2 arrow slots so scrolling left/right NEVER changes dock width
            let vis_cap = raw_cap.saturating_sub(2).max(2).min(total_running);
            self.running_max_scroll = total_running.saturating_sub(vis_cap);
            self.running_scroll = self.running_scroll.min(self.running_max_scroll);
            let start = self.running_scroll;
            let end = (start + vis_cap).min(total_running);
            let lh = start;
            let rh = total_running.saturating_sub(end);
            (unpinned_all[start..end].to_vec(), lh, rh)
        };

        let items = build_icon_items(&unpinned, left_hidden, right_hidden);

        let icons_base_w = calc_icons_w(&items);
        let center_pill_w = icons_base_w + 22.0;

        let bar_w: i32 = if is_modular {
            ((left_mod_total + icons_base_w + 26.0).ceil() as i32).min(max_bar_w as i32)
        } else if is_capsule {
            ((icons_base_w + 24.0).ceil() as i32).min(max_bar_w as i32)
        } else {
            let pct_w = ((mon_w as f32) * (settings.dock_width_percent.clamp(50, 100) as f32 / 100.0)) as i32;
            (pct_w - 20).clamp((center_pill_w as i32) + 276, max_bar_w as i32)
        };

        let win_w = bar_w + SIDE_PAD * 2;
        let win_h = h + TOP_HEADROOM;
        let x = anchor_rect.left + (mon_w - win_w) / 2;
        let base_y = anchor_rect.bottom - h - pad_bottom - TOP_HEADROOM;
        let draw_y = base_y + self.dodge_y_offset.round() as i32;

        self.last_w = win_w;
        self.last_h = win_h;
        self.last_x = x;
        self.last_y = base_y;

        let bar_x0 = SIDE_PAD as f32;
        let bar_y = TOP_HEADROOM as f32;
        let hf = h as f32;
        let bar_wf = bar_w as f32;
        let win_wf = win_w as f32;
        let rad = theme.glass_radius.min(hf * 0.48);

        let icons_start_x = if is_modular {
            bar_x0 + 12.0 + left_mod_total
        } else if is_capsule {
            bar_x0 + (bar_wf - icons_base_w) * 0.5
        } else {
            bar_x0 + (bar_wf - icons_base_w) * 0.5
        };
        self.icon_band_x0 = icons_start_x;
        self.icon_band_x1 = icons_start_x + icons_base_w;

        let mag_strength = if settings.dock_magnification && settings.ui_animations {
            self.hover_weight
        } else if settings.dock_magnification && self.mouse_in_icons {
            1.0
        } else {
            0.0
        };
        let mag_focus_x = self.mag_focus_x;

        // Precompute smooth cosine-wave magnification positions for app icons
        let mut base_centers = Vec::with_capacity(items.len());
        let mut bx = icons_start_x;
        for it in &items {
            if it.sep_before {
                bx += 12.0;
            }
            base_centers.push(bx + icon_slot * 0.5);
            bx += icon_slot + slot_gap;
        }
        let mut scales = Vec::with_capacity(items.len());
        let mut total_extra = 0.0f32;
        let wave_radius = icon_slot * 2.25;
        let mag_amp = (settings.dock_mag_percent.clamp(0, 60) as f32) / 100.0;
        for &bcx in &base_centers {
            let d = (bcx - mag_focus_x).abs() / wave_radius;
            let wave = if d < 1.0 { 0.5 * (1.0 + (d * PI).cos()) } else { 0.0 };
            let sc = 1.0 + mag_amp * mag_strength * wave;
            total_extra += (sc - 1.0) * icon_slot * 0.86;
            scales.push(sc);
        }

        let mut icon_rects = Vec::with_capacity(items.len());
        let mut sep_xs = Vec::new();
        let mut draw_x = if is_modular {
            icons_start_x
        } else {
            icons_start_x - total_extra * 0.5
        };
        for (i, it) in items.iter().enumerate() {
            if it.sep_before {
                sep_xs.push(draw_x + 4.5);
                draw_x += 12.0;
            }
            let sc = scales[i];
            let sz = icon_slot * sc;
            let lift = (sz - icon_slot) * 0.84;
            let top = bar_y + (hf - icon_slot) * 0.5 - lift;
            icon_rects.push(D2D_RECT_F {
                left: draw_x,
                top,
                right: draw_x + sz,
                bottom: top + sz,
            });
            draw_x += icon_slot + (sz - icon_slot) * 0.86 + slot_gap;
        }

        let hover_idx = self.hover_idx;
        let cover_img = self.cover_img.clone();
        let mut zones: Vec<HitZone> = Vec::new();

        self.surface.present(gfx, self.hwnd, x, draw_y, win_w, win_h, |g| {
            let surf = theme.dock;
            let swell = (total_extra * 0.42).min((SIDE_PAD - 3) as f32);

            if is_modular {
                let panel_rc = D2D_RECT_F {
                    left: bar_x0,
                    top: bar_y,
                    right: (bar_x0 + bar_wf + swell).min(win_wf - 2.0),
                    bottom: bar_y + hf,
                };
                g.draw_liquid_glass_panel(panel_rc, rad.max(16.0), surf, theme.accent, theme.glass_sheen, 10, false);

                let card_top = bar_y + 5.0;
                let card_bot = bar_y + hf - 5.0;
                let mut mx = bar_x0 + 8.0;

                if mod_clock {
                    let crc = D2D_RECT_F { left: mx, top: card_top, right: mx + eff_clock_w, bottom: card_bot };
                    draw_inner_module_card(g, crc, surf, 11.0);
                    let clk = local_hhmm();
                    let dt = local_datetime();
                    let day3: String = indonesian_day_name(dt.weekday).chars().take(3).collect();
                    let sub = format!("{day3} {} {}", dt.day, indonesian_month_short(dt.month));
                    g.draw_text(
                        &clk,
                        D2D_RECT_F { left: crc.left + 2.0, top: crc.top + 3.0, right: crc.right - 2.0, bottom: crc.top + (card_bot - card_top) * 0.62 },
                        15.0,
                        2,
                        true,
                        false,
                        TextAlign::Center,
                        color_f(surf.text_primary, 0.98),
                    );
                    g.draw_text(
                        &sub,
                        D2D_RECT_F { left: crc.left + 2.0, top: crc.top + (card_bot - card_top) * 0.56, right: crc.right - 2.0, bottom: crc.bottom - 2.0 },
                        9.2,
                        1,
                        false,
                        false,
                        TextAlign::Center,
                        color_f(surf.text_secondary, 0.88),
                    );
                    mx += eff_clock_w + 6.0;
                }

                if mod_media {
                    let mrc = D2D_RECT_F { left: mx, top: card_top, right: mx + media_w, bottom: card_bot };
                    draw_inner_module_card(g, mrc, surf, 11.0);
                    let cov_sz = (card_bot - card_top - 8.0).clamp(26.0, 38.0);
                    let cov_rc = D2D_RECT_F {
                        left: mrc.left + 5.0,
                        top: (card_top + card_bot - cov_sz) * 0.5,
                        right: mrc.left + 5.0 + cov_sz,
                        bottom: (card_top + card_bot + cov_sz) * 0.5,
                    };
                    zones.push(HitZone {
                        rect: cov_rc,
                        action: HitAction::ToggleIslandMedia,
                        tooltip: Some("Buka Dynamic Island".to_string()),
                    });
                    if let Some(sel) = &media.selected {
                        if let Some(img) = &cover_img {
                            g.draw_decoded_image_rounded(img, cov_rc, 7.0);
                        } else {
                            let cx = (cov_rc.left + cov_rc.right) * 0.5;
                            let cy = (cov_rc.top + cov_rc.bottom) * 0.5;
                            let r = cov_sz * 0.46;
                            if let Ok(b) = g.brush(color_f(theme.accent, 0.85)) {
                                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &b) };
                            }
                            if let Ok(b) = g.brush(rgba_u8(15, 23, 42, 220)) {
                                unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r * 0.34, radiusY: r * 0.34 }, &b) };
                            }
                        }

                        // Compact transport controls on right of media card
                        let ctrl_cy = (card_top + card_bot) * 0.5;
                        let nxt_rc = D2D_RECT_F { left: mrc.right - 22.0, top: ctrl_cy - 10.0, right: mrc.right - 4.0, bottom: ctrl_cy + 10.0 };
                        let ply_rc = D2D_RECT_F { left: nxt_rc.left - 24.0, top: ctrl_cy - 11.0, right: nxt_rc.left - 2.0, bottom: ctrl_cy + 11.0 };
                        let prv_rc = D2D_RECT_F { left: ply_rc.left - 20.0, top: ctrl_cy - 10.0, right: ply_rc.left - 2.0, bottom: ctrl_cy + 10.0 };

                        let txt_l = cov_rc.right + 6.0;
                        let txt_r = prv_rc.left - 4.0;
                        let artist = if sel.artist.is_empty() { sel.app_name.as_str() } else { sel.artist.as_str() };
                        g.draw_text(
                            &sel.title,
                            D2D_RECT_F { left: txt_l, top: mrc.top + 3.0, right: txt_r, bottom: mrc.top + 19.0 },
                            10.8,
                            2,
                            false,
                            false,
                            TextAlign::Left,
                            color_f(surf.text_primary, 0.96),
                        );
                        g.draw_text(
                            artist,
                            D2D_RECT_F { left: txt_l, top: mrc.top + 17.0, right: txt_r, bottom: mrc.top + 31.0 },
                            9.3,
                            0,
                            false,
                            false,
                            TextAlign::Left,
                            color_f(surf.text_secondary, 0.88),
                        );
                        let p_y = mrc.bottom - 5.5;
                        if txt_r > txt_l + 12.0 {
                            let tr_col = if surf.is_light { rgba_u8(15, 23, 42, 32) } else { rgba_u8(255, 255, 255, 34) };
                            if let Ok(tbr) = g.brush(tr_col) {
                                let tr = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: txt_l, top: p_y, right: txt_r, bottom: p_y + 2.4 },
                                    radiusX: 1.2,
                                    radiusY: 1.2,
                                };
                                unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
                            }
                            let ratio = if sel.duration_sec > 0.0 {
                                (sel.live_position() / sel.duration_sec).clamp(0.0, 1.0) as f32
                            } else {
                                0.0
                            };
                            if ratio > 0.01 {
                                if let Ok(fbr) = g.brush(color_f(theme.accent, 0.94)) {
                                    let fr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: txt_l, top: p_y, right: txt_l + (txt_r - txt_l) * ratio, bottom: p_y + 2.4 },
                                        radiusX: 1.2,
                                        radiusY: 1.2,
                                    };
                                    unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
                                }
                            }
                        }

                        for (rc, glyph, act, primary, tip) in [
                            (prv_rc, "prev", HitAction::MediaPrev, false, "Lagu Sebelumnya"),
                            (ply_rc, if sel.is_playing { "pause" } else { "play" }, HitAction::MediaPlayPause, true, if sel.is_playing { "Jeda" } else { "Putar" }),
                            (nxt_rc, "next", HitAction::MediaNext, false, "Lagu Berikutnya"),
                        ] {
                            let zi = zones.len();
                            zones.push(HitZone { rect: rc, action: act, tooltip: Some(tip.to_string()) });
                            let hov = hover_idx == Some(zi);
                            if primary || hov {
                                let bg = if primary {
                                    color_f(theme.accent, if hov { 0.98 } else { 0.85 })
                                } else if surf.is_light {
                                    rgba_u8(15, 23, 42, 24)
                                } else {
                                    rgba_u8(255, 255, 255, 24)
                                };
                                if let Ok(br) = g.brush(bg) {
                                    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
                                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                                }
                            }
                            let gcol = if primary {
                                color_f(theme.accent_on, 0.98)
                            } else {
                                color_f(surf.text_primary, 0.92)
                            };
                            g.draw_glyph(glyph, (rc.left + rc.right) * 0.5, (rc.top + rc.bottom) * 0.5, if primary { 10.0 } else { 9.0 }, gcol);
                        }
                    } else {
                        let cx = (cov_rc.left + cov_rc.right) * 0.5;
                        let cy = (cov_rc.top + cov_rc.bottom) * 0.5;
                        let r = cov_sz * 0.44;
                        if let Ok(b) = g.brush(color_f(theme.accent, 0.35)) {
                            unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &b) };
                        }
                        g.draw_glyph("play", cx + 1.0, cy, 10.0, color_f(surf.text_primary, 0.85));
                        g.draw_text(
                            "Siap Memutar",
                            D2D_RECT_F { left: cov_rc.right + 8.0, top: mrc.top + 5.0, right: mrc.right - 8.0, bottom: mrc.top + 21.0 },
                            10.6,
                            1,
                            false,
                            false,
                            TextAlign::Left,
                            color_f(surf.text_primary, 0.82),
                        );
                        g.draw_text(
                            "Klik untuk Dynamic Island",
                            D2D_RECT_F { left: cov_rc.right + 8.0, top: mrc.top + 20.0, right: mrc.right - 8.0, bottom: mrc.bottom - 5.0 },
                            9.2,
                            0,
                            false,
                            false,
                            TextAlign::Left,
                            color_f(surf.text_secondary, 0.72),
                        );
                    }
                    mx += media_w + 6.0;
                }

                if mod_weather {
                    let wrc = D2D_RECT_F { left: mx, top: card_top, right: mx + weather_w, bottom: card_bot };
                    draw_inner_module_card(g, wrc, surf, 11.0);
                    let hr = local_datetime().hour;
                    let period = if hr < 11 {
                        "Pagi"
                    } else if hr < 15 {
                        "Siang"
                    } else if hr < 19 {
                        "Sore"
                    } else {
                        "Malam"
                    };
                    let temp_txt = if weather.loaded {
                        format!("{:.0}°", weather.temp_c)
                    } else {
                        "--°".to_string()
                    };
                    let cond_txt = if weather.loaded && !weather.desc.is_empty() {
                        weather.desc.as_str()
                    } else {
                        "Memuat..."
                    };
                    g.draw_text(
                        period,
                        D2D_RECT_F { left: wrc.left + 8.0, top: wrc.top + 4.0, right: wrc.left + 50.0, bottom: wrc.top + 20.0 },
                        10.2,
                        2,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_primary, 0.94),
                    );
                    g.draw_text(
                        &temp_txt,
                        D2D_RECT_F { left: wrc.left + 48.0, top: wrc.top + 2.0, right: wrc.right - 7.0, bottom: wrc.top + 22.0 },
                        13.5,
                        2,
                        true,
                        false,
                        TextAlign::Right,
                        color_f(surf.accent_text, 0.98),
                    );
                    g.draw_text(
                        cond_txt,
                        D2D_RECT_F { left: wrc.left + 8.0, top: wrc.top + 21.0, right: wrc.right - 7.0, bottom: wrc.bottom - 4.0 },
                        9.4,
                        0,
                        false,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_secondary, 0.88),
                    );
                    mx += weather_w + 6.0;
                }

                if mod_ring {
                    let rrc = D2D_RECT_F { left: mx, top: card_top, right: mx + ring_w, bottom: card_bot };
                    draw_inner_module_card(g, rrc, surf, 11.0);
                    let pct = if snap.has_battery {
                        snap.battery_percent as f32
                    } else {
                        snap.cpu_percent.clamp(0.0, 100.0)
                    };
                    let ring_col = if snap.has_battery {
                        if pct <= 20.0 {
                            theme.danger
                        } else if pct <= 45.0 {
                            theme.warn
                        } else {
                            theme.ok
                        }
                    } else {
                        theme.accent
                    };
                    let track_col = if surf.is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 28) };
                    let rcx = (rrc.left + rrc.right) * 0.5;
                    let rcy = (rrc.top + rrc.bottom) * 0.5;
                    let rr = ((card_bot - card_top) * 0.5 - 5.5).clamp(11.0, 16.0);
                    g.draw_arc_ring(rcx, rcy, rr, 2.8, pct, track_col, color_f(ring_col, 0.96));
                    g.draw_text(
                        &format!("{:.0}", pct),
                        rrc,
                        10.2,
                        2,
                        true,
                        false,
                        TextAlign::Center,
                        color_f(surf.text_primary, 0.96),
                    );
                    mx += ring_w + 6.0;
                }

                if mod_bhub {
                    let brc = D2D_RECT_F { left: mx, top: card_top, right: mx + bhub_w, bottom: card_bot };
                    let zbh = zones.len();
                    zones.push(HitZone {
                        rect: brc,
                        action: HitAction::RefreshPeripherals,
                        tooltip: Some(bhub_tip.clone()),
                    });
                    let hov = hover_idx == Some(zbh);
                    draw_inner_module_card(g, brc, surf, 11.0);
                    if hov {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.72)) {
                            let rr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 11.0, radiusY: 11.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.05, None) };
                        }
                    }
                    let track_col = if surf.is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 28) };
                    let cy = (brc.top + brc.bottom) * 0.5;
                    if periph.devices.is_empty() {
                        g.draw_device_icon(DeviceKind::Mouse, brc.left + 17.0, cy, 13.5, color_f(surf.text_secondary, 0.88));
                        g.draw_text(
                            "--%",
                            D2D_RECT_F { left: brc.left + 28.0, top: brc.top, right: brc.right - 6.0, bottom: brc.bottom },
                            10.6,
                            1,
                            true,
                            false,
                            TextAlign::Center,
                            color_f(surf.text_muted, 0.90),
                        );
                    } else if periph.devices.len() == 1 {
                        let d = &periph.devices[0];
                        let dcol = if d.charging { theme.ok } else if d.percent <= 20 { theme.danger } else if d.percent <= 45 { theme.warn } else { theme.ok };
                        let rcx = brc.left + 16.0;
                        g.draw_arc_ring(rcx, cy, 10.5, 2.2, d.percent as f32, track_col, color_f(dcol, 0.96));
                        g.draw_device_icon(d.kind, rcx, cy, 10.5, color_f(surf.text_primary, 0.96));
                        g.draw_text(
                            &format!("{}%", d.percent),
                            D2D_RECT_F { left: rcx + 12.0, top: brc.top, right: brc.right - 4.0, bottom: brc.bottom },
                            10.6,
                            2,
                            true,
                            false,
                            TextAlign::Center,
                            color_f(dcol, 0.98),
                        );
                    } else {
                        let half = bhub_w * 0.5;
                        for (di, d) in periph.devices.iter().take(2).enumerate() {
                            let sx = brc.left + (di as f32) * half;
                            let dcol = if d.charging { theme.ok } else if d.percent <= 20 { theme.danger } else if d.percent <= 45 { theme.warn } else { theme.ok };
                            g.draw_device_icon(d.kind, sx + 12.0, cy, 11.5, color_f(dcol, 0.96));
                            g.draw_text(
                                &format!("{}%", d.percent),
                                D2D_RECT_F { left: sx + 20.0, top: brc.top, right: sx + half - 2.0, bottom: brc.bottom },
                                9.8,
                                2,
                                true,
                                false,
                                TextAlign::Center,
                                color_f(surf.text_primary, 0.96),
                            );
                        }
                    }
                    mx += bhub_w + 6.0;
                }

                if !mod_blocks.is_empty() {
                    let div_x = mx + 2.0;
                    if let Ok(sep_br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 42) } else { rgba_u8(255, 255, 255, 42) }) {
                        unsafe {
                            g.rt.DrawLine(
                                D2D_POINT_2F { x: div_x, y: bar_y + 11.0 },
                                D2D_POINT_2F { x: div_x, y: bar_y + hf - 11.0 },
                                &sep_br,
                                1.0,
                                None,
                            );
                        }
                    }
                }
            } else if is_bar || is_capsule {
                let extra_l = if is_capsule { swell * 0.5 } else { 0.0 };
                let extra_r = if is_capsule { swell * 0.5 } else { 0.0 };
                g.draw_liquid_glass_panel(
                    D2D_RECT_F {
                        left: (bar_x0 - extra_l).max(2.0),
                        top: bar_y,
                        right: (bar_x0 + bar_wf + extra_r).min(win_wf - 2.0),
                        bottom: bar_y + hf,
                    },
                    rad,
                    surf,
                    theme.accent,
                    theme.glass_sheen,
                    10,
                    false,
                );
            } else {
                // Segmented 3 pills
                let left_w = 138.0f32.min(bar_wf * 0.24);
                let mut rw = 256.0f32;
                if settings.dock_show_power_btn {
                    rw += 38.0;
                }
                if settings.dock_show_battery_hub {
                    rw += 38.0;
                }
                let right_w = rw.min(bar_wf * 0.42);
                let cw = (center_pill_w + swell).min(bar_wf - left_w - right_w - 20.0).max(120.0);
                let cx0 = bar_x0 + (bar_wf - cw) * 0.5;
                g.draw_liquid_glass_panel(
                    D2D_RECT_F { left: bar_x0, top: bar_y, right: bar_x0 + left_w, bottom: bar_y + hf },
                    rad, surf, theme.accent, theme.glass_sheen, 10, false,
                );
                g.draw_liquid_glass_panel(
                    D2D_RECT_F { left: cx0, top: bar_y, right: cx0 + cw, bottom: bar_y + hf },
                    rad, surf, theme.accent, theme.glass_sheen, 12, false,
                );
                g.draw_liquid_glass_panel(
                    D2D_RECT_F { left: bar_x0 + bar_wf - right_w, top: bar_y, right: bar_x0 + bar_wf, bottom: bar_y + hf },
                    rad, surf, theme.accent, theme.glass_sheen, 10, false,
                );
            }

            let btn_y = bar_y + (hf - icon_slot) * 0.5;

            // Left area for classic pills & bar
            if !is_capsule && !is_modular {
                let exp_rc = D2D_RECT_F { left: bar_x0 + 10.0, top: btn_y, right: bar_x0 + 10.0 + icon_slot, bottom: btn_y + icon_slot };
                let zidx = zones.len();
                zones.push(HitZone {
                    rect: exp_rc,
                    action: HitAction::Explorer,
                    tooltip: Some("File Explorer".to_string()),
                });
                draw_dock_slot_bg(g, exp_rc, hover_idx == Some(zidx), false, surf.is_light, theme.accent);
                g.draw_glyph(
                    "folder",
                    (exp_rc.left + exp_rc.right) * 0.5,
                    (exp_rc.top + exp_rc.bottom) * 0.5,
                    16.0,
                    color_f(surf.accent_text, 0.95),
                );
                if settings.dock_show_clock {
                    let clk = local_hhmm();
                    g.draw_text(
                        &clk,
                        D2D_RECT_F { left: exp_rc.right + 8.0, top: bar_y + 2.0, right: exp_rc.right + 82.0, bottom: bar_y + hf - 2.0 },
                        14.0,
                        2,
                        true,
                        false,
                        TextAlign::Left,
                        color_f(surf.text_primary, 0.95),
                    );
                }
            }

            // Separators inside icon row
            if let Ok(sep_br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 44) } else { rgba_u8(255, 255, 255, 44) }) {
                for sx in &sep_xs {
                    unsafe {
                        g.rt.DrawLine(
                            D2D_POINT_2F { x: *sx, y: bar_y + 12.0 },
                            D2D_POINT_2F { x: *sx, y: bar_y + hf - 12.0 },
                            &sep_br,
                            1.0,
                            None,
                        );
                    }
                }
            }

            // Magnified App Icon Row
            for (i, it) in items.iter().enumerate() {
                let rc = icon_rects[i];
                let sc = scales[i];
                let zi = zones.len();
                let hov = hover_idx == Some(zi);
                let action = match it.kind {
                    IconKind::Vesper => HitAction::OpenVMenu,
                    IconKind::AppsGrid => HitAction::OpenSpotlightApps,
                    IconKind::Explorer => HitAction::Explorer,
                    IconKind::Pinned(pi) => HitAction::PinnedApp(pi),
                    IconKind::ScrollLeft(_) => HitAction::ScrollApps(-2),
                    IconKind::Running(ri) => HitAction::RunningWin(unpinned[ri].hwnd),
                    IconKind::ScrollRight(_) => HitAction::ScrollApps(2),
                    IconKind::BatteryHub => HitAction::RefreshPeripherals,
                    IconKind::Lock => HitAction::ToggleWidgetLock,
                    IconKind::Modules => HitAction::OpenDockModules,
                    IconKind::Power => HitAction::QuitApp,
                };
                zones.push(HitZone {
                    rect: rc,
                    action,
                    tooltip: Some(it.tooltip.clone()),
                });

                match it.kind {
                    IconKind::Vesper => {
                        draw_dock_slot_bg(g, rc, hov, true, surf.is_light, theme.accent);
                        g.draw_glyph(
                            "vesper",
                            (rc.left + rc.right) * 0.5,
                            (rc.top + rc.bottom) * 0.5,
                            18.0 * sc,
                            color_f(surf.accent_text, 0.98),
                        );
                    }
                    IconKind::AppsGrid => {
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        let cx = (rc.left + rc.right) * 0.5;
                        let cy = (rc.top + rc.bottom) * 0.5;
                        let step = 4.6 * sc.min(1.25);
                        let dot_r = 1.4 * sc.min(1.2);
                        if let Ok(br) = g.brush(color_f(if hov { surf.accent_text } else { surf.text_primary }, 0.94)) {
                            for r in -1..=1 {
                                for c in -1..=1 {
                                    let dx = cx + (c as f32) * step;
                                    let dy = cy + (r as f32) * step;
                                    let rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: dx - dot_r,
                                            top: dy - dot_r,
                                            right: dx + dot_r,
                                            bottom: dy + dot_r,
                                        },
                                        radiusX: dot_r * 0.6,
                                        radiusY: dot_r * 0.6,
                                    };
                                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                                }
                            }
                        }
                    }
                    IconKind::Explorer => {
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        g.draw_glyph(
                            "folder",
                            (rc.left + rc.right) * 0.5,
                            (rc.top + rc.bottom) * 0.5,
                            16.5 * sc,
                            color_f(surf.accent_text, 0.95),
                        );
                    }
                    IconKind::Pinned(pi) => {
                        let app = &settings.dock_apps[pi];
                        let is_run = !app.path.is_empty()
                            && (open_wins.iter().any(|w| !w.exe_path.is_empty() && w.exe_path.eq_ignore_ascii_case(&app.path))
                                || (!app.path.to_lowercase().starts_with("shell:")
                                    && Path::new(&app.path)
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .map_or(false, |st| running_procs.contains(&st.to_lowercase()))));
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        let pad = 5.5 * sc;
                        let ico_rc = D2D_RECT_F {
                            left: rc.left + pad,
                            top: rc.top + pad,
                            right: rc.right - pad,
                            bottom: rc.bottom - pad,
                        };
                        if !app.path.is_empty() {
                            if let Some(bmp) = g.exe_icon_bitmap(&app.path) {
                                g.draw_bitmap(&bmp, ico_rc);
                            } else {
                                let initial = app.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                                g.draw_text(&initial, ico_rc, 13.5 * sc, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.92));
                            }
                        } else if !app.url.is_empty() {
                            draw_dock_web_badge(g, ico_rc, &app.name, &app.url, sc);
                        } else {
                            let initial = app.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                            g.draw_text(&initial, ico_rc, 13.5 * sc, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.92));
                        }
                        if is_run {
                            if let Ok(br) = g.brush(color_f(theme.accent, 0.96)) {
                                let cx = (rc.left + rc.right) * 0.5;
                                let dot = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: cx - 5.5, top: bar_y + hf - 4.2, right: cx + 5.5, bottom: bar_y + hf - 1.8 },
                                    radiusX: 1.2,
                                    radiusY: 1.2,
                                };
                                unsafe { g.rt.FillRoundedRectangle(&dot, &br) };
                            }
                        }
                    }
                    IconKind::ScrollLeft(cnt) => {
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        let cx = (rc.left + rc.right) * 0.5;
                        let cy = (rc.top + rc.bottom) * 0.5;
                        g.draw_glyph("chevron_left", cx, cy - 3.5, 10.5 * sc.min(1.2), color_f(if hov { surf.accent_text } else { surf.text_primary }, 0.96));
                        g.draw_text(
                            &format!("+{cnt}"),
                            D2D_RECT_F { left: rc.left, top: cy + 3.0, right: rc.right, bottom: rc.bottom - 2.0 },
                            8.2,
                            2,
                            true,
                            false,
                            TextAlign::Center,
                            color_f(surf.accent_text, 0.94),
                        );
                    }
                    IconKind::ScrollRight(cnt) => {
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        let cx = (rc.left + rc.right) * 0.5;
                        let cy = (rc.top + rc.bottom) * 0.5;
                        g.draw_glyph("chevron_right", cx, cy - 3.5, 10.5 * sc.min(1.2), color_f(if hov { surf.accent_text } else { surf.text_primary }, 0.96));
                        g.draw_text(
                            &format!("+{cnt}"),
                            D2D_RECT_F { left: rc.left, top: cy + 3.0, right: rc.right, bottom: rc.bottom - 2.0 },
                            8.2,
                            2,
                            true,
                            false,
                            TextAlign::Center,
                            color_f(surf.accent_text, 0.94),
                        );
                    }
                    IconKind::Running(ri) => {
                        let w = unpinned[ri];
                        draw_dock_slot_bg(g, rc, hov, w.is_active, surf.is_light, theme.accent);
                        let pad = 5.5 * sc;
                        let ico_rc = D2D_RECT_F {
                            left: rc.left + pad,
                            top: rc.top + pad,
                            right: rc.right - pad,
                            bottom: rc.bottom - pad,
                        };
                        if let Some(bmp) = g.exe_icon_bitmap(&w.exe_path) {
                            g.draw_bitmap(&bmp, ico_rc);
                        } else {
                            let ch = w.title.chars().next().unwrap_or('W').to_uppercase().to_string();
                            g.draw_text(&ch, ico_rc, 13.0 * sc, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.90));
                        }
                        if let Ok(br) = g.brush(color_f(theme.accent, if w.is_active { 0.98 } else { 0.58 })) {
                            let cx = (rc.left + rc.right) * 0.5;
                            let dot = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cx - 3.5, top: bar_y + hf - 4.2, right: cx + 3.5, bottom: bar_y + hf - 1.8 },
                                radiusX: 1.2,
                                radiusY: 1.2,
                            };
                            unsafe { g.rt.FillRoundedRectangle(&dot, &br) };
                        }
                    }
                    IconKind::BatteryHub => {
                        draw_dock_bhub_btn(g, rc, hov, surf.is_light, theme, periph, surf.text_primary, surf.text_secondary);
                    }
                    IconKind::Lock => {
                        draw_dock_lock_btn(g, rc, hov, widgets_locked, surf.is_light, theme.accent, theme.warn, surf.text_secondary);
                    }
                    IconKind::Modules => {
                        draw_dock_slot_bg(g, rc, hov, false, surf.is_light, theme.accent);
                        let cx = (rc.left + rc.right) * 0.5;
                        let cy = (rc.top + rc.bottom) * 0.5;
                        let arm = 5.5 * sc.min(1.2);
                        if let Ok(br) = g.brush(color_f(if hov { surf.accent_text } else { surf.text_secondary }, 0.95)) {
                            unsafe {
                                g.rt.DrawLine(D2D_POINT_2F { x: cx - arm, y: cy }, D2D_POINT_2F { x: cx + arm, y: cy }, &br, 1.8, None);
                                g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy - arm }, D2D_POINT_2F { x: cx, y: cy + arm }, &br, 1.8, None);
                            }
                        }
                    }
                    IconKind::Power => {
                        draw_dock_power_btn(g, rc, hov, surf.is_light, theme.danger);
                    }
                }
            }

            // Right area for classic pills & bar
            if !is_capsule && !is_modular {
                let mut rx = bar_x0 + bar_wf - 12.0;
                let lk_sz = (icon_slot - 4.0).clamp(28.0, 36.0);
                if settings.dock_show_power_btn {
                    let pw_rc = D2D_RECT_F {
                        left: rx - lk_sz,
                        top: bar_y + (hf - lk_sz) * 0.5,
                        right: rx,
                        bottom: bar_y + (hf + lk_sz) * 0.5,
                    };
                    let zpw = zones.len();
                    zones.push(HitZone {
                        rect: pw_rc,
                        action: HitAction::QuitApp,
                        tooltip: Some("Matikan Vesper".to_string()),
                    });
                    draw_dock_power_btn(g, pw_rc, hover_idx == Some(zpw), surf.is_light, theme.danger);
                    rx = pw_rc.left - 6.0;
                }
                let lk_rc = D2D_RECT_F {
                    left: rx - lk_sz,
                    top: bar_y + (hf - lk_sz) * 0.5,
                    right: rx,
                    bottom: bar_y + (hf + lk_sz) * 0.5,
                };
                let zlk = zones.len();
                zones.push(HitZone {
                    rect: lk_rc,
                    action: HitAction::ToggleWidgetLock,
                    tooltip: Some(if widgets_locked { "Buka Kunci Widget".to_string() } else { "Kunci Widget".to_string() }),
                });
                draw_dock_lock_btn(g, lk_rc, hover_idx == Some(zlk), widgets_locked, surf.is_light, theme.accent, theme.warn, surf.text_secondary);
                rx = lk_rc.left - 8.0;

                if settings.dock_show_battery_hub {
                    let bh_rc = D2D_RECT_F {
                        left: rx - lk_sz,
                        top: bar_y + (hf - lk_sz) * 0.5,
                        right: rx,
                        bottom: bar_y + (hf + lk_sz) * 0.5,
                    };
                    let zbh = zones.len();
                    zones.push(HitZone {
                        rect: bh_rc,
                        action: HitAction::RefreshPeripherals,
                        tooltip: Some(bhub_tip.clone()),
                    });
                    draw_dock_bhub_btn(g, bh_rc, hover_idx == Some(zbh), surf.is_light, theme, periph, surf.text_primary, surf.text_secondary);
                    rx = bh_rc.left - 8.0;
                }

                let pct = if snap.has_battery { snap.battery_percent } else { snap.cpu_percent.round() as u8 };
                let pct_txt = format!("{pct}%");
                g.draw_text(
                    &pct_txt,
                    D2D_RECT_F { left: rx - 36.0, top: bar_y + 2.0, right: rx, bottom: bar_y + hf - 2.0 },
                    11.5,
                    2,
                    true,
                    false,
                    TextAlign::Right,
                    color_f(surf.text_primary, 0.95),
                );
                rx -= 62.0;
                g.draw_battery_icon(
                    rx,
                    bar_y + (hf - 14.0) * 0.5,
                    pct,
                    snap.has_battery,
                    snap.is_charging,
                    surf.is_light,
                    surf.text_primary,
                    theme.ok,
                    theme.warn,
                    theme.danger,
                );
                rx -= 10.0;
                let sys_txt = if let Some(gt) = snap.gpu_temp_c {
                    format!("CPU {:.0}%  GPU {:.0}°C", snap.cpu_percent, gt)
                } else {
                    format!("CPU {:.0}%  RAM {:.0}%", snap.cpu_percent, snap.ram_percent)
                };
                g.draw_text(
                    &sys_txt,
                    D2D_RECT_F { left: rx - 134.0, top: bar_y + 2.0, right: rx, bottom: bar_y + hf - 2.0 },
                    10.5,
                    1,
                    true,
                    false,
                    TextAlign::Right,
                    color_f(surf.text_secondary, 0.95),
                );
            }

            // Floating Glass Pill Tooltip directly above hovered item
            if let Some(hi) = hover_idx {
                if let Some(z) = zones.get(hi) {
                    if let Some(tip) = &z.tooltip {
                        let tw = ((tip.chars().count() as f32) * 6.4 + 18.0).clamp(46.0, 260.0);
                        let th = 22.0f32;
                        let cx = (z.rect.left + z.rect.right) * 0.5;
                        let tl = (cx - tw * 0.5).clamp(4.0, (win_wf - tw - 4.0).max(4.0));
                        let tb = (z.rect.top - 7.0).clamp(th + 2.0, bar_y - 4.0);
                        let trc = D2D_RECT_F { left: tl, top: tb - th, right: tl + tw, bottom: tb };
                        let tip_bg = if surf.is_light {
                            rgba_u8(248, 250, 252, 232)
                        } else {
                            rgba_u8(15, 23, 42, 228)
                        };
                        let tip_bd = if surf.is_light {
                            rgba_u8(15, 23, 42, 42)
                        } else {
                            rgba_u8(255, 255, 255, 48)
                        };
                        let rr = D2D1_ROUNDED_RECT { rect: trc, radiusX: 10.0, radiusY: 10.0 };
                        if let Ok(br) = g.brush(tip_bg) {
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if let Ok(bd) = g.brush(tip_bd) {
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
                        }
                        g.draw_text(
                            tip,
                            trc,
                            10.8,
                            1,
                            false,
                            false,
                            TextAlign::Center,
                            color_f(surf.text_primary, 0.98),
                        );
                    }
                }
            }
        });

        self.hit_zones = zones;
        if !self.dodged && settings.dock_overlay_taskbar {
            raise_topmost(self.hwnd);
        }
    }
}

fn draw_inner_module_card(g: &GfxEngine, rc: D2D_RECT_F, surf: SurfaceStyle, radius: f32) {
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: radius, radiusY: radius };
    let bg = if surf.is_light {
        rgba_u8(15, 23, 42, 14)
    } else {
        rgba_u8(255, 255, 255, 16)
    };
    let rim = if surf.is_light {
        rgba_u8(15, 23, 42, 28)
    } else {
        rgba_u8(255, 255, 255, 32)
    };
    if let Ok(br) = g.brush(bg) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if let Ok(bd) = g.brush(rim) {
        unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 0.9, None) };
    }
}

fn draw_dock_lock_btn(
    g: &GfxEngine,
    rc: D2D_RECT_F,
    hovered: bool,
    locked: bool,
    is_light: bool,
    accent: Rgb,
    warn: Rgb,
    text_secondary: Rgb,
) {
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
    let fill = if locked {
        color_f(warn, if hovered { 0.34 } else { 0.24 })
    } else if hovered {
        color_f(accent, 0.24)
    } else if is_light {
        rgba_u8(15, 23, 42, 16)
    } else {
        rgba_u8(255, 255, 255, 16)
    };
    if let Ok(br) = g.brush(fill) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if locked || hovered {
        let bcol = if locked { color_f(warn, 0.78) } else { color_f(accent, 0.72) };
        if let Ok(bd) = g.brush(bcol) {
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
        }
    }
    let gcol = if locked { color_f(warn, 0.98) } else { color_f(text_secondary, 0.94) };
    let sz = ((rc.right - rc.left) * 0.42).clamp(13.0, 19.0);
    g.draw_glyph(
        if locked { "lock" } else { "unlock" },
        (rc.left + rc.right) * 0.5,
        (rc.top + rc.bottom) * 0.5,
        sz,
        gcol,
    );
}

fn format_periph_tooltip(periph: &PeripheralSnapshot) -> String {
    if periph.devices.is_empty() {
        return "BatteryHub: Belum ada perangkat (Klik pindai)".to_string();
    }
    periph
        .devices
        .iter()
        .take(3)
        .map(|d| {
            if d.charging {
                format!("{} {}% (Mengisi)", d.name, d.percent)
            } else {
                format!("{} {}%", d.name, d.percent)
            }
        })
        .collect::<Vec<_>>()
        .join("  |  ")
}

#[allow(clippy::too_many_arguments)]
fn draw_dock_bhub_btn(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    hovered: bool,
    is_light: bool,
    theme: &Theme,
    periph: &PeripheralSnapshot,
    text_primary: Rgb,
    text_secondary: Rgb,
) {
    draw_dock_slot_bg(g, rc, hovered, false, is_light, theme.accent);
    let cx = (rc.left + rc.right) * 0.5;
    let cy = (rc.top + rc.bottom) * 0.5;
    let track = if is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 28) };
    if let Some(d) = periph.devices.first() {
        let rcol = if d.charging { theme.ok } else if d.percent <= 20 { theme.danger } else if d.percent <= 45 { theme.warn } else { theme.ok };
        let r = ((rc.right - rc.left) * 0.34).clamp(10.0, 15.0);
        g.draw_arc_ring(cx, cy, r, 2.2, d.percent as f32, track, color_f(rcol, 0.96));
        g.draw_device_icon(d.kind, cx, cy, (r * 0.95).clamp(10.5, 14.5), color_f(text_primary, 0.96));
    } else {
        g.draw_device_icon(DeviceKind::Mouse, cx, cy, ((rc.right - rc.left) * 0.40).clamp(12.0, 17.0), color_f(text_secondary, 0.90));
    }
}

fn draw_dock_power_btn(g: &GfxEngine, rc: D2D_RECT_F, hovered: bool, is_light: bool, danger: Rgb) {
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
    let fill = if hovered {
        color_f(danger, 0.90)
    } else if is_light {
        color_f(danger, 0.14)
    } else {
        color_f(danger, 0.18)
    };
    if let Ok(br) = g.brush(fill) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let rim = if hovered { color_f(danger, 0.98) } else { color_f(danger, 0.42) };
    if let Ok(bd) = g.brush(rim) {
        unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.05, None) };
    }
    let cx = (rc.left + rc.right) * 0.5;
    let cy = (rc.top + rc.bottom) * 0.5;
    let r = ((rc.right - rc.left) * 0.21).clamp(5.2, 7.6);
    let fg = if hovered { rgba_u8(255, 255, 255, 250) } else { color_f(danger, 0.96) };
    if let Ok(br) = g.brush(fg) {
        let mut prev: Option<D2D_POINT_2F> = None;
        let segs = 18;
        let a0 = -PI * 0.25;
        let a1 = PI * 1.25;
        for i in 0..=segs {
            let t = (i as f32) / (segs as f32);
            let ang = a0 + (a1 - a0) * t;
            let pt = D2D_POINT_2F { x: cx + r * ang.cos(), y: cy + r * ang.sin() };
            if let Some(p) = prev {
                unsafe { g.rt.DrawLine(p, pt, &br, 1.75, None) };
            }
            prev = Some(pt);
        }
        unsafe {
            g.rt.DrawLine(
                D2D_POINT_2F { x: cx, y: cy - r * 1.12 },
                D2D_POINT_2F { x: cx, y: cy - r * 0.08 },
                &br,
                1.85,
                None,
            );
        }
    }
}

fn draw_dock_slot_bg(g: &GfxEngine, rc: D2D_RECT_F, hovered: bool, active: bool, is_light: bool, accent: Rgb) {
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 10.0, radiusY: 10.0 };
    let fill = if hovered {
        color_f(accent, 0.24)
    } else if active {
        if is_light { rgba_u8(15, 23, 42, 22) } else { rgba_u8(255, 255, 255, 22) }
    } else if is_light {
        rgba_u8(15, 23, 42, 10)
    } else {
        rgba_u8(255, 255, 255, 10)
    };
    if let Ok(br) = g.brush(fill) {
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if hovered {
        if let Ok(bdr) = g.brush(color_f(accent, 0.76)) {
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bdr, 1.15, None) };
        }
    }
}

fn draw_dock_web_badge(g: &mut GfxEngine, ico_rc: D2D_RECT_F, name: &str, url: &str, sc: f32) {
    let low = format!("{url} {name}").to_lowercase();
    let (bg, tag) = if low.contains("youtube") {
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
    };
    let rad = ((ico_rc.right - ico_rc.left) * 0.28).clamp(5.0, 9.0);
    if let Ok(br) = g.brush(color_f(bg, 0.94)) {
        let rr = D2D1_ROUNDED_RECT { rect: ico_rc, radiusX: rad, radiusY: rad };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if tag == "play" {
        g.draw_glyph(
            "play",
            (ico_rc.left + ico_rc.right) * 0.5 + 0.8,
            (ico_rc.top + ico_rc.bottom) * 0.5,
            11.0 * sc,
            rgba_u8(255, 255, 255, 250),
        );
    } else {
        let txt = if tag.is_empty() {
            name.chars().take(2).collect::<String>().to_uppercase()
        } else {
            tag.to_string()
        };
        g.draw_text(
            &txt,
            ico_rc,
            10.5 * sc,
            2,
            false,
            false,
            TextAlign::Center,
            rgba_u8(255, 255, 255, 252),
        );
    }
}

fn launch_or_focus_entry(app: &DockAppEntry, open_wins: &[OpenWindow], browser_path: &str) {
    if !app.url.trim().is_empty() {
        let _ = open_url_with_browser(&app.url, browser_path);
        return;
    }
    if !app.path.trim().is_empty() {
        if let Some(w) = open_wins.iter().find(|w| {
            (!w.exe_path.is_empty() && w.exe_path.eq_ignore_ascii_case(&app.path))
                || (!app.path.to_lowercase().starts_with("shell:")
                    && Path::new(&app.path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map_or(false, |st| w.proc_name.eq_ignore_ascii_case(st)))
        }) {
            toggle_or_focus_window(w.hwnd);
            return;
        }
        let _ = launch_local_exe(&app.path, &app.args);
    }
}

pub fn local_hhmm() -> String {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let _ = SystemTime::now().duration_since(UNIX_EPOCH);
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}
