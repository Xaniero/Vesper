import calendar
from datetime import date, datetime
import math
import os
import subprocess
import uuid
from PySide6.QtCore import QEvent, QFileInfo, QPoint, QPointF, QRect, QRectF, QSize, Qt, QTimer, QUrl
from PySide6.QtGui import QColor, QDesktopServices, QFont, QIcon, QPainter, QPainterPath, QPen, QPixmap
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
    QMenu,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)
from media_control import format_duration
from quick_search import safe_eval_math
from security_policy import is_safe_aumid, is_safe_local_executable, is_safe_web_url, validate_todo_text
from settings_store import save_settings
import theme
from win32_native import (
    extract_uwp_icon_pixmap,
    hide_from_alt_tab,
    import_custom_icon_image,
    launch_local_executable,
    list_open_taskbar_windows,
    load_custom_icon_pixmap,
    open_web_url,
    resolve_lnk_target,
    resolve_uwp_aumid_for_path,
    toggle_or_focus_window,
)

RESIZE_GRIP_PX = 16


class AnalogClockDial(QWidget):
    def __init__(self):
        super().__init__()
        self.setMinimumSize(58, 58)
        self.setMaximumSize(110, 110)

    def paintEvent(self, event):
        now = datetime.now()
        side = float(min(self.width(), self.height()))
        cx, cy = self.width() / 2.0, self.height() / 2.0
        r = side * 0.43
        acc = QColor(theme.t("accent"))
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)

        p.setBrush(QColor(*theme.role_t("widget:clock", "dial_fill_rgba")))
        p.setPen(QPen(QColor(*theme.role_t("widget:clock", "dial_rim_rgba")), 1.3))
        p.drawEllipse(QPointF(cx, cy), r, r)

        tick_hi = QColor(*theme.role_t("widget:clock", "dial_tick_hi_rgba"))
        tick_lo = QColor(*theme.role_t("widget:clock", "dial_tick_lo_rgba"))
        for i in range(12):
            ang = math.radians(i * 30.0 - 90.0)
            inner = r - (r * 0.17 if i % 3 == 0 else r * 0.09)
            p.setPen(QPen(tick_hi if i % 3 == 0 else tick_lo, 1.3 if i % 3 == 0 else 1.0))
            p.drawLine(
                QPointF(cx + math.cos(ang) * inner, cy + math.sin(ang) * inner),
                QPointF(cx + math.cos(ang) * (r - 1.5), cy + math.sin(ang) * (r - 1.5)),
            )

        hand_col = QColor(theme.role_t("widget:clock", "text_primary"))
        h_ang = math.radians(((now.hour % 12) + now.minute / 60.0) * 30.0 - 90.0)
        p.setPen(QPen(hand_col, 2.3, Qt.SolidLine, Qt.RoundCap))
        p.drawLine(QPointF(cx, cy), QPointF(cx + math.cos(h_ang) * (r * 0.48), cy + math.sin(h_ang) * (r * 0.48)))

        m_ang = math.radians((now.minute + now.second / 60.0) * 6.0 - 90.0)
        p.setPen(QPen(hand_col, 1.6, Qt.SolidLine, Qt.RoundCap))
        p.drawLine(QPointF(cx, cy), QPointF(cx + math.cos(m_ang) * (r * 0.70), cy + math.sin(m_ang) * (r * 0.70)))

        s_ang = math.radians(now.second * 6.0 - 90.0)
        p.setPen(QPen(acc, 1.1, Qt.SolidLine, Qt.RoundCap))
        p.drawLine(QPointF(cx, cy), QPointF(cx + math.cos(s_ang) * (r * 0.80), cy + math.sin(s_ang) * (r * 0.80)))

        p.setPen(Qt.NoPen)
        p.setBrush(acc)
        p.drawEllipse(QPointF(cx, cy), 2.5, 2.5)
        p.end()


class MetricMiniRing(QWidget):
    def __init__(self, min_sz: int = 46, stroke: float = 5.0, show_text: bool = True, role: str = "widget:system"):
        super().__init__()
        self._stroke = stroke
        self._show_text = show_text
        self._role = role
        self._percent = 0.0
        self._color = QColor(theme.t("accent"))
        self.setMinimumSize(min_sz, min_sz)

    def set_value(self, percent: float, color_hex: str):
        self._percent = max(0.0, min(100.0, percent))
        self._color = QColor(color_hex)
        self.update()

    def paintEvent(self, event):
        side = float(min(self.width(), self.height()))
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        stroke = max(self._stroke, min(8.5, side * 0.072))
        pad = stroke / 2.0 + 2.0
        ox = (self.width() - side) / 2.0 + pad
        oy = (self.height() - side) / 2.0 + pad
        rect = QRectF(ox, oy, max(10.0, side - 2 * pad), max(10.0, side - 2 * pad))

        p.setPen(QPen(QColor(*theme.role_t(self._role, "track_rgba")), stroke))
        p.drawEllipse(rect)

        p.setPen(QPen(self._color, stroke, Qt.SolidLine, Qt.RoundCap))
        span = int(-round((self._percent / 100.0) * 360.0 * 16.0))
        p.drawArc(rect, 90 * 16, span)

        if self._show_text:
            p.setPen(QColor(theme.role_t(self._role, "text_primary")))
            f = QFont(theme.FONT_MONO)
            f.setPixelSize(max(11, min(26, int(side * 0.23))))
            f.setBold(True)
            p.setFont(f)
            p.drawText(rect, Qt.AlignCenter, f"{self._percent:.0f}%")
        p.end()


class FloatingWidgetTile(QWidget):
    def __init__(self, key: str, setting_key: str, default_size: tuple, min_size: tuple, max_size: tuple, manager):
        super().__init__(None)
        self.widget_key = key
        self.setting_key = setting_key
        self._default_size = default_size
        self._min_size = min_size
        self._max_size = max_size
        self._mgr = manager
        self._drag_mode = None
        self._drag_start_global = None
        self._orig_geom = None

        self.setWindowTitle(f"Vesper Widget - {key}")
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setMouseTracking(True)
        self.setMinimumSize(*min_size)
        self.setMaximumSize(*max_size)
        self.resize(*default_size)
        self._apply_flags(initial=True)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self.card = theme.LiquidGlassFrame(self, alpha_offset=-6, surface_role=f"widget:{key}")
        self.card.setObjectName("vesperGlassCard")
        self.card.setMouseTracking(True)
        outer.addWidget(self.card)

        self.body = QVBoxLayout(self.card)
        self.body.setContentsMargins(12, 10, 12, 10)
        self.body.setSpacing(6)

    def _apply_flags(self, initial: bool = False):
        flags = Qt.FramelessWindowHint | Qt.Tool
        if self._mgr._settings.get("widgets_topmost", False):
            flags |= Qt.WindowStaysOnTopHint
        else:
            flags |= Qt.WindowStaysOnBottomHint
        was_vis = self.isVisible()
        self.setWindowFlags(flags)
        if was_vis and not initial:
            self.show()

    def apply_card_theme(self):
        self.card.update()

    def scale_factor(self) -> float:
        dw, dh = self._default_size
        sx = self.width() / max(1.0, float(dw))
        sy = self.height() / max(1.0, float(dh))
        sc = (sx * 0.45 + sy * 0.55) if (sx >= 1.0 and sy >= 1.0) else min(sx, sy)
        return max(0.88, min(1.85, sc))

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if hasattr(self._mgr, "on_tile_resized"):
            self._mgr.on_tile_resized(self.widget_key)

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def _restore_from_show_desktop(self):
        if self._mgr.isVisible() and self._mgr._is_tile_enabled(self.widget_key):
            if self.windowState() & Qt.WindowMinimized:
                self.setWindowState(self.windowState() & ~Qt.WindowMinimized)
            if not self.isVisible():
                self.show()

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == QEvent.WindowStateChange and (self.windowState() & Qt.WindowMinimized):
            if self._mgr.isVisible() and self._mgr._is_tile_enabled(self.widget_key):
                QTimer.singleShot(80, self._restore_from_show_desktop)

    def _can_edit(self) -> bool:
        mode = self._mgr._settings.get("widget_layout_mode", "snap")
        if mode == "locked":
            return False
        return not bool(self._mgr._settings.get("widgets_locked", False))

    def _in_resize_corner(self, pos) -> bool:
        return pos.x() >= self.width() - RESIZE_GRIP_PX and pos.y() >= self.height() - RESIZE_GRIP_PX

    def _finish_drag(self):
        if self._drag_mode is None:
            return
        prev_mode = self._drag_mode
        self._drag_mode = None
        self._drag_start_global = None
        self._orig_geom = None
        self.unsetCursor()
        if self._mgr._settings.get("widget_layout_mode", "snap") == "snap":
            self._mgr.snap_and_settle(self, resized=(prev_mode == "resize"))
        self._mgr.save_tile_layout(self)

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton and self._can_edit():
            local = event.position().toPoint()
            child = self.childAt(local)
            if isinstance(child, (QPushButton, QLineEdit)):
                super().mousePressEvent(event)
                return
            self._drag_start_global = event.globalPosition().toPoint()
            self._orig_geom = self.geometry()
            if self._in_resize_corner(local):
                self._drag_mode = "resize"
                self.setCursor(Qt.SizeFDiagCursor)
            else:
                self._drag_mode = "move"
                self.setCursor(Qt.ClosedHandCursor)
            event.accept()
            return
        super().mousePressEvent(event)

    def mouseMoveEvent(self, event):
        if self._drag_mode is not None:
            if not (event.buttons() & Qt.LeftButton) or self._drag_start_global is None or self._orig_geom is None:
                self._finish_drag()
                return
            delta = event.globalPosition().toPoint() - self._drag_start_global
            mode = self._mgr._settings.get("widget_layout_mode", "snap")
            if self._drag_mode == "move":
                nx = self._orig_geom.x() + delta.x()
                ny = self._orig_geom.y() + delta.y()
                if mode == "snap":
                    nx, ny = self._mgr.compute_snapped_pos(self, nx, ny, self.width(), self.height())
                self.move(nx, ny)
            elif self._drag_mode == "resize":
                nw = max(self._min_size[0], min(self._max_size[0], self._orig_geom.width() + delta.x()))
                nh = max(self._min_size[1], min(self._max_size[1], self._orig_geom.height() + delta.y()))
                if mode == "snap":
                    nw, nh = self._mgr.compute_snapped_size(self, self.x(), self.y(), nw, nh)
                self.resize(nw, nh)
            event.accept()
            return
        if self._can_edit() and self._in_resize_corner(event.position().toPoint()):
            self.setCursor(Qt.SizeFDiagCursor)
        else:
            self.unsetCursor()

    def mouseReleaseEvent(self, event):
        if self._drag_mode is not None:
            self._finish_drag()
            event.accept()
            return
        super().mouseReleaseEvent(event)

    def focusOutEvent(self, event):
        super().focusOutEvent(event)
        self._finish_drag()

    def hideEvent(self, event):
        super().hideEvent(event)
        self._finish_drag()

    def paintEvent(self, event):
        super().paintEvent(event)
        if self._can_edit():
            p = QPainter(self)
            p.setRenderHint(QPainter.Antialiasing, True)
            p.setPen(QPen(QColor(255, 255, 255, 68), 1.2, Qt.SolidLine, Qt.RoundCap))
            w, h = self.width(), self.height()
            p.drawLine(w - 11, h - 5, w - 5, h - 11)
            p.drawLine(w - 7, h - 5, w - 5, h - 7)
            p.end()

    def mouseDoubleClickEvent(self, event):
        if self.widget_key == "weather" and self._mgr._on_pick_weather:
            self._mgr._on_pick_weather()
            event.accept()

    def contextMenuEvent(self, event):
        cur_mode = self._mgr._settings.get("widget_layout_mode", "snap")
        menu = QMenu(self)
        act_weather = menu.addAction("Pilih Daerah Cuaca...") if (self.widget_key == "weather" and self._mgr._on_pick_weather) else None
        act_cfg = menu.addAction("Pengaturan, Tema & Widget...")
        menu.addSeparator()
        mode_menu = menu.addMenu("Mode Tata Letak Widget")
        act_m_free = mode_menu.addAction(("[Aktif] " if cur_mode == "free" else "") + "1. Bebas + Lock")
        act_m_lock = mode_menu.addAction(("[Aktif] " if cur_mode == "locked" else "") + "2. Terkunci Rapi (Stack)")
        act_m_snap = mode_menu.addAction(("[Aktif] " if cur_mode == "snap" else "") + "3. Nempel Rapi (Magnetic Snap)")
        act_lock = menu.addAction("Buka Kunci Posisi & Ukuran" if self._mgr._settings.get("widgets_locked", False) else "Kunci Posisi & Ukuran") if cur_mode != "locked" else None
        act_pin = menu.addAction("Lepas Pin Semua Widget" if self._mgr._settings.get("widgets_topmost", False) else "Pin Semua Widget di Atas")
        act_reset_sz = menu.addAction("Reset Ukuran Widget Ini") if cur_mode != "locked" else None
        act_reset_all = menu.addAction("Rapikan Posisi Semua Widget")
        act_hide = menu.addAction("Sembunyikan Widget Ini")
        menu.addSeparator()
        act_quit = menu.addAction("Keluar Vesper") if self._mgr._on_quit else None
        chosen = menu.exec(event.globalPos())
        if act_weather is not None and chosen == act_weather:
            self._mgr._on_pick_weather()
        elif chosen == act_cfg and self._mgr._on_open_settings:
            self._mgr._on_open_settings()
        elif chosen == act_m_free:
            self._mgr.set_layout_mode("free")
        elif chosen == act_m_lock:
            self._mgr.set_layout_mode("locked")
        elif chosen == act_m_snap:
            self._mgr.set_layout_mode("snap")
        elif act_lock is not None and chosen == act_lock:
            self._mgr.toggle_lock()
        elif chosen == act_pin:
            self._mgr.toggle_pin()
        elif act_reset_sz is not None and chosen == act_reset_sz:
            self.resize(*self._default_size)
            self._mgr.save_tile_layout(self)
        elif chosen == act_reset_all:
            self._mgr.reset_position()
        elif chosen == act_hide:
            self._mgr._settings[self.setting_key] = False
            save_settings(self._mgr._settings)
            self._mgr.apply_widget_visibility()
        elif act_quit is not None and chosen == act_quit:
            self._mgr._on_quit()


class GlassWidgetsWindow:
    def __init__(self, settings: dict, smtc_ctrl=None, on_jump_music=None, on_open_settings=None, on_quit=None, on_pick_weather=None, on_todo_changed=None, app_picker_cls=None, on_open_search=None, on_lock_changed=None):
        self._settings = settings
        self._smtc = smtc_ctrl
        self._on_jump_music = on_jump_music
        self._on_open_settings = on_open_settings
        self._on_quit = on_quit
        self._on_pick_weather = on_pick_weather
        self._on_todo_changed = on_todo_changed
        self._app_picker_cls = app_picker_cls
        self._on_open_search = on_open_search
        self._on_lock_changed = on_lock_changed
        self._icon_provider = QFileIconProvider()
        self._visible_master = False
        self._media_playing = False
        self._art_cache_key = ""
        self._tile_scales = {}
        self._sys_ring_lbls = []
        self._last_weather_icon = "cloud"

        today = date.today()
        self._cal_year = today.year
        self._cal_month = today.month
        self._selected_date = today.isoformat()
        self._draft_todo_icon = str(settings.get("todo_default_icon", "task"))
        self._urgent_jump_date = None
        self._ext_events = {}
        self._ext_events_sig = None

        self._tiles = {}
        self._build_clock_tile()
        self._build_weather_tile()
        self._build_system_tile()
        self._build_media_tile()
        self._build_battery_tile()
        self._build_calendar_tile()
        self._build_favorites_tile()
        self._build_searchbar_tile()

        self.apply_theme()
        self._restore_all_layouts()

    def _register_tile(self, key: str, setting_key: str, default_size, min_size, max_size) -> FloatingWidgetTile:
        tile = FloatingWidgetTile(key, setting_key, default_size, min_size, max_size, self)
        self._tiles[key] = tile
        return tile

    def _build_clock_tile(self):
        tile = self._register_tile("clock", "widget_clock", (286, 102), (220, 88), (440, 170))
        row = QHBoxLayout()
        row.setSpacing(10)

        self._analog = AnalogClockDial()
        row.addWidget(self._analog, 0, Qt.AlignVCenter)

        right = QVBoxLayout()
        right.setSpacing(2)
        top = QHBoxLayout()
        top.setSpacing(5)
        self._clock_dot = QLabel()
        self._clock_dot.setFixedSize(6, 6)
        self._clock_tag = QLabel("LOCAL TIME")
        top.addWidget(self._clock_dot)
        top.addWidget(self._clock_tag)
        top.addStretch(1)
        self._quick_lock_btn = QPushButton()
        self._quick_lock_btn.setFixedSize(20, 20)
        self._quick_lock_btn.setCursor(Qt.PointingHandCursor)
        self._quick_lock_btn.setToolTip("Kunci / Buka Kunci posisi & ukuran semua widget")
        self._quick_lock_btn.clicked.connect(self.toggle_lock)
        top.addWidget(self._quick_lock_btn)
        right.addLayout(top)

        self._digital_lbl = QLabel(datetime.now().strftime("%H:%M"))
        self._date_lbl = QLabel(datetime.now().strftime("%a, %b %d"))
        right.addWidget(self._digital_lbl)
        right.addWidget(self._date_lbl)

        track = QFrame()
        track.setFixedHeight(4)
        track.setStyleSheet("background: rgba(255,255,255,30); border: none; border-radius: 2px;")
        self._clock_bar = QFrame(track)
        self._clock_bar.setGeometry(0, 0, 50, 4)
        right.addSpacing(3)
        right.addWidget(track)
        row.addLayout(right, 1)
        tile.body.addLayout(row)

    def _build_weather_tile(self):
        tile = self._register_tile("weather", "widget_weather", (286, 86), (210, 74), (420, 150))
        row = QHBoxLayout()
        row.setSpacing(10)

        self._w_icon = QLabel()
        self._w_icon.setFixedSize(42, 42)
        self._w_icon.setAlignment(Qt.AlignCenter)

        mid = QVBoxLayout()
        mid.setSpacing(1)
        self._w_city = QLabel("Cuaca Lokal")
        self._w_cond = QLabel("Memuat...")
        self._w_hilo = QLabel("Min --°  /  Max --°")
        mid.addWidget(self._w_city)
        mid.addWidget(self._w_cond)
        mid.addWidget(self._w_hilo)

        self._w_temp = QLabel("--°")
        self._w_temp.setAlignment(Qt.AlignRight | Qt.AlignVCenter)

        row.addWidget(self._w_icon)
        row.addLayout(mid, 1)
        row.addWidget(self._w_temp)
        tile.body.addLayout(row)

    def _build_system_tile(self):
        tile = self._register_tile("system", "widget_system", (286, 134), (236, 116), (480, 220))
        self._sys_head = QLabel("SYSTEM MONITOR")
        tile.body.addWidget(self._sys_head)

        row = QHBoxLayout()
        row.setSpacing(8)
        self._cpu_ring, cpu_box, self._cpu_lbl = self._make_ring_col("CPU")
        self._gpu_ring, gpu_box, self._gpu_lbl = self._make_ring_col("GPU")
        self._ram_ring, ram_box, self._ram_lbl = self._make_ring_col("RAM")
        row.addWidget(cpu_box, 1)
        row.addWidget(gpu_box, 1)
        row.addWidget(ram_box, 1)
        tile.body.addLayout(row, 1)

        self._ram_gb_lbl = QLabel("RAM - / - GB")
        self._ram_gb_lbl.setAlignment(Qt.AlignCenter)
        tile.body.addWidget(self._ram_gb_lbl)

    def _make_ring_col(self, label: str):
        box = QWidget()
        box.setStyleSheet("border: none; background: transparent;")
        v = QVBoxLayout(box)
        v.setContentsMargins(0, 0, 0, 0)
        v.setSpacing(3)
        ring = MetricMiniRing(min_sz=52, stroke=5.0, show_text=True)
        lbl = QLabel(label)
        lbl.setAlignment(Qt.AlignCenter)
        lbl.setStyleSheet(f"border: none; background: transparent; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 700;")
        self._sys_ring_lbls.append(lbl)
        v.addWidget(ring, 1)
        v.addWidget(lbl)
        return ring, box, lbl

    def _build_media_tile(self):
        tile = self._register_tile("media", "widget_media", (190, 114), (176, 106), (380, 180))
        top = QHBoxLayout()
        top.setSpacing(8)
        self._art_btn = QPushButton()
        self._art_btn.setFixedSize(40, 40)
        self._art_btn.setCursor(Qt.PointingHandCursor)
        self._art_btn.setToolTip("Klik untuk membuka pemutar musik")
        self._art_btn.clicked.connect(lambda: self._on_jump_music() if self._on_jump_music else None)

        txt = QVBoxLayout()
        txt.setSpacing(1)
        self._media_title = QLabel("Musik")
        self._media_sub = QLabel("Siap diputar")
        self._media_time = QLabel("00:00 / 00:00")
        txt.addWidget(self._media_title)
        txt.addWidget(self._media_sub)
        txt.addWidget(self._media_time)

        top.addWidget(self._art_btn)
        top.addLayout(txt, 1)
        tile.body.addLayout(top)

        self._media_track = QFrame()
        self._media_track.setFixedHeight(3)
        self._media_track.setStyleSheet("border: none; background: rgba(255,255,255,28); border-radius: 1px;")
        self._media_prog = QFrame(self._media_track)
        self._media_prog.setGeometry(0, 0, 2, 3)
        tile.body.addWidget(self._media_track)

        ctrls = QHBoxLayout()
        ctrls.setSpacing(6)
        self._w_prev_btn = self._mini_btn("prev", 11, lambda: self._smtc.prev_track() if self._smtc else None)
        self._w_play_btn = self._mini_btn("play", 11, self._toggle_media_play, primary=True)
        self._w_next_btn = self._mini_btn("next", 11, lambda: self._smtc.next_track() if self._smtc else None)
        ctrls.addStretch(1)
        ctrls.addWidget(self._w_prev_btn)
        ctrls.addWidget(self._w_play_btn)
        ctrls.addWidget(self._w_next_btn)
        ctrls.addStretch(1)
        tile.body.addLayout(ctrls)

    def _build_battery_tile(self):
        tile = self._register_tile("battery", "widget_battery", (88, 114), (82, 98), (180, 180))
        self._batt_ring = MetricMiniRing(min_sz=46, stroke=4.6, show_text=False, role="widget:battery")
        self._batt_pct = QLabel("100%")
        self._batt_pct.setAlignment(Qt.AlignCenter)
        self._batt_mode = QLabel("Daya")
        self._batt_mode.setAlignment(Qt.AlignCenter)
        tile.body.addWidget(self._batt_ring, 1)
        tile.body.addWidget(self._batt_pct)
        tile.body.addWidget(self._batt_mode)

    def _build_calendar_tile(self):
        tile = self._register_tile("calendar", "widget_calendar", (316, 456), (276, 300), (480, 680))

        nav = QHBoxLayout()
        nav.setSpacing(6)
        self._cal_prev_btn = QPushButton()
        self._cal_prev_btn.setFixedSize(26, 26)
        self._cal_prev_btn.setCursor(Qt.PointingHandCursor)
        self._cal_prev_btn.clicked.connect(lambda: self._shift_month(-1))

        self._cal_title = QLabel("")
        self._cal_title.setAlignment(Qt.AlignCenter)
        self._cal_title.setCursor(Qt.PointingHandCursor)
        self._cal_title.setToolTip("Klik untuk kembali ke hari ini")
        self._cal_title.mouseReleaseEvent = lambda e: self._go_today() if e.button() == Qt.LeftButton else None

        self._cal_next_btn = QPushButton()
        self._cal_next_btn.setFixedSize(26, 26)
        self._cal_next_btn.setCursor(Qt.PointingHandCursor)
        self._cal_next_btn.clicked.connect(lambda: self._shift_month(1))

        nav.addWidget(self._cal_prev_btn)
        nav.addWidget(self._cal_title, 1)
        nav.addWidget(self._cal_next_btn)
        tile.body.addLayout(nav)

        self._cal_grid = QGridLayout()
        self._cal_grid.setSpacing(3)
        tile.body.addLayout(self._cal_grid)

        self._todo_section = QWidget()
        self._todo_section.setStyleSheet("border: none; background: transparent;")
        ts_col = QVBoxLayout(self._todo_section)
        ts_col.setContentsMargins(0, 4, 0, 0)
        ts_col.setSpacing(6)

        sep = QFrame()
        sep.setFixedHeight(1)
        sep.setStyleSheet("border: none; background: rgba(255,255,255,24);")
        ts_col.addWidget(sep)

        self._todo_alert_btn = QPushButton()
        self._todo_alert_btn.setCursor(Qt.PointingHandCursor)
        self._todo_alert_btn.setFixedHeight(28)
        self._todo_alert_btn.setToolTip("Klik untuk langsung melompat ke tanggal tugas paling mendesak")
        self._todo_alert_btn.clicked.connect(self._jump_to_urgent_date)
        self._todo_alert_btn.hide()
        ts_col.addWidget(self._todo_alert_btn)

        todo_head = QHBoxLayout()
        todo_head.setSpacing(6)
        self._todo_title = QLabel("TUGAS")
        self._todo_urgency_pill = QLabel("")
        self._todo_urgency_pill.hide()
        self._todo_count = QLabel("0/0")
        todo_head.addWidget(self._todo_title, 1)
        todo_head.addWidget(self._todo_urgency_pill)
        todo_head.addWidget(self._todo_count)
        ts_col.addLayout(todo_head)

        add_row = QHBoxLayout()
        add_row.setSpacing(5)
        self._todo_icon_btn = QPushButton()
        self._todo_icon_btn.setFixedSize(30, 30)
        self._todo_icon_btn.setCursor(Qt.PointingHandCursor)
        self._todo_icon_btn.setToolTip("Pilih ikon untuk tugas baru")
        self._todo_icon_btn.clicked.connect(self._pick_draft_todo_icon)

        self._todo_input = QLineEdit()
        self._todo_input.setPlaceholderText("Tambah tugas tanggal ini...")
        self._todo_input.returnPressed.connect(self._add_todo)

        self._todo_add_btn = QPushButton()
        self._todo_add_btn.setFixedSize(30, 30)
        self._todo_add_btn.setCursor(Qt.PointingHandCursor)
        self._todo_add_btn.clicked.connect(self._add_todo)

        add_row.addWidget(self._todo_icon_btn)
        add_row.addWidget(self._todo_input, 1)
        add_row.addWidget(self._todo_add_btn)
        ts_col.addLayout(add_row)

        self._todo_err = QLabel("")
        self._todo_err.hide()
        ts_col.addWidget(self._todo_err)

        self._todo_scroll = QScrollArea()
        self._todo_scroll.setWidgetResizable(True)
        self._todo_scroll.setFrameShape(QFrame.NoFrame)
        self._todo_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._todo_scroll.setStyleSheet(
            "QScrollArea { background: transparent; border: none; } "
            "QScrollBar:vertical { background: transparent; width: 5px; margin: 2px 0; } "
            "QScrollBar::handle:vertical { background: rgba(255,255,255,44); border-radius: 2px; min-height: 18px; } "
            "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0px; }"
        )
        self._todo_scroll_host = QWidget()
        self._todo_scroll_host.setStyleSheet("background: transparent; border: none;")
        self._todo_list_col = QVBoxLayout(self._todo_scroll_host)
        self._todo_list_col.setContentsMargins(0, 2, 2, 2)
        self._todo_list_col.setSpacing(6)
        self._todo_scroll.setWidget(self._todo_scroll_host)
        ts_col.addWidget(self._todo_scroll, 1)
        tile.body.addWidget(self._todo_section, 1)

    def _build_favorites_tile(self):
        tile = self._register_tile("favorites", "widget_favorites", (204, 198), (180, 140), (360, 340))
        tile.setAcceptDrops(True)
        tile.dragEnterEvent = self._fav_drag_enter
        tile.dropEvent = self._fav_drop

        head = QHBoxLayout()
        head.setSpacing(6)
        self._fav_title = QLabel("FAVORITES")
        self._fav_add_btn = QPushButton()
        self._fav_add_btn.setFixedSize(22, 22)
        self._fav_add_btn.setCursor(Qt.PointingHandCursor)
        self._fav_add_btn.setToolTip("Tambah aplikasi atau link web ke Favorites (atau drag & drop .exe)")
        self._fav_add_btn.clicked.connect(self._prompt_add_favorite)
        head.addWidget(self._fav_title, 1)
        head.addWidget(self._fav_add_btn)
        tile.body.addLayout(head)

        self._fav_grid = QGridLayout()
        self._fav_grid.setContentsMargins(0, 4, 0, 0)
        self._fav_grid.setSpacing(8)
        tile.body.addLayout(self._fav_grid, 1)

    def _build_searchbar_tile(self):
        tile = self._register_tile("searchbar", "widget_search_bar", (368, 92), (272, 88), (560, 132))

        head = QHBoxLayout()
        head.setContentsMargins(0, 0, 0, 0)
        head.setSpacing(6)
        self._sb_greet_prefix = QLabel("Welcome,")
        self._sb_greet_prefix.setFixedHeight(22)
        self._sb_greet_name = QLabel("")
        self._sb_greet_name.setFixedHeight(22)
        self._sb_greet_name.setAlignment(Qt.AlignCenter)
        self._sb_hint = QLabel("")
        self._sb_hint.setFixedHeight(22)
        self._sb_hint.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        head.addWidget(self._sb_greet_prefix, 0, Qt.AlignVCenter)
        head.addWidget(self._sb_greet_name, 0, Qt.AlignVCenter)
        head.addStretch(1)
        head.addWidget(self._sb_hint, 0, Qt.AlignVCenter)
        tile.body.addLayout(head)

        row = QHBoxLayout()
        row.setSpacing(6)
        self._sb_icon = QLabel()
        self._sb_icon.setFixedSize(16, 16)
        self._sb_input = QLineEdit()
        self._sb_input.setPlaceholderText("Cari aplikasi, hitung 25*4, atau buka link...")
        self._sb_input.textChanged.connect(self._on_searchbar_changed)
        self._sb_input.returnPressed.connect(self._submit_searchbar)

        self._sb_go_btn = QPushButton()
        self._sb_go_btn.setFixedSize(30, 30)
        self._sb_go_btn.setCursor(Qt.PointingHandCursor)
        self._sb_go_btn.setToolTip("Jalankan pencarian atau salin hasil hitung")
        self._sb_go_btn.clicked.connect(self._submit_searchbar)

        row.addWidget(self._sb_icon)
        row.addWidget(self._sb_input, 1)
        row.addWidget(self._sb_go_btn)
        tile.body.addLayout(row)

    def _on_searchbar_changed(self, text: str):
        q = (text or "").strip()
        if not q:
            self._sb_hint.setText("")
            return
        res = safe_eval_math(q)
        if res is not None:
            self._sb_hint.setText(f"= {res}")
            return
        ok_u, _ = is_safe_web_url(q)
        if ok_u and "." in q:
            self._sb_hint.setText("Enter -> Buka Link")
            return
        self._sb_hint.setText("Enter -> Cari")

    def _submit_searchbar(self):
        q = (self._sb_input.text() or "").strip()
        if not q:
            if self._on_open_search:
                self._on_open_search("")
            return
        res = safe_eval_math(q)
        if res is not None:
            QApplication.clipboard().setText(res.replace(",", ""))
            self._sb_hint.setText(f"= {res} (Disalin)")
            return
        ok_u, safe_u = is_safe_web_url(q)
        if ok_u and "." in q:
            open_web_url(safe_u, self._settings)
            self._sb_input.clear()
            self._sb_hint.setText("")
            return
        self._sb_input.clear()
        self._sb_hint.setText("")
        if self._on_open_search:
            self._on_open_search(q)

    @staticmethod
    def _make_web_badge_icon(name: str, url: str) -> QIcon:
        low = (url + " " + name).lower()
        bg_hex, glyph = "#38BDF8", (name.strip()[:1].upper() or "W")
        if "youtube" in low:
            bg_hex, glyph = "#EF4444", "play"
        elif "chatgpt" in low or "openai" in low:
            bg_hex, glyph = "#10A37F", "AI"
        elif "google" in low:
            bg_hex, glyph = "#F59E0B", "G"
        elif "spotify" in low:
            bg_hex, glyph = "#22C55E", "music"
        elif "github" in low:
            bg_hex, glyph = "#334155", "GH"
        elif "discord" in low:
            bg_hex, glyph = "#6366F1", "D"

        sz = 48
        pix = QPixmap(sz, sz)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        p.setRenderHint(QPainter.Antialiasing, True)
        col = QColor(bg_hex)
        p.setPen(QPen(QColor(255, 255, 255, 55), 1.4))
        p.setBrush(col)
        p.drawRoundedRect(QRectF(2, 2, sz - 4, sz - 4), 12, 12)
        if glyph in ("play", "music"):
            sub = theme.draw_vector_icon(glyph, 22, "#FFFFFF")
            p.drawPixmap((sz - 22) // 2, (sz - 22) // 2, sub)
        else:
            p.setPen(QColor("#FFFFFF"))
            p.setFont(QFont(theme.FONT_UI, 16 if len(glyph) == 1 else 13, QFont.Bold))
            p.drawText(QRectF(0, 0, sz, sz), Qt.AlignCenter, glyph)
        p.end()
        return QIcon(pix)

    def _fav_drag_enter(self, event):
        if event.mimeData().hasUrls():
            event.acceptProposedAction()
        else:
            event.ignore()

    def _fav_drop(self, event):
        changed = False
        for url in event.mimeData().urls():
            if not url.isLocalFile():
                continue
            local_path = os.path.abspath(url.toLocalFile())
            ext = os.path.splitext(local_path)[1].lower()
            target = resolve_lnk_target(local_path) if ext == ".lnk" else local_path
            ok, safe_exe = is_safe_local_executable(target)
            if ok:
                name = os.path.splitext(os.path.basename(local_path))[0][:36]
                if self._add_favorite_if_new({"name": name, "path": safe_exe, "aumid": "", "url": "", "icon_path": "", "args": ""}):
                    changed = True
        if changed:
            save_settings(self._settings)
            self._render_favorites()
        event.acceptProposedAction()

    def _add_favorite_if_new(self, item: dict) -> bool:
        favs = self._settings.setdefault("favorite_apps", [])
        url = (item.get("url") or "").strip()
        aumid = (item.get("aumid") or "").strip()
        path = (item.get("path") or "").strip()
        icon_path = (item.get("icon_path") or "").strip()
        name = (item.get("name") or "App")[:48]
        if url:
            ok_u, safe_u = is_safe_web_url(url)
            if not ok_u or any(f.get("url", "").lower() == safe_u.lower() for f in favs):
                return False
            favs.append({"name": name, "path": "", "aumid": "", "url": safe_u, "icon_path": icon_path, "args": ""})
            return True
        if aumid:
            if not is_safe_aumid(aumid) or any(f.get("aumid", "").lower() == aumid.lower() for f in favs):
                return False
            favs.append({"name": name, "path": "", "aumid": aumid, "url": "", "icon_path": icon_path, "args": ""})
            return True
        ok, safe_exe = is_safe_local_executable(path)
        if not ok or any(f.get("path") and os.path.normcase(f["path"]) == os.path.normcase(safe_exe) for f in favs):
            return False
        auto_aumid = resolve_uwp_aumid_for_path(safe_exe, name)
        favs.append({"name": name, "path": safe_exe, "aumid": auto_aumid, "url": "", "icon_path": icon_path, "args": ""})
        return True

    def _prompt_add_favorite(self):
        if self._app_picker_cls is None:
            return
        dlg = self._app_picker_cls(self._tiles["favorites"], allow_uwp=True)
        if dlg.exec() == QDialog.Accepted and dlg.selected_app:
            if self._add_favorite_if_new(dlg.selected_app):
                save_settings(self._settings)
                self._render_favorites()

    def _launch_favorite(self, item: dict):
        url = (item.get("url") or "").strip()
        if url:
            ok_u, safe_u = is_safe_web_url(url)
            if ok_u:
                open_web_url(safe_u, self._settings)
            return
        aumid = (item.get("aumid") or "").strip()
        if aumid and is_safe_aumid(aumid):
            live_wins = list_open_taskbar_windows(os.getpid())
            name_low = (item.get("name") or "").strip().lower()
            for win in live_wins:
                if (win.get("aumid") or "").lower() == aumid.lower() or (name_low and len(name_low) >= 3 and name_low in (win.get("title") or "").lower()):
                    toggle_or_focus_window(win["hwnd"])
                    return
            exp = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "explorer.exe")
            try:
                subprocess.Popen([exp, f"shell:AppsFolder\\{aumid}"], shell=False)
            except OSError:
                pass
            return
        ok, safe_exe = is_safe_local_executable(item.get("path", ""))
        if not ok:
            return
        proc_key = os.path.splitext(os.path.basename(safe_exe))[0].lower()
        for win in list_open_taskbar_windows(os.getpid()):
            if (win.get("proc_name") or "").lower() == proc_key:
                toggle_or_focus_window(win["hwnd"])
                return
        launch_local_executable(safe_exe)

    def _show_fav_item_menu(self, btn: QPushButton, pos, item: dict):
        menu = QMenu(btn)
        act_open = menu.addAction("Buka " + item.get("name", ""))
        act_icon = menu.addAction("Ubah Gambar Ikon...")
        act_reset_icon = menu.addAction("Reset Ikon Bawaan") if item.get("icon_path") else None
        act_add = menu.addAction("Tambah App / Link...")
        act_del = menu.addAction("Hapus dari Favorites")
        chosen = menu.exec(btn.mapToGlobal(pos))
        if chosen == act_open:
            self._launch_favorite(item)
        elif chosen == act_icon:
            img_path, _ = QFileDialog.getOpenFileName(
                self._tiles["favorites"],
                "Pilih Gambar Ikon Shortcut",
                os.path.join(os.path.expanduser("~"), "Downloads"),
                "Gambar (*.png *.jpg *.jpeg *.webp *.ico *.bmp)",
            )
            if img_path:
                cached = import_custom_icon_image(img_path)
                if cached:
                    item["icon_path"] = cached
                    save_settings(self._settings)
                    self._render_favorites()
        elif act_reset_icon is not None and chosen == act_reset_icon:
            item["icon_path"] = ""
            save_settings(self._settings)
            self._render_favorites()
        elif chosen == act_add:
            self._prompt_add_favorite()
        elif chosen == act_del:
            favs = self._settings.get("favorite_apps", [])
            if item in favs:
                favs.remove(item)
                save_settings(self._settings)
                self._render_favorites()

    def _render_favorites(self):
        while self._fav_grid.count():
            it = self._fav_grid.takeAt(0)
            w = it.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        acc = theme.t("accent")
        favs = self._settings.get("favorite_apps", [])
        if not favs:
            empty = QLabel("Klik + atau seret file .exe ke sini")
            empty.setWordWrap(True)
            empty.setAlignment(Qt.AlignCenter)
            empty.setStyleSheet(f"border: none; background: transparent; color: {theme.t('text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 10px;")
            self._fav_grid.addWidget(empty, 0, 0, 1, 3)
            return

        cols = 3
        for idx, item in enumerate(favs[:9]):
            url = (item.get("url") or "").strip()
            aumid = (item.get("aumid") or "").strip()
            path = (item.get("path") or "").strip()
            icon_path = (item.get("icon_path") or "").strip()
            name = item.get("name", "App")
            icon = None
            if icon_path:
                cpix = load_custom_icon_pixmap(icon_path, 64)
                if cpix is not None:
                    icon = QIcon(cpix)
            if icon is None:
                uwp_id = aumid or resolve_uwp_aumid_for_path(path, name)
                if uwp_id:
                    pix = extract_uwp_icon_pixmap(uwp_id, 48)
                    if pix is not None:
                        icon = QIcon(pix)
            if icon is None and url:
                icon = self._make_web_badge_icon(name, url)
            if icon is None and path and os.path.isfile(path):
                icon = self._icon_provider.icon(QFileInfo(path))
            if icon is None:
                icon = QIcon(theme.draw_vector_icon("external", 20, acc))

            f_sc = self._tile_scale("favorites")
            fb_sz = max(42, min(72, int(46 * f_sc)))
            fi_sz = max(24, min(44, int(28 * f_sc)))
            btn = QPushButton()
            btn.setFixedSize(fb_sz, fb_sz)
            btn.setCursor(Qt.PointingHandCursor)
            btn.setIcon(icon)
            btn.setIconSize(QSize(fi_sz, fi_sz))
            btn.setToolTip(f"{name}\n{url}" if url else name)
            btn.setStyleSheet(
                f"QPushButton {{ background: rgba(255,255,255,14); border: 1px solid rgba(255,255,255,26); border-radius: 13px; }} "
                f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(38)}; }}"
            )
            btn.clicked.connect(lambda checked=False, a=item: self._launch_favorite(a))
            btn.setContextMenuPolicy(Qt.CustomContextMenu)
            btn.customContextMenuRequested.connect(lambda pos, b=btn, a=item: self._show_fav_item_menu(b, pos, a))
            self._fav_grid.addWidget(btn, idx // cols, idx % cols, Qt.AlignCenter)

    def _mini_btn(self, kind: str, sz: int, cb, primary: bool = False) -> QPushButton:
        b = QPushButton()
        b.setFixedSize(26 if primary else 24, 26 if primary else 24)
        b.setCursor(Qt.PointingHandCursor)
        b.setProperty("iconKind", kind)
        b.setProperty("iconSz", sz)
        b.setProperty("isPrimary", primary)
        b.clicked.connect(cb)
        return b

    def _safe_screen_bounds(self, avail_override: QRect = None):
        if avail_override is not None:
            avail = avail_override
        else:
            screen = QApplication.primaryScreen()
            avail = screen.availableGeometry() if screen else QRect(0, 0, 1280, 720)
        dock_h = int(self._settings.get("dock_height_px", 52)) if self._settings.get("show_dock", True) else 0
        dock_reserve = (dock_h + 14) if dock_h > 0 else 12
        safe_left = avail.x() + 10
        safe_top = avail.y() + 14
        safe_right = avail.x() + avail.width() - 10
        safe_bottom = max(safe_top + 320, avail.y() + avail.height() - dock_reserve)
        return avail, safe_left, safe_top, safe_right, safe_bottom

    def _clamp_tile_rect(self, key: str, x: int, y: int, w: int, h: int, bounds):
        _avail, safe_left, safe_top, safe_right, safe_bottom = bounds
        tile = self._tiles.get(key)
        min_w, min_h = tile._min_size if tile else (80, 64)
        max_w, max_h = tile._max_size if tile else (600, 680)
        avail_w = max(min_w, safe_right - safe_left)
        avail_h = max(min_h, safe_bottom - safe_top)
        w = max(min_w, min(max_w, min(w, avail_w)))
        h = max(min_h, min(max_h, min(h, avail_h)))
        x = max(safe_left, min(safe_right - w, x))
        y = max(safe_top, min(safe_bottom - h, y))
        return x, y, w, h

    def _default_positions(self, avail_override: QRect = None):
        bounds = self._safe_screen_bounds(avail_override)
        avail, safe_left, safe_top, safe_right, safe_bottom = bounds
        usable_w = safe_right - safe_left
        usable_h = safe_bottom - safe_top
        gap = 8

        if usable_h >= 880 and usable_w >= 1100:
            col_w = 316
            rx = safe_right - col_w - 6
            top_y = safe_top + 2
            cal_h = min(456, max(300, safe_bottom - (top_y + 468)))
            fav_x = max(safe_left, rx - 204 - gap)
            sb_w = 368
            sb_x = avail.x() + (avail.width() - sb_w) // 2
            if sb_x + sb_w > fav_x - gap:
                sb_x = max(safe_left, fav_x - sb_w - gap)
            raw = {
                "clock": (rx, top_y, col_w, 102),
                "weather": (rx, top_y + 110, col_w, 86),
                "system": (rx, top_y + 204, col_w, 134),
                "media": (rx, top_y + 346, 212, 114),
                "battery": (rx + 220, top_y + 346, 96, 114),
                "calendar": (rx, top_y + 468, col_w, cal_h),
                "favorites": (fav_x, top_y, 204, 198),
                "searchbar": (sb_x, top_y + 56, sb_w, 92),
            }
        else:
            col_w = 286 if usable_w >= 1180 else max(248, min(276, int(usable_w * 0.28)))
            rx = safe_right - col_w - 4
            top_y = safe_top + 2
            h_clock, h_weather, h_sys, h_mb = 90, 76, 122, 104
            batt_w = 88
            media_w = max(168, col_w - batt_w - gap)
            y_weather = top_y + h_clock + gap
            y_sys = y_weather + h_weather + gap
            y_mb = y_sys + h_sys + gap
            col1_h = (y_mb + h_mb) - top_y

            c2_w = max(276, col_w)
            c2_x = max(safe_left, rx - c2_w - gap)
            cal_h = max(300, min(max(col1_h, 420), usable_h - 6))

            left_space = (c2_x - gap) - safe_left
            sb_y = top_y + 42
            if left_space >= 240:
                sb_w = min(336, left_space)
                sb_x = safe_left + max(0, (left_space - sb_w) // 2)
                fav_w = min(204, left_space)
                fav_h = max(144, min(192, safe_bottom - (sb_y + 84 + gap)))
                fav_x = sb_x
                fav_y = sb_y + 84 + gap
            else:
                sb_w = min(300, max(240, usable_w - col_w - 24))
                sb_x = safe_left
                fav_w = min(204, col_w)
                fav_h = max(144, min(184, safe_bottom - (y_mb + h_mb + gap)))
                fav_x = rx
                fav_y = y_mb + h_mb + gap

            raw = {
                "clock": (rx, top_y, col_w, h_clock),
                "weather": (rx, y_weather, col_w, h_weather),
                "system": (rx, y_sys, col_w, h_sys),
                "media": (rx, y_mb, media_w, h_mb),
                "battery": (rx + media_w + gap, y_mb, batt_w, h_mb),
                "calendar": (c2_x, top_y, c2_w, cal_h),
                "favorites": (fav_x, fav_y, fav_w, fav_h),
                "searchbar": (sb_x, sb_y, sb_w, 84),
            }

        return {k: self._clamp_tile_rect(k, *vals, bounds) for k, vals in raw.items()}

    def _restore_all_layouts(self):
        if self._settings.get("widget_layout_mode", "snap") == "locked":
            self._apply_locked_stack()
            return
        bounds = self._safe_screen_bounds()
        avail, _safe_left, _safe_top, _safe_right, _safe_bottom = bounds
        defaults = self._default_positions()
        saved = self._settings.get("widget_layouts", {})

        for key, tile in self._tiles.items():
            dx, dy, dw, dh = defaults[key]
            rec = saved.get(key) if isinstance(saved, dict) else None
            if isinstance(rec, dict):
                w = max(tile._min_size[0], min(tile._max_size[0], int(rec.get("w", dw))))
                h = max(tile._min_size[1], min(tile._max_size[1], int(rec.get("h", dh))))
                x = int(rec.get("x", dx))
                y = int(rec.get("y", dy))
                truly_offscreen = (
                    x + 50 < avail.x()
                    or x > avail.x() + avail.width() - 50
                    or y + 40 < avail.y()
                    or y > avail.y() + avail.height() - 40
                )
                if truly_offscreen:
                    x, y, w, h = dx, dy, dw, dh
                else:
                    w = min(w, max(tile._min_size[0], avail.width() - 12))
                    h = min(h, max(tile._min_size[1], avail.height() - 12))
                    x = max(avail.x() + 4, min(avail.x() + avail.width() - w - 4, x))
                    y = max(avail.y() + 4, min(avail.y() + avail.height() - h - 4, y))
            else:
                x, y, w, h = dx, dy, dw, dh
            tile.resize(w, h)
            tile.move(x, y)

    def ensure_on_screen(self):
        self._restore_all_layouts()
        if self._visible_master:
            self.apply_widget_visibility()

    def _is_tile_enabled(self, key: str) -> bool:
        tile = self._tiles[key]
        enabled = bool(self._settings.get(tile.setting_key, True))
        if key == "weather":
            enabled = enabled and bool(self._settings.get("weather_enabled", True))
        return enabled

    def _apply_locked_stack(self):
        bounds = self._safe_screen_bounds()
        avail, safe_left, safe_top, safe_right, safe_bottom = bounds
        usable_w = safe_right - safe_left
        usable_h = safe_bottom - safe_top
        gap = 8

        if usable_h >= 880 and usable_w >= 1100:
            col_w = 316
            rx = safe_right - col_w - 6
            y = safe_top + 2

            for key, h in (("clock", 102), ("weather", 86), ("system", 134)):
                if self._is_tile_enabled(key):
                    x, ty, w, th = self._clamp_tile_rect(key, rx, y, col_w, h, bounds)
                    self._tiles[key].resize(w, th)
                    self._tiles[key].move(x, ty)
                    y = ty + th + gap

            show_m = self._is_tile_enabled("media")
            show_b = self._is_tile_enabled("battery")
            if show_m and show_b:
                mx, my, mw, mh = self._clamp_tile_rect("media", rx, y, 212, 114, bounds)
                bx, by, bw, bh = self._clamp_tile_rect("battery", rx + 220, y, 96, 114, bounds)
                self._tiles["media"].resize(mw, mh)
                self._tiles["media"].move(mx, my)
                self._tiles["battery"].resize(bw, bh)
                self._tiles["battery"].move(bx, by)
                y = my + mh + gap
            elif show_m:
                mx, my, mw, mh = self._clamp_tile_rect("media", rx, y, col_w, 114, bounds)
                self._tiles["media"].resize(mw, mh)
                self._tiles["media"].move(mx, my)
                y = my + mh + gap
            elif show_b:
                bx, by, bw, bh = self._clamp_tile_rect("battery", rx, y, col_w, 114, bounds)
                self._tiles["battery"].resize(bw, bh)
                self._tiles["battery"].move(bx, by)
                y = by + bh + gap

            if self._is_tile_enabled("calendar"):
                cal_h = 456 if self._settings.get("widget_todo", True) else 264
                cal_h = min(cal_h, max(300, safe_bottom - y))
                cx, cy, cw, ch = self._clamp_tile_rect("calendar", rx, y, col_w, cal_h, bounds)
                self._tiles["calendar"].resize(cw, ch)
                self._tiles["calendar"].move(cx, cy)

            fav_x = max(safe_left, rx - 204 - gap)
            if self._is_tile_enabled("favorites"):
                fx, fy, fw, fh = self._clamp_tile_rect("favorites", fav_x, safe_top + 2, 204, 198, bounds)
                self._tiles["favorites"].resize(fw, fh)
                self._tiles["favorites"].move(fx, fy)

            if self._is_tile_enabled("searchbar"):
                sb_w = 368
                sx = avail.x() + (avail.width() - sb_w) // 2
                if self._is_tile_enabled("favorites") and sx + sb_w > fav_x - gap:
                    sx = max(safe_left, fav_x - sb_w - gap)
                sx, sy, sw, sh = self._clamp_tile_rect("searchbar", sx, safe_top + 58, sb_w, 92, bounds)
                self._tiles["searchbar"].resize(sw, sh)
                self._tiles["searchbar"].move(sx, sy)
        else:
            defaults = self._default_positions()
            for key, tile in self._tiles.items():
                if self._is_tile_enabled(key):
                    x, y, w, h = defaults[key]
                    tile.resize(w, h)
                    tile.move(x, y)

    def _other_visible_tiles(self, tile: FloatingWidgetTile):
        return [t for k, t in self._tiles.items() if t is not tile and self._is_tile_enabled(k)]

    def compute_snapped_pos(self, tile: FloatingWidgetTile, x: int, y: int, w: int, h: int):
        gap = 8
        thresh = 26
        best_dx = thresh + 1
        best_dy = thresh + 1
        out_x, out_y = x, y

        for other in self._other_visible_tiles(tile):
            ox, oy, ow, oh = other.x(), other.y(), other.width(), other.height()
            near_v = (y < oy + oh + 160) and (y + h > oy - 160)
            near_h = (x < ox + ow + 160) and (x + w > ox - 160)
            if near_v:
                for cx in (ox, ox + ow - w, ox + ow + gap, ox - w - gap):
                    d = abs(x - cx)
                    if d < best_dx:
                        best_dx = d
                        out_x = cx
            if near_h:
                for cy in (oy, oy + oh - h, oy + oh + gap, oy - h - gap):
                    d = abs(y - cy)
                    if d < best_dy:
                        best_dy = d
                        out_y = cy
        return out_x, out_y

    def compute_snapped_size(self, tile: FloatingWidgetTile, x: int, y: int, w: int, h: int):
        thresh = 18
        out_w, out_h = w, h
        for other in self._other_visible_tiles(tile):
            ow, oh = other.width(), other.height()
            if abs(w - ow) <= thresh:
                out_w = max(tile._min_size[0], min(tile._max_size[0], ow))
            if abs(h - oh) <= thresh:
                out_h = max(tile._min_size[1], min(tile._max_size[1], oh))
            right_target = other.x() + ow
            if abs((x + w) - right_target) <= thresh:
                cand = right_target - x
                if tile._min_size[0] <= cand <= tile._max_size[0]:
                    out_w = cand
        return out_w, out_h

    def snap_and_settle(self, tile: FloatingWidgetTile, resized: bool = False):
        gap = 8
        others = self._other_visible_tiles(tile)
        if not others:
            return
        x, y, w, h = tile.x(), tile.y(), tile.width(), tile.height()
        if not resized:
            x, y = self.compute_snapped_pos(tile, x, y, w, h)

        # Keep snapped cluster tidy: if still overlapping any neighbor, push cleanly to nearest non-overlapping adjacent edge
        for other in others:
            ox, oy, ow, oh = other.x(), other.y(), other.width(), other.height()
            if x < ox + ow + gap and x + w + gap > ox and y < oy + oh + gap and y + h + gap > oy:
                candidates = [
                    (ox, oy + oh + gap),
                    (ox, oy - h - gap),
                    (ox - w - gap, oy),
                    (ox + ow + gap, oy),
                ]
                candidates.sort(key=lambda pt: (pt[0] - x) ** 2 + (pt[1] - y) ** 2)
                x, y = candidates[0]

        # Ensure stays inside screen bounds
        screen = QApplication.primaryScreen()
        if screen:
            avail = screen.availableGeometry()
            x = max(avail.x() + 6, min(avail.right() - w - 6, x))
            y = max(avail.y() + 6, min(avail.bottom() - h - 6, y))
        tile.move(x, y)

    def set_layout_mode(self, mode: str):
        if mode not in ("free", "locked", "snap"):
            return
        self._settings["widget_layout_mode"] = mode
        if mode != "locked":
            self._settings["widgets_locked"] = False
        save_settings(self._settings)
        self._restore_all_layouts()
        self._refresh_lock_badge()
        for tile in self._tiles.values():
            tile.update()

    def _refresh_lock_badge(self):
        mode = self._settings.get("widget_layout_mode", "snap")
        locked = (mode == "locked") or bool(self._settings.get("widgets_locked", False))
        self._quick_lock_btn.setVisible(mode != "locked")
        self._quick_lock_btn.setIcon(
            QIcon(theme.draw_vector_icon("lock" if locked else "unlock", 11, theme.t("warn") if locked else theme.t("text_secondary")))
        )
        self._quick_lock_btn.setStyleSheet(
            f"QPushButton {{ border: none; border-radius: 5px; background: {'rgba(245,158,11,42)' if locked else 'rgba(255,255,255,14)'}; }} "
            "QPushButton:hover { background: rgba(255,255,255,28); }"
        )

    def save_tile_layout(self, tile: FloatingWidgetTile):
        layouts = self._settings.setdefault("widget_layouts", {})
        layouts[tile.widget_key] = {"x": tile.x(), "y": tile.y(), "w": tile.width(), "h": tile.height()}
        save_settings(self._settings)

    def reset_position(self):
        self._settings["widget_layouts"] = {}
        save_settings(self._settings)
        self._apply_locked_stack()
        for tile in self._tiles.values():
            self.save_tile_layout(tile)

    def toggle_pin(self):
        self._settings["widgets_topmost"] = not self._settings.get("widgets_topmost", False)
        save_settings(self._settings)
        for tile in self._tiles.values():
            tile._apply_flags(initial=False)

    def toggle_lock(self):
        if self._settings.get("widget_layout_mode", "snap") == "locked":
            self._settings["widget_layout_mode"] = "snap"
            self._settings["widgets_locked"] = False
        else:
            self._settings["widgets_locked"] = not self._settings.get("widgets_locked", False)
        save_settings(self._settings)
        self._refresh_lock_badge()
        for tile in self._tiles.values():
            tile.update()
        if self._on_lock_changed:
            self._on_lock_changed()

    def show(self):
        self._visible_master = True
        self.apply_widget_visibility()

    def hide(self):
        self._visible_master = False
        for tile in self._tiles.values():
            tile.hide()

    def close(self):
        self._visible_master = False
        for tile in self._tiles.values():
            tile.close()

    def setVisible(self, vis: bool):
        if vis:
            self.show()
        else:
            self.hide()

    def isVisible(self) -> bool:
        return self._visible_master

    def apply_widget_visibility(self):
        self._todo_section.setVisible(bool(self._settings.get("widget_todo", True)))
        if self._settings.get("widget_layout_mode", "snap") == "locked":
            self._apply_locked_stack()
        self._refresh_lock_badge()
        for key, tile in self._tiles.items():
            want = self._visible_master and self._is_tile_enabled(key)
            if want:
                if tile.windowState() & Qt.WindowMinimized:
                    tile.setWindowState(tile.windowState() & ~Qt.WindowMinimized)
                if not tile.isVisible():
                    tile.show()
                tile.update()
            elif tile.isVisible():
                tile.hide()

    def on_tile_resized(self, key: str):
        tile = self._tiles.get(key)
        if tile is None:
            return
        q = round(tile.scale_factor(), 2)
        if self._tile_scales.get(key) == q:
            return
        self._tile_scales[key] = q
        self._apply_tile_typography(key)

    def _tile_scale(self, key: str) -> float:
        tile = self._tiles.get(key)
        return tile.scale_factor() if tile is not None else 1.0

    def _apply_tile_typography(self, key: str):
        role = f"widget:{key}"
        acc = theme.t("accent")
        acc_txt = theme.role_t(role, "accent_text")
        acc_on = theme.t("accent_on")
        tp = theme.role_t(role, "text_primary")
        ts = theme.role_t(role, "text_secondary")
        tm = theme.role_t(role, "text_muted")
        cbg = theme.role_t(role, "chip_bg")
        chov = theme.role_t(role, "chip_hover")
        cbdr = theme.role_t(role, "chip_border")
        sc = self._tile_scale(key)

        if key == "clock":
            self._clock_dot.setStyleSheet(f"background: {acc}; border: none; border-radius: 3px;")
            self._clock_tag.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {10.5 * sc:.1f}px; font-weight: 700;")
            self._digital_lbl.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: {28.0 * sc:.1f}px; font-weight: 700;")
            self._date_lbl.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {12.0 * sc:.1f}px;")
            self._clock_bar.setStyleSheet(f"background: {acc}; border: none; border-radius: 2px;")
            dial_sz = max(56, min(112, int(64 * sc)))
            self._analog.setFixedSize(dial_sz, dial_sz)
        elif key == "weather":
            ico_sz = max(26, min(58, int(30 * sc)))
            self._w_icon.setFixedSize(max(40, ico_sz + 12), max(40, ico_sz + 12))
            self._w_icon.setPixmap(theme.draw_vector_icon(self._last_weather_icon, ico_sz, acc_txt))
            self._w_city.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: {14.0 * sc:.1f}px; font-weight: 700;")
            self._w_cond.setStyleSheet(f"border: none; background: transparent; color: {acc_txt}; font-family: '{theme.FONT_UI}'; font-size: {12.0 * sc:.1f}px; font-weight: 600;")
            self._w_hilo.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: {11.0 * sc:.1f}px;")
            self._w_temp.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: {28.0 * sc:.1f}px; font-weight: 700;")
        elif key == "system":
            self._sys_head.setStyleSheet(f"border: none; background: transparent; color: {tm}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc:.1f}px; font-weight: 700;")
            for rl in self._sys_ring_lbls:
                rl.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc:.1f}px; font-weight: 700;")
            self._ram_gb_lbl.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: {11.0 * sc:.1f}px;")
        elif key == "media":
            art_sz = max(38, min(72, int(44 * sc)))
            self._art_btn.setFixedSize(art_sz, art_sz)
            self._art_btn.setStyleSheet(
                f"QPushButton {{ background: {theme.accent_rgba(24)}; border: 1px solid {theme.accent_rgba(92)}; border-radius: 10px; }} "
                f"QPushButton:hover {{ border-color: {acc}; }}"
            )
            if not self._art_cache_key:
                ic_sz = max(16, int(18 * sc))
                self._art_btn.setIcon(QIcon(theme.draw_vector_icon("music", ic_sz, acc_txt)))
                self._art_btn.setIconSize(QSize(ic_sz, ic_sz))
            self._media_title.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: {12.5 * sc:.1f}px; font-weight: 700;")
            self._media_sub.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc:.1f}px;")
            self._media_time.setStyleSheet(f"border: none; background: transparent; color: {tm}; font-family: '{theme.FONT_MONO}'; font-size: {10.0 * sc:.1f}px;")
            self._media_prog.setStyleSheet(f"border: none; background: {acc}; border-radius: 1px;")
            for b in (self._w_prev_btn, self._w_play_btn, self._w_next_btn):
                prim = bool(b.property("isPrimary"))
                kind = ("pause" if self._media_playing else "play") if prim else b.property("iconKind")
                bsz = max(24, min(38, int((28 if prim else 25) * sc)))
                isz = max(11, min(18, int(12 * sc)))
                b.setFixedSize(bsz, bsz)
                b.setIconSize(QSize(isz, isz))
                rad = bsz // 2
                if prim:
                    b.setIcon(QIcon(theme.draw_vector_icon(kind, isz, acc_on)))
                    b.setStyleSheet(f"QPushButton {{ background: {acc}; border: none; border-radius: {rad}px; }} QPushButton:hover {{ background: {theme.t('accent_soft')}; }}")
                else:
                    b.setIcon(QIcon(theme.draw_vector_icon(kind, isz, tp)))
                    b.setStyleSheet(f"QPushButton {{ background: {cbg}; border: none; border-radius: {rad}px; }} QPushButton:hover {{ background: {chov}; }}")
        elif key == "battery":
            self._batt_pct.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: {13.5 * sc:.1f}px; font-weight: 700;")
            self._batt_mode.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc:.1f}px;")
        elif key == "calendar":
            for nb, k in ((self._cal_prev_btn, "chevron_left"), (self._cal_next_btn, "chevron_right")):
                nb.setIcon(QIcon(theme.draw_vector_icon(k, max(12, int(13 * sc)), ts)))
                nb.setStyleSheet(f"QPushButton {{ background: {cbg}; border: none; border-radius: 7px; }} QPushButton:hover {{ background: {chov}; }}")
            self._cal_title.setStyleSheet(f"border: none; background: transparent; color: {acc_txt}; font-family: '{theme.FONT_UI}'; font-size: {13.5 * sc:.1f}px; font-weight: 700; letter-spacing: 0.4px;")
            self._todo_title.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: {12.5 * sc:.1f}px; font-weight: 700;")
            self._todo_count.setStyleSheet(f"border: none; background: transparent; color: {acc_txt}; font-family: '{theme.FONT_MONO}'; font-size: {12.5 * sc:.1f}px; font-weight: 700;")
            self._draft_todo_icon = str(self._settings.get("todo_default_icon", "task"))
            self._refresh_draft_icon_btn()
            self._todo_input.setStyleSheet(
                f"QLineEdit {{ background: {cbg}; color: {tp}; border: 1px solid {cbdr}; border-radius: 8px; padding: 5px 9px; font-family: '{theme.FONT_UI}'; font-size: {12.5 * sc:.1f}px; }} "
                f"QLineEdit:focus {{ border-color: {acc}; }}"
            )
            self._todo_add_btn.setIcon(QIcon(theme.draw_vector_icon("plus", 14, acc_on)))
            self._todo_add_btn.setStyleSheet(f"QPushButton {{ background: {acc}; border: none; border-radius: 8px; }} QPushButton:hover {{ background: {theme.t('accent_soft')}; }}")
            self._todo_err.setStyleSheet(f"border: none; background: transparent; color: {theme.t('danger')}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc:.1f}px;")
            self._render_calendar()
            self._render_todos()
        elif key == "favorites":
            self._fav_title.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: {11.5 * sc:.1f}px; font-weight: 700; letter-spacing: 0.5px;")
            self._fav_add_btn.setIcon(QIcon(theme.draw_vector_icon("plus", 12, acc_txt)))
            self._fav_add_btn.setStyleSheet(
                f"QPushButton {{ background: {cbg}; border: 1px solid {cbdr}; border-radius: 6px; }} "
                f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(32)}; }}"
            )
            self._render_favorites()
        elif key == "searchbar":
            gname = str(self._settings.get("search_greeting_name") or "User").strip() or "User"
            self._sb_greet_prefix.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_UI}'; font-size: {13.5 * sc:.1f}px; font-weight: 500;")
            self._sb_greet_name.setText(gname)
            self._sb_greet_name.setStyleSheet(
                f"border: none; background: {theme.accent_rgba(30)}; color: {acc_txt}; border-radius: 7px; padding: 1px 8px; "
                f"font-family: '{theme.FONT_UI}'; font-size: {13.5 * sc:.1f}px; font-weight: 700;"
            )
            self._sb_hint.setStyleSheet(f"border: none; background: transparent; color: {acc_txt}; font-family: '{theme.FONT_MONO}'; font-size: {11.0 * sc:.1f}px; font-weight: 700;")
            self._sb_icon.setPixmap(theme.draw_vector_icon("search", max(15, int(16 * sc)), acc_txt))
            self._sb_input.setStyleSheet(
                f"QLineEdit {{ background: {cbg}; color: {tp}; border: 1px solid {cbdr}; "
                f"border-radius: 10px; padding: 5px 10px; font-family: '{theme.FONT_UI}'; font-size: {13.0 * sc:.1f}px; }} "
                f"QLineEdit:focus {{ border-color: {acc}; background: {chov}; }}"
            )
            self._sb_go_btn.setIcon(QIcon(theme.draw_vector_icon("chevron_right", 14, acc_on)))
            self._sb_go_btn.setStyleSheet(f"QPushButton {{ background: {acc}; border: none; border-radius: 10px; }} QPushButton:hover {{ background: {theme.t('accent_soft')}; }}")

    def apply_theme(self):
        for tile in self._tiles.values():
            tile.apply_card_theme()
        self._tile_scales.clear()
        for key in self._tiles:
            self._tile_scales[key] = round(self._tile_scale(key), 2)
            self._apply_tile_typography(key)
        self._refresh_lock_badge()
        self._analog.update()

    @staticmethod
    def _contrast_text(hex_col: str) -> str:
        c = QColor(hex_col)
        lum = 0.299 * c.red() + 0.587 * c.green() + 0.114 * c.blue()
        return "#07090B" if lum > 148 else "#FFFFFF"

    def _todo_urgency_colors(self):
        return {
            "far": str(self._settings.get("todo_color_far") or "#38BDF8"),
            "soon": str(self._settings.get("todo_color_soon") or "#F59E0B"),
            "urgent": str(self._settings.get("todo_color_urgent") or "#F43F5E"),
            "done": theme.t("ok"),
        }

    def _date_todo_urgency(self, date_iso: str):
        tasks = self._settings.get("todos_by_date", {}).get(date_iso) or []
        if not tasks:
            return "none", "", 999, 0, 0
        pending = [t for t in tasks if not t.get("done")]
        colors = self._todo_urgency_colors()
        try:
            days_left = (date.fromisoformat(date_iso) - date.today()).days
        except ValueError:
            days_left = 999
        if not pending:
            return "done", colors["done"], days_left, 0, len(tasks)
        urgent_d = max(0, min(3, int(self._settings.get("todo_urgent_days", 1))))
        soon_d = max(urgent_d + 1, min(14, int(self._settings.get("todo_soon_days", 3))))
        if days_left <= urgent_d:
            return "urgent", colors["urgent"], days_left, len(pending), len(tasks)
        if days_left <= soon_d:
            return "soon", colors["soon"], days_left, len(pending), len(tasks)
        return "far", colors["far"], days_left, len(pending), len(tasks)

    @staticmethod
    def _days_badge_label(days_left: int) -> str:
        if days_left < 0:
            return f"LEWAT {abs(days_left)}H"
        if days_left == 0:
            return "HARI INI"
        if days_left == 1:
            return "BESOK"
        return f"{days_left} HARI"

    def get_upcoming_deadline_summary(self):
        todos_map = self._settings.get("todos_by_date", {})
        if not todos_map:
            return None
        urgent_d = max(0, min(3, int(self._settings.get("todo_urgent_days", 1))))
        soon_d = max(urgent_d + 1, min(14, int(self._settings.get("todo_soon_days", 3))))
        colors = self._todo_urgency_colors()
        today = date.today()

        urgent_items = []
        soon_items = []
        best_date = None
        best_days = 99999

        for d_iso, tasks in todos_map.items():
            pending = [t for t in (tasks or []) if not t.get("done")]
            if not pending:
                continue
            try:
                dl = (date.fromisoformat(d_iso) - today).days
            except ValueError:
                continue
            if dl <= soon_d:
                if dl < best_days:
                    best_days = dl
                    best_date = d_iso
                if dl <= urgent_d:
                    for t in pending:
                        urgent_items.append((dl, d_iso, t.get("text", "")))
                else:
                    for t in pending:
                        soon_items.append((dl, d_iso, t.get("text", "")))

        if not best_date:
            return None

        urgent_items.sort(key=lambda x: x[0])
        soon_items.sort(key=lambda x: x[0])
        if urgent_items:
            level = "urgent"
            color = colors["urgent"]
            tag = self._days_badge_label(best_days)
            banner = f"{len(urgent_items)} tugas mendesak ({tag})"
            samples = [x[2] for x in urgent_items[:3]]
        else:
            level = "soon"
            color = colors["soon"]
            tag = self._days_badge_label(best_days)
            banner = f"{len(soon_items)} tugas dekat ({tag})"
            samples = [x[2] for x in soon_items[:3]]

        return {
            "level": level,
            "color": color,
            "most_urgent_date": best_date,
            "days_left": best_days,
            "urgent_count": len(urgent_items),
            "soon_count": len(soon_items),
            "banner_text": banner,
            "samples": samples,
        }

    def _refresh_draft_icon_btn(self):
        ic = self._draft_todo_icon if self._draft_todo_icon in theme.TODO_ICON_KEYS else "task"
        self._draft_todo_icon = ic
        acc = theme.t("accent")
        self._todo_icon_btn.setIcon(QIcon(theme.draw_vector_icon(ic, 14, acc)))
        self._todo_icon_btn.setIconSize(QSize(14, 14))
        self._todo_icon_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,12); border: 1px solid rgba(255,255,255,26); border-radius: 8px; }} "
            f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(32)}; }}"
        )

    def _open_icon_picker_menu(self, anchor_btn: QPushButton, current_icon: str, on_pick):
        menu = QMenu(anchor_btn)
        acc = theme.t("accent")
        actions = {}
        for key, label in theme.TODO_ICON_OPTIONS:
            prefix = "[Aktif] " if key == current_icon else ""
            act = menu.addAction(QIcon(theme.draw_vector_icon(key, 14, acc if key == current_icon else theme.t("text_primary"))), f"{prefix}{label}")
            actions[act] = key
        chosen = menu.exec(anchor_btn.mapToGlobal(QPoint(0, anchor_btn.height() + 3)))
        if chosen in actions:
            on_pick(actions[chosen])

    def _pick_draft_todo_icon(self):
        def _apply(icon_key: str):
            self._draft_todo_icon = icon_key
            self._settings["todo_default_icon"] = icon_key
            save_settings(self._settings)
            self._refresh_draft_icon_btn()
        self._open_icon_picker_menu(self._todo_icon_btn, self._draft_todo_icon, _apply)

    def _change_task_icon(self, task_id: str, anchor_btn: QPushButton):
        for row in self._settings.get("todos_by_date", {}).get(self._selected_date, []):
            if row.get("id") == task_id:
                cur = row.get("icon") or self._settings.get("todo_default_icon", "task")

                def _apply(icon_key: str):
                    row["icon"] = icon_key
                    save_settings(self._settings)
                    self._render_todos()

                self._open_icon_picker_menu(anchor_btn, cur, _apply)
                return

    def _jump_to_urgent_date(self):
        if not self._urgent_jump_date:
            return
        try:
            dt = date.fromisoformat(self._urgent_jump_date)
        except ValueError:
            return
        self._cal_year, self._cal_month = dt.year, dt.month
        self._selected_date = dt.isoformat()
        self._render_calendar()
        self._render_todos()

    def _refresh_urgency_banner(self):
        if not self._settings.get("todo_show_banner", True):
            self._todo_alert_btn.hide()
            self._urgent_jump_date = None
            return
        summary = self.get_upcoming_deadline_summary()
        if not summary:
            self._todo_alert_btn.hide()
            self._urgent_jump_date = None
            return
        self._urgent_jump_date = summary["most_urgent_date"]
        col = QColor(summary["color"])
        self._todo_alert_btn.setIcon(QIcon(theme.draw_vector_icon("bell", 13, summary["color"])))
        self._todo_alert_btn.setIconSize(QSize(13, 13))
        self._todo_alert_btn.setText(f" {summary['banner_text']}")
        self._todo_alert_btn.setStyleSheet(
            f"QPushButton {{ background: rgba({col.red()}, {col.green()}, {col.blue()}, 32); "
            f"border: 1px solid rgba({col.red()}, {col.green()}, {col.blue()}, 128); border-radius: 8px; "
            f"color: #F5F7F9; font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 700; text-align: left; padding: 0 9px; }} "
            f"QPushButton:hover {{ background: rgba({col.red()}, {col.green()}, {col.blue()}, 54); border-color: {summary['color']}; }}"
        )
        self._todo_alert_btn.show()

    def update_external_events(self, events_map: dict):
        clean = events_map or {}
        sig = tuple((k, tuple((e.get("time", ""), e.get("title", "")) for e in v)) for k, v in sorted(clean.items()))
        if sig == self._ext_events_sig:
            return
        self._ext_events_sig = sig
        self._ext_events = clean
        self._render_calendar()
        self._render_todos()

    def _shift_month(self, delta: int):
        m = self._cal_month + delta
        y = self._cal_year
        if m < 1:
            m, y = 12, y - 1
        elif m > 12:
            m, y = 1, y + 1
        self._cal_year, self._cal_month = y, m
        self._render_calendar()

    def _go_today(self):
        td = date.today()
        self._cal_year, self._cal_month = td.year, td.month
        self._selected_date = td.isoformat()
        self._render_calendar()
        self._render_todos()

    def _select_date(self, date_iso: str):
        self._selected_date = date_iso
        self._todo_err.hide()
        self._render_calendar()
        self._render_todos()

    def _render_calendar(self):
        month_name = date(self._cal_year, self._cal_month, 1).strftime("%B %Y").upper()
        self._cal_title.setText(month_name)
        while self._cal_grid.count():
            item = self._cal_grid.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        today_iso = date.today().isoformat()
        todos_map = self._settings.get("todos_by_date", {})

        cal_sc = self._tile_scale("calendar")
        cal_w = max(28, min(54, int(35 * cal_sc)))
        cal_h = max(22, min(40, int(27 * cal_sc)))
        cal_fs = f"{max(10.5, min(17.0, 12.0 * cal_sc)):.1f}px"
        for c, day_letter in enumerate(("S", "M", "T", "W", "T", "F", "S")):
            lbl = QLabel(day_letter)
            lbl.setAlignment(Qt.AlignCenter)
            clr = theme.role_t("widget:calendar", "text_muted") if c in (0, 6) else theme.role_t("widget:calendar", "text_secondary")
            lbl.setStyleSheet(f"border: none; background: transparent; color: {clr}; font-family: '{theme.FONT_UI}'; font-size: {max(9.5, min(15.0, 11.0 * cal_sc)):.1f}px; font-weight: 700;")
            self._cal_grid.addWidget(lbl, 0, c)

        cal = calendar.Calendar(firstweekday=6)
        for r, week in enumerate(cal.monthdayscalendar(self._cal_year, self._cal_month), start=1):
            for c, day_num in enumerate(week):
                if day_num == 0:
                    continue
                d_iso = f"{self._cal_year:04d}-{self._cal_month:02d}-{day_num:02d}"
                is_sel = (d_iso == self._selected_date)
                is_today = (d_iso == today_iso)
                state, u_hex, days_left, pend_cnt, total_cnt = self._date_todo_urgency(d_iso)
                ext_list = self._ext_events.get(d_iso) or []
                ext_hex = str(self._settings.get("ext_cal_color") or "#2DD4BF")

                has_marker = (state in ("far", "soon", "urgent") or bool(ext_list))
                btn = QPushButton(f"{day_num}•" if (has_marker and not is_sel) else str(day_num))
                btn.setFixedSize(cal_w, cal_h)
                btn.setCursor(Qt.PointingHandCursor)

                if state in ("far", "soon", "urgent"):
                    uc = QColor(u_hex)
                    u_on = self._contrast_text(u_hex)
                    if is_sel:
                        css = (
                            f"QPushButton {{ border: 1.5px solid rgba(255,255,255,215); background: {u_hex}; color: {u_on}; "
                            f"border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }}"
                        )
                    else:
                        css = (
                            f"QPushButton {{ border: 1.5px solid {u_hex}; background: rgba({uc.red()}, {uc.green()}, {uc.blue()}, 48); "
                            f"color: #F8FAFC; border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }} "
                            f"QPushButton:hover {{ background: rgba({uc.red()}, {uc.green()}, {uc.blue()}, 84); }}"
                        )
                    day_tasks = [t.get("text", "") for t in todos_map.get(d_iso, []) if not t.get("done")][:4]
                    tip_lines = [f"{pend_cnt} tugas aktif ({self._days_badge_label(days_left)})"] + [f"- {tx}" for tx in day_tasks]
                    if ext_list:
                        cal_name = self._settings.get("ext_cal_name") or "Kalender Lain"
                        tip_lines.append(f"{cal_name}:")
                        for ev in ext_list[:3]:
                            prefix = f"{ev['time']} " if ev.get("time") else ""
                            tip_lines.append(f"- {prefix}{ev.get('title', '')}")
                    btn.setToolTip("\n".join(tip_lines))
                elif ext_list:
                    ec = QColor(ext_hex)
                    e_on = self._contrast_text(ext_hex)
                    if is_sel:
                        css = (
                            f"QPushButton {{ border: 1.5px solid rgba(255,255,255,215); background: {ext_hex}; color: {e_on}; "
                            f"border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }}"
                        )
                    else:
                        css = (
                            f"QPushButton {{ border: 1.5px solid {ext_hex}; background: rgba({ec.red()}, {ec.green()}, {ec.blue()}, 38); "
                            f"color: #F8FAFC; border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }} "
                            f"QPushButton:hover {{ background: rgba({ec.red()}, {ec.green()}, {ec.blue()}, 72); }}"
                        )
                    cal_name = self._settings.get("ext_cal_name") or "Kalender Lain"
                    tip_lines = [f"{len(ext_list)} jadwal ({cal_name})"]
                    for ev in ext_list[:4]:
                        prefix = f"{ev['time']} " if ev.get("time") else ""
                        tip_lines.append(f"- {prefix}{ev.get('title', '')}")
                    btn.setToolTip("\n".join(tip_lines))
                elif state == "done":
                    dc = QColor(u_hex)
                    if is_sel:
                        css = (
                            f"QPushButton {{ border: 1.5px solid rgba(255,255,255,190); background: {u_hex}; color: {self._contrast_text(u_hex)}; "
                            f"border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }}"
                        )
                    else:
                        css = (
                            f"QPushButton {{ border: 1px solid rgba({dc.red()}, {dc.green()}, {dc.blue()}, 125); "
                            f"background: rgba({dc.red()}, {dc.green()}, {dc.blue()}, 26); color: {theme.role_t('widget:calendar', 'text_primary')}; "
                            f"border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 600; }} "
                            f"QPushButton:hover {{ background: rgba({dc.red()}, {dc.green()}, {dc.blue()}, 54); }}"
                        )
                    btn.setToolTip(f"Semua {total_cnt} tugas selesai")
                elif is_sel:
                    css = f"QPushButton {{ border: none; background: {acc}; color: {acc_on}; border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }}"
                elif is_today:
                    css = f"QPushButton {{ border: 1px solid {acc}; background: {theme.accent_rgba(24)}; color: {theme.role_t('widget:calendar', 'text_primary')}; border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; font-weight: 700; }}"
                else:
                    clr = theme.role_t("widget:calendar", "text_secondary") if c in (0, 6) else theme.role_t("widget:calendar", "text_primary")
                    css = f"QPushButton {{ border: none; background: transparent; color: {clr}; border-radius: 7px; font-family: '{theme.FONT_MONO}'; font-size: {cal_fs}; }} QPushButton:hover {{ background: {theme.role_t('widget:calendar', 'chip_hover')}; }}"
                btn.setStyleSheet(css)
                btn.clicked.connect(lambda checked=False, iso=d_iso: self._select_date(iso))
                self._cal_grid.addWidget(btn, r, c, Qt.AlignCenter)

    def _add_todo(self):
        ok, res = validate_todo_text(self._todo_input.text())
        if not ok:
            self._todo_err.setText(res)
            self._todo_err.show()
            return
        self._todo_err.hide()
        todos_map = self._settings.setdefault("todos_by_date", {})
        todos_map.setdefault(self._selected_date, []).append({
            "id": uuid.uuid4().hex[:10],
            "text": res,
            "done": False,
            "icon": self._draft_todo_icon,
        })
        save_settings(self._settings)
        self._todo_input.clear()
        self._render_calendar()
        self._render_todos()
        if self._on_todo_changed:
            self._on_todo_changed(self._selected_date)

    def _toggle_todo(self, task_id: str):
        for row in self._settings.get("todos_by_date", {}).get(self._selected_date, []):
            if row.get("id") == task_id:
                row["done"] = not row.get("done", False)
                save_settings(self._settings)
                self._render_calendar()
                self._render_todos()
                return

    def _delete_todo(self, task_id: str):
        todos_map = self._settings.get("todos_by_date", {})
        day_list = todos_map.get(self._selected_date, [])
        for row in list(day_list):
            if row.get("id") == task_id:
                day_list.remove(row)
                if not day_list:
                    todos_map.pop(self._selected_date, None)
                save_settings(self._settings)
                self._render_calendar()
                self._render_todos()
                return

    def _render_todos(self):
        self._refresh_urgency_banner()
        while self._todo_list_col.count():
            item = self._todo_list_col.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        try:
            dt = date.fromisoformat(self._selected_date)
            label_dt = "HARI INI" if dt == date.today() else dt.strftime("%d %b").upper()
        except ValueError:
            label_dt = self._selected_date

        day_list = self._settings.get("todos_by_date", {}).get(self._selected_date, [])
        done_cnt = sum(1 for t in day_list if t.get("done"))
        self._todo_title.setText(f"TO-DO  -  {label_dt}")
        self._todo_count.setText(f"{done_cnt}/{len(day_list)}")

        state, u_hex, days_left, _pend, _tot = self._date_todo_urgency(self._selected_date)
        if state in ("far", "soon", "urgent", "done"):
            uc = QColor(u_hex)
            pill_txt = "SELESAI" if state == "done" else self._days_badge_label(days_left)
            self._todo_urgency_pill.setText(pill_txt)
            self._todo_urgency_pill.setStyleSheet(
                f"background: rgba({uc.red()}, {uc.green()}, {uc.blue()}, 34); "
                f"border: 1px solid rgba({uc.red()}, {uc.green()}, {uc.blue()}, 140); "
                f"border-radius: 6px; padding: 2px 7px; color: {u_hex}; "
                f"font-family: '{theme.FONT_MONO}'; font-size: 10px; font-weight: 700;"
            )
            self._todo_urgency_pill.show()
        else:
            self._todo_urgency_pill.hide()

        ext_list = self._ext_events.get(self._selected_date) or []
        if ext_list:
            ext_hex = str(self._settings.get("ext_cal_color") or "#2DD4BF")
            ec = QColor(ext_hex)
            cal_tag = (self._settings.get("ext_cal_name") or "Kalender")[:12]
            for ev in ext_list[:3]:
                erow = QFrame()
                erow.setStyleSheet(
                    f"QFrame {{ background: rgba({ec.red()}, {ec.green()}, {ec.blue()}, 22); "
                    f"border: 1px solid rgba({ec.red()}, {ec.green()}, {ec.blue()}, 78); border-radius: 8px; }}"
                )
                el = QHBoxLayout(erow)
                el.setContentsMargins(7, 5, 7, 5)
                el.setSpacing(6)
                eico = QLabel()
                eico.setPixmap(theme.draw_vector_icon("globe", 13, ext_hex))
                eico.setStyleSheet("border: none; background: transparent;")
                prefix = f"{ev['time']}  " if ev.get("time") else ""
                etxt = QLabel(f"{prefix}{ev.get('title', '')}")
                etxt.setWordWrap(True)
                etxt.setStyleSheet(f"border: none; background: transparent; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 600;")
                ebadge = QLabel(cal_tag)
                ebadge.setStyleSheet(f"border: none; background: transparent; color: {ext_hex}; font-family: '{theme.FONT_MONO}'; font-size: 10px; font-weight: 700;")
                el.addWidget(eico)
                el.addWidget(etxt, 1)
                el.addWidget(ebadge)
                self._todo_list_col.addWidget(erow)

        if not day_list and not ext_list:
            empty = QLabel("Belum ada tugas atau jadwal di tanggal ini.")
            empty.setStyleSheet(f"border: none; background: transparent; color: {theme.role_t('widget:calendar', 'text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; padding: 3px;")
            self._todo_list_col.addWidget(empty)
            self._todo_list_col.addStretch(1)
            return
        if not day_list:
            self._todo_list_col.addStretch(1)
            return

        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        default_icon = str(self._settings.get("todo_default_icon", "task"))
        row_tint_hex = u_hex if state in ("far", "soon", "urgent") else acc

        for task in day_list[:5]:
            done = bool(task.get("done"))
            task_icon = task.get("icon") or default_icon
            if task_icon not in theme.TODO_ICON_KEYS:
                task_icon = "task"
            rc = QColor(row_tint_hex)

            row_w = QFrame()
            row_w.setStyleSheet(
                f"QFrame {{ background: rgba({rc.red()}, {rc.green()}, {rc.blue()}, {14 if not done else 8}); "
                f"border: 1px solid rgba({rc.red()}, {rc.green()}, {rc.blue()}, {46 if not done else 18}); border-radius: 8px; }}"
            )
            r = QHBoxLayout(row_w)
            r.setContentsMargins(6, 5, 5, 5)
            r.setSpacing(6)

            chk = QPushButton()
            chk.setFixedSize(18, 18)
            chk.setCursor(Qt.PointingHandCursor)
            chk.setToolTip("Tandai selesai / belum selesai")
            if done:
                chk.setIcon(QIcon(theme.draw_vector_icon("check", 11, acc_on)))
                chk.setStyleSheet(f"QPushButton {{ background: {acc}; border: none; border-radius: 5px; }}")
            else:
                chk.setStyleSheet(f"QPushButton {{ background: transparent; border: 1px solid {theme.role_t('widget:calendar', 'chip_border')}; border-radius: 5px; }} QPushButton:hover {{ border-color: {row_tint_hex}; }}")
            chk.clicked.connect(lambda checked=False, tid=task["id"]: self._toggle_todo(tid))

            ico_btn = QPushButton()
            ico_btn.setFixedSize(22, 22)
            ico_btn.setCursor(Qt.PointingHandCursor)
            ico_btn.setToolTip("Klik untuk mengganti ikon tugas ini")
            ico_col = theme.role_t("widget:calendar", "text_muted") if done else row_tint_hex
            ico_btn.setIcon(QIcon(theme.draw_vector_icon(task_icon, 14, ico_col)))
            ico_btn.setIconSize(QSize(14, 14))
            ico_btn.setStyleSheet(
                "QPushButton { background: transparent; border: none; border-radius: 5px; } "
                f"QPushButton:hover {{ background: {theme.role_t('widget:calendar', 'chip_hover')}; }}"
            )
            ico_btn.clicked.connect(lambda checked=False, tid=task["id"], b=ico_btn: self._change_task_icon(tid, b))

            txt = QLabel(task["text"])
            txt.setWordWrap(True)
            txt.setStyleSheet(
                f"border: none; background: transparent; color: {theme.role_t('widget:calendar', 'text_muted') if done else theme.role_t('widget:calendar', 'text_primary')}; "
                f"font-family: '{theme.FONT_UI}'; font-size: 12.5px; text-decoration: {'line-through' if done else 'none'};"
            )

            del_b = QPushButton()
            del_b.setFixedSize(20, 20)
            del_b.setCursor(Qt.PointingHandCursor)
            del_b.setIcon(QIcon(theme.draw_vector_icon("close", 10, theme.role_t("widget:calendar", "text_muted"))))
            del_b.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(244,63,94,55); }")
            del_b.clicked.connect(lambda checked=False, tid=task["id"]: self._delete_todo(tid))

            r.addWidget(chk)
            r.addWidget(ico_btn)
            r.addWidget(txt, 1)
            r.addWidget(del_b)
            self._todo_list_col.addWidget(row_w)
        self._todo_list_col.addStretch(1)

    def _toggle_media_play(self):
        if self._smtc:
            self._smtc.toggle_play_pause()
            self._media_playing = not self._media_playing
            self._w_play_btn.setIcon(QIcon(theme.draw_vector_icon("pause" if self._media_playing else "play", 11, theme.t("accent_on"))))

    def update_weather(self, wsnap):
        if wsnap and wsnap.ready:
            self._last_weather_icon = wsnap.icon_kind
            sc = self._tile_scale("weather")
            ico_sz = max(26, min(58, int(30 * sc)))
            self._w_icon.setPixmap(theme.draw_vector_icon(wsnap.icon_kind, ico_sz, theme.t("accent")))
            self._w_city.setText(wsnap.city or "Lokasi Anda")
            self._w_cond.setText(f"{wsnap.condition}  |  {wsnap.humidity}%")
            self._w_hilo.setText(f"Min {wsnap.low_c:.0f}°  /  Max {wsnap.high_c:.0f}°")
            self._w_temp.setText(f"{wsnap.temp_c:.0f}°")
        else:
            self._w_cond.setText("Memuat cuaca...")

    def update_snapshot(self, snap, active_media=None):
        now = datetime.now()
        self._analog.update()
        self._digital_lbl.setText(now.strftime("%H:%M"))
        self._date_lbl.setText(now.strftime("%a, %b %d"))
        track_w = max(80, self._tiles["clock"].width() - 120)
        self._clock_bar.setFixedWidth(max(4, int(track_w * (now.second / 59.0))))

        acc = theme.t("accent")
        cpu_c = theme.t("danger") if snap.cpu_percent >= 80 else (theme.t("warn") if snap.cpu_percent >= 55 else acc)
        gpu_c = theme.t("danger") if snap.gpu_percent >= 85 else (theme.t("warn") if snap.gpu_percent >= 60 else theme.t("ok"))
        ram_c = theme.t("danger") if snap.ram_percent >= 85 else (theme.t("warn") if snap.ram_percent >= 70 else theme.t("accent_soft"))
        self._cpu_ring.set_value(snap.cpu_percent, cpu_c)
        self._gpu_ring.set_value(snap.gpu_percent, gpu_c)
        self._ram_ring.set_value(snap.ram_percent, ram_c)
        cpu_t = getattr(snap, "cpu_temp_c", None)
        gpu_t = getattr(snap, "gpu_temp_c", None)
        cpu_txt = f"CPU · {cpu_t:.0f}°C" if cpu_t is not None else "CPU"
        gpu_txt = f"GPU · {gpu_t:.0f}°C" if gpu_t is not None else "GPU"
        if self._cpu_lbl.text() != cpu_txt:
            self._cpu_lbl.setText(cpu_txt)
        if self._gpu_lbl.text() != gpu_txt:
            self._gpu_lbl.setText(gpu_txt)
        sys_ts = theme.role_t("widget:system", "text_secondary")
        sc_sys = self._tile_scale("system")
        if not hasattr(self, "_sys_lbl_style_cache"):
            self._sys_lbl_style_cache = {}
        for k_lbl, lbl_w, temp_v in (("cpu", self._cpu_lbl, cpu_t), ("gpu", self._gpu_lbl, gpu_t)):
            t_col = theme.t("danger") if (temp_v is not None and temp_v >= 85.0) else (theme.t("warn") if (temp_v is not None and temp_v >= 75.0) else sys_ts)
            style_sig = (t_col, round(sc_sys, 2))
            if self._sys_lbl_style_cache.get(k_lbl) != style_sig:
                self._sys_lbl_style_cache[k_lbl] = style_sig
                lbl_w.setStyleSheet(f"border: none; background: transparent; color: {t_col}; font-family: '{theme.FONT_UI}'; font-size: {11.0 * sc_sys:.1f}px; font-weight: 700;")
        self._ram_gb_lbl.setText(f"RAM {snap.ram_used_gb:.1f}/{snap.ram_total_gb:.0f}GB  |  {snap.gpu_detail}")
        tip_parts = [f"CPU {snap.cpu_percent:.0f}%" + (f" ({cpu_t:.0f}°C)" if cpu_t is not None else "")]
        tip_parts.append(f"{snap.gpu_detail}" + (f" ({gpu_t:.0f}°C)" if gpu_t is not None else ""))
        tip_parts.append(f"RAM {snap.ram_used_gb:.1f}/{snap.ram_total_gb:.0f} GB")
        self._tiles["system"].setToolTip("  |  ".join(tip_parts))

        if snap.has_battery:
            b_clr = theme.t("danger") if (snap.battery_percent <= 20 and not snap.is_charging) else theme.t("ok")
            self._batt_ring.set_value(float(snap.battery_percent), b_clr)
            self._batt_pct.setText(f"{snap.battery_percent}%")
            if snap.is_charging:
                self._batt_mode.setText("Penuh" if snap.battery_percent >= 100 else "Mengisi")
            else:
                self._batt_mode.setText("Baterai")
        else:
            self._batt_ring.set_value(100.0, acc)
            self._batt_pct.setText("AC")
            self._batt_mode.setText("Listrik")

        batt_sig = (snap.has_battery, snap.battery_percent, snap.is_charging)
        if getattr(self, "_last_batt_sig", None) != batt_sig:
            self._last_batt_sig = batt_sig
            self._tiles["battery"].update()

        if active_media is not None:
            self._media_playing = active_media.is_playing
            self._media_title.setText(active_media.title[:22])
            self._media_sub.setText((active_media.artist or active_media.app_name)[:22])
            mw = max(80, self._media_track.width())
            cur_pos = active_media.live_position()
            if active_media.duration_sec > 0:
                self._media_time.setText(f"{format_duration(cur_pos)} / {format_duration(active_media.duration_sec)}")
                ratio = max(0.0, min(1.0, cur_pos / active_media.duration_sec))
                self._media_prog.setFixedWidth(max(2, int(round(mw * ratio))))
            else:
                self._media_time.setText(format_duration(cur_pos))
                self._media_prog.setFixedWidth(2)

            art_key = f"{active_media.app_id}|{active_media.artist}|{active_media.title}|{len(active_media.thumbnail_bytes)}"
            if art_key != self._art_cache_key:
                self._art_cache_key = art_key
                if active_media.thumbnail_bytes:
                    raw = QPixmap()
                    if raw.loadFromData(active_media.thumbnail_bytes):
                        scaled = raw.scaled(76, 76, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
                        rounded = QPixmap(76, 76)
                        rounded.fill(Qt.transparent)
                        rp = QPainter(rounded)
                        rp.setRenderHint(QPainter.Antialiasing, True)
                        path = QPainterPath()
                        path.addRoundedRect(QRectF(0, 0, 76, 76), 16, 16)
                        rp.setClipPath(path)
                        rp.drawPixmap(0, 0, scaled)
                        rp.end()
                        self._art_btn.setIcon(QIcon(rounded))
                        self._art_btn.setIconSize(QSize(36, 36))
                    else:
                        self._art_btn.setIcon(QIcon(theme.draw_vector_icon("music", 16, acc)))
                        self._art_btn.setIconSize(QSize(16, 16))
                else:
                    self._art_btn.setIcon(QIcon(theme.draw_vector_icon("music", 16, acc)))
                    self._art_btn.setIconSize(QSize(16, 16))
        else:
            self._media_playing = False
            self._media_title.setText(self._settings.get("music_player_name") or "Tidak ada lagu")
            self._media_sub.setText("Siap diputar")
            self._media_time.setText("00:00 / 00:00")
            self._media_prog.setFixedWidth(2)
            if self._art_cache_key:
                self._art_cache_key = ""
                self._art_btn.setIcon(QIcon(theme.draw_vector_icon("music", 16, acc)))
                self._art_btn.setIconSize(QSize(16, 16))

        self._w_play_btn.setIcon(QIcon(theme.draw_vector_icon("pause" if self._media_playing else "play", 11, theme.t("accent_on"))))
