use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, SetCursor, ShowWindow, IDC_ARROW, IDC_HAND, IDC_SIZENS, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::audio::{
    capture_audio_snapshot, set_default_audio_device, set_master_volume, set_session_volume,
    toggle_master_mute, toggle_session_mute, AudioMixerSnapshot,
};
use crate::config::{ClipboardItem, Rgb, Settings, Theme};
use crate::dock::local_hhmm;
use crate::media::{
    format_duration, get_app_or_master_volume, set_app_or_master_volume, toggle_app_or_master_mute,
    MediaController, MediaSnapshot,
};
use crate::platform::{
    classify_clipboard_file_kind, cursor_pos, format_speed, get_clipboard_files,
    get_clipboard_text, indonesian_day_name, indonesian_month_full, indonesian_month_short,
    launch_local_exe, local_datetime, open_shell_item, primary_monitor_rect, raise_topmost,
    set_clipboard_files, set_clipboard_text, toggle_or_focus_window, OpenWindow, SystemSnapshot,
};
use crate::render::{color_f, rgba_u8, DecodedImage, GfxEngine, LayeredSurface, TextAlign};

const CANVAS_W: i32 = 584;
const CANVAS_H: i32 = 392;
const ANIM_DUR_MS: f32 = 270.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandState {
    Handle,
    Collapsed,
    Expanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IslandTab {
    Media,
    Pomodoro,
    Clipboard,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioSubTab {
    Mixer,
    Output,
    Input,
}

#[derive(Clone)]
enum IslandAction {
    Expand,
    Collapse,
    ToHandle,
    SourcePill,
    TabPomo,
    TabClipboard,
    TabAudio,
    MuteBtn,
    Prev,
    PlayPause,
    Next,
    ToggleLyrics,
    JumpMusic,
    SeekBar(f32, f32),
    LyricLine(f64),
    VolBar(f32, f32),
    PomoPreset(u32, bool),
    PomoToggleRun,
    PomoReset,
    ClipCapture,
    ClipClear,
    ClipRow(usize),
    ClipOpen(usize),
    ClipTogglePin(usize),
    ClipDelete(usize),
    AudioSubTab(AudioSubTab),
    MixerMasterMute,
    MixerMasterBar(f32, f32),
    MixerAppMute(String),
    MixerAppBar(String, f32, f32),
    SelectAudioDevice(String),
}

#[derive(Clone)]
struct Zone {
    rect: D2D_RECT_F,
    action: IslandAction,
}

#[derive(Clone, Copy)]
struct IslandDrag {
    start_state: IslandState,
    start_screen_y: i32,
    cur_dy: f32,
    moved: bool,
}

pub struct DynamicIsland {
    pub hwnd: HWND,
    surface: LayeredSurface,
    pub state: IslandState,
    tab: IslandTab,
    audio_subtab: AudioSubTab,
    pub visible: bool,
    show_lyrics: bool,
    menubar_active: bool,
    // Time-based smooth animation (zero DIB reallocation!)
    cur_w: f32,
    cur_h: f32,
    cur_y: f32,
    from_w: f32,
    from_h: f32,
    from_y: f32,
    tgt_w: f32,
    tgt_h: f32,
    tgt_y: f32,
    anim_start: Instant,
    animating: bool,
    // Spectrum & Lyrics smooth scroll
    spec_phase: f32,
    lyrics_scroll: f32,
    lyrics_manual_offset: f32,
    lyrics_manual_until: Option<Instant>,
    plain_lyrics_scroll: f32,
    plain_lyrics_max_scroll: f32,
    // Pomodoro state
    pomo_total_sec: u32,
    pomo_rem_sec: u32,
    pomo_running: bool,
    pomo_is_break: bool,
    pomo_last_tick: Instant,
    // Audio mixer & volume flyout
    mixer_snap: AudioMixerSnapshot,
    mixer_drag: Option<(String, f32, f32)>,
    vol_flyout_open: bool,
    vol_flyout_close_at: Option<Instant>,
    vol_corridor: Option<D2D_RECT_F>,
    vol_pct: u8,
    vol_muted: bool,
    vol_dragging: bool,
    seek_dragging: bool,
    // Gesture & hover
    drag: Option<IslandDrag>,
    hover_grabber: bool,
    clip_scroll: usize,
    clip_press: Option<(usize, i32, i32)>,
    pending_file_drag: Option<String>,
    zones: Vec<Zone>,
    hover_idx: Option<usize>,
    // Media art & toast
    cover_key: String,
    cover_img: Option<DecodedImage>,
    toast_text: String,
    toast_until: Option<Instant>,
}

fn ease_out_quint(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv * inv * inv
}

impl DynamicIsland {
    pub fn new(hwnd: HWND, settings: &Settings) -> Self {
        let state = if settings.island_hidden_handle {
            IslandState::Handle
        } else {
            IslandState::Collapsed
        };
        let (w, h, y) = match state {
            IslandState::Handle => (116.0, 14.0, 0.0),
            IslandState::Collapsed => (122.0, 32.0, 6.0),
            IslandState::Expanded => (556.0, 216.0, 6.0),
        };
        Self {
            hwnd,
            surface: LayeredSurface::new(),
            state,
            tab: IslandTab::Media,
            audio_subtab: AudioSubTab::Mixer,
            visible: settings.show_island,
            show_lyrics: settings.island_show_lyrics,
            menubar_active: settings.show_menubar,
            cur_w: w,
            cur_h: h,
            cur_y: y,
            from_w: w,
            from_h: h,
            from_y: y,
            tgt_w: w,
            tgt_h: h,
            tgt_y: y,
            anim_start: Instant::now(),
            animating: false,
            spec_phase: 0.0,
            lyrics_scroll: 0.0,
            lyrics_manual_offset: 0.0,
            lyrics_manual_until: None,
            plain_lyrics_scroll: 0.0,
            plain_lyrics_max_scroll: 0.0,
            pomo_total_sec: 25 * 60,
            pomo_rem_sec: 25 * 60,
            pomo_running: false,
            pomo_is_break: false,
            pomo_last_tick: Instant::now(),
            mixer_snap: AudioMixerSnapshot::default(),
            mixer_drag: None,
            vol_flyout_open: false,
            vol_flyout_close_at: None,
            vol_corridor: None,
            vol_pct: 100,
            vol_muted: false,
            vol_dragging: false,
            seek_dragging: false,
            drag: None,
            hover_grabber: false,
            clip_scroll: 0,
            clip_press: None,
            pending_file_drag: None,
            zones: Vec::new(),
            hover_idx: None,
            cover_key: String::new(),
            cover_img: None,
            toast_text: String::new(),
            toast_until: None,
        }
    }

    pub fn set_visible(&mut self, vis: bool) {
        self.visible = vis;
        unsafe {
            let _ = ShowWindow(self.hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if vis {
            raise_topmost(self.hwnd);
        }
    }

    pub fn ensure_topmost(&self) {
        if self.visible && !self.animating && self.drag.is_none() {
            raise_topmost(self.hwnd);
        }
    }

    pub fn sync_settings(&mut self, settings: &Settings) {
        self.show_lyrics = settings.island_show_lyrics;
        self.menubar_active = settings.show_menubar;
    }

    pub fn is_animating(&self) -> bool {
        self.animating || self.drag.is_some()
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn take_pending_file_drag(&mut self) -> Option<String> {
        self.pending_file_drag.take()
    }

    pub fn on_files_dropped(&mut self, paths: &[String], settings: &mut Settings) -> usize {
        let added = add_files_to_clipboard_shelf(paths, settings);
        if added > 0 {
            self.tab = IslandTab::Clipboard;
            self.state = IslandState::Expanded;
            self.vol_flyout_open = false;
            self.clip_scroll = 0;
            self.tgt_w = -1.0;
            if settings.island_hidden_handle {
                settings.island_hidden_handle = false;
                settings.save();
            }
            let msg = if added == 1 {
                "1 file disimpan ke Clipboard Shelf".to_string()
            } else {
                format!("{added} file disimpan ke Clipboard Shelf")
            };
            self.show_toast(&msg);
        }
        added
    }

    pub fn apply_cursor(&self) {
        let cid = if self.drag.is_some()
            || self.state == IslandState::Handle
            || self.hover_grabber
        {
            IDC_SIZENS
        } else if self.hover_idx.is_some() || self.state == IslandState::Collapsed {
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

    fn show_toast(&mut self, msg: &str) {
        self.toast_text = msg.to_string();
        self.toast_until = Some(Instant::now() + Duration::from_millis(1600));
    }

    fn state_geom(&self, st: IslandState, media_active: bool) -> (f32, f32, f32) {
        let top_y = 4.0;
        match st {
            IslandState::Handle => (128.0, 18.0, 0.0),
            IslandState::Collapsed => {
                if media_active {
                    let extra = if self.pomo_running { 48.0 } else { 0.0 };
                    (318.0 + extra, 38.0, top_y)
                } else if self.pomo_running {
                    (178.0, 32.0, top_y)
                } else {
                    (122.0, 32.0, top_y)
                }
            }
            IslandState::Expanded => match self.tab {
                IslandTab::Media => {
                    let w = if self.show_lyrics { 556.0 } else { 404.0 };
                    (w, 216.0, top_y)
                }
                IslandTab::Pomodoro => (416.0, 188.0, top_y),
                IslandTab::Clipboard => (488.0, 294.0, top_y),
                IslandTab::Audio => (468.0, 312.0, top_y),
            },
        }
    }

    fn compute_target_geom(&self, media_active: bool) -> (f32, f32, f32) {
        self.state_geom(self.state, media_active)
    }

    fn retarget(&mut self, tw: f32, th: f32, ty: f32, animate: bool) {
        if (tw - self.tgt_w).abs() < 0.5 && (th - self.tgt_h).abs() < 0.5 && (ty - self.tgt_y).abs() < 0.5 {
            return;
        }
        self.from_w = self.cur_w;
        self.from_h = self.cur_h;
        self.from_y = self.cur_y;
        self.tgt_w = tw;
        self.tgt_h = th;
        self.tgt_y = ty;
        if animate {
            self.anim_start = Instant::now();
            self.animating = true;
        } else {
            self.cur_w = tw;
            self.cur_h = th;
            self.cur_y = ty;
            self.animating = false;
        }
    }

    pub fn step_animation(&mut self, animate: bool, media_playing: bool) -> bool {
        let mut dirty = false;

        // Tick Pomodoro 1Hz
        if self.pomo_running && self.pomo_last_tick.elapsed() >= Duration::from_secs(1) {
            let secs = self.pomo_last_tick.elapsed().as_secs() as u32;
            self.pomo_last_tick = Instant::now();
            if self.pomo_rem_sec > secs {
                self.pomo_rem_sec -= secs;
            } else {
                self.pomo_rem_sec = 0;
                self.pomo_running = false;
                self.show_toast(if self.pomo_is_break { "Waktu rehat selesai" } else { "Sesi fokus selesai" });
            }
            dirty = true;
        }

        if let Some(close_at) = self.vol_flyout_close_at {
            if Instant::now() >= close_at && !self.vol_dragging {
                self.vol_flyout_close_at = None;
                if self.vol_flyout_open {
                    self.vol_flyout_open = false;
                    dirty = true;
                }
            }
        }

        if let Some(until) = self.toast_until {
            if Instant::now() >= until {
                self.toast_until = None;
                self.toast_text.clear();
                dirty = true;
            }
        }

        if let Some(until) = self.lyrics_manual_until {
            if Instant::now() >= until {
                self.lyrics_manual_until = None;
                self.lyrics_manual_offset = 0.0;
                dirty = true;
            }
        }

        if media_playing && self.state == IslandState::Collapsed {
            self.spec_phase += 0.19;
            dirty = true;
        }

        if self.animating {
            if !animate {
                self.cur_w = self.tgt_w;
                self.cur_h = self.tgt_h;
                self.cur_y = self.tgt_y;
                self.animating = false;
                dirty = true;
            } else {
                let elapsed = self.anim_start.elapsed().as_secs_f32() * 1000.0;
                let t = (elapsed / ANIM_DUR_MS).clamp(0.0, 1.0);
                let e = ease_out_quint(t);
                self.cur_w = self.from_w + (self.tgt_w - self.from_w) * e;
                self.cur_h = self.from_h + (self.tgt_h - self.from_h) * e;
                self.cur_y = self.from_y + (self.tgt_y - self.from_y) * e;
                if t >= 1.0 {
                    self.cur_w = self.tgt_w;
                    self.cur_h = self.tgt_h;
                    self.cur_y = self.tgt_y;
                    self.animating = false;
                }
                dirty = true;
            }
        }

        dirty
    }

    pub fn refresh_mixer_if_open(&mut self) {
        if self.state == IslandState::Expanded && self.tab == IslandTab::Audio && self.mixer_drag.is_none() {
            self.mixer_snap = capture_audio_snapshot();
        }
    }

    pub fn on_mouse_move(
        &mut self,
        x: f32,
        y: f32,
        media: &MediaSnapshot,
        ctrl: &MediaController,
        settings: &mut Settings,
    ) -> bool {
        if let Some((idx, sx, sy)) = self.clip_press {
            let cur = cursor_pos();
            if (cur.x - sx).abs() + (cur.y - sy).abs() >= 7 {
                self.clip_press = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(item) = settings.clipboard_items.get(idx) {
                    if matches!(item.kind.as_str(), "file" | "image" | "folder")
                        && Path::new(&item.content).exists()
                    {
                        self.pending_file_drag = Some(item.content.clone());
                        return false;
                    }
                }
            }
        }

        // Live elastic follow-the-cursor stretch while pulling down or pushing up
        if let Some(d) = &mut self.drag {
            let dy = (cursor_pos().y - d.start_screen_y) as f32;
            if dy.abs() >= 5.0 {
                d.moved = true;
            }
            d.cur_dy = dy;
            let start_state = d.start_state;
            let media_active = media.selected.as_ref().map_or(false, |m| m.is_playing)
                || (start_state == IslandState::Expanded && media.selected.is_some());
            let (hw, hh, hy) = self.state_geom(IslandState::Handle, media_active);
            let (cw, ch, cy) = self.state_geom(IslandState::Collapsed, media_active);
            let (ew, eh, ey) = self.state_geom(IslandState::Expanded, media_active);
            let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t.clamp(0.0, 1.0);

            match start_state {
                IslandState::Handle => {
                    if dy <= 0.0 {
                        self.cur_w = hw;
                        self.cur_h = hh;
                        self.cur_y = hy;
                    } else if dy <= 44.0 {
                        let t = dy / 44.0;
                        self.cur_w = lerp(hw, cw, t);
                        self.cur_h = lerp(hh, ch, t);
                        self.cur_y = lerp(hy, cy, t);
                    } else {
                        let t = ((dy - 44.0) / 90.0).clamp(0.0, 1.0);
                        self.cur_w = lerp(cw, ew, t);
                        self.cur_h = lerp(ch, eh, t);
                        self.cur_y = ey;
                    }
                }
                IslandState::Collapsed => {
                    if dy >= 0.0 {
                        let t = (dy / 96.0).clamp(0.0, 1.0);
                        self.cur_w = lerp(cw, ew, t);
                        self.cur_h = lerp(ch, eh, t);
                        self.cur_y = cy;
                    } else {
                        let t = (-dy / 34.0).clamp(0.0, 1.0);
                        self.cur_w = lerp(cw, hw, t);
                        self.cur_h = lerp(ch, hh, t);
                        self.cur_y = lerp(cy, hy, t);
                    }
                }
                IslandState::Expanded => {
                    if dy <= 0.0 {
                        let up = -dy;
                        if up <= 105.0 {
                            let t = up / 105.0;
                            self.cur_w = lerp(ew, cw, t);
                            self.cur_h = lerp(eh, ch, t);
                            self.cur_y = ey;
                        } else {
                            let t = ((up - 105.0) / 55.0).clamp(0.0, 1.0);
                            self.cur_w = lerp(cw, hw, t);
                            self.cur_h = lerp(ch, hh, t);
                            self.cur_y = lerp(cy, hy, t);
                        }
                    } else {
                        // Gentle elastic rubber-band stretch when pulling further down
                        let extra = (dy * 0.22).min(18.0);
                        self.cur_w = ew + extra * 0.45;
                        self.cur_h = eh + extra;
                        self.cur_y = ey;
                    }
                }
            }
            self.animating = false;
            self.apply_cursor();
            return true;
        }

        let mut hit = None;
        let mut over_mute_or_flyout = false;
        for (i, z) in self.zones.iter().enumerate() {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                hit = Some(i);
                if matches!(z.action, IslandAction::MuteBtn | IslandAction::VolBar(_, _)) {
                    over_mute_or_flyout = true;
                }
                break;
            }
        }
        let grab_y = self.cur_y + self.cur_h - 16.0;
        let over_grab = self.state == IslandState::Expanded
            && hit.is_none()
            && y >= grab_y
            && y <= self.cur_y + self.cur_h + 4.0;
        let mut dirty = hit != self.hover_idx || over_grab != self.hover_grabber;
        self.hover_idx = hit;
        self.hover_grabber = over_grab;
        self.apply_cursor();

        if let Some((target, l, r)) = self.mixer_drag.clone() {
            let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
            let pct = (ratio * 100.0).round() as u8;
            if target.is_empty() {
                if pct != self.mixer_snap.master_pct {
                    self.mixer_snap.master_pct = pct;
                    self.mixer_snap.master_muted = pct == 0;
                    set_master_volume(pct);
                    dirty = true;
                }
            } else if let Some(sess) = self.mixer_snap.sessions.iter_mut().find(|s| s.proc_name == target) {
                if pct != sess.volume_pct {
                    sess.volume_pct = pct;
                    sess.muted = pct == 0;
                    set_session_volume(&target, pct);
                    dirty = true;
                }
            }
            return dirty;
        }

        if self.seek_dragging {
            if let Some(z) = self.zones.iter().find(|z| matches!(z.action, IslandAction::SeekBar(_, _))) {
                if let IslandAction::SeekBar(l, r) = z.action {
                    if let Some(sel) = &media.selected {
                        if sel.duration_sec > 0.0 {
                            let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0) as f64;
                            ctrl.seek_to(ratio * sel.duration_sec);
                            return true;
                        }
                    }
                }
            }
        }

        if self.vol_dragging {
            if let Some(z) = self.zones.iter().find(|z| matches!(z.action, IslandAction::VolBar(_, _))) {
                if let IslandAction::VolBar(top, bot) = z.action {
                    let ratio = (1.0 - (y - top) / (bot - top).max(1.0)).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u8;
                    if pct != self.vol_pct {
                        self.vol_pct = pct;
                        self.vol_muted = pct == 0;
                        let hint = media.selected.as_ref().map(|m| m.app_name.as_str()).unwrap_or("");
                        set_app_or_master_volume(hint, pct);
                        dirty = true;
                    }
                }
            }
            return dirty;
        }

        if self.state == IslandState::Expanded && self.tab == IslandTab::Media {
            let in_corridor = self.vol_corridor.map_or(false, |c| {
                x >= c.left && x <= c.right && y >= c.top && y <= c.bottom
            });
            let want_open = over_mute_or_flyout || (self.vol_flyout_open && in_corridor);
            if want_open {
                self.vol_flyout_close_at = None;
                if !self.vol_flyout_open {
                    self.vol_flyout_open = true;
                    let hint = media.selected.as_ref().map(|m| m.app_name.as_str()).unwrap_or("");
                    let (v, m) = get_app_or_master_volume(hint);
                    self.vol_pct = v;
                    self.vol_muted = m;
                    dirty = true;
                }
            } else if self.vol_flyout_open && self.vol_flyout_close_at.is_none() {
                self.vol_flyout_close_at = Some(Instant::now() + Duration::from_millis(280));
            }
        }
        dirty
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        let mut dirty = false;
        if self.hover_idx.is_some() {
            self.hover_idx = None;
            dirty = true;
        }
        if self.vol_flyout_open && !self.vol_dragging && self.vol_flyout_close_at.is_none() {
            self.vol_flyout_close_at = Some(Instant::now() + Duration::from_millis(280));
        }
        dirty
    }

    pub fn on_mouse_wheel(&mut self, screen_x: f32, delta: i16, media: &MediaSnapshot, settings: &Settings) -> bool {
        if self.state != IslandState::Expanded {
            return false;
        }
        if self.tab == IslandTab::Clipboard {
            let max_off = settings.clipboard_items.len().saturating_sub(6);
            let next = if delta > 0 {
                self.clip_scroll.saturating_sub(1)
            } else {
                (self.clip_scroll + 1).min(max_off)
            };
            if next != self.clip_scroll {
                self.clip_scroll = next;
                return true;
            }
            return false;
        }
        let mon = primary_monitor_rect();
        let win_x = mon.left + ((mon.right - mon.left) - CANVAS_W) / 2;
        let local_x = screen_x - (win_x as f32);
        if self.tab == IslandTab::Media && self.show_lyrics && local_x > (CANVAS_W as f32) * 0.51 {
            let step = if delta > 0 { -28.0 } else { 28.0 };
            let has_synced = media.selected.as_ref().map_or(false, |s| !s.synced_lyrics.is_empty());
            let has_plain = media.selected.as_ref().map_or(false, |s| !s.plain_lyrics.is_empty());
            if has_synced {
                self.lyrics_manual_offset = (self.lyrics_manual_offset + step).clamp(-240.0, 240.0);
                self.lyrics_manual_until = Some(Instant::now() + Duration::from_secs(4));
                return true;
            } else if has_plain {
                self.plain_lyrics_scroll =
                    (self.plain_lyrics_scroll + step).clamp(0.0, self.plain_lyrics_max_scroll);
                return true;
            }
        }
        let step: i32 = if delta > 0 { 5 } else { -5 };
        let hint = media.selected.as_ref().map(|m| m.app_name.as_str()).unwrap_or("");
        let (cur, _) = get_app_or_master_volume(hint);
        let next = (cur as i32 + step).clamp(0, 100) as u8;
        self.vol_pct = next;
        self.vol_muted = next == 0;
        if self.tab == IslandTab::Media {
            self.vol_flyout_open = true;
        }
        set_app_or_master_volume(hint, next);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_left_down(
        &mut self,
        x: f32,
        y: f32,
        media: &MediaSnapshot,
        ctrl: &MediaController,
        settings: &mut Settings,
        open_wins: &[OpenWindow],
    ) -> bool {
        if matches!(self.state, IslandState::Handle | IslandState::Collapsed) {
            self.drag = Some(IslandDrag {
                start_state: self.state,
                start_screen_y: cursor_pos().y,
                cur_dy: 0.0,
                moved: false,
            });
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
            self.apply_cursor();
            return false;
        }

        let zones = self.zones.clone();
        for z in zones {
            if x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom {
                match z.action {
                    IslandAction::Expand => {
                        self.state = IslandState::Expanded;
                        return true;
                    }
                    IslandAction::Collapse => {
                        self.state = IslandState::Collapsed;
                        self.vol_flyout_open = false;
                        self.tab = IslandTab::Media;
                        return true;
                    }
                    IslandAction::ToHandle => {
                        self.state = IslandState::Handle;
                        self.vol_flyout_open = false;
                        self.tab = IslandTab::Media;
                        settings.island_hidden_handle = true;
                        settings.save();
                        return true;
                    }
                    IslandAction::SourcePill => {
                        if self.tab != IslandTab::Media {
                            self.tab = IslandTab::Media;
                        } else if media.sessions.len() > 1 {
                            ctrl.cycle_session();
                        }
                        return true;
                    }
                    IslandAction::TabPomo => {
                        self.tab = if self.tab == IslandTab::Pomodoro { IslandTab::Media } else { IslandTab::Pomodoro };
                        self.vol_flyout_open = false;
                        return true;
                    }
                    IslandAction::TabClipboard => {
                        self.tab = if self.tab == IslandTab::Clipboard { IslandTab::Media } else { IslandTab::Clipboard };
                        self.vol_flyout_open = false;
                        return true;
                    }
                    IslandAction::TabAudio => {
                        self.tab = if self.tab == IslandTab::Audio { IslandTab::Media } else { IslandTab::Audio };
                        self.vol_flyout_open = false;
                        if self.tab == IslandTab::Audio {
                            self.mixer_snap = capture_audio_snapshot();
                        }
                        return true;
                    }
                    IslandAction::MuteBtn => {
                        let hint = media.selected.as_ref().map(|m| m.app_name.as_str()).unwrap_or("");
                        let (v, m) = toggle_app_or_master_mute(hint);
                        self.vol_pct = v;
                        self.vol_muted = m;
                        return true;
                    }
                    IslandAction::Prev => {
                        ctrl.prev_track();
                        return true;
                    }
                    IslandAction::PlayPause => {
                        ctrl.toggle_play_pause();
                        return true;
                    }
                    IslandAction::Next => {
                        ctrl.next_track();
                        return true;
                    }
                    IslandAction::ToggleLyrics => {
                        self.show_lyrics = !self.show_lyrics;
                        settings.island_show_lyrics = self.show_lyrics;
                        settings.save();
                        return true;
                    }
                    IslandAction::JumpMusic => {
                        jump_to_music_player(media, settings, open_wins);
                        return true;
                    }
                    IslandAction::SeekBar(l, r) => {
                        if let Some(sel) = &media.selected {
                            if sel.duration_sec > 0.0 {
                                let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0) as f64;
                                ctrl.seek_to(ratio * sel.duration_sec);
                                self.seek_dragging = true;
                                return true;
                            }
                        }
                    }
                    IslandAction::LyricLine(ts) => {
                        if settings.lyrics_click_seek {
                            let bridge_off = media.selected.as_ref().map_or(0.0, |m| m.lyric_offset_sec);
                            let off = (settings.lyrics_offset_ms as f64) / 1000.0 + bridge_off;
                            ctrl.seek_to((ts - off).max(0.0));
                            self.lyrics_manual_offset = 0.0;
                            self.lyrics_manual_until = None;
                            return true;
                        }
                    }
                    IslandAction::VolBar(top, bot) => {
                        self.vol_dragging = true;
                        self.vol_flyout_close_at = None;
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        let ratio = (1.0 - (y - top) / (bot - top).max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u8;
                        self.vol_pct = pct;
                        self.vol_muted = pct == 0;
                        let hint = media.selected.as_ref().map(|m| m.app_name.as_str()).unwrap_or("");
                        set_app_or_master_volume(hint, pct);
                        return true;
                    }
                    IslandAction::PomoPreset(mins, is_brk) => {
                        self.pomo_total_sec = mins * 60;
                        self.pomo_rem_sec = mins * 60;
                        self.pomo_is_break = is_brk;
                        self.pomo_running = false;
                        return true;
                    }
                    IslandAction::PomoToggleRun => {
                        if self.pomo_rem_sec == 0 {
                            self.pomo_rem_sec = self.pomo_total_sec;
                        }
                        self.pomo_running = !self.pomo_running;
                        self.pomo_last_tick = Instant::now();
                        return true;
                    }
                    IslandAction::PomoReset => {
                        self.pomo_running = false;
                        self.pomo_rem_sec = self.pomo_total_sec;
                        return true;
                    }
                    IslandAction::ClipCapture => {
                        let files = get_clipboard_files();
                        if !files.is_empty() {
                            let added = add_files_to_clipboard_shelf(&files, settings);
                            if added > 0 {
                                self.clip_scroll = 0;
                                self.show_toast(&format!("{added} file disimpan ke Clipboard Shelf"));
                                return true;
                            }
                        }
                        if let Some(txt) = get_clipboard_text() {
                            let preview: String = txt.lines().next().unwrap_or(&txt).chars().take(42).collect();
                            let was_pinned = settings
                                .clipboard_items
                                .iter()
                                .find(|it| it.content == txt)
                                .map_or(false, |it| it.pinned);
                            settings.clipboard_items.retain(|it| it.content != txt);
                            settings.clipboard_items.insert(
                                0,
                                ClipboardItem {
                                    id: format!("c{}", Instant::now().elapsed().as_nanos()),
                                    kind: "text".to_string(),
                                    label: preview,
                                    content: txt,
                                    pinned: was_pinned,
                                },
                            );
                            prune_clipboard_shelf(&mut settings.clipboard_items, 14);
                            settings.save();
                            self.clip_scroll = 0;
                            self.show_toast("Teks disimpan ke Clipboard Shelf");
                        } else {
                            self.show_toast("Clipboard kosong");
                        }
                        return true;
                    }
                    IslandAction::ClipClear => {
                        settings.clipboard_items.retain(|it| it.pinned);
                        self.clip_scroll = 0;
                        settings.save();
                        self.show_toast("Item non-pin dibersihkan");
                        return true;
                    }
                    IslandAction::ClipRow(idx) => {
                        let cur = cursor_pos();
                        self.clip_press = Some((idx, cur.x, cur.y));
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        return false;
                    }
                    IslandAction::ClipOpen(idx) => {
                        if let Some(item) = settings.clipboard_items.get(idx) {
                            if Path::new(&item.content).exists() {
                                if open_shell_item(&item.content) {
                                    self.show_toast("Membuka file...");
                                } else {
                                    self.show_toast("Gagal membuka file");
                                }
                            } else {
                                self.show_toast("File sudah dipindah atau dihapus");
                            }
                        }
                        return true;
                    }
                    IslandAction::ClipTogglePin(idx) => {
                        if let Some(item) = settings.clipboard_items.get_mut(idx) {
                            item.pinned = !item.pinned;
                            let pinned = item.pinned;
                            settings.save();
                            self.show_toast(if pinned {
                                "Item di-pin (terkunci aman)"
                            } else {
                                "Pin dilepas"
                            });
                        }
                        return true;
                    }
                    IslandAction::ClipDelete(idx) => {
                        if idx < settings.clipboard_items.len() {
                            settings.clipboard_items.remove(idx);
                            let max_off = settings.clipboard_items.len().saturating_sub(6);
                            self.clip_scroll = self.clip_scroll.min(max_off);
                            settings.save();
                            self.show_toast("Item dihapus dari Shelf");
                        }
                        return true;
                    }
                    IslandAction::AudioSubTab(st) => {
                        self.audio_subtab = st;
                        self.mixer_snap = capture_audio_snapshot();
                        return true;
                    }
                    IslandAction::MixerMasterMute => {
                        toggle_master_mute();
                        self.mixer_snap = capture_audio_snapshot();
                        return true;
                    }
                    IslandAction::MixerMasterBar(l, r) => {
                        let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u8;
                        self.mixer_snap.master_pct = pct;
                        self.mixer_snap.master_muted = pct == 0;
                        self.mixer_drag = Some((String::new(), l, r));
                        set_master_volume(pct);
                        return true;
                    }
                    IslandAction::MixerAppMute(proc_name) => {
                        toggle_session_mute(&proc_name);
                        self.mixer_snap = capture_audio_snapshot();
                        return true;
                    }
                    IslandAction::MixerAppBar(proc_name, l, r) => {
                        let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u8;
                        if let Some(s) = self.mixer_snap.sessions.iter_mut().find(|s| s.proc_name == proc_name) {
                            s.volume_pct = pct;
                            s.muted = pct == 0;
                        }
                        self.mixer_drag = Some((proc_name.clone(), l, r));
                        set_session_volume(&proc_name, pct);
                        return true;
                    }
                    IslandAction::SelectAudioDevice(dev_id) => {
                        if set_default_audio_device(&dev_id) {
                            self.mixer_snap = capture_audio_snapshot();
                            self.show_toast("Perangkat audio diganti");
                        }
                        return true;
                    }
                }
            }
        }
        if self.state == IslandState::Expanded {
            self.vol_flyout_open = false;
            self.drag = Some(IslandDrag {
                start_state: IslandState::Expanded,
                start_screen_y: cursor_pos().y,
                cur_dy: 0.0,
                moved: false,
            });
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
            self.apply_cursor();
            return false;
        }
        false
    }

    pub fn on_left_up(&mut self, settings: &mut Settings) -> bool {
        if let Some((idx, _, _)) = self.clip_press.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if let Some(item) = settings.clipboard_items.get(idx) {
                if matches!(item.kind.as_str(), "file" | "image" | "folder") {
                    if !Path::new(&item.content).exists() {
                        self.show_toast("File tidak ditemukan di lokasi asal");
                    } else if set_clipboard_files(&[&item.content]) {
                        self.show_toast("File disalin (siap Ctrl+V)");
                    }
                } else if set_clipboard_text(&item.content) {
                    self.show_toast("Teks disalin ke Clipboard");
                }
            }
            return true;
        }
        let had_slider_cap = self.vol_dragging || self.seek_dragging || self.mixer_drag.is_some();
        self.vol_dragging = false;
        self.seek_dragging = false;
        self.mixer_drag = None;
        if had_slider_cap && self.drag.is_none() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if let Some(d) = self.drag.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            let next_state = match d.start_state {
                IslandState::Handle => {
                    if d.cur_dy >= 64.0 {
                        IslandState::Expanded
                    } else if d.cur_dy >= 14.0 || !d.moved {
                        IslandState::Collapsed
                    } else {
                        IslandState::Handle
                    }
                }
                IslandState::Collapsed => {
                    if d.cur_dy <= -14.0 {
                        IslandState::Handle
                    } else if d.cur_dy >= 18.0 || !d.moved {
                        IslandState::Expanded
                    } else {
                        IslandState::Collapsed
                    }
                }
                IslandState::Expanded => {
                    if d.cur_dy <= -92.0 {
                        IslandState::Handle
                    } else if d.cur_dy <= -22.0 || !d.moved {
                        IslandState::Collapsed
                    } else {
                        IslandState::Expanded
                    }
                }
            };
            self.state = next_state;
            if next_state != IslandState::Expanded {
                self.vol_flyout_open = false;
                self.tab = IslandTab::Media;
            }
            let want_hidden = next_state == IslandState::Handle;
            if settings.island_hidden_handle != want_hidden {
                settings.island_hidden_handle = want_hidden;
                settings.save();
            }
            // Force smooth spring settle from the stretched drag geometry to exact target!
            self.tgt_w = -1.0;
            self.apply_cursor();
            return true;
        }
        false
    }

    pub fn render(
        &mut self,
        gfx: &mut GfxEngine,
        settings: &Settings,
        theme: &Theme,
        snap: &SystemSnapshot,
        media: &MediaSnapshot,
    ) {
        if !self.visible {
            return;
        }
        let media_active = media.selected.as_ref().map_or(false, |m| m.is_playing)
            || (self.state == IslandState::Expanded && media.selected.is_some());
        if self.drag.is_none() {
            let (tw, th, ty) = self.compute_target_geom(media_active);
            self.retarget(tw, th, ty, settings.ui_animations);
        }

        if let Some(sel) = &media.selected {
            let ck = format!("{}|{}|{}|{}", sel.app_id, sel.artist, sel.title, sel.art_bytes.len());
            if ck != self.cover_key {
                let decoded = gfx.decode_image_pixels(&sel.art_bytes);
                if decoded.is_some() || sel.art_bytes.is_empty() {
                    self.cover_key = ck;
                    self.cover_img = decoded;
                }
                self.lyrics_scroll = 0.0;
                self.lyrics_manual_offset = 0.0;
                self.plain_lyrics_scroll = 0.0;
                self.plain_lyrics_max_scroll = 0.0;
            }
        } else if !self.cover_key.is_empty() {
            self.cover_key.clear();
            self.cover_img = None;
        }

        let mon = primary_monitor_rect();
        let win_x = mon.left + ((mon.right - mon.left) - CANVAS_W) / 2;
        let win_y = mon.top;

        let pw = self.cur_w;
        let ph = self.cur_h;
        let px = ((CANVAS_W as f32) - pw) * 0.5;
        let py = self.cur_y;

        let mut zones = Vec::new();
        let hover_idx = self.hover_idx;
        let state = self.state;
        let tab = self.tab;
        let audio_subtab = self.audio_subtab;
        let show_lyrics = self.show_lyrics;
        let mixer_snap = self.mixer_snap.clone();
        let vol_open = self.vol_flyout_open && state == IslandState::Expanded && tab == IslandTab::Media && !self.animating;
        let vol_pct = self.vol_pct;
        let vol_muted = self.vol_muted;
        let cover_img = self.cover_img.clone();
        let spec_phase = self.spec_phase;
        let pomo_running = self.pomo_running;
        let pomo_rem = self.pomo_rem_sec;
        let pomo_is_break = self.pomo_is_break;
        let toast = if self.toast_until.is_some() { self.toast_text.clone() } else { String::new() };
        let ready_for_expanded_content = state == IslandState::Expanded
            && self.drag.map_or(true, |d| d.cur_dy > -34.0)
            && pw > self.state_geom(IslandState::Expanded, media_active).0 * 0.80
            && ph > self.state_geom(IslandState::Expanded, media_active).1 * 0.76;
        let is_dragging = self.drag.is_some();
        let hover_grabber = self.hover_grabber;
        let mut next_vol_corridor: Option<D2D_RECT_F> = None;

        // Precompute exact wrapped row heights for synced lyrics (prevents multi-line overlap)
        // and total height for plain lyrics (enables clean top-aligned clipped scrolling).
        let ly_col_l = px + pw * 0.51 + 16.0;
        let ly_col_r = px + pw - 16.0;
        let ly_col_w = (ly_col_r - ly_col_l).max(60.0);
        let ly_view_h = ((py + ph - 14.0) - (py + 48.0)).max(40.0);
        let mut synced_act_opt: Option<usize> = None;
        let mut synced_rows: Vec<(f32, f32)> = Vec::new();
        let mut plain_total_h: f32 = 0.0;

        if ready_for_expanded_content && tab == IslandTab::Media && show_lyrics {
            if let Some(sel) = media.selected.as_ref().filter(|s| !s.synced_lyrics.is_empty()) {
                let off = (settings.lyrics_offset_ms as f64) / 1000.0 + sel.lyric_offset_sec;
                let eff_pos = sel.live_position() + off;
                for (i, line) in sel.synced_lyrics.iter().enumerate() {
                    if line.ts <= eff_pos {
                        synced_act_opt = Some(i);
                    } else {
                        break;
                    }
                }
                let mut acc_y = 0.0f32;
                const ROW_GAP: f32 = 10.0;
                synced_rows.reserve(sel.synced_lyrics.len());
                for (i, line) in sel.synced_lyrics.iter().enumerate() {
                    let is_act = synced_act_opt == Some(i);
                    let h = gfx.measure_wrapped_height(
                        &line.text,
                        ly_col_w,
                        if is_act { 15.0 } else { 12.0 },
                        if is_act { 2 } else { 0 },
                    ) + if is_act { 6.0 } else { 4.0 };
                    synced_rows.push((acc_y, h));
                    acc_y += h + ROW_GAP;
                }
                let focus_idx = synced_act_opt.unwrap_or(0);
                let (fy, fh) = synced_rows.get(focus_idx).copied().unwrap_or((0.0, 26.0));
                let target_scroll = fy + fh * 0.5 + self.lyrics_manual_offset;
                if settings.lyrics_animations {
                    self.lyrics_scroll += (target_scroll - self.lyrics_scroll) * 0.16;
                } else {
                    self.lyrics_scroll = target_scroll;
                }
            } else if let Some(sel) = media.selected.as_ref().filter(|s| !s.plain_lyrics.is_empty()) {
                plain_total_h = gfx.measure_wrapped_height(&sel.plain_lyrics, (ly_col_w - 6.0).max(40.0), 12.5, 0);
                self.plain_lyrics_max_scroll = (plain_total_h - ly_view_h + 10.0).max(0.0);
                self.plain_lyrics_scroll = self.plain_lyrics_scroll.clamp(0.0, self.plain_lyrics_max_scroll);
            }
        }
        let lyrics_scroll = self.lyrics_scroll;
        let plain_scroll = self.plain_lyrics_scroll;
        let plain_max = self.plain_lyrics_max_scroll;

        self.surface.present(gfx, self.hwnd, win_x, win_y, CANVAS_W, CANVAS_H, |g| {
            let pill_rc = D2D_RECT_F { left: px, top: py, right: px + pw, bottom: py + ph };
            let surf = theme.island;

            if state == IslandState::Handle && !self.animating && !is_dragging {
                if let Ok(hbr) = g.brush(rgba_u8(0, 0, 0, 2)) {
                    let hrr = D2D1_ROUNDED_RECT { rect: pill_rc, radiusX: 9.0, radiusY: 9.0 };
                    unsafe { g.rt.FillRoundedRectangle(&hrr, &hbr) };
                }
                if let Ok(br) = g.brush(color_f(theme.accent, 0.86)) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: px + (pw - 76.0) * 0.5, top: py + 4.0, right: px + (pw + 76.0) * 0.5, bottom: py + 8.5 },
                        radiusX: 2.2, radiusY: 2.2,
                    };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                zones.push(Zone { rect: pill_rc, action: IslandAction::Collapse });
                return;
            }

            let rad = if ph > 56.0 { 26.0 } else { ph * 0.5 };
            g.draw_liquid_glass_panel(pill_rc, rad, surf, theme.accent, theme.glass_sheen, 4, is_dragging);

            if state == IslandState::Collapsed || !ready_for_expanded_content {
                if state == IslandState::Collapsed && !self.animating && !is_dragging {
                    zones.push(Zone { rect: pill_rc, action: IslandAction::Expand });
                    let mut right_edge = px + pw - 12.0;
                    g.draw_text(
                        &local_hhmm(),
                        D2D_RECT_F { left: right_edge - 44.0, top: py, right: right_edge, bottom: py + ph },
                        12.5, 1, true, false, TextAlign::Right, color_f(surf.text_secondary, 0.94),
                    );
                    right_edge -= 46.0;

                    if pomo_running {
                        let ptxt = format!("{:02}:{:02}", pomo_rem / 60, pomo_rem % 60);
                        g.draw_text(
                            &ptxt,
                            D2D_RECT_F { left: right_edge - 44.0, top: py, right: right_edge, bottom: py + ph },
                            11.5, 2, true, false, TextAlign::Right, color_f(theme.warn, 0.96),
                        );
                        right_edge -= 46.0;
                    }

                    if let Some(sel) = media.selected.as_ref().filter(|_| media_active) {
                        let disc_rc = D2D_RECT_F { left: px + 10.0, top: py + (ph - 24.0) * 0.5, right: px + 34.0, bottom: py + (ph + 24.0) * 0.5 };
                        draw_cover_or_vinyl(g, disc_rc, cover_img.as_ref(), theme.accent, 6.0);
                        // 5-bar live spectrum on right before clock
                        let sp_x = right_edge - 26.0;
                        let sp_cy = py + ph * 0.5;
                        for (i, off) in [0.0f32, 1.3, 2.6, 3.9, 5.2].iter().enumerate() {
                            let wave = if sel.is_playing { 0.28 + 0.72 * (spec_phase + off).sin().abs() } else { 0.22 };
                            let bh = (15.0 * wave).max(3.0);
                            let bx = sp_x + (i as f32) * 5.0;
                            let br = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: bx, top: sp_cy - bh * 0.5, right: bx + 2.8, bottom: sp_cy + bh * 0.5 },
                                radiusX: 1.4, radiusY: 1.4,
                            };
                            if let Ok(b) = g.brush(color_f(theme.accent, if sel.is_playing { 0.94 } else { 0.40 })) {
                                unsafe { g.rt.FillRoundedRectangle(&br, &b) };
                            }
                        }
                        g.draw_text(
                            &sel.title,
                            D2D_RECT_F { left: disc_rc.right + 8.0, top: py, right: sp_x - 8.0, bottom: py + ph },
                            13.0, 1, false, false, TextAlign::Left, color_f(surf.text_primary, 0.96),
                        );
                    } else {
                        let dot_col = if snap.cpu_percent >= 80.0 { theme.danger } else if snap.cpu_percent >= 55.0 { theme.warn } else { theme.accent };
                        if let Ok(br) = g.brush(color_f(dot_col, 0.95)) {
                            let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: px + 22.0, y: py + ph * 0.5 }, radiusX: 3.5, radiusY: 3.5 };
                            unsafe { g.rt.FillEllipse(&ell, &br) };
                        }
                    }
                }
                return;
            }

            // === EXPANDED TOP BAR ===
            let top_y = py + 12.0;
            let src_txt = match tab {
                IslandTab::Pomodoro => "Focus Timer".to_string(),
                IslandTab::Clipboard => "Clipboard Shelf".to_string(),
                IslandTab::Audio => "Sound Mixer".to_string(),
                IslandTab::Media => {
                    if let Some(sel) = &media.selected {
                        if media.sessions.len() > 1 {
                            format!("{} ({})", sel.app_name, media.sessions.len())
                        } else {
                            sel.app_name.clone()
                        }
                    } else {
                        format!("{}  Vesper", local_hhmm())
                    }
                }
            };
            let src_w = ((src_txt.len() as f32) * 7.0 + 22.0).clamp(80.0, 146.0);
            let src_rc = D2D_RECT_F { left: px + 18.0, top: top_y, right: px + 18.0 + src_w, bottom: top_y + 24.0 };
            let z_src = zones.len();
            zones.push(Zone { rect: src_rc, action: IslandAction::SourcePill });
            let src_rr = D2D1_ROUNDED_RECT { rect: src_rc, radiusX: 11.0, radiusY: 11.0 };
            if let Ok(bg) = g.brush(color_f(theme.accent, if hover_idx == Some(z_src) { 0.24 } else { 0.14 })) {
                unsafe { g.rt.FillRoundedRectangle(&src_rr, &bg) };
            }
            if let Ok(bd) = g.brush(color_f(theme.accent, 0.52)) {
                unsafe { g.rt.DrawRoundedRectangle(&src_rr, &bd, 1.0, None) };
            }
            g.draw_text(&src_txt, src_rc, 11.0, 2, false, false, TextAlign::Center, color_f(surf.accent_text, 0.96));

            // Top-right 4 buttons: Pomodoro, Clipboard, Audio Hub, Close
            let close_rc = D2D_RECT_F { left: px + pw - 42.0, top: top_y, right: px + pw - 16.0, bottom: top_y + 26.0 };
            let audio_rc = D2D_RECT_F { left: close_rc.left - 32.0, top: top_y, right: close_rc.left - 6.0, bottom: top_y + 26.0 };
            let clip_rc = D2D_RECT_F { left: audio_rc.left - 32.0, top: top_y, right: audio_rc.left - 6.0, bottom: top_y + 26.0 };
            let pomo_rc = D2D_RECT_F { left: clip_rc.left - 32.0, top: top_y, right: clip_rc.left - 6.0, bottom: top_y + 26.0 };

            let top_btns = [
                (pomo_rc, "timer", IslandAction::TabPomo, tab == IslandTab::Pomodoro || pomo_running),
                (clip_rc, "clipboard", IslandAction::TabClipboard, tab == IslandTab::Clipboard),
                (audio_rc, "headset", IslandAction::TabAudio, tab == IslandTab::Audio),
                (close_rc, "close", IslandAction::ToHandle, false),
            ];
            for (rc, glyph, act, active) in top_btns {
                let zi = zones.len();
                zones.push(Zone { rect: rc, action: act });
                draw_circle_btn(g, rc, hover_idx == Some(zi), active, surf.is_light, theme.accent);
                let gcol = if active { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_secondary, 0.92) };
                g.draw_glyph(glyph, (rc.left + rc.right) * 0.5, (rc.top + rc.bottom) * 0.5, 11.5, gcol);
            }

            // Telemetry strip between Source Pill and Pomodoro button
            let pct = if snap.has_battery { snap.battery_percent } else { snap.cpu_percent.round() as u8 };
            let pct_rc = D2D_RECT_F { left: pomo_rc.left - 40.0, top: top_y, right: pomo_rc.left - 8.0, bottom: top_y + 24.0 };
            let mut telemetry_left = pomo_rc.left - 8.0;
            if pct_rc.left - 28.0 > src_rc.right + 8.0 {
                g.draw_text(&format!("{pct}%"), pct_rc, 11.5, 2, true, false, TextAlign::Right, color_f(surf.text_primary, 0.95));
                g.draw_battery_icon(
                    pct_rc.left - 24.0, top_y + 5.0, pct, snap.has_battery, snap.is_charging,
                    surf.is_light, surf.text_primary, theme.ok, theme.warn, theme.danger,
                );
                telemetry_left = pct_rc.left - 28.0;
                if telemetry_left - 78.0 > src_rc.right + 76.0 {
                    let net_txt = format!("↓ {}", format_speed(snap.net_down_bps));
                    let net_l = telemetry_left - 76.0;
                    g.draw_text(
                        &net_txt,
                        D2D_RECT_F { left: net_l, top: top_y, right: telemetry_left - 4.0, bottom: top_y + 24.0 },
                        11.0, 1, true, false, TextAlign::Right, color_f(surf.text_primary, 0.90),
                    );
                    telemetry_left = net_l - 6.0;
                }
            }

            let date_l = src_rc.right + 10.0;
            let date_avail = telemetry_left - date_l;
            if date_avail >= 60.0 {
                let dt = local_datetime();
                let day_full = indonesian_day_name(dt.weekday);
                let use_full_month = show_lyrics && tab == IslandTab::Media;
                let mon_str = if use_full_month {
                    indonesian_month_full(dt.month)
                } else {
                    indonesian_month_short(dt.month)
                };
                let date_txt = if use_full_month {
                    if date_avail >= 122.0 {
                        format!("{day_full}, {} {mon_str}", dt.day)
                    } else {
                        let day_short: String = day_full.chars().take(3).collect();
                        format!("{day_short}, {} {mon_str}", dt.day)
                    }
                } else if date_avail >= 102.0 {
                    format!("{day_full}, {} {mon_str}", dt.day)
                } else {
                    let day_short: String = day_full.chars().take(3).collect();
                    format!("{day_short}, {} {mon_str}", dt.day)
                };
                g.draw_text(
                    &date_txt,
                    D2D_RECT_F { left: date_l, top: top_y, right: telemetry_left, bottom: top_y + 24.0 },
                    11.5, 1, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.92),
                );
            }

            // === TAB BODY ===
            match tab {
                IslandTab::Pomodoro => {
                    let phase_lbl = if pomo_is_break { "SESI REHAT" } else { "SESI FOKUS" };
                    let time_lbl = format!("{:02}:{:02}", pomo_rem / 60, pomo_rem % 60);
                    g.draw_text(phase_lbl, D2D_RECT_F { left: px + 22.0, top: py + 50.0, right: px + 180.0, bottom: py + 84.0 }, 13.0, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.96));
                    g.draw_text(&time_lbl, D2D_RECT_F { left: px + pw - 160.0, top: py + 44.0, right: px + pw - 22.0, bottom: py + 90.0 }, 30.0, 2, true, false, TextAlign::Right, color_f(surf.text_primary, 0.98));

                    let presets = [("15m", 15u32, false), ("25m", 25, false), ("45m", 45, false), ("5m Rehat", 5, true)];
                    let bw = (pw - 44.0 - 18.0) / 4.0;
                    for (i, (lbl, mins, brk)) in presets.iter().enumerate() {
                        let bx = px + 22.0 + (i as f32) * (bw + 6.0);
                        let rc = D2D_RECT_F { left: bx, top: py + 98.0, right: bx + bw, bottom: py + 126.0 };
                        let zi = zones.len();
                        zones.push(Zone { rect: rc, action: IslandAction::PomoPreset(*mins, *brk) });
                        let active = self.pomo_total_sec == mins * 60 && pomo_is_break == *brk;
                        draw_pill_btn(g, rc, lbl, hover_idx == Some(zi), active, surf, theme);
                    }

                    let start_rc = D2D_RECT_F { left: px + 22.0, top: py + 138.0, right: px + pw - 116.0, bottom: py + 170.0 };
                    let z_st = zones.len();
                    zones.push(Zone { rect: start_rc, action: IslandAction::PomoToggleRun });
                    let slbl = if pomo_running { "Jeda Timer" } else { "Mulai Fokus" };
                    draw_pill_btn(g, start_rc, slbl, hover_idx == Some(z_st), true, surf, theme);

                    let rst_rc = D2D_RECT_F { left: px + pw - 106.0, top: py + 138.0, right: px + pw - 22.0, bottom: py + 170.0 };
                    let z_rs = zones.len();
                    zones.push(Zone { rect: rst_rc, action: IslandAction::PomoReset });
                    draw_pill_btn(g, rst_rc, "Reset", hover_idx == Some(z_rs), false, surf, theme);
                }
                IslandTab::Clipboard => {
                    let cap_rc = D2D_RECT_F { left: px + 18.0, top: py + 46.0, right: px + pw - 134.0, bottom: py + 72.0 };
                    let z_cp = zones.len();
                    zones.push(Zone { rect: cap_rc, action: IslandAction::ClipCapture });
                    draw_pill_btn(g, cap_rc, "+ Simpan Clipboard (File / Teks)", hover_idx == Some(z_cp), true, surf, theme);

                    let clr_rc = D2D_RECT_F { left: px + pw - 126.0, top: py + 46.0, right: px + pw - 18.0, bottom: py + 72.0 };
                    let z_cl = zones.len();
                    zones.push(Zone { rect: clr_rc, action: IslandAction::ClipClear });
                    draw_pill_btn(g, clr_rc, "Hapus Non-Pin", hover_idx == Some(z_cl), false, surf, theme);

                    if settings.clipboard_items.is_empty() {
                        g.draw_text(
                            "Tarik file dari Explorer ke Dynamic Island atau Dock bawah",
                            D2D_RECT_F { left: px + 20.0, top: py + 132.0, right: px + pw - 20.0, bottom: py + 158.0 },
                            12.2, 2, false, false, TextAlign::Center, color_f(surf.text_primary, 0.88),
                        );
                        g.draw_text(
                            "File tersimpan di sini: tinggal seret keluar, klik untuk Ctrl+V, atau klik Buka",
                            D2D_RECT_F { left: px + 20.0, top: py + 158.0, right: px + pw - 20.0, bottom: py + 184.0 },
                            10.6, 0, false, false, TextAlign::Center, color_f(surf.text_secondary, 0.78),
                        );
                    } else {
                        let total = settings.clipboard_items.len();
                        let max_off = total.saturating_sub(6);
                        let start = self.clip_scroll.min(max_off);
                        let mut ry = py + 80.0;
                        for (i, item) in settings.clipboard_items.iter().enumerate().skip(start).take(6) {
                            let is_file = matches!(item.kind.as_str(), "file" | "image" | "folder");
                            let del_rc = D2D_RECT_F { left: px + pw - 42.0, top: ry, right: px + pw - 18.0, bottom: ry + 26.0 };
                            let pin_rc = D2D_RECT_F { left: del_rc.left - 54.0, top: ry, right: del_rc.left - 4.0, bottom: ry + 26.0 };
                            let row_right = if is_file { pin_rc.left - 48.0 } else { pin_rc.left - 5.0 };
                            let row_rc = D2D_RECT_F { left: px + 18.0, top: ry, right: row_right, bottom: ry + 26.0 };

                            let zi = zones.len();
                            zones.push(Zone { rect: row_rc, action: IslandAction::ClipRow(i) });
                            let rbg = if hover_idx == Some(zi) {
                                if item.pinned { color_f(theme.warn, 0.24) } else { color_f(theme.accent, 0.22) }
                            } else if item.pinned {
                                color_f(theme.warn, 0.14)
                            } else if surf.is_light {
                                rgba_u8(15, 23, 42, 10)
                            } else {
                                rgba_u8(255, 255, 255, 10)
                            };
                            let row_rr = D2D1_ROUNDED_RECT { rect: row_rc, radiusX: 8.0, radiusY: 8.0 };
                            if let Ok(br) = g.brush(rbg) {
                                unsafe { g.rt.FillRoundedRectangle(&row_rr, &br) };
                            }
                            if item.pinned {
                                if let Ok(bd) = g.brush(color_f(theme.warn, 0.56)) {
                                    unsafe { g.rt.DrawRoundedRectangle(&row_rr, &bd, 1.0, None) };
                                }
                                if let Ok(bar) = g.brush(color_f(theme.warn, 0.96)) {
                                    let brc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: row_rc.left + 2.0, top: ry + 4.0, right: row_rc.left + 5.0, bottom: ry + 22.0 },
                                        radiusX: 1.5,
                                        radiusY: 1.5,
                                    };
                                    unsafe { g.rt.FillRoundedRectangle(&brc, &bar) };
                                }
                            }

                            let (badge_txt, badge_col) = match item.kind.as_str() {
                                "image" => ("IMG", Rgb::new(244, 114, 182)),
                                "folder" => ("DIR", Rgb::new(245, 158, 11)),
                                "file" => ("FILE", Rgb::new(56, 189, 248)),
                                _ => ("TXT", theme.accent),
                            };
                            let badge_l = row_rc.left + if item.pinned { 8.5 } else { 6.0 };
                            let brc = D2D_RECT_F { left: badge_l, top: ry + 4.5, right: badge_l + 32.0, bottom: ry + 21.5 };
                            if let Ok(bbr) = g.brush(color_f(badge_col, 0.22)) {
                                let brr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 5.0, radiusY: 5.0 };
                                unsafe { g.rt.FillRoundedRectangle(&brr, &bbr) };
                            }
                            g.draw_text(badge_txt, brc, 8.4, 2, true, false, TextAlign::Center, color_f(badge_col, 0.98));

                            let lbl = if item.label.is_empty() { &item.content } else { &item.label };
                            g.draw_text(
                                lbl,
                                D2D_RECT_F { left: brc.right + 7.0, top: ry, right: row_rc.right - 7.0, bottom: ry + 26.0 },
                                11.2,
                                if item.pinned { 2 } else { 1 },
                                false,
                                false,
                                TextAlign::Left,
                                color_f(surf.text_primary, if item.pinned { 0.99 } else { 0.92 }),
                            );

                            if is_file {
                                let opn_rc = D2D_RECT_F { left: row_rc.right + 4.0, top: ry, right: pin_rc.left - 4.0, bottom: ry + 26.0 };
                                let zo = zones.len();
                                zones.push(Zone { rect: opn_rc, action: IslandAction::ClipOpen(i) });
                                draw_pill_btn(g, opn_rc, "Buka", hover_idx == Some(zo), false, surf, theme);
                            }

                            let zp = zones.len();
                            zones.push(Zone { rect: pin_rc, action: IslandAction::ClipTogglePin(i) });
                            draw_clip_pin_btn(g, pin_rc, item.pinned, hover_idx == Some(zp), surf, theme);

                            let zd = zones.len();
                            zones.push(Zone { rect: del_rc, action: IslandAction::ClipDelete(i) });
                            let d_hov = hover_idx == Some(zd);
                            let dbg = if d_hov {
                                color_f(theme.danger, 0.88)
                            } else if surf.is_light {
                                rgba_u8(15, 23, 42, 14)
                            } else {
                                rgba_u8(255, 255, 255, 14)
                            };
                            if let Ok(br) = g.brush(dbg) {
                                let rr = D2D1_ROUNDED_RECT { rect: del_rc, radiusX: 8.0, radiusY: 8.0 };
                                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                            }
                            g.draw_text("x", del_rc, 10.5, 2, false, false, TextAlign::Center, if d_hov { rgba_u8(255, 255, 255, 250) } else { color_f(theme.danger, 0.92) });
                            ry += 30.0;
                        }

                        let foot = if total > 6 {
                            format!("Seret file keluar / klik untuk salin (Ctrl+V)  •  Scroll ({}/{})", start + 1, total)
                        } else {
                            "Tarik file ke Island / Dock untuk simpan  •  Seret keluar / klik salin".to_string()
                        };
                        g.draw_text(
                            &foot,
                            D2D_RECT_F { left: px + 18.0, top: py + ph - 26.0, right: px + pw - 18.0, bottom: py + ph - 10.0 },
                            9.6, 0, false, false, TextAlign::Center, color_f(surf.text_muted, 0.88),
                        );
                    }
                }
                IslandTab::Audio => {
                    // Master card
                    let m_rc = D2D_RECT_F { left: px + 18.0, top: py + 48.0, right: px + pw - 18.0, bottom: py + 86.0 };
                    if let Ok(br) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 12) } else { rgba_u8(255, 255, 255, 12) }) {
                        let rr = D2D1_ROUNDED_RECT { rect: m_rc, radiusX: 10.0, radiusY: 10.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    draw_mixer_row(
                        g, &mut zones, hover_idx, px + 24.0, py + 53.0, pw - 48.0, "Master",
                        mixer_snap.master_pct, mixer_snap.master_muted, true,
                        surf.is_light, surf.text_primary, surf.text_secondary, theme.accent,
                        IslandAction::MixerMasterMute, IslandAction::MixerMasterBar(px + 154.0, px + pw - 74.0),
                    );

                    // 3 Sub-tabs: Sound Mixer | Output | Input Mic
                    let sub_w = (pw - 36.0 - 12.0) / 3.0;
                    let subtabs = [
                        (AudioSubTab::Mixer, "Sound Mixer"),
                        (AudioSubTab::Output, "Output"),
                        (AudioSubTab::Input, "Input Mic"),
                    ];
                    for (i, (st, lbl)) in subtabs.iter().enumerate() {
                        let bx = px + 18.0 + (i as f32) * (sub_w + 6.0);
                        let rc = D2D_RECT_F { left: bx, top: py + 94.0, right: bx + sub_w, bottom: py + 120.0 };
                        let zi = zones.len();
                        zones.push(Zone { rect: rc, action: IslandAction::AudioSubTab(*st) });
                        draw_pill_btn(g, rc, lbl, hover_idx == Some(zi), audio_subtab == *st, surf, theme);
                    }

                    let mut ry = py + 130.0;
                    match audio_subtab {
                        AudioSubTab::Mixer => {
                            if mixer_snap.sessions.is_empty() {
                                g.draw_text("Belum ada aplikasi yang memutar suara.", D2D_RECT_F { left: px + 20.0, top: ry + 26.0, right: px + pw - 20.0, bottom: ry + 54.0 }, 12.0, 0, false, false, TextAlign::Center, color_f(surf.text_secondary, 0.78));
                            } else {
                                for sess in mixer_snap.sessions.iter().take(5) {
                                    let p = sess.proc_name.clone();
                                    draw_mixer_row(
                                        g, &mut zones, hover_idx, px + 18.0, ry, pw - 36.0, &sess.display_name,
                                        sess.volume_pct, sess.muted, false,
                                        surf.is_light, surf.text_primary, surf.text_secondary, theme.accent,
                                        IslandAction::MixerAppMute(p.clone()), IslandAction::MixerAppBar(p, px + 148.0, px + pw - 68.0),
                                    );
                                    ry += 32.0;
                                }
                            }
                        }
                        AudioSubTab::Output | AudioSubTab::Input => {
                            let list = if audio_subtab == AudioSubTab::Output { &mixer_snap.outputs } else { &mixer_snap.inputs };
                            let glyph = if audio_subtab == AudioSubTab::Output { "headset" } else { "mic" };
                            if list.is_empty() {
                                g.draw_text("Tidak ada perangkat audio aktif.", D2D_RECT_F { left: px + 20.0, top: ry + 26.0, right: px + pw - 20.0, bottom: ry + 54.0 }, 12.0, 0, false, false, TextAlign::Center, color_f(surf.text_secondary, 0.78));
                            } else {
                                for dev in list.iter().take(5) {
                                    let rc = D2D_RECT_F { left: px + 18.0, top: ry, right: px + pw - 18.0, bottom: ry + 30.0 };
                                    let zi = zones.len();
                                    zones.push(Zone { rect: rc, action: IslandAction::SelectAudioDevice(dev.id.clone()) });
                                    let bg = if dev.is_default {
                                        color_f(theme.accent, 0.22)
                                    } else if hover_idx == Some(zi) {
                                        color_f(theme.accent, 0.14)
                                    } else if surf.is_light {
                                        rgba_u8(15, 23, 42, 12)
                                    } else {
                                        rgba_u8(255, 255, 255, 12)
                                    };
                                    if let Ok(br) = g.brush(bg) {
                                        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
                                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                                    }
                                    if dev.is_default {
                                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.70)) {
                                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
                                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
                                        }
                                    }
                                    g.draw_glyph(glyph, rc.left + 16.0, ry + 15.0, 12.0, color_f(if dev.is_default { surf.accent_text } else { surf.text_secondary }, 0.95));
                                    let label = if dev.is_default { format!("[Aktif] {}", dev.name) } else { dev.name.clone() };
                                    g.draw_text(&label, D2D_RECT_F { left: rc.left + 32.0, top: ry, right: rc.right - 10.0, bottom: ry + 30.0 }, 11.5, if dev.is_default { 2 } else { 0 }, false, false, TextAlign::Left, color_f(surf.text_primary, 0.95));
                                    ry += 34.0;
                                }
                            }
                        }
                    }
                }
                IslandTab::Media => {
                    let left_r = if show_lyrics { px + pw * 0.51 } else { px + pw - 18.0 };
                    let cov_rc = D2D_RECT_F { left: px + 18.0, top: py + 52.0, right: px + 76.0, bottom: py + 110.0 };
                    zones.push(Zone { rect: cov_rc, action: IslandAction::JumpMusic });
                    draw_cover_or_vinyl(g, cov_rc, cover_img.as_ref(), theme.accent, 11.0);

                    let (song_t, artist_t, is_play, live_pos, dur, _can_seek) = if let Some(sel) = &media.selected {
                        (sel.title.as_str(), if sel.artist.is_empty() { sel.app_name.as_str() } else { sel.artist.as_str() }, sel.is_playing, sel.live_position(), sel.duration_sec, sel.can_seek)
                    } else {
                        ("Tidak ada lagu", "Putar musik untuk cover & lirik", false, 0.0, 0.0, false)
                    };

                    g.draw_text(song_t, D2D_RECT_F { left: cov_rc.right + 12.0, top: cov_rc.top + 6.0, right: left_r - 8.0, bottom: cov_rc.top + 30.0 }, 15.5, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.98));
                    g.draw_text(artist_t, D2D_RECT_F { left: cov_rc.right + 12.0, top: cov_rc.top + 30.0, right: left_r - 8.0, bottom: cov_rc.top + 52.0 }, 12.5, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.92));

                    // Seek bar (6px track + 14px round knob)
                    let seek_y = py + 134.0;
                    let pos_txt = if dur > 0.0 { format!("-{}", format_duration((dur - live_pos).max(0.0))) } else { format_duration(live_pos) };
                    let dur_txt = if dur > 0.0 { format_duration(dur) } else { "--:--".to_string() };
                    g.draw_text(&pos_txt, D2D_RECT_F { left: px + 18.0, top: seek_y - 9.0, right: px + 62.0, bottom: seek_y + 9.0 }, 11.0, 0, true, false, TextAlign::Left, color_f(surf.text_secondary, 0.90));
                    g.draw_text(&dur_txt, D2D_RECT_F { left: left_r - 48.0, top: seek_y - 9.0, right: left_r - 6.0, bottom: seek_y + 9.0 }, 11.0, 0, true, false, TextAlign::Right, color_f(surf.text_secondary, 0.90));

                    let tr_l = px + 68.0;
                    let tr_r = left_r - 54.0;
                    if tr_r > tr_l + 20.0 {
                        zones.push(Zone { rect: D2D_RECT_F { left: tr_l, top: seek_y - 10.0, right: tr_r, bottom: seek_y + 10.0 }, action: IslandAction::SeekBar(tr_l, tr_r) });
                        let track_col = if surf.is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 36) };
                        if let Ok(tbr) = g.brush(track_col) {
                            let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: tr_l, top: seek_y - 3.0, right: tr_r, bottom: seek_y + 3.0 }, radiusX: 3.0, radiusY: 3.0 };
                            unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
                        }
                        let ratio = if dur > 0.0 { (live_pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
                        let fill_x = tr_l + (tr_r - tr_l) * ratio;
                        if let Ok(fbr) = g.brush(color_f(surf.text_primary, 0.95)) {
                            let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: tr_l, top: seek_y - 3.0, right: fill_x.max(tr_l + 3.0), bottom: seek_y + 3.0 }, radiusX: 3.0, radiusY: 3.0 };
                            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
                            if dur > 0.0 {
                                let knob = D2D1_ELLIPSE { point: D2D_POINT_2F { x: fill_x, y: seek_y }, radiusX: 7.0, radiusY: 7.0 };
                                unsafe { g.rt.FillEllipse(&knob, &fbr) };
                            }
                        }
                    }

                    // 6 Transport Controls (Mute, Prev, Play/Pause, Next, Lyrics, Jump to Music Player)
                    let ctrl_y = py + 176.0;
                    let mid_x = (px + 18.0 + left_r - 8.0) * 0.5;
                    let specs = [
                        (mid_x - 102.0, 28.0, if vol_muted { "mute" } else { "volume" }, IslandAction::MuteBtn, false),
                        (mid_x - 62.0, 28.0, "prev", IslandAction::Prev, false),
                        (mid_x - 18.0, 34.0, if is_play { "pause" } else { "play" }, IslandAction::PlayPause, true),
                        (mid_x + 26.0, 28.0, "next", IslandAction::Next, false),
                        (mid_x + 66.0, 28.0, "lyrics", IslandAction::ToggleLyrics, false),
                        (mid_x + 104.0, 28.0, "external", IslandAction::JumpMusic, false),
                    ];
                    let mut mute_cx = mid_x - 102.0;
                    for (cx, d, glyph, act, primary) in specs {
                        let rc = D2D_RECT_F { left: cx - d * 0.5, top: ctrl_y - d * 0.5, right: cx + d * 0.5, bottom: ctrl_y + d * 0.5 };
                        if matches!(act, IslandAction::MuteBtn) {
                            mute_cx = cx;
                        }
                        let zi = zones.len();
                        let is_ly_active = matches!(act, IslandAction::ToggleLyrics) && show_lyrics;
                        zones.push(Zone { rect: rc, action: act });
                        draw_circle_btn(g, rc, hover_idx == Some(zi), primary || is_ly_active, surf.is_light, theme.accent);
                        let gcol = if primary {
                            color_f(theme.accent_on, 0.98)
                        } else if is_ly_active {
                            color_f(surf.accent_text, 0.96)
                        } else {
                            color_f(surf.text_primary, 0.92)
                        };
                        g.draw_glyph(glyph, cx, ctrl_y, if primary { 15.0 } else { 12.5 }, gcol);
                    }

                    if show_lyrics {
                        let div_x = left_r + 4.0;
                        let div_col = if surf.is_light { rgba_u8(15, 23, 42, 48) } else { rgba_u8(255, 255, 255, 48) };
                        if let Ok(dbr) = g.brush(div_col) {
                            unsafe {
                                g.rt.DrawLine(D2D_POINT_2F { x: div_x, y: py + 58.0 }, D2D_POINT_2F { x: div_x, y: py + ph - 24.0 }, &dbr, 1.0, None);
                            }
                        }
                        let ly_l = div_x + 12.0;
                        let ly_r = px + pw - 16.0;
                        let ly_top = py + 48.0;
                        let ly_bot = py + ph - 14.0;
                        let view_mid = (ly_top + ly_bot) * 0.5;
                        let ly_clip = D2D_RECT_F {
                            left: ly_l - 4.0,
                            top: ly_top,
                            right: ly_r + 4.0,
                            bottom: ly_bot,
                        };
                        unsafe {
                            g.rt.PushAxisAlignedClip(&ly_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        }

                        if let Some(sel) = media.selected.as_ref().filter(|s| !s.synced_lyrics.is_empty()) {
                            let off = (settings.lyrics_offset_ms as f64) / 1000.0 + sel.lyric_offset_sec;
                            let eff_pos = sel.live_position() + off;
                            let act_opt = synced_act_opt;
                            let sweep_ratio = if let Some(act_idx) = act_opt {
                                let cur_line = &sel.synced_lyrics[act_idx];
                                let cur_ts = cur_line.ts;
                                let nxt_ts = if act_idx + 1 < sel.synced_lyrics.len() {
                                    sel.synced_lyrics[act_idx + 1].ts
                                } else {
                                    (cur_ts + 4.5).max(sel.duration_sec)
                                };
                                let raw_gap = (nxt_ts - cur_ts).max(0.6);
                                let natural_max = ((cur_line.text.chars().count() as f64) * 0.13).clamp(2.8, 8.5);
                                let span = (raw_gap * 0.92).min(natural_max).max(0.6);
                                if settings.lyrics_animations {
                                    ((eff_pos - cur_ts) / span).clamp(0.0, 1.0) as f32
                                } else {
                                    1.0
                                }
                            } else {
                                0.0
                            };

                            let focus_idx = act_opt.unwrap_or(0) as i32;
                            for (i, line) in sel.synced_lyrics.iter().enumerate() {
                                let Some(&(row_top, h_row)) = synced_rows.get(i) else {
                                    continue;
                                };
                                let row_y = view_mid + row_top - lyrics_scroll;
                                if row_y + h_row < ly_top - 4.0 || row_y > ly_bot + 4.0 {
                                    continue;
                                }
                                let is_act = act_opt == Some(i);
                                let draw_rc = D2D_RECT_F {
                                    left: ly_l,
                                    top: row_y,
                                    right: ly_r,
                                    bottom: row_y + h_row,
                                };
                                let hit_rc = D2D_RECT_F {
                                    left: ly_l - 2.0,
                                    top: row_y.max(ly_top),
                                    right: ly_r + 2.0,
                                    bottom: (row_y + h_row).min(ly_bot),
                                };
                                let zi = if hit_rc.bottom - hit_rc.top >= 8.0 {
                                    let idx = zones.len();
                                    zones.push(Zone { rect: hit_rc, action: IslandAction::LyricLine(line.ts) });
                                    Some(idx)
                                } else {
                                    None
                                };
                                if zi.is_some() && hover_idx == zi {
                                    if let Ok(hbr) = g.brush(if surf.is_light { rgba_u8(15, 23, 42, 18) } else { rgba_u8(255, 255, 255, 18) }) {
                                        let hr = D2D1_ROUNDED_RECT { rect: hit_rc, radiusX: 7.0, radiusY: 7.0 };
                                        unsafe { g.rt.FillRoundedRectangle(&hr, &hbr) };
                                    }
                                }
                                if is_act {
                                    g.draw_karaoke_text(
                                        &line.text,
                                        draw_rc,
                                        15.0,
                                        if settings.lyrics_animations { sweep_ratio } else { 1.0 },
                                        color_f(surf.text_primary, if settings.lyrics_animations { 0.34 } else { 0.98 }),
                                        color_f(surf.text_primary, 1.0),
                                        color_f(theme.accent, 0.58),
                                    );
                                } else {
                                    let dist = (i as i32 - focus_idx).abs();
                                    let alpha = if zi.is_some() && hover_idx == zi { 0.88 } else if dist == 1 { 0.48 } else { 0.25 };
                                    g.draw_text_top(
                                        &line.text,
                                        draw_rc,
                                        12.0,
                                        0,
                                        false,
                                        true,
                                        TextAlign::Left,
                                        color_f(surf.text_primary, alpha),
                                    );
                                }
                            }
                        } else if let Some(sel) = media.selected.as_ref().filter(|s| !s.plain_lyrics.is_empty()) {
                            let p_top = ly_top - plain_scroll;
                            let p_rc = D2D_RECT_F {
                                left: ly_l,
                                top: p_top,
                                right: ly_r - 6.0,
                                bottom: p_top + plain_total_h + 24.0,
                            };
                            g.draw_text_top(
                                &sel.plain_lyrics,
                                p_rc,
                                12.5,
                                0,
                                false,
                                true,
                                TextAlign::Left,
                                color_f(surf.text_primary, 0.88),
                            );
                            if plain_max > 4.0 {
                                let vh = (ly_bot - ly_top).max(20.0);
                                let thumb_h = (vh * (vh / (plain_total_h + 10.0)).clamp(0.18, 0.75)).max(18.0);
                                let thumb_y = ly_top + (vh - thumb_h) * (plain_scroll / plain_max).clamp(0.0, 1.0);
                                let s_col = if surf.is_light { rgba_u8(15, 23, 42, 64) } else { rgba_u8(255, 255, 255, 64) };
                                if let Ok(sbr) = g.brush(s_col) {
                                    let sb = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: ly_r - 2.0,
                                            top: thumb_y,
                                            right: ly_r + 1.0,
                                            bottom: thumb_y + thumb_h,
                                        },
                                        radiusX: 1.5,
                                        radiusY: 1.5,
                                    };
                                    unsafe { g.rt.FillRoundedRectangle(&sb, &sbr) };
                                }
                            }
                        } else {
                            g.draw_text("Lirik tidak ditemukan", D2D_RECT_F { left: ly_l, top: py + 94.0, right: ly_r, bottom: py + 120.0 }, 14.0, 2, false, false, TextAlign::Left, color_f(surf.text_primary, 0.78));
                            g.draw_text("Putar lagu dengan judul & artis jelas", D2D_RECT_F { left: ly_l, top: py + 120.0, right: ly_r, bottom: py + 144.0 }, 12.0, 0, false, false, TextAlign::Left, color_f(surf.text_secondary, 0.65));
                        }

                        unsafe {
                            g.rt.PopAxisAlignedClip();
                        }
                    }

                    // Downward-hanging Volume Flyout
                    if vol_open {
                        let fw = 44.0f32;
                        let fh = 118.0f32;
                        let fx = (mute_cx - fw * 0.5).clamp(px + 4.0, px + pw - fw - 4.0);
                        let fy = py + ph + 2.0;
                        // Continuous corridor from Mute button top down through full flyout (zero dead zone!)
                        next_vol_corridor = Some(D2D_RECT_F {
                            left: fx - 12.0,
                            top: ctrl_y - 20.0,
                            right: fx + fw + 12.0,
                            bottom: fy + fh + 10.0,
                        });
                        // Invisible 1/255 alpha mouse-hit bridge across the 2px gap so Windows never fires WM_MOUSELEAVE
                        if let Ok(bridge_br) = g.brush(rgba_u8(0, 0, 0, 1)) {
                            let brc = D2D_RECT_F { left: fx - 4.0, top: ctrl_y, right: fx + fw + 4.0, bottom: fy + 8.0 };
                            unsafe { g.rt.FillRectangle(&brc, &bridge_br) };
                        }
                        let frc = D2D_RECT_F { left: fx, top: fy, right: fx + fw, bottom: fy + fh };
                        g.draw_liquid_glass_panel(frc, 16.0, surf, theme.accent, false, 12, false);
                        let lbl = if vol_muted { "Mute".to_string() } else { format!("{vol_pct}%") };
                        g.draw_text(&lbl, D2D_RECT_F { left: fx + 2.0, top: fy + 5.0, right: fx + fw - 2.0, bottom: fy + 22.0 }, 10.5, 2, true, false, TextAlign::Center, color_f(surf.text_primary, 0.95));
                        let bar_top = fy + 26.0;
                        let bar_bot = fy + fh - 10.0;
                        let bar_cx = fx + fw * 0.5;
                        let bar_w = 9.0f32;
                        zones.push(Zone { rect: D2D_RECT_F { left: fx, top: fy, right: fx + fw, bottom: fy + fh }, action: IslandAction::VolBar(bar_top, bar_bot) });
                        let tr_col = if surf.is_light { rgba_u8(15, 23, 42, 36) } else { rgba_u8(255, 255, 255, 40) };
                        if let Ok(tbr) = g.brush(tr_col) {
                            let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_cx - bar_w * 0.5, top: bar_top, right: bar_cx + bar_w * 0.5, bottom: bar_bot }, radiusX: bar_w * 0.5, radiusY: bar_w * 0.5 };
                            unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
                        }
                        let ratio = if vol_muted { 0.0 } else { vol_pct as f32 / 100.0 };
                        let fill_h = (bar_bot - bar_top) * ratio;
                        if fill_h > 1.0 {
                            if let Ok(fbr) = g.brush(color_f(surf.text_primary, 0.94)) {
                                let fh_clamped = fill_h.max(bar_w);
                                let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_cx - bar_w * 0.5, top: bar_bot - fh_clamped, right: bar_cx + bar_w * 0.5, bottom: bar_bot }, radiusX: bar_w * 0.5, radiusY: bar_w * 0.5 };
                                unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
                            }
                        }
                    }
                }
            }

            // Subtle bottom drag grabber bar (push up to collapse / hide)
            let gb_w = if hover_grabber || is_dragging { 52.0 } else { 40.0 };
            let gb_col = if hover_grabber || is_dragging {
                color_f(theme.accent, 0.88)
            } else if surf.is_light {
                rgba_u8(15, 23, 42, 64)
            } else {
                rgba_u8(255, 255, 255, 68)
            };
            if let Ok(gbr) = g.brush(gb_col) {
                let gr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: px + (pw - gb_w) * 0.5,
                        top: py + ph - 7.5,
                        right: px + (pw + gb_w) * 0.5,
                        bottom: py + ph - 4.0,
                    },
                    radiusX: 1.75,
                    radiusY: 1.75,
                };
                unsafe { g.rt.FillRoundedRectangle(&gr, &gbr) };
            }

            // Toast notification banner inside Island
            if !toast.is_empty() {
                let tw_box = ((toast.len() as f32) * 7.2 + 24.0).clamp(130.0, pw - 40.0);
                let tx = px + (pw - tw_box) * 0.5;
                let ty_box = py + ph - 34.0;
                let trc = D2D_RECT_F { left: tx, top: ty_box, right: tx + tw_box, bottom: ty_box + 24.0 };
                if let Ok(br) = g.brush(color_f(theme.accent, 0.94)) {
                    let rr = D2D1_ROUNDED_RECT { rect: trc, radiusX: 12.0, radiusY: 12.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                g.draw_text(&toast, trc, 11.0, 2, false, false, TextAlign::Center, color_f(theme.accent_on, 0.98));
            }
        });

        self.vol_corridor = next_vol_corridor;
        self.zones = zones;
    }
}

fn jump_to_music_player(media: &MediaSnapshot, settings: &Settings, open_wins: &[OpenWindow]) {
    if let Some(sel) = &media.selected {
        if sel.hwnd != 0 {
            toggle_or_focus_window(sel.hwnd);
            return;
        }
        let hint = sel.app_name.to_lowercase();
        if let Some(w) = open_wins.iter().find(|w| w.proc_name.to_lowercase().contains(&hint) || hint.contains(&w.proc_name.to_lowercase())) {
            toggle_or_focus_window(w.hwnd);
            return;
        }
    }
    if !settings.music_player_path.trim().is_empty() {
        let _ = launch_local_exe(&settings.music_player_path, "");
    }
}

fn draw_pill_btn(g: &mut GfxEngine, rc: D2D_RECT_F, label: &str, hovered: bool, active: bool, surf: crate::config::SurfaceStyle, theme: &Theme) {
    let bg = if active {
        color_f(theme.accent, if hovered { 0.98 } else { 0.88 })
    } else if hovered {
        if surf.is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 28) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 14)
    } else {
        rgba_u8(255, 255, 255, 14)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 9.0, radiusY: 9.0 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    let fg = if active { color_f(theme.accent_on, 0.98) } else { color_f(surf.text_primary, 0.92) };
    g.draw_text(label, rc, 11.5, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
}

fn draw_cover_or_vinyl(g: &GfxEngine, rc: D2D_RECT_F, img: Option<&DecodedImage>, accent: Rgb, radius: f32) {
    if let Some(im) = img {
        g.draw_decoded_image_rounded(im, rc, radius);
        if let Ok(bd) = g.brush(rgba_u8(255, 255, 255, 48)) {
            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: radius, radiusY: radius };
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
        }
        return;
    }
    let cx = (rc.left + rc.right) * 0.5;
    let cy = (rc.top + rc.bottom) * 0.5;
    let rad = (rc.right - rc.left) * 0.48;
    unsafe {
        if let Ok(bg) = g.brush(rgba_u8(16, 19, 24, 240)) {
            g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rad, radiusY: rad }, &bg);
        }
        if let Ok(rim) = g.brush(color_f(accent, 0.90)) {
            g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rad - 1.5, radiusY: rad - 1.5 }, &rim, 2.4, None);
            g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rad * 0.24, radiusY: rad * 0.24 }, &rim);
        }
    }
}

fn draw_circle_btn(g: &GfxEngine, rc: D2D_RECT_F, hovered: bool, primary: bool, is_light: bool, accent: Rgb) {
    let cx = (rc.left + rc.right) * 0.5;
    let cy = (rc.top + rc.bottom) * 0.5;
    let r = (rc.right - rc.left) * 0.5;
    let fill = if primary {
        color_f(accent, if hovered { 0.96 } else { 0.88 })
    } else if hovered {
        if is_light { rgba_u8(15, 23, 42, 34) } else { rgba_u8(255, 255, 255, 34) }
    } else if is_light {
        rgba_u8(15, 23, 42, 16)
    } else {
        rgba_u8(255, 255, 255, 14)
    };
    if let Ok(br) = g.brush(fill) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &br) };
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_mixer_row(
    g: &mut GfxEngine,
    zones: &mut Vec<Zone>,
    hover_idx: Option<usize>,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    pct: u8,
    muted: bool,
    is_master: bool,
    is_light: bool,
    text_primary: Rgb,
    text_secondary: Rgb,
    accent: Rgb,
    mute_act: IslandAction,
    bar_act: IslandAction,
) {
    let mute_rc = D2D_RECT_F { left: x, top: y + 2.0, right: x + 24.0, bottom: y + 26.0 };
    let zi = zones.len();
    zones.push(Zone { rect: mute_rc, action: mute_act });
    draw_circle_btn(g, mute_rc, hover_idx == Some(zi), false, is_light, accent);
    g.draw_glyph(
        if muted { "mute" } else { "volume" },
        (mute_rc.left + mute_rc.right) * 0.5,
        (mute_rc.top + mute_rc.bottom) * 0.5,
        12.0,
        if muted { rgba_u8(244, 63, 94, 240) } else { color_f(text_primary, 0.94) },
    );

    g.draw_text(
        label,
        D2D_RECT_F { left: x + 32.0, top: y + 2.0, right: x + 124.0, bottom: y + 26.0 },
        if is_master { 13.0 } else { 12.0 },
        if is_master { 2 } else { 1 },
        false, false, TextAlign::Left,
        color_f(if is_master { text_primary } else { text_secondary }, 0.96),
    );

    let bar_l = x + 130.0;
    let bar_r = x + w - 50.0;
    let bar_cy = y + 14.0;
    zones.push(Zone {
        rect: D2D_RECT_F { left: bar_l, top: y, right: bar_r, bottom: y + 28.0 },
        action: bar_act,
    });
    let track_col = if is_light { rgba_u8(15, 23, 42, 30) } else { rgba_u8(255, 255, 255, 34) };
    if let Ok(tbr) = g.brush(track_col) {
        let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.5, right: bar_r, bottom: bar_cy + 3.5 }, radiusX: 3.5, radiusY: 3.5 };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    let ratio = if muted { 0.0 } else { (pct as f32 / 100.0).clamp(0.0, 1.0) };
    let fill_x = bar_l + (bar_r - bar_l) * ratio;
    let fill_col = if is_master { color_f(accent, 0.95) } else { color_f(text_primary, 0.92) };
    if let Ok(fbr) = g.brush(fill_col) {
        if ratio > 0.0 {
            let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.5, right: fill_x.max(bar_l + 4.0), bottom: bar_cy + 3.5 }, radiusX: 3.5, radiusY: 3.5 };
            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
        }
        let knob = D2D1_ELLIPSE { point: D2D_POINT_2F { x: fill_x, y: bar_cy }, radiusX: 6.5, radiusY: 6.5 };
        unsafe { g.rt.FillEllipse(&knob, &fbr) };
    }

    let pct_txt = if muted { "Mute".to_string() } else { format!("{pct}%") };
    g.draw_text(&pct_txt, D2D_RECT_F { left: bar_r + 6.0, top: y + 2.0, right: x + w, bottom: y + 26.0 }, 11.5, 1, true, false, TextAlign::Right, color_f(text_primary, 0.92));
}

fn draw_clip_pin_btn(
    g: &mut GfxEngine,
    rc: D2D_RECT_F,
    pinned: bool,
    hovered: bool,
    surf: crate::config::SurfaceStyle,
    theme: &Theme,
) {
    let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.0, radiusY: 8.0 };
    if pinned {
        if let Ok(br) = g.brush(color_f(theme.warn, if hovered { 1.0 } else { 0.92 })) {
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
        let fg = rgba_u8(15, 23, 42, 248);
        let cx = rc.left + 12.0;
        let cy = (rc.top + rc.bottom) * 0.5;
        if let Ok(br) = g.brush(fg) {
            unsafe {
                let head = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: cx - 3.6, top: cy - 4.8, right: cx + 3.6, bottom: cy - 1.2 },
                    radiusX: 1.4,
                    radiusY: 1.4,
                };
                g.rt.FillRoundedRectangle(&head, &br);
                g.rt.DrawLine(D2D_POINT_2F { x: cx - 4.5, y: cy + 0.6 }, D2D_POINT_2F { x: cx + 4.5, y: cy + 0.6 }, &br, 1.5, None);
                g.rt.DrawLine(D2D_POINT_2F { x: cx, y: cy - 1.4 }, D2D_POINT_2F { x: cx, y: cy + 5.2 }, &br, 1.6, None);
            }
        }
        g.draw_text(
            "PIN",
            D2D_RECT_F { left: rc.left + 19.0, top: rc.top, right: rc.right - 3.0, bottom: rc.bottom },
            9.6,
            2,
            false,
            false,
            TextAlign::Center,
            fg,
        );
    } else {
        let bg = if hovered {
            color_f(theme.warn, 0.18)
        } else if surf.is_light {
            rgba_u8(15, 23, 42, 8)
        } else {
            rgba_u8(255, 255, 255, 7)
        };
        if let Ok(br) = g.brush(bg) {
            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
        }
        let bdr = if hovered {
            color_f(theme.warn, 0.72)
        } else if surf.is_light {
            rgba_u8(15, 23, 42, 38)
        } else {
            rgba_u8(255, 255, 255, 36)
        };
        if let Ok(bd) = g.brush(bdr) {
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
        }
        let fg = if hovered {
            color_f(theme.warn, 0.96)
        } else {
            color_f(surf.text_muted, 0.72)
        };
        let cx = rc.left + 12.0;
        let cy = (rc.top + rc.bottom) * 0.5;
        if let Ok(br) = g.brush(fg) {
            unsafe {
                g.rt.DrawLine(D2D_POINT_2F { x: cx - 1.2, y: cy - 4.2 }, D2D_POINT_2F { x: cx + 3.6, y: cy + 0.6 }, &br, 1.3, None);
                g.rt.DrawLine(D2D_POINT_2F { x: cx + 0.8, y: cy - 2.2 }, D2D_POINT_2F { x: cx - 3.4, y: cy + 3.6 }, &br, 1.3, None);
                g.rt.DrawLine(D2D_POINT_2F { x: cx - 2.8, y: cy - 0.8 }, D2D_POINT_2F { x: cx + 1.8, y: cy + 3.8 }, &br, 1.2, None);
            }
        }
        g.draw_text(
            "Pin",
            D2D_RECT_F { left: rc.left + 19.0, top: rc.top, right: rc.right - 3.0, bottom: rc.bottom },
            9.6,
            1,
            false,
            false,
            TextAlign::Center,
            fg,
        );
    }
}

fn add_files_to_clipboard_shelf(paths: &[String], settings: &mut Settings) -> usize {
    let mut added = 0usize;
    for raw in paths.iter().take(8) {
        let p = raw.trim();
        if p.is_empty() || !Path::new(p).exists() {
            continue;
        }
        let kind = classify_clipboard_file_kind(p).to_string();
        let label = Path::new(p)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(p)
            .chars()
            .take(44)
            .collect::<String>();
        let was_pinned = settings
            .clipboard_items
            .iter()
            .find(|it| it.content.eq_ignore_ascii_case(p))
            .map_or(false, |it| it.pinned);
        settings
            .clipboard_items
            .retain(|it| !it.content.eq_ignore_ascii_case(p));
        settings.clipboard_items.insert(
            0,
            ClipboardItem {
                id: format!("f{}_{}", added, Instant::now().elapsed().as_nanos()),
                kind,
                label,
                content: p.to_string(),
                pinned: was_pinned,
            },
        );
        added += 1;
    }
    if added > 0 {
        prune_clipboard_shelf(&mut settings.clipboard_items, 14);
        settings.save();
    }
    added
}

fn prune_clipboard_shelf(items: &mut Vec<ClipboardItem>, limit: usize) {
    while items.len() > limit {
        if let Some(pos) = items.iter().rposition(|it| !it.pinned) {
            items.remove(pos);
        } else {
            items.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prunes_oldest_unpinned_items_first() {
        let mut items: Vec<ClipboardItem> = (0..5)
            .map(|i| ClipboardItem {
                id: format!("id{i}"),
                kind: "file".to_string(),
                label: format!("f{i}.txt"),
                content: format!(r"C:\f{i}.txt"),
                pinned: i == 4,
            })
            .collect();
        prune_clipboard_shelf(&mut items, 3);
        assert_eq!(items.len(), 3);
        assert!(items.iter().any(|it| it.id == "id4" && it.pinned));
        assert!(!items.iter().any(|it| it.id == "id3"));
    }
}
