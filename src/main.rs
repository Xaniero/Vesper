#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod calendar_sync;
mod color_picker;
mod config;
mod dock;
mod island;
mod media;
mod menubar;
mod onboarding;
mod peripherals;
mod platform;
mod render;
mod settings_ui;
mod spotlight;
mod weather;
mod widgets;

use std::cell::RefCell;
use std::collections::HashSet;
use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, TrackMouseEvent, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT, TME_LEAVE,
    TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetMessageW, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetTimer, TrackPopupMenu, TranslateMessage, IDC_ARROW, IDI_APPLICATION,
    MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_ENDSESSION, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL,
    WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use calendar_sync::{CalendarSnapshot, ExternalCalendarService};
use color_picker::{format_hex, ColorPickerEvent, ColorPickerOverlay};
use config::{Settings, Theme};
use dock::{DockClickEvent, FloatingDock};
use island::DynamicIsland;
use media::{MediaController, MediaSnapshot};
use menubar::{MenuBarEvent, TopMenuBar};
use onboarding::{OnboardingEvent, OnboardingWizard};
use peripherals::{PeripheralBatteryService, PeripheralSnapshot};
use platform::{
    acquire_single_instance, active_foreground_app_info, close_tray_app_graceful, close_window,
    cursor_pos, enable_file_drop, extract_dropped_files, is_foreground_fullscreen,
    list_open_taskbar_windows, list_running_process_names, minimize_window, set_taskbar_autohide,
    set_taskbar_hidden, start_file_drag_out, terminate_tray_app_process, to_wide,
    toggle_maximize_window, trigger_tray_item, trim_working_set, CaptureDetector, CaptureMode,
    HighResTimerGuard, OpenWindow, SystemMonitor, SystemSnapshot, TaskbarGuard, TrayAppItem,
    TrayItemKind,
};
use render::GfxEngine;
use settings_ui::{ControlCenter, SettingsSideEffect, SettingsTab};
use spotlight::{SpotlightMode, SpotlightOverlay};
use weather::{WeatherService, WeatherSnapshot};
use widgets::{WidgetExternalEvent, WidgetKind, WidgetManager};

const WM_KILLFOCUS: u32 = 0x0008;
const WM_SETCURSOR: u32 = 0x0020;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_DROPFILES: u32 = 0x0233;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_HOTKEY: u32 = 0x0312;
const WM_TRAY_ICON: u32 = WM_APP + 10;
const HOTKEY_SPOTLIGHT: i32 = 1;
const TIMER_ANIM: usize = 1;
const TIMER_FAST: usize = 2;
const TIMER_SLOW: usize = 3;

const CMD_OPEN_CONTROL_CENTER: usize = 1000;
const CMD_OPEN_COLOR_PICKER: usize = 1048;
const CMD_OPEN_SPOTLIGHT: usize = 1045;
const CMD_TOGGLE_MENUBAR: usize = 1046;
const CMD_TOGGLE_ISLAND: usize = 1001;
const CMD_TOGGLE_DOCK: usize = 1002;
const CMD_TOGGLE_WIDGETS: usize = 1005;
const CMD_TOGGLE_WIDGET_LOCK: usize = 1006;
const CMD_TOGGLE_WIDGET_SNAP: usize = 1007;
const CMD_WIDGET_MODE_FREE: usize = 1008;
const CMD_WIDGET_MODE_LOCKED: usize = 1009;
const CMD_WIDGET_MODE_SNAP: usize = 1040;
const CMD_WIDGET_PIN: usize = 1041;
const CMD_WIDGET_RESET_SIZE: usize = 1042;
const CMD_WIDGET_RESET_ALL: usize = 1043;
const CMD_WIDGET_HIDE_THIS: usize = 1044;
const CMD_TOGGLE_REPLACE_TB: usize = 1003;
const CMD_TOGGLE_DODGE: usize = 1004;
const CMD_STYLE_MODULAR: usize = 1013;
const CMD_STYLE_PILLS: usize = 1010;
const CMD_STYLE_CAPSULE: usize = 1011;
const CMD_STYLE_BAR: usize = 1012;
const CMD_OPACITY_10: usize = 1020;
const CMD_OPACITY_25: usize = 1021;
const CMD_OPACITY_50: usize = 1022;
const CMD_OPACITY_77: usize = 1023;
const CMD_WOPACITY_GLOBAL: usize = 1024;
const CMD_WOPACITY_10: usize = 1025;
const CMD_WOPACITY_25: usize = 1026;
const CMD_WOPACITY_50: usize = 1027;
const CMD_OPEN_SETTINGS_JSON: usize = 1030;
const CMD_RELOAD_SETTINGS: usize = 1031;
const CMD_RESTORE_TB: usize = 1032;
const CMD_TRAY_OPEN: usize = 1050;
const CMD_TRAY_CLOSE: usize = 1051;
const CMD_TRAY_KILL: usize = 1052;
const CMD_QUIT: usize = 1099;

struct AppState {
    own_pid: u32,
    settings: Settings,
    theme: Theme,
    gfx: GfxEngine,
    dock: FloatingDock,
    island: DynamicIsland,
    menubar: TopMenuBar,
    spotlight: SpotlightOverlay,
    color_picker: ColorPickerOverlay,
    widgets: WidgetManager,
    control_center: ControlCenter,
    onboarding: OnboardingWizard,
    monitor: SystemMonitor,
    media: MediaController,
    weather: WeatherService,
    calendar: ExternalCalendarService,
    peripherals: PeripheralBatteryService,
    capture: CaptureDetector,
    taskbar_guard: TaskbarGuard,
    snap: SystemSnapshot,
    media_snap: MediaSnapshot,
    weather_snap: WeatherSnapshot,
    cal_snap: CalendarSnapshot,
    periph_snap: PeripheralSnapshot,
    open_wins: Vec<OpenWindow>,
    running_procs: HashSet<String>,
    host_hwnd: HWND,
    context_widget: Option<WidgetKind>,
    context_tray_item: Option<TrayAppItem>,
    anim_tick: u64,
    tick_count: u64,
    suppressed_full: bool,
    suppressed_topbar: bool,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn loword(v: usize) -> i16 {
    (v & 0xFFFF) as i16
}

fn hiword(v: usize) -> i16 {
    ((v >> 16) & 0xFFFF) as i16
}

fn track_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut tme);
    }
}

fn show_context_menu(owner: HWND, settings: &Settings) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, txt: &str| {
            let w = to_wide(txt);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
        };
        let chk = |on: bool, label: &str| -> String {
            if on { format!("[Aktif] {label}") } else { label.to_string() }
        };
        add(CMD_OPEN_CONTROL_CENTER, "Buka Control Center (Pengaturan)...");
        add(CMD_OPEN_SPOTLIGHT, "Buka Spotlight Search (Alt+Space)");
        add(CMD_OPEN_COLOR_PICKER, "Buka Color Picker (#HEX)");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_TOGGLE_MENUBAR, &chk(settings.show_menubar, "Menu Bar Atas"));
        add(CMD_TOGGLE_ISLAND, &chk(settings.show_island, "Dynamic Island"));
        add(CMD_TOGGLE_DOCK, &chk(settings.show_dock, "Floating Dock"));
        add(CMD_TOGGLE_WIDGETS, &chk(settings.show_widgets, "Desktop Glass Widgets"));
        add(CMD_TOGGLE_WIDGET_LOCK, &chk(settings.widgets_locked, "Kunci Posisi Widget"));
        add(CMD_TOGGLE_WIDGET_SNAP, &chk(settings.widget_layout_mode == "snap", "Snap Grid Widget (16px)"));
        add(CMD_TOGGLE_REPLACE_TB, &chk(settings.dock_replace_win_taskbar, "Timpa Penuh Taskbar Windows"));
        add(CMD_TOGGLE_DODGE, &chk(settings.dock_dodge_windows, "Auto-Hide Dock Saat Aplikasi Penuh"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_STYLE_MODULAR, &chk(settings.dock_style == "modular", "Gaya Dock: Modular (Glass Cards)"));
        add(CMD_STYLE_PILLS, &chk(settings.dock_style == "pills", "Gaya Dock: Segmented Pills"));
        add(CMD_STYLE_CAPSULE, &chk(settings.dock_style == "capsule", "Gaya Dock: Centered Capsule"));
        add(CMD_STYLE_BAR, &chk(settings.dock_style == "bar", "Gaya Dock: Unified Bar"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let pct = ((settings.glass_opacity as f32) * 100.0 / 255.0).round() as i32;
        add(CMD_OPACITY_10, &chk(pct <= 15, "Transparansi Global: 10% (Ultra Bening)"));
        add(CMD_OPACITY_25, &chk((16..=35).contains(&pct), "Transparansi Global: 25%"));
        add(CMD_OPACITY_50, &chk((36..=62).contains(&pct), "Transparansi Global: 50%"));
        add(CMD_OPACITY_77, &chk(pct > 62, "Transparansi Global: 77% (Default)"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let wp = if settings.widget_opacity >= 0 {
            Some(((settings.widget_opacity as f32) * 100.0 / 255.0).round() as i32)
        } else {
            None
        };
        add(CMD_WOPACITY_GLOBAL, &chk(wp.is_none(), "Transparansi Widget: Ikuti Global"));
        add(CMD_WOPACITY_10, &chk(wp.map_or(false, |v| v <= 15), "Transparansi Widget: 10%"));
        add(CMD_WOPACITY_25, &chk(wp.map_or(false, |v| (16..=35).contains(&v)), "Transparansi Widget: 25%"));
        add(CMD_WOPACITY_50, &chk(wp.map_or(false, |v| v > 35), "Transparansi Widget: 50%"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_OPEN_SETTINGS_JSON, "Edit settings.json (Notepad)");
        add(CMD_RELOAD_SETTINGS, "Muat Ulang Pengaturan");
        add(CMD_RESTORE_TB, "Pulihkan Taskbar Windows");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_QUIT, "Keluar Vesper-RS");

        let pt = cursor_pos();
        let _ = SetForegroundWindow(owner);
        let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y - 8, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

fn open_context_menu_safe() {
    let info = APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| (st.host_hwnd, st.settings.clone())))
    });
    if let Some((owner, settings)) = info {
        show_context_menu(owner, &settings);
    }
}

fn show_widget_context_menu(owner: HWND, settings: &Settings) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, txt: &str| {
            let w = to_wide(txt);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
        };
        let chk = |on: bool, label: &str| -> String {
            if on { format!("[Aktif] {label}") } else { label.to_string() }
        };
        let mode = settings.widget_layout_mode.as_str();
        add(CMD_OPEN_CONTROL_CENTER, "Buka Control Center (Pengaturan)...");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_WIDGET_MODE_FREE, &chk(mode == "free", "Tata Letak: 1. Bebas + Lock"));
        add(CMD_WIDGET_MODE_LOCKED, &chk(mode == "locked", "Tata Letak: 2. Terkunci Rapi"));
        add(CMD_WIDGET_MODE_SNAP, &chk(mode == "snap", "Tata Letak: 3. Nempel Rapi (Magnetic Snap)"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(
            CMD_TOGGLE_WIDGET_LOCK,
            if settings.widgets_locked { "Buka Kunci Posisi & Ukuran" } else { "Kunci Posisi & Ukuran" },
        );
        add(
            CMD_WIDGET_PIN,
            if settings.widgets_topmost { "Lepas Pin Semua Widget" } else { "Pin Semua Widget di Atas" },
        );
        add(CMD_WIDGET_RESET_SIZE, "Reset Ukuran Widget Ini");
        add(CMD_WIDGET_RESET_ALL, "Rapikan Posisi Semua Widget");
        add(CMD_WIDGET_HIDE_THIS, "Sembunyikan Widget Ini");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let wp = if settings.widget_opacity >= 0 {
            Some(((settings.widget_opacity as f32) * 100.0 / 255.0).round() as i32)
        } else {
            None
        };
        add(CMD_WOPACITY_GLOBAL, &chk(wp.is_none(), "Transparansi Widget: Ikuti Global"));
        add(CMD_WOPACITY_10, &chk(wp.map_or(false, |v| v <= 15), "Transparansi Widget: 10%"));
        add(CMD_WOPACITY_25, &chk(wp.map_or(false, |v| (16..=35).contains(&v)), "Transparansi Widget: 25%"));
        add(CMD_WOPACITY_50, &chk(wp.map_or(false, |v| v > 35), "Transparansi Widget: 50%"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(CMD_OPEN_SETTINGS_JSON, "Edit settings.json (Notepad)");
        add(CMD_QUIT, "Keluar Vesper-RS");

        let pt = cursor_pos();
        let _ = SetForegroundWindow(owner);
        let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y - 8, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

fn open_widget_context_menu_safe(kind: WidgetKind) {
    let info = APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(st) = guard.as_mut() {
                st.context_widget = Some(kind);
                return Some((st.host_hwnd, st.settings.clone()));
            }
        }
        None
    });
    if let Some((owner, settings)) = info {
        show_widget_context_menu(owner, &settings);
    }
}

fn show_tray_item_context_menu(owner: HWND, item: &TrayAppItem) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, txt: &str| {
            let w = to_wide(txt);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
        };
        add(CMD_TRAY_OPEN, &format!("Buka / Tampilkan {}", item.name));
        if item.kind == TrayItemKind::App && !item.proc_low.is_empty() {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            add(CMD_TRAY_CLOSE, &format!("Tutup Aplikasi ({})", item.name));
            add(CMD_TRAY_KILL, &format!("Matikan Paksa ({}.exe)", item.proc_low));
        }
        let pt = cursor_pos();
        let _ = SetForegroundWindow(owner);
        let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y + 4, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

fn open_tray_item_context_menu_safe(item: TrayAppItem) {
    let owner = APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(st) = guard.as_mut() {
                st.context_tray_item = Some(item.clone());
                return Some(st.host_hwnd);
            }
        }
        None
    });
    if let Some(hwnd) = owner {
        show_tray_item_context_menu(hwnd, &item);
    }
}

fn apply_settings_side_effect(eff: SettingsSideEffect, st: &mut AppState) {
    match eff {
        SettingsSideEffect::None => {}
        SettingsSideEffect::VisualOnly => {
            st.theme = Theme::from_settings(&st.settings);
            st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
            st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
            st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
            st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
            if st.spotlight.visible {
                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
            }
        }
        SettingsSideEffect::SyncAll | SettingsSideEffect::RestoreTaskbar => {
            st.theme = Theme::from_settings(&st.settings);
            st.media.set_flags(st.settings.online_media_enrichment, st.settings.detect_web_media);
            st.peripherals.set_enabled(st.settings.peripheral_battery_active());
            st.periph_snap = st.peripherals.snapshot();
            st.weather.update_config(
                st.settings.weather_enabled,
                st.settings.weather_city.clone(),
                st.settings.weather_lat,
                st.settings.weather_lon,
            );
            st.calendar.update_config(
                st.settings.ext_cal_enabled,
                st.settings.ext_cal_name.clone(),
                st.settings.ext_cal_source.clone(),
            );
            st.cal_snap = st.calendar.snapshot();
            st.island.sync_settings(&st.settings);
            st.taskbar_guard.sync(
                st.settings.show_dock,
                st.settings.dock_auto_hide_win_taskbar,
                st.settings.dock_replace_win_taskbar,
            );
            st.menubar.set_appbar_enabled(st.settings.show_menubar);
            st.menubar.set_visible(st.settings.show_menubar && !st.suppressed_full && !st.suppressed_topbar);
            st.dock.set_visible(st.settings.show_dock && !st.suppressed_full);
            st.island.set_visible(st.settings.show_island && !st.suppressed_full && !st.suppressed_topbar);
            st.widgets.reload_positions(&st.settings);
            st.widgets.sync_visibility(&st.settings, st.suppressed_full);
            st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
            st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
            st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
            st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        }
        SettingsSideEffect::SyncCalendar => {
            st.calendar.update_config(
                st.settings.ext_cal_enabled,
                st.settings.ext_cal_name.clone(),
                st.settings.ext_cal_source.clone(),
            );
            st.calendar.refresh_now();
            st.cal_snap = st.calendar.snapshot();
            st.widgets.render_kind(WidgetKind::Calendar, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        }
        SettingsSideEffect::SyncWeather => {
            st.weather.update_config(
                st.settings.weather_enabled,
                st.settings.weather_city.clone(),
                st.settings.weather_lat,
                st.settings.weather_lon,
            );
            st.weather.refresh_now();
            st.weather_snap = st.weather.snapshot();
            st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
            st.widgets.render_kind(WidgetKind::Weather, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        }
        SettingsSideEffect::ResetWidgetLayouts => {
            st.widgets.reset_all_layouts(&mut st.settings);
            st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        }
        SettingsSideEffect::ReloadFromFile => {
            handle_command(CMD_RELOAD_SETTINGS, st);
        }
        SettingsSideEffect::OpenColorPicker => {
            st.color_picker.open(false);
            st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
        }
        SettingsSideEffect::OpenOnboarding => {
            st.control_center.close_and_revert(&mut st.settings);
            st.onboarding.open(&st.settings);
            st.onboarding.render(&mut st.gfx, &st.theme);
            return;
        }
        SettingsSideEffect::DropWidgetAt { id, x, y } => {
            st.widgets.place_widget_by_id(id, x, y, &mut st.settings);
            st.peripherals.set_enabled(st.settings.peripheral_battery_active());
            st.widgets.sync_visibility(&st.settings, st.suppressed_full);
            st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        }
        SettingsSideEffect::QuitApp => {
            handle_command(CMD_QUIT, st);
            return;
        }
    }
    if st.control_center.visible {
        st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
    }
    if st.color_picker.visible {
        st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
    }
}

fn handle_command(cmd_id: usize, st: &mut AppState) {
    let mut rerender_all = false;
    match cmd_id {
        CMD_OPEN_CONTROL_CENTER => {
            st.control_center.open(&st.settings);
            st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
            return;
        }
        CMD_OPEN_SPOTLIGHT => {
            st.spotlight.toggle(SpotlightMode::Search);
            if st.spotlight.visible {
                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
            }
            return;
        }
        CMD_OPEN_COLOR_PICKER => {
            st.color_picker.toggle();
            if st.color_picker.visible {
                st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
            }
            return;
        }
        CMD_TOGGLE_MENUBAR => {
            st.settings.show_menubar = !st.settings.show_menubar;
            st.settings.save();
            st.island.sync_settings(&st.settings);
            st.menubar.set_appbar_enabled(st.settings.show_menubar);
            st.menubar.set_visible(st.settings.show_menubar && !st.suppressed_full && !st.suppressed_topbar);
            rerender_all = true;
        }
        CMD_TOGGLE_ISLAND => {
            st.settings.show_island = !st.settings.show_island;
            st.settings.save();
            st.island.set_visible(st.settings.show_island && !st.suppressed_full && !st.suppressed_topbar);
            rerender_all = true;
        }
        CMD_TOGGLE_DOCK => {
            st.settings.show_dock = !st.settings.show_dock;
            st.settings.save();
            st.dock.set_visible(st.settings.show_dock && !st.suppressed_full);
            st.taskbar_guard.sync(
                st.settings.show_dock,
                st.settings.dock_auto_hide_win_taskbar,
                st.settings.dock_replace_win_taskbar,
            );
            rerender_all = true;
        }
        CMD_TOGGLE_WIDGETS => {
            st.settings.show_widgets = !st.settings.show_widgets;
            st.settings.save();
            st.widgets.sync_visibility(&st.settings, st.suppressed_full);
            rerender_all = true;
        }
        CMD_TOGGLE_WIDGET_LOCK => {
            if st.settings.widget_layout_mode == "locked" {
                st.settings.widget_layout_mode = "snap".to_string();
                st.settings.widgets_locked = false;
            } else {
                st.settings.widgets_locked = !st.settings.widgets_locked;
            }
            st.settings.save();
            rerender_all = true;
        }
        CMD_TOGGLE_WIDGET_SNAP => {
            st.settings.widget_layout_mode = if st.settings.widget_layout_mode == "snap" {
                "free".to_string()
            } else {
                "snap".to_string()
            };
            st.settings.save();
            rerender_all = true;
        }
        CMD_WIDGET_MODE_FREE | CMD_WIDGET_MODE_LOCKED | CMD_WIDGET_MODE_SNAP => {
            st.settings.widget_layout_mode = match cmd_id {
                CMD_WIDGET_MODE_FREE => "free",
                CMD_WIDGET_MODE_LOCKED => "locked",
                _ => "snap",
            }
            .to_string();
            if cmd_id != CMD_WIDGET_MODE_LOCKED {
                st.settings.widgets_locked = false;
            }
            st.settings.save();
            rerender_all = true;
        }
        CMD_WIDGET_PIN => {
            st.settings.widgets_topmost = !st.settings.widgets_topmost;
            st.settings.save();
            st.widgets.sync_visibility(&st.settings, st.suppressed_full);
            rerender_all = true;
        }
        CMD_WIDGET_RESET_SIZE => {
            if let Some(k) = st.context_widget {
                st.widgets.reset_tile_size(k, &mut st.settings);
                rerender_all = true;
            }
        }
        CMD_WIDGET_RESET_ALL => {
            st.widgets.reset_all_layouts(&mut st.settings);
            st.settings.save();
            rerender_all = true;
        }
        CMD_WIDGET_HIDE_THIS => {
            if let Some(k) = st.context_widget {
                st.widgets.hide_tile(k, &mut st.settings);
                st.widgets.sync_visibility(&st.settings, st.suppressed_full);
                rerender_all = true;
            }
        }
        CMD_TOGGLE_REPLACE_TB => {
            st.settings.dock_replace_win_taskbar = !st.settings.dock_replace_win_taskbar;
            st.settings.save();
            st.taskbar_guard.sync(
                st.settings.show_dock,
                st.settings.dock_auto_hide_win_taskbar,
                st.settings.dock_replace_win_taskbar,
            );
        }
        CMD_TOGGLE_DODGE => {
            st.settings.dock_dodge_windows = !st.settings.dock_dodge_windows;
            st.settings.save();
            st.dock.update_dodge(&st.settings, st.own_pid);
            rerender_all = true;
        }
        CMD_STYLE_MODULAR | CMD_STYLE_PILLS | CMD_STYLE_CAPSULE | CMD_STYLE_BAR => {
            st.settings.dock_style = match cmd_id {
                CMD_STYLE_MODULAR => "modular",
                CMD_STYLE_CAPSULE => "capsule",
                CMD_STYLE_BAR => "bar",
                _ => "pills",
            }
            .to_string();
            st.settings.save();
            rerender_all = true;
        }
        CMD_OPACITY_10 | CMD_OPACITY_25 | CMD_OPACITY_50 | CMD_OPACITY_77 => {
            st.settings.glass_opacity = match cmd_id {
                CMD_OPACITY_10 => 26,
                CMD_OPACITY_25 => 64,
                CMD_OPACITY_50 => 128,
                _ => 196,
            };
            st.settings.save();
            st.theme = Theme::from_settings(&st.settings);
            rerender_all = true;
        }
        CMD_WOPACITY_GLOBAL | CMD_WOPACITY_10 | CMD_WOPACITY_25 | CMD_WOPACITY_50 => {
            st.settings.widget_opacity = match cmd_id {
                CMD_WOPACITY_10 => 26,
                CMD_WOPACITY_25 => 64,
                CMD_WOPACITY_50 => 128,
                _ => -1,
            };
            st.settings.save();
            st.theme = Theme::from_settings(&st.settings);
            rerender_all = true;
        }
        CMD_OPEN_SETTINGS_JSON => {
            let p = config::settings_path();
            if !p.is_file() {
                st.settings.save();
            }
            let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
        }
        CMD_RESTORE_TB => {
            st.settings.dock_replace_win_taskbar = false;
            st.settings.dock_auto_hide_win_taskbar = false;
            st.settings.save();
            set_taskbar_hidden(false);
            set_taskbar_autohide(false);
        }
        CMD_RELOAD_SETTINGS => {
            st.settings = Settings::load();
            st.control_center.sync_backup_after_reload(&st.settings);
            st.theme = Theme::from_settings(&st.settings);
            st.media.set_flags(st.settings.online_media_enrichment, st.settings.detect_web_media);
            st.peripherals.set_enabled(st.settings.peripheral_battery_active());
            st.periph_snap = st.peripherals.snapshot();
            st.weather.update_config(
                st.settings.weather_enabled,
                st.settings.weather_city.clone(),
                st.settings.weather_lat,
                st.settings.weather_lon,
            );
            st.calendar.update_config(
                st.settings.ext_cal_enabled,
                st.settings.ext_cal_name.clone(),
                st.settings.ext_cal_source.clone(),
            );
            st.cal_snap = st.calendar.snapshot();
            st.taskbar_guard.sync(
                st.settings.show_dock,
                st.settings.dock_auto_hide_win_taskbar,
                st.settings.dock_replace_win_taskbar,
            );
            st.menubar.set_appbar_enabled(st.settings.show_menubar);
            st.menubar.set_visible(st.settings.show_menubar && !st.suppressed_full && !st.suppressed_topbar);
            st.dock.set_visible(st.settings.show_dock && !st.suppressed_full);
            st.island.sync_settings(&st.settings);
            st.island.set_visible(st.settings.show_island && !st.suppressed_full && !st.suppressed_topbar);
            st.widgets.reload_positions(&st.settings);
            st.widgets.sync_visibility(&st.settings, st.suppressed_full);
            rerender_all = true;
        }
        CMD_TRAY_OPEN => {
            if let Some(item) = st.context_tray_item.clone() {
                st.menubar.close_menu();
                trigger_tray_item(&item, &st.open_wins);
                rerender_all = true;
            }
        }
        CMD_TRAY_CLOSE => {
            if let Some(item) = st.context_tray_item.clone() {
                if !close_tray_app_graceful(&item.proc_low) {
                    let _ = terminate_tray_app_process(&item.proc_low, st.own_pid);
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
                st.open_wins = list_open_taskbar_windows(st.own_pid);
                st.running_procs = list_running_process_names();
                st.menubar.refresh_tray(st.own_pid);
                rerender_all = true;
            }
        }
        CMD_TRAY_KILL => {
            if let Some(item) = st.context_tray_item.clone() {
                let _ = terminate_tray_app_process(&item.proc_low, st.own_pid);
                std::thread::sleep(std::time::Duration::from_millis(80));
                st.open_wins = list_open_taskbar_windows(st.own_pid);
                st.running_procs = list_running_process_names();
                st.menubar.refresh_tray(st.own_pid);
                rerender_all = true;
            }
        }
        CMD_QUIT => {
            st.menubar.set_appbar_enabled(false);
            TaskbarGuard::restore_now();
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
    if rerender_all {
        st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
        st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
        st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
        st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
        if st.control_center.visible {
            st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
        }
        if st.spotlight.visible {
            st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_QUERYENDSESSION | WM_ENDSESSION => {
            TaskbarGuard::restore_now();
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_TRAY_ICON => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                open_context_menu_safe();
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            let cmd = wp.0 & 0xFFFF;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        handle_command(cmd, st);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_POWERBROADCAST => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.snap = st.monitor.capture();
                        st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                        st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                        st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                    }
                }
            });
            return LRESULT(1);
        }
        WM_HOTKEY => {
            if wp.0 == HOTKEY_SPOTLIGHT as usize {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(st) = guard.as_mut() {
                            st.spotlight.toggle(SpotlightMode::Search);
                            if st.spotlight.visible {
                                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                        }
                    }
                });
                return LRESULT(0);
            }
        }
        WM_KILLFOCUS => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.spotlight.hwnd && st.spotlight.visible {
                            st.spotlight.close();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if let Some(ch) = char::from_u32(wp.0 as u32) {
                            if hwnd == st.spotlight.hwnd {
                                if st.spotlight.on_char(ch) {
                                    st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                                }
                            } else if hwnd == st.control_center.hwnd {
                                let (dirty, eff) = st.control_center.on_char(ch, &mut st.settings);
                                if eff != SettingsSideEffect::None {
                                    apply_settings_side_effect(eff, st);
                                } else if dirty {
                                    st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                }
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let mut handled = false;
            APP.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(st) = guard.as_ref() {
                        if st.widgets.owns_hwnd(hwnd) {
                            handled = st.widgets.apply_cursor(hwnd, &st.settings);
                        } else if hwnd == st.dock.hwnd {
                            st.dock.apply_cursor();
                            handled = true;
                        } else if hwnd == st.menubar.hwnd {
                            st.menubar.apply_cursor();
                            handled = true;
                        } else if hwnd == st.spotlight.hwnd {
                            st.spotlight.apply_cursor();
                            handled = true;
                        } else if hwnd == st.color_picker.hwnd {
                            st.color_picker.apply_cursor();
                            handled = true;
                        } else if hwnd == st.island.hwnd {
                            st.island.apply_cursor();
                            handled = true;
                        } else if hwnd == st.control_center.hwnd {
                            st.control_center.apply_cursor();
                            handled = true;
                        } else if hwnd == st.onboarding.hwnd {
                            st.onboarding.apply_cursor();
                            handled = true;
                        }
                    }
                }
            });
            if handled {
                return LRESULT(1);
            }
        }
        WM_KEYDOWN => {
            let mut consumed = false;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.spotlight.hwnd && st.spotlight.visible {
                            if st.spotlight.on_key_down(wp.0) {
                                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                            consumed = true;
                        } else if wp.0 == 0x1B && hwnd == st.control_center.hwnd && st.control_center.visible {
                            if st.control_center.close_and_revert(&mut st.settings) {
                                apply_settings_side_effect(SettingsSideEffect::SyncAll, st);
                            }
                            consumed = true;
                        } else if wp.0 == 0x1B && hwnd == st.color_picker.hwnd && st.color_picker.visible {
                            if st.color_picker.on_escape() {
                                st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                            consumed = true;
                        }
                    }
                }
            });
            if consumed {
                return LRESULT(0);
            }
        }
        WM_CAPTURECHANGED => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if st.widgets.is_dragging() {
                            if let Some(k) = st.widgets.on_left_up(&mut st.settings) {
                                st.widgets.render_kind(k, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            }
                        }
                        if st.island.is_dragging() && st.island.on_left_up(&mut st.settings) {
                            st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                        }
                        if st.control_center.is_dragging() {
                            let (dirty, eff) = st.control_center.on_left_up(&mut st.settings);
                            if eff != SettingsSideEffect::None {
                                apply_settings_side_effect(eff, st);
                            } else if dirty {
                                st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                            }
                        }
                        if st.onboarding.is_dragging() {
                            st.onboarding.on_left_up();
                        }
                        if st.color_picker.is_dragging() && st.color_picker.on_capture_lost() {
                            st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                        }
                        if st.menubar.is_dragging() {
                            st.menubar.on_left_up(&mut st.settings);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let files = extract_dropped_files(wp.0);
            if !files.is_empty() {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(st) = guard.as_mut() {
                            if hwnd == st.island.hwnd || hwnd == st.dock.hwnd {
                                if !st.island.visible {
                                    st.island.set_visible(true);
                                }
                                if st.island.on_files_dropped(&files, &mut st.settings) > 0 {
                                    st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                                    st.island.ensure_topmost();
                                }
                            }
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            track_leave(hwnd);
            let x = loword(lp.0 as usize) as f32;
            let y = hiword(lp.0 as usize) as f32;
            let mut pending_drag: Option<(HWND, String)> = None;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.dock.hwnd {
                            if st.dock.on_mouse_move(x, y) {
                                st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                            }
                        } else if hwnd == st.menubar.hwnd {
                            if st.menubar.on_mouse_move(x, y, &mut st.settings) {
                                st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                            }
                        } else if hwnd == st.spotlight.hwnd {
                            if st.spotlight.on_mouse_move(x, y) {
                                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                        } else if hwnd == st.color_picker.hwnd {
                            if st.color_picker.on_mouse_move(x, y) {
                                st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                        } else if hwnd == st.island.hwnd {
                            if st.island.on_mouse_move(x, y, &st.media_snap, &st.media, &mut st.settings) {
                                st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                            }
                            if let Some(path) = st.island.take_pending_file_drag() {
                                pending_drag = Some((st.island.hwnd, path));
                            }
                        } else if hwnd == st.control_center.hwnd {
                            let (dirty, eff) = st.control_center.on_mouse_move(x, y, &mut st.settings);
                            if eff != SettingsSideEffect::None {
                                apply_settings_side_effect(eff, st);
                            } else if dirty {
                                st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                            }
                        } else if hwnd == st.onboarding.hwnd {
                            if st.onboarding.on_mouse_move(x, y) {
                                st.onboarding.render(&mut st.gfx, &st.theme);
                            }
                        } else if st.widgets.owns_hwnd(hwnd) {
                            if let Some(k) = st.widgets.on_mouse_move(hwnd, x, y, &st.settings) {
                                st.widgets.render_kind(k, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            }
                        }
                    }
                }
            });
            if let Some((drag_hwnd, drag_path)) = pending_drag {
                let _ = start_file_drag_out(drag_hwnd, &drag_path);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.dock.hwnd && st.dock.on_mouse_leave() {
                            st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                        } else if hwnd == st.menubar.hwnd && st.menubar.on_mouse_leave() {
                            st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                        } else if hwnd == st.spotlight.hwnd && st.spotlight.on_mouse_leave() {
                            st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                        } else if hwnd == st.color_picker.hwnd && st.color_picker.on_mouse_leave() {
                            st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                        } else if hwnd == st.island.hwnd && st.island.on_mouse_leave() {
                            st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                        } else if hwnd == st.control_center.hwnd && st.control_center.on_mouse_leave() {
                            st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                        } else if hwnd == st.onboarding.hwnd && st.onboarding.on_mouse_leave() {
                            st.onboarding.render(&mut st.gfx, &st.theme);
                        } else if st.widgets.owns_hwnd(hwnd) {
                            if let Some(k) = st.widgets.on_mouse_leave(hwnd) {
                                st.widgets.render_kind(k, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = loword(lp.0 as usize) as f32;
            let y = hiword(lp.0 as usize) as f32;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.island.hwnd {
                            if st.island.on_left_down(x, y, &st.media_snap, &st.media, &mut st.settings, &st.open_wins) {
                                st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                            }
                        } else if hwnd == st.menubar.hwnd {
                            if st.menubar.on_left_down(x, y, &mut st.settings) {
                                st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                            }
                        } else if hwnd == st.control_center.hwnd {
                            let (dirty, eff) = st.control_center.on_left_down(x, y, &mut st.settings);
                            if eff != SettingsSideEffect::None {
                                apply_settings_side_effect(eff, st);
                            } else if dirty {
                                st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                            }
                        } else if hwnd == st.onboarding.hwnd {
                            let (dirty, ev) = st.onboarding.on_left_down(x, y, &mut st.settings);
                            match ev {
                                OnboardingEvent::Completed { open_widget_gallery } => {
                                    st.widgets.reset_all_layouts(&mut st.settings);
                                    st.control_center.sync_backup_after_reload(&st.settings);
                                    apply_settings_side_effect(SettingsSideEffect::SyncAll, st);
                                    if open_widget_gallery {
                                        st.control_center.open_tab(SettingsTab::Widgets, &st.settings);
                                        st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                    }
                                }
                                OnboardingEvent::None => {
                                    if dirty {
                                        st.onboarding.render(&mut st.gfx, &st.theme);
                                    }
                                }
                            }
                        } else if hwnd == st.color_picker.hwnd {
                            let (dirty, ev) = st.color_picker.on_left_down(x, y);
                            match ev {
                                ColorPickerEvent::ApplyAccent(rgb) => {
                                    if st.control_center.visible {
                                        st.control_center.apply_external_color(rgb, &mut st.settings);
                                    } else {
                                        st.settings.custom_accent = format_hex(rgb);
                                        st.settings.save();
                                    }
                                    apply_settings_side_effect(SettingsSideEffect::VisualOnly, st);
                                }
                                ColorPickerEvent::None => {
                                    if dirty {
                                        st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                            }
                        } else if st.widgets.owns_hwnd(hwnd) {
                            let (one, all, ext) = st.widgets.on_left_down(
                                hwnd, x, y, &mut st.settings, &st.media_snap, &st.media, &st.weather, &st.open_wins,
                            );
                            if all {
                                st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            } else if let Some(k) = one {
                                st.widgets.render_kind(k, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            }
                            match ext {
                                WidgetExternalEvent::OpenTodoEditor(date_key) => {
                                    st.control_center.open_todo_for_date(date_key, &st.settings);
                                    st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                }
                                WidgetExternalEvent::OpenSpotlight => {
                                    st.spotlight.toggle(SpotlightMode::Search);
                                    if st.spotlight.visible {
                                        st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                                WidgetExternalEvent::RefreshPeripherals => {
                                    st.peripherals.set_enabled(st.settings.peripheral_battery_active());
                                    st.peripherals.refresh_now();
                                }
                                WidgetExternalEvent::None => {}
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = loword(lp.0 as usize) as f32;
            let y = hiword(lp.0 as usize) as f32;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.dock.hwnd {
                            match st.dock.on_left_click(x, y, &st.settings, &st.open_wins) {
                                DockClickEvent::OpenVMenu => {
                                    if st.control_center.toggle(&mut st.settings) {
                                        apply_settings_side_effect(SettingsSideEffect::SyncAll, st);
                                    } else if st.control_center.visible {
                                        st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                    }
                                }
                                DockClickEvent::OpenDockModules => {
                                    st.control_center.open_tab(SettingsTab::DockTaskbar, &st.settings);
                                    st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                }
                                DockClickEvent::OpenSpotlightApps => {
                                    st.spotlight.toggle(SpotlightMode::Apps);
                                    if st.spotlight.visible {
                                        st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                                DockClickEvent::ToggleWidgetLock => {
                                    handle_command(CMD_TOGGLE_WIDGET_LOCK, st);
                                }
                                DockClickEvent::MediaPrev => st.media.prev_track(),
                                DockClickEvent::MediaPlayPause => st.media.toggle_play_pause(),
                                DockClickEvent::MediaNext => st.media.next_track(),
                                DockClickEvent::ToggleIslandMedia => {
                                    st.island.state = if st.island.state == island::IslandState::Expanded {
                                        island::IslandState::Collapsed
                                    } else {
                                        island::IslandState::Expanded
                                    };
                                    st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                                }
                                DockClickEvent::RefreshPeripherals => {
                                    st.peripherals.set_enabled(st.settings.peripheral_battery_active());
                                    st.peripherals.refresh_now();
                                }
                                DockClickEvent::Redraw => {
                                    st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                                }
                                DockClickEvent::QuitApp => {
                                    handle_command(CMD_QUIT, st);
                                }
                                DockClickEvent::None => {}
                            }
                        } else if hwnd == st.menubar.hwnd {
                            let (dirty, ev) = st.menubar.on_left_click(x, y, st.own_pid, &mut st.settings);
                            if dirty {
                                st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                            }
                            match ev {
                                MenuBarEvent::None => {}
                                MenuBarEvent::OpenControlCenter => {
                                    if st.control_center.toggle(&mut st.settings) {
                                        apply_settings_side_effect(SettingsSideEffect::SyncAll, st);
                                    } else if st.control_center.visible {
                                        st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                    }
                                }
                                MenuBarEvent::OpenColorPicker => {
                                    st.color_picker.toggle();
                                    if st.color_picker.visible {
                                        st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                                MenuBarEvent::OpenSpotlightSearch => {
                                    st.spotlight.toggle(SpotlightMode::Search);
                                    if st.spotlight.visible {
                                        st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                                MenuBarEvent::OpenSpotlightApps => {
                                    st.spotlight.toggle(SpotlightMode::Apps);
                                    if st.spotlight.visible {
                                        st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                                    }
                                }
                                MenuBarEvent::ToggleIsland => handle_command(CMD_TOGGLE_ISLAND, st),
                                MenuBarEvent::ToggleDock => handle_command(CMD_TOGGLE_DOCK, st),
                                MenuBarEvent::ToggleWidgets => handle_command(CMD_TOGGLE_WIDGETS, st),
                                MenuBarEvent::ToggleWidgetLock => handle_command(CMD_TOGGLE_WIDGET_LOCK, st),
                                MenuBarEvent::WindowMinimize(h) => minimize_window(h),
                                MenuBarEvent::WindowMaximize(h) => toggle_maximize_window(h),
                                MenuBarEvent::WindowClose(h) => close_window(h),
                                MenuBarEvent::TriggerTrayItem(idx) => {
                                    if let Some(item) = st.menubar.tray_item(idx).cloned() {
                                        trigger_tray_item(&item, &st.open_wins);
                                    }
                                }
                                MenuBarEvent::OpenQuickSettings => {
                                    let qs = TrayAppItem {
                                        name: "Quick Settings".into(),
                                        exe_path: String::new(),
                                        icon_png: Vec::new(),
                                        proc_low: String::new(),
                                        kind: TrayItemKind::QuickSettings,
                                    };
                                    trigger_tray_item(&qs, &st.open_wins);
                                }
                                MenuBarEvent::MediaPrev => st.media.prev_track(),
                                MenuBarEvent::MediaPlayPause => st.media.toggle_play_pause(),
                                MenuBarEvent::MediaNext => st.media.next_track(),
                                MenuBarEvent::RefreshPeripherals => {
                                    st.peripherals.set_enabled(st.settings.peripheral_battery_active());
                                    st.peripherals.refresh_now();
                                }
                                MenuBarEvent::ReloadSettings => handle_command(CMD_RELOAD_SETTINGS, st),
                                MenuBarEvent::QuitApp => handle_command(CMD_QUIT, st),
                            }
                        } else if hwnd == st.spotlight.hwnd {
                            if st.spotlight.on_left_click(x, y) {
                                st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                            }
                        } else if hwnd == st.island.hwnd {
                            if st.island.on_left_up(&mut st.settings) {
                                st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                            }
                        } else if hwnd == st.control_center.hwnd {
                            let (dirty, eff) = st.control_center.on_left_up(&mut st.settings);
                            if eff != SettingsSideEffect::None {
                                apply_settings_side_effect(eff, st);
                            } else if dirty {
                                st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                            }
                        } else if hwnd == st.onboarding.hwnd {
                            st.onboarding.on_left_up();
                        } else if hwnd == st.color_picker.hwnd {
                            st.color_picker.on_left_up();
                        } else if st.widgets.owns_hwnd(hwnd) {
                            if let Some(k) = st.widgets.on_left_up(&mut st.settings) {
                                st.widgets.render_kind(k, &mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wp.0);
            let x = loword(lp.0 as usize) as f32;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if hwnd == st.dock.hwnd && st.dock.on_mouse_wheel(delta) {
                            st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                        } else if hwnd == st.island.hwnd && st.island.on_mouse_wheel(x, delta, &st.media_snap, &st.settings) {
                            st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                        } else if hwnd == st.spotlight.hwnd && st.spotlight.on_mouse_wheel(delta) {
                            st.spotlight.render(&mut st.gfx, &st.settings, &st.theme);
                        } else if hwnd == st.control_center.hwnd && st.control_center.on_mouse_wheel(x, delta) {
                            st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let x = loword(lp.0 as usize) as f32;
            let y = hiword(lp.0 as usize) as f32;
            let tray_hit = APP.with(|cell| {
                cell.try_borrow().ok().and_then(|g| {
                    g.as_ref().and_then(|st| {
                        if hwnd == st.menubar.hwnd {
                            st.menubar.tray_item_at(x, y)
                        } else {
                            None
                        }
                    })
                })
            });
            if let Some(item) = tray_hit {
                open_tray_item_context_menu_safe(item);
                return LRESULT(0);
            }
            let wk = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|st| st.widgets.kind_of(hwnd)))
            });
            if let Some(kind) = wk {
                open_widget_context_menu_safe(kind);
            } else {
                open_context_menu_safe();
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        match wp.0 {
                            TIMER_ANIM => {
                                st.anim_tick = st.anim_tick.wrapping_add(1);
                                let anim = st.settings.ui_animations;
                                let mut dock_mon_changed = false;
                                if st.anim_tick % 2 == 0 {
                                    if st.dock.update_active_monitor(&st.settings) {
                                        dock_mon_changed = true;
                                    } else {
                                        st.dock.update_dodge(&st.settings, st.own_pid);
                                    }
                                    st.menubar.update_dodge(st.own_pid);
                                }
                                st.menubar.step_animation(anim);
                                if st.anim_tick % 8 == 0 && st.settings.auto_hide_fullscreen {
                                    st.snap.fullscreen = is_foreground_fullscreen(st.own_pid);
                                    let cap = st.capture.detect(st.own_pid);
                                    let full_sup = (cap == CaptureMode::Full) || st.snap.fullscreen;
                                    let top_sup = cap == CaptureMode::TopBar;
                                    if full_sup != st.suppressed_full || top_sup != st.suppressed_topbar {
                                        st.suppressed_full = full_sup;
                                        st.suppressed_topbar = top_sup;
                                        st.menubar.set_visible(st.settings.show_menubar && !full_sup && !top_sup);
                                        st.dock.set_visible(st.settings.show_dock && !full_sup);
                                        st.island.set_visible(st.settings.show_island && !full_sup && !top_sup);
                                        st.widgets.sync_visibility(&st.settings, full_sup);
                                    }
                                }
                                if dock_mon_changed || st.dock.step_animation(anim) {
                                    st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                                }
                                if st.color_picker.visible && st.color_picker.tick() {
                                    st.color_picker.render(&mut st.gfx, &st.settings, &st.theme);
                                }
                                let is_playing = st.media_snap.selected.as_ref().map_or(false, |m| m.is_playing);
                                let isl_moved = st.island.step_animation(anim, is_playing);
                                let playing_expanded = st.island.state == island::IslandState::Expanded && is_playing;
                                if isl_moved || (playing_expanded && st.anim_tick % 2 == 0) {
                                    st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                                }
                            }
                            TIMER_FAST => {
                                let cap = st.capture.detect(st.own_pid);
                                if st.settings.auto_hide_fullscreen {
                                    st.snap.fullscreen = is_foreground_fullscreen(st.own_pid);
                                }
                                let full_sup = (cap == CaptureMode::Full) || (st.settings.auto_hide_fullscreen && st.snap.fullscreen);
                                let top_sup = cap == CaptureMode::TopBar;
                                if full_sup != st.suppressed_full || top_sup != st.suppressed_topbar {
                                    st.suppressed_full = full_sup;
                                    st.suppressed_topbar = top_sup;
                                    st.menubar.set_visible(st.settings.show_menubar && !full_sup && !top_sup);
                                    st.dock.set_visible(st.settings.show_dock && !full_sup);
                                    st.island.set_visible(st.settings.show_island && !full_sup && !top_sup);
                                    st.widgets.sync_visibility(&st.settings, full_sup);
                                }
                                let (fg_name, fg_hwnd) = active_foreground_app_info(st.own_pid);
                                if st.menubar.set_active_app(fg_name, fg_hwnd) {
                                    st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                                    st.island.ensure_topmost();
                                }
                                st.media_snap = st.media.snapshot();
                                let dock_media_tick = st.settings.dock_style == "modular"
                                    && st.settings.dock_show_media
                                    && st.media_snap.selected.is_some();
                                if dock_media_tick {
                                    st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                                }
                                if !st.island.is_animating() {
                                    st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                                }
                            }
                            TIMER_SLOW => {
                                st.tick_count += 1;
                                st.snap = st.monitor.capture();
                                st.weather_snap = st.weather.snapshot();
                                let prev_cal_status = st.cal_snap.status.clone();
                                st.cal_snap = st.calendar.snapshot();
                                st.periph_snap = st.peripherals.snapshot();
                                st.open_wins = list_open_taskbar_windows(st.own_pid);
                                st.running_procs = list_running_process_names();
                                if !st.onboarding.visible {
                                    st.taskbar_guard.sync(
                                        st.settings.show_dock,
                                        st.settings.dock_auto_hide_win_taskbar,
                                        st.settings.dock_replace_win_taskbar,
                                    );
                                    st.island.refresh_mixer_if_open();
                                    st.menubar.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.periph_snap);
                                    st.island.ensure_topmost();
                                    st.widgets.sync_visibility(&st.settings, st.suppressed_full);
                                    st.dock.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.open_wins, &st.running_procs);
                                    st.island.render(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap);
                                    st.widgets.render_all(&mut st.gfx, &st.settings, &st.theme, &st.snap, &st.media_snap, &st.weather_snap, &st.periph_snap, &st.cal_snap);
                                    if st.control_center.visible && st.cal_snap.status != prev_cal_status {
                                        st.control_center.render(&mut st.gfx, &st.settings, &st.theme, &st.cal_snap.status);
                                    }
                                }
                                if st.tick_count % 90 == 0 {
                                    trim_working_set();
                                }
                            }
                            _ => {}
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            TaskbarGuard::restore_now();
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn create_overlay_window(cls: &[u16], title: &str, topmost: bool, activatable: bool) -> windows::core::Result<HWND> {
    let hinst = unsafe { GetModuleHandleW(None)? };
    let t = to_wide(title);
    let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
    if !activatable {
        ex |= WS_EX_NOACTIVATE;
    }
    if topmost {
        ex |= WS_EX_TOPMOST;
    }
    unsafe {
        CreateWindowExW(
            ex,
            PCWSTR(cls.as_ptr()),
            PCWSTR(t.as_ptr()),
            WS_POPUP,
            0,
            0,
            100,
            40,
            HWND::default(),
            None,
            hinst,
            None,
        )
    }
}

fn add_tray_icon(hwnd: HWND) {
    let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let hicon = unsafe {
        LoadIconW(hinst, PCWSTR(1 as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    };
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_ICON,
        hIcon: hicon,
        ..Default::default()
    };
    let tip = to_wide("Vesper-RS Desktop Shell");
    for (dst, &src) in nid.szTip.iter_mut().zip(tip.iter()) {
        *dst = src;
    }
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn main() {
    let Some(mutex) = acquire_single_instance() else {
        return;
    };
    let _hi_res_timer = HighResTimerGuard::enable_1ms();

    std::panic::set_hook(Box::new(|_| {
        TaskbarGuard::restore_now();
    }));

    unsafe {
        let _ = OleInitialize(None);
    }

    let cls = to_wide("VesperRSOverlayWnd");
    let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let host_hwnd = create_overlay_window(&cls, "Vesper-RS Host", false, false).expect("host hwnd");
    let dock_hwnd = create_overlay_window(&cls, "Vesper-RS Dock", true, false).expect("dock hwnd");
    let menubar_hwnd = create_overlay_window(&cls, "Vesper-RS MenuBar", true, false).expect("menubar hwnd");
    let island_hwnd = create_overlay_window(&cls, "Vesper-RS Island", true, false).expect("island hwnd");
    enable_file_drop(dock_hwnd);
    enable_file_drop(island_hwnd);
    let spotlight_hwnd = create_overlay_window(&cls, "Vesper-RS Spotlight", true, true).expect("spotlight hwnd");
    let cp_hwnd = create_overlay_window(&cls, "Vesper-RS Color Picker", true, true).expect("color picker hwnd");
    let cc_hwnd = create_overlay_window(&cls, "Vesper-RS Control Center", true, true).expect("control center hwnd");
    let wiz_hwnd = create_overlay_window(&cls, "Vesper-RS Setup Wizard", true, true).expect("wizard hwnd");

    let is_first_run = !config::settings_path().is_file();
    let settings = Settings::load();
    let theme = Theme::from_settings(&settings);
    let gfx = GfxEngine::new().expect("Direct2D init");
    let own_pid = std::process::id();
    let mut monitor = SystemMonitor::new(own_pid);
    let snap = monitor.capture();
    let media = MediaController::start(settings.online_media_enrichment, settings.detect_web_media);
    let media_snap = media.snapshot();
    let weather = WeatherService::start(
        settings.weather_enabled,
        settings.weather_city.clone(),
        settings.weather_lat,
        settings.weather_lon,
    );
    let weather_snap = weather.snapshot();
    let calendar = ExternalCalendarService::start(
        settings.ext_cal_enabled,
        settings.ext_cal_name.clone(),
        settings.ext_cal_source.clone(),
    );
    let cal_snap = calendar.snapshot();
    let peripherals = PeripheralBatteryService::start(settings.peripheral_battery_active());
    let periph_snap = peripherals.snapshot();
    let open_wins = list_open_taskbar_windows(own_pid);
    let running_procs = list_running_process_names();

    let taskbar_guard = TaskbarGuard::init();
    if !is_first_run {
        taskbar_guard.sync(
            settings.show_dock,
            settings.dock_auto_hide_win_taskbar,
            settings.dock_replace_win_taskbar,
        );
    }

    let mut dock = FloatingDock::new(dock_hwnd);
    let mut menubar = TopMenuBar::new(menubar_hwnd, false);
    let mut island = DynamicIsland::new(island_hwnd, &settings);
    let spotlight = SpotlightOverlay::new(spotlight_hwnd);
    let color_picker = ColorPickerOverlay::new(cp_hwnd);
    let mut widgets = WidgetManager::new(&settings, |title| {
        create_overlay_window(&cls, title, settings.widgets_topmost, false).ok()
    });
    let control_center = ControlCenter::new(cc_hwnd);
    let mut onboarding = OnboardingWizard::new(wiz_hwnd);
    if is_first_run {
        menubar.set_appbar_enabled(false);
        menubar.set_visible(false);
        dock.set_visible(false);
        island.set_visible(false);
        widgets.sync_visibility(&settings, true);
        onboarding.open(&settings);
    } else {
        menubar.set_appbar_enabled(settings.show_menubar);
        menubar.set_visible(settings.show_menubar);
        dock.set_visible(settings.show_dock);
        island.set_visible(settings.show_island);
    }

    let mut state = AppState {
        own_pid,
        settings,
        theme,
        gfx,
        dock,
        island,
        menubar,
        spotlight,
        color_picker,
        widgets,
        control_center,
        onboarding,
        monitor,
        media,
        weather,
        calendar,
        peripherals,
        capture: CaptureDetector::new(),
        taskbar_guard,
        snap,
        media_snap,
        weather_snap,
        cal_snap,
        periph_snap,
        open_wins,
        running_procs,
        host_hwnd,
        context_widget: None,
        context_tray_item: None,
        anim_tick: 0,
        tick_count: 0,
        suppressed_full: false,
        suppressed_topbar: false,
    };
    if is_first_run {
        state.onboarding.render(&mut state.gfx, &state.theme);
    } else {
        state.menubar.render(&mut state.gfx, &state.settings, &state.theme, &state.snap, &state.media_snap, &state.periph_snap);
        state.dock.render(&mut state.gfx, &state.settings, &state.theme, &state.snap, &state.media_snap, &state.weather_snap, &state.periph_snap, &state.open_wins, &state.running_procs);
        state.island.render(&mut state.gfx, &state.settings, &state.theme, &state.snap, &state.media_snap);
        state.widgets.render_all(&mut state.gfx, &state.settings, &state.theme, &state.snap, &state.media_snap, &state.weather_snap, &state.periph_snap, &state.cal_snap);
        state.island.ensure_topmost();
    }

    APP.with(|cell| *cell.borrow_mut() = Some(state));
    add_tray_icon(host_hwnd);

    unsafe {
        let _ = RegisterHotKey(host_hwnd, HOTKEY_SPOTLIGHT, MOD_ALT | MOD_NOREPEAT, 0x20);
        SetTimer(host_hwnd, TIMER_ANIM, 10, None);
        SetTimer(host_hwnd, TIMER_FAST, 220, None);
        SetTimer(host_hwnd, TIMER_SLOW, 1200, None);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        let _ = UnregisterHotKey(host_hwnd, HOTKEY_SPOTLIGHT);
    }
    remove_tray_icon(host_hwnd);
    APP.with(|cell| *cell.borrow_mut() = None);
    TaskbarGuard::restore_now();
    unsafe {
        OleUninitialize();
        let _ = CloseHandle(mutex);
    }
}
