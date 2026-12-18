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
    IDC_SIZEALL, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
};

use crate::calendar_sync::normalize_calendar_source;
use crate::config::{
    self, parse_hex_rgb, DockAppEntry, Rgb, Settings, SurfaceStyle, Theme, TodoItem,
    WidgetTileStyle,
};
use crate::platform::{
    browse_app_file, browse_open_ics_file, browse_open_json_file, browse_save_json_file,
    cursor_pos, get_clipboard_text, is_autostart_enabled, local_datetime, normalize_web_url,
    primary_monitor_rect, primary_work_area_rect, scan_installed_apps, set_autostart_enabled,
    set_taskbar_autohide, set_taskbar_hidden, InstalledApp,
};
use crate::render::{color_f, rgba_u8, GfxEngine, LayeredSurface, TextAlign};

const WIN_W: i32 = 796;
const WIN_H: i32 = 604;
const SIDEBAR_W: f32 = 178.0;
const FOOTER_H: f32 = 52.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    ThemeGlass,
    DockTaskbar,
    Island,
    Widgets,
    AppsTodo,
    CalendarWeather,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSideEffect {
    None,
    VisualOnly,
    SyncAll,
    SyncCalendar,
    SyncWeather,
    ResetWidgetLayouts,
    ReloadFromFile,
    RestoreTaskbar,
    OpenColorPicker,
    OpenOnboarding,
    DropWidgetAt { id: &'static str, x: i32, y: i32 },
    QuitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextFocus {
    None,
    Hex,
    AppSearch,
    LinkName,
    LinkUrl,
    Todo,
    CalName,
    CalSource,
    WeatherCity,
    Greeting,
}

#[derive(Clone, Copy)]
enum SliderKind {
    ColorHue,
    ColorSat,
    ColorLight,
    GlobalOpacity,
    WidgetOpacity,
    GlassRadius,
    DockWidth,
    DockHeight,
    DockBottomMargin,
    DockIconGap,
    DockMagPercent,
}

#[derive(Clone)]
enum UiAction {
    Close,
    SaveChanges,
    DiscardChanges,
    SelectTab(SettingsTab),
    SetPreset(&'static str),
    SelectColorTarget(usize), // 0=Aksen, 1=Dock, 2=Island, 3=Widgets
    SetSurfaceMode(&'static str),
    SetSurfaceBg(&'static str),
    FocusHexInput,
    ResetTargetColor,
    SelectWidgetStyleTarget(usize),
    SetWidgetTileMode(&'static str),
    SetWidgetTileBg(&'static str),
    ApplyStudioColorToWidget,
    Slider(SliderKind, f32, f32),
    WidgetOpacityInherit,
    Toggle(&'static str),
    WidgetGalleryItem(&'static str, &'static str),
    SetDockStyle(&'static str),
    SetWidgetMode(&'static str),
    LyricOffsetDelta(i32),
    LyricOffsetReset,
    ResetWidgets,
    RestoreTaskbar,
    OpenJson,
    ReloadJson,
    OpenColorPicker,
    OpenOnboarding,
    ExportProfile,
    ImportProfile,
    QuitApp,
    SetAppTarget(bool),
    ToggleLinkForm,
    FocusInput(TextFocus),
    AddWebLinkSubmit,
    AddWebLinkPreset(&'static str, &'static str),
    BrowseAppFile,
    RefreshInstalledApps,
    ClearAppSearch,
    RemoveApp(usize),
    MoveAppUp(usize),
    MoveAppDown(usize),
    ToggleInstalledApp(usize),
    AddTodoSubmit,
    ToggleTodoItem(usize),
    DeleteTodoItem(usize),
    BrowseIcsFile,
    SetExtCalColor(&'static str),
    SyncCalendarNow,
    ApplyWeatherCity,
    SetQuickCity(&'static str, Option<f64>, Option<f64>),
    ApplyGreetingName,
    BrowsePreferredBrowser,
    ResetPreferredBrowser,
    BrowseMusicPlayer,
    ResetMusicPlayer,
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

struct WidgetGalleryDrag {
    key: &'static str,
    widget_id: &'static str,
    start_cx: i32,
    start_cy: i32,
    moved: bool,
}

const WIDGET_STYLE_TARGETS: [(&str, &str); 9] = [
    ("clock", "Jam"),
    ("weather", "Cuaca"),
    ("system", "Sistem"),
    ("media", "Media"),
    ("battery", "Baterai"),
    ("battery_hub", "BatHub"),
    ("calendar", "Kalender"),
    ("favorites", "Favorites"),
    ("searchbar", "Search"),
];

const BG_SWATCHES: [(&str, &str, Rgb); 8] = [
    ("", "Auto", Rgb::new(40, 48, 64)),
    ("#0B101B", "Obsidian", Rgb::new(11, 16, 27)),
    ("#1E293B", "Slate", Rgb::new(30, 41, 59)),
    ("#0F172A", "Navy", Rgb::new(15, 23, 42)),
    ("#0B1F1A", "Forest", Rgb::new(11, 31, 26)),
    ("#1E122B", "Plum", Rgb::new(30, 18, 43)),
    ("#262220", "Warm", Rgb::new(38, 34, 32)),
    ("#F1F5F9", "Frost", Rgb::new(241, 245, 249)),
];

const EXT_CAL_SWATCHES: [(&str, Rgb); 6] = [
    ("#2DD4BF", Rgb::new(45, 212, 191)),
    ("#38BDF8", Rgb::new(56, 189, 248)),
    ("#A78BFA", Rgb::new(167, 139, 250)),
    ("#F472B6", Rgb::new(244, 114, 182)),
    ("#F59E0B", Rgb::new(245, 158, 11)),
    ("#34D399", Rgb::new(52, 211, 153)),
];

const QUICK_WEB_LINKS: [(&str, &str); 6] = [
    ("YouTube", "https://www.youtube.com"),
    ("ChatGPT", "https://chatgpt.com"),
    ("GitHub", "https://github.com"),
    ("Spotify", "https://open.spotify.com"),
    ("Gmail", "https://mail.google.com"),
    ("Discord", "https://discord.com/app"),
];

const QUICK_WEATHER_CITIES: [(&str, &str, Option<f64>, Option<f64>); 8] = [
    ("Auto", "", None, None),
    ("Jakarta", "Jakarta", Some(-6.2088), Some(106.8456)),
    ("Bandung", "Bandung", Some(-6.9175), Some(107.6191)),
    ("Surabaya", "Surabaya", Some(-7.2575), Some(112.7521)),
    ("Jogja", "Yogyakarta", Some(-7.7956), Some(110.3695)),
    ("Denpasar", "Denpasar", Some(-8.6705), Some(115.2126)),
    ("Medan", "Medan", Some(3.5952), Some(98.6722)),
    ("Makassar", "Makassar", Some(-5.1477), Some(119.4327)),
];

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
    widget_drag: Option<WidgetGalleryDrag>,
    autostart_cached: bool,
    saved_backup: Option<Settings>,
    pub has_unsaved: bool,
    color_target: usize,
    pick_h: f32,
    pick_s: f32,
    pick_l: f32,
    hex_draft: String,
    focus: TextFocus,
    widget_style_target: usize,
    app_target_dock: bool,
    link_form_open: bool,
    link_name_draft: String,
    link_url_draft: String,
    installed_apps: Vec<InstalledApp>,
    apps_loaded: bool,
    pinned_scroll: f32,
    pinned_max_scroll: f32,
    app_scroll: f32,
    app_max_scroll: f32,
    app_search_draft: String,
    todo_date: String,
    todo_draft: String,
    cal_name_draft: String,
    cal_source_draft: String,
    weather_city_draft: String,
    greeting_draft: String,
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
            widget_drag: None,
            autostart_cached: is_autostart_enabled(),
            saved_backup: None,
            has_unsaved: false,
            color_target: 0,
            pick_h: 160.0,
            pick_s: 0.90,
            pick_l: 0.50,
            hex_draft: "#10F2A0".to_string(),
            focus: TextFocus::None,
            widget_style_target: 0,
            app_target_dock: true,
            link_form_open: false,
            link_name_draft: String::new(),
            link_url_draft: String::new(),
            installed_apps: Vec::new(),
            apps_loaded: false,
            pinned_scroll: 0.0,
            pinned_max_scroll: 0.0,
            app_scroll: 0.0,
            app_max_scroll: 0.0,
            app_search_draft: String::new(),
            todo_date: format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day),
            todo_draft: String::new(),
            cal_name_draft: "Kalender Lain".to_string(),
            cal_source_draft: String::new(),
            weather_city_draft: String::new(),
            greeting_draft: String::new(),
            status_msg: String::new(),
            status_until: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.win_drag.is_some() || self.slider_drag.is_some() || self.widget_drag.is_some()
    }

    pub fn open(&mut self, settings: &Settings) {
        if !self.visible {
            self.saved_backup = Some(settings.clone());
            self.has_unsaved = false;
        }
        self.sync_picker_from_settings(settings);
        self.sync_drafts_from_settings(settings);
        self.autostart_cached = is_autostart_enabled();
        let mon = primary_monitor_rect();
        self.x = self.x.clamp(mon.left + 12, (mon.right - WIN_W - 12).max(mon.left + 12));
        self.y = self.y.clamp(mon.top + 32, (mon.bottom - WIN_H - 12).max(mon.top + 32));
        self.visible = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, self.x, self.y, 0, 0, SWP_NOSIZE);
        }
    }

    fn sync_picker_from_settings(&mut self, settings: &Settings) {
        let th = Theme::from_settings(settings);
        let rgb = match self.color_target {
            0 => th.accent,
            1 => th.dock.rgb,
            2 => th.island.rgb,
            _ => th.widget.rgb,
        };
        let (h, s, l) = rgb_to_hsl(rgb);
        self.pick_h = h;
        self.pick_s = s;
        self.pick_l = l;
        self.hex_draft = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
    }

    fn apply_picker_rgb(&mut self, rgb: Rgb, settings: &mut Settings) {
        let hex = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
        self.hex_draft = hex.clone();
        match self.color_target {
            0 => settings.custom_accent = hex,
            1 => settings.dock_bg_color = hex,
            2 => settings.island_bg_color = hex,
            _ => settings.widget_bg_color = hex,
        }
        self.has_unsaved = true;
    }

    pub fn apply_external_color(&mut self, rgb: Rgb, settings: &mut Settings) {
        let (h, s, l) = rgb_to_hsl(rgb);
        self.pick_h = h;
        self.pick_s = s;
        self.pick_l = l;
        self.apply_picker_rgb(rgb, settings);
    }

    fn sync_drafts_from_settings(&mut self, settings: &Settings) {
        self.cal_name_draft = settings.ext_cal_name.clone();
        self.cal_source_draft = settings.ext_cal_source.clone();
        self.weather_city_draft = settings.weather_city.clone();
        self.greeting_draft = settings.search_greeting_name.clone();
    }

    pub fn close_and_revert(&mut self, settings: &mut Settings) -> bool {
        let mut reverted = false;
        if self.has_unsaved {
            if let Some(backup) = self.saved_backup.take() {
                *settings = backup;
                reverted = true;
            }
            self.has_unsaved = false;
        }
        self.visible = false;
        self.win_drag = None;
        self.slider_drag = None;
        self.focus = TextFocus::None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        reverted
    }

    pub fn open_tab(&mut self, tab: SettingsTab, settings: &Settings) {
        self.tab = tab;
        self.hover_idx = None;
        if tab == SettingsTab::AppsTodo && !self.apps_loaded {
            self.installed_apps = scan_installed_apps();
            self.apps_loaded = true;
        }
        self.open(settings);
    }

    pub fn open_todo_for_date(&mut self, date: String, settings: &Settings) {
        self.todo_date = date;
        self.focus = TextFocus::Todo;
        self.open_tab(SettingsTab::AppsTodo, settings);
    }

    pub fn toggle(&mut self, settings: &mut Settings) -> bool {
        if self.visible {
            self.close_and_revert(settings)
        } else {
            self.open(settings);
            false
        }
    }

    pub fn on_char(&mut self, ch: char, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        if !self.visible || self.focus == TextFocus::None {
            return (false, SettingsSideEffect::None);
        }
        if ch == '\x1b' {
            self.focus = TextFocus::None;
            return (true, SettingsSideEffect::None);
        }

        // Ctrl+V paste into any active text box
        if ch == '\x16' {
            let Some(clip) = get_clipboard_text() else {
                return (false, SettingsSideEffect::None);
            };
            let pasted: String = clip
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            if pasted.is_empty() {
                return (false, SettingsSideEffect::None);
            }
            return self.paste_into_focus(&pasted, settings);
        }

        // Ctrl+A or Ctrl+U clears the active field quickly
        if ch == '\x01' || ch == '\x15' {
            match self.focus {
                TextFocus::Hex => self.hex_draft = "#".to_string(),
                TextFocus::AppSearch => {
                    self.app_search_draft.clear();
                    self.app_scroll = 0.0;
                }
                TextFocus::LinkName => self.link_name_draft.clear(),
                TextFocus::LinkUrl => self.link_url_draft.clear(),
                TextFocus::Todo => self.todo_draft.clear(),
                TextFocus::CalName => self.cal_name_draft.clear(),
                TextFocus::CalSource => self.cal_source_draft.clear(),
                TextFocus::WeatherCity => self.weather_city_draft.clear(),
                TextFocus::Greeting => self.greeting_draft.clear(),
                TextFocus::None => {}
            }
            return (true, SettingsSideEffect::None);
        }

        match self.focus {
            TextFocus::Hex => {
                if ch == '\x08' {
                    if self.hex_draft.len() > 1 {
                        self.hex_draft.pop();
                        return (true, SettingsSideEffect::None);
                    }
                    return (false, SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    self.focus = TextFocus::None;
                    if let Some(rgb) = parse_hex_rgb(&self.hex_draft) {
                        let (h, s, l) = rgb_to_hsl(rgb);
                        self.pick_h = h;
                        self.pick_s = s;
                        self.pick_l = l;
                        self.apply_picker_rgb(rgb, settings);
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    return (true, SettingsSideEffect::None);
                }
                if ch.is_ascii_hexdigit() && self.hex_draft.len() < 7 {
                    if !self.hex_draft.starts_with('#') {
                        self.hex_draft.insert(0, '#');
                    }
                    self.hex_draft.push(ch.to_ascii_uppercase());
                    if let Some(rgb) = parse_hex_rgb(&self.hex_draft) {
                        let (h, s, l) = rgb_to_hsl(rgb);
                        self.pick_h = h;
                        self.pick_s = s;
                        self.pick_l = l;
                        self.apply_picker_rgb(rgb, settings);
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::AppSearch => {
                if ch == '\x08' {
                    if !self.app_search_draft.is_empty() {
                        self.app_search_draft.pop();
                        self.app_scroll = 0.0;
                        return (true, SettingsSideEffect::None);
                    }
                    return (false, SettingsSideEffect::None);
                }
                if !ch.is_control() && self.app_search_draft.chars().count() < 36 {
                    self.app_search_draft.push(ch);
                    self.app_scroll = 0.0;
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::LinkName => {
                if ch == '\x08' {
                    return (self.link_name_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' || ch == '\t' {
                    self.focus = TextFocus::LinkUrl;
                    return (true, SettingsSideEffect::None);
                }
                if !ch.is_control() && self.link_name_draft.chars().count() < 28 {
                    self.link_name_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::LinkUrl => {
                if ch == '\x08' {
                    return (self.link_url_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    return self.commit_web_link_draft(settings);
                }
                if !ch.is_control() && !ch.is_whitespace() && self.link_url_draft.chars().count() < 240 {
                    self.link_url_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::Todo => {
                if ch == '\x08' {
                    return (self.todo_draft.pop().is_some(), SettingsSideEffect::None);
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
            TextFocus::CalName => {
                if ch == '\x08' {
                    return (self.cal_name_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    return self.commit_calendar_fields(settings);
                }
                if !ch.is_control() && self.cal_name_draft.chars().count() < 32 {
                    self.cal_name_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::CalSource => {
                if ch == '\x08' {
                    return (self.cal_source_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    return self.commit_calendar_fields(settings);
                }
                if !ch.is_control() && self.cal_source_draft.chars().count() < 520 {
                    self.cal_source_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::WeatherCity => {
                if ch == '\x08' {
                    return (self.weather_city_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    return self.commit_weather_city(settings);
                }
                if !ch.is_control() && self.weather_city_draft.chars().count() < 42 {
                    self.weather_city_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::Greeting => {
                if ch == '\x08' {
                    return (self.greeting_draft.pop().is_some(), SettingsSideEffect::None);
                }
                if ch == '\r' || ch == '\n' {
                    return self.commit_greeting_name(settings);
                }
                if !ch.is_control() && self.greeting_draft.chars().count() < 24 {
                    self.greeting_draft.push(ch);
                    return (true, SettingsSideEffect::None);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::None => (false, SettingsSideEffect::None),
        }
    }

    fn paste_into_focus(&mut self, pasted: &str, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        match self.focus {
            TextFocus::Hex => {
                let clean: String = pasted.chars().filter(|c| *c == '#' || c.is_ascii_hexdigit()).take(7).collect();
                if let Some(rgb) = parse_hex_rgb(&clean) {
                    let (h, s, l) = rgb_to_hsl(rgb);
                    self.pick_h = h;
                    self.pick_s = s;
                    self.pick_l = l;
                    self.apply_picker_rgb(rgb, settings);
                    return (true, SettingsSideEffect::VisualOnly);
                }
                (false, SettingsSideEffect::None)
            }
            TextFocus::AppSearch => {
                self.app_search_draft = pasted.chars().take(36).collect();
                self.app_scroll = 0.0;
                (true, SettingsSideEffect::None)
            }
            TextFocus::LinkName => {
                self.link_name_draft = pasted.chars().take(28).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::LinkUrl => {
                self.link_url_draft = pasted.chars().filter(|c| !c.is_whitespace()).take(240).collect();
                if self.link_name_draft.trim().is_empty() {
                    if let Some(lbl) = infer_site_label(&self.link_url_draft) {
                        self.link_name_draft = lbl;
                    }
                }
                (true, SettingsSideEffect::None)
            }
            TextFocus::Todo => {
                self.todo_draft = pasted.chars().take(64).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::CalName => {
                self.cal_name_draft = pasted.chars().take(32).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::CalSource => {
                self.cal_source_draft = pasted.trim_matches('"').chars().take(520).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::WeatherCity => {
                self.weather_city_draft = pasted.chars().take(42).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::Greeting => {
                self.greeting_draft = pasted.chars().take(24).collect();
                (true, SettingsSideEffect::None)
            }
            TextFocus::None => (false, SettingsSideEffect::None),
        }
    }

    fn add_web_link_entry(&mut self, name_raw: &str, url_raw: &str, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let Some(safe_url) = normalize_web_url(url_raw) else {
            self.set_status("URL tidak valid (contoh: https://youtube.com)");
            return (true, SettingsSideEffect::None);
        };
        let mut name = name_raw.trim().to_string();
        if name.is_empty() {
            name = infer_site_label(&safe_url).unwrap_or_else(|| "Link Web".to_string());
        }
        if !is_valid_display_label(&name) {
            self.set_status("Nama link minimal 2 huruf tanpa simbol acak");
            return (true, SettingsSideEffect::None);
        }
        let is_dock = self.app_target_dock;
        let list = if is_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
        if !is_dock && list.len() >= 9 {
            self.set_status("Maksimal 9 ikon di Widget Favorites");
            return (true, SettingsSideEffect::None);
        }
        let dup = list.iter().any(|e| {
            (!e.url.is_empty() && e.url.eq_ignore_ascii_case(&safe_url))
                || e.name.eq_ignore_ascii_case(&name)
        });
        if dup {
            self.set_status("Link sudah ada di daftar");
            return (true, SettingsSideEffect::None);
        }
        list.push(DockAppEntry {
            name: name.chars().take(32).collect(),
            url: safe_url,
            ..Default::default()
        });
        self.has_unsaved = true;
        self.link_name_draft.clear();
        self.link_url_draft.clear();
        self.focus = TextFocus::None;
        let target_lbl = if is_dock { "Dock" } else { "Favorites" };
        self.set_status(&format!("Link ditambahkan ke {target_lbl} (klik Simpan)"));
        (true, SettingsSideEffect::VisualOnly)
    }

    fn commit_web_link_draft(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let name = self.link_name_draft.clone();
        let url = self.link_url_draft.clone();
        self.add_web_link_entry(&name, &url, settings)
    }

    fn commit_calendar_fields(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let name = self.cal_name_draft.trim().to_string();
        let src = self.cal_source_draft.trim().to_string();
        if !src.is_empty() {
            if let Err(err) = normalize_calendar_source(&src) {
                self.set_status(&err);
                return (true, SettingsSideEffect::None);
            }
            settings.ext_cal_enabled = true;
        }
        settings.ext_cal_name = if name.is_empty() { "Kalender Lain".to_string() } else { name };
        settings.ext_cal_source = src;
        self.focus = TextFocus::None;
        self.has_unsaved = true;
        self.set_status("Menyinkronkan kalender eksternal...");
        (true, SettingsSideEffect::SyncCalendar)
    }

    fn commit_weather_city(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let city = self.weather_city_draft.trim().to_string();
        if !city.is_empty() && !is_valid_city_name(&city) {
            self.set_status("Nama kota hanya huruf, spasi, dan titik");
            return (true, SettingsSideEffect::None);
        }
        settings.weather_city = city.clone();
        settings.weather_lat = None;
        settings.weather_lon = None;
        self.focus = TextFocus::None;
        self.has_unsaved = true;
        if city.is_empty() {
            self.set_status("Lokasi cuaca diset Otomatis (via IP)");
        } else {
            self.set_status(&format!("Cuaca diubah ke {city} (klik Simpan)"));
        }
        (true, SettingsSideEffect::SyncWeather)
    }

    fn commit_greeting_name(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let g = self.greeting_draft.trim().to_string();
        if !g.is_empty() && !is_valid_display_label(&g) {
            self.set_status("Nama sapaan minimal 2 huruf tanpa simbol acak");
            return (true, SettingsSideEffect::None);
        }
        settings.search_greeting_name = if g.is_empty() {
            std::env::var("USERNAME").unwrap_or_else(|_| "User".into())
        } else {
            g
        };
        self.greeting_draft = settings.search_greeting_name.clone();
        self.focus = TextFocus::None;
        self.has_unsaved = true;
        self.set_status("Sapaan Search Bar diperbarui (klik Simpan)");
        (true, SettingsSideEffect::VisualOnly)
    }

    pub fn on_mouse_wheel(&mut self, screen_x: f32, delta: i16) -> bool {
        if !self.visible || self.tab != SettingsTab::AppsTodo {
            return false;
        }
        let local_x = screen_x - (self.x as f32);
        let cx0 = SIDEBAR_W + 22.0;
        let cw = (WIN_W as f32) - 22.0 - cx0;
        let split_x = cx0 + (cw - 12.0) * 0.5 + 6.0;
        let step = if delta > 0 { -34.0 } else { 34.0 };
        if local_x < split_x {
            if self.pinned_max_scroll <= 1.0 {
                return false;
            }
            let next = (self.pinned_scroll + step).clamp(0.0, self.pinned_max_scroll);
            if (next - self.pinned_scroll).abs() > 0.5 {
                self.pinned_scroll = next;
                return true;
            }
        } else {
            if self.app_max_scroll <= 1.0 {
                return false;
            }
            let next = (self.app_scroll + step).clamp(0.0, self.app_max_scroll);
            if (next - self.app_scroll).abs() > 0.5 {
                self.app_scroll = next;
                return true;
            }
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
        self.has_unsaved = true;
        self.todo_draft.clear();
        self.set_status("Pratinjau tugas (klik Simpan)");
        (true, SettingsSideEffect::VisualOnly)
    }

    fn set_status(&mut self, msg: &str) {
        self.status_msg = msg.to_string();
        self.status_until = Some(Instant::now() + Duration::from_millis(2400));
    }

    pub fn apply_cursor(&self) {
        let cid = if self.widget_drag.as_ref().map_or(false, |d| d.moved) {
            IDC_SIZEALL
        } else if self.hover_idx.is_some() || self.slider_drag.is_some() {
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
        if let Some(wd) = &mut self.widget_drag {
            let cur = cursor_pos();
            if !wd.moved && ((cur.x - wd.start_cx).abs() > 8 || (cur.y - wd.start_cy).abs() > 8) {
                wd.moved = true;
                self.set_status("Lepas di desktop untuk menaruh widget...");
                self.apply_cursor();
                return (true, SettingsSideEffect::None);
            }
            self.apply_cursor();
            return (false, SettingsSideEffect::None);
        }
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
            let eff = self.apply_slider_ratio_mut(kind, ratio, settings);
            self.has_unsaved = true;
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
                        let reverted = self.close_and_revert(settings);
                        return (false, if reverted { SettingsSideEffect::SyncAll } else { SettingsSideEffect::None });
                    }
                    UiAction::SaveChanges => {
                        if !self.cal_name_draft.trim().is_empty() {
                            settings.ext_cal_name = self.cal_name_draft.trim().to_string();
                        }
                        if self.cal_source_draft.trim() != settings.ext_cal_source.trim() {
                            let src = self.cal_source_draft.trim().to_string();
                            if src.is_empty() || normalize_calendar_source(&src).is_ok() {
                                settings.ext_cal_source = src;
                            }
                        }
                        let city_trim = self.weather_city_draft.trim();
                        if city_trim != settings.weather_city.trim()
                            && (city_trim.is_empty() || is_valid_city_name(city_trim))
                        {
                            settings.weather_city = city_trim.to_string();
                            settings.weather_lat = None;
                            settings.weather_lon = None;
                        }
                        let greet_trim = self.greeting_draft.trim();
                        if !greet_trim.is_empty() && is_valid_display_label(greet_trim) {
                            settings.search_greeting_name = greet_trim.to_string();
                        }
                        settings.save();
                        self.saved_backup = Some(settings.clone());
                        self.has_unsaved = false;
                        self.set_status("Perubahan tersimpan!");
                        return (true, SettingsSideEffect::SyncAll);
                    }
                    UiAction::DiscardChanges => {
                        if let Some(backup) = self.saved_backup.clone() {
                            *settings = backup;
                        }
                        self.sync_picker_from_settings(settings);
                        self.sync_drafts_from_settings(settings);
                        self.has_unsaved = false;
                        self.set_status("Pratinjau dibatalkan");
                        return (true, SettingsSideEffect::SyncAll);
                    }
                    UiAction::SelectTab(t) => {
                        self.tab = t;
                        self.hover_idx = None;
                        self.focus = TextFocus::None;
                        if t == SettingsTab::AppsTodo {
                            self.installed_apps = scan_installed_apps();
                            self.apps_loaded = true;
                        } else if t == SettingsTab::ThemeGlass {
                            self.sync_picker_from_settings(settings);
                        } else if t == SettingsTab::CalendarWeather {
                            self.sync_drafts_from_settings(settings);
                        }
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::SetPreset(p) => {
                        self.focus = TextFocus::None;
                        settings.theme_preset = p.to_string();
                        settings.custom_accent.clear();
                        self.sync_picker_from_settings(settings);
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SelectColorTarget(idx) => {
                        self.focus = TextFocus::None;
                        self.color_target = idx.min(3);
                        self.sync_picker_from_settings(settings);
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::SetSurfaceMode(style) => {
                        self.focus = TextFocus::None;
                        match self.color_target {
                            1 => settings.dock_surface_style = style.to_string(),
                            2 => settings.island_surface_style = style.to_string(),
                            3 => settings.widget_surface_style = style.to_string(),
                            _ => {
                                settings.dock_surface_style = style.to_string();
                                settings.island_surface_style = style.to_string();
                                settings.widget_surface_style = style.to_string();
                            }
                        }
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetSurfaceBg(hex) => {
                        self.focus = TextFocus::None;
                        match self.color_target {
                            1 => settings.dock_bg_color = hex.to_string(),
                            2 => settings.island_bg_color = hex.to_string(),
                            3 => settings.widget_bg_color = hex.to_string(),
                            _ => {
                                settings.dock_bg_color = hex.to_string();
                                settings.island_bg_color = hex.to_string();
                                settings.widget_bg_color = hex.to_string();
                            }
                        }
                        self.sync_picker_from_settings(settings);
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::FocusHexInput => {
                        self.focus = TextFocus::Hex;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::ResetTargetColor => {
                        self.focus = TextFocus::None;
                        match self.color_target {
                            0 => settings.custom_accent.clear(),
                            1 => settings.dock_bg_color.clear(),
                            2 => settings.island_bg_color.clear(),
                            _ => settings.widget_bg_color.clear(),
                        }
                        self.sync_picker_from_settings(settings);
                        self.has_unsaved = true;
                        self.set_status("Warna dikembalikan ke Auto");
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SelectWidgetStyleTarget(idx) => {
                        self.widget_style_target = idx.min(WIDGET_STYLE_TARGETS.len() - 1);
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::SetWidgetTileMode(mode) => {
                        let id = WIDGET_STYLE_TARGETS[self.widget_style_target].0.to_string();
                        let entry = settings.widget_tile_styles.entry(id).or_insert_with(WidgetTileStyle::default);
                        entry.mode = mode.to_string();
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetWidgetTileBg(hex) => {
                        let id = WIDGET_STYLE_TARGETS[self.widget_style_target].0.to_string();
                        let entry = settings.widget_tile_styles.entry(id).or_insert_with(WidgetTileStyle::default);
                        entry.color = hex.to_string();
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::ApplyStudioColorToWidget => {
                        let rgb = hsl_to_rgb(self.pick_h, self.pick_s, self.pick_l);
                        let hex = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
                        let id = WIDGET_STYLE_TARGETS[self.widget_style_target].0.to_string();
                        let entry = settings.widget_tile_styles.entry(id).or_insert_with(WidgetTileStyle::default);
                        entry.color = hex;
                        self.has_unsaved = true;
                        self.set_status("Warna bebas diterapkan ke widget");
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::Slider(kind, l, r) => {
                        self.focus = TextFocus::None;
                        self.slider_drag = Some((kind, l, r));
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        let ratio = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let eff = self.apply_slider_ratio_mut(kind, ratio, settings);
                        self.has_unsaved = true;
                        return (true, eff);
                    }
                    UiAction::WidgetOpacityInherit => {
                        settings.widget_opacity = -1;
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetDockStyle(st) => {
                        settings.dock_style = st.to_string();
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SetWidgetMode(m) => {
                        settings.widget_layout_mode = m.to_string();
                        if m != "locked" {
                            settings.widgets_locked = false;
                        }
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::LyricOffsetDelta(delta) => {
                        settings.lyrics_offset_ms = (settings.lyrics_offset_ms + delta).clamp(-2000, 2000);
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::LyricOffsetReset => {
                        settings.lyrics_offset_ms = 0;
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::ResetWidgets => {
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::ResetWidgetLayouts);
                    }
                    UiAction::RestoreTaskbar => {
                        settings.dock_replace_win_taskbar = false;
                        settings.dock_auto_hide_win_taskbar = false;
                        settings.save();
                        self.saved_backup = Some(settings.clone());
                        set_taskbar_hidden(false);
                        set_taskbar_autohide(false);
                        self.set_status("Taskbar Windows dipulihkan");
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
                        self.has_unsaved = false;
                        self.set_status("Config dimuat ulang");
                        return (true, SettingsSideEffect::ReloadFromFile);
                    }
                    UiAction::OpenColorPicker => {
                        return (false, SettingsSideEffect::OpenColorPicker);
                    }
                    UiAction::OpenOnboarding => {
                        return (false, SettingsSideEffect::OpenOnboarding);
                    }
                    UiAction::ExportProfile => {
                        let chosen = browse_save_json_file(self.hwnd, "vesper_profile.json")
                            .map(PathBuf::from);
                        if let Some(p) = chosen {
                            if let Ok(json) = serde_json::to_string_pretty(settings) {
                                if std::fs::write(&p, json).is_ok() {
                                    self.set_status("Template profil berhasil diekspor!");
                                    return (true, SettingsSideEffect::None);
                                }
                            }
                            self.set_status("Gagal menyimpan file profil");
                            return (true, SettingsSideEffect::None);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::ImportProfile => {
                        let chosen = browse_open_json_file(self.hwnd).map(PathBuf::from);
                        let Some(p) = chosen else {
                            return (false, SettingsSideEffect::None);
                        };
                        match std::fs::read_to_string(&p) {
                            Ok(raw) => {
                                let clean = raw.trim_start_matches('\u{feff}').trim();
                                match serde_json::from_str::<Settings>(clean) {
                                    Ok(mut loaded) => {
                                        loaded.sanitize();
                                        loaded.onboarding_done = true;

                                        // Keep local user's greeting name & weather if present
                                        if !settings.search_greeting_name.trim().is_empty() {
                                            loaded.search_greeting_name = settings.search_greeting_name.clone();
                                        }
                                        // Filter cross-PC app paths so broken paths from another PC don't ruin Dock/Favorites
                                        let valid_dock: Vec<DockAppEntry> = loaded
                                            .dock_apps
                                            .iter()
                                            .filter(|a| {
                                                !a.url.trim().is_empty()
                                                    || a.path.to_lowercase().starts_with("shell:")
                                                    || std::path::Path::new(&a.path).exists()
                                            })
                                            .cloned()
                                            .collect();
                                        if valid_dock.len() >= 2 {
                                            loaded.dock_apps = valid_dock;
                                        } else {
                                            loaded.dock_apps = settings.dock_apps.clone();
                                        }
                                        let valid_fav: Vec<DockAppEntry> = loaded
                                            .favorite_apps
                                            .iter()
                                            .filter(|a| {
                                                !a.url.trim().is_empty()
                                                    || a.path.to_lowercase().starts_with("shell:")
                                                    || std::path::Path::new(&a.path).exists()
                                            })
                                            .cloned()
                                            .collect();
                                        if valid_fav.len() >= 2 {
                                            loaded.favorite_apps = valid_fav;
                                        } else {
                                            loaded.favorite_apps = settings.favorite_apps.clone();
                                        }

                                        // Adapt imported widget positions if they overflow this PC's screen resolution
                                        let work = primary_work_area_rect();
                                        let overflows = loaded.widget_layouts.keys().any(|id| {
                                            loaded.widget_rect(id).map_or(false, |(x, y, w, h)| {
                                                let rw = w.unwrap_or(240);
                                                let rh = h.unwrap_or(110);
                                                x < work.left - 8
                                                    || x + rw > work.right + 8
                                                    || y + rh > work.bottom - 36
                                            })
                                        });
                                        if overflows {
                                            loaded.widget_layouts.clear();
                                        }

                                        *settings = loaded;
                                        settings.save();
                                        self.saved_backup = Some(settings.clone());
                                        self.has_unsaved = false;
                                        self.sync_picker_from_settings(settings);
                                        self.sync_drafts_from_settings(settings);
                                        self.set_status("Template profil diterapkan & disimpan!");
                                        return (true, SettingsSideEffect::SyncAll);
                                    }
                                    Err(_) => {
                                        self.set_status("Format JSON profil tidak valid");
                                        return (true, SettingsSideEffect::None);
                                    }
                                }
                            }
                            Err(_) => {
                                self.set_status("Gagal membaca file profil");
                                return (true, SettingsSideEffect::None);
                            }
                        }
                    }
                    UiAction::QuitApp => {
                        return (false, SettingsSideEffect::QuitApp);
                    }
                    UiAction::SetAppTarget(is_dock) => {
                        self.app_target_dock = is_dock;
                        self.pinned_scroll = 0.0;
                        self.focus = TextFocus::None;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::ToggleLinkForm => {
                        self.link_form_open = !self.link_form_open;
                        self.focus = if self.link_form_open { TextFocus::LinkUrl } else { TextFocus::None };
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::FocusInput(target_focus) => {
                        self.focus = target_focus;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::AddWebLinkSubmit => {
                        return self.commit_web_link_draft(settings);
                    }
                    UiAction::AddWebLinkPreset(name, url) => {
                        return self.add_web_link_entry(name, url, settings);
                    }
                    UiAction::BrowseAppFile => {
                        self.focus = TextFocus::None;
                        if let Some((name, path)) = browse_app_file(self.hwnd) {
                            let is_dock = self.app_target_dock;
                            let list = if is_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                            if !is_dock && list.len() >= 9 {
                                self.set_status("Maksimal 9 ikon di Widget Favorites");
                                return (true, SettingsSideEffect::None);
                            }
                            let dup = list.iter().any(|e| {
                                e.name.eq_ignore_ascii_case(&name)
                                    || (!e.path.is_empty() && e.path.eq_ignore_ascii_case(&path))
                            });
                            if dup {
                                self.set_status("Aplikasi sudah ada di daftar");
                                return (true, SettingsSideEffect::None);
                            }
                            list.push(DockAppEntry {
                                name,
                                path,
                                ..Default::default()
                            });
                            self.has_unsaved = true;
                            self.set_status("Aplikasi ditambahkan (klik Simpan)");
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::RefreshInstalledApps => {
                        self.installed_apps = scan_installed_apps();
                        self.apps_loaded = true;
                        self.app_scroll = 0.0;
                        self.set_status("Daftar aplikasi diperbarui");
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::ClearAppSearch => {
                        self.app_search_draft.clear();
                        self.app_scroll = 0.0;
                        return (true, SettingsSideEffect::None);
                    }
                    UiAction::RemoveApp(idx) => {
                        self.focus = TextFocus::None;
                        let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                        if idx < list.len() {
                            list.remove(idx);
                            self.has_unsaved = true;
                            self.set_status("Item dihapus (klik Simpan)");
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::MoveAppUp(idx) => {
                        let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                        if idx > 0 && idx < list.len() {
                            list.swap(idx, idx - 1);
                            self.has_unsaved = true;
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::MoveAppDown(idx) => {
                        let list = if self.app_target_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                        if idx + 1 < list.len() {
                            list.swap(idx, idx + 1);
                            self.has_unsaved = true;
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::ToggleInstalledApp(idx) => {
                        if let Some(app) = self.installed_apps.get(idx).cloned() {
                            let is_dock = self.app_target_dock;
                            let list = if is_dock { &mut settings.dock_apps } else { &mut settings.favorite_apps };
                            if let Some(pos) = list.iter().position(|e| {
                                e.name.eq_ignore_ascii_case(&app.name)
                                    || (!e.path.is_empty() && e.path.eq_ignore_ascii_case(&app.path))
                            }) {
                                list.remove(pos);
                                self.has_unsaved = true;
                                self.set_status("Aplikasi dihapus (klik Simpan)");
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                            if !is_dock && list.len() >= 9 {
                                self.set_status("Maksimal 9 ikon di Widget Favorites");
                                return (true, SettingsSideEffect::None);
                            }
                            list.push(DockAppEntry {
                                name: app.name,
                                path: app.path,
                                ..Default::default()
                            });
                            self.has_unsaved = true;
                            self.set_status("Aplikasi ditambahkan (klik Simpan)");
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::AddTodoSubmit => {
                        return self.commit_todo_draft(settings);
                    }
                    UiAction::ToggleTodoItem(idx) => {
                        if let Some(list) = settings.todos_by_date.get_mut(&self.todo_date) {
                            if let Some(it) = list.get_mut(idx) {
                                it.done = !it.done;
                                self.has_unsaved = true;
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::DeleteTodoItem(idx) => {
                        if let Some(list) = settings.todos_by_date.get_mut(&self.todo_date) {
                            if idx < list.len() {
                                list.remove(idx);
                                self.has_unsaved = true;
                                return (true, SettingsSideEffect::VisualOnly);
                            }
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::BrowseIcsFile => {
                        self.focus = TextFocus::None;
                        if let Some(path) = browse_open_ics_file(self.hwnd) {
                            self.cal_source_draft = path.clone();
                            settings.ext_cal_source = path;
                            settings.ext_cal_enabled = true;
                            if !self.cal_name_draft.trim().is_empty() {
                                settings.ext_cal_name = self.cal_name_draft.trim().to_string();
                            }
                            self.has_unsaved = true;
                            self.set_status("File .ics dipilih & disinkronkan (klik Simpan)");
                            return (true, SettingsSideEffect::SyncCalendar);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::SetExtCalColor(hex) => {
                        settings.ext_cal_color = hex.to_string();
                        self.has_unsaved = true;
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::SyncCalendarNow => {
                        return self.commit_calendar_fields(settings);
                    }
                    UiAction::ApplyWeatherCity => {
                        return self.commit_weather_city(settings);
                    }
                    UiAction::SetQuickCity(city, lat, lon) => {
                        self.weather_city_draft = city.to_string();
                        settings.weather_city = city.to_string();
                        settings.weather_lat = lat;
                        settings.weather_lon = lon;
                        self.focus = TextFocus::None;
                        self.has_unsaved = true;
                        let lbl = if city.is_empty() { "Otomatis (IP)" } else { city };
                        self.set_status(&format!("Daerah cuaca: {lbl} (klik Simpan)"));
                        return (true, SettingsSideEffect::SyncWeather);
                    }
                    UiAction::ApplyGreetingName => {
                        return self.commit_greeting_name(settings);
                    }
                    UiAction::BrowsePreferredBrowser => {
                        self.focus = TextFocus::None;
                        if let Some((name, path)) = browse_app_file(self.hwnd) {
                            settings.preferred_browser_name = name.clone();
                            settings.preferred_browser_path = path;
                            self.has_unsaved = true;
                            self.set_status(&format!("Browser link: {name} (klik Simpan)"));
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::ResetPreferredBrowser => {
                        settings.preferred_browser_name.clear();
                        settings.preferred_browser_path.clear();
                        self.has_unsaved = true;
                        self.set_status("Browser link: Bawaan Windows");
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::BrowseMusicPlayer => {
                        self.focus = TextFocus::None;
                        if let Some((name, path)) = browse_app_file(self.hwnd) {
                            settings.music_player_name = name.clone();
                            settings.music_player_path = path;
                            self.has_unsaved = true;
                            self.set_status(&format!("Pemutar musik: {name} (klik Simpan)"));
                            return (true, SettingsSideEffect::VisualOnly);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                    UiAction::ResetMusicPlayer => {
                        settings.music_player_name.clear();
                        settings.music_player_path.clear();
                        self.has_unsaved = true;
                        self.set_status("Pemutar musik: Deteksi Otomatis");
                        return (true, SettingsSideEffect::VisualOnly);
                    }
                    UiAction::Toggle(key) => {
                        let eff = apply_toggle(key, settings, &mut self.autostart_cached);
                        if key != "autostart" {
                            self.has_unsaved = true;
                        }
                        return (true, eff);
                    }
                    UiAction::WidgetGalleryItem(key, widget_id) => {
                        let cur = cursor_pos();
                        self.widget_drag = Some(WidgetGalleryDrag {
                            key,
                            widget_id,
                            start_cx: cur.x,
                            start_cy: cur.y,
                            moved: false,
                        });
                        unsafe {
                            let _ = SetCapture(self.hwnd);
                        }
                        return (false, SettingsSideEffect::None);
                    }
                }
            }
        }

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

    pub fn on_left_up(&mut self, settings: &mut Settings) -> (bool, SettingsSideEffect) {
        let had_slider = self.slider_drag.take().is_some();
        let had_drag = self.win_drag.take().is_some();
        let wdrag = self.widget_drag.take();
        if had_slider || had_drag || wdrag.is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if let Some(wd) = wdrag {
            self.apply_cursor();
            if wd.moved {
                let cur = cursor_pos();
                self.has_unsaved = true;
                self.set_status("Widget ditaruh di desktop (klik Simpan)");
                return (true, SettingsSideEffect::DropWidgetAt { id: wd.widget_id, x: cur.x, y: cur.y });
            }
            let eff = apply_toggle(wd.key, settings, &mut self.autostart_cached);
            self.has_unsaved = true;
            return (true, eff);
        }
        (false, SettingsSideEffect::None)
    }

    pub fn sync_backup_after_reload(&mut self, settings: &Settings) {
        self.saved_backup = Some(settings.clone());
        self.sync_picker_from_settings(settings);
        self.sync_drafts_from_settings(settings);
        self.has_unsaved = false;
    }

    fn apply_slider_ratio_mut(&mut self, kind: SliderKind, ratio: f32, s: &mut Settings) -> SettingsSideEffect {
        match kind {
            SliderKind::ColorHue => {
                self.pick_h = (ratio * 360.0).clamp(0.0, 359.9);
                let rgb = hsl_to_rgb(self.pick_h, self.pick_s, self.pick_l);
                self.apply_picker_rgb(rgb, s);
                SettingsSideEffect::VisualOnly
            }
            SliderKind::ColorSat => {
                self.pick_s = ratio.clamp(0.0, 1.0);
                let rgb = hsl_to_rgb(self.pick_h, self.pick_s, self.pick_l);
                self.apply_picker_rgb(rgb, s);
                SettingsSideEffect::VisualOnly
            }
            SliderKind::ColorLight => {
                self.pick_l = (0.04 + ratio * 0.92).clamp(0.04, 0.96);
                let rgb = hsl_to_rgb(self.pick_h, self.pick_s, self.pick_l);
                self.apply_picker_rgb(rgb, s);
                SettingsSideEffect::VisualOnly
            }
            other => apply_slider_ratio(other, ratio, s),
        }
    }

    pub fn render(&mut self, gfx: &mut GfxEngine, settings: &Settings, theme: &Theme, cal_status: &str) {
        if !self.visible {
            return;
        }
        let wf = WIN_W as f32;
        let hf = WIN_H as f32;
        let tab = self.tab;
        let hover_idx = self.hover_idx;
        let autostart = self.autostart_cached;
        let has_unsaved = self.has_unsaved;
        let color_target = self.color_target;
        let pick_h = self.pick_h;
        let pick_s = self.pick_s;
        let pick_l = self.pick_l;
        let hex_draft = self.hex_draft.clone();
        let focus = self.focus;
        let hex_focused = focus == TextFocus::Hex;
        let widget_style_target = self.widget_style_target;
        let mut zones = Vec::new();

        let mut panel_surf = theme.dock;
        panel_surf.alpha = panel_surf.alpha.max(232);

        self.surface.present(gfx, self.hwnd, self.x, self.y, WIN_W, WIN_H, |g| {
            let win_rc = D2D_RECT_F { left: 1.0, top: 1.0, right: wf - 1.0, bottom: hf - 1.0 };
            g.draw_liquid_glass_panel(win_rc, 20.0, panel_surf, theme.accent, theme.glass_sheen, 18, false);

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
                    g.rt.DrawLine(D2D_POINT_2F { x: SIDEBAR_W + 16.0, y: hf - FOOTER_H }, D2D_POINT_2F { x: wf - 18.0, y: hf - FOOTER_H }, &dbr, 1.0, None);
                }
            }

            // Brand header
            g.draw_glyph("vesper", 30.0, 29.0, 20.0, color_f(panel_surf.accent_text, 0.96));
            g.draw_text("Vesper-RS", D2D_RECT_F { left: 48.0, top: 12.0, right: SIDEBAR_W - 10.0, bottom: 32.0 }, 15.0, 2, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.98));
            g.draw_text("Studio Kustomisasi", D2D_RECT_F { left: 48.0, top: 30.0, right: SIDEBAR_W - 10.0, bottom: 46.0 }, 10.0, 0, false, false, TextAlign::Left, color_f(panel_surf.text_muted, 0.90));

            // Sidebar tabs
            let nav = [
                (SettingsTab::ThemeGlass, "Tema & Kaca"),
                (SettingsTab::DockTaskbar, "Taskbar & Dock"),
                (SettingsTab::Island, "Dynamic Island"),
                (SettingsTab::Widgets, "Glass Widgets"),
                (SettingsTab::AppsTodo, "Aplikasi & Link"),
                (SettingsTab::CalendarWeather, "Kalender & Cuaca"),
            ];
            let mut ny = 64.0f32;
            for (t, lbl) in nav {
                let rc = D2D_RECT_F { left: 14.0, top: ny, right: SIDEBAR_W - 14.0, bottom: ny + 34.0 };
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
                    12.2, if active { 2 } else { 1 }, false, false, TextAlign::Left,
                    color_f(if active { panel_surf.accent_text } else { panel_surf.text_primary }, if active { 0.98 } else { 0.86 }),
                );
                ny += 39.0;
            }

            let wiz_rc = D2D_RECT_F { left: 14.0, top: hf - 186.0, right: SIDEBAR_W - 14.0, bottom: hf - 158.0 };
            let z_wz = zones.len();
            zones.push(UiZone { rect: wiz_rc, action: UiAction::OpenOnboarding });
            draw_btn(g, wiz_rc, "Setup Wizard", hover_idx == Some(z_wz), false, panel_surf, theme);

            let cp_rc = D2D_RECT_F { left: 14.0, top: hf - 152.0, right: SIDEBAR_W - 14.0, bottom: hf - 124.0 };
            let z_cp = zones.len();
            zones.push(UiZone { rect: cp_rc, action: UiAction::OpenColorPicker });
            draw_btn(g, cp_rc, "Color Picker (#HEX)", hover_idx == Some(z_cp), false, panel_surf, theme);

            let exp_w = (SIDEBAR_W - 28.0 - 6.0) * 0.5;
            let exp_rc = D2D_RECT_F { left: 14.0, top: hf - 118.0, right: 14.0 + exp_w, bottom: hf - 90.0 };
            let z_ex = zones.len();
            zones.push(UiZone { rect: exp_rc, action: UiAction::ExportProfile });
            draw_btn(g, exp_rc, "Ekspor", hover_idx == Some(z_ex), false, panel_surf, theme);

            let imp_rc = D2D_RECT_F { left: 14.0 + exp_w + 6.0, top: hf - 118.0, right: SIDEBAR_W - 14.0, bottom: hf - 90.0 };
            let z_im = zones.len();
            zones.push(UiZone { rect: imp_rc, action: UiAction::ImportProfile });
            draw_btn(g, imp_rc, "Impor", hover_idx == Some(z_im), false, panel_surf, theme);

            let open_rc = D2D_RECT_F { left: 14.0, top: hf - 84.0, right: 14.0 + exp_w, bottom: hf - 56.0 };
            let z_op = zones.len();
            zones.push(UiZone { rect: open_rc, action: UiAction::OpenJson });
            draw_btn(g, open_rc, "JSON", hover_idx == Some(z_op), false, panel_surf, theme);

            let rel_rc = D2D_RECT_F { left: 14.0 + exp_w + 6.0, top: hf - 84.0, right: SIDEBAR_W - 14.0, bottom: hf - 56.0 };
            let z_rl = zones.len();
            zones.push(UiZone { rect: rel_rc, action: UiAction::ReloadJson });
            draw_btn(g, rel_rc, "Muat Ulang", hover_idx == Some(z_rl), false, panel_surf, theme);

            let quit_rc = D2D_RECT_F { left: 14.0, top: hf - 42.0, right: SIDEBAR_W - 14.0, bottom: hf - 10.0 };
            let z_qt = zones.len();
            zones.push(UiZone { rect: quit_rc, action: UiAction::QuitApp });
            let q_hov = hover_idx == Some(z_qt);
            if let Ok(br) = g.brush(color_f(theme.danger, if q_hov { 0.92 } else { 0.22 })) {
                let rr = D2D1_ROUNDED_RECT { rect: quit_rc, radiusX: 9.0, radiusY: 9.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            if let Ok(bd) = g.brush(color_f(theme.danger, if q_hov { 1.0 } else { 0.62 })) {
                let rr = D2D1_ROUNDED_RECT { rect: quit_rc, radiusX: 9.0, radiusY: 9.0 };
                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
            }
            g.draw_text(
                "Matikan Vesper",
                quit_rc,
                11.6,
                2,
                false,
                false,
                TextAlign::Center,
                if q_hov { rgba_u8(255, 255, 255, 250) } else { color_f(theme.danger, 0.98) },
            );

            let page_title = match tab {
                SettingsTab::ThemeGlass => "Studio Tema, Warna & Efek Kaca",
                SettingsTab::DockTaskbar => "Kustomisasi Penuh Floating Dock & Taskbar",
                SettingsTab::Island => "Dynamic Island, Menu Bar & Lirik",
                SettingsTab::Widgets => "Studio Glass Widgets (Per-Widget)",
                SettingsTab::AppsTodo => "Pengelola Aplikasi, Link Web & To-Do",
                SettingsTab::CalendarWeather => "Kalender Eksternal (.ics), Cuaca & Browser",
            };
            let cx0 = SIDEBAR_W + 22.0;
            let cx1 = wf - 22.0;
            let cw = cx1 - cx0;

            g.draw_text(page_title, D2D_RECT_F { left: cx0, top: 14.0, right: cx1 - 36.0, bottom: 42.0 }, 15.2, 2, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.98));

            let close_rc = D2D_RECT_F { left: wf - 44.0, top: 14.0, right: wf - 16.0, bottom: 42.0 };
            let z_cl = zones.len();
            zones.push(UiZone { rect: close_rc, action: UiAction::Close });
            if let Ok(br) = g.brush(if hover_idx == Some(z_cl) { color_f(theme.danger, 0.85) } else if panel_surf.is_light { rgba_u8(15, 23, 42, 16) } else { rgba_u8(255, 255, 255, 16) }) {
                let rr = D2D1_ROUNDED_RECT { rect: close_rc, radiusX: 14.0, radiusY: 14.0 };
                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
            }
            g.draw_glyph("close", (close_rc.left + close_rc.right) * 0.5, (close_rc.top + close_rc.bottom) * 0.5, 11.0, color_f(panel_surf.text_primary, 0.95));

            let mut y = 62.0f32;
            match tab {
                SettingsTab::ThemeGlass => {
                    draw_section_hdr(g, cx0, y, cw, "PRESET WARNA CEPAT", panel_surf);
                    y += 18.0;
                    let presets: [(&str, &str, Rgb); 8] = [
                        ("acid_mint", "Mint", Rgb::new(16, 242, 160)),
                        ("cobalt_ice", "Cobalt", Rgb::new(56, 189, 248)),
                        ("sunset_coral", "Sunset", Rgb::new(251, 113, 133)),
                        ("amber_gold", "Amber", Rgb::new(245, 158, 11)),
                        ("violet_pulse", "Violet", Rgb::new(167, 139, 250)),
                        ("rose_gold", "Rose", Rgb::new(244, 114, 182)),
                        ("emerald", "Emerald", Rgb::new(52, 211, 153)),
                        ("mono_frost", "Mono", Rgb::new(226, 232, 240)),
                    ];
                    let sw_w = (cw - 35.0) / 8.0;
                    for (i, (id, lbl, col)) in presets.iter().enumerate() {
                        let sx = cx0 + (i as f32) * (sw_w + 5.0);
                        let rc = D2D_RECT_F { left: sx, top: y, right: sx + sw_w, bottom: y + 34.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetPreset(id) });
                        let active = settings.theme_preset == *id && settings.custom_accent.is_empty();
                        let bg = if active { color_f(*col, 0.24) } else if hover_idx == Some(zi) { rgba_u8(255, 255, 255, 18) } else { rgba_u8(255, 255, 255, 10) };
                        if let Ok(br) = g.brush(bg) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.0, radiusY: 8.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if active {
                            if let Ok(bd) = g.brush(color_f(*col, 0.92)) {
                                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.0, radiusY: 8.0 };
                                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.3, None) };
                            }
                        }
                        if let Ok(dot) = g.brush(color_f(*col, 0.98)) {
                            unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx + sw_w * 0.5, y: y + 11.5 }, radiusX: 5.5, radiusY: 5.5 }, &dot) };
                        }
                        g.draw_text(lbl, D2D_RECT_F { left: sx + 1.0, top: y + 19.0, right: sx + sw_w - 1.0, bottom: y + 33.0 }, 9.2, if active { 2 } else { 1 }, false, false, TextAlign::Center, color_f(panel_surf.text_primary, 0.94));
                    }
                    y += 42.0;

                    draw_section_hdr(g, cx0, y, cw, "STUDIO WARNA BEBAS (GANTI WARNA SESUKA HATI)", panel_surf);
                    y += 18.0;
                    let tw = 82.0f32;
                    for (i, lbl) in ["Aksen", "Dock", "Island", "Widgets"].iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (i as f32) * (tw + 5.0), top: y, right: cx0 + (i as f32) * (tw + 5.0) + tw, bottom: y + 26.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SelectColorTarget(i) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), color_target == i, panel_surf, theme);
                    }
                    let cur_mode = match color_target {
                        1 => settings.dock_surface_style.as_str(),
                        2 => settings.island_surface_style.as_str(),
                        3 => settings.widget_surface_style.as_str(),
                        _ => settings.dock_surface_style.as_str(),
                    };
                    for (j, (st, slbl)) in [("glass", "Glass"), ("solid", "Solid")].iter().enumerate() {
                        let l = cx1 - 156.0 + (j as f32) * 80.0;
                        let rc = D2D_RECT_F { left: l, top: y, right: l + 76.0, bottom: y + 26.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetSurfaceMode(st) });
                        draw_btn(g, rc, slbl, hover_idx == Some(zi), cur_mode == *st, panel_surf, theme);
                    }
                    y += 32.0;

                    // Rainbow Hue spectrum bar (drag to pick any hue!)
                    let hue_rc = D2D_RECT_F { left: cx0, top: y, right: cx1, bottom: y + 18.0 };
                    zones.push(UiZone {
                        rect: D2D_RECT_F { left: hue_rc.left, top: hue_rc.top - 4.0, right: hue_rc.right, bottom: hue_rc.bottom + 4.0 },
                        action: UiAction::Slider(SliderKind::ColorHue, hue_rc.left, hue_rc.right),
                    });
                    let segs = 36usize;
                    let seg_w = (hue_rc.right - hue_rc.left) / (segs as f32);
                    for i in 0..segs {
                        let h = (i as f32) * (360.0 / segs as f32);
                        let c = hsl_to_rgb(h, 0.92, 0.54);
                        if let Ok(br) = g.brush(color_f(c, 0.98)) {
                            let sr = D2D_RECT_F {
                                left: hue_rc.left + (i as f32) * seg_w,
                                top: hue_rc.top,
                                right: hue_rc.left + ((i + 1) as f32) * seg_w + 0.6,
                                bottom: hue_rc.bottom,
                            };
                            unsafe { g.rt.FillRectangle(&sr, &br) };
                        }
                    }
                    if let Ok(bd) = g.brush(if panel_surf.is_light { rgba_u8(15, 23, 42, 48) } else { rgba_u8(255, 255, 255, 56) }) {
                        unsafe { g.rt.DrawRectangle(&hue_rc, &bd, 1.0, None) };
                    }
                    let hx = hue_rc.left + (pick_h / 360.0).clamp(0.0, 1.0) * (hue_rc.right - hue_rc.left);
                    if let Ok(kbr) = g.brush(rgba_u8(255, 255, 255, 252)) {
                        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: hx, y: (hue_rc.top + hue_rc.bottom) * 0.5 }, radiusX: 7.5, radiusY: 7.5 }, &kbr) };
                    }
                    if let Ok(kbd) = g.brush(rgba_u8(12, 16, 24, 220)) {
                        unsafe { g.rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: hx, y: (hue_rc.top + hue_rc.bottom) * 0.5 }, radiusX: 7.5, radiusY: 7.5 }, &kbd, 1.6, None) };
                    }
                    y += 24.0;

                    let half_w = (cw - 14.0) * 0.5;
                    draw_slider_row(g, &mut zones, cx0, y, half_w, "Saturasi Warna", &format!("{}%", (pick_s * 100.0).round() as i32), pick_s, SliderKind::ColorSat, panel_surf, theme);
                    let l_ratio = ((pick_l - 0.04) / 0.92).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0 + half_w + 14.0, y, half_w, "Kecerahan Warna", &format!("{}%", (pick_l * 100.0).round() as i32), l_ratio, SliderKind::ColorLight, panel_surf, theme);
                    y += 38.0;

                    // Preview swatch + Editable #HEX + Quick Reset/Dark/Light/Eyedropper
                    let live_rgb = hsl_to_rgb(pick_h, pick_s, pick_l);
                    let sw_rc = D2D_RECT_F { left: cx0, top: y, right: cx0 + 42.0, bottom: y + 28.0 };
                    if let Ok(br) = g.brush(color_f(live_rgb, 1.0)) {
                        let rr = D2D1_ROUNDED_RECT { rect: sw_rc, radiusX: 7.5, radiusY: 7.5 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if let Ok(bd) = g.brush(rgba_u8(255, 255, 255, 95)) {
                        let rr = D2D1_ROUNDED_RECT { rect: sw_rc, radiusX: 7.5, radiusY: 7.5 };
                        unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.1, None) };
                    }

                    let hex_rc = D2D_RECT_F { left: cx0 + 48.0, top: y, right: cx0 + 146.0, bottom: y + 28.0 };
                    zones.push(UiZone { rect: hex_rc, action: UiAction::FocusHexInput });
                    if let Ok(br) = g.brush(if panel_surf.is_light { rgba_u8(15, 23, 42, 14) } else { rgba_u8(255, 255, 255, 14) }) {
                        let rr = D2D1_ROUNDED_RECT { rect: hex_rc, radiusX: 7.5, radiusY: 7.5 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    if hex_focused {
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.92)) {
                            let rr = D2D1_ROUNDED_RECT { rect: hex_rc, radiusX: 7.5, radiusY: 7.5 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.3, None) };
                        }
                    }
                    let htxt = if hex_focused { format!("{hex_draft}|") } else { hex_draft.clone() };
                    g.draw_text(&htxt, hex_rc, 11.4, 2, true, false, TextAlign::Center, color_f(panel_surf.text_primary, 0.96));

                    let rst_rc = D2D_RECT_F { left: cx0 + 152.0, top: y, right: cx0 + 240.0, bottom: y + 28.0 };
                    let z_rs = zones.len();
                    zones.push(UiZone { rect: rst_rc, action: UiAction::ResetTargetColor });
                    draw_btn(g, rst_rc, "Reset Auto", hover_idx == Some(z_rs), false, panel_surf, theme);

                    let dk_rc = D2D_RECT_F { left: cx0 + 246.0, top: y, right: cx0 + 324.0, bottom: y + 28.0 };
                    let z_dk = zones.len();
                    zones.push(UiZone { rect: dk_rc, action: UiAction::SetSurfaceBg("#0B101B") });
                    draw_btn(g, dk_rc, "Obsidian", hover_idx == Some(z_dk), false, panel_surf, theme);

                    let lt_rc = D2D_RECT_F { left: cx0 + 330.0, top: y, right: cx0 + 402.0, bottom: y + 28.0 };
                    let z_lt = zones.len();
                    zones.push(UiZone { rect: lt_rc, action: UiAction::SetSurfaceBg("#F1F5F9") });
                    draw_btn(g, lt_rc, "Frost", hover_idx == Some(z_lt), false, panel_surf, theme);

                    let eye_rc = D2D_RECT_F { left: cx0 + 408.0, top: y, right: cx1, bottom: y + 28.0 };
                    let z_ey = zones.len();
                    zones.push(UiZone { rect: eye_rc, action: UiAction::OpenColorPicker });
                    draw_btn(g, eye_rc, "Ambil Layar", hover_idx == Some(z_ey), false, panel_surf, theme);
                    y += 38.0;

                    draw_section_hdr(g, cx0, y, cw, "TRANSPARANSI & EFEK KACA (0% - 100%)", panel_surf);
                    y += 18.0;
                    let g_pct = ((settings.glass_opacity as f32) * 100.0 / 255.0).round() as i32;
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Transparansi Global", &format!("{g_pct}%"), settings.glass_opacity as f32 / 255.0, SliderKind::GlobalOpacity, panel_surf, theme);
                    y += 38.0;

                    let w_eff = if settings.widget_opacity >= 0 { settings.widget_opacity } else { settings.glass_opacity };
                    let w_pct = ((w_eff as f32) * 100.0 / 255.0).round() as i32;
                    let w_lbl = if settings.widget_opacity < 0 { format!("Ikuti ({w_pct}%)") } else { format!("{w_pct}%") };
                    draw_slider_row(g, &mut zones, cx0, y, cw - 92.0, "Transparansi Widget", &w_lbl, w_eff as f32 / 255.0, SliderKind::WidgetOpacity, panel_surf, theme);
                    let inh_rc = D2D_RECT_F { left: cx1 - 84.0, top: y + 9.0, right: cx1, bottom: y + 33.0 };
                    let z_in = zones.len();
                    zones.push(UiZone { rect: inh_rc, action: UiAction::WidgetOpacityInherit });
                    draw_btn(g, inh_rc, "Ikuti Global", hover_idx == Some(z_in), settings.widget_opacity < 0, panel_surf, theme);
                    y += 38.0;

                    let rad_ratio = ((settings.glass_radius - 4) as f32 / 24.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Kelengkungan Sudut (Radius)", &format!("{} px", settings.glass_radius), rad_ratio, SliderKind::GlassRadius, panel_surf, theme);
                    y += 40.0;

                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half_w, "Efek Kilau Kaca (Sheen)", settings.glass_sheen, "glass_sheen", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half_w + 14.0, y, half_w, "Animasi UI Halus", settings.ui_animations, "ui_animations", panel_surf, theme);
                }
                SettingsTab::DockTaskbar => {
                    draw_section_hdr(g, cx0, y, cw, "GAYA FLOATING DOCK", panel_surf);
                    y += 18.0;
                    let bw = (cw - 18.0) / 4.0;
                    for (i, (st, lbl)) in [("modular", "Modular"), ("pills", "Pills"), ("capsule", "Capsule"), ("bar", "Bar")].iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (i as f32) * (bw + 6.0), top: y, right: cx0 + (i as f32) * (bw + 6.0) + bw, bottom: y + 30.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetDockStyle(st) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), settings.dock_style == *st, panel_surf, theme);
                    }
                    y += 36.0;

                    let half = (cw - 14.0) * 0.5;
                    let w_ratio = ((settings.dock_width_percent - 50) as f32 / 50.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, half, "Lebar (Pills / Bar)", &format!("{}%", settings.dock_width_percent), w_ratio, SliderKind::DockWidth, panel_surf, theme);
                    let h_ratio = ((settings.dock_height_px - 44) as f32 / 34.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0 + half + 14.0, y, half, "Tinggi Dock", &format!("{} px", settings.dock_height_px), h_ratio, SliderKind::DockHeight, panel_surf, theme);
                    y += 38.0;

                    let bm_ratio = (settings.dock_bottom_margin as f32 / 28.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, half, "Jarak Melayang Bawah", &format!("{} px", settings.dock_bottom_margin), bm_ratio, SliderKind::DockBottomMargin, panel_surf, theme);
                    let gap_ratio = ((settings.dock_icon_gap - 2) as f32 / 12.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0 + half + 14.0, y, half, "Jarak Antar Ikon", &format!("{} px", settings.dock_icon_gap), gap_ratio, SliderKind::DockIconGap, panel_surf, theme);
                    y += 38.0;

                    let mag_ratio = (settings.dock_mag_percent as f32 / 60.0).clamp(0.0, 1.0);
                    draw_slider_row(g, &mut zones, cx0, y, cw, "Kekuatan Zoom Gelombang Hover", &format!("+{}%", settings.dock_mag_percent), mag_ratio, SliderKind::DockMagPercent, panel_surf, theme);
                    y += 38.0;

                    draw_section_hdr(g, cx0, y, cw, "MODUL & TOMBOL DOCK", panel_surf);
                    y += 18.0;
                    let mod_rows = [
                        ("Zoom Gelombang Hover", settings.dock_magnification, "dock_magnification"),
                        ("Mini Media Player", settings.dock_show_media, "dock_show_media"),
                        ("Mini Cuaca Live", settings.dock_show_weather, "dock_show_weather"),
                        ("Ring Baterai / CPU", settings.dock_show_battery_ring, "dock_show_battery_ring"),
                        ("BatteryHub di Dock", settings.dock_show_battery_hub, "dock_show_battery_hub"),
                        ("Jam Digital", settings.dock_show_clock, "dock_show_clock"),
                        ("Aplikasi Berjalan", settings.dock_show_running_apps, "dock_show_running_apps"),
                        ("Tombol File Explorer", settings.dock_show_explorer, "dock_show_explorer"),
                        ("Tombol Aplikasi (Grid)", settings.dock_show_apps_btn, "dock_show_apps_btn"),
                        ("Tombol Kunci Widget", settings.dock_show_lock_btn, "dock_show_lock_btn"),
                        ("Tombol Matikan di Dock", settings.dock_show_power_btn, "dock_show_power_btn"),
                        ("Auto-Hide Dock (Dodge)", settings.dock_dodge_windows, "dock_dodge_windows"),
                        ("Dock Ikuti Kursor (Multi-Layar)", settings.dock_follow_cursor, "dock_follow_cursor"),
                        ("Tampilkan Dock", settings.show_dock, "show_dock"),
                        ("Timpa Taskbar Windows", settings.dock_replace_win_taskbar, "dock_replace_win_taskbar"),
                        ("Autostart Windows", autostart, "autostart"),
                    ];
                    for (i, (lbl, on, key)) in mod_rows.iter().enumerate() {
                        let col = i % 2;
                        let row = i / 2;
                        draw_toggle_row(g, &mut zones, hover_idx, cx0 + (col as f32) * (half + 14.0), y + (row as f32) * 32.0, half, lbl, *on, key, panel_surf, theme);
                    }
                    let rst_y = y + 8.0 * 32.0 + 4.0;
                    let rst_rc = D2D_RECT_F { left: cx0, top: rst_y, right: cx1, bottom: rst_y + 30.0 };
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
                    y += 44.0;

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
                        y += 36.0;
                    }

                    y += 12.0;
                    draw_section_hdr(g, cx0, y, cw, "KALIBRASI OFFSET WAKTU LIRIK", panel_surf);
                    y += 22.0;
                    let off_txt = format!("Offset saat ini: {:+} ms", settings.lyrics_offset_ms);
                    g.draw_text(&off_txt, D2D_RECT_F { left: cx0, top: y, right: cx0 + 220.0, bottom: y + 32.0 }, 12.5, 2, true, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.96));
                    let btns = [
                        (cx1 - 246.0, cx1 - 168.0, "-100 ms", UiAction::LyricOffsetDelta(-100)),
                        (cx1 - 160.0, cx1 - 86.0, "Reset 0", UiAction::LyricOffsetReset),
                        (cx1 - 78.0, cx1, "+100 ms", UiAction::LyricOffsetDelta(100)),
                    ];
                    for (l, r, lbl, act) in btns {
                        let rc = D2D_RECT_F { left: l, top: y, right: r, bottom: y + 32.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: act });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), false, panel_surf, theme);
                    }

                    y += 46.0;
                    draw_section_hdr(g, cx0, y, cw, "PEMUTAR MUSIK UTAMA (TOMBOL LOMPAT MUSIK)", panel_surf);
                    y += 20.0;
                    let mp_lbl = if !settings.music_player_name.trim().is_empty() {
                        format!("Aktif: {}", settings.music_player_name)
                    } else if !settings.music_player_path.trim().is_empty() {
                        format!("Aktif: {}", settings.music_player_path)
                    } else {
                        "Aktif: Deteksi Otomatis (foobar2000 / Spotify / Browser)".to_string()
                    };
                    g.draw_text(&mp_lbl, D2D_RECT_F { left: cx0, top: y, right: cx1 - 178.0, bottom: y + 30.0 }, 11.4, 1, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.94));
                    let mp_pick = D2D_RECT_F { left: cx1 - 170.0, top: y, right: cx1 - 74.0, bottom: y + 30.0 };
                    let z_mp = zones.len();
                    zones.push(UiZone { rect: mp_pick, action: UiAction::BrowseMusicPlayer });
                    draw_btn(g, mp_pick, "Pilih .exe", hover_idx == Some(z_mp), false, panel_surf, theme);
                    let mp_rst = D2D_RECT_F { left: cx1 - 68.0, top: y, right: cx1, bottom: y + 30.0 };
                    let z_mr = zones.len();
                    zones.push(UiZone { rect: mp_rst, action: UiAction::ResetMusicPlayer });
                    draw_btn(g, mp_rst, "Auto", hover_idx == Some(z_mr), settings.music_player_path.is_empty(), panel_surf, theme);
                }
                SettingsTab::Widgets => {
                    draw_section_hdr(g, cx0, y, cw, "KONTROL & TATA LETAK WIDGET", panel_surf);
                    y += 20.0;
                    let half = (cw - 12.0) * 0.5;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Aktifkan Glass Widgets", settings.show_widgets, "show_widgets", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half + 12.0, y, half, "Pin Widget di Atas", settings.widgets_topmost, "widgets_topmost", panel_surf, theme);
                    y += 36.0;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Kunci Semua Widget", settings.widgets_locked, "widgets_locked", panel_surf, theme);
                    let rst_rc = D2D_RECT_F { left: cx0 + half + 12.0, top: y, right: cx1, bottom: y + 32.0 };
                    let z_rs = zones.len();
                    zones.push(UiZone { rect: rst_rc, action: UiAction::ResetWidgets });
                    draw_btn(g, rst_rc, "Rapikan Semua Posisi", hover_idx == Some(z_rs), false, panel_surf, theme);
                    y += 38.0;

                    let bw = (cw - 12.0) / 3.0;
                    for (i, (m, lbl)) in [("snap", "Magnetic Snap"), ("free", "Bebas + Lock"), ("locked", "Terkunci Rapi")].iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (i as f32) * (bw + 6.0), top: y, right: cx0 + (i as f32) * (bw + 6.0) + bw, bottom: y + 28.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetWidgetMode(m) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), settings.widget_layout_mode == *m, panel_surf, theme);
                    }
                    y += 38.0;

                    draw_section_hdr(g, cx0, y, cw, "GALERI WIDGET (KLIK TOGGLE / SERET KE DESKTOP)", panel_surf);
                    y += 18.0;
                    let wtoggles = [
                        ("Jam Analog & Digital", settings.widget_clock, "widget_clock", "clock"),
                        ("Cuaca Open-Meteo", settings.widget_weather, "widget_weather", "weather"),
                        ("Monitor Sistem & Suhu", settings.widget_system, "widget_system", "system"),
                        ("Media Mini Player", settings.widget_media, "widget_media", "media"),
                        ("Indikator Baterai", settings.widget_battery, "widget_battery", "battery"),
                        ("Kalender Bulanan", settings.widget_calendar, "widget_calendar", "calendar"),
                        ("Agenda To-Do", settings.widget_todo, "widget_todo", "calendar"),
                        ("Favorites Launcher", settings.widget_favorites, "widget_favorites", "favorites"),
                        ("Search Bar + Sapaan Desktop", settings.widget_search_bar, "widget_search_bar", "searchbar"),
                        ("Widget BatteryHub (Perangkat)", settings.widget_battery_hub, "widget_battery_hub", "battery_hub"),
                    ];
                    for (i, (lbl, on, key, wid)) in wtoggles.iter().enumerate() {
                        let col = i % 2;
                        let row = i / 2;
                        draw_widget_gallery_row(
                            g,
                            &mut zones,
                            hover_idx,
                            cx0 + (col as f32) * (half + 12.0),
                            y + (row as f32) * 33.0,
                            half,
                            lbl,
                            *on,
                            key,
                            wid,
                            panel_surf,
                            theme,
                        );
                    }
                    y += 174.0;

                    // Per-widget custom tint & glass/solid studio!
                    draw_section_hdr(g, cx0, y, cw, "KUSTOMISASI WARNA & GAYA PER-WIDGET", panel_surf);
                    y += 20.0;
                    let chip_w = (cw - 24.0) / 9.0;
                    for (i, (_, lbl)) in WIDGET_STYLE_TARGETS.iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (i as f32) * (chip_w + 3.0), top: y, right: cx0 + (i as f32) * (chip_w + 3.0) + chip_w, bottom: y + 26.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SelectWidgetStyleTarget(i) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), widget_style_target == i, panel_surf, theme);
                    }
                    y += 32.0;

                    let cur_wid = WIDGET_STYLE_TARGETS[widget_style_target].0;
                    let cur_tile = settings.widget_tile_styles.get(cur_wid);
                    let cur_mode = cur_tile.map_or("", |t| t.mode.as_str());
                    let cur_col = cur_tile.map_or("", |t| t.color.as_str());
                    let mw = (cw - 12.0) / 3.0;
                    for (j, (m, lbl)) in [("", "Ikuti Global"), ("glass", "Liquid Glass"), ("solid", "Solid")].iter().enumerate() {
                        let rc = D2D_RECT_F { left: cx0 + (j as f32) * (mw + 6.0), top: y, right: cx0 + (j as f32) * (mw + 6.0) + mw, bottom: y + 26.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetWidgetTileMode(m) });
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), cur_mode == *m, panel_surf, theme);
                    }
                    y += 32.0;

                    let bg_w = (cw - 35.0) / 8.0;
                    for (i, (hex, lbl, col)) in BG_SWATCHES.iter().enumerate() {
                        let sx = cx0 + (i as f32) * (bg_w + 5.0);
                        let rc = D2D_RECT_F { left: sx, top: y, right: sx + bg_w, bottom: y + 30.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetWidgetTileBg(hex) });
                        let active = cur_col.eq_ignore_ascii_case(hex);
                        if let Ok(br) = g.brush(color_f(*col, if hex.is_empty() { 0.45 } else { 0.96 })) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if active || hover_idx == Some(zi) {
                            if let Ok(bd) = g.brush(color_f(theme.accent, if active { 0.98 } else { 0.65 })) {
                                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, if active { 1.8 } else { 1.1 }, None) };
                            }
                        }
                        let fg = if col.is_light() { Rgb::new(15, 23, 42) } else { Rgb::new(248, 250, 252) };
                        g.draw_text(lbl, rc, 9.5, if active { 2 } else { 1 }, false, false, TextAlign::Center, color_f(fg, 0.96));
                    }
                    let app_w_rc = D2D_RECT_F { left: cx0, top: y + 35.0, right: cx1, bottom: y + 59.0 };
                    let z_aw = zones.len();
                    zones.push(UiZone { rect: app_w_rc, action: UiAction::ApplyStudioColorToWidget });
                    draw_btn(g, app_w_rc, &format!("Terapkan Warna Bebas Studio ({hex_draft}) ke Widget Ini"), hover_idx == Some(z_aw), false, panel_surf, theme);
                }
                SettingsTab::AppsTodo => {
                    draw_section_hdr(g, cx0, y, cw, "KELOLA APLIKASI & LINK WEB (DOCK / WIDGET FAVORITES)", panel_surf);
                    y += 19.0;
                    let dk_rc = D2D_RECT_F { left: cx0, top: y, right: cx0 + 114.0, bottom: y + 27.0 };
                    let z_dk = zones.len();
                    zones.push(UiZone { rect: dk_rc, action: UiAction::SetAppTarget(true) });
                    draw_btn(g, dk_rc, "Aplikasi Dock", hover_idx == Some(z_dk), self.app_target_dock, panel_surf, theme);

                    let fv_rc = D2D_RECT_F { left: dk_rc.right + 6.0, top: y, right: dk_rc.right + 132.0, bottom: y + 27.0 };
                    let z_fv = zones.len();
                    zones.push(UiZone { rect: fv_rc, action: UiAction::SetAppTarget(false) });
                    draw_btn(g, fv_rc, "Widget Favorites", hover_idx == Some(z_fv), !self.app_target_dock, panel_surf, theme);

                    let rfr_rc = D2D_RECT_F { left: cx1 - 62.0, top: y, right: cx1, bottom: y + 27.0 };
                    let z_rfr = zones.len();
                    zones.push(UiZone { rect: rfr_rc, action: UiAction::RefreshInstalledApps });
                    draw_btn(g, rfr_rc, "Pindai", hover_idx == Some(z_rfr), false, panel_surf, theme);

                    let brw_rc = D2D_RECT_F { left: rfr_rc.left - 96.0, top: y, right: rfr_rc.left - 6.0, bottom: y + 27.0 };
                    let z_brw = zones.len();
                    zones.push(UiZone { rect: brw_rc, action: UiAction::BrowseAppFile });
                    draw_btn(g, brw_rc, "+ Pilih .exe", hover_idx == Some(z_brw), false, panel_surf, theme);

                    let lnk_rc = D2D_RECT_F { left: brw_rc.left - 98.0, top: y, right: brw_rc.left - 6.0, bottom: y + 27.0 };
                    let z_lk = zones.len();
                    zones.push(UiZone { rect: lnk_rc, action: UiAction::ToggleLinkForm });
                    draw_btn(g, lnk_rc, "+ Link Web", hover_idx == Some(z_lk), self.link_form_open, panel_surf, theme);
                    y += 34.0;

                    if self.link_form_open {
                        let card_rc = D2D_RECT_F { left: cx0, top: y, right: cx1, bottom: y + 66.0 };
                        if let Ok(br) = g.brush(color_f(theme.accent, 0.10)) {
                            let rr = D2D1_ROUNDED_RECT { rect: card_rc, radiusX: 9.0, radiusY: 9.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if let Ok(bd) = g.brush(color_f(theme.accent, 0.36)) {
                            let rr = D2D1_ROUNDED_RECT { rect: card_rc, radiusX: 9.0, radiusY: 9.0 };
                            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.0, None) };
                        }
                        let r1_y = y + 6.0;
                        let name_rc = D2D_RECT_F { left: cx0 + 7.0, top: r1_y, right: cx0 + 150.0, bottom: r1_y + 26.0 };
                        draw_text_input_box(g, &mut zones, name_rc, &self.link_name_draft, "Nama (opsional)", focus == TextFocus::LinkName, UiAction::FocusInput(TextFocus::LinkName), panel_surf, theme);

                        let addl_rc = D2D_RECT_F { left: cx1 - 86.0, top: r1_y, right: cx1 - 7.0, bottom: r1_y + 26.0 };
                        let z_al = zones.len();
                        zones.push(UiZone { rect: addl_rc, action: UiAction::AddWebLinkSubmit });
                        draw_btn(g, addl_rc, "+ Link", hover_idx == Some(z_al), true, panel_surf, theme);

                        let url_rc = D2D_RECT_F { left: name_rc.right + 6.0, top: r1_y, right: addl_rc.left - 6.0, bottom: r1_y + 26.0 };
                        draw_text_input_box(g, &mut zones, url_rc, &self.link_url_draft, "URL https://... (Ctrl+V)", focus == TextFocus::LinkUrl, UiAction::FocusInput(TextFocus::LinkUrl), panel_surf, theme);

                        let r2_y = y + 37.0;
                        let pw = (cw - 14.0 - 25.0) / 6.0;
                        for (i, (pname, purl)) in QUICK_WEB_LINKS.iter().enumerate() {
                            let px = cx0 + 7.0 + (i as f32) * (pw + 5.0);
                            let prc = D2D_RECT_F { left: px, top: r2_y, right: px + pw, bottom: r2_y + 22.0 };
                            let zp = zones.len();
                            zones.push(UiZone { rect: prc, action: UiAction::AddWebLinkPreset(pname, purl) });
                            draw_btn(g, prc, pname, hover_idx == Some(zp), false, panel_surf, theme);
                        }
                        y += 72.0;
                    }

                    let col_w = (cw - 12.0) * 0.5;
                    let cur_list = if self.app_target_dock { &settings.dock_apps } else { &settings.favorite_apps };
                    let left_hdr = if self.app_target_dock {
                        format!("Tersemat di Dock ({}) - Scroll", cur_list.len())
                    } else {
                        format!("Widget Favorites ({}/9) - Scroll", cur_list.len())
                    };
                    g.draw_text(&left_hdr, D2D_RECT_F { left: cx0, top: y, right: cx0 + col_w, bottom: y + 16.0 }, 10.4, 2, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));

                    let left_top = y + 18.0;
                    let list_bot = 334.0f32;
                    let left_h = (list_bot - left_top).max(60.0);
                    let pin_total_h = (cur_list.len() as f32) * 28.0;
                    self.pinned_max_scroll = (pin_total_h - left_h).max(0.0);
                    self.pinned_scroll = self.pinned_scroll.clamp(0.0, self.pinned_max_scroll);

                    let lclip = D2D_RECT_F { left: cx0, top: left_top, right: cx0 + col_w, bottom: list_bot };
                    unsafe { g.rt.PushAxisAlignedClip(&lclip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                    if cur_list.is_empty() {
                        g.draw_text("Belum ada aplikasi / link tersemat", lclip, 11.0, 0, false, false, TextAlign::Center, color_f(panel_surf.text_muted, 0.85));
                    } else {
                        let row_right = cx0 + col_w - if self.pinned_max_scroll > 1.0 { 7.0 } else { 0.0 };
                        let total_len = cur_list.len();
                        for (i, app) in cur_list.iter().enumerate() {
                            let ry = left_top + (i as f32) * 28.0 - self.pinned_scroll;
                            if ry + 25.0 < left_top || ry > list_bot {
                                continue;
                            }
                            let rrc = D2D_RECT_F { left: cx0, top: ry, right: row_right, bottom: ry + 25.0 };
                            if let Ok(br) = g.brush(if panel_surf.is_light { rgba_u8(15, 23, 42, 10) } else { rgba_u8(255, 255, 255, 10) }) {
                                let rr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                            }
                            let is_web = !app.url.trim().is_empty() && app.path.trim().is_empty();
                            let name_r = if is_web { rrc.right - 104.0 } else { rrc.right - 72.0 };
                            g.draw_text(&app.name, D2D_RECT_F { left: rrc.left + 8.0, top: ry, right: name_r, bottom: ry + 25.0 }, 11.0, 1, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.95));
                            if is_web {
                                let tag_rc = D2D_RECT_F { left: rrc.right - 101.0, top: ry + 4.5, right: rrc.right - 72.0, bottom: ry + 20.5 };
                                if let Ok(tbr) = g.brush(color_f(theme.accent, 0.20)) {
                                    let trr = D2D1_ROUNDED_RECT { rect: tag_rc, radiusX: 4.5, radiusY: 4.5 };
                                    unsafe { g.rt.FillRoundedRectangle(&trr, &tbr) };
                                }
                                g.draw_text("WEB", tag_rc, 8.2, 2, true, false, TextAlign::Center, color_f(panel_surf.accent_text, 0.96));
                            }

                            if i > 0 {
                                let up_rc = D2D_RECT_F { left: rrc.right - 68.0, top: ry + 2.5, right: rrc.right - 48.0, bottom: ry + 22.5 };
                                let hit = D2D_RECT_F { left: up_rc.left, top: up_rc.top.max(left_top), right: up_rc.right, bottom: up_rc.bottom.min(list_bot) };
                                let zu = zones.len();
                                zones.push(UiZone { rect: hit, action: UiAction::MoveAppUp(i) });
                                draw_btn(g, up_rc, "^", hover_idx == Some(zu), false, panel_surf, theme);
                            }
                            if i + 1 < total_len {
                                let dn_rc = D2D_RECT_F { left: rrc.right - 46.0, top: ry + 2.5, right: rrc.right - 26.0, bottom: ry + 22.5 };
                                let hit = D2D_RECT_F { left: dn_rc.left, top: dn_rc.top.max(left_top), right: dn_rc.right, bottom: dn_rc.bottom.min(list_bot) };
                                let zd = zones.len();
                                zones.push(UiZone { rect: hit, action: UiAction::MoveAppDown(i) });
                                draw_btn(g, dn_rc, "v", hover_idx == Some(zd), false, panel_surf, theme);
                            }
                            let rm_rc = D2D_RECT_F { left: rrc.right - 24.0, top: ry + 2.5, right: rrc.right - 3.0, bottom: ry + 22.5 };
                            let hit = D2D_RECT_F { left: rm_rc.left, top: rm_rc.top.max(left_top), right: rm_rc.right, bottom: rm_rc.bottom.min(list_bot) };
                            let zr = zones.len();
                            zones.push(UiZone { rect: hit, action: UiAction::RemoveApp(i) });
                            let rm_hov = hover_idx == Some(zr);
                            if let Ok(br) = g.brush(if rm_hov { color_f(theme.danger, 0.88) } else if panel_surf.is_light { rgba_u8(15, 23, 42, 16) } else { rgba_u8(255, 255, 255, 16) }) {
                                let rr = D2D1_ROUNDED_RECT { rect: rm_rc, radiusX: 6.5, radiusY: 6.5 };
                                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                            }
                            g.draw_text("x", rm_rc, 11.0, 2, false, false, TextAlign::Center, if rm_hov { rgba_u8(255, 255, 255, 250) } else { color_f(theme.danger, 0.92) });
                        }
                    }
                    unsafe { g.rt.PopAxisAlignedClip() };
                    if self.pinned_max_scroll > 1.0 {
                        let thumb_h = (left_h * (left_h / pin_total_h)).clamp(20.0, left_h - 4.0);
                        let thumb_y = left_top + (self.pinned_scroll / self.pinned_max_scroll) * (left_h - thumb_h);
                        if let Ok(sbr) = g.brush(color_f(panel_surf.text_muted, 0.48)) {
                            let srr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx0 + col_w - 4.0, top: thumb_y, right: cx0 + col_w - 1.0, bottom: thumb_y + thumb_h }, radiusX: 1.5, radiusY: 1.5 };
                            unsafe { g.rt.FillRoundedRectangle(&srr, &sbr) };
                        }
                    }

                    let rx0 = cx0 + col_w + 12.0;
                    g.draw_text("Tambah / Lepas Aplikasi (Klik item)", D2D_RECT_F { left: rx0, top: y, right: cx1, bottom: y + 16.0 }, 10.4, 2, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));

                    let srch_rc = D2D_RECT_F { left: rx0, top: left_top, right: cx1, bottom: left_top + 25.0 };
                    let clear_w = if self.app_search_draft.is_empty() { 0.0 } else { 24.0 };
                    let srch_input_rc = D2D_RECT_F { left: srch_rc.left, top: srch_rc.top, right: srch_rc.right - clear_w, bottom: srch_rc.bottom };
                    draw_text_input_box(g, &mut zones, srch_input_rc, &self.app_search_draft, "Cari aplikasi (ketik nama)...", focus == TextFocus::AppSearch, UiAction::FocusInput(TextFocus::AppSearch), panel_surf, theme);
                    if !self.app_search_draft.is_empty() {
                        let clr_rc = D2D_RECT_F { left: srch_rc.right - 22.0, top: srch_rc.top + 1.0, right: srch_rc.right, bottom: srch_rc.bottom - 1.0 };
                        let zc = zones.len();
                        zones.push(UiZone { rect: clr_rc, action: UiAction::ClearAppSearch });
                        draw_btn(g, clr_rc, "x", hover_idx == Some(zc), false, panel_surf, theme);
                    }

                    let q = self.app_search_draft.trim().to_lowercase();
                    let filtered: Vec<usize> = self
                        .installed_apps
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| q.is_empty() || a.name.to_lowercase().contains(&q) || a.category.to_lowercase().contains(&q))
                        .map(|(idx, _)| idx)
                        .collect();

                    let right_top = left_top + 29.0;
                    let right_h = (list_bot - right_top).max(40.0);
                    let total_h = (filtered.len() as f32) * 28.0;
                    self.app_max_scroll = (total_h - right_h).max(0.0);
                    self.app_scroll = self.app_scroll.clamp(0.0, self.app_max_scroll);

                    let clip = D2D_RECT_F { left: rx0, top: right_top, right: cx1, bottom: list_bot };
                    unsafe { g.rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                    if filtered.is_empty() {
                        g.draw_text("Aplikasi tidak ditemukan", clip, 11.0, 0, false, false, TextAlign::Center, color_f(panel_surf.text_muted, 0.85));
                    } else {
                        for (row_i, &orig_idx) in filtered.iter().enumerate() {
                            let app = &self.installed_apps[orig_idx];
                            let ry = right_top + (row_i as f32) * 28.0 - self.app_scroll;
                            if ry + 25.0 < right_top || ry > list_bot {
                                continue;
                            }
                            let is_pinned = cur_list.iter().any(|e| {
                                e.name.eq_ignore_ascii_case(&app.name)
                                    || (!e.path.is_empty() && e.path.eq_ignore_ascii_case(&app.path))
                            });
                            let rrc = D2D_RECT_F { left: rx0, top: ry, right: cx1 - 7.0, bottom: ry + 25.0 };
                            let hit = D2D_RECT_F { left: rrc.left, top: rrc.top.max(right_top), right: rrc.right, bottom: rrc.bottom.min(list_bot) };
                            let zi = zones.len();
                            zones.push(UiZone { rect: hit, action: UiAction::ToggleInstalledApp(orig_idx) });
                            let hov = hover_idx == Some(zi);
                            let bg = if hov {
                                if is_pinned { color_f(theme.danger, 0.24) } else { color_f(theme.accent, 0.24) }
                            } else if is_pinned {
                                color_f(theme.accent, 0.14)
                            } else if panel_surf.is_light {
                                rgba_u8(15, 23, 42, 10)
                            } else {
                                rgba_u8(255, 255, 255, 10)
                            };
                            if let Ok(br) = g.brush(bg) {
                                let rr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                                unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                            }
                            g.draw_text(&app.name, D2D_RECT_F { left: rrc.left + 8.0, top: ry, right: rrc.right - 30.0, bottom: ry + 25.0 }, 11.0, if is_pinned { 2 } else { 1 }, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.95));
                            let sym = if is_pinned { if hov { "-" } else { "v" } } else { "+" };
                            let scol = if is_pinned && hov { color_f(theme.danger, 0.98) } else { color_f(panel_surf.accent_text, 0.96) };
                            g.draw_text(sym, D2D_RECT_F { left: rrc.right - 24.0, top: ry, right: rrc.right - 4.0, bottom: ry + 25.0 }, 12.2, 2, false, false, TextAlign::Center, scol);
                        }
                    }
                    unsafe { g.rt.PopAxisAlignedClip() };
                    if self.app_max_scroll > 1.0 {
                        let thumb_h = (right_h * (right_h / total_h)).clamp(20.0, right_h - 4.0);
                        let thumb_y = right_top + (self.app_scroll / self.app_max_scroll) * (right_h - thumb_h);
                        if let Ok(sbr) = g.brush(color_f(panel_surf.text_muted, 0.48)) {
                            let srr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx1 - 4.0, top: thumb_y, right: cx1 - 1.0, bottom: thumb_y + thumb_h }, radiusX: 1.5, radiusY: 1.5 };
                            unsafe { g.rt.FillRoundedRectangle(&srr, &sbr) };
                        }
                    }

                    let ty0 = list_bot + 14.0;
                    draw_section_hdr(g, cx0, ty0, cw, &format!("TO-DO TANGGAL {}", self.todo_date), panel_surf);
                    let in_y = ty0 + 20.0;
                    let in_rc = D2D_RECT_F { left: cx0, top: in_y, right: cx1 - 86.0, bottom: in_y + 30.0 };
                    draw_text_input_box(g, &mut zones, in_rc, &self.todo_draft, "Klik di sini & ketik tugas baru (Enter)...", focus == TextFocus::Todo, UiAction::FocusInput(TextFocus::Todo), panel_surf, theme);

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
                SettingsTab::CalendarWeather => {
                    let half = (cw - 12.0) * 0.5;
                    draw_section_hdr(g, cx0, y, cw, "KALENDER EKSTERNAL (GOOGLE / OUTLOOK / ICLOUD / FILE .ICS)", panel_surf);
                    y += 19.0;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Sinkron Kalender Eksternal (.ics)", settings.ext_cal_enabled, "ext_cal_enabled", panel_surf, theme);

                    let st_rc = D2D_RECT_F { left: cx0 + half + 12.0, top: y + 2.0, right: cx1, bottom: y + 28.0 };
                    let st_col = if settings.ext_cal_enabled && cal_status.starts_with("Tersinkron") {
                        theme.ok
                    } else if settings.ext_cal_enabled && cal_status.starts_with("Gagal") {
                        theme.danger
                    } else {
                        panel_surf.text_muted
                    };
                    if let Ok(br) = g.brush(color_f(st_col, 0.16)) {
                        let rr = D2D1_ROUNDED_RECT { rect: st_rc, radiusX: 8.0, radiusY: 8.0 };
                        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                    }
                    g.draw_text(cal_status, D2D_RECT_F { left: st_rc.left + 8.0, top: st_rc.top, right: st_rc.right - 8.0, bottom: st_rc.bottom }, 10.4, 2, false, false, TextAlign::Center, color_f(st_col, 0.96));
                    y += 36.0;

                    let cname_rc = D2D_RECT_F { left: cx0, top: y, right: cx0 + 230.0, bottom: y + 28.0 };
                    draw_text_input_box(g, &mut zones, cname_rc, &self.cal_name_draft, "Nama kalender (mis. Google Calendar)", focus == TextFocus::CalName, UiAction::FocusInput(TextFocus::CalName), panel_surf, theme);

                    g.draw_text("Warna Titik:", D2D_RECT_F { left: cname_rc.right + 12.0, top: y, right: cname_rc.right + 84.0, bottom: y + 28.0 }, 10.6, 1, false, false, TextAlign::Left, color_f(panel_surf.text_secondary, 0.92));
                    let sw_x0 = cname_rc.right + 88.0;
                    for (i, (hex, col)) in EXT_CAL_SWATCHES.iter().enumerate() {
                        let sx = sw_x0 + (i as f32) * 34.0;
                        let rc = D2D_RECT_F { left: sx, top: y + 2.0, right: sx + 28.0, bottom: y + 26.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetExtCalColor(hex) });
                        let active = settings.ext_cal_color.eq_ignore_ascii_case(hex);
                        if let Ok(br) = g.brush(color_f(*col, 0.95)) {
                            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                            unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                        }
                        if active || hover_idx == Some(zi) {
                            if let Ok(bd) = g.brush(rgba_u8(255, 255, 255, if active { 245 } else { 150 })) {
                                let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.0, radiusY: 7.0 };
                                unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, if active { 2.0 } else { 1.1 }, None) };
                            }
                        }
                    }
                    y += 35.0;

                    let syn_rc = D2D_RECT_F { left: cx1 - 76.0, top: y, right: cx1, bottom: y + 28.0 };
                    let z_sy = zones.len();
                    zones.push(UiZone { rect: syn_rc, action: UiAction::SyncCalendarNow });
                    draw_btn(g, syn_rc, "Sinkron", hover_idx == Some(z_sy), true, panel_surf, theme);

                    let ics_rc = D2D_RECT_F { left: syn_rc.left - 84.0, top: y, right: syn_rc.left - 6.0, bottom: y + 28.0 };
                    let z_ic = zones.len();
                    zones.push(UiZone { rect: ics_rc, action: UiAction::BrowseIcsFile });
                    draw_btn(g, ics_rc, "Pilih .ics", hover_idx == Some(z_ic), false, panel_surf, theme);

                    let csrc_rc = D2D_RECT_F { left: cx0, top: y, right: ics_rc.left - 6.0, bottom: y + 28.0 };
                    draw_text_input_box(g, &mut zones, csrc_rc, &self.cal_source_draft, "Tempel link iCal (https:// / webcal://) atau pilih file .ics (Ctrl+V)", focus == TextFocus::CalSource, UiAction::FocusInput(TextFocus::CalSource), panel_surf, theme);
                    y += 33.0;

                    g.draw_text("Google Calendar: Setelan -> pilih kalender -> Integrasikan kalender -> salin Alamat rahasia format iCal (.ics).", D2D_RECT_F { left: cx0, top: y, right: cx1, bottom: y + 18.0 }, 9.8, 0, false, false, TextAlign::Left, color_f(panel_surf.text_muted, 0.90));
                    y += 28.0;

                    draw_section_hdr(g, cx0, y, cw, "CUACA & LOKASI (OPEN-METEO)", panel_surf);
                    y += 19.0;
                    draw_toggle_row(g, &mut zones, hover_idx, cx0, y, half, "Aktifkan Layanan Cuaca", settings.weather_enabled, "weather_enabled", panel_surf, theme);
                    draw_toggle_row(g, &mut zones, hover_idx, cx0 + half + 12.0, y, half, "Tampilkan Widget Cuaca", settings.widget_weather, "widget_weather", panel_surf, theme);
                    y += 36.0;

                    let w_auto_rc = D2D_RECT_F { left: cx1 - 76.0, top: y, right: cx1, bottom: y + 28.0 };
                    let z_wa = zones.len();
                    zones.push(UiZone { rect: w_auto_rc, action: UiAction::SetQuickCity("", None, None) });
                    draw_btn(g, w_auto_rc, "Auto IP", hover_idx == Some(z_wa), settings.weather_city.is_empty(), panel_surf, theme);

                    let w_app_rc = D2D_RECT_F { left: w_auto_rc.left - 84.0, top: y, right: w_auto_rc.left - 6.0, bottom: y + 28.0 };
                    let z_wp = zones.len();
                    zones.push(UiZone { rect: w_app_rc, action: UiAction::ApplyWeatherCity });
                    draw_btn(g, w_app_rc, "Terapkan", hover_idx == Some(z_wp), false, panel_surf, theme);

                    let w_in_rc = D2D_RECT_F { left: cx0, top: y, right: w_app_rc.left - 6.0, bottom: y + 28.0 };
                    draw_text_input_box(g, &mut zones, w_in_rc, &self.weather_city_draft, "Ketik nama kota/daerah (kosong = otomatis via IP)...", focus == TextFocus::WeatherCity, UiAction::FocusInput(TextFocus::WeatherCity), panel_surf, theme);
                    y += 35.0;

                    let cchip_w = (cw - 35.0) / 8.0;
                    for (i, (lbl, city, lat, lon)) in QUICK_WEATHER_CITIES.iter().enumerate() {
                        let sx = cx0 + (i as f32) * (cchip_w + 5.0);
                        let rc = D2D_RECT_F { left: sx, top: y, right: sx + cchip_w, bottom: y + 25.0 };
                        let zi = zones.len();
                        zones.push(UiZone { rect: rc, action: UiAction::SetQuickCity(city, *lat, *lon) });
                        let active = settings.weather_city.eq_ignore_ascii_case(city);
                        draw_btn(g, rc, lbl, hover_idx == Some(zi), active, panel_surf, theme);
                    }
                    y += 38.0;

                    draw_section_hdr(g, cx0, y, cw, "SAPAAN SEARCH BAR & BROWSER UTAMA LINK WEB", panel_surf);
                    y += 20.0;
                    let gr_btn_rc = D2D_RECT_F { left: cx1 - 88.0, top: y, right: cx1, bottom: y + 28.0 };
                    let z_gb = zones.len();
                    zones.push(UiZone { rect: gr_btn_rc, action: UiAction::ApplyGreetingName });
                    draw_btn(g, gr_btn_rc, "Terapkan", hover_idx == Some(z_gb), false, panel_surf, theme);

                    let gr_in_rc = D2D_RECT_F { left: cx0, top: y, right: gr_btn_rc.left - 8.0, bottom: y + 28.0 };
                    draw_text_input_box(g, &mut zones, gr_in_rc, &self.greeting_draft, "Nama sapaan untuk Widget Search Bar...", focus == TextFocus::Greeting, UiAction::FocusInput(TextFocus::Greeting), panel_surf, theme);
                    y += 38.0;

                    let br_lbl = if !settings.preferred_browser_name.trim().is_empty() {
                        format!("Browser Link Aktif: {}", settings.preferred_browser_name)
                    } else {
                        "Browser Link Aktif: Bawaan Windows".to_string()
                    };
                    g.draw_text(&br_lbl, D2D_RECT_F { left: cx0, top: y, right: cx1 - 182.0, bottom: y + 28.0 }, 11.4, 1, false, false, TextAlign::Left, color_f(panel_surf.text_primary, 0.94));
                    let br_pick_rc = D2D_RECT_F { left: cx1 - 174.0, top: y, right: cx1 - 80.0, bottom: y + 28.0 };
                    let z_bp = zones.len();
                    zones.push(UiZone { rect: br_pick_rc, action: UiAction::BrowsePreferredBrowser });
                    draw_btn(g, br_pick_rc, "Pilih .exe", hover_idx == Some(z_bp), false, panel_surf, theme);

                    let br_def_rc = D2D_RECT_F { left: cx1 - 74.0, top: y, right: cx1, bottom: y + 28.0 };
                    let z_bd = zones.len();
                    zones.push(UiZone { rect: br_def_rc, action: UiAction::ResetPreferredBrowser });
                    draw_btn(g, br_def_rc, "Bawaan", hover_idx == Some(z_bd), settings.preferred_browser_path.is_empty(), panel_surf, theme);
                }
            }

            // === PERSISTENT PREVIEW / SAVE / DISCARD FOOTER ===
            let fy = hf - FOOTER_H + 10.0;
            let f_h = 32.0f32;
            let show_toast = self.status_until.map_or(false, |u| Instant::now() < u) && !self.status_msg.is_empty();

            if show_toast {
                let tcol = if has_unsaved { theme.warn } else { theme.ok };
                let badge_rc = D2D_RECT_F { left: cx0, top: fy + 2.0, right: cx0 + 250.0, bottom: fy + f_h - 2.0 };
                if let Ok(br) = g.brush(color_f(tcol, 0.22)) {
                    let rr = D2D1_ROUNDED_RECT { rect: badge_rc, radiusX: 8.0, radiusY: 8.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                g.draw_text(&self.status_msg, badge_rc, 10.6, 2, false, false, TextAlign::Center, color_f(if has_unsaved { theme.warn } else { panel_surf.text_primary }, 0.96));
            } else if has_unsaved {
                let badge_rc = D2D_RECT_F { left: cx0, top: fy + 2.0, right: cx0 + 224.0, bottom: fy + f_h - 2.0 };
                if let Ok(br) = g.brush(color_f(theme.warn, 0.22)) {
                    let rr = D2D1_ROUNDED_RECT { rect: badge_rc, radiusX: 8.0, radiusY: 8.0 };
                    unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
                }
                g.draw_text(
                    "Mode Pratinjau (Belum Disimpan)",
                    badge_rc,
                    10.8,
                    2,
                    false,
                    false,
                    TextAlign::Center,
                    color_f(theme.warn, 0.98),
                );
            } else {
                g.draw_text(
                    "Semua perubahan sudah tersimpan",
                    D2D_RECT_F { left: cx0, top: fy, right: cx0 + 240.0, bottom: fy + f_h },
                    11.0,
                    0,
                    false,
                    false,
                    TextAlign::Left,
                    color_f(panel_surf.text_muted, 0.88),
                );
            }

            let save_rc = D2D_RECT_F { left: cx1 - 134.0, top: fy, right: cx1, bottom: fy + f_h };
            let z_sv = zones.len();
            zones.push(UiZone { rect: save_rc, action: UiAction::SaveChanges });
            draw_btn(g, save_rc, "Simpan Perubahan", hover_idx == Some(z_sv), has_unsaved, panel_surf, theme);

            if has_unsaved {
                let dis_rc = D2D_RECT_F { left: save_rc.left - 96.0, top: fy, right: save_rc.left - 8.0, bottom: fy + f_h };
                let z_ds = zones.len();
                zones.push(UiZone { rect: dis_rc, action: UiAction::DiscardChanges });
                draw_btn(g, dis_rc, "Batalkan", hover_idx == Some(z_ds), false, panel_surf, theme);
            }
        });

        self.zones = zones;
    }
}

fn apply_slider_ratio(kind: SliderKind, ratio: f32, s: &mut Settings) -> SettingsSideEffect {
    match kind {
        SliderKind::ColorHue | SliderKind::ColorSat | SliderKind::ColorLight => SettingsSideEffect::VisualOnly,
        SliderKind::GlobalOpacity => {
            s.glass_opacity = (ratio * 255.0).round().clamp(0.0, 255.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::WidgetOpacity => {
            s.widget_opacity = (ratio * 255.0).round().clamp(0.0, 255.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::GlassRadius => {
            s.glass_radius = (4.0 + ratio * 24.0).round().clamp(4.0, 28.0) as i32;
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
        SliderKind::DockBottomMargin => {
            s.dock_bottom_margin = (ratio * 28.0).round().clamp(0.0, 28.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::DockIconGap => {
            s.dock_icon_gap = (2.0 + ratio * 12.0).round().clamp(2.0, 14.0) as i32;
            SettingsSideEffect::VisualOnly
        }
        SliderKind::DockMagPercent => {
            s.dock_mag_percent = (ratio * 60.0).round().clamp(0.0, 60.0) as i32;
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
        "dock_dodge_windows" => { s.dock_dodge_windows = !s.dock_dodge_windows; SettingsSideEffect::VisualOnly }
        "dock_follow_cursor" => { s.dock_follow_cursor = !s.dock_follow_cursor; SettingsSideEffect::VisualOnly }
        "dock_show_running_apps" => { s.dock_show_running_apps = !s.dock_show_running_apps; SettingsSideEffect::VisualOnly }
        "dock_show_clock" => { s.dock_show_clock = !s.dock_show_clock; SettingsSideEffect::VisualOnly }
        "dock_show_explorer" => { s.dock_show_explorer = !s.dock_show_explorer; SettingsSideEffect::VisualOnly }
        "dock_show_apps_btn" => { s.dock_show_apps_btn = !s.dock_show_apps_btn; SettingsSideEffect::VisualOnly }
        "dock_show_lock_btn" => { s.dock_show_lock_btn = !s.dock_show_lock_btn; SettingsSideEffect::VisualOnly }
        "dock_show_power_btn" => { s.dock_show_power_btn = !s.dock_show_power_btn; SettingsSideEffect::VisualOnly }
        "dock_magnification" => { s.dock_magnification = !s.dock_magnification; SettingsSideEffect::VisualOnly }
        "dock_show_media" => { s.dock_show_media = !s.dock_show_media; SettingsSideEffect::VisualOnly }
        "dock_show_weather" => { s.dock_show_weather = !s.dock_show_weather; SettingsSideEffect::VisualOnly }
        "dock_show_battery_ring" => { s.dock_show_battery_ring = !s.dock_show_battery_ring; SettingsSideEffect::VisualOnly }
        "dock_show_battery_hub" => { s.dock_show_battery_hub = !s.dock_show_battery_hub; SettingsSideEffect::SyncAll }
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
        "widget_battery_hub" => { s.widget_battery_hub = !s.widget_battery_hub; SettingsSideEffect::SyncAll }
        "widget_calendar" => { s.widget_calendar = !s.widget_calendar; SettingsSideEffect::SyncAll }
        "widget_todo" => { s.widget_todo = !s.widget_todo; SettingsSideEffect::SyncAll }
        "widget_favorites" => { s.widget_favorites = !s.widget_favorites; SettingsSideEffect::SyncAll }
        "widget_search_bar" => { s.widget_search_bar = !s.widget_search_bar; SettingsSideEffect::SyncAll }
        "show_peripheral_battery" => { s.show_peripheral_battery = !s.show_peripheral_battery; SettingsSideEffect::SyncAll }
        "ext_cal_enabled" => { s.ext_cal_enabled = !s.ext_cal_enabled; SettingsSideEffect::SyncCalendar }
        "weather_enabled" => { s.weather_enabled = !s.weather_enabled; SettingsSideEffect::SyncWeather }
        _ => SettingsSideEffect::None,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_input_box(
    g: &mut GfxEngine,
    zones: &mut Vec<UiZone>,
    rc: D2D_RECT_F,
    value: &str,
    placeholder: &str,
    focused: bool,
    action: UiAction,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    zones.push(UiZone { rect: rc, action });
    let bg = if surf.is_light { rgba_u8(15, 23, 42, 14) } else { rgba_u8(255, 255, 255, 14) };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.5, radiusY: 7.5 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if focused {
        if let Ok(bd) = g.brush(color_f(theme.accent, 0.90)) {
            let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 7.5, radiusY: 7.5 };
            unsafe { g.rt.DrawRoundedRectangle(&rr, &bd, 1.3, None) };
        }
    }
    let display = if value.is_empty() {
        if focused { "|".to_string() } else { placeholder.to_string() }
    } else if focused {
        format!("{value}|")
    } else {
        value.to_string()
    };
    g.draw_text(
        &display,
        D2D_RECT_F { left: rc.left + 9.0, top: rc.top, right: rc.right - 7.0, bottom: rc.bottom },
        10.8,
        1,
        false,
        false,
        TextAlign::Left,
        color_f(if value.is_empty() { surf.text_muted } else { surf.text_primary }, 0.95),
    );
}

fn infer_site_label(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let host = rest.split('/').next()?.split(':').next()?.trim();
    let core = host.strip_prefix("www.").unwrap_or(host);
    let first = core.split('.').next()?.trim();
    if first.len() < 2 {
        return None;
    }
    let mut ch = first.chars();
    let head = ch.next()?.to_uppercase().to_string();
    Some(format!("{head}{}", ch.as_str()))
}

fn is_valid_display_label(s: &str) -> bool {
    let t = s.trim();
    if t.contains("--") || t.contains("..") {
        return false;
    }
    let alpha_cnt = t.chars().filter(|c| c.is_alphabetic()).count();
    alpha_cnt >= 2
}

fn is_valid_city_name(s: &str) -> bool {
    let t = s.trim();
    if t.contains("--") || t.contains("..") {
        return false;
    }
    let alpha_cnt = t.chars().filter(|c| c.is_alphabetic()).count();
    let chars_ok = t.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '.' | ',' | '-'));
    alpha_cnt >= 3 && chars_ok
}

fn draw_section_hdr(g: &mut GfxEngine, x: f32, y: f32, w: f32, txt: &str, surf: SurfaceStyle) {
    g.draw_text(
        txt,
        D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 16.0 },
        10.2, 2, false, false, TextAlign::Left, color_f(surf.accent_text, 0.90),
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
    g.draw_text(label, rc, 11.2, if active { 2 } else { 1 }, false, false, TextAlign::Center, fg);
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
    g.draw_text(label, D2D_RECT_F { left: x, top: y, right: x + w - 76.0, bottom: y + 17.0 }, 11.5, 1, false, false, TextAlign::Left, color_f(surf.text_primary, 0.94));
    g.draw_text(val_txt, D2D_RECT_F { left: x + w - 82.0, top: y, right: x + w, bottom: y + 17.0 }, 11.0, 2, true, false, TextAlign::Right, color_f(surf.accent_text, 0.96));

    let bar_l = x;
    let bar_r = x + w;
    let bar_cy = y + 26.0;
    zones.push(UiZone {
        rect: D2D_RECT_F { left: bar_l, top: bar_cy - 10.0, right: bar_r, bottom: bar_cy + 10.0 },
        action: UiAction::Slider(kind, bar_l, bar_r),
    });
    let track = if surf.is_light { rgba_u8(15, 23, 42, 28) } else { rgba_u8(255, 255, 255, 30) };
    if let Ok(tbr) = g.brush(track) {
        let tr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.2, right: bar_r, bottom: bar_cy + 3.2 }, radiusX: 3.2, radiusY: 3.2 };
        unsafe { g.rt.FillRoundedRectangle(&tr, &tbr) };
    }
    let r = ratio.clamp(0.0, 1.0);
    let fx = bar_l + (bar_r - bar_l) * r;
    if let Ok(fbr) = g.brush(color_f(theme.accent, 0.94)) {
        if r > 0.0 {
            let fr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bar_l, top: bar_cy - 3.2, right: fx.max(bar_l + 4.0), bottom: bar_cy + 3.2 }, radiusX: 3.2, radiusY: 3.2 };
            unsafe { g.rt.FillRoundedRectangle(&fr, &fbr) };
        }
    }
    if let Ok(kbr) = g.brush(color_f(surf.text_primary, 0.98)) {
        unsafe { g.rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: fx, y: bar_cy }, radiusX: 6.5, radiusY: 6.5 }, &kbr) };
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
    let rc = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 30.0 };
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
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.5, radiusY: 8.5 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    g.draw_text(label, D2D_RECT_F { left: x + 10.0, top: y, right: x + w - 48.0, bottom: y + 30.0 }, 11.4, 1, false, false, TextAlign::Left, color_f(surf.text_primary, 0.94));

    let sw_l = x + w - 40.0;
    let sw_t = y + 6.0;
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

#[allow(clippy::too_many_arguments)]
fn draw_widget_gallery_row(
    g: &mut GfxEngine,
    zones: &mut Vec<UiZone>,
    hover_idx: Option<usize>,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    on: bool,
    key: &'static str,
    widget_id: &'static str,
    surf: SurfaceStyle,
    theme: &Theme,
) {
    let rc = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 30.0 };
    let zi = zones.len();
    zones.push(UiZone { rect: rc, action: UiAction::WidgetGalleryItem(key, widget_id) });
    let bg = if hover_idx == Some(zi) {
        if surf.is_light { rgba_u8(15, 23, 42, 18) } else { rgba_u8(255, 255, 255, 18) }
    } else if surf.is_light {
        rgba_u8(15, 23, 42, 8)
    } else {
        rgba_u8(255, 255, 255, 8)
    };
    if let Ok(br) = g.brush(bg) {
        let rr = D2D1_ROUNDED_RECT { rect: rc, radiusX: 8.5, radiusY: 8.5 };
        unsafe { g.rt.FillRoundedRectangle(&rr, &br) };
    }
    if let Ok(gbr) = g.brush(color_f(surf.text_muted, if hover_idx == Some(zi) { 0.85 } else { 0.45 })) {
        for r in 0..3 {
            for c in 0..2 {
                let dx = x + 7.5 + (c as f32) * 3.4;
                let dy = y + 10.5 + (r as f32) * 4.5;
                unsafe {
                    g.rt.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: dy }, radiusX: 1.0, radiusY: 1.0 },
                        &gbr,
                    );
                }
            }
        }
    }
    g.draw_text(
        label,
        D2D_RECT_F { left: x + 18.0, top: y, right: x + w - 46.0, bottom: y + 30.0 },
        11.2,
        1,
        false,
        false,
        TextAlign::Left,
        color_f(surf.text_primary, 0.94),
    );

    let sw_l = x + w - 40.0;
    let sw_t = y + 6.0;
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

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Rgb::new(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rgb_to_hsl(rgb: Rgb) -> (f32, f32, f32) {
    let r = rgb.r as f32 / 255.0;
    let g = rgb.g as f32 / 255.0;
    let b = rgb.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-4 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - r).abs() < 1e-4 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-4 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    (h.clamp(0.0, 359.9), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}
