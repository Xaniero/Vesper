use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DockAppEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub aumid: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icon_path: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WidgetTileStyle {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TodoItem {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClipboardItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuickPanelTile {
    pub id: String,
    pub span_w: u8,
    pub span_h: u8,
}

pub fn default_quick_panel_tiles() -> Vec<QuickPanelTile> {
    vec![
        QuickPanelTile { id: "media".into(), span_w: 4, span_h: 1 },
        QuickPanelTile { id: "wifi".into(), span_w: 2, span_h: 1 },
        QuickPanelTile { id: "bluetooth".into(), span_w: 2, span_h: 1 },
        QuickPanelTile { id: "quick_panel".into(), span_w: 2, span_h: 1 },
        QuickPanelTile { id: "island".into(), span_w: 1, span_h: 1 },
        QuickPanelTile { id: "widgets".into(), span_w: 1, span_h: 1 },
        QuickPanelTile { id: "color_picker".into(), span_w: 1, span_h: 1 },
        QuickPanelTile { id: "screenshot".into(), span_w: 1, span_h: 1 },
        QuickPanelTile { id: "focus_lock".into(), span_w: 2, span_h: 1 },
        QuickPanelTile { id: "display".into(), span_w: 4, span_h: 1 },
        QuickPanelTile { id: "sound".into(), span_w: 4, span_h: 1 },
        QuickPanelTile { id: "battery_hub".into(), span_w: 4, span_h: 1 },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme_preset: String,
    pub custom_accent: String,
    pub glass_opacity: i32,
    pub widget_opacity: i32,
    pub glass_radius: i32,
    pub glass_sheen: bool,
    pub ui_animations: bool,
    pub lyrics_animations: bool,
    pub lyrics_click_seek: bool,
    pub lyrics_offset_ms: i32,
    pub online_media_enrichment: bool,
    pub detect_web_media: bool,
    pub show_island: bool,
    pub show_dock: bool,
    pub show_widgets: bool,
    pub show_menubar: bool,
    pub auto_hide_fullscreen: bool,
    pub island_hidden_handle: bool,
    pub island_show_lyrics: bool,
    pub island_show_seek: bool,
    pub island_surface_style: String,
    pub island_bg_color: String,
    pub widget_surface_style: String,
    pub widget_bg_color: String,
    pub widget_tile_styles: HashMap<String, WidgetTileStyle>,
    pub widgets_topmost: bool,
    pub widgets_locked: bool,
    pub widget_layout_mode: String,
    pub widget_clock: bool,
    pub widget_system: bool,
    pub widget_media: bool,
    pub widget_battery: bool,
    pub widget_battery_hub: bool,
    pub widget_weather: bool,
    pub widget_calendar: bool,
    pub widget_todo: bool,
    pub widget_favorites: bool,
    pub widget_search_bar: bool,
    pub show_peripheral_battery: bool,
    pub search_greeting_name: String,
    pub weather_enabled: bool,
    pub weather_city: String,
    pub weather_lat: Option<f64>,
    pub weather_lon: Option<f64>,
    pub widget_layouts: HashMap<String, serde_json::Value>,
    pub favorite_apps: Vec<DockAppEntry>,
    pub clipboard_items: Vec<ClipboardItem>,
    pub todos_by_date: HashMap<String, Vec<TodoItem>>,
    pub todo_color_far: String,
    pub todo_color_soon: String,
    pub todo_color_urgent: String,
    pub todo_urgent_days: i32,
    pub todo_soon_days: i32,
    pub ext_cal_enabled: bool,
    pub ext_cal_name: String,
    pub ext_cal_source: String,
    pub ext_cal_color: String,
    pub preferred_browser_name: String,
    pub preferred_browser_path: String,
    pub dock_style: String,
    pub dock_surface_style: String,
    pub dock_bg_color: String,
    pub dock_overlay_taskbar: bool,
    pub dock_auto_hide_win_taskbar: bool,
    pub dock_replace_win_taskbar: bool,
    pub dock_dodge_windows: bool,
    pub dock_follow_cursor: bool,
    pub onboarding_done: bool,
    pub dock_width_percent: i32,
    pub dock_height_px: i32,
    pub dock_bottom_margin: i32,
    pub dock_icon_gap: i32,
    pub dock_mag_percent: i32,
    pub dock_show_clock: bool,
    pub dock_show_running_apps: bool,
    pub dock_show_explorer: bool,
    pub dock_show_music_jump: bool,
    pub dock_show_lock_btn: bool,
    pub dock_show_apps_btn: bool,
    pub dock_show_power_btn: bool,
    pub dock_magnification: bool,
    pub dock_show_media: bool,
    pub dock_show_weather: bool,
    pub dock_show_battery_ring: bool,
    pub dock_show_battery_hub: bool,
    pub music_player_name: String,
    pub music_player_path: String,
    pub dock_apps: Vec<DockAppEntry>,
    pub quick_panel_tiles: Vec<QuickPanelTile>,
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_preset: "acid_mint".to_string(),
            custom_accent: String::new(),
            glass_opacity: 196,
            widget_opacity: -1,
            glass_radius: 18,
            glass_sheen: true,
            ui_animations: true,
            lyrics_animations: true,
            lyrics_click_seek: true,
            lyrics_offset_ms: 0,
            online_media_enrichment: true,
            detect_web_media: true,
            show_island: true,
            show_dock: true,
            show_widgets: true,
            show_menubar: true,
            auto_hide_fullscreen: true,
            island_hidden_handle: false,
            island_show_lyrics: true,
            island_show_seek: true,
            island_surface_style: "solid".to_string(),
            island_bg_color: String::new(),
            widget_surface_style: "glass".to_string(),
            widget_bg_color: String::new(),
            widget_tile_styles: HashMap::new(),
            widgets_topmost: false,
            widgets_locked: false,
            widget_layout_mode: "snap".to_string(),
            widget_clock: true,
            widget_system: true,
            widget_media: true,
            widget_battery: true,
            widget_battery_hub: true,
            widget_weather: true,
            widget_calendar: true,
            widget_todo: true,
            widget_favorites: true,
            widget_search_bar: true,
            show_peripheral_battery: true,
            search_greeting_name: std::env::var("USERNAME").unwrap_or_else(|_| "User".into()),
            weather_enabled: true,
            weather_city: String::new(),
            weather_lat: None,
            weather_lon: None,
            widget_layouts: HashMap::new(),
            favorite_apps: default_favorite_apps(),
            clipboard_items: Vec::new(),
            todos_by_date: HashMap::new(),
            todo_color_far: "#38BDF8".to_string(),
            todo_color_soon: "#F59E0B".to_string(),
            todo_color_urgent: "#F43F5E".to_string(),
            todo_urgent_days: 1,
            todo_soon_days: 3,
            ext_cal_enabled: false,
            ext_cal_name: "Kalender Lain".to_string(),
            ext_cal_source: String::new(),
            ext_cal_color: "#2DD4BF".to_string(),
            preferred_browser_name: String::new(),
            preferred_browser_path: String::new(),
            dock_style: "modular".to_string(),
            dock_surface_style: "glass".to_string(),
            dock_bg_color: String::new(),
            dock_overlay_taskbar: true,
            dock_auto_hide_win_taskbar: false,
            dock_replace_win_taskbar: false,
            dock_dodge_windows: true,
            dock_follow_cursor: true,
            onboarding_done: false,
            dock_width_percent: 100,
            dock_height_px: 54,
            dock_bottom_margin: 6,
            dock_icon_gap: 6,
            dock_mag_percent: 36,
            dock_show_clock: true,
            dock_show_running_apps: true,
            dock_show_explorer: true,
            dock_show_music_jump: true,
            dock_show_lock_btn: true,
            dock_show_apps_btn: true,
            dock_show_power_btn: true,
            dock_magnification: true,
            dock_show_media: true,
            dock_show_weather: true,
            dock_show_battery_ring: true,
            dock_show_battery_hub: true,
            music_player_name: String::new(),
            music_player_path: String::new(),
            dock_apps: default_dock_apps(),
            quick_panel_tiles: default_quick_panel_tiles(),
            extra: HashMap::new(),
        }
    }
}

pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Vesper").join("settings.json")
}

pub fn default_dock_apps() -> Vec<DockAppEntry> {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());

    let candidates = [
        ("Brave", format!(r"{pf}\BraveSoftware\Brave-Browser\Application\brave.exe")),
        ("Chrome", format!(r"{pf}\Google\Chrome\Application\chrome.exe")),
        ("Edge", format!(r"{pf86}\Microsoft\Edge\Application\msedge.exe")),
        ("VS Code", format!(r"{local}\Programs\Microsoft VS Code\Code.exe")),
        ("Terminal", format!(r"{local}\Microsoft\WindowsApps\wt.exe")),
        ("Notepad", format!(r"{sys}\System32\notepad.exe")),
    ];

    let mut out = Vec::new();
    for (name, path) in candidates {
        if PathBuf::from(&path).is_file() {
            out.push(DockAppEntry {
                name: name.to_string(),
                path,
                ..Default::default()
            });
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

pub fn default_favorite_apps() -> Vec<DockAppEntry> {
    let mut out = vec![
        DockAppEntry { name: "YouTube".into(), url: "https://www.youtube.com".into(), ..Default::default() },
        DockAppEntry { name: "ChatGPT".into(), url: "https://chatgpt.com".into(), ..Default::default() },
        DockAppEntry { name: "Google".into(), url: "https://www.google.com".into(), ..Default::default() },
    ];
    for app in default_dock_apps().into_iter().take(3) {
        out.push(app);
    }
    out
}

impl Settings {
    pub fn load() -> Self {
        let p = settings_path();
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(mut s) = serde_json::from_str::<Settings>(&raw) {
                s.sanitize();
                return s;
            }
        }
        let mut d = Settings::default();
        d.sanitize();
        d
    }

    pub fn save(&self) {
        let p = settings_path();
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(&tmp, &p);
            }
        }
    }

    pub fn sanitize(&mut self) {
        self.glass_opacity = self.glass_opacity.clamp(0, 255);
        if self.widget_opacity >= 0 {
            self.widget_opacity = self.widget_opacity.clamp(0, 255);
        } else {
            self.widget_opacity = -1;
        }
        self.glass_radius = self.glass_radius.clamp(4, 28);
        self.lyrics_offset_ms = self.lyrics_offset_ms.clamp(-2000, 2000);
        self.dock_width_percent = self.dock_width_percent.clamp(50, 100);
        self.dock_height_px = self.dock_height_px.clamp(44, 78);
        self.dock_bottom_margin = self.dock_bottom_margin.clamp(0, 28);
        self.dock_icon_gap = self.dock_icon_gap.clamp(2, 14);
        self.dock_mag_percent = self.dock_mag_percent.clamp(0, 60);
        self.todo_urgent_days = self.todo_urgent_days.clamp(0, 14);
        self.todo_soon_days = self.todo_soon_days.clamp(self.todo_urgent_days.max(1), 30);
        if parse_hex_rgb(&self.todo_color_far).is_none() {
            self.todo_color_far = "#38BDF8".to_string();
        }
        if parse_hex_rgb(&self.todo_color_soon).is_none() {
            self.todo_color_soon = "#F59E0B".to_string();
        }
        if parse_hex_rgb(&self.todo_color_urgent).is_none() {
            self.todo_color_urgent = "#F43F5E".to_string();
        }
        if parse_hex_rgb(&self.ext_cal_color).is_none() {
            self.ext_cal_color = "#2DD4BF".to_string();
        }
        if self.ext_cal_name.trim().is_empty() {
            self.ext_cal_name = "Kalender Lain".to_string();
        }
        if !matches!(self.dock_style.as_str(), "modular" | "pills" | "capsule" | "bar") {
            self.dock_style = "modular".to_string();
        }
        if !matches!(self.dock_surface_style.as_str(), "glass" | "solid") {
            self.dock_surface_style = "glass".to_string();
        }
        if !matches!(self.island_surface_style.as_str(), "glass" | "solid") {
            self.island_surface_style = "solid".to_string();
        }
        if !matches!(self.widget_surface_style.as_str(), "glass" | "solid") {
            self.widget_surface_style = "glass".to_string();
        }
        if !matches!(self.widget_layout_mode.as_str(), "snap" | "free" | "locked") {
            self.widget_layout_mode = "snap".to_string();
        }
        if self.quick_panel_tiles.is_empty() {
            self.quick_panel_tiles = default_quick_panel_tiles();
        }
        for t in &mut self.quick_panel_tiles {
            t.span_w = t.span_w.clamp(1, 4);
            t.span_h = t.span_h.clamp(1, 2);
        }
    }

    pub fn widget_rect(&self, id: &str) -> Option<(i32, i32, Option<i32>, Option<i32>)> {
        let v = self.widget_layouts.get(id)?;
        if let Some(obj) = v.as_object() {
            let x = obj.get("x")?.as_f64()? as i32;
            let y = obj.get("y")?.as_f64()? as i32;
            let w = obj.get("w").and_then(|v| v.as_f64()).map(|f| f as i32);
            let h = obj.get("h").and_then(|v| v.as_f64()).map(|f| f as i32);
            return Some((x, y, w, h));
        }
        if let Some(arr) = v.as_array() {
            if arr.len() >= 2 {
                let x = arr[0].as_f64()? as i32;
                let y = arr[1].as_f64()? as i32;
                let w = arr.get(2).and_then(|v| v.as_f64()).map(|f| f as i32);
                let h = arr.get(3).and_then(|v| v.as_f64()).map(|f| f as i32);
                return Some((x, y, w, h));
            }
        }
        None
    }

    pub fn peripheral_battery_active(&self) -> bool {
        (self.show_widgets && self.widget_battery_hub)
            || (self.show_dock && self.dock_show_battery_hub)
            || (self.show_menubar && self.show_peripheral_battery)
    }

    pub fn set_widget_rect(&mut self, id: &str, x: i32, y: i32, w: i32, h: i32) {
        let mut map = serde_json::Map::new();
        map.insert("x".into(), serde_json::json!(x));
        map.insert("y".into(), serde_json::json!(y));
        map.insert("w".into(), serde_json::json!(w));
        map.insert("h".into(), serde_json::json!(h));
        self.widget_layouts.insert(id.to_string(), serde_json::Value::Object(map));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn luminance(self) -> f32 {
        0.299 * (self.r as f32) + 0.587 * (self.g as f32) + 0.114 * (self.b as f32)
    }

    pub fn is_light(self) -> bool {
        self.luminance() > 158.0
    }

    pub fn darker(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 1.0);
        Self {
            r: ((self.r as f32) * f).round() as u8,
            g: ((self.g as f32) * f).round() as u8,
            b: ((self.b as f32) * f).round() as u8,
        }
    }

    pub fn lighten(self, delta: i16) -> Self {
        Self {
            r: (self.r as i16 + delta).clamp(0, 255) as u8,
            g: (self.g as i16 + delta).clamp(0, 255) as u8,
            b: (self.b as i16 + delta).clamp(0, 255) as u8,
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<Rgb> {
    let s = hex.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Rgb::new(r, g, b))
}

#[derive(Debug, Clone, Copy)]
pub struct SurfaceStyle {
    pub rgb: Rgb,
    pub solid: bool,
    pub is_light: bool,
    pub alpha: u8,
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub text_muted: Rgb,
    pub accent_text: Rgb,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub accent: Rgb,
    pub accent_on: Rgb,
    pub ok: Rgb,
    pub warn: Rgb,
    pub danger: Rgb,
    #[allow(dead_code)]
    pub glass_alpha: u8,
    pub glass_radius: f32,
    pub glass_sheen: bool,
    pub dock: SurfaceStyle,
    pub island: SurfaceStyle,
    pub widget: SurfaceStyle,
}

impl Theme {
    pub fn from_settings(s: &Settings) -> Self {
        let (preset_accent, preset_surface) = match s.theme_preset.as_str() {
            "cobalt_ice" => (Rgb::new(56, 189, 248), Rgb::new(11, 17, 26)),
            "sunset_coral" => (Rgb::new(251, 113, 133), Rgb::new(22, 13, 18)),
            "amber_gold" => (Rgb::new(245, 158, 11), Rgb::new(20, 16, 11)),
            "violet_pulse" => (Rgb::new(167, 139, 250), Rgb::new(17, 13, 26)),
            "rose_gold" => (Rgb::new(244, 114, 182), Rgb::new(24, 14, 20)),
            "emerald" => (Rgb::new(52, 211, 153), Rgb::new(10, 20, 16)),
            "mono_frost" => (Rgb::new(226, 232, 240), Rgb::new(16, 18, 22)),
            _ => (Rgb::new(16, 242, 160), Rgb::new(10, 13, 14)),
        };

        let accent = parse_hex_rgb(&s.custom_accent).unwrap_or(preset_accent);
        let accent_on = if accent.luminance() > 148.0 {
            Rgb::new(8, 12, 14)
        } else {
            Rgb::new(248, 250, 252)
        };
        let glass_alpha = s.glass_opacity.clamp(0, 255) as u8;
        let widget_alpha = if s.widget_opacity >= 0 {
            s.widget_opacity.clamp(0, 255) as u8
        } else {
            glass_alpha
        };
        let glass_radius = s.glass_radius.clamp(4, 28) as f32;

        let dock_rgb = parse_hex_rgb(&s.dock_bg_color).unwrap_or(preset_surface);
        let dock_solid = s.dock_surface_style == "solid";
        let island_rgb = parse_hex_rgb(&s.island_bg_color).unwrap_or(Rgb::new(9, 11, 14));
        let island_solid = s.island_surface_style == "solid";
        let widget_rgb = parse_hex_rgb(&s.widget_bg_color).unwrap_or(preset_surface);
        let widget_solid = s.widget_surface_style == "solid";

        Self {
            accent,
            accent_on,
            ok: Rgb::new(16, 242, 160),
            warn: Rgb::new(245, 158, 11),
            danger: Rgb::new(244, 63, 94),
            glass_alpha,
            glass_radius,
            glass_sheen: s.glass_sheen,
            dock: build_surface(dock_rgb, dock_solid, glass_alpha, accent),
            island: build_surface(island_rgb, island_solid, glass_alpha, accent),
            widget: build_surface(widget_rgb, widget_solid, widget_alpha, accent),
        }
    }

    pub fn widget_surface_for(&self, s: &Settings, id: &str) -> SurfaceStyle {
        if let Some(ts) = s.widget_tile_styles.get(id) {
            let rgb = parse_hex_rgb(&ts.color).unwrap_or(self.widget.rgb);
            let solid = match ts.mode.as_str() {
                "solid" => true,
                "glass" => false,
                _ => self.widget.solid,
            };
            return build_surface(rgb, solid, self.widget.alpha, self.accent);
        }
        self.widget
    }
}

fn build_surface(rgb: Rgb, solid: bool, alpha: u8, accent: Rgb) -> SurfaceStyle {
    let is_light = rgb.is_light();
    if is_light {
        SurfaceStyle {
            rgb,
            solid,
            is_light: true,
            alpha,
            text_primary: Rgb::new(15, 23, 42),
            text_secondary: Rgb::new(51, 65, 85),
            text_muted: Rgb::new(100, 116, 139),
            accent_text: if accent.luminance() > 145.0 {
                accent.darker(0.58)
            } else {
                accent.darker(0.82)
            },
        }
    } else {
        SurfaceStyle {
            rgb,
            solid,
            is_light: false,
            alpha,
            text_primary: Rgb::new(244, 246, 248),
            text_secondary: Rgb::new(156, 168, 179),
            text_muted: Rgb::new(100, 112, 124),
            accent_text: accent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_clamps_opacity_to_zero() {
        assert_eq!(parse_hex_rgb("#10F2A0").unwrap().g, 242);
        assert!(parse_hex_rgb("bad").is_none());
        let mut s = Settings::default();
        s.glass_opacity = 0;
        s.sanitize();
        assert_eq!(s.glass_opacity, 0);
        let th = Theme::from_settings(&s);
        assert_eq!(th.glass_alpha, 0);
    }

    #[test]
    fn parses_existing_python_settings_json_gracefully() {
        let json = r#"{"theme_preset":"violet_pulse","glass_opacity":25,"dock_replace_win_taskbar":true,"unknown_python_field":123}"#;
        let mut s: Settings = serde_json::from_str(json).unwrap();
        s.sanitize();
        assert_eq!(s.theme_preset, "violet_pulse");
        assert_eq!(s.glass_opacity, 25);
        assert!(s.dock_replace_win_taskbar);
        assert!(s.extra.contains_key("unknown_python_field"));
    }

    #[test]
    fn widget_opacity_and_positions_roundtrip() {
        let mut s = Settings::default();
        s.glass_opacity = 196;
        s.widget_opacity = 32;
        s.set_widget_rect("clock", 128, 64, 320, 120);
        s.sanitize();
        let th = Theme::from_settings(&s);
        assert_eq!(th.dock.alpha, 196);
        assert_eq!(th.widget.alpha, 32);
        assert_eq!(s.widget_rect("clock"), Some((128, 64, Some(320), Some(120))));
    }
}
