import atexit
import ctypes
from ctypes import wintypes
import gc
import os
import subprocess
import sys
import threading

_APP_DIR = os.path.dirname(os.path.abspath(__file__))
if _APP_DIR not in sys.path:
    sys.path.insert(0, _APP_DIR)

from PySide6.QtCore import QAbstractNativeEventFilter, QObject, Qt, QTimer, Signal
from PySide6.QtGui import QAction, QPixmapCache
from PySide6.QtWidgets import QApplication, QMenu, QMessageBox, QSystemTrayIcon

from audio_hub import AudioHubWindow
from calendar_sync import ExternalCalendarService
from clipboard_store import ClipboardShelf
from dynamic_island import DynamicIslandWindow
from floating_dock import AppPickerDialog, ClipboardPopoverWindow, FloatingDockWindow
from glass_widgets import GlassWidgetsWindow
from media_control import SmtcController
from onboarding_tour import OnboardingTourDialog
from quick_search import QuickNotesPopover, QuickSearchWindow
from screen_tools import ScreenColorPickerOverlay, ScreenSnipOverlay
from settings_dialog import VesperSettingsDialog, WeatherLocationDialog
from settings_store import load_settings, save_settings
from system_monitor import SystemMonitor
import theme
from updater import UpdateCheckThread, UpdateDialog, relaunch_vesper
from version import APP_VERSION
from weather_service import WeatherService
from win32_native import (
    MasterVolumeController,
    acquire_single_instance_mutex,
    focus_or_launch_app,
    get_screen_capture_mode,
    get_vesper_autostart_enabled,
    get_windows_taskbar_autohide,
    is_start_menu_open,
    list_open_taskbar_windows,
    prime_uwp_app_index,
    register_alt_space_hotkey,
    release_mutex,
    scan_all_installed_apps,
    set_vesper_autostart_enabled,
    set_windows_taskbar_autohide,
    set_windows_taskbar_hidden,
    trim_process_working_set,
    unregister_alt_space_hotkey,
)


class _MSG(ctypes.Structure):
    _fields_ = [
        ("hwnd", wintypes.HWND),
        ("message", wintypes.UINT),
        ("wParam", wintypes.WPARAM),
        ("lParam", wintypes.LPARAM),
        ("time", wintypes.DWORD),
        ("pt", wintypes.POINT),
    ]


class _HotkeyEventFilter(QAbstractNativeEventFilter):
    WM_HOTKEY = 0x0312
    WM_POWERBROADCAST = 0x0218
    WM_QUERYENDSESSION = 0x0011
    WM_ENDSESSION = 0x0016
    POWER_EVENTS = (0x0007, 0x000A, 0x0012)

    def __init__(self, hotkey_id: int, on_trigger, on_power_event=None, on_session_end=None):
        super().__init__()
        self._id = hotkey_id
        self._cb = on_trigger
        self._on_power_event = on_power_event
        self._on_session_end = on_session_end

    def nativeEventFilter(self, event_type, message):
        if event_type in (b"windows_generic_MSG", b"windows_dispatcher_MSG"):
            msg = ctypes.cast(int(message), ctypes.POINTER(_MSG)).contents
            if msg.message == self.WM_HOTKEY and msg.wParam == self._id:
                self._cb()
                return True, 0
            if msg.message == self.WM_POWERBROADCAST and msg.wParam in self.POWER_EVENTS:
                if self._on_power_event is not None:
                    self._on_power_event(int(msg.wParam))
            if msg.message in (self.WM_QUERYENDSESSION, self.WM_ENDSESSION):
                if self._on_session_end is not None:
                    self._on_session_end()
        return False, 0


class _MediaPushBridge(QObject):
    changed = Signal()


class VesperShell:
    def __init__(self, app: QApplication):
        self._app = app
        self._own_pid = os.getpid()
        self._settings = load_settings()
        self._settings["autostart_enabled"] = get_vesper_autostart_enabled()
        theme.load_bundled_fonts()
        theme.apply_theme_from_settings(self._settings)
        self._app.setWindowIcon(theme.make_vesper_icon(64))
        self._last_weather_sig = (
            self._settings.get("weather_city", ""),
            self._settings.get("weather_lat"),
            self._settings.get("weather_lon"),
        )

        self._monitor = SystemMonitor()
        self._volume = MasterVolumeController()
        self._smtc = SmtcController(self._settings)
        self._media_bridge = _MediaPushBridge()
        self._media_bridge.changed.connect(self._on_media_push, Qt.QueuedConnection)
        self._last_snap = None
        self._clipboard = ClipboardShelf(self._settings)
        self._weather = WeatherService(self._settings)
        self._ext_cal = ExternalCalendarService(self._settings)
        self._last_ext_cal_sig = (
            bool(self._settings.get("ext_cal_enabled", False)),
            str(self._settings.get("ext_cal_source", "")),
        )
        if self._settings.get("ext_cal_enabled", False):
            self._ext_cal.trigger_refresh()
        self._tick_count = 0
        self._fullscreen_suppressed = False
        self._snip_suppressed = False
        self._capture_bar_suppressed = False
        self._last_widget_layout_mode = self._settings.get("widget_layout_mode", "snap")
        self._settings_dlg = None
        self._orig_win_tb_autohide = get_windows_taskbar_autohide()
        self._we_hid_win_tb = False
        self._we_hid_win_tb_hard = False
        atexit.register(self._restore_win_taskbar_if_needed)
        self._app.aboutToQuit.connect(self._restore_win_taskbar_if_needed)

        self._audio_hub = AudioHubWindow(self._volume)
        self._clip_popover = ClipboardPopoverWindow(self._clipboard, self.open_explorer)
        self._notes_popover = QuickNotesPopover(self._settings)
        self._quick_search = QuickSearchWindow(self._settings)
        self._color_picker = ScreenColorPickerOverlay(self._on_color_picked)
        self._screen_snip = ScreenSnipOverlay(self._on_snip_saved)
        self._island = DynamicIslandWindow(
            self._settings,
            self._volume,
            self._smtc,
            self._clipboard,
            self.jump_to_music_player,
            self.toggle_audio_hub,
            self.open_settings,
            self.shutdown,
            on_notify=self._notify_tray,
        )
        self._widgets = GlassWidgetsWindow(
            self._settings,
            smtc_ctrl=self._smtc,
            on_jump_music=self.jump_to_music_player,
            on_open_settings=self.open_settings,
            on_quit=self.shutdown,
            on_pick_weather=self.open_weather_picker,
            on_todo_changed=self._on_todo_changed,
            app_picker_cls=AppPickerDialog,
            on_open_search=self.open_search_with_query,
            on_lock_changed=self._sync_widget_lock_ui,
        )
        self._dock = FloatingDockWindow(
            self._settings,
            self._clipboard,
            self.open_explorer,
            self.toggle_widgets,
            lambda: self._widgets.isVisible(),
            self.toggle_island,
            self.toggle_audio_hub,
            self.toggle_clipboard_popover,
            self.jump_to_music_player,
            self.open_settings,
            self.shutdown,
            on_pick_weather=self.open_weather_picker,
            on_open_search=self.toggle_quick_search,
            on_open_notes=self.toggle_notes_popover,
            on_color_picker=self.start_color_picker,
            on_screen_snip=self.start_screen_snip,
            on_toggle_widget_lock=self.toggle_widget_lock,
            is_popover_active=self._is_dock_popover_active,
        )

        self._power_refresh_timer = QTimer()
        self._power_refresh_timer.setSingleShot(True)
        self._power_refresh_timer.timeout.connect(self._on_power_refresh)

        self._hotkey_filter = _HotkeyEventFilter(
            0x564C,
            self.toggle_quick_search,
            on_power_event=self._handle_power_event,
            on_session_end=self._restore_win_taskbar_if_needed,
        )
        self._app.installNativeEventFilter(self._hotkey_filter)
        self._hotkey_hwnd = int(self._dock.winId())
        register_alt_space_hotkey(self._hotkey_hwnd, 0x564C)

        self._build_tray()

        if self._settings.get("show_island", True):
            self._island.show()
        if self._settings.get("show_widgets", True):
            self._widgets.show()
        if self._settings.get("show_dock", True):
            self._dock.show()

        self._sync_tray_checks()

        self._timer = QTimer()
        self._timer.setInterval(1200)
        self._timer.timeout.connect(self._on_tick)
        self._timer.start()

        self._fast_snip_timer = QTimer()
        self._fast_snip_timer.setInterval(240)
        self._fast_snip_timer.timeout.connect(self._check_snip_overlay)
        self._fast_snip_timer.start()
        self._smtc.set_change_callback(self._media_bridge.changed.emit)

        self._last_todo_notify_sig = None
        self._restart_after_exit = False
        self._update_thread = None
        self._tour_dlg = None
        self._bound_screen = None
        self._screen_sync_timer = QTimer()
        self._screen_sync_timer.setSingleShot(True)
        self._screen_sync_timer.timeout.connect(self._on_screen_metrics_changed)
        self._app.primaryScreenChanged.connect(lambda _scr: self._bind_screen_signals(trigger=True))
        self._bind_screen_signals(trigger=False)

        QTimer.singleShot(120, self._prime_initial_state)
        QTimer.singleShot(350, self._finish_startup_sync)
        QTimer.singleShot(900, self._maybe_start_onboarding_tour)
        QTimer.singleShot(3500, lambda: self._check_todo_deadlines(force=False))
        QTimer.singleShot(4500, self._maybe_check_updates_auto)
        QTimer.singleShot(6000, self._reclaim_memory)

    def _reclaim_memory(self):
        QPixmapCache.clear()
        gc.collect()
        trim_process_working_set()

    def _is_dock_popover_active(self) -> bool:
        return bool(
            self._audio_hub.isVisible()
            or self._clip_popover.isVisible()
            or self._notes_popover.isVisible()
            or self._quick_search.isVisible()
            or (self._settings_dlg is not None and self._settings_dlg.isVisible())
        )

    def _sync_widget_lock_ui(self):
        self._dock.refresh_widget_lock_state()
        self._sync_tray_checks()

    def toggle_widget_lock(self):
        self._widgets.toggle_lock()
        self._sync_widget_lock_ui()

    def _bind_screen_signals(self, trigger: bool = False):
        scr = self._app.primaryScreen()
        if scr is not None and scr is not self._bound_screen:
            if self._bound_screen is not None:
                for sig_name in ("geometryChanged", "availableGeometryChanged", "logicalDotsPerInchChanged"):
                    try:
                        getattr(self._bound_screen, sig_name).disconnect(self._schedule_screen_sync)
                    except Exception:
                        pass
            self._bound_screen = scr
            for sig_name in ("geometryChanged", "availableGeometryChanged", "logicalDotsPerInchChanged"):
                try:
                    getattr(scr, sig_name).connect(self._schedule_screen_sync)
                except Exception:
                    pass
        if trigger:
            self._schedule_screen_sync()

    def _schedule_screen_sync(self, *_args):
        self._screen_sync_timer.start(180)

    def _on_screen_metrics_changed(self):
        try:
            self._island._position_top_center()
            if self._island.isVisible() and not self._island_suppressed():
                self._island.nudge_topmost()
        except Exception:
            pass
        try:
            self._dock.apply_dock_preferences()
            if self._dock.isVisible() and not self._overlays_suppressed():
                self._dock.nudge_topmost()
        except Exception:
            pass
        try:
            self._widgets.ensure_on_screen()
        except Exception:
            pass

    def _finish_startup_sync(self):
        self._sync_win_taskbar_autohide()
        self._on_screen_metrics_changed()

    def _on_todo_changed(self, date_iso: str):
        self._check_todo_deadlines(force=False, only_if_urgent_date=date_iso)

    def _check_todo_deadlines(self, force: bool = False, only_if_urgent_date: str = None):
        if not self._settings.get("todo_notify_enabled", True):
            return
        if self._fullscreen_suppressed and self._settings.get("auto_hide_fullscreen", True):
            return
        summary = self._widgets.get_upcoming_deadline_summary()
        if not summary:
            return
        if only_if_urgent_date and summary["most_urgent_date"] != only_if_urgent_date:
            return
        if only_if_urgent_date and summary["level"] != "urgent":
            return

        from datetime import date
        sig = (date.today().isoformat(), summary["level"], summary["urgent_count"], summary["soon_count"], summary["most_urgent_date"])
        if not force and sig == self._last_todo_notify_sig:
            return
        self._last_todo_notify_sig = sig

        samples = summary.get("samples") or []
        detail = "\n".join(f"- {s}" for s in samples)
        body = f"{summary['banner_text']}\n{detail}" if detail else summary["banner_text"]
        if self._tray and self._tray.isVisible():
            self._tray.showMessage("Pengingat To-Do Vesper", body, QSystemTrayIcon.Information, 6000)

    def _prime_initial_state(self):
        snap = self._monitor.capture()
        self._last_snap = snap
        peak = self._volume.get_audio_peak()
        sessions, active_media = self._smtc.refresh(peak)
        wsnap = self._weather.get_snapshot()
        open_wins = list_open_taskbar_windows(self._own_pid)
        self._island.update_snapshot(snap, sessions, active_media)
        self._widgets.update_snapshot(snap, active_media)
        self._widgets.update_weather(wsnap)
        self._dock.update_snapshot(snap, active_media)
        self._dock.update_weather(wsnap)
        self._dock.update_open_windows(open_wins)
        self._dock.refresh_running_states()

    def _build_tray(self):
        self._tray = QSystemTrayIcon(theme.make_vesper_icon(32), self._app)
        self._tray.setToolTip("Vesper Desktop Shell")

        menu = QMenu()
        self._act_island = QAction("Dynamic Island", checkable=True)
        self._act_island.triggered.connect(self.toggle_island)

        self._act_dock = QAction("Floating Taskbar", checkable=True)
        self._act_dock.triggered.connect(self.toggle_dock)

        self._act_widgets = QAction("Glass Widgets", checkable=True)
        self._act_widgets.triggered.connect(self.toggle_widgets)

        self._act_wlock = QAction("Kunci Posisi Widget", checkable=True)
        self._act_wlock.triggered.connect(self.toggle_widget_lock)

        act_settings = QAction("Tema Studio & Pengaturan...")
        act_settings.triggered.connect(self.open_settings)

        act_clip = QAction("Clipboard Shelf")
        act_clip.triggered.connect(self.toggle_clipboard_popover)

        act_pick = QAction("Quick Color Picker (#HEX)")
        act_pick.triggered.connect(self.start_color_picker)

        act_snip = QAction("Tangkap Layar (Snip)")
        act_snip.triggered.connect(self.start_screen_snip)

        act_audio = QAction("Audio Hub & Volume Mixer")
        act_audio.triggered.connect(self.toggle_audio_hub)

        act_music = QAction("Buka Pemutar Musik Utama")
        act_music.triggered.connect(self.jump_to_music_player)

        act_reset = QAction("Reset Posisi Widgets")
        act_reset.triggered.connect(self._widgets.reset_position)

        act_restore_tb = QAction("Pulihkan Taskbar Windows")
        act_restore_tb.triggered.connect(self.restore_windows_taskbar_manual)

        act_tour = QAction("Tour Pengenalan Vesper")
        act_tour.triggered.connect(self.start_onboarding_tour)

        act_upd = QAction(f"Cek Pembaruan (v{APP_VERSION})...")
        act_upd.triggered.connect(self.check_updates_manual)

        act_exit = QAction("Keluar Vesper")
        act_exit.triggered.connect(self.shutdown)

        menu.addAction(self._act_island)
        menu.addAction(self._act_dock)
        menu.addAction(self._act_widgets)
        menu.addAction(self._act_wlock)
        menu.addSeparator()
        menu.addAction(act_settings)
        menu.addAction(act_clip)
        menu.addAction(act_pick)
        menu.addAction(act_snip)
        menu.addAction(act_audio)
        menu.addAction(act_music)
        menu.addAction(act_reset)
        menu.addAction(act_restore_tb)
        menu.addSeparator()
        menu.addAction(act_tour)
        menu.addAction(act_upd)
        menu.addSeparator()
        menu.addAction(act_exit)

        self._tray.setContextMenu(menu)
        self._tray.activated.connect(self._on_tray_activated)
        self._tray.show()

    def _on_tray_activated(self, reason):
        if reason == QSystemTrayIcon.DoubleClick:
            self.open_settings()

    def _sync_tray_checks(self):
        self._act_island.setChecked(self._settings.get("show_island", True))
        self._act_dock.setChecked(self._settings.get("show_dock", True))
        self._act_widgets.setChecked(self._settings.get("show_widgets", True))
        is_lk = (self._settings.get("widget_layout_mode", "snap") == "locked") or bool(self._settings.get("widgets_locked", False))
        self._act_wlock.setChecked(is_lk)

    def _overlays_suppressed(self) -> bool:
        return self._snip_suppressed or (self._fullscreen_suppressed and self._settings.get("auto_hide_fullscreen", True))

    def _island_suppressed(self) -> bool:
        return self._overlays_suppressed() or self._capture_bar_suppressed

    def _hide_overlays_now(self):
        self._island.hide()
        self._dock.hide()
        self._audio_hub.hide()
        self._clip_popover.hide()
        self._notes_popover.hide()
        self._quick_search.hide()

    def _restore_overlays(self):
        if self._overlays_suppressed():
            return
        if self._settings.get("show_island", True) and not self._capture_bar_suppressed:
            self._island.show()
        if self._settings.get("show_dock", True):
            self._dock.show()
        self._sync_win_taskbar_autohide()

    def _check_snip_overlay(self):
        mode = get_screen_capture_mode(self._own_pid)
        want_full = (mode == "full")
        want_top_bar = (mode == "top_bar")

        if want_full and not self._snip_suppressed:
            self._snip_suppressed = True
            self._capture_bar_suppressed = False
            self._hide_overlays_now()
            return
        if not want_full and self._snip_suppressed:
            self._snip_suppressed = False
            self._capture_bar_suppressed = want_top_bar
            self._restore_overlays()
            if want_top_bar:
                self._island.hide()
            return

        if want_top_bar and not self._capture_bar_suppressed:
            self._capture_bar_suppressed = True
            self._island.hide()
        elif not want_top_bar and self._capture_bar_suppressed:
            self._capture_bar_suppressed = False
            if self._settings.get("show_island", True) and not self._overlays_suppressed():
                self._island.show()

    def _on_media_push(self):
        peak = self._volume.get_audio_peak()
        sessions, active_media = self._smtc.refresh(peak)
        if self._island.isVisible() and not self._island_suppressed():
            self._island.update_media_push(sessions, active_media, peak)
        if self._widgets.isVisible() and self._last_snap is not None:
            self._widgets.update_snapshot(self._last_snap, active_media)

    def _handle_power_event(self, wparam: int):
        if wparam in (0x0007, 0x0012):
            try:
                self._volume.rebind()
            except Exception:
                pass
        if not self._timer.isActive():
            self._timer.start()
        self._power_refresh_timer.start(180)
        QTimer.singleShot(950, self._on_power_refresh)

    def _on_power_refresh(self):
        if not self._timer.isActive():
            self._timer.start()
        self._on_tick()

    def _on_tick(self):
        self._tick_count += 1
        snap = self._monitor.capture()
        self._last_snap = snap
        try:
            peak = self._volume.get_audio_peak()
        except Exception:
            peak = 0.0
        try:
            sessions, active_media = self._smtc.refresh(peak)
        except Exception:
            sessions, active_media = [], None

        if self._settings.get("auto_hide_fullscreen", True):
            if snap.foreground_fullscreen and not self._fullscreen_suppressed:
                self._fullscreen_suppressed = True
                self._hide_overlays_now()
            elif not snap.foreground_fullscreen and self._fullscreen_suppressed:
                self._fullscreen_suppressed = False
                self._restore_overlays()

        if self._we_hid_win_tb_hard and not is_start_menu_open():
            set_windows_taskbar_hidden(True)

        if self._tick_count % 120 == 0:
            self._reclaim_memory()
        if self._tick_count % 3000 == 0:
            self._check_todo_deadlines(force=False)

        try:
            wsnap = self._weather.get_snapshot()
        except Exception:
            wsnap = None

        if self._island.isVisible() and not self._island_suppressed():
            try:
                self._island.update_snapshot(snap, sessions, active_media)
                self._island.nudge_topmost()
            except Exception:
                pass
        if self._widgets.isVisible():
            try:
                self._widgets.update_snapshot(snap, active_media)
                if wsnap is not None:
                    self._widgets.update_weather(wsnap)
                if self._tick_count % 4 == 0:
                    self._widgets.update_external_events(self._ext_cal.get_events_map())
            except Exception:
                pass
        if self._dock.isVisible() and not self._overlays_suppressed():
            try:
                self._dock.update_snapshot(snap, active_media)
                if wsnap is not None:
                    self._dock.update_weather(wsnap)
                self._dock.nudge_topmost()
                if self._tick_count % 2 == 0:
                    self._dock.update_open_windows(list_open_taskbar_windows(self._own_pid))
                if self._tick_count % 3 == 0:
                    self._dock.refresh_running_states()
            except Exception:
                pass

    def open_weather_picker(self):
        dlg = WeatherLocationDialog(str(self._settings.get("weather_city", "")))
        try:
            if dlg.exec() == dlg.DialogCode.Accepted and dlg.selected_location:
                self._settings["weather_city"] = dlg.selected_location["city"]
                self._settings["weather_lat"] = dlg.selected_location["lat"]
                self._settings["weather_lon"] = dlg.selected_location["lon"]
                save_settings(self._settings)
                self._weather.force_refresh()
                self._on_tick()
        finally:
            dlg.deleteLater()
            QTimer.singleShot(200, self._reclaim_memory)

    def open_settings(self):
        if self._settings_dlg is not None and self._settings_dlg.isVisible():
            self._settings_dlg.activateWindow()
            return
        dlg = VesperSettingsDialog(
            self._settings,
            AppPickerDialog,
            self._apply_preferences,
            on_check_updates=self.check_updates_manual,
            on_start_tour=self.start_onboarding_tour,
        )
        self._settings_dlg = dlg
        try:
            dlg.exec()
        finally:
            self._settings_dlg = None
            dlg.deleteLater()
            QTimer.singleShot(250, self._reclaim_memory)

    def _maybe_start_onboarding_tour(self):
        if not self._settings.get("onboarding_done", False):
            self.start_onboarding_tour()

    def start_onboarding_tour(self):
        if self._tour_dlg is not None and self._tour_dlg.isVisible():
            self._tour_dlg.activateWindow()
            return

        def _mark_tour_done():
            if not self._settings.get("onboarding_done", False):
                self._settings["onboarding_done"] = True
                save_settings(self._settings)

        dlg = OnboardingTourDialog(
            on_finish=_mark_tour_done,
            on_open_settings=lambda: QTimer.singleShot(120, self.open_settings),
        )
        self._tour_dlg = dlg
        try:
            dlg.exec()
        finally:
            self._tour_dlg = None
            dlg.deleteLater()

    def _maybe_check_updates_auto(self):
        if not self._settings.get("auto_check_updates", True):
            return
        self._start_update_check(silent=True)

    def check_updates_manual(self):
        self._start_update_check(silent=False)

    def _start_update_check(self, silent: bool = True):
        if self._update_thread is not None and self._update_thread.isRunning():
            return
        worker = UpdateCheckThread(self._app)
        self._update_thread = worker
        worker.finished_check.connect(lambda info, s=silent: self._on_update_checked(info, s))
        worker.finished.connect(worker.deleteLater)
        worker.start()

    def _on_update_checked(self, info: dict, silent: bool):
        self._update_thread = None
        if not info.get("ok"):
            if not silent:
                QMessageBox.information(None, "Pembaruan Vesper", info.get("error") or "Gagal memeriksa pembaruan.")
            return
        if not info.get("has_update"):
            if not silent:
                QMessageBox.information(
                    None,
                    "Pembaruan Vesper",
                    f"Vesper v{APP_VERSION} sudah merupakan versi terbaru.",
                )
            return
        dlg = UpdateDialog(info, _APP_DIR, on_restart_ready=self._restart_after_update)
        try:
            dlg.exec()
        finally:
            dlg.deleteLater()

    def _restart_after_update(self):
        self._restart_after_exit = True
        self.shutdown()

    def _sync_win_taskbar_autohide(self):
        show_dock = bool(self._settings.get("show_dock", True))
        want_replace = show_dock and bool(self._settings.get("dock_replace_win_taskbar", True))
        want_autohide = show_dock and (want_replace or bool(self._settings.get("dock_auto_hide_win_taskbar", True)))

        if want_autohide and not self._we_hid_win_tb:
            if not self._orig_win_tb_autohide:
                if set_windows_taskbar_autohide(True):
                    self._we_hid_win_tb = True
        elif not want_autohide and self._we_hid_win_tb:
            if not self._orig_win_tb_autohide:
                set_windows_taskbar_autohide(False)
            self._we_hid_win_tb = False

        if want_replace:
            if not is_start_menu_open():
                if set_windows_taskbar_hidden(True):
                    self._we_hid_win_tb_hard = True
        elif self._we_hid_win_tb_hard:
            set_windows_taskbar_hidden(False)
            self._we_hid_win_tb_hard = False

    def restore_windows_taskbar_manual(self):
        self._settings["dock_replace_win_taskbar"] = False
        self._settings["dock_auto_hide_win_taskbar"] = False
        save_settings(self._settings)
        set_windows_taskbar_hidden(False)
        self._we_hid_win_tb_hard = False
        set_windows_taskbar_autohide(False)
        self._we_hid_win_tb = False
        self._notify_tray("Vesper Taskbar", "Taskbar bawaan Windows telah dipulihkan.")

    def _restore_win_taskbar_if_needed(self):
        if self._we_hid_win_tb_hard:
            set_windows_taskbar_hidden(False)
            self._we_hid_win_tb_hard = False
        if self._we_hid_win_tb and not self._orig_win_tb_autohide:
            set_windows_taskbar_autohide(False)
            self._we_hid_win_tb = False

    def _apply_preferences(self, live_preview: bool = False):
        theme.apply_theme_from_settings(self._settings)
        vesper_ico = theme.make_vesper_icon(64)
        self._app.setWindowIcon(vesper_ico)
        self._tray.setIcon(theme.make_vesper_icon(32))
        self._audio_hub.apply_theme()
        self._clip_popover.apply_theme()
        self._notes_popover.apply_theme()
        self._quick_search.apply_theme()
        self._island.apply_theme()
        self._island.apply_preferences()
        self._widgets.apply_theme()
        cur_wmode = self._settings.get("widget_layout_mode", "snap")
        if cur_wmode != self._last_widget_layout_mode:
            self._last_widget_layout_mode = cur_wmode
            self._widgets._restore_all_layouts()
        self._widgets.apply_widget_visibility()

        w_sig = (
            self._settings.get("weather_city", ""),
            self._settings.get("weather_lat"),
            self._settings.get("weather_lon"),
        )
        if w_sig != self._last_weather_sig:
            self._last_weather_sig = w_sig
            self._weather.force_refresh()

        ec_sig = (
            bool(self._settings.get("ext_cal_enabled", False)),
            str(self._settings.get("ext_cal_source", "")),
        )
        if not live_preview and ec_sig != self._last_ext_cal_sig:
            self._last_ext_cal_sig = ec_sig
            self._ext_cal.force_refresh()
        self._widgets.update_external_events(self._ext_cal.get_events_map())

        self._dock.apply_theme()
        self._dock.apply_dock_preferences()

        want_island = bool(self._settings.get("show_island", True)) and not self._island_suppressed()
        want_dock = bool(self._settings.get("show_dock", True)) and not self._overlays_suppressed()
        want_widgets = bool(self._settings.get("show_widgets", True))
        if self._island.isVisible() != want_island:
            self._island.setVisible(want_island)
        if self._dock.isVisible() != want_dock:
            self._dock.setVisible(want_dock)
        if self._widgets.isVisible() != want_widgets:
            self._widgets.setVisible(want_widgets)
        self._sync_win_taskbar_autohide()
        self._sync_tray_checks()

        if not self._settings.get("auto_hide_fullscreen", True) and self._fullscreen_suppressed:
            self._fullscreen_suppressed = False
            self._restore_overlays()
        if not live_preview:
            set_vesper_autostart_enabled(bool(self._settings.get("autostart_enabled", False)), _APP_DIR)
            self._on_tick()

    def jump_to_music_player(self):
        path = (self._settings.get("music_player_path") or "").strip()
        name = (self._settings.get("music_player_name") or "").strip()
        if not path and not name:
            self.open_settings()
            return
        if not focus_or_launch_app(path, name):
            QMessageBox.warning(
                None,
                "Vesper Musik",
                f"Aplikasi musik '{name or path}' tidak ditemukan. Pilih ulang di Pengaturan Vesper.",
            )
            self.open_settings()

    def _preload_search_apps(self):
        try:
            self._quick_search.set_apps_cache(scan_all_installed_apps())
        except Exception:
            pass

    def _notify_tray(self, title: str, body: str):
        if self._tray and self._tray.isVisible():
            self._tray.showMessage(title, body, QSystemTrayIcon.Information, 5500)

    def start_color_picker(self):
        self._audio_hub.hide()
        self._clip_popover.hide()
        self._notes_popover.hide()
        self._quick_search.hide()
        QTimer.singleShot(80, self._color_picker.start_capture)

    def start_screen_snip(self):
        self._audio_hub.hide()
        self._clip_popover.hide()
        self._notes_popover.hide()
        self._quick_search.hide()
        QTimer.singleShot(80, self._screen_snip.start_capture)

    def _on_color_picked(self, hex_code: str):
        if not hex_code:
            return
        self._clipboard.add_text(hex_code)
        self._clip_popover.flash_toast(f"Warna {hex_code} disalin")
        self._notify_tray("Vesper Color Picker", f"Warna {hex_code} disalin ke Clipboard & Clipboard Shelf.")

    def _on_snip_saved(self, png_path: str):
        if not png_path:
            return
        self._clipboard.add_file(png_path)
        self._clip_popover.flash_toast("Tangkapan layar disimpan")
        self._clip_popover.popup_above_taskbar()

    def open_search_with_query(self, query: str = ""):
        if self._fullscreen_suppressed and self._settings.get("auto_hide_fullscreen", True):
            return
        self._audio_hub.hide()
        self._clip_popover.hide()
        self._notes_popover.hide()
        self._quick_search.toggle_center(query)

    def toggle_quick_search(self):
        if self._fullscreen_suppressed and self._settings.get("auto_hide_fullscreen", True):
            return
        self._audio_hub.hide()
        self._clip_popover.hide()
        self._notes_popover.hide()
        self._quick_search.toggle_center()

    def toggle_notes_popover(self):
        self._audio_hub.hide()
        self._clip_popover.hide()
        if self._notes_popover.isVisible():
            self._notes_popover.hide()
        else:
            self._notes_popover.popup_above_taskbar()

    def toggle_audio_hub(self):
        self._clip_popover.hide()
        self._notes_popover.hide()
        if self._audio_hub.isVisible():
            self._audio_hub.hide()
        else:
            self._audio_hub.popup_above_taskbar()

    def toggle_clipboard_popover(self):
        self._audio_hub.hide()
        self._notes_popover.hide()
        if self._clip_popover.isVisible():
            self._clip_popover.hide()
        else:
            self._clip_popover.popup_above_taskbar()

    def open_explorer(self, path=None):
        explorer_exe = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "explorer.exe")
        try:
            if path and os.path.isdir(path):
                subprocess.Popen([explorer_exe, os.path.abspath(path)], shell=False)
            elif path and os.path.isfile(path):
                subprocess.Popen([explorer_exe, "/select," + os.path.abspath(path)], shell=False)
            else:
                subprocess.Popen([explorer_exe], shell=False)
        except OSError as exc:
            QMessageBox.critical(None, "Vesper", f"Gagal membuka File Explorer: {exc}")

    def toggle_island(self):
        new_val = not self._settings.get("show_island", True)
        self._settings["show_island"] = new_val
        self._island.show() if new_val else self._island.hide()
        save_settings(self._settings)
        self._sync_tray_checks()

    def toggle_dock(self):
        new_val = not self._settings.get("show_dock", True)
        self._settings["show_dock"] = new_val
        self._dock.show() if new_val else self._dock.hide()
        self._sync_win_taskbar_autohide()
        save_settings(self._settings)
        self._sync_tray_checks()

    def toggle_widgets(self):
        new_val = not self._settings.get("show_widgets", True)
        self._settings["show_widgets"] = new_val
        self._widgets.show() if new_val else self._widgets.hide()
        save_settings(self._settings)
        self._sync_tray_checks()
        self._dock.refresh_running_states()

    def shutdown(self):
        self._smtc.set_change_callback(None)
        self._power_refresh_timer.stop()
        self._screen_sync_timer.stop()
        self._timer.stop()
        self._fast_snip_timer.stop()
        self._restore_win_taskbar_if_needed()
        unregister_alt_space_hotkey(self._hotkey_hwnd, 0x564C)
        self._tray.hide()
        self._audio_hub.close()
        self._clip_popover.close()
        self._notes_popover.close()
        self._quick_search.close()
        self._color_picker.close()
        self._screen_snip.close()
        self._island.close()
        self._dock.close()
        self._widgets.close()
        self._smtc.close()
        self._volume.close()
        self._monitor.close()
        self._app.quit()


def main():
    mutex, is_first = acquire_single_instance_mutex()
    if not is_first:
        sys.exit(0)
    should_relaunch = False
    try:
        try:
            ctypes.WinDLL("shell32.dll", winmode=0x00000800).SetCurrentProcessExplicitAppUserModelID("Vesper.Desktop.Shell")
        except Exception:
            pass
        app = QApplication(sys.argv)
        QPixmapCache.setCacheLimit(2048)
        app.setQuitOnLastWindowClosed(False)
        app.setApplicationName("Vesper")
        app.setApplicationDisplayName("Vesper")
        _shell = VesperShell(app)
        exit_code = app.exec()
        should_relaunch = bool(getattr(_shell, "_restart_after_exit", False))
    finally:
        set_windows_taskbar_hidden(False)
        release_mutex(mutex)
    if should_relaunch:
        try:
            relaunch_vesper(_APP_DIR)
        except Exception:
            pass
    sys.exit(exit_code)


if __name__ == "__main__":
    main()
