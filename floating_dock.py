from datetime import datetime
import os
import shlex
import subprocess
import time
from PySide6.QtCore import QEasingCurve, QFileInfo, QParallelAnimationGroup, QPoint, QPropertyAnimation, QRectF, QSize, Qt, QTimer, QUrl
from PySide6.QtGui import QColor, QCursor, QDesktopServices, QIcon, QPainter, QPen, QPixmap
from PySide6.QtWidgets import (
    QApplication,
    QDialog,
    QFileDialog,
    QFileIconProvider,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMenu,
    QMessageBox,
    QPushButton,
    QScrollArea,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)
from clipboard_store import IMAGE_EXTS
from dynamic_island import DraggableClipButton
from quick_search import animate_slide_up
from security_policy import (
    is_safe_aumid,
    is_safe_local_executable,
    is_safe_web_url,
)
from settings_store import save_settings
import theme
from win32_native import (
    apply_win11_acrylic,
    close_window,
    extract_uwp_icon_pixmap,
    get_windows_taskbar_height,
    hide_from_alt_tab,
    import_custom_icon_image,
    is_foreground_overlapping_rect,
    launch_local_executable,
    list_open_taskbar_windows,
    list_running_process_names,
    load_custom_icon_pixmap,
    minimize_window,
    open_web_url,
    raise_window_topmost,
    resolve_lnk_target,
    resolve_uwp_aumid_for_path,
    scan_all_installed_apps,
    set_window_no_activate,
    toggle_or_focus_window,
)

TASKBAR_WINDOW_H = 56
TASKBAR_PILL_H = 50
MAX_RUNNING_APPS_VISIBLE = 8


class ClipboardPopoverWindow(QWidget):
    def __init__(self, clipboard_shelf, on_open_explorer):
        super().__init__(None)
        self._clipboard = clipboard_shelf
        self._on_open_explorer = on_open_explorer
        self._icon_provider = QFileIconProvider()

        self.setWindowTitle("Vesper Clipboard Shelf")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setAcceptDrops(True)
        self.setFixedSize(366, 390)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self._shell = theme.LiquidGlassFrame(self, alpha_offset=14)
        self._shell.setObjectName("clipShell")
        outer.addWidget(self._shell)

        col = QVBoxLayout(self._shell)
        col.setContentsMargins(14, 13, 14, 13)
        col.setSpacing(8)

        head = QHBoxLayout()
        self._h_icon = QLabel()
        self._h_title = QLabel("Clipboard Shelf")
        self._close_btn = QPushButton()
        self._close_btn.setFixedSize(24, 24)
        self._close_btn.setCursor(Qt.PointingHandCursor)
        self._close_btn.clicked.connect(self.hide)
        head.addWidget(self._h_icon)
        head.addWidget(self._h_title, 1)
        head.addWidget(self._close_btn)
        col.addLayout(head)

        self._toast = QLabel("")
        self._toast.setAlignment(Qt.AlignCenter)
        self._toast.hide()
        col.addWidget(self._toast)
        self._toast_timer = QTimer(self)
        self._toast_timer.setSingleShot(True)
        self._toast_timer.timeout.connect(self._toast.hide)

        actions = QHBoxLayout()
        actions.setSpacing(6)
        self._capture_btn = QPushButton("+ Tangkap Clipboard")
        self._capture_btn.setCursor(Qt.PointingHandCursor)
        self._capture_btn.clicked.connect(self._capture_now)
        self._clear_btn = QPushButton("Bersihkan")
        self._clear_btn.setCursor(Qt.PointingHandCursor)
        self._clear_btn.clicked.connect(self._clipboard.clear_unpinned)
        actions.addWidget(self._capture_btn, 1)
        actions.addWidget(self._clear_btn)
        col.addLayout(actions)

        self._scroll = QScrollArea()
        self._scroll.setWidgetResizable(True)
        self._scroll.setFrameShape(QFrame.NoFrame)
        self._scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._scroll.setStyleSheet("background: transparent; border: none;")
        self._host = QWidget()
        self._host.setStyleSheet("background: transparent;")
        self._list_col = QVBoxLayout(self._host)
        self._list_col.setContentsMargins(0, 2, 0, 2)
        self._list_col.setSpacing(6)
        self._scroll.setWidget(self._host)
        col.addWidget(self._scroll, 1)

        self._dragging_out = False
        self._clipboard.subscribe(self.rebuild)
        self.apply_theme()

    def apply_theme(self):
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        self._shell.update()
        self._h_icon.setPixmap(theme.draw_vector_icon("clipboard", 16, acc))
        self._h_title.setStyleSheet(f"color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 13.5px; font-weight: 700;")
        self._close_btn.setIcon(QIcon(theme.draw_vector_icon("close", 11, theme.t("text_secondary"))))
        self._close_btn.setStyleSheet("QPushButton { background: rgba(255,255,255,14); border: none; border-radius: 12px; } QPushButton:hover { background: rgba(255,255,255,30); }")
        self._toast.setStyleSheet(f"background: {acc}; color: {acc_on}; border-radius: 7px; padding: 4px 8px; font-family: '{theme.FONT_UI}'; font-size: 10.5px; font-weight: 700;")
        self._capture_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 8px; padding: 6px 10px; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 700; }}"
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        self._clear_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,14); color: {theme.t('text_secondary')}; border: 1px solid rgba(255,255,255,22); border-radius: 8px; padding: 6px 10px; font-family: '{theme.FONT_UI}'; font-size: 11px; }}"
            f"QPushButton:hover {{ background: rgba(255,255,255,28); color: {theme.t('text_primary')}; }}"
        )
        self.rebuild()

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow() and not self._dragging_out:
            self.hide()

    def dragEnterEvent(self, event):
        if event.mimeData().hasUrls() or event.mimeData().hasText():
            event.acceptProposedAction()
        else:
            event.ignore()

    def dropEvent(self, event):
        mime = event.mimeData()
        added = 0
        if mime.hasUrls():
            for url in mime.urls()[:6]:
                if url.isLocalFile() and self._clipboard.add_file(url.toLocalFile()):
                    added += 1
        elif mime.hasText() and self._clipboard.add_text(mime.text()):
            added = 1
        if added:
            self.flash_toast(f"{added} item masuk ke Clipboard Shelf")
        event.acceptProposedAction()

    def flash_toast(self, msg: str):
        if not msg:
            return
        self._toast.setText(msg)
        self._toast.show()
        self._toast_timer.start(1800)

    def _capture_now(self):
        msg = self._clipboard.capture_from_system_clipboard()
        self.flash_toast(msg or "Clipboard kosong atau tidak didukung")

    def popup_above_taskbar(self):
        self.rebuild()
        screen = QApplication.primaryScreen()
        if screen:
            full = screen.geometry()
            x = full.x() + (full.width() - self.width()) // 2
            y = full.y() + full.height() - self.height() - 72
            animate_slide_up(self, max(full.x() + 12, x), max(full.y() + 12, y))
        else:
            self.show()
            self.activateWindow()

    def rebuild(self):
        while self._list_col.count():
            item = self._list_col.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        items = self._clipboard.items()
        if not items:
            empty = QLabel("Tarik file/gambar ke Dock atau Dynamic Island, atau klik '+ Tangkap Clipboard'.\nKlik item untuk menyalin kembali (Ctrl+V).")
            empty.setWordWrap(True)
            empty.setAlignment(Qt.AlignCenter)
            empty.setStyleSheet(f"color: {theme.t('text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 11px; padding: 32px 10px;")
            self._list_col.addWidget(empty)
            self._list_col.addStretch(1)
            return

        acc = theme.t("accent")
        for it in items:
            pinned = bool(it.get("pinned"))
            card = QFrame()
            card.setStyleSheet(
                f"QFrame {{ background: rgba(255,255,255,10); border: 1px solid {theme.accent_rgba(120) if pinned else 'rgba(255,255,255,20)'}; border-radius: 10px; }}"
            )
            r = QHBoxLayout(card)
            r.setContentsMargins(9, 6, 9, 6)
            r.setSpacing(8)

            ic = QLabel()
            ic.setFixedSize(26, 26)
            ic.setStyleSheet("border: none; background: transparent;")
            kind = it.get("kind", "text")
            content = it.get("content", "")
            if kind == "image" or (kind == "file" and os.path.splitext(content)[1].lower() in IMAGE_EXTS):
                pix = QPixmap(content)
                ic.setPixmap(pix.scaled(26, 26, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation) if not pix.isNull() else theme.draw_vector_icon("image", 16, acc))
            elif kind == "file":
                ic.setPixmap(self._icon_provider.icon(QFileInfo(content)).pixmap(22, 22))
            else:
                ic.setPixmap(theme.draw_vector_icon("clipboard", 16, acc))

            info_btn = DraggableClipButton(
                it,
                lambda item: self.flash_toast(self._clipboard.copy_item_to_clipboard(item)),
                lambda active: setattr(self, "_dragging_out", active),
            )
            info_btn.setStyleSheet(
                f"QPushButton {{ text-align: left; border: none; background: transparent; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; }}"
                f"QPushButton:hover {{ color: {acc}; }}"
            )

            if kind == "file":
                open_btn = QPushButton()
                open_btn.setFixedSize(22, 22)
                open_btn.setCursor(Qt.PointingHandCursor)
                open_btn.setToolTip("Buka lokasi di File Explorer")
                open_btn.setIcon(QIcon(theme.draw_vector_icon("folder", 12, theme.t("text_secondary"))))
                open_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(255,255,255,22); }")
                open_btn.clicked.connect(lambda checked=False, p=content: self._on_open_explorer(p))
            else:
                open_btn = None

            pin_btn = QPushButton()
            pin_btn.setFixedSize(22, 22)
            pin_btn.setCursor(Qt.PointingHandCursor)
            pin_btn.setToolTip("Sematkan agar tidak terhapus otomatis")
            pin_btn.setIcon(QIcon(theme.draw_vector_icon("pin", 11, acc if pinned else theme.t("text_muted"))))
            pin_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(255,255,255,22); }")
            pin_btn.clicked.connect(lambda checked=False, cid=it["id"]: self._clipboard.toggle_pin(cid))

            del_btn = QPushButton()
            del_btn.setFixedSize(22, 22)
            del_btn.setCursor(Qt.PointingHandCursor)
            del_btn.setToolTip("Hapus item")
            del_btn.setIcon(QIcon(theme.draw_vector_icon("trash", 11, theme.t("text_muted"))))
            del_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(244,63,94,45); }")
            del_btn.clicked.connect(lambda checked=False, cid=it["id"]: self._clipboard.remove_item(cid))

            r.addWidget(ic)
            r.addWidget(info_btn, 1)
            if open_btn is not None:
                r.addWidget(open_btn)
            r.addWidget(pin_btn)
            r.addWidget(del_btn)
            self._list_col.addWidget(card)
        self._list_col.addStretch(1)


class DockToolsPopover(QWidget):
    def __init__(self, dock_window):
        super().__init__(None)
        self._dock = dock_window
        self._last_snap = None
        self._last_weather = None

        self.setWindowTitle("Vesper Quick Tools")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setFixedWidth(346)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self._shell = theme.LiquidGlassFrame(self, alpha_offset=16, surface_role="dock")
        outer.addWidget(self._shell)

        col = QVBoxLayout(self._shell)
        col.setContentsMargins(13, 12, 13, 12)
        col.setSpacing(9)

        head = QHBoxLayout()
        head.setSpacing(6)
        self._title_lbl = QLabel("Quick Tools Vesper")
        self._close_btn = QPushButton()
        self._close_btn.setFixedSize(22, 22)
        self._close_btn.setCursor(Qt.PointingHandCursor)
        self._close_btn.clicked.connect(self.hide)
        head.addWidget(self._title_lbl, 1)
        head.addWidget(self._close_btn)
        col.addLayout(head)

        status_row = QHBoxLayout()
        status_row.setSpacing(6)
        self._weather_btn = QPushButton(" --°")
        self._weather_btn.setFixedHeight(30)
        self._weather_btn.setCursor(Qt.PointingHandCursor)
        self._weather_btn.setToolTip("Klik untuk pilih daerah cuaca")
        self._weather_btn.clicked.connect(lambda: self._run_action(self._dock._on_pick_weather))

        self._sys_btn = QPushButton("CPU 0%  |  RAM 0%")
        self._sys_btn.setFixedHeight(30)
        self._sys_btn.setCursor(Qt.PointingHandCursor)
        self._sys_btn.setToolTip("Klik untuk membuka Task Manager")
        self._sys_btn.clicked.connect(lambda: self._run_action(self._dock._open_task_manager))

        status_row.addWidget(self._weather_btn)
        status_row.addWidget(self._sys_btn, 1)
        col.addLayout(status_row)

        grid = QGridLayout()
        grid.setSpacing(6)
        self._action_btns = {}
        actions = (
            ("search", "Quick Search", "search", lambda: self._dock._on_open_search() if self._dock._on_open_search else None),
            ("notes", "Quick Notes", "notes", lambda: self._dock._on_open_notes() if self._dock._on_open_notes else None),
            ("picker", "Color Picker", "eyedropper", lambda: self._dock._on_color_picker() if self._dock._on_color_picker else None),
            ("snip", "Tangkap Layar", "camera", lambda: self._dock._on_screen_snip() if self._dock._on_screen_snip else None),
            ("clip", "Clipboard (0)", "clipboard", self._dock._on_open_clipboard),
            ("audio", "Audio Hub", "headset", self._dock._on_open_audio_hub),
            ("widgets", "Glass Widgets", "widgets", lambda: (self._dock._on_toggle_widgets(), self._dock.refresh_running_states())),
            ("lock", "Kunci Widget", "unlock", self._dock._handle_toggle_widget_lock),
        )
        for idx, (key, label, icon_kind, cb) in enumerate(actions):
            btn = QPushButton(f"  {label}")
            btn.setFixedHeight(36)
            btn.setCursor(Qt.PointingHandCursor)
            btn.setProperty("iconKind", icon_kind)
            btn.clicked.connect(lambda checked=False, fn=cb: self._run_action(fn))
            self._action_btns[key] = btn
            grid.addWidget(btn, idx // 2, idx % 2)
        col.addLayout(grid)

        foot = QHBoxLayout()
        foot.setSpacing(6)
        self._island_btn = QPushButton("  Dynamic Island")
        self._island_btn.setFixedHeight(30)
        self._island_btn.setCursor(Qt.PointingHandCursor)
        self._island_btn.clicked.connect(lambda: self._run_action(self._dock._on_toggle_island))

        self._settings_btn = QPushButton("  Pengaturan")
        self._settings_btn.setFixedHeight(30)
        self._settings_btn.setCursor(Qt.PointingHandCursor)
        self._settings_btn.clicked.connect(lambda: self._run_action(self._dock._on_open_settings))

        foot.addWidget(self._island_btn, 1)
        foot.addWidget(self._settings_btn, 1)
        col.addLayout(foot)

        self.apply_theme()

    def _run_action(self, cb):
        self.hide()
        if callable(cb):
            QTimer.singleShot(25, cb)

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow():
            self.hide()

    def update_status(self, snap=None, wsnap=None):
        if snap is not None:
            self._last_snap = snap
        if wsnap is not None:
            self._last_weather = wsnap
        if self._last_weather and self._last_weather.ready:
            city_short = (self._last_weather.city or "Cuaca")[:11]
            self._weather_btn.setText(f" {self._last_weather.temp_c:.0f}° {city_short}")
            self._weather_btn.setIcon(QIcon(theme.draw_vector_icon(self._last_weather.icon_kind, 13, theme.role_t("dock", "accent_text"))))
        else:
            self._weather_btn.setText(" Cuaca")
            self._weather_btn.setIcon(QIcon(theme.draw_vector_icon("cloud", 13, theme.role_t("dock", "accent_text"))))
        if self._last_snap is not None:
            s = self._last_snap
            cpu_t = getattr(s, "cpu_temp_c", None)
            gpu_t = getattr(s, "gpu_temp_c", None)
            cpu_txt = f"CPU {s.cpu_percent:.0f}%" + (f" {cpu_t:.0f}°" if cpu_t is not None else "")
            gpu_txt = f"  |  GPU {gpu_t:.0f}°C" if gpu_t is not None else ""
            batt_txt = f"  |  Bat {s.battery_percent}%" if s.has_battery else ""
            self._sys_btn.setText(f"{cpu_txt}{gpu_txt}  |  RAM {s.ram_percent:.0f}%{batt_txt}")

    def refresh_dynamic_labels(self):
        clip_n = len(self._dock._clipboard.items())
        self._action_btns["clip"].setText(f"  Clipboard ({clip_n})")
        w_vis = bool(self._dock._is_widgets_visible())
        self._action_btns["widgets"].setText("  Widgets: Aktif" if w_vis else "  Widgets: Mati")
        mode = self._dock._settings.get("widget_layout_mode", "snap")
        locked = (mode == "locked") or bool(self._dock._settings.get("widgets_locked", False))
        self._action_btns["lock"].setText("  Widget Terkunci" if locked else "  Kunci Widget")
        self._action_btns["lock"].setProperty("iconKind", "lock" if locked else "unlock")
        self.apply_theme()

    def apply_theme(self):
        acc = theme.t("accent")
        acc_txt = theme.role_t("dock", "accent_text")
        tp = theme.role_t("dock", "text_primary")
        ts = theme.role_t("dock", "text_secondary")
        cbg = theme.role_t("dock", "chip_bg")
        chov = theme.role_t("dock", "chip_hover")
        cbdr = theme.role_t("dock", "chip_border")

        self._shell.update()
        self._title_lbl.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 12.5px; font-weight: 700;")
        self._close_btn.setIcon(QIcon(theme.draw_vector_icon("close", 10, ts)))
        self._close_btn.setStyleSheet(f"QPushButton {{ background: {cbg}; border: none; border-radius: 11px; }} QPushButton:hover {{ background: {chov}; }}")

        chip_css = (
            f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 8px; padding: 0 8px; "
            f"color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 10px; font-weight: 600; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(30)}; }}"
        )
        self._weather_btn.setStyleSheet(chip_css)
        self._sys_btn.setStyleSheet(chip_css)

        action_css = (
            f"QPushButton {{ text-align: left; padding: 0 10px; background: {cbg}; border: 1px solid {cbdr}; "
            f"border-radius: 9px; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 600; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(36)}; }}"
        )
        for key, btn in self._action_btns.items():
            ico_kind = btn.property("iconKind") or "bolt"
            ico_col = acc_txt if key in ("audio", "widgets") else (theme.t("warn") if (key == "lock" and ico_kind == "lock") else tp)
            btn.setIcon(QIcon(theme.draw_vector_icon(ico_kind, 14, ico_col)))
            btn.setIconSize(QSize(14, 14))
            btn.setStyleSheet(action_css)

        foot_css = (
            f"QPushButton {{ text-align: center; padding: 0 8px; background: {cbg}; border: 1px solid {cbdr}; "
            f"border-radius: 8px; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: 10.5px; font-weight: 600; }} "
            f"QPushButton:hover {{ border-color: {acc}; color: {tp}; background: {chov}; }}"
        )
        self._island_btn.setIcon(QIcon(theme.draw_vector_icon("swap", 12, acc_txt)))
        self._settings_btn.setIcon(QIcon(theme.draw_vector_icon("settings", 12, ts)))
        self._island_btn.setStyleSheet(foot_css)
        self._settings_btn.setStyleSheet(foot_css)
        self.update_status()

    def popup_above_button(self, anchor_btn: QPushButton = None):
        self.refresh_dynamic_labels()
        self.adjustSize()
        screen = QApplication.primaryScreen()
        if screen:
            full = screen.geometry()
            if anchor_btn is not None and anchor_btn.isVisible():
                g = anchor_btn.mapToGlobal(QPoint(anchor_btn.width() // 2, 0))
                x = g.x() - self.width() // 2
            else:
                x = full.x() + (full.width() - self.width()) // 2
            x = max(full.x() + 12, min(full.x() + full.width() - self.width() - 12, x))
            dock_h = max(56, self._dock.height() + 14)
            y = max(full.y() + 12, full.y() + full.height() - self.height() - dock_h)
            animate_slide_up(self, x, y)
        else:
            self.show()
            self.activateWindow()


class AppPickerDialog(QDialog):
    def __init__(self, parent=None, allow_uwp: bool = True):
        super().__init__(parent)
        self.selected_app = None
        self._icon_provider = QFileIconProvider()
        raw = scan_all_installed_apps()
        self._all_shortcuts = raw if allow_uwp else [a for a in raw if a.get("type") == "exe"]
        self._visible_shortcuts = []

        acc = theme.t("accent")
        acc_on = theme.t("accent_on")

        self.setWindowTitle("Tambah Aplikasi ke Vesper")
        self.setWindowIcon(theme.make_vesper_icon(32))
        self._fit_and_center_above_dock()
        self.setStyleSheet(
            f"QDialog {{ background-color: #0B0D0F; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; }}"
        )

        col = QVBoxLayout(self)
        col.setContentsMargins(16, 16, 16, 14)
        col.setSpacing(10)

        title = QLabel("Tambah Aplikasi atau Link Web ke Vesper")
        title.setStyleSheet(f"color: {theme.t('text_primary')}; font-size: 14.5px; font-weight: 700;")
        col.addWidget(title)

        self._mode = "app"
        self._allow_url = allow_uwp
        if allow_uwp:
            tabs = QHBoxLayout()
            tabs.setSpacing(6)
            self._tab_app_btn = QPushButton("Aplikasi (Desktop & Store)")
            self._tab_url_btn = QPushButton("Link Web (YouTube, dll.)")
            for b, m in ((self._tab_app_btn, "app"), (self._tab_url_btn, "url")):
                b.setCursor(Qt.PointingHandCursor)
                b.clicked.connect(lambda checked=False, mode=m: self._switch_mode(mode))
                tabs.addWidget(b, 1)
            col.addLayout(tabs)

        self._pages = QStackedWidget()

        app_page = QWidget()
        ap_col = QVBoxLayout(app_page)
        ap_col.setContentsMargins(0, 0, 0, 0)
        ap_col.setSpacing(8)
        self._search = QLineEdit()
        self._search.setPlaceholderText("Ketik nama aplikasi (mis. WhatsApp, MusicBee, Brave, Discord)...")
        self._search.setStyleSheet(
            f"QLineEdit {{ background: #14181B; color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,36); border-radius: 10px; padding: 8px 12px; font-size: 12.5px; }} "
            f"QLineEdit:focus {{ border-color: {acc}; }}"
        )
        self._search.textChanged.connect(self._render)
        ap_col.addWidget(self._search)

        self._list = QListWidget()
        self._list.setIconSize(QSize(26, 26))
        self._list.setStyleSheet(
            f"QListWidget {{ background: #101316; border: 1px solid rgba(255,255,255,24); border-radius: 11px; padding: 6px; color: {theme.t('text_primary')}; font-size: 12.5px; outline: none; }} "
            f"QListWidget::item {{ padding: 7px 9px; border-radius: 8px; }} "
            f"QListWidget::item:hover {{ background: rgba(255,255,255,18); }} "
            f"QListWidget::item:selected {{ background: {theme.accent_rgba(62)}; color: #FFFFFF; }}"
        )
        self._list.itemDoubleClicked.connect(self._accept_selected)
        ap_col.addWidget(self._list, 1)
        self._pages.addWidget(app_page)

        url_page = QWidget()
        up_col = QVBoxLayout(url_page)
        up_col.setContentsMargins(0, 4, 0, 0)
        up_col.setSpacing(10)
        up_hint = QLabel("Tambahkan shortcut situs web agar langsung terbuka di browser utama Anda.")
        up_hint.setWordWrap(True)
        up_hint.setStyleSheet(f"color: {theme.t('text_secondary')}; font-size: 11.5px;")
        up_col.addWidget(up_hint)

        quick_grid = QGridLayout()
        quick_grid.setSpacing(6)
        presets = (
            ("YouTube", "https://www.youtube.com"),
            ("YouTube Music", "https://music.youtube.com"),
            ("Spotify Web", "https://open.spotify.com"),
            ("WhatsApp Web", "https://web.whatsapp.com"),
            ("ChatGPT", "https://chatgpt.com"),
            ("GitHub", "https://github.com"),
        )
        for idx, (pname, purl) in enumerate(presets):
            pb = QPushButton(pname)
            pb.setCursor(Qt.PointingHandCursor)
            pb.setStyleSheet(
                f"QPushButton {{ background: rgba(255,255,255,14); color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,28); border-radius: 9px; padding: 8px; font-size: 11.5px; font-weight: 600; }} "
                f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(32)}; }}"
            )
            pb.clicked.connect(lambda checked=False, n=pname, u=purl: (self._url_name.setText(n), self._url_input.setText(u)))
            quick_grid.addWidget(pb, idx // 3, idx % 3)
        up_col.addLayout(quick_grid)

        self._url_icon_path = ""
        self._url_name = QLineEdit()
        self._url_name.setPlaceholderText("Nama shortcut (mis. YouTube)")
        self._url_name.setStyleSheet(self._search.styleSheet())
        self._url_input = QLineEdit()
        self._url_input.setPlaceholderText("Alamat link (mis. https://www.youtube.com)")
        self._url_input.setStyleSheet(self._search.styleSheet())
        self._url_err = QLabel("")
        self._url_err.setStyleSheet(f"color: {theme.t('danger')}; font-size: 11px;")
        self._url_err.hide()
        up_col.addWidget(QLabel("Nama Shortcut:"))
        up_col.addWidget(self._url_name)
        up_col.addWidget(QLabel("URL / Link:"))
        up_col.addWidget(self._url_input)

        ico_row = QHBoxLayout()
        ico_row.setSpacing(8)
        self._url_icon_prev = QLabel()
        self._url_icon_prev.setFixedSize(34, 34)
        self._url_icon_prev.setAlignment(Qt.AlignCenter)
        self._url_icon_prev.setStyleSheet("background: rgba(255,255,255,12); border: 1px solid rgba(255,255,255,26); border-radius: 9px;")
        self._url_icon_prev.setPixmap(theme.draw_vector_icon("globe", 18, acc))

        pick_ico_btn = QPushButton("Pilih Gambar Ikon...")
        pick_ico_btn.setCursor(Qt.PointingHandCursor)
        pick_ico_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,14); color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,28); border-radius: 8px; padding: 6px 11px; font-size: 11.5px; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(28)}; }}"
        )
        pick_ico_btn.clicked.connect(self._pick_url_icon)

        reset_ico_btn = QPushButton("Otomatis")
        reset_ico_btn.setCursor(Qt.PointingHandCursor)
        reset_ico_btn.setStyleSheet(pick_ico_btn.styleSheet())
        reset_ico_btn.clicked.connect(self._clear_url_icon)

        ico_row.addWidget(self._url_icon_prev)
        ico_row.addWidget(pick_ico_btn, 1)
        ico_row.addWidget(reset_ico_btn)
        up_col.addWidget(QLabel("Gambar Ikon (Opsional):"))
        up_col.addLayout(ico_row)
        up_col.addWidget(self._url_err)
        up_col.addStretch(1)
        self._pages.addWidget(url_page)

        col.addWidget(self._pages, 1)

        footer = QHBoxLayout()
        footer.setSpacing(8)
        browse_btn = QPushButton("Pilih Manual (.exe / .lnk)...")
        browse_btn.setCursor(Qt.PointingHandCursor)
        browse_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,18); color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,30); border-radius: 9px; padding: 7px 12px; font-size: 12px; }} "
            "QPushButton:hover { background: rgba(255,255,255,32); }"
        )
        browse_btn.clicked.connect(self._browse_manual)

        cancel_btn = QPushButton("Batal")
        cancel_btn.setCursor(Qt.PointingHandCursor)
        cancel_btn.setStyleSheet(browse_btn.styleSheet())
        cancel_btn.clicked.connect(self.reject)

        add_btn = QPushButton("Pilih")
        add_btn.setCursor(Qt.PointingHandCursor)
        add_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 9px; padding: 7px 15px; font-size: 12px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        add_btn.clicked.connect(self._accept_selected)

        footer.addWidget(browse_btn)
        footer.addStretch(1)
        footer.addWidget(cancel_btn)
        footer.addWidget(add_btn)
        col.addLayout(footer)

        self._render()
        if self._allow_url:
            self._switch_mode("app")
        self._search.setFocus()

    def _switch_mode(self, mode: str):
        self._mode = mode
        self._pages.setCurrentIndex(0 if mode == "app" else 1)
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        for b, m in ((self._tab_app_btn, "app"), (self._tab_url_btn, "url")):
            active = (m == mode)
            b.setStyleSheet(
                f"QPushButton {{ background: {acc if active else 'rgba(255,255,255,12)'}; color: {acc_on if active else theme.t('text_secondary')}; "
                f"border: none; border-radius: 8px; padding: 6px 10px; font-size: 11.5px; font-weight: 700; }}"
            )
        if mode == "url":
            self._url_name.setFocus()
        else:
            self._search.setFocus()

    def showEvent(self, event):
        super().showEvent(event)
        apply_win11_acrylic(int(self.winId()))

    def _render(self):
        q = self._search.text().strip().lower()
        self._list.clear()
        self._visible_shortcuts = []
        for item in self._all_shortcuts:
            name = item["name"]
            if q and q not in name.lower() and q not in os.path.basename(item.get("path", "")).lower():
                continue
            self._visible_shortcuts.append(item)
            if item.get("type") == "uwp":
                pix = extract_uwp_icon_pixmap(item.get("aumid", ""), 48)
                icon = QIcon(pix) if pix is not None else QIcon(theme.draw_vector_icon("external", 18, theme.t("accent")))
                label = f"{name}  [Store]"
                tip = item.get("aumid", "")
            else:
                icon = self._icon_provider.icon(QFileInfo(item["path"]))
                label = name
                tip = item["path"]
            lw_item = QListWidgetItem(icon, label)
            lw_item.setToolTip(tip)
            self._list.addItem(lw_item)

    def _pick_url_icon(self):
        path, _ = QFileDialog.getOpenFileName(
            self,
            "Pilih Gambar Ikon Shortcut",
            os.path.join(os.path.expanduser("~"), "Downloads"),
            "Gambar (*.png *.jpg *.jpeg *.webp *.ico *.bmp)",
        )
        if not path:
            return
        cached = import_custom_icon_image(path)
        if not cached:
            self._url_err.setText("File gambar tidak valid atau lebih dari 5 MB.")
            self._url_err.show()
            return
        self._url_err.hide()
        self._url_icon_path = cached
        pix = load_custom_icon_pixmap(cached, 26)
        if pix is not None:
            self._url_icon_prev.setPixmap(pix)

    def _clear_url_icon(self):
        self._url_icon_path = ""
        self._url_icon_prev.setPixmap(theme.draw_vector_icon("globe", 18, theme.t("accent")))

    def _accept_selected(self):
        if self._mode == "url":
            ok, safe_url = is_safe_web_url(self._url_input.text())
            if not ok:
                self._url_err.setText("Masukkan URL web yang valid (mis. https://www.youtube.com).")
                self._url_err.show()
                return
            name = (self._url_name.text() or "").strip() or safe_url.split("://", 1)[-1].split("/", 1)[0]
            self.selected_app = {"name": name[:48], "path": "", "aumid": "", "url": safe_url, "icon_path": self._url_icon_path, "type": "url"}
            self.accept()
            return
        row = self._list.currentRow()
        if 0 <= row < len(self._visible_shortcuts):
            chosen = dict(self._visible_shortcuts[row])
            chosen.setdefault("icon_path", "")
            chosen.setdefault("url", "")
            self.selected_app = chosen
            self.accept()

    def _browse_manual(self):
        path, _ = QFileDialog.getOpenFileName(
            self,
            "Pilih Aplikasi (.exe) atau Shortcut (.lnk)",
            os.path.join(os.path.expanduser("~"), "Desktop"),
            "Aplikasi & Shortcut (*.exe *.lnk)",
        )
        if not path:
            return
        ext = os.path.splitext(path)[1].lower()
        name = os.path.splitext(os.path.basename(path))[0]
        target = resolve_lnk_target(path) if ext == ".lnk" else path
        ok, safe_exe = is_safe_local_executable(target)
        if not ok:
            QMessageBox.warning(self, "Vesper Security", "Target harus berupa file .exe lokal yang valid.")
            return
        self.selected_app = {"name": name, "path": safe_exe, "aumid": "", "icon_path": "", "type": "exe"}
        self.accept()

    def _fit_and_center_above_dock(self):
        screen = QApplication.primaryScreen()
        top_reserve = 56
        bottom_reserve = 108
        if screen:
            avail = screen.availableGeometry()
            w = min(478, max(380, avail.width() - 36))
            max_h = max(360, avail.height() - top_reserve - bottom_reserve)
            h = min(520, max_h)
            self.setFixedSize(w, h)
            x = avail.x() + max(12, (avail.width() - w) // 2)
            safe_h = max(h, avail.height() - top_reserve - bottom_reserve)
            y = avail.y() + top_reserve + max(0, (safe_h - h) // 2)
            max_y = avail.y() + avail.height() - bottom_reserve - h
            y = max(avail.y() + 18, min(y, max_y))
            self.move(x, y)
        else:
            self.setFixedSize(478, 520)

    def showEvent(self, event):
        super().showEvent(event)
        self._fit_and_center_above_dock()
        QTimer.singleShot(0, self._fit_and_center_above_dock)


class TelemetryPill(QFrame):
    def __init__(self, label: str, on_click=None):
        super().__init__()
        self._on_click = on_click
        self._last_pct = 0.0
        self._compact = False
        self.setFixedSize(68, 34)
        self.setCursor(Qt.PointingHandCursor)

        col = QVBoxLayout(self)
        col.setContentsMargins(6, 4, 6, 4)
        col.setSpacing(3)
        self._col = col

        top = QHBoxLayout()
        top.setContentsMargins(0, 0, 0, 0)
        top.setSpacing(2)

        self._lbl = QLabel(label)
        self._val = QLabel("0%")
        self._val.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        top.addWidget(self._lbl)
        top.addWidget(self._val, 1)
        col.addLayout(top)

        track = QFrame()
        track.setFixedHeight(3)
        track.setStyleSheet("border: none; background: rgba(255,255,255,30); border-radius: 1px;")
        self._fill = QFrame(track)
        self._fill.setGeometry(0, 0, 4, 3)
        col.addWidget(track)
        self.apply_theme()

    def set_compact(self, compact: bool):
        compact = bool(compact)
        if compact == self._compact:
            return
        self._compact = compact
        self.setFixedSize(56 if compact else 68, 34)
        self._col.setContentsMargins(4 if compact else 6, 4, 4 if compact else 6, 4)
        self.apply_theme()

    def apply_theme(self):
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        tp = theme.role_t("dock", "text_primary")
        ts = theme.role_t("dock", "text_secondary")
        self.setStyleSheet(
            f"QFrame {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px; }} "
            f"QFrame:hover {{ background: {theme.accent_rgba(28)}; border-color: {theme.accent_rgba(135)}; }}"
        )
        lbl_px = "7.5px" if self._compact else "8.5px"
        val_px = "9px" if self._compact else "10px"
        self._lbl.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {lbl_px}; font-weight: 700;")
        self._val.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: {val_px}; font-weight: 700;")
        self.set_metric(self._last_pct)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self._on_click:
            self._on_click()

    def set_metric(self, percent: float, tooltip: str = ""):
        pct = max(0.0, min(100.0, percent))
        self._last_pct = pct
        self._val.setText(f"{pct:.0f}%")
        color = theme.t("danger") if pct >= 85 else (theme.t("warn") if pct >= 65 else theme.t("accent"))
        track_span = float(max(24, self.width() - (10 if self._compact else 14)))
        self._fill.setFixedWidth(max(2, int(round(track_span * pct / 100.0))))
        self._fill.setStyleSheet(f"border: none; background: {color}; border-radius: 1px;")
        if tooltip:
            self.setToolTip(tooltip)


class MiniRingTile(QPushButton):
    def __init__(self, on_click):
        super().__init__()
        self._percent = 100.0
        self._color = QColor(theme.t("accent"))
        self.setFixedSize(34, 34)
        self.setCursor(Qt.PointingHandCursor)
        self.setToolTip("Status Baterai / Daya")
        self.clicked.connect(on_click)
        self.apply_theme()

    def apply_theme(self):
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        self.setStyleSheet(
            f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px; }} "
            f"QPushButton:hover {{ background: {theme.accent_rgba(30)}; border-color: {theme.accent_rgba(140)}; }}"
        )
        self.update()

    def set_value(self, percent: float, color_hex: str):
        self._percent = max(0.0, min(100.0, percent))
        self._color = QColor(color_hex)
        self.update()

    def paintEvent(self, event):
        super().paintEvent(event)
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        rect = QRectF(5.5, 5.5, 23.0, 23.0)
        p.setPen(QPen(QColor(*theme.role_t("dock", "track_rgba")), 2.5))
        p.drawEllipse(rect)

        p.setPen(QPen(self._color, 2.5, Qt.SolidLine, Qt.RoundCap))
        span = int(-round((self._percent / 100.0) * 360.0 * 16.0))
        p.drawArc(rect, 90 * 16, span)

        p.setPen(QColor(theme.role_t("dock", "text_primary")))
        font = p.font()
        font.setFamily(theme.FONT_MONO)
        font.setPointSize(7)
        font.setBold(True)
        p.setFont(font)
        p.drawText(rect, Qt.AlignCenter, f"{self._percent:.0f}")
        p.end()


class SleekClockPill(QPushButton):
    def __init__(self, on_click):
        super().__init__()
        self._compact = False
        self.setFixedSize(114, 34)
        self.setCursor(Qt.PointingHandCursor)
        self.setToolTip("Jam & Tanggal (klik: Pengaturan & Tema Vesper)")
        self.clicked.connect(on_click)
        self.apply_theme()

    def set_compact(self, compact: bool):
        compact = bool(compact)
        if compact == self._compact:
            return
        self._compact = compact
        self.setFixedSize(96 if compact else 114, 34)
        self.update()

    def apply_theme(self):
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        self.setStyleSheet(
            f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px; }} "
            f"QPushButton:hover {{ background: {theme.accent_rgba(28)}; border-color: {theme.accent_rgba(135)}; }}"
        )
        self.update()

    def paintEvent(self, event):
        super().paintEvent(event)
        now = datetime.now()
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)

        compact = self._compact
        p.setPen(QColor(theme.role_t("dock", "text_primary")))
        f_time = p.font()
        f_time.setFamily(theme.FONT_MONO)
        f_time.setPointSize(9 if compact else 10.5)
        f_time.setBold(True)
        p.setFont(f_time)
        p.drawText(QRectF(4, 0, 46 if compact else 56, 34), Qt.AlignCenter, now.strftime("%H:%M"))

        div_x = 52 if compact else 63
        p.setPen(QPen(QColor(*theme.role_t("dock", "divider_rgba")), 1.0))
        p.drawLine(div_x, 8, div_x, 26)

        date_x = 54 if compact else 66
        date_w = 39 if compact else 44
        p.setPen(QColor(theme.role_t("dock", "accent_text")))
        f_day = p.font()
        f_day.setFamily(theme.FONT_UI)
        f_day.setPointSize(6.5 if compact else 7)
        f_day.setBold(True)
        p.setFont(f_day)
        p.drawText(QRectF(date_x, 4, date_w, 13), Qt.AlignCenter, now.strftime("%a").upper())

        p.setPen(QColor(theme.role_t("dock", "text_secondary")))
        f_date = p.font()
        f_date.setFamily(theme.FONT_UI)
        f_date.setPointSize(6.5 if compact else 7)
        p.setFont(f_date)
        p.drawText(QRectF(date_x, 17, date_w, 13), Qt.AlignCenter, now.strftime("%d %b"))
        p.end()


class MagnifyTileButton(QPushButton):
    def __init__(self, base_icon_sz: int, settings: dict):
        super().__init__()
        self._base_sz = base_icon_sz
        self._settings = settings

    def enterEvent(self, event):
        super().enterEvent(event)
        if self._settings.get("dock_magnify", True):
            hi = min(30, self._base_sz + 5)
            self.setIconSize(QSize(hi, hi))

    def leaveEvent(self, event):
        super().leaveEvent(event)
        self.setIconSize(QSize(self._base_sz, self._base_sz))


class FloatingDockWindow(QWidget):
    def __init__(
        self,
        settings: dict,
        clipboard_shelf,
        on_open_explorer,
        on_toggle_widgets,
        is_widgets_visible,
        on_toggle_island,
        on_open_audio_hub,
        on_open_clipboard,
        on_jump_music,
        on_open_settings,
        on_quit,
        on_pick_weather=None,
        on_open_search=None,
        on_open_notes=None,
        on_color_picker=None,
        on_screen_snip=None,
        on_toggle_widget_lock=None,
        is_popover_active=None,
    ):
        super().__init__(None)
        self._settings = settings
        self._clipboard = clipboard_shelf
        self._on_open_explorer = on_open_explorer
        self._on_toggle_widgets = on_toggle_widgets
        self._is_widgets_visible = is_widgets_visible
        self._on_toggle_island = on_toggle_island
        self._on_open_audio_hub = on_open_audio_hub
        self._on_open_clipboard = on_open_clipboard
        self._on_jump_music = on_jump_music
        self._on_open_settings = on_open_settings
        self._on_quit = on_quit
        self._on_pick_weather = on_pick_weather or on_open_settings
        self._on_open_search = on_open_search
        self._on_open_notes = on_open_notes
        self._on_color_picker = on_color_picker
        self._on_screen_snip = on_screen_snip
        self._on_toggle_widget_lock = on_toggle_widget_lock
        self._is_popover_active = is_popover_active
        self._own_pid = os.getpid()
        self._dodged = False
        self._dodge_revealed_at = 0.0
        self._drop_hover = False
        self._menu_open = False
        self._shown_pos = QPoint(0, 0)
        self._hidden_pos = QPoint(0, 0)
        self._dodge_anim = None
        self._density_tier = "full"
        self._max_running_visible = MAX_RUNNING_APPS_VISIBLE
        self._icon_provider = QFileIconProvider()
        self._running_ticks = []
        self._widgets_tick = None
        self._last_open_sig = None
        self._open_windows = []

        self.setWindowTitle("Vesper Floating Taskbar")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool | Qt.WindowDoesNotAcceptFocus)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setAcceptDrops(True)
        self.setFixedHeight(TASKBAR_WINDOW_H)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self._outer_layout = outer

        self._pill = theme.LiquidGlassFrame(self, alpha_offset=10, surface_role="dock")
        self._pill.setObjectName("dockPill")
        self._pill.setFixedHeight(TASKBAR_PILL_H)

        bar = QHBoxLayout(self._pill)
        bar.setContentsMargins(10, 2, 10, 2)
        bar.setSpacing(10)
        self._bar_layout = bar

        self._left_pill = theme.LiquidGlassFrame(self._pill, alpha_offset=10, surface_role="dock")
        lp_lay = QHBoxLayout(self._left_pill)
        lp_lay.setContentsMargins(8, 3, 8, 3)
        lp_lay.addWidget(self._build_left_zone())
        self._left_pill_layout = lp_lay

        self._center_pill = theme.LiquidGlassFrame(self._pill, alpha_offset=12, surface_role="dock")
        cp_lay = QHBoxLayout(self._center_pill)
        cp_lay.setContentsMargins(9, 2, 9, 2)
        cp_lay.setSpacing(5)
        self._center_pill_layout = cp_lay

        self._capsule_brand_btn = self._make_styled_tile(
            theme.make_vesper_icon(34),
            "Pengaturan Vesper, Tema & Pilihan Widget",
            "background: transparent; border: none; border-radius: 9px;",
            self._on_open_settings,
            icon_size=34,
            btn_size=34,
        )
        self._capsule_brand_wrap = self._wrap_with_tick(self._capsule_brand_btn, None)
        self._capsule_brand_wrap.hide()
        self._capsule_lock_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("unlock", 14, theme.t("text_primary"))),
            "Kunci / Buka Kunci Posisi Widget",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            self._handle_toggle_widget_lock,
            icon_size=14,
            btn_size=34,
        )
        self._capsule_lock_wrap = self._wrap_with_tick(self._capsule_lock_btn, None)
        self._capsule_lock_wrap.hide()
        self._capsule_left_sep = self._make_separator()
        self._capsule_left_sep.hide()

        self._pinned_row_widget = QWidget()
        self._center_row = QHBoxLayout(self._pinned_row_widget)
        self._center_row.setContentsMargins(0, 0, 0, 0)
        self._center_row.setSpacing(5)

        self._running_sep = self._make_separator()
        self._running_sep.hide()

        self._running_toggle_btn = QPushButton("0")
        self._running_toggle_btn.setFixedHeight(34)
        self._running_toggle_btn.setCursor(Qt.PointingHandCursor)
        self._running_toggle_btn.setToolTip("Sembunyikan / Tampilkan aplikasi yang sedang terbuka")
        self._running_toggle_btn.clicked.connect(self._toggle_running_drawer)
        self._running_toggle_btn.hide()

        self._running_host = QWidget()
        self._running_row = QHBoxLayout(self._running_host)
        self._running_row.setContentsMargins(0, 0, 0, 0)
        self._running_row.setSpacing(5)

        self._capsule_right_sep = self._make_separator()
        self._capsule_right_sep.hide()
        self._capsule_tools_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("bolt", 15, theme.t("accent"))),
            "Quick Tools Vesper (Search, Notes, Color Picker, Snip, Clipboard, Audio, Widgets & Sistem)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._toggle_tools_popover(self._capsule_tools_btn),
            icon_size=15,
            btn_size=34,
        )
        self._capsule_tools_wrap = self._wrap_with_tick(self._capsule_tools_btn, None)
        self._capsule_tools_wrap.hide()
        self._capsule_quit_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("power", 14, theme.t("danger"))),
            "Keluar Vesper",
            "background: rgba(244,63,94,24); border: 1px solid rgba(244,63,94,68); border-radius: 9px;",
            self._on_quit,
            icon_size=14,
            btn_size=34,
        )
        self._capsule_quit_wrap = self._wrap_with_tick(self._capsule_quit_btn, None)
        self._capsule_quit_wrap.hide()

        cp_lay.addWidget(self._capsule_brand_wrap)
        cp_lay.addWidget(self._capsule_lock_wrap)
        cp_lay.addWidget(self._capsule_left_sep)
        cp_lay.addWidget(self._pinned_row_widget)
        cp_lay.addWidget(self._running_sep)
        cp_lay.addWidget(self._running_toggle_btn)
        cp_lay.addWidget(self._running_host)
        cp_lay.addWidget(self._capsule_right_sep)
        cp_lay.addWidget(self._capsule_tools_wrap)
        cp_lay.addWidget(self._capsule_quit_wrap)

        self._right_pill = theme.LiquidGlassFrame(self._pill, alpha_offset=10, surface_role="dock")
        rp_lay = QHBoxLayout(self._right_pill)
        rp_lay.setContentsMargins(8, 3, 8, 3)
        rp_lay.addWidget(self._build_right_zone())
        self._right_pill_layout = rp_lay

        bar.addWidget(self._left_pill, 0, Qt.AlignVCenter)
        bar.addStretch(1)
        bar.addWidget(self._center_pill, 0, Qt.AlignVCenter)
        bar.addStretch(1)
        bar.addWidget(self._right_pill, 0, Qt.AlignVCenter)

        outer.addWidget(self._pill)
        self._tools_popover = DockToolsPopover(self)
        self._clipboard.subscribe(self._refresh_clipboard_badge)
        self._dodge_timer = QTimer(self)
        self._dodge_timer.setInterval(180)
        self._dodge_timer.timeout.connect(self._update_dodge_state)
        self._dodge_timer.start()
        self.apply_theme(rebuild=False)
        self.apply_dock_preferences()

    def _open_task_manager(self):
        taskmgr = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "Taskmgr.exe")
        if os.path.isfile(taskmgr):
            try:
                subprocess.Popen([taskmgr], shell=False)
            except OSError:
                pass

    def _build_left_zone(self) -> QWidget:
        box = QWidget()
        box.setFixedHeight(40)
        row = QHBoxLayout(box)
        row.setContentsMargins(0, 0, 0, 0)
        row.setSpacing(5)
        self._left_zone_row = row

        self._brand_btn = self._make_styled_tile(
            theme.make_vesper_icon(34),
            "Pengaturan Vesper, Tema & Pilihan Widget",
            "background: transparent; border: none; border-radius: 9px;",
            self._on_open_settings,
            icon_size=34,
            btn_size=34,
        )
        self._clock_pill = SleekClockPill(self._on_open_settings)
        self._weather_pill = QPushButton(" --°")
        self._weather_pill.setFixedHeight(34)
        self._weather_pill.setMinimumWidth(58)
        self._weather_pill.setCursor(Qt.PointingHandCursor)
        self._weather_pill.setToolTip("Cuaca lokal (klik untuk pilih daerah)")
        self._weather_pill.clicked.connect(lambda: self._on_pick_weather())
        self._mini_ring = MiniRingTile(self._open_task_manager)

        self._tel_sep = self._make_separator()
        self._cpu_pill = TelemetryPill("CPU", self._open_task_manager)
        self._gpu_pill = TelemetryPill("GPU", self._open_task_manager)
        self._ram_pill = TelemetryPill("RAM", self._open_task_manager)

        row.addWidget(self._brand_btn)
        row.addWidget(self._clock_pill)
        row.addWidget(self._weather_pill)
        row.addWidget(self._mini_ring)
        row.addWidget(self._tel_sep)
        row.addWidget(self._cpu_pill)
        row.addWidget(self._gpu_pill)
        row.addWidget(self._ram_pill)
        return box

    def _build_right_zone(self) -> QWidget:
        box = QWidget()
        box.setFixedHeight(40)
        row = QHBoxLayout(box)
        row.setContentsMargins(0, 0, 0, 0)
        row.setSpacing(5)
        self._right_zone_row = row

        self._search_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("search", 15, theme.t("text_primary"))),
            "Quick Search & Kalkulator (Alt + Space)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._on_open_search() if self._on_open_search else None,
            icon_size=15,
            btn_size=34,
        )

        self._notes_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("notes", 15, theme.t("text_primary"))),
            "Quick Notes (Catatan Kaca Cepat)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._on_open_notes() if self._on_open_notes else None,
            icon_size=15,
            btn_size=34,
        )

        self._color_picker_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("eyedropper", 15, theme.t("text_primary"))),
            "Quick Color Picker (Ambil Kode #HEX dari Layar)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._on_color_picker() if self._on_color_picker else None,
            icon_size=15,
            btn_size=34,
        )

        self._snip_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("camera", 15, theme.t("text_primary"))),
            "Tangkap Layar (Snip ke Clipboard Shelf)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._on_screen_snip() if self._on_screen_snip else None,
            icon_size=15,
            btn_size=34,
        )

        self._clip_btn = QPushButton(" 0")
        self._clip_btn.setFixedHeight(34)
        self._clip_btn.setMinimumWidth(46)
        self._clip_btn.setCursor(Qt.PointingHandCursor)
        self._clip_btn.setToolTip("Clipboard Shelf: Drop file/gambar ke Dock atau klik untuk lihat riwayat salinan")
        self._clip_btn.clicked.connect(self._on_open_clipboard)

        self._audio_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("headset", 15, theme.t("accent"))),
            "Audio Hub: Ganti Headset/Mic & Volume Mixer",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            self._on_open_audio_hub,
            icon_size=15,
            btn_size=34,
        )

        self._widgets_tick = self._make_tick()
        self._widgets_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("widgets", 15, theme.t("text_primary"))),
            "Tampilkan / Sembunyikan Glass Widgets",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: (self._on_toggle_widgets(), self.refresh_running_states()),
            icon_size=15,
            btn_size=34,
        )

        self._lock_widgets_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("unlock", 14, theme.t("text_primary"))),
            "Kunci / Buka Kunci Posisi Widget",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            self._handle_toggle_widget_lock,
            icon_size=14,
            btn_size=34,
        )

        self._quit_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("power", 14, theme.t("danger"))),
            "Keluar Vesper",
            "background: rgba(244,63,94,24); border: 1px solid rgba(244,63,94,68); border-radius: 9px;",
            self._on_quit,
            icon_size=14,
            btn_size=34,
        )

        self._more_tools_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("bolt", 15, theme.t("accent"))),
            "Quick Tools Vesper (Notes, Color Picker, Snip, Sistem & lainnya)",
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda: self._toggle_tools_popover(self._more_tools_btn),
            icon_size=15,
            btn_size=34,
        )
        self._more_tools_btn.hide()

        row.addWidget(self._more_tools_btn)
        row.addWidget(self._search_btn)
        row.addWidget(self._notes_btn)
        row.addWidget(self._color_picker_btn)
        row.addWidget(self._snip_btn)
        row.addWidget(self._clip_btn)
        row.addWidget(self._audio_btn)
        row.addWidget(self._wrap_with_tick(self._widgets_btn, self._widgets_tick))
        row.addWidget(self._lock_widgets_btn)
        row.addWidget(self._quit_btn)
        return box

    def apply_theme(self, rebuild: bool = True):
        acc = theme.t("accent")
        acc_txt = theme.role_t("dock", "accent_text")
        tp = theme.role_t("dock", "text_primary")
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        tile_css = (
            f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px; }} "
            f"QPushButton:hover {{ border: 1.5px solid {acc}; background: {theme.accent_rgba(44)}; }}"
        )

        vesper_ico = theme.make_vesper_icon(34)
        self._brand_btn.setIcon(vesper_ico)
        self._capsule_brand_btn.setIcon(vesper_ico)
        self._clock_pill.apply_theme()
        self._weather_pill.setIcon(QIcon(theme.draw_vector_icon("cloud", 14, acc_txt)))
        self._weather_pill.setIconSize(QSize(14, 14))
        self._weather_pill.setStyleSheet(
            f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px; "
            f"padding: 0 8px; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 11px; font-weight: 700; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(30)}; }}"
        )
        self._mini_ring.apply_theme()
        self._cpu_pill.apply_theme()
        self._gpu_pill.apply_theme()
        self._ram_pill.apply_theme()
        self._audio_btn.setIcon(QIcon(theme.draw_vector_icon("headset", 15, acc_txt)))
        self._audio_btn.setStyleSheet(
            f"QPushButton {{ background: {theme.accent_rgba(22)}; border: 1px solid {theme.accent_rgba(78)}; border-radius: 9px; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(44)}; }}"
        )
        tools_ico = QIcon(theme.draw_vector_icon("bolt", 15, acc_txt))
        tools_css = (
            f"QPushButton {{ background: {theme.accent_rgba(22)}; border: 1px solid {theme.accent_rgba(78)}; border-radius: 9px; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(44)}; }}"
        )
        for tb in (self._capsule_tools_btn, self._more_tools_btn):
            tb.setIcon(tools_ico)
            tb.setStyleSheet(tools_css)
        if hasattr(self, "_tools_popover"):
            self._tools_popover.apply_theme()
        for btn, kind in (
            (self._search_btn, "search"),
            (self._notes_btn, "notes"),
            (self._color_picker_btn, "eyedropper"),
            (self._snip_btn, "camera"),
            (self._widgets_btn, "widgets"),
        ):
            btn.setIcon(QIcon(theme.draw_vector_icon(kind, 15, tp)))
            btn.setStyleSheet(tile_css)
        self.refresh_widget_lock_state()
        power_ico = QIcon(theme.draw_vector_icon("power", 14, theme.t("danger")))
        self._quit_btn.setIcon(power_ico)
        self._capsule_quit_btn.setIcon(power_ico)
        self._refresh_clipboard_badge()
        self._set_dock_border(highlighted=False)
        if rebuild:
            self.rebuild_items()
            self._last_open_sig = None
            self.update_open_windows(self._open_windows)

    def _refresh_clipboard_badge(self):
        count = len(self._clipboard.items())
        acc = theme.t("accent")
        acc_txt = theme.role_t("dock", "accent_text")
        tp = theme.role_t("dock", "text_primary")
        ts = theme.role_t("dock", "text_secondary")
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        self._clip_btn.setIcon(QIcon(theme.draw_vector_icon("clipboard", 14, acc_txt if count > 0 else ts)))
        self._clip_btn.setIconSize(QSize(14, 14))
        self._clip_btn.setText(f" {count}")
        self._clip_btn.setStyleSheet(
            f"QPushButton {{ background: {theme.accent_rgba(24) if count > 0 else cbg}; "
            f"border: 1px solid {theme.accent_rgba(92) if count > 0 else cbdr}; "
            f"border-radius: 9px; padding: 0 8px; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 11px; font-weight: 700; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(46)}; }}"
        )

    def _toggle_running_drawer(self):
        self._settings["dock_running_collapsed"] = not self._settings.get("dock_running_collapsed", False)
        save_settings(self._settings)
        self._last_open_sig = None
        self.update_open_windows(self._open_windows)

    def _compute_density_tier(self, target_w: int) -> str:
        if target_w >= 1480:
            return "full"
        if target_w >= 1180:
            return "compact"
        return "tight"

    def _apply_responsive_layout(self, target_w: int):
        tier = self._compute_density_tier(target_w)
        self._density_tier = tier
        is_compact = (tier != "full")
        is_tight = (tier == "tight")

        self._max_running_visible = 8 if tier == "full" else (3 if tier == "compact" else 2)
        self._clock_pill.set_compact(is_compact)
        for tp in (self._cpu_pill, self._gpu_pill, self._ram_pill):
            tp.set_compact(is_compact)

        bar_pad = 6 if is_compact else 10
        bar_sp = 6 if is_compact else 10
        inner_sp = 3 if is_compact else 5
        pill_pad = 6 if is_compact else 8
        self._bar_layout.setContentsMargins(bar_pad, 2, bar_pad, 2)
        self._bar_layout.setSpacing(bar_sp)
        self._left_pill_layout.setContentsMargins(pill_pad, 3, pill_pad, 3)
        self._right_pill_layout.setContentsMargins(pill_pad, 3, pill_pad, 3)
        self._center_pill_layout.setContentsMargins(pill_pad, 2, pill_pad, 2)
        self._center_pill_layout.setSpacing(inner_sp)
        self._left_zone_row.setSpacing(inner_sp)
        self._right_zone_row.setSpacing(inner_sp)
        self._center_row.setSpacing(inner_sp)
        self._running_row.setSpacing(inner_sp)

        self._clock_pill.setVisible(self._settings.get("dock_show_clock", True))
        self._weather_pill.setVisible(
            (not is_tight)
            and self._settings.get("dock_show_weather", True)
            and self._settings.get("weather_enabled", True)
        )
        self._mini_ring.setVisible(self._settings.get("dock_show_battery", True))
        show_cpu = (not is_tight) and self._settings.get("dock_show_cpu", True)
        show_gpu = (not is_compact) and self._settings.get("dock_show_gpu", True)
        show_ram = (not is_compact) and self._settings.get("dock_show_ram", True)
        self._cpu_pill.setVisible(show_cpu)
        self._gpu_pill.setVisible(show_gpu)
        self._ram_pill.setVisible(show_ram)
        self._tel_sep.setVisible(show_cpu or show_gpu or show_ram)

        self._more_tools_btn.setVisible(is_compact)
        self._search_btn.setVisible(self._settings.get("dock_show_search", True))
        self._notes_btn.setVisible((not is_compact) and self._settings.get("dock_show_notes", True))
        self._color_picker_btn.setVisible((not is_compact) and self._settings.get("dock_show_color_picker", True))
        self._snip_btn.setVisible((not is_tight) and self._settings.get("dock_show_snip", True))
        self._clip_btn.setVisible(self._settings.get("dock_show_clipboard", True))
        self._audio_btn.setVisible(self._settings.get("dock_show_audio_hub", True))
        self._lock_widgets_btn.setVisible((not is_tight) and self._settings.get("dock_show_widget_lock", True))

    def apply_dock_preferences(self):
        self.reposition()
        self.refresh_widget_lock_state()
        if not self._settings.get("dock_dodge_windows", True) and self._dodged:
            self._set_dock_dodged(False, animate=True)
        self.rebuild_items()
        self._last_open_sig = None
        self.update_open_windows(self._open_windows)

    def _set_dock_border(self, highlighted: bool):
        overlay = self._settings.get("dock_overlay_taskbar", True)
        pct = max(50, min(100, int(self._settings.get("dock_width_percent", 100))))
        style = self._settings.get("dock_style", "pills")
        is_pills = (style == "pills")
        is_capsule = (style == "capsule")
        flush = overlay and pct >= 99 and (style == "bar")

        self._pill.set_transparent_mode(is_pills or is_capsule)
        self._pill.set_flush_bottom(flush)
        self._pill.set_highlighted(highlighted and style == "bar")
        self._pill.update()

        self._left_pill.setVisible(not is_capsule)
        self._right_pill.setVisible(not is_capsule)
        self._capsule_brand_wrap.setVisible(is_capsule)
        self._capsule_lock_wrap.setVisible(is_capsule and bool(self._settings.get("dock_show_widget_lock", True)))
        self._capsule_left_sep.setVisible(is_capsule)
        self._capsule_right_sep.setVisible(is_capsule)
        self._capsule_tools_wrap.setVisible(is_capsule)
        self._capsule_quit_wrap.setVisible(is_capsule)
        self._left_pill.set_transparent_mode(not is_pills)
        self._right_pill.set_transparent_mode(not is_pills)
        self._center_pill.set_transparent_mode(not (is_pills or is_capsule))
        for sub in (self._left_pill, self._center_pill, self._right_pill):
            sub.set_highlighted(highlighted and (is_pills or is_capsule))
            sub.update()

    def showEvent(self, event):
        super().showEvent(event)
        set_window_no_activate(int(self.winId()))
        self.reposition()
        self.nudge_topmost()
        if not self._dodged and self._settings.get("ui_animations", True):
            self._animate_entrance()

    def _animate_entrance(self):
        prev = getattr(self, "_entrance_anim", None)
        if prev is not None:
            prev.stop()
        end_pos = self.pos()
        start_pos = QPoint(end_pos.x(), end_pos.y() + 14)
        self.move(start_pos)
        p_anim = QPropertyAnimation(self, b"pos", self)
        p_anim.setDuration(220)
        p_anim.setEasingCurve(QEasingCurve.OutCubic)
        p_anim.setStartValue(start_pos)
        p_anim.setEndValue(end_pos)
        self._entrance_anim = p_anim
        p_anim.start()

    def nudge_topmost(self):
        if self.isVisible() and not self._dodged and self._settings.get("dock_overlay_taskbar", True):
            raise_window_topmost(int(self.winId()))

    def _visible_dock_rect_px(self):
        screen = QApplication.primaryScreen()
        if not screen:
            return None
        full = screen.geometry()
        dpr = screen.devicePixelRatio() or 1.0
        style = self._settings.get("dock_style", "pills")
        sx, sy = self._shown_pos.x(), self._shown_pos.y()
        if style == "capsule" and self._center_pill.width() > 20:
            cgeo = self._center_pill.geometry()
            lx = sx + cgeo.x()
            lw = cgeo.width()
        else:
            lx = sx
            lw = self.width()
        ly = sy
        lh = self.height()
        left = int(round(full.x() + (lx - full.x()) * dpr))
        top = int(round(full.y() + (ly - full.y()) * dpr))
        right = int(round(full.x() + (lx + lw - full.x()) * dpr))
        bottom = int(round(full.y() + (ly + lh - full.y()) * dpr))
        return left, top, right, bottom

    def _set_dock_dodged(self, dodged: bool, animate: bool = True):
        dodged = bool(dodged)
        if dodged == self._dodged:
            return
        self._dodged = dodged
        if not dodged:
            self._dodge_revealed_at = time.monotonic()
        target = self._hidden_pos if dodged else self._shown_pos
        if self._dodge_anim is not None:
            self._dodge_anim.stop()
        if animate and self._settings.get("ui_animations", True):
            anim = QPropertyAnimation(self, b"pos", self)
            anim.setDuration(170)
            anim.setEasingCurve(QEasingCurve.OutCubic)
            anim.setStartValue(self.pos())
            anim.setEndValue(target)
            self._dodge_anim = anim
            anim.start()
        else:
            self.move(target)
        if not dodged:
            self.nudge_topmost()

    def _toggle_tools_popover(self, anchor_btn: QPushButton = None):
        if self._tools_popover.isVisible():
            self._tools_popover.hide()
        else:
            self._tools_popover.popup_above_button(anchor_btn)

    def closeEvent(self, event):
        if hasattr(self, "_tools_popover"):
            self._tools_popover.close()
        super().closeEvent(event)

    def _update_dodge_state(self):
        if not self.isVisible():
            return
        if not self._settings.get("dock_dodge_windows", True):
            if self._dodged:
                self._set_dock_dodged(False, animate=True)
            return
        if (
            self._drop_hover
            or self._menu_open
            or self._tools_popover.isVisible()
            or QApplication.activePopupWidget() is not None
            or (callable(self._is_popover_active) and self._is_popover_active())
        ):
            if self._dodged:
                self._set_dock_dodged(False, animate=True)
            return
        screen = QApplication.primaryScreen()
        if not screen:
            return
        full = screen.geometry()
        cur = QCursor.pos()
        in_screen_x = (full.x() <= cur.x() <= full.x() + full.width())
        at_bottom_edge = in_screen_x and (cur.y() >= full.y() + full.height() - 6)
        hovering_dock = (
            (self._shown_pos.x() - 24) <= cur.x() <= (self._shown_pos.x() + self.width() + 24)
            and cur.y() >= (self._shown_pos.y() - 18)
        )
        if self._dodged:
            if at_bottom_edge:
                self._set_dock_dodged(False, animate=True)
                return
            rect_px = self._visible_dock_rect_px()
            if rect_px and not is_foreground_overlapping_rect(*rect_px, own_pid=self._own_pid):
                self._set_dock_dodged(False, animate=True)
        else:
            if hovering_dock or at_bottom_edge or (time.monotonic() - self._dodge_revealed_at) < 0.50:
                return
            rect_px = self._visible_dock_rect_px()
            if rect_px and is_foreground_overlapping_rect(*rect_px, own_pid=self._own_pid):
                self._set_dock_dodged(True, animate=True)

    def reposition(self):
        screen = QApplication.primaryScreen()
        if not screen:
            return
        overlay = self._settings.get("dock_overlay_taskbar", True)
        pct = max(50, min(100, int(self._settings.get("dock_width_percent", 100))))
        user_h = max(44, min(78, int(self._settings.get("dock_height_px", 52))))
        self._set_dock_border(highlighted=False)
        full = screen.geometry()

        if overlay:
            dpr = screen.devicePixelRatio() or 1.0
            win_tb_h = int(round(get_windows_taskbar_height() / dpr))
            target_h = max(user_h, win_tb_h + 2) if pct >= 99 else user_h
            flush = (pct >= 99)
            self._outer_layout.setContentsMargins(0, 0, 0, 0 if flush else 2)
            self._pill.setFixedHeight(target_h if flush else max(42, target_h - 2))
            target_w = full.width() if flush else max(560, min(full.width() - 8, int(full.width() * (pct / 100.0))))
            self.setFixedWidth(target_w)
            self.setFixedHeight(target_h)
            self._shown_pos = QPoint(full.x() + (full.width() - target_w) // 2, full.y() + full.height() - target_h)
        else:
            avail = screen.availableGeometry()
            self._outer_layout.setContentsMargins(0, 3, 0, 3)
            self._pill.setFixedHeight(max(42, user_h - 6))
            target_w = max(560, min(avail.width() - 24, int(avail.width() * (pct / 100.0))))
            self.setFixedWidth(target_w)
            self.setFixedHeight(user_h)
            self._shown_pos = QPoint(avail.x() + (avail.width() - target_w) // 2, max(avail.y(), avail.y() + avail.height() - user_h - 6))

        self._hidden_pos = QPoint(self._shown_pos.x(), full.y() + full.height() + 8)
        self._apply_responsive_layout(target_w)
        self.move(self._hidden_pos if self._dodged else self._shown_pos)

    def _handle_toggle_widget_lock(self):
        if self._on_toggle_widget_lock:
            self._on_toggle_widget_lock()
        self.refresh_widget_lock_state()

    def refresh_widget_lock_state(self):
        mode = self._settings.get("widget_layout_mode", "snap")
        locked = (mode == "locked") or bool(self._settings.get("widgets_locked", False))
        acc = theme.t("accent")
        tp = theme.role_t("dock", "text_primary")
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")
        ico = QIcon(theme.draw_vector_icon("lock" if locked else "unlock", 14, theme.t("warn") if locked else tp))
        tip = (
            "Widget sedang terkunci (klik untuk buka kunci)" if locked else "Kunci posisi & ukuran semua widget"
        )
        css = (
            f"QPushButton {{ background: {'rgba(245,158,11,34)' if locked else cbg}; "
            f"border: 1px solid {'rgba(245,158,11,115)' if locked else cbdr}; border-radius: 9px; }} "
            f"QPushButton:hover {{ border: 1.5px solid {acc}; background: {theme.accent_rgba(44)}; }}"
        )
        for btn in (self._lock_widgets_btn, self._capsule_lock_btn):
            btn.setIcon(ico)
            btn.setToolTip(tip)
            btn.setStyleSheet(css)

    def contextMenuEvent(self, event):
        menu = QMenu(self)
        act_cfg = menu.addAction("Pengaturan, Tema & Widget...")
        act_add = menu.addAction("Tambah Aplikasi ke Taskbar...")
        act_clip = menu.addAction("Buka Clipboard Shelf")
        act_pick = menu.addAction("Quick Color Picker (#HEX)") if self._on_color_picker else None
        act_snip = menu.addAction("Tangkap Layar (Snip)") if self._on_screen_snip else None
        act_wlock = None
        if self._on_toggle_widget_lock:
            is_lk = (self._settings.get("widget_layout_mode", "snap") == "locked") or bool(self._settings.get("widgets_locked", False))
            act_wlock = menu.addAction("Buka Kunci Posisi Widget" if is_lk else "Kunci Posisi Widget")
        act_island = menu.addAction("Tampilkan / Sembunyikan Dynamic Island")
        menu.addSeparator()
        act_quit = menu.addAction("Keluar Vesper")
        self._menu_open = True
        try:
            chosen = menu.exec(event.globalPos())
        finally:
            self._menu_open = False
            self._dodge_revealed_at = time.monotonic()
        if chosen == act_cfg:
            self._on_open_settings()
        elif chosen == act_add:
            self._prompt_add_app()
        elif chosen == act_clip:
            self._on_open_clipboard()
        elif act_pick is not None and chosen == act_pick:
            self._on_color_picker()
        elif act_snip is not None and chosen == act_snip:
            self._on_screen_snip()
        elif act_wlock is not None and chosen == act_wlock:
            self._handle_toggle_widget_lock()
        elif chosen == act_island:
            self._on_toggle_island()
        elif chosen == act_quit:
            self._on_quit()

    def dragEnterEvent(self, event):
        if event.mimeData().hasUrls() or event.mimeData().hasText():
            self._drop_hover = True
            self._set_dock_border(highlighted=True)
            event.acceptProposedAction()
        else:
            event.ignore()

    def dragLeaveEvent(self, event):
        self._drop_hover = False
        self._set_dock_border(highlighted=False)

    def dropEvent(self, event):
        self._drop_hover = False
        self._set_dock_border(highlighted=False)
        mime = event.mimeData()
        app_changed = False
        clip_added = 0

        if mime.hasUrls():
            for url in mime.urls():
                if not url.isLocalFile():
                    continue
                local_path = os.path.abspath(url.toLocalFile())
                if not os.path.exists(local_path):
                    continue
                ext = os.path.splitext(local_path)[1].lower()
                if ext == ".exe":
                    if self._add_app_if_new({"name": os.path.splitext(os.path.basename(local_path))[0], "path": local_path, "aumid": "", "icon_path": ""}):
                        app_changed = True
                elif ext == ".lnk":
                    target = resolve_lnk_target(local_path)
                    ok, safe_exe = is_safe_local_executable(target)
                    if ok:
                        if self._add_app_if_new({"name": os.path.splitext(os.path.basename(local_path))[0], "path": safe_exe, "aumid": "", "icon_path": ""}):
                            app_changed = True
                    elif target and os.path.exists(target):
                        if self._clipboard.add_file(target):
                            clip_added += 1
                else:
                    if self._clipboard.add_file(local_path):
                        clip_added += 1
        elif mime.hasText():
            if self._clipboard.add_text(mime.text()):
                clip_added += 1

        if app_changed:
            save_settings(self._settings)
            self.rebuild_items()
        if clip_added:
            self._on_open_clipboard()
        event.acceptProposedAction()

    def _add_app_if_new(self, item: dict) -> bool:
        url = (item.get("url") or "").strip()
        aumid = (item.get("aumid") or "").strip()
        exe_path = (item.get("path") or "").strip()
        icon_path = (item.get("icon_path") or "").strip()
        name = (item.get("name") or "App")[:48]
        apps = self._settings.setdefault("dock_apps", [])

        if url:
            ok_u, safe_u = is_safe_web_url(url)
            if not ok_u:
                return False
            for existing in apps:
                if existing.get("url", "").lower() == safe_u.lower():
                    return False
            apps.append({"name": name, "path": "", "aumid": "", "url": safe_u, "icon_path": icon_path, "args": ""})
            return True

        if aumid:
            if not is_safe_aumid(aumid):
                return False
            for existing in apps:
                if existing.get("aumid", "").lower() == aumid.lower():
                    return False
            apps.append({"name": name, "path": "", "aumid": aumid, "url": "", "icon_path": icon_path, "args": ""})
            return True

        ok, safe_exe = is_safe_local_executable(exe_path)
        if not ok:
            return False
        for existing in apps:
            if existing.get("path") and os.path.normcase(existing["path"]) == os.path.normcase(safe_exe):
                return False
        auto_aumid = resolve_uwp_aumid_for_path(safe_exe, name)
        apps.append({"name": name, "path": safe_exe, "aumid": auto_aumid, "url": "", "icon_path": icon_path, "args": ""})
        return True

    @staticmethod
    def _clear_layout(lay: QHBoxLayout):
        while lay.count():
            item = lay.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

    def rebuild_items(self):
        self._clear_layout(self._center_row)
        self._running_ticks.clear()
        acc = theme.t("accent")
        tp = theme.role_t("dock", "text_primary")
        cbg = theme.role_t("dock", "chip_bg")
        cbdr = theme.role_t("dock", "chip_border")

        if self._settings.get("dock_show_explorer", True):
            files_btn = self._make_styled_tile(
                QIcon(theme.draw_vector_icon("folder", 16, tp)),
                "Buka File Explorer Windows",
                f"background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px;",
                lambda: self._on_open_explorer(None),
                icon_size=16,
                btn_size=34,
            )
            self._center_row.addWidget(self._wrap_with_tick(files_btn, None))

        if self._settings.get("dock_show_music_jump", True):
            m_name = self._settings.get("music_player_name") or "Pemutar Musik"
            m_path = self._settings.get("music_player_path") or ""
            m_icon = self._icon_provider.icon(QFileInfo(m_path)) if (m_path and os.path.isfile(m_path)) else QIcon(theme.draw_vector_icon("music", 16, theme.role_t("dock", "accent_text")))
            m_tick = self._make_tick()
            if m_path:
                proc_key = os.path.splitext(os.path.basename(m_path))[0].lower()
                if proc_key:
                    self._running_ticks.append((proc_key, m_tick))
            music_btn = self._make_styled_tile(
                m_icon,
                f"Lompat ke {m_name} (ubah di Pengaturan Vesper)",
                f"background: {theme.accent_rgba(22)}; border: 1px solid {theme.accent_rgba(78)}; border-radius: 9px;",
                self._on_jump_music,
                icon_size=20 if (m_path and os.path.isfile(m_path)) else 16,
                btn_size=34,
            )
            music_btn.setContextMenuPolicy(Qt.CustomContextMenu)
            music_btn.customContextMenuRequested.connect(lambda pos, b=music_btn, mn=m_name: self._show_music_jump_menu(b, pos, mn))
            self._center_row.addWidget(self._wrap_with_tick(music_btn, m_tick))

        for app in self._settings.get("dock_apps", []):
            self._center_row.addWidget(self._make_app_tile(app))

        add_btn = self._make_styled_tile(
            QIcon(theme.draw_vector_icon("plus", 15, tp)),
            "Tambah Aplikasi (Desktop & Microsoft Store) atau Drag & Drop file",
            f"background: {cbg}; border: 1px solid {cbdr}; border-radius: 9px;",
            self._prompt_add_app,
            icon_size=15,
            btn_size=34,
        )
        self._center_row.addWidget(self._wrap_with_tick(add_btn, None))
        self.refresh_running_states()

    def update_open_windows(self, open_windows):
        self._open_windows = open_windows or []
        if not self._settings.get("dock_show_running_apps", True):
            self._running_sep.hide()
            self._running_toggle_btn.hide()
            self._running_host.hide()
            return

        pinned_procs = set()
        pinned_uwp_names = set()
        for app in self._settings.get("dock_apps", []):
            if app.get("path"):
                pinned_procs.add(os.path.splitext(os.path.basename(app["path"]))[0].lower())
            elif app.get("aumid") and app.get("name"):
                pinned_uwp_names.add(app["name"].strip().lower())
        m_path = self._settings.get("music_player_path") or ""
        if m_path:
            pinned_procs.add(os.path.splitext(os.path.basename(m_path))[0].lower())

        unpinned = []
        seen_hwnd = set()
        for win in self._open_windows:
            proc = (win.get("proc_name") or "").lower()
            title_low = (win.get("title") or "").lower()
            if proc in pinned_procs or win["hwnd"] in seen_hwnd:
                continue
            if pinned_uwp_names and (proc in pinned_uwp_names or any(u in title_low for u in pinned_uwp_names)):
                continue
            seen_hwnd.add(win["hwnd"])
            unpinned.append(win)
            if len(unpinned) >= self._max_running_visible:
                break

        collapsed = bool(self._settings.get("dock_running_collapsed", False))
        sig = (collapsed, tuple((w["hwnd"], w["is_active"], w["title"][:24]) for w in unpinned))
        if sig == self._last_open_sig:
            return
        self._last_open_sig = sig

        if not unpinned:
            self._running_sep.hide()
            self._running_toggle_btn.hide()
            self._running_host.hide()
            self._clear_layout(self._running_row)
            return

        acc = theme.t("accent")
        self._running_sep.show()
        self._running_toggle_btn.show()
        self._running_toggle_btn.setIcon(
            QIcon(theme.draw_vector_icon("chevron_right" if collapsed else "chevron_left", 11, acc if collapsed else theme.t("text_secondary")))
        )
        self._running_toggle_btn.setIconSize(QSize(11, 11))
        self._running_toggle_btn.setText(f" {len(unpinned)}" if collapsed else "")
        self._running_toggle_btn.setFixedWidth(44 if collapsed else 24)
        self._running_toggle_btn.setToolTip(
            f"Tampilkan {len(unpinned)} aplikasi terbuka" if collapsed else "Sembunyikan daftar aplikasi terbuka"
        )
        self._running_toggle_btn.setStyleSheet(
            f"QPushButton {{ background: {theme.accent_rgba(24) if collapsed else 'rgba(255,255,255,12)'}; "
            f"border: 1px solid {theme.accent_rgba(110) if collapsed else 'rgba(255,255,255,22)'}; "
            f"border-radius: 8px; padding: 0 5px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px; font-weight: 700; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(44)}; }}"
        )

        self._clear_layout(self._running_row)
        if collapsed:
            self._running_host.hide()
            return

        self._running_host.show()
        for win in unpinned:
            self._running_row.addWidget(self._make_running_window_tile(win))

    def _make_running_window_tile(self, win: dict) -> QWidget:
        acc = theme.t("accent")
        exe = win.get("exe_path", "")
        aumid = win.get("aumid", "") or resolve_uwp_aumid_for_path(exe, win.get("proc_name", ""))
        icon = None
        if aumid:
            pix = extract_uwp_icon_pixmap(aumid, 48)
            if pix is not None:
                icon = QIcon(pix)
        if icon is None and exe and os.path.isfile(exe):
            icon = self._icon_provider.icon(QFileInfo(exe))
        if icon is None:
            icon = QIcon(theme.draw_vector_icon("windows", 16, theme.t("text_primary")))

        active = win.get("is_active", False)
        bg = theme.accent_rgba(36) if active else "rgba(255,255,255,14)"
        border = f"1px solid {theme.accent_rgba(155)}" if active else "1px solid rgba(255,255,255,26)"
        btn = self._make_styled_tile(
            icon,
            win.get("title", "Window"),
            f"background: {bg}; border: {border}; border-radius: 9px;",
            lambda checked=False, h=win["hwnd"]: toggle_or_focus_window(h),
            icon_size=21,
            btn_size=34,
        )
        btn.setContextMenuPolicy(Qt.CustomContextMenu)
        btn.customContextMenuRequested.connect(lambda pos, b=btn, w=win: self._show_running_menu(b, pos, w))
        tick = self._make_tick(acc if active else "rgba(255,255,255,155)")
        return self._wrap_with_tick(btn, tick)

    def _show_running_menu(self, btn: QWidget, pos, win: dict):
        menu = QMenu(self)
        act_focus = menu.addAction("Fokuskan")
        act_min = menu.addAction("Perkecil (Minimize)")
        exe = win.get("exe_path", "")
        aumid = win.get("aumid", "")
        can_pin = bool(aumid or (exe and os.path.isfile(exe) and os.path.basename(exe).lower() != "applicationframehost.exe"))
        act_pin = menu.addAction("Sematkan ke Taskbar") if can_pin else None
        menu.addSeparator()
        act_close = menu.addAction("Tutup Jendela")
        chosen = menu.exec(btn.mapToGlobal(pos))
        if chosen == act_focus:
            toggle_or_focus_window(win["hwnd"])
        elif chosen == act_min:
            minimize_window(win["hwnd"])
        elif act_pin is not None and chosen == act_pin:
            item = {"name": win.get("title", "App")[:32], "path": "", "aumid": aumid} if aumid else {
                "name": os.path.splitext(os.path.basename(exe))[0], "path": exe, "aumid": ""
            }
            if self._add_app_if_new(item):
                save_settings(self._settings)
                self.rebuild_items()
                self._last_open_sig = None
        elif chosen == act_close:
            close_window(win["hwnd"])

    def _make_separator(self) -> QFrame:
        sep = QFrame()
        sep.setFixedSize(1, 22)
        sep.setStyleSheet("background-color: rgba(255, 255, 255, 38);")
        return sep

    def _make_tick(self, color: str = "transparent") -> QLabel:
        tick = QLabel()
        tick.setFixedSize(8, 3)
        tick.setStyleSheet(f"background-color: {color}; border-radius: 1px;")
        return tick

    def _wrap_with_tick(self, btn: QWidget, tick: QLabel) -> QWidget:
        box = QWidget()
        box.setFixedSize(36, 40)
        col = QVBoxLayout(box)
        col.setContentsMargins(0, 1, 0, 0)
        col.setSpacing(2)
        col.setAlignment(Qt.AlignCenter)
        col.addWidget(btn, 0, Qt.AlignCenter)
        col.addWidget(tick if tick is not None else self._make_tick(), 0, Qt.AlignCenter)
        return box

    def _make_styled_tile(self, icon: QIcon, tip: str, base_css: str, callback, icon_size: int = 18, btn_size: int = 34) -> QPushButton:
        acc = theme.t("accent")
        btn = MagnifyTileButton(icon_size, self._settings)
        btn.setFixedSize(btn_size, btn_size)
        btn.setIcon(icon)
        btn.setIconSize(QSize(icon_size, icon_size))
        btn.setToolTip(tip)
        btn.setCursor(Qt.PointingHandCursor)
        btn.setStyleSheet(
            f"QPushButton {{ {base_css} }} "
            f"QPushButton:hover {{ border: 1.5px solid {acc}; background: {theme.accent_rgba(44)}; }}"
        )
        btn.clicked.connect(callback)
        return btn

    def _make_app_tile(self, app: dict) -> QWidget:
        path = app.get("path", "")
        aumid = app.get("aumid", "")
        url = app.get("url", "")
        icon_path = app.get("icon_path", "")
        name = app.get("name", "App")

        icon = None
        has_custom_img = False
        if icon_path:
            cpix = load_custom_icon_pixmap(icon_path, 64)
            if cpix is not None:
                icon = QIcon(cpix)
                has_custom_img = True
        if icon is None:
            uwp_id = aumid or resolve_uwp_aumid_for_path(path, name)
            if uwp_id:
                pix = extract_uwp_icon_pixmap(uwp_id, 64)
                if pix is not None:
                    icon = QIcon(pix)
        if icon is None and url:
            icon = QIcon(theme.draw_vector_icon("globe", 18, theme.t("accent")))
        if icon is None and path and os.path.isfile(path):
            icon = self._icon_provider.icon(QFileInfo(path))
        if icon is None:
            icon = QIcon(theme.draw_vector_icon("external", 18, theme.t("accent")))

        tip = f"{name}\n{url}" if url else (name + (" (Store)" if aumid else ""))
        btn = self._make_styled_tile(
            icon,
            tip,
            "background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 9px;",
            lambda checked=False, a=app: self._launch_app(a),
            icon_size=22 if (has_custom_img or not url) else 17,
            btn_size=34,
        )
        btn.setContextMenuPolicy(Qt.CustomContextMenu)
        btn.customContextMenuRequested.connect(lambda pos, b=btn, a=app: self._show_app_menu(b, pos, a))

        tick = self._make_tick()
        if not url:
            proc_key = os.path.splitext(os.path.basename(path))[0].lower() if path else name.lower()
            if proc_key == "wt":
                proc_key = "windowsterminal"
            if proc_key:
                self._running_ticks.append((proc_key, tick))
        return self._wrap_with_tick(btn, tick)

    def _show_music_jump_menu(self, btn: QWidget, pos, player_name: str):
        menu = QMenu(self)
        act_open = menu.addAction(f"Buka {player_name}")
        act_change = menu.addAction("Ganti Aplikasi Pemutar Musik...")
        act_hide = menu.addAction("Sembunyikan Pintasan Musik dari Taskbar")
        chosen = menu.exec(btn.mapToGlobal(pos))
        if chosen == act_open:
            self._on_jump_music()
        elif chosen == act_change:
            self._on_open_settings()
        elif chosen == act_hide:
            self._settings["dock_show_music_jump"] = False
            save_settings(self._settings)
            self.rebuild_items()

    def _show_app_menu(self, btn: QWidget, pos, app: dict):
        menu = QMenu(self)
        act_open = menu.addAction("Buka " + app.get("name", ""))
        act_icon = menu.addAction("Ubah Gambar Ikon...")
        act_reset_icon = menu.addAction("Reset Ikon Bawaan") if app.get("icon_path") else None
        act_remove = menu.addAction("Hapus dari Taskbar")
        menu.addSeparator()
        act_quit = menu.addAction("Keluar Vesper")
        chosen = menu.exec(btn.mapToGlobal(pos))
        if chosen == act_open:
            self._launch_app(app)
        elif chosen == act_icon:
            img_path, _ = QFileDialog.getOpenFileName(
                self,
                "Pilih Gambar Ikon Shortcut",
                os.path.join(os.path.expanduser("~"), "Downloads"),
                "Gambar (*.png *.jpg *.jpeg *.webp *.ico *.bmp)",
            )
            if img_path:
                cached = import_custom_icon_image(img_path)
                if cached:
                    app["icon_path"] = cached
                    save_settings(self._settings)
                    self.rebuild_items()
                else:
                    QMessageBox.warning(self, "Vesper Ikon", "File gambar tidak valid atau lebih dari 5 MB.")
        elif act_reset_icon is not None and chosen == act_reset_icon:
            app["icon_path"] = ""
            save_settings(self._settings)
            self.rebuild_items()
        elif chosen == act_remove:
            apps = self._settings.get("dock_apps", [])
            if app in apps:
                apps.remove(app)
                save_settings(self._settings)
                self.rebuild_items()
        elif chosen == act_quit:
            self._on_quit()

    def _launch_app(self, app: dict):
        url = (app.get("url") or "").strip()
        if url:
            ok_u, safe_u = is_safe_web_url(url)
            if not ok_u:
                QMessageBox.warning(self, "Vesper Security", "Link web tidak valid.")
                return
            open_web_url(safe_u, self._settings)
            return

        aumid = (app.get("aumid") or "").strip()
        if aumid:
            if not is_safe_aumid(aumid):
                QMessageBox.warning(self, "Vesper Security", "AppID Store tidak valid.")
                return
            live_wins = list_open_taskbar_windows(os.getpid())
            name_low = (app.get("name") or "").strip().lower()
            for win in live_wins:
                if (win.get("aumid") or "").lower() == aumid.lower() or (
                    name_low and len(name_low) >= 3 and (name_low == (win.get("proc_name") or "").lower() or name_low in (win.get("title") or "").lower())
                ):
                    toggle_or_focus_window(win["hwnd"])
                    return
            explorer_exe = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "explorer.exe")
            try:
                subprocess.Popen([explorer_exe, f"shell:AppsFolder\\{aumid}"], shell=False)
            except OSError as exc:
                QMessageBox.critical(self, "Vesper Taskbar", f"Gagal membuka aplikasi Store: {exc}")
            return

        ok, safe_exe = is_safe_local_executable(app.get("path", ""))
        if not ok:
            QMessageBox.warning(self, "Vesper Security", "Hanya file .exe lokal atau aplikasi Store valid yang diperbolehkan.")
            return

        proc_key = os.path.splitext(os.path.basename(safe_exe))[0].lower()
        live_wins = list_open_taskbar_windows(os.getpid())
        for win in live_wins:
            if (win.get("proc_name") or "").lower() == proc_key:
                toggle_or_focus_window(win["hwnd"])
                return

        args_raw = (app.get("args") or "").strip()
        args_list = []
        if args_raw:
            ans = QMessageBox.warning(
                self,
                "Konfirmasi Keamanan Vesper",
                f"Aplikasi ini memiliki argumen tersimpan:\n\nExecutable: {safe_exe}\nArgumen: {args_raw}\n\nLanjutkan?",
                QMessageBox.Yes | QMessageBox.No,
                QMessageBox.No,
            )
            if ans != QMessageBox.Yes:
                return
            args_list = shlex.split(args_raw, posix=False)

        if not launch_local_executable(safe_exe, args_list):
            QMessageBox.critical(self, "Vesper Taskbar", f"Gagal membuka aplikasi: {safe_exe}")

    def _prompt_add_app(self):
        dlg = AppPickerDialog(None, allow_uwp=True)
        if dlg.exec() == QDialog.Accepted and dlg.selected_app:
            if self._add_app_if_new(dlg.selected_app):
                save_settings(self._settings)
                self.rebuild_items()

    def update_weather(self, wsnap):
        if wsnap and wsnap.ready:
            self._weather_pill.setIcon(QIcon(theme.draw_vector_icon(wsnap.icon_kind, 14, theme.t("accent"))))
            self._weather_pill.setText(f" {wsnap.temp_c:.0f}°")
            self._weather_pill.setToolTip(
                f"{wsnap.city}: {wsnap.temp_c:.0f}°C ({wsnap.condition})\nMin {wsnap.low_c:.0f}° / Max {wsnap.high_c:.0f}°  |  Kelembapan {wsnap.humidity}%"
            )
        else:
            self._weather_pill.setText(" --°")
        if hasattr(self, "_tools_popover"):
            self._tools_popover.update_status(wsnap=wsnap)

    def update_snapshot(self, snap, active_media=None):
        cpu_t = getattr(snap, "cpu_temp_c", None)
        gpu_t = getattr(snap, "gpu_temp_c", None)
        cpu_t_txt = f"  |  Suhu: {cpu_t:.0f}°C" if cpu_t is not None else ""
        gpu_t_txt = f"  |  Suhu: {gpu_t:.0f}°C" if gpu_t is not None else ""
        self._cpu_pill.set_metric(snap.cpu_percent, f"CPU Usage: {snap.cpu_percent:.1f}%{cpu_t_txt} (klik: Task Manager)")
        self._gpu_pill.set_metric(snap.gpu_percent, f"{snap.gpu_detail}{gpu_t_txt} (klik: Task Manager)")
        self._ram_pill.set_metric(
            snap.ram_percent,
            f"RAM: {snap.ram_used_gb:.1f} GB / {snap.ram_total_gb:.0f} GB ({snap.ram_percent:.0f}%) (klik: Task Manager)",
        )
        val = float(snap.battery_percent) if snap.has_battery else snap.cpu_percent
        color = (theme.t("danger") if (val <= 20 and not snap.is_charging) else theme.t("ok")) if snap.has_battery else theme.t("accent")
        self._mini_ring.set_value(val, color)
        self._mini_ring.setToolTip(
            f"Baterai: {snap.battery_percent}% ({'Mengisi' if snap.is_charging else 'Baterai'})" if snap.has_battery else "Daya Listrik (AC)"
        )
        self._clock_pill.update()
        if hasattr(self, "_tools_popover"):
            self._tools_popover.update_status(snap=snap)

    def refresh_running_states(self):
        if self._widgets_tick is not None:
            color = theme.t("accent") if self._is_widgets_visible() else "transparent"
            self._widgets_tick.setStyleSheet(f"background-color: {color}; border-radius: 1px;")
        running = list_running_process_names()
        for key, tick in self._running_ticks:
            color = theme.role_t("dock", "text_primary") if key in running else "transparent"
            tick.setStyleSheet(f"background-color: {color}; border-radius: 1px;")
