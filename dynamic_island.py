from datetime import datetime
import math
import os
import time
from PySide6.QtCore import QEasingCurve, QFileInfo, QMimeData, QParallelAnimationGroup, QPoint, QPointF, QPropertyAnimation, QRect, QRectF, QSize, Qt, QTimer, QUrl
from PySide6.QtGui import QColor, QConicalGradient, QCursor, QDrag, QFont, QFontMetrics, QIcon, QLinearGradient, QPainter, QPainterPath, QPen, QPixmap, QRadialGradient, QRegion
from PySide6.QtWidgets import (
    QApplication,
    QFileIconProvider,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMenu,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QSlider,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)
from audio_control import (
    E_CAPTURE,
    E_RENDER,
    get_active_audio_app_name,
    list_app_audio_sessions,
    list_audio_devices,
    set_app_session_mute,
    set_app_session_volume,
    set_default_audio_device,
)
from clipboard_store import IMAGE_EXTS
from media_control import format_duration
from settings_store import save_settings
import theme
from win32_native import hide_from_alt_tab, raise_window_topmost

HANDLE_W, HANDLE_H = 116, 16
IDLE_COLLAPSED_W, IDLE_COLLAPSED_H = 122, 32
MEDIA_COLLAPSED_W, MEDIA_COLLAPSED_H = 318, 38
EXPANDED_DUAL_W = 556
EXPANDED_SINGLE_W = 404
EXPANDED_MEDIA_H = 216
EXPANDED_CLIP_H = 246
EXPANDED_AUDIO_W = 468
EXPANDED_AUDIO_H = 312
EXPANDED_IDLE_H = 212
AUDIO_PEAK_THRESHOLD = 0.003
AUDIO_HOLD_SECONDS = 5.0


def _format_speed(bps: float) -> str:
    if bps >= 1024.0 * 1024.0:
        return f"{bps / (1024.0 * 1024.0):.1f} MB/s"
    if bps >= 1024.0:
        return f"{bps / 1024.0:.0f} KB/s"
    return "0.0 MB/s"


class IslandCapsuleFrame(QFrame):
    def __init__(self, parent=None):
        super().__init__(parent)
        self._radius = 26.0
        self._transparent = False
        self._drop_glow = False
        self._surface_style = "solid"
        self._bg_color_hex = ""
        self.setAttribute(Qt.WA_TranslucentBackground, True)

    def set_surface(self, surface_style: str, bg_color_hex: str = ""):
        self._surface_style = "glass" if surface_style == "glass" else "solid"
        self._bg_color_hex = (bg_color_hex or "").strip()
        self.update()

    def configure(self, radius: float, transparent: bool, drop_glow: bool = False):
        self._radius = float(radius)
        self._transparent = bool(transparent)
        self._drop_glow = bool(drop_glow)
        self.update()

    def resolved_base_rgb(self):
        if self._bg_color_hex:
            c = QColor(self._bg_color_hex)
            if c.isValid():
                return c.red(), c.green(), c.blue()
        if self._surface_style == "glass":
            return theme.t("surface_rgb")
        return (8, 10, 12)

    def is_light_surface(self) -> bool:
        r, g, b = self.resolved_base_rgb()
        lum = 0.299 * r + 0.587 * g + 0.114 * b
        return lum > 158

    def paintEvent(self, event):
        if self._transparent:
            return
        w, h = float(self.width()), float(self.height())
        if w < 4 or h < 4:
            return
        rad = min(self._radius, h / 2.0, w / 2.0)
        acc = QColor(theme.t("accent"))
        acc_soft = QColor(theme.t("accent_soft"))
        r, g, b = self.resolved_base_rgb()
        is_glass = (self._surface_style == "glass")

        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)

        rect = QRectF(1.2, 1.2, w - 2.4, h - 2.4)
        path = QPainterPath()
        path.addRoundedRect(rect, rad, rad)

        bg = QLinearGradient(0, 0, 0, h)
        base_a = 254
        if is_glass:
            base_a = max(0, min(246, int(theme.t("glass_alpha"))))
            top_boost = min(12, base_a // 2)
            bot_boost = min(16, base_a // 2)
            bg.setColorAt(0.0, QColor(min(255, r + 16), min(255, g + 18), min(255, b + 20), min(250, base_a + top_boost)))
            bg.setColorAt(0.48, QColor(r, g, b, base_a))
            bg.setColorAt(1.0, QColor(max(0, r - 6), max(0, g - 6), max(0, b - 6), min(252, base_a + bot_boost)))
        else:
            bg.setColorAt(0.0, QColor(min(255, r + 8), min(255, g + 8), min(255, b + 8), 252))
            bg.setColorAt(0.55, QColor(r, g, b, 254))
            bg.setColorAt(1.0, QColor(max(0, r - 6), max(0, g - 6), max(0, b - 6), 255))
        p.fillPath(path, bg)

        if theme.t("glass_sheen"):
            p.save()
            p.setClipPath(path)
            if is_glass:
                if base_a > 0:
                    sheen_scale = min(1.0, base_a / 110.0)
                    sheen = QLinearGradient(0, 0, 0, h * 0.48)
                    sheen.setColorAt(0.0, QColor(255, 255, 255, int(round((48 if self._drop_glow else 38) * sheen_scale))))
                    sheen.setColorAt(0.42, QColor(255, 255, 255, int(round(10 * sheen_scale))))
                    sheen.setColorAt(1.0, QColor(255, 255, 255, 0))
                    p.fillRect(QRectF(0, 0, w, h * 0.48), sheen)

                    glow = QRadialGradient(QPointF(w * 0.5, 0.0), max(w * 0.46, 72.0))
                    glow.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), int(round((46 if self._drop_glow else 24) * sheen_scale))))
                    glow.setColorAt(1.0, QColor(acc.red(), acc.green(), acc.blue(), 0))
                    p.fillRect(QRectF(0, 0, w, h), glow)
            else:
                sheen = QLinearGradient(0, 0, 0, h * 0.34)
                sheen.setColorAt(0.0, QColor(255, 255, 255, 24))
                sheen.setColorAt(1.0, QColor(255, 255, 255, 0))
                p.fillRect(QRectF(0, 0, w, h * 0.34), sheen)
            p.restore()

        p.setBrush(Qt.NoBrush)
        if is_glass and not self._drop_glow:
            rim = QLinearGradient(0, 0, 0, h)
            rim.setColorAt(0.0, QColor(255, 255, 255, 118))
            rim.setColorAt(0.5, QColor(acc.red(), acc.green(), acc.blue(), 135))
            rim.setColorAt(1.0, QColor(acc_soft.red(), acc_soft.green(), acc_soft.blue(), 95))
            p.setPen(QPen(rim, 1.35))
        else:
            rim = QLinearGradient(0, 0, w, h)
            rim_a = 245 if self._drop_glow else 210
            rim.setColorAt(0.0, QColor(acc_soft.red(), acc_soft.green(), acc_soft.blue(), rim_a))
            rim.setColorAt(0.5, QColor(acc.red(), acc.green(), acc.blue(), rim_a))
            rim.setColorAt(1.0, QColor(acc_soft.red(), acc_soft.green(), acc_soft.blue(), rim_a))
            p.setPen(QPen(rim, 1.8 if self._drop_glow else 1.5))
        p.drawPath(path)
        p.end()


class VinylDiscOrb(QWidget):
    def __init__(self, size: int = 24):
        super().__init__()
        self.setFixedSize(size, size)
        self._angle = 0.0
        self._playing = False
        self._cover = None
        self._cover_key = ""
        self._timer = QTimer(self)
        self._timer.setInterval(180)
        self._timer.timeout.connect(self._tick)

    def set_cover_bytes(self, data: bytes, cache_key: str):
        if cache_key == self._cover_key:
            return
        self._cover_key = cache_key
        if data:
            pix = QPixmap()
            if pix.loadFromData(data):
                s = self.width() * 2
                self._cover = pix.scaled(s, s, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
                self._timer.stop()
                self.update()
                return
        self._cover = None
        if self._playing:
            self._timer.start()
        self.update()

    def set_playing(self, playing: bool):
        if self._playing != playing:
            self._playing = playing
            if playing and self._cover is None:
                self._timer.start()
            else:
                self._timer.stop()
                self.update()

    def _tick(self):
        self._angle = (self._angle + 18.0) % 360.0
        self.update()

    def paintEvent(self, event):
        s = float(self.width())
        cx, cy = s / 2.0, s / 2.0
        acc = QColor(theme.t("accent"))
        acc_soft = QColor(theme.t("accent_soft"))

        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setRenderHint(QPainter.SmoothPixmapTransform, True)

        if self._cover is not None:
            r = s * 0.24
            clip = QPainterPath()
            clip.addRoundedRect(QRectF(1.0, 1.0, s - 2.0, s - 2.0), r, r)
            p.setClipPath(clip)
            p.drawPixmap(QRectF(1.0, 1.0, s - 2.0, s - 2.0), self._cover, QRectF(0, 0, self._cover.width(), self._cover.height()))
            p.setClipping(False)
            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(QColor(255, 255, 255, 42), 1.0))
            p.drawRoundedRect(QRectF(1.0, 1.0, s - 2.0, s - 2.0), r, r)
            p.end()
            return

        grad = QConicalGradient(QPointF(cx, cy), self._angle)
        grad.setColorAt(0.0, acc)
        grad.setColorAt(0.5, acc_soft)
        grad.setColorAt(1.0, acc)

        p.setBrush(QColor(16, 19, 22))
        p.setPen(QPen(grad, max(1.6, s * 0.085)))
        pad = max(1.5, s * 0.08)
        p.drawEllipse(QRectF(pad, pad, s - 2 * pad, s - 2 * pad))

        p.setPen(QPen(QColor(255, 255, 255, 38), 0.9))
        p.setBrush(Qt.NoBrush)
        p.drawEllipse(QPointF(cx, cy), s * 0.28, s * 0.28)

        p.setPen(Qt.NoPen)
        p.setBrush(acc if self._playing else QColor(148, 163, 184))
        p.drawEllipse(QPointF(cx, cy), s * 0.12, s * 0.12)
        p.end()


class LiveSpectrumWidget(QWidget):
    def __init__(self):
        super().__init__()
        self.setFixedSize(26, 18)
        self._phase = 0.0
        self._energy = 0.55
        self._active = False
        self._timer = QTimer(self)
        self._timer.setInterval(180)
        self._timer.timeout.connect(self._step)

    def set_active(self, active: bool, energy: float = 0.6):
        self._energy = max(0.32, min(1.0, energy))
        if self._active != active:
            self._active = active
            if active:
                self._timer.start()
            else:
                self._timer.stop()
                self.update()

    def _step(self):
        self._phase += 0.78
        self.update()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setPen(Qt.NoPen)

        acc = QColor(theme.t("accent"))
        acc_soft = QColor(theme.t("accent_soft"))
        grad = QLinearGradient(0, 0, 26, 18)
        grad.setColorAt(0.0, acc)
        grad.setColorAt(1.0, acc_soft)
        p.setBrush(grad if self._active else QColor(theme.t("text_muted")))

        bar_w = 2.8
        gap = 2.4
        offsets = (0.0, 1.3, 2.6, 3.9, 5.2)
        for i, off in enumerate(offsets):
            wave = 0.28 + 0.72 * abs(math.sin(self._phase + off)) if self._active else 0.20
            h = max(3.0, 15.5 * wave * self._energy)
            x = i * (bar_w + gap)
            y = (18.0 - h) / 2.0
            p.drawRoundedRect(QRectF(x, y, bar_w, h), 1.4, 1.4)
        p.end()


class CenterHairlineDivider(QWidget):
    def __init__(self, parent=None):
        super().__init__(parent)
        self._light_bg = False
        self.setFixedWidth(3)
        self.setAttribute(Qt.WA_TransparentForMouseEvents, True)

    def set_light_surface(self, is_light: bool):
        self._light_bg = bool(is_light)
        self.update()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        h = float(self.height())
        if h <= 16:
            p.end()
            return
        y1 = h * 0.22
        y2 = h * 0.78
        c = 15 if self._light_bg else 255
        grad = QLinearGradient(0.0, y1, 0.0, y2)
        grad.setColorAt(0.0, QColor(c, c, c, 0))
        grad.setColorAt(0.24, QColor(c, c, c, 68))
        grad.setColorAt(0.76, QColor(c, c, c, 68))
        grad.setColorAt(1.0, QColor(c, c, c, 0))
        pen = QPen(grad, 1.0)
        pen.setCapStyle(Qt.RoundCap)
        p.setPen(pen)
        p.drawLine(QPointF(1.5, y1), QPointF(1.5, y2))
        p.end()


class MiniStatIcon(QWidget):
    def __init__(self, parent=None):
        super().__init__(parent)
        self._percent = 100.0
        self._has_battery = True
        self._charging = False
        self._light_bg = False
        self.setFixedSize(23, 14)

    def set_state(self, percent: float, has_battery: bool, charging: bool = False):
        p = max(0.0, min(100.0, float(percent)))
        hb = bool(has_battery)
        ch = bool(charging)
        if abs(p - self._percent) >= 0.5 or hb != self._has_battery or ch != self._charging:
            self._percent = p
            self._has_battery = hb
            self._charging = ch
            self.update()

    def set_light_surface(self, is_light: bool):
        lb = bool(is_light)
        if lb != self._light_bg:
            self._light_bg = lb
            self.update()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        fg_hex = "#101418" if self._light_bg else theme.t("text_primary")
        if not self._has_battery:
            pix = theme.draw_vector_icon("cpu", 13, fg_hex)
            p.drawPixmap((self.width() - pix.width()) // 2, (self.height() - pix.height()) // 2, pix)
            p.end()
            return

        fg = QColor(fg_hex)
        rim = QColor(fg.red(), fg.green(), fg.blue(), 190)
        body = QRectF(1.0, 1.8, 17.6, 10.4)
        p.setPen(QPen(rim, 1.25))
        p.setBrush(Qt.NoBrush)
        p.drawRoundedRect(body, 2.8, 2.8)

        p.setPen(Qt.NoPen)
        p.setBrush(rim)
        p.drawRoundedRect(QRectF(19.6, 4.6, 2.1, 4.8), 1.0, 1.0)

        if self._charging:
            fill_col = QColor("#059669" if self._light_bg else theme.t("ok"))
        elif self._percent <= 15.0:
            fill_col = QColor(theme.t("danger"))
        elif self._percent <= 25.0:
            fill_col = QColor(theme.t("warn"))
        else:
            fill_col = QColor(fg.red(), fg.green(), fg.blue(), 225)

        pad = 2.0
        max_w = body.width() - pad * 2.0
        fill_w = max(1.6, max_w * (self._percent / 100.0)) if self._percent > 0.0 else 0.0
        if fill_w > 0.0:
            p.setBrush(fill_col)
            p.drawRoundedRect(QRectF(body.left() + pad, body.top() + pad, fill_w, body.height() - pad * 2.0), 1.3, 1.3)

        if self._charging:
            bolt = QPainterPath()
            bolt.moveTo(10.8, 3.2)
            bolt.lineTo(7.4, 7.3)
            bolt.lineTo(9.9, 7.3)
            bolt.lineTo(8.9, 10.8)
            bolt.lineTo(12.4, 6.6)
            bolt.lineTo(9.9, 6.6)
            bolt.closeSubpath()
            p.setBrush(QColor("#FFFFFF" if not self._light_bg else "#0B0E12"))
            p.setPen(Qt.NoPen)
            p.drawPath(bolt)
        p.end()


class ClickableSeekSlider(QSlider):
    def __init__(self, on_jump):
        super().__init__(Qt.Horizontal)
        self._on_jump = on_jump

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton and self.isEnabled() and self.width() > 4:
            ratio = max(0.0, min(1.0, event.position().x() / float(self.width())))
            val = int(round(self.minimum() + ratio * (self.maximum() - self.minimum())))
            self.setValue(val)
            if self._on_jump:
                self._on_jump(val)
            event.accept()
            return
        super().mousePressEvent(event)


class MinimalVolumeBar(QWidget):
    def __init__(self, on_change, on_drag_state=None):
        super().__init__()
        self._on_change = on_change
        self._on_drag_state = on_drag_state
        self._value = 100
        self._muted = False
        self._light_bg = False
        self._hovered = False
        self._dragging = False
        self.setFixedSize(24, 84)
        self.setCursor(Qt.PointingHandCursor)
        self.setMouseTracking(True)

    def value(self) -> int:
        return self._value

    def setValue(self, val: int):
        v = max(0, min(100, int(val)))
        if v != self._value:
            self._value = v
            self.update()

    def set_style_state(self, light_bg: bool, muted: bool):
        self._light_bg = bool(light_bg)
        self._muted = bool(muted)
        self.update()

    def _apply_y(self, y: float):
        pad = 3.0
        span = max(1.0, float(self.height()) - pad * 2.0)
        ratio = max(0.0, min(1.0, 1.0 - (y - pad) / span))
        val = int(round(ratio * 100.0))
        if val != self._value:
            self._value = val
            self.update()
            if self._on_change:
                self._on_change(val)

    def enterEvent(self, event):
        self._hovered = True
        self.update()
        super().enterEvent(event)

    def leaveEvent(self, event):
        self._hovered = False
        self.update()
        super().leaveEvent(event)

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._dragging = True
            if self._on_drag_state:
                self._on_drag_state(True)
            self._apply_y(event.position().y())
            event.accept()
            return
        super().mousePressEvent(event)

    def mouseMoveEvent(self, event):
        if self._dragging:
            self._apply_y(event.position().y())
            event.accept()
            return
        super().mouseMoveEvent(event)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self._dragging:
            self._dragging = False
            if self._on_drag_state:
                self._on_drag_state(False)
            event.accept()
            return
        super().mouseReleaseEvent(event)

    def wheelEvent(self, event):
        dy = event.angleDelta().y()
        if dy != 0:
            step = 5 if dy > 0 else -5
            val = max(0, min(100, self._value + step))
            if val != self._value:
                self._value = val
                self.update()
                if self._on_change:
                    self._on_change(val)
            event.accept()
            return
        super().wheelEvent(event)

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        w, h = float(self.width()), float(self.height())
        active = self._hovered or self._dragging
        bar_w = 9.5 if active else 7.0
        rad = bar_w / 2.0
        pad = 3.0
        track_h = max(8.0, h - pad * 2.0)
        x = (w - bar_w) / 2.0

        track_col = QColor(15, 23, 42, 38 if active else 26) if self._light_bg else QColor(255, 255, 255, 44 if active else 28)
        p.setPen(Qt.NoPen)
        p.setBrush(track_col)
        p.drawRoundedRect(QRectF(x, pad, bar_w, track_h), rad, rad)

        ratio = 0.0 if self._muted else (self._value / 100.0)
        fill_h = track_h * ratio
        if fill_h > 0.5:
            fh = max(bar_w, fill_h)
            fy = pad + track_h - fh
            fill_col = QColor(16, 22, 30, 230 if active else 185) if self._light_bg else QColor(248, 250, 252, 240 if active else 190)
            p.setBrush(fill_col)
            p.drawRoundedRect(QRectF(x, fy, bar_w, fh), rad, rad)
        p.end()


class DraggableClipButton(QPushButton):
    def __init__(self, item: dict, on_click_copy, on_drag_state=None):
        super().__init__(item.get("label", "Item"))
        self._item = item
        self._on_click_copy = on_click_copy
        self._on_drag_state = on_drag_state
        self._press_pos = None
        self.setCursor(Qt.OpenHandCursor)
        self.setToolTip("Klik: salin ke Clipboard | Tarik (Drag): lepas langsung ke WhatsApp / Explorer / aplikasi lain")

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._press_pos = event.position().toPoint()
        super().mousePressEvent(event)

    def mouseMoveEvent(self, event):
        if self._press_pos is None or not (event.buttons() & Qt.LeftButton):
            return
        if (event.position().toPoint() - self._press_pos).manhattanLength() < 7:
            return
        self._press_pos = None
        kind = self._item.get("kind", "text")
        content = self._item.get("content", "")
        mime = QMimeData()
        pix = None
        if kind in ("file", "image") and os.path.exists(content):
            mime.setUrls([QUrl.fromLocalFile(content)])
            mime.setText(content)
            if kind == "image" or os.path.splitext(content)[1].lower() in IMAGE_EXTS:
                raw = QPixmap(content)
                if not raw.isNull():
                    pix = raw.scaled(48, 48, Qt.KeepAspectRatio, Qt.SmoothTransformation)
        elif kind == "text" and content:
            mime.setText(content)
        else:
            return

        if self._on_drag_state:
            self._on_drag_state(True)
        try:
            drag = QDrag(self)
            drag.setMimeData(mime)
            if pix is not None:
                drag.setPixmap(pix)
                drag.setHotSpot(QPoint(pix.width() // 2, pix.height() // 2))
            drag.exec(Qt.CopyAction)
        finally:
            if self._on_drag_state:
                self._on_drag_state(False)

    def mouseReleaseEvent(self, event):
        was_click = self._press_pos is not None and event.button() == Qt.LeftButton
        self._press_pos = None
        super().mouseReleaseEvent(event)
        if was_click and self._on_click_copy:
            self._on_click_copy(self._item)


class AppleMusicLyricsView(QWidget):
    def __init__(self, settings: dict, on_click_ts, parent=None):
        super().__init__(parent)
        self._settings = settings
        self._on_click_ts = on_click_ts
        self._lines = []
        self._light_bg = False
        self._track_key = ""
        self._placeholder_title = "Menunggu lirik lagu..."
        self._placeholder_sub = ""
        self._base_pos = 0.0
        self._base_ts = time.monotonic()
        self._duration = 0.0
        self._source_offset_sec = 0.0
        self._is_playing = False
        self._active_idx = -1
        self._scroll_y = 0.0
        self._target_scroll_y = 0.0
        self._manual_scroll = False
        self._hover_idx = -1
        self._hitboxes = []
        self._expanded_active = False

        self.setMouseTracking(True)
        self.setMinimumHeight(110)

        self._tick = QTimer(self)
        self._tick.setInterval(25)
        self._tick.timeout.connect(self._on_frame)

        self._resume_timer = QTimer(self)
        self._resume_timer.setSingleShot(True)
        self._resume_timer.setInterval(4000)
        self._resume_timer.timeout.connect(self._resume_auto_follow)

    def set_expanded_active(self, active: bool):
        self._expanded_active = bool(active)
        self._sync_timer()

    def set_placeholder(self, title: str, sub: str = ""):
        self._lines = []
        self._track_key = ""
        self._active_idx = -1
        self._placeholder_title = title
        self._placeholder_sub = sub
        self._hitboxes = []
        self._hover_idx = -1
        self._sync_timer()
        self.update()

    def set_lyrics_state(self, track_key: str, synced_lines: list, pos_sec: float, dur_sec: float, is_playing: bool, source_offset_sec: float = 0.0):
        now = time.monotonic()
        incoming_pos = max(0.0, float(pos_sec or 0.0))
        was_playing = self._is_playing
        self._source_offset_sec = float(source_offset_sec or 0.0)
        raw_len = len(synced_lines or [])
        changed_track = (track_key != self._track_key or raw_len != getattr(self, "_raw_line_count", -1))
        if changed_track:
            self._track_key = track_key
            self._raw_line_count = raw_len
            merged = []
            for ts, txt in (synced_lines or []):
                t_val = float(ts)
                s_val = str(txt or "").strip()
                if merged and abs(t_val - merged[-1][0]) < 0.015:
                    if s_val:
                        prev_t, prev_s = merged[-1]
                        merged[-1] = (prev_t, f"{prev_s}\n{s_val}" if prev_s else s_val)
                else:
                    merged.append((t_val, s_val))
            self._lines = merged
            self._manual_scroll = False
            self._active_idx = -1
            self._base_pos = incoming_pos
            self._base_ts = now
        elif was_playing and is_playing:
            cur_raw = self._raw_live_pos()
            drift = incoming_pos - cur_raw
            if abs(drift) >= 0.12:
                self._base_pos = incoming_pos
                self._base_ts = now
            elif abs(drift) >= 0.025:
                self._base_pos = max(0.0, cur_raw + drift * 0.75)
                self._base_ts = now
        else:
            self._base_pos = incoming_pos
            self._base_ts = now
        self._duration = max(0.0, float(dur_sec or 0.0))
        self._is_playing = bool(is_playing)
        self._recompute_active_and_target(snap_scroll=(changed_track or not self._settings.get("lyrics_animations", True)))
        self._sync_timer()
        self.update()

    def set_playing(self, is_playing: bool):
        self._base_pos = self._raw_live_pos()
        self._base_ts = time.monotonic()
        self._is_playing = bool(is_playing)
        self._sync_timer()
        self.update()

    def refresh_sync(self):
        if not self._lines:
            return
        self._recompute_active_and_target(snap_scroll=not self._settings.get("lyrics_animations", True))
        self._sync_timer()
        self.update()

    def jump_preview_position(self, sec: float):
        self._base_pos = max(0.0, float(sec))
        self._base_ts = time.monotonic()
        self._manual_scroll = False
        self._resume_timer.stop()
        self._recompute_active_and_target(snap_scroll=not self._settings.get("lyrics_animations", True))
        self._sync_timer()
        self.update()

    def _raw_live_pos(self) -> float:
        pos = self._base_pos
        if self._is_playing:
            pos += max(0.0, time.monotonic() - self._base_ts)
        if self._duration > 0.0:
            pos = min(self._duration, pos)
        return max(0.0, pos)

    def _live_pos(self) -> float:
        offset_sec = self._source_offset_sec + (float(self._settings.get("lyrics_offset_ms", 0) or 0) / 1000.0)
        pos = max(0.0, self._raw_live_pos() + offset_sec)
        if self._duration > 0.0:
            pos = min(self._duration, pos)
        return pos

    def _wrap_text(self, text: str, fm: QFontMetrics, max_w: int):
        paras = [p.strip() for p in (text or "").splitlines() if p.strip()]
        if not paras:
            return [""]
        rows = []
        for para in paras:
            words = para.split()
            cur = words[0]
            for w in words[1:]:
                cand = f"{cur} {w}"
                if fm.horizontalAdvance(cand) <= max_w:
                    cur = cand
                else:
                    rows.append(cur)
                    cur = w
            rows.append(cur)
        return rows[:4]

    def _compute_layout(self, width: int):
        max_w = max(80, width - 12)
        f_act = QFont(theme.FONT_UI, 10)
        f_act.setPixelSize(15)
        f_act.setWeight(QFont.Bold)
        f_dim = QFont(theme.FONT_UI, 10)
        f_dim.setPixelSize(12)
        f_dim.setWeight(QFont.Medium)
        fm_act = QFontMetrics(f_act)
        fm_dim = QFontMetrics(f_dim)

        entries = []
        y = 0.0
        for i, (ts, text) in enumerate(self._lines):
            is_act = (i == self._active_idx)
            fm = fm_act if is_act else fm_dim
            wrapped = self._wrap_text(text, fm, max_w)
            line_h = fm.height() + 2
            block_h = len(wrapped) * line_h
            entries.append({
                "idx": i,
                "ts": ts,
                "text": text,
                "wrapped": wrapped,
                "is_act": is_act,
                "y": y,
                "h": block_h,
                "line_h": line_h,
            })
            y += block_h + (11.0 if is_act else 9.0)
        return entries, y, f_act, f_dim, fm_act, fm_dim

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if self._lines and not self._manual_scroll:
            self._recompute_active_and_target(snap_scroll=True)

    def _recompute_active_and_target(self, snap_scroll: bool = False):
        if not self._lines:
            self._active_idx = -1
            return
        pos = self._live_pos()
        idx = -1
        for i, (ts, _txt) in enumerate(self._lines):
            if ts <= pos + 0.12:
                idx = i
            else:
                break
        if idx < 0:
            idx = 0
        self._active_idx = idx
        if not self._manual_scroll:
            eff_w = self.width() if 120 <= self.width() <= 400 else 236
            eff_h = self.height() if 80 <= self.height() <= 260 else 148
            entries, _total_h, *_ = self._compute_layout(eff_w)
            if 0 <= idx < len(entries):
                ent = entries[idx]
                center_y = ent["y"] + ent["h"] * 0.5
                self._target_scroll_y = center_y - eff_h * 0.48
                if snap_scroll or abs(self._scroll_y - self._target_scroll_y) > 220:
                    self._scroll_y = self._target_scroll_y

    def _sync_timer(self):
        anim_on = bool(self._settings.get("lyrics_animations", True))
        need_anim = self._expanded_active and bool(self._lines) and anim_on and (
            self._is_playing or abs(self._target_scroll_y - self._scroll_y) > 0.5
        )
        if need_anim:
            if not self._tick.isActive():
                self._tick.start()
        else:
            if self._tick.isActive():
                self._tick.stop()

    def _on_frame(self):
        if not self._lines:
            self._tick.stop()
            return
        self._recompute_active_and_target(snap_scroll=False)
        diff = self._target_scroll_y - self._scroll_y
        if abs(diff) > 0.5:
            self._scroll_y += diff * 0.42
        else:
            self._scroll_y = self._target_scroll_y
        self.update()
        if not self._is_playing and abs(self._target_scroll_y - self._scroll_y) <= 0.5:
            self._tick.stop()

    def _resume_auto_follow(self):
        self._manual_scroll = False
        self._recompute_active_and_target(snap_scroll=not self._settings.get("lyrics_animations", True))
        self._sync_timer()
        self.update()

    def wheelEvent(self, event):
        if not self._lines:
            return
        dy = event.angleDelta().y()
        if dy == 0:
            return
        self._manual_scroll = True
        entries, total_h, *_ = self._compute_layout(max(160, self.width()))
        min_s = -self.height() * 0.35
        max_s = max(min_s, total_h - self.height() * 0.55)
        self._target_scroll_y = max(min_s, min(max_s, self._target_scroll_y - (dy / 120.0) * 34.0))
        if not self._settings.get("lyrics_animations", True):
            self._scroll_y = self._target_scroll_y
        self._resume_timer.start()
        self._sync_timer()
        self.update()
        event.accept()

    def mouseMoveEvent(self, event):
        pos = event.position()
        hit = -1
        hit_ts = None
        for rect, idx, ts in self._hitboxes:
            if rect.contains(pos):
                hit = idx
                hit_ts = ts
                break
        if hit != self._hover_idx:
            self._hover_idx = hit
            click_ok = bool(self._settings.get("lyrics_click_seek", True))
            if hit >= 0 and click_ok and hit_ts is not None:
                self.setCursor(Qt.PointingHandCursor)
                self.setToolTip(f"Klik untuk lompat ke {format_duration(hit_ts)}")
            else:
                self.setCursor(Qt.ArrowCursor)
                self.setToolTip("")
            self.update()
        super().mouseMoveEvent(event)

    def leaveEvent(self, event):
        if self._hover_idx != -1:
            self._hover_idx = -1
            self.setCursor(Qt.ArrowCursor)
            self.setToolTip("")
            self.update()
        super().leaveEvent(event)

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton and self._lines:
            pos = event.position()
            for rect, _idx, ts in self._hitboxes:
                if rect.contains(pos) and ts is not None:
                    self._press_ts = ts
                    event.accept()
                    return
        self._press_ts = None
        super().mousePressEvent(event)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self._lines:
            pos = event.position()
            clicked_ts = None
            for rect, _idx, ts in self._hitboxes:
                if rect.contains(pos) and ts is not None:
                    clicked_ts = ts
                    break
            if clicked_ts is None:
                clicked_ts = getattr(self, "_press_ts", None)
            self._press_ts = None
            if clicked_ts is not None and self._on_click_ts:
                self._on_click_ts(clicked_ts)
                event.accept()
                return
        self._press_ts = None
        super().mouseReleaseEvent(event)

    def set_light_surface(self, is_light: bool):
        self._light_bg = bool(is_light)
        self.update()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setRenderHint(QPainter.TextAntialiasing, True)
        w, h = self.width(), self.height()
        fg = (14, 18, 24) if self._light_bg else (255, 255, 255)

        if not self._lines:
            f1 = QFont(theme.FONT_UI, 10)
            f1.setPixelSize(14)
            f1.setWeight(QFont.Bold)
            p.setFont(f1)
            p.setPen(QColor(fg[0], fg[1], fg[2], 215))
            cy = h * 0.44 if self._placeholder_sub else h * 0.50
            p.drawText(QRectF(2, cy - 18, w - 4, 24), Qt.AlignVCenter | Qt.AlignLeft, self._placeholder_title)
            if self._placeholder_sub:
                f2 = QFont(theme.FONT_UI, 10)
                f2.setPixelSize(12)
                p.setFont(f2)
                p.setPen(QColor(fg[0], fg[1], fg[2], 125))
                p.drawText(QRectF(2, cy + 6, w - 4, 24), Qt.AlignVCenter | Qt.AlignLeft, self._placeholder_sub)
            p.end()
            return

        entries, _total_h, f_act, f_dim, fm_act, fm_dim = self._compute_layout(w)
        anim_on = bool(self._settings.get("lyrics_animations", True))
        pos = self._live_pos()

        sweep_ratio = 1.0
        if anim_on and 0 <= self._active_idx < len(self._lines):
            cur_ts = self._lines[self._active_idx][0]
            if self._active_idx + 1 < len(self._lines):
                nxt_ts = self._lines[self._active_idx + 1][0]
            else:
                nxt_ts = max(cur_ts + 3.8, self._duration)
            span = max(0.35, min(5.0, (nxt_ts - cur_ts) * 0.76))
            sweep_ratio = max(0.0, min(1.0, (pos + 0.12 - cur_ts) / span))

        acc = QColor(theme.t("accent"))
        self._hitboxes = []

        for ent in entries:
            top_y = ent["y"] - self._scroll_y
            bot_y = top_y + ent["h"]
            if bot_y < -12 or top_y > h + 12:
                continue

            idx = ent["idx"]
            is_act = ent["is_act"]
            is_hov = (idx == self._hover_idx)
            rect = QRectF(0, top_y - 2, w, ent["h"] + 4)
            self._hitboxes.append((rect, idx, ent["ts"]))

            if is_hov:
                p.setPen(Qt.NoPen)
                p.setBrush(QColor(fg[0], fg[1], fg[2], 20))
                p.drawRoundedRect(QRectF(0, top_y - 2, w - 2, ent["h"] + 4), 7, 7)

            if is_act:
                p.setFont(f_act)
                wrapped = ent["wrapped"]
                line_h = ent["line_h"]
                widths = [max(1, fm_act.horizontalAdvance(s)) for s in wrapped]
                has_dual = "\n" in (ent.get("text") or "")

                p.setPen(QColor(fg[0], fg[1], fg[2], 96 if anim_on else 255))
                for li, s in enumerate(wrapped):
                    ly = top_y + li * line_h
                    p.drawText(QRectF(4, ly, w - 8, line_h), Qt.AlignVCenter | Qt.AlignLeft, s)

                if anim_on and sweep_ratio > 0.0:
                    if has_dual:
                        for li, s in enumerate(wrapped):
                            sw = float(widths[li])
                            clip_w = sw * sweep_ratio + 2.0
                            ly = top_y + li * line_h
                            p.save()
                            p.setClipRect(QRectF(4, ly - 1, clip_w, line_h + 2))
                            p.setPen(QColor(fg[0], fg[1], fg[2], 255))
                            p.drawText(QRectF(4, ly, w - 8, line_h), Qt.AlignVCenter | Qt.AlignLeft, s)
                            p.restore()
                    else:
                        rem = float(sum(widths)) * sweep_ratio
                        for li, s in enumerate(wrapped):
                            if rem <= 0:
                                break
                            sw = float(widths[li])
                            clip_w = min(sw + 2.0, rem)
                            ly = top_y + li * line_h
                            p.save()
                            p.setClipRect(QRectF(4, ly - 1, clip_w, line_h + 2))
                            p.setPen(QColor(fg[0], fg[1], fg[2], 255))
                            p.drawText(QRectF(4, ly, w - 8, line_h), Qt.AlignVCenter | Qt.AlignLeft, s)
                            if rem < sw:
                                glow = QLinearGradient(4 + clip_w - 14, 0, 4 + clip_w + 2, 0)
                                glow.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), 0))
                                glow.setColorAt(1.0, QColor(acc.red(), acc.green(), acc.blue(), 88))
                                p.setPen(Qt.NoPen)
                                p.setBrush(glow)
                                p.drawRect(QRectF(max(4.0, 4 + clip_w - 14), ly + line_h - 3, 14, 2.2))
                            p.restore()
                            rem -= sw
            else:
                dist = abs(idx - self._active_idx) if self._active_idx >= 0 else 1
                edge_fade = 1.0
                if top_y < 14:
                    edge_fade = max(0.15, (top_y + 12.0) / 26.0)
                elif bot_y > h - 14:
                    edge_fade = max(0.15, (h - top_y) / 28.0)
                base_alpha = 175 if is_hov else (108 if dist == 1 else (56 if dist == 2 else 30))
                alpha = max(12, min(255, int(base_alpha * edge_fade)))
                p.setFont(f_dim)
                p.setPen(QColor(fg[0], fg[1], fg[2], alpha))
                line_h = ent["line_h"]
                for li, s in enumerate(ent["wrapped"]):
                    ly = top_y + li * line_h
                    p.drawText(QRectF(4, ly, w - 8, line_h), Qt.AlignVCenter | Qt.AlignLeft, s)

        p.end()


class DynamicIslandWindow(QWidget):
    def __init__(self, settings: dict, volume_ctrl, smtc_ctrl, clipboard_shelf, on_jump_music, on_open_audio_hub, on_open_settings, on_quit, on_notify=None):
        super().__init__(None)
        self._settings = settings
        self._volume = volume_ctrl
        self._smtc = smtc_ctrl
        self._clipboard = clipboard_shelf
        self._on_jump_music = on_jump_music
        self._on_open_audio_hub = on_open_audio_hub
        self._on_open_settings = on_open_settings
        self._on_quit = on_quit
        self._on_notify = on_notify
        self._icon_provider = QFileIconProvider()

        self._pomo_total_sec = 25 * 60
        self._pomo_remaining_sec = 25 * 60
        self._pomo_running = False
        self._pomo_is_break = False
        self._pomo_timer = QTimer(self)
        self._pomo_timer.setInterval(1000)
        self._pomo_timer.timeout.connect(self._on_pomo_tick)

        self._state = "handle" if settings.get("island_hidden_handle", False) else "collapsed"
        self._tab = "media"
        self._audio_subtab = "mixer"
        self._updating_master_vol = False
        self._media_audio_key = ""
        self._media_audio_name = ""
        self._media_audio_muted = False
        self._updating_app_vol = False
        self._app_vol_dragging = False
        self._media_visible = False
        self._is_playing = False
        self._last_audio_ts = 0.0
        self._last_peak = 0.0
        self._seeking = False
        self._current_media = None
        self._sessions_list = []
        self._press_y = None
        self._drag_triggered = False
        self._dragging_out = False
        self._hovered = False
        self._drop_hover = False
        self._expanded_at = 0.0
        self._toast_text = ""

        self._toast_timer = QTimer(self)
        self._toast_timer.setSingleShot(True)
        self._toast_timer.timeout.connect(self._clear_toast)

        self.setWindowTitle("Vesper Dynamic Island")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setAcceptDrops(True)
        self.setFixedSize(EXPANDED_DUAL_W + 28, max(EXPANDED_CLIP_H, EXPANDED_AUDIO_H, EXPANDED_MEDIA_H + 126) + 18)

        self._pill = IslandCapsuleFrame(self)
        self._pill.setObjectName("islandPill")

        self._stack = QStackedWidget(self._pill)
        pill_layout = QVBoxLayout(self._pill)
        pill_layout.setContentsMargins(0, 0, 0, 0)
        pill_layout.addWidget(self._stack)

        self._stack.addWidget(self._build_handle_bar())
        self._stack.addWidget(self._build_collapsed())
        self._stack.addWidget(self._build_expanded())

        self._vol_flyout = self._build_vol_flyout()
        self._vol_flyout.hide()
        self._vol_flyout_timer = QTimer(self)
        self._vol_flyout_timer.setSingleShot(True)
        self._vol_flyout_timer.timeout.connect(self._on_vol_flyout_timeout)

        self._anim = QPropertyAnimation(self._pill, b"geometry", self)
        self._anim.setDuration(260)
        self._anim.setEasingCurve(QEasingCurve.OutCubic)
        self._anim.valueChanged.connect(lambda _v: self._sync_window_mask())
        self._anim.finished.connect(self._sync_window_mask)

        self._clipboard.subscribe(self._rebuild_clipboard_view)
        self.apply_theme()
        self.apply_preferences()
        self._apply_media_visibility(False, animate=False)
        self._apply_state(self._state, animate=False, persist=False)
        self._position_top_center()

    def _build_handle_bar(self) -> QWidget:
        w = QWidget()
        w.setCursor(Qt.OpenHandCursor)
        w.setToolTip("Tarik ke bawah atau klik untuk memunculkan Dynamic Island")
        lay = QVBoxLayout(w)
        lay.setContentsMargins(0, 3, 0, 0)
        lay.setAlignment(Qt.AlignTop | Qt.AlignHCenter)
        self._handle_line = QFrame()
        self._handle_line.setFixedSize(76, 4)
        lay.addWidget(self._handle_line)
        return w

    def _build_collapsed(self) -> QWidget:
        w = QWidget()
        w.setCursor(Qt.PointingHandCursor)
        w.setToolTip("Klik untuk buka Media, Lirik & Clipboard | Tarik ke atas untuk sembunyikan | Drop file ke sini")
        row = QHBoxLayout(w)
        row.setContentsMargins(12, 4, 12, 4)
        row.setSpacing(8)
        row.setAlignment(Qt.AlignCenter)
        self._collapsed_row = row

        self._dot = QLabel()
        self._dot.setFixedSize(7, 7)
        self._mini_disc = VinylDiscOrb(24)
        self._track_lbl = QLabel("")
        self._track_lbl.setMaximumWidth(176)
        self._spectrum = LiveSpectrumWidget()
        self._pomo_pill_lbl = QLabel("")
        self._pomo_pill_lbl.hide()
        self._clock_lbl = QLabel(datetime.now().strftime("%H:%M"))
        self._clock_lbl.setAlignment(Qt.AlignCenter)
        self._clock_lbl.setSizePolicy(QSizePolicy.Maximum, QSizePolicy.Preferred)

        row.addWidget(self._dot)
        row.addWidget(self._mini_disc)
        row.addWidget(self._track_lbl, 1)
        row.addWidget(self._spectrum)
        row.addWidget(self._pomo_pill_lbl)
        row.addWidget(self._clock_lbl)
        return w

    def _build_expanded(self) -> QWidget:
        w = QWidget()
        col = QVBoxLayout(w)
        col.setContentsMargins(18, 12, 18, 14)
        col.setSpacing(8)

        # Clean top telemetry & mode strip (inspired by Foto 2)
        top = QHBoxLayout()
        top.setSpacing(8)

        self._switch_btn = QPushButton(f"{datetime.now().strftime('%H:%M')}  Vesper")
        self._switch_btn.setMinimumHeight(24)
        self._switch_btn.setMaximumWidth(156)
        self._switch_btn.setCursor(Qt.PointingHandCursor)
        self._switch_btn.setToolTip("Sumber media aktif / ganti aplikasi media")
        self._switch_btn.clicked.connect(self._on_source_pill_clicked)

        self._net_icon = QLabel()
        self._net_lbl = QLabel("0.0 MB/s")

        stat_box = QHBoxLayout()
        stat_box.setContentsMargins(0, 0, 0, 0)
        stat_box.setSpacing(4)
        self._stat_icon = MiniStatIcon()
        self._stat_pct = QLabel("100%")
        stat_box.addWidget(self._stat_icon)
        stat_box.addWidget(self._stat_pct)

        self._pomo_toggle_btn = QPushButton()
        self._pomo_toggle_btn.setFixedSize(26, 26)
        self._pomo_toggle_btn.setCursor(Qt.PointingHandCursor)
        self._pomo_toggle_btn.setToolTip("Buka / Tutup Focus Timer (Pomodoro)")
        self._pomo_toggle_btn.clicked.connect(self._toggle_pomo_mode)

        self._clip_toggle_btn = QPushButton()
        self._clip_toggle_btn.setFixedSize(26, 26)
        self._clip_toggle_btn.setCursor(Qt.PointingHandCursor)
        self._clip_toggle_btn.setToolTip("Buka / Tutup Clipboard Shelf")
        self._clip_toggle_btn.clicked.connect(self._toggle_clipboard_mode)

        self._audio_hub_btn = QPushButton()
        self._audio_hub_btn.setFixedSize(26, 26)
        self._audio_hub_btn.setCursor(Qt.PointingHandCursor)
        self._audio_hub_btn.setToolTip("Sound Mixer, Output & Input Mic di dalam Island")
        self._audio_hub_btn.clicked.connect(self._toggle_audio_mode)

        self._hide_btn = QPushButton()
        self._hide_btn.setFixedSize(26, 26)
        self._hide_btn.setCursor(Qt.PointingHandCursor)
        self._hide_btn.setToolTip("Sembunyikan ke garis tipis di atas layar")
        self._hide_btn.clicked.connect(lambda: self._apply_state("handle", animate=True, persist=True))

        top.addWidget(self._switch_btn)
        top.addStretch(1)
        top.addWidget(self._net_icon)
        top.addWidget(self._net_lbl)
        top.addSpacing(4)
        top.addLayout(stat_box)
        top.addSpacing(4)
        top.addWidget(self._pomo_toggle_btn)
        top.addWidget(self._clip_toggle_btn)
        top.addWidget(self._audio_hub_btn)
        top.addWidget(self._hide_btn)
        col.addLayout(top)

        self._toast_lbl = QLabel("", self._pill)
        self._toast_lbl.setAlignment(Qt.AlignCenter)
        self._toast_lbl.setAttribute(Qt.WA_TransparentForMouseEvents, True)
        self._toast_lbl.hide()

        self._body_stack = QStackedWidget()
        self._body_stack.addWidget(self._build_dual_media_lyrics_view())
        self._body_stack.addWidget(self._build_clipboard_view())
        self._body_stack.addWidget(self._build_pomodoro_view())
        self._body_stack.addWidget(self._build_audio_mixer_view())
        col.addWidget(self._body_stack, 1)
        return w

    def _build_dual_media_lyrics_view(self) -> QWidget:
        w = QWidget()
        row = QHBoxLayout(w)
        row.setContentsMargins(0, 2, 0, 0)
        row.setSpacing(14)

        # Left Column: Cover Art + Title/Artist + Progress/Seek + Controls
        left = QVBoxLayout()
        left.setSpacing(10)

        head = QHBoxLayout()
        head.setSpacing(12)
        self._big_disc = VinylDiscOrb(56)
        self._big_disc.setCursor(Qt.PointingHandCursor)
        self._big_disc.setToolTip("Klik untuk membuka aplikasi pemutar musik")
        self._big_disc.mouseReleaseEvent = lambda e: self._on_jump_music() if e.button() == Qt.LeftButton else None

        meta = QVBoxLayout()
        meta.setSpacing(2)
        meta.addStretch(1)
        self._exp_song = QLabel("Tidak ada lagu")
        self._exp_artist = QLabel("Putar musik untuk memulai")
        meta.addWidget(self._exp_song)
        meta.addWidget(self._exp_artist)
        meta.addStretch(1)

        head.addWidget(self._big_disc)
        head.addLayout(meta, 1)
        left.addLayout(head)

        self._seek_host = QWidget()
        self._seek_host.setFixedHeight(22)
        sh = QHBoxLayout(self._seek_host)
        sh.setContentsMargins(0, 0, 0, 0)
        sh.setSpacing(8)
        self._pos_lbl = QLabel("-00:00")
        self._pos_lbl.setFixedWidth(46)
        self._pos_lbl.setMinimumHeight(16)
        self._seek_slider = ClickableSeekSlider(self._on_seek_click_jump)
        self._seek_slider.setRange(0, 1000)
        self._seek_slider.setValue(0)
        self._seek_slider.sliderPressed.connect(self._on_seek_press)
        self._seek_slider.sliderMoved.connect(self._on_seek_move)
        self._seek_slider.sliderReleased.connect(self._on_seek_release)
        self._dur_lbl = QLabel("00:00")
        self._dur_lbl.setFixedWidth(40)
        self._dur_lbl.setMinimumHeight(16)
        self._dur_lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        sh.addWidget(self._pos_lbl)
        sh.addWidget(self._seek_slider, 1)
        sh.addWidget(self._dur_lbl)
        left.addWidget(self._seek_host)

        ctrls = QHBoxLayout()
        ctrls.setSpacing(13)
        self._mute_btn = self._transport_btn("volume", 14, self._instant_mute_media_app, "Klik: Instant Mute | Hover / Gulir Roda Mouse: Atur Volume Musik")
        self._mute_btn.wheelEvent = self._on_mute_btn_wheel
        self._mute_btn.enterEvent = self._on_mute_btn_enter
        self._mute_btn.leaveEvent = self._on_mute_btn_leave
        self._prev_btn = self._transport_btn("prev", 15, self._do_prev, "Sebelumnya")
        self._play_btn = self._transport_btn("play", 18, self._do_toggle_play, "Putar / Jeda", primary=True)
        self._next_btn = self._transport_btn("next", 15, self._do_next, "Berikutnya")
        self._lyrics_toggle_btn = self._transport_btn("lyrics", 14, self._toggle_lyrics_panel, "Tampilkan / Sembunyikan Lirik")
        self._jump_btn = self._transport_btn("external", 13, self._on_jump_music, "Buka Aplikasi Pemutar Musik")
        ctrls.addStretch(1)
        ctrls.addWidget(self._mute_btn)
        ctrls.addWidget(self._prev_btn)
        ctrls.addWidget(self._play_btn)
        ctrls.addWidget(self._next_btn)
        ctrls.addWidget(self._lyrics_toggle_btn)
        ctrls.addWidget(self._jump_btn)
        ctrls.addStretch(1)
        left.addLayout(ctrls)

        self._lyrics_divider = CenterHairlineDivider()

        # Right Column: Live 3-Line Synced Lyrics (or scrollable plain lyrics)
        self._lyrics_col_host = QWidget()
        rc = QVBoxLayout(self._lyrics_col_host)
        rc.setContentsMargins(0, 0, 0, 0)
        rc.setSpacing(0)

        self._lyrics_view = AppleMusicLyricsView(self._settings, self._on_lyric_clicked)

        self._lyrics_scroll = QScrollArea()
        self._lyrics_scroll.setWidgetResizable(True)
        self._lyrics_scroll.setFrameShape(QFrame.NoFrame)
        self._lyrics_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._lyrics_scroll.setStyleSheet("background: transparent; border: none;")
        self._lyrics_plain = QLabel("")
        self._lyrics_plain.setWordWrap(True)
        self._lyrics_plain.setAlignment(Qt.AlignTop | Qt.AlignLeft)
        self._lyrics_scroll.setWidget(self._lyrics_plain)
        self._lyrics_scroll.hide()

        rc.addWidget(self._lyrics_view, 1)
        rc.addWidget(self._lyrics_scroll, 1)

        row.addLayout(left, 52)
        row.addWidget(self._lyrics_divider)
        row.addWidget(self._lyrics_col_host, 48)
        return w

    def _build_clipboard_view(self) -> QWidget:
        w = QWidget()
        col = QVBoxLayout(w)
        col.setContentsMargins(0, 2, 0, 0)
        col.setSpacing(7)

        bar = QHBoxLayout()
        bar.setSpacing(6)
        self._clip_capture_btn = QPushButton("+ Simpan Clipboard Sekarang")
        self._clip_capture_btn.setCursor(Qt.PointingHandCursor)
        self._clip_capture_btn.clicked.connect(self._capture_clipboard)

        self._clip_clear_btn = QPushButton("Bersihkan")
        self._clip_clear_btn.setCursor(Qt.PointingHandCursor)
        self._clip_clear_btn.clicked.connect(self._clipboard.clear_unpinned)

        bar.addWidget(self._clip_capture_btn, 1)
        bar.addWidget(self._clip_clear_btn)
        col.addLayout(bar)

        self._clip_scroll = QScrollArea()
        self._clip_scroll.setWidgetResizable(True)
        self._clip_scroll.setFrameShape(QFrame.NoFrame)
        self._clip_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._clip_scroll.setStyleSheet("background: transparent; border: none;")

        self._clip_host = QWidget()
        self._clip_host.setStyleSheet("background: transparent;")
        self._clip_col = QVBoxLayout(self._clip_host)
        self._clip_col.setContentsMargins(0, 0, 0, 0)
        self._clip_col.setSpacing(5)
        self._clip_scroll.setWidget(self._clip_host)
        col.addWidget(self._clip_scroll, 1)
        return w

    def _build_pomodoro_view(self) -> QWidget:
        w = QWidget()
        col = QVBoxLayout(w)
        col.setContentsMargins(4, 2, 4, 2)
        col.setSpacing(8)

        head = QHBoxLayout()
        head.setSpacing(10)
        self._pomo_phase_lbl = QLabel("SESI FOKUS")
        self._pomo_time_lbl = QLabel("25:00")
        head.addWidget(self._pomo_phase_lbl)
        head.addStretch(1)
        head.addWidget(self._pomo_time_lbl)
        col.addLayout(head)

        presets_row = QHBoxLayout()
        presets_row.setSpacing(6)
        self._pomo_preset_btns = []
        for label, mins, is_brk in (("15m", 15, False), ("25m", 25, False), ("45m", 45, False), ("5m Rehat", 5, True)):
            pb = QPushButton(label)
            pb.setCursor(Qt.PointingHandCursor)
            pb.clicked.connect(lambda checked=False, m=mins, b=is_brk: self._set_pomo_preset(m, b))
            self._pomo_preset_btns.append(pb)
            presets_row.addWidget(pb, 1)
        col.addLayout(presets_row)

        act_row = QHBoxLayout()
        act_row.setSpacing(8)
        self._pomo_start_btn = QPushButton("Mulai Fokus")
        self._pomo_start_btn.setCursor(Qt.PointingHandCursor)
        self._pomo_start_btn.clicked.connect(self._toggle_pomo_run)

        self._pomo_reset_btn = QPushButton("Reset")
        self._pomo_reset_btn.setCursor(Qt.PointingHandCursor)
        self._pomo_reset_btn.clicked.connect(self._reset_pomo)

        act_row.addWidget(self._pomo_start_btn, 1)
        act_row.addWidget(self._pomo_reset_btn)
        col.addLayout(act_row)
        return w

    def _build_audio_mixer_view(self) -> QWidget:
        w = QWidget()
        col = QVBoxLayout(w)
        col.setContentsMargins(0, 2, 0, 0)
        col.setSpacing(7)

        self._aud_master_card = QFrame()
        self._aud_master_card.setObjectName("islandMasterCard")
        m_row = QHBoxLayout(self._aud_master_card)
        m_row.setContentsMargins(9, 6, 9, 6)
        m_row.setSpacing(8)

        self._aud_master_mute_btn = QPushButton()
        self._aud_master_mute_btn.setFixedSize(26, 26)
        self._aud_master_mute_btn.setCursor(Qt.PointingHandCursor)
        self._aud_master_mute_btn.clicked.connect(self._toggle_aud_master_mute)

        m_mid = QVBoxLayout()
        m_mid.setSpacing(2)
        m_top = QHBoxLayout()
        self._aud_master_lbl = QLabel("Master Volume")
        self._aud_master_pct = QLabel("50%")
        m_top.addWidget(self._aud_master_lbl)
        m_top.addStretch(1)
        m_top.addWidget(self._aud_master_pct)

        self._aud_master_slider = QSlider(Qt.Horizontal)
        self._aud_master_slider.setRange(0, 100)
        self._aud_master_slider.setCursor(Qt.PointingHandCursor)
        self._aud_master_slider.valueChanged.connect(self._on_aud_master_slider)

        m_mid.addLayout(m_top)
        m_mid.addWidget(self._aud_master_slider)
        m_row.addWidget(self._aud_master_mute_btn)
        m_row.addLayout(m_mid, 1)
        col.addWidget(self._aud_master_card)

        tabs = QHBoxLayout()
        tabs.setSpacing(6)
        self._aud_tab_btns = {}
        for key, label in (("mixer", "Sound Mixer"), ("output", "Output"), ("input", "Input Mic")):
            btn = QPushButton(label)
            btn.setCursor(Qt.PointingHandCursor)
            btn.clicked.connect(lambda checked=False, k=key: self._select_audio_subtab(k))
            self._aud_tab_btns[key] = btn
            tabs.addWidget(btn, 1)
        col.addLayout(tabs)

        self._aud_scroll = QScrollArea()
        self._aud_scroll.setWidgetResizable(True)
        self._aud_scroll.setFrameShape(QFrame.NoFrame)
        self._aud_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._aud_scroll.setStyleSheet("QScrollArea { background: transparent; border: none; }")

        self._aud_host = QWidget()
        self._aud_host.setStyleSheet("background: transparent;")
        self._aud_col = QVBoxLayout(self._aud_host)
        self._aud_col.setContentsMargins(0, 1, 2, 1)
        self._aud_col.setSpacing(5)
        self._aud_scroll.setWidget(self._aud_host)
        col.addWidget(self._aud_scroll, 1)
        return w

    def _aud_slider_css(self, accent_hex: str, light_bg: bool) -> str:
        groove = "rgba(15,20,28,32)" if light_bg else "rgba(255,255,255,34)"
        handle = "#0F172A" if light_bg else "#FFFFFF"
        return (
            f"QSlider::groove:horizontal {{ height: 6px; background: {groove}; border-radius: 3px; }} "
            f"QSlider::sub-page:horizontal {{ background: {accent_hex}; border-radius: 3px; }} "
            f"QSlider::handle:horizontal {{ width: 14px; height: 14px; margin: -4px 0; border-radius: 7px; background: {handle}; }}"
        )

    def _apply_audio_view_theme(self, light_bg: bool):
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        card_bg = "rgba(15,23,42,12)" if light_bg else "rgba(255,255,255,10)"
        card_bd = "rgba(15,23,42,26)" if light_bg else "rgba(255,255,255,22)"
        btn_bg = "rgba(15,23,42,16)" if light_bg else "rgba(255,255,255,14)"
        btn_hov = "rgba(15,23,42,28)" if light_bg else "rgba(255,255,255,28)"

        self._aud_master_card.setStyleSheet(
            f"QFrame#islandMasterCard {{ background: {card_bg}; border: 1px solid {card_bd}; border-radius: 10px; }}"
        )
        self._aud_master_lbl.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 12px; font-weight: 600;")
        self._aud_master_pct.setStyleSheet(f"border: none; background: transparent; color: {acc if not light_bg else tp}; font-family: '{theme.FONT_MONO}'; font-size: 11.5px; font-weight: 700;")
        self._aud_master_slider.setStyleSheet(self._aud_slider_css(acc, light_bg))
        self._aud_master_mute_btn.setStyleSheet(
            f"QPushButton {{ background: {btn_bg}; border: none; border-radius: 7px; }} "
            f"QPushButton:hover {{ background: {btn_hov}; }}"
        )
        for key, btn in self._aud_tab_btns.items():
            active = (key == self._audio_subtab)
            btn.setStyleSheet(
                f"QPushButton {{ background: {acc if active else btn_bg}; color: {acc_on if active else ts}; "
                f"border: 1px solid {acc if active else card_bd}; border-radius: 8px; padding: 4px 8px; "
                f"font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 700; }} "
                f"QPushButton:hover {{ background: {acc if active else btn_hov}; }}"
            )
        if self._tab == "audio":
            self._refresh_audio_master()
            self._rebuild_audio_content()

    def _select_audio_subtab(self, key: str):
        self._audio_subtab = key
        self._apply_audio_view_theme(self._pill.is_light_surface())

    def _refresh_audio_master(self):
        self._updating_master_vol = True
        try:
            pct = int(round(self._volume.get_volume() * 100.0))
            muted = self._volume.get_mute()
            light_bg = self._pill.is_light_surface()
            tp = "#101418" if light_bg else theme.t("text_primary")
            self._aud_master_slider.setValue(pct)
            self._aud_master_pct.setText("Mute" if muted else f"{pct}%")
            self._aud_master_mute_btn.setIcon(
                QIcon(theme.draw_vector_icon("mute" if muted else "volume", 14, theme.t("danger") if muted else tp))
            )
        finally:
            self._updating_master_vol = False

    def _toggle_aud_master_mute(self):
        self._volume.set_mute(not self._volume.get_mute())
        self._refresh_audio_master()
        self._refresh_transport_icons()

    def _on_aud_master_slider(self, val: int):
        if self._updating_master_vol:
            return
        self._volume.set_volume(val / 100.0)
        if val > 1 and self._volume.get_mute():
            self._volume.set_mute(False)
        self._aud_master_pct.setText(f"{val}%")
        self._refresh_transport_icons()

    def _refresh_audio_view(self):
        self._apply_audio_view_theme(self._pill.is_light_surface())

    def _rebuild_audio_content(self):
        while self._aud_col.count():
            item = self._aud_col.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        light_bg = self._pill.is_light_surface()
        tm = "#5C6875" if light_bg else theme.t("text_muted")
        if self._audio_subtab == "mixer":
            sessions = list_app_audio_sessions()
            if not sessions:
                empty = QLabel("Belum ada aplikasi yang memutar suara.")
                empty.setAlignment(Qt.AlignCenter)
                empty.setStyleSheet(f"color: {tm}; font-family: '{theme.FONT_UI}'; font-size: 12px; padding: 20px 8px;")
                self._aud_col.addWidget(empty)
            else:
                for sess in sessions:
                    self._aud_col.addWidget(self._make_audio_mixer_row(sess, light_bg))
        elif self._audio_subtab == "output":
            self._populate_audio_devices(E_RENDER, "headset", light_bg)
        else:
            self._populate_audio_devices(E_CAPTURE, "mic", light_bg)
        self._aud_col.addStretch(1)

    def _populate_audio_devices(self, flow: int, icon_kind: str, light_bg: bool):
        devices = list_audio_devices(flow)
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        tm = "#5C6875" if light_bg else theme.t("text_muted")
        card_bg = "rgba(15,23,42,10)" if light_bg else "rgba(255,255,255,10)"
        card_bd = "rgba(15,23,42,24)" if light_bg else "rgba(255,255,255,22)"
        if not devices:
            lbl = QLabel("Tidak ada perangkat audio aktif.")
            lbl.setAlignment(Qt.AlignCenter)
            lbl.setStyleSheet(f"color: {tm}; font-family: '{theme.FONT_UI}'; font-size: 12px; padding: 20px 8px;")
            self._aud_col.addWidget(lbl)
            return

        acc = theme.t("accent")
        for dev in devices:
            is_def = dev["is_default"]
            btn = QPushButton()
            btn.setCursor(Qt.PointingHandCursor)
            btn.setMinimumHeight(34)
            btn.setIcon(QIcon(theme.draw_vector_icon(icon_kind, 14, acc if is_def else ts)))
            btn.setIconSize(QSize(14, 14))
            btn.setText(("  [Aktif] " if is_def else "  ") + dev["name"])
            btn.setStyleSheet(
                f"QPushButton {{ text-align: left; padding: 6px 10px; "
                f"background: {theme.accent_rgba(34) if is_def else card_bg}; "
                f"border: 1px solid {theme.accent_rgba(160) if is_def else card_bd}; "
                f"border-radius: 9px; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 12px; font-weight: {'700' if is_def else '500'}; }} "
                f"QPushButton:hover {{ background: {theme.accent_rgba(52)}; border-color: {acc}; }}"
            )
            btn.clicked.connect(lambda checked=False, did=dev["id"], fl=flow: self._switch_audio_device(did, fl))
            self._aud_col.addWidget(btn)

    def _switch_audio_device(self, device_id: str, flow: int):
        set_default_audio_device(device_id)
        if flow == E_RENDER:
            self._volume.rebind()
            self._refresh_audio_master()
        self._rebuild_audio_content()

    def _make_audio_mixer_row(self, sess: dict, light_bg: bool) -> QFrame:
        acc = theme.t("accent")
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        card_bg = "rgba(15,23,42,10)" if light_bg else "rgba(255,255,255,10)"
        card_bd = "rgba(15,23,42,24)" if light_bg else "rgba(255,255,255,20)"
        hov_bg = "rgba(15,23,42,22)" if light_bg else "rgba(255,255,255,24)"

        card = QFrame()
        card.setStyleSheet(
            f"QFrame {{ background: {card_bg}; border: 1px solid {theme.accent_rgba(95) if sess['active'] else card_bd}; border-radius: 9px; }}"
        )
        row = QHBoxLayout(card)
        row.setContentsMargins(8, 5, 8, 5)
        row.setSpacing(8)

        icon_lbl = QLabel()
        icon_lbl.setFixedSize(20, 20)
        icon_lbl.setStyleSheet("border: none; background: transparent;")
        exe = sess.get("exe_path", "")
        if exe and os.path.isfile(exe):
            icon_lbl.setPixmap(self._icon_provider.icon(QFileInfo(exe)).pixmap(18, 18))
        else:
            icon_lbl.setPixmap(theme.draw_vector_icon("volume", 14, ts))

        mid = QVBoxLayout()
        mid.setSpacing(2)
        top = QHBoxLayout()
        name_lbl = QLabel(sess["name"][:24])
        name_lbl.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 600;")
        pct_lbl = QLabel("Mute" if sess["muted"] else f"{sess['volume']}%")
        pct_lbl.setStyleSheet(f"border: none; background: transparent; color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: 11px;")
        top.addWidget(name_lbl)
        top.addStretch(1)
        top.addWidget(pct_lbl)

        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setValue(sess["volume"])
        slider.setCursor(Qt.PointingHandCursor)
        slider.setStyleSheet(self._aud_slider_css(acc if sess["active"] else theme.t("accent_soft"), light_bg))
        slider.valueChanged.connect(lambda v, k=sess["key"], pl=pct_lbl: (set_app_session_volume(k, v), pl.setText(f"{v}%")))

        mid.addLayout(top)
        mid.addWidget(slider)

        mute_btn = QPushButton()
        mute_btn.setFixedSize(24, 24)
        mute_btn.setCursor(Qt.PointingHandCursor)
        mute_btn.setIcon(QIcon(theme.draw_vector_icon("mute" if sess["muted"] else "volume", 13, theme.t("danger") if sess["muted"] else ts)))
        mute_btn.setStyleSheet(f"QPushButton {{ background: transparent; border: none; border-radius: 6px; }} QPushButton:hover {{ background: {hov_bg}; }}")
        mute_btn.clicked.connect(lambda checked=False, k=sess["key"], m=sess["muted"]: (set_app_session_mute(k, not m), self._rebuild_audio_content()))

        row.addWidget(icon_lbl)
        row.addLayout(mid, 1)
        row.addWidget(mute_btn)
        return card

    def _format_pomo(self) -> str:
        m = self._pomo_remaining_sec // 60
        s = self._pomo_remaining_sec % 60
        return f"{m:02d}:{s:02d}"

    def _set_pomo_preset(self, mins: int, is_break: bool):
        self._pomo_timer.stop()
        self._pomo_running = False
        self._pomo_is_break = is_break
        self._pomo_total_sec = mins * 60
        self._pomo_remaining_sec = mins * 60
        self._refresh_pomo_ui()

    def _toggle_pomo_run(self):
        if self._pomo_running:
            self._pomo_timer.stop()
            self._pomo_running = False
        else:
            if self._pomo_remaining_sec <= 0:
                self._pomo_remaining_sec = self._pomo_total_sec
            self._pomo_running = True
            self._pomo_timer.start()
        self._refresh_pomo_ui()

    def _reset_pomo(self):
        self._pomo_timer.stop()
        self._pomo_running = False
        self._pomo_remaining_sec = self._pomo_total_sec
        self._refresh_pomo_ui()

    def _on_pomo_tick(self):
        if self._pomo_remaining_sec > 0:
            self._pomo_remaining_sec -= 1
            self._refresh_pomo_ui()
            return
        self._pomo_timer.stop()
        self._pomo_running = False
        finished_break = self._pomo_is_break
        self._pomo_is_break = not finished_break
        self._pomo_total_sec = (5 * 60) if not finished_break else (25 * 60)
        self._pomo_remaining_sec = self._pomo_total_sec
        self._refresh_pomo_ui()
        msg = "Waktu istirahat selesai! Siap fokus lagi." if finished_break else "Sesi fokus selesai! Saatnya istirahat 5 menit."
        self.show_toast(msg)
        if self._on_notify:
            self._on_notify("Focus Timer Vesper", msg)

    def _refresh_pomo_ui(self):
        txt = self._format_pomo()
        self._pomo_time_lbl.setText(txt)
        self._pomo_phase_lbl.setText("ISTIRAHAT" if self._pomo_is_break else "SESI FOKUS")
        self._pomo_start_btn.setText("Jeda" if self._pomo_running else ("Mulai Rehat" if self._pomo_is_break else "Mulai Fokus"))
        show_badge = self._pomo_running and bool(self._settings.get("island_show_pomodoro", True))
        self._pomo_pill_lbl.setText(txt)
        self._pomo_pill_lbl.setVisible(show_badge)
        if self._state == "collapsed":
            self._animate_to_current()

    def _transport_btn(self, kind: str, icon_sz: int, cb, tip: str, primary: bool = False) -> QPushButton:
        btn = QPushButton()
        btn.setFixedSize(34 if primary else 28, 34 if primary else 28)
        btn.setCursor(Qt.PointingHandCursor)
        btn.setToolTip(tip)
        btn.setProperty("iconKind", kind)
        btn.setProperty("iconSz", icon_sz)
        btn.setProperty("isPrimary", primary)
        btn.clicked.connect(cb)
        return btn

    def apply_preferences(self):
        show_lyrics = bool(self._settings.get("island_show_lyrics", True))
        show_clip = bool(self._settings.get("island_show_clipboard", True))
        show_seek = bool(self._settings.get("island_show_seek", True))
        show_pomo = bool(self._settings.get("island_show_pomodoro", True))
        self._lyrics_col_host.setVisible(show_lyrics)
        self._lyrics_divider.setVisible(show_lyrics)
        self._clip_toggle_btn.setVisible(show_clip)
        self._pomo_toggle_btn.setVisible(show_pomo)
        self._seek_host.setVisible(show_seek)
        self._refresh_transport_icons()
        if not show_pomo and self._pomo_running:
            self._pomo_timer.stop()
            self._pomo_running = False
            self._pomo_pill_lbl.hide()
        if self._tab == "clipboard" and not show_clip:
            self._set_tab("media")
        if self._tab == "pomodoro" and not show_pomo:
            self._set_tab("media")
        self._lyrics_view.refresh_sync()
        if self._state == "expanded":
            self._animate_to_current()

    def apply_theme(self):
        self._pill.set_surface(
            str(self._settings.get("island_surface_style") or "solid"),
            str(self._settings.get("island_bg_color") or ""),
        )
        light_bg = self._pill.is_light_surface()
        self._lyrics_divider.set_light_surface(light_bg)

        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        tm = "#5C6875" if light_bg else theme.t("text_muted")
        title_fg = "#0B0E12" if light_bg else "#FFFFFF"
        bar_bg = "rgba(15,20,28,28)" if light_bg else "rgba(255,255,255,34)"
        bar_fill = "#182028" if light_bg else "#F4F6F8"

        self._handle_line.setStyleSheet(f"background: {theme.accent_rgba(200)}; border-radius: 2px;")
        self._dot.setStyleSheet(f"background: {acc}; border-radius: 3px;")
        self._track_lbl.setStyleSheet(f"color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 13px; font-weight: 600;")
        self._pomo_pill_lbl.setStyleSheet(
            f"color: {acc}; background: {theme.accent_rgba(28)}; border: 1px solid {theme.accent_rgba(110)}; "
            f"border-radius: 7px; padding: 1px 6px; font-family: '{theme.FONT_MONO}'; font-size: 11.5px; font-weight: 700;"
        )
        self._clock_lbl.setStyleSheet(f"color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: 13px; font-weight: 600;")

        sw_fg = QColor(acc).darker(155).name() if light_bg else acc
        sw_bg = theme.accent_rgba(34 if light_bg else 24)
        self._switch_btn.setStyleSheet(
            f"QPushButton {{ color: {sw_fg}; background: {sw_bg}; border: 1px solid {theme.accent_rgba(120)}; "
            f"border-radius: 11px; padding: 2px 10px; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 700; }}"
            f"QPushButton:hover {{ background: {theme.accent_rgba(52)}; }}"
        )
        self._net_icon.setPixmap(theme.draw_vector_icon("download", 13, tp))
        self._net_lbl.setStyleSheet(f"color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 11.5px; font-weight: 600;")
        self._stat_icon.set_light_surface(light_bg)
        self._stat_pct.setStyleSheet(f"color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 11.5px; font-weight: 700;")

        self._refresh_top_action_icons()
        self._toast_lbl.setStyleSheet(
            f"color: {acc_on}; background: {acc}; border-radius: 8px; padding: 3px 10px; "
            f"font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 700;"
        )

        self._exp_song.setStyleSheet(f"color: {title_fg}; font-family: '{theme.FONT_UI}'; font-size: 15.5px; font-weight: 700;")
        self._exp_artist.setStyleSheet(f"color: {ts}; font-family: '{theme.FONT_UI}'; font-size: 12.5px;")
        self._pos_lbl.setStyleSheet(f"color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: 11px;")
        self._dur_lbl.setStyleSheet(f"color: {ts}; font-family: '{theme.FONT_MONO}'; font-size: 11px;")

        self._seek_slider.setStyleSheet(
            f"QSlider::groove:horizontal {{ height: 6px; background: {bar_bg}; border-radius: 3px; }} "
            f"QSlider::sub-page:horizontal {{ background: {bar_fill}; border-radius: 3px; }} "
            f"QSlider::handle:horizontal {{ width: 14px; height: 14px; margin: -4px 0; border-radius: 7px; background: {title_fg}; }} "
            "QSlider::handle:horizontal:disabled { width: 0px; height: 0px; margin: 0px; background: transparent; }"
        )

        self._lyrics_view.set_light_surface(light_bg)
        self._lyrics_view.update()
        self._lyrics_plain.setStyleSheet(f"color: {tp}; font-family: '{theme.FONT_UI}'; font-size: 13px; line-height: 1.4;")

        self._clip_capture_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 9px; padding: 6px 10px; "
            f"font-family: '{theme.FONT_UI}'; font-size: 12px; font-weight: 700; }}"
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        self._clip_clear_btn.setStyleSheet(
            f"QPushButton {{ background: {'rgba(0,0,0,16)' if light_bg else 'rgba(255,255,255,14)'}; color: {ts}; border: 1px solid {'rgba(0,0,0,28)' if light_bg else 'rgba(255,255,255,22)'}; "
            f"border-radius: 9px; padding: 6px 10px; font-family: '{theme.FONT_UI}'; font-size: 12px; }}"
            f"QPushButton:hover {{ background: {'rgba(0,0,0,28)' if light_bg else 'rgba(255,255,255,28)'}; color: {tp}; }}"
        )

        self._pomo_phase_lbl.setStyleSheet(f"color: {acc}; font-family: '{theme.FONT_UI}'; font-size: 12px; font-weight: 700; letter-spacing: 0.8px;")
        self._pomo_time_lbl.setStyleSheet(f"color: {title_fg}; font-family: '{theme.FONT_MONO}'; font-size: 30px; font-weight: 700;")
        for pb in self._pomo_preset_btns:
            pb.setStyleSheet(
                f"QPushButton {{ background: rgba(255,255,255,12); color: {tp}; border: 1px solid rgba(255,255,255,24); "
                f"border-radius: 8px; padding: 5px 6px; font-family: '{theme.FONT_MONO}'; font-size: 11.5px; font-weight: 600; }} "
                f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(32)}; }}"
            )
        self._pomo_start_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 9px; padding: 7px 14px; "
            f"font-family: '{theme.FONT_UI}'; font-size: 12px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        self._pomo_reset_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,14); color: {ts}; border: 1px solid rgba(255,255,255,24); "
            f"border-radius: 9px; padding: 7px 14px; font-family: '{theme.FONT_UI}'; font-size: 12px; }} "
            f"QPushButton:hover {{ background: rgba(255,255,255,28); color: {tp}; }}"
        )

        self._refresh_transport_icons()
        self._apply_media_app_vol_theme(light_bg)
        self._apply_audio_view_theme(light_bg)
        self._apply_pill_style(self._state, self._media_visible)
        self._rebuild_clipboard_view()
        self._mini_disc.update()
        self._big_disc.update()
        self._spectrum.update()

    def _refresh_top_action_icons(self):
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        light_bg = self._pill.is_light_surface()
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        btn_bg = "rgba(0,0,0,18)" if light_bg else "rgba(255,255,255,16)"
        btn_hov = "rgba(0,0,0,34)" if light_bg else "rgba(255,255,255,32)"

        pomo_active = (self._tab == "pomodoro")
        self._pomo_toggle_btn.setIcon(QIcon(theme.draw_vector_icon("timer", 13, acc_on if pomo_active else (acc if self._pomo_running else tp))))
        self._pomo_toggle_btn.setStyleSheet(
            f"QPushButton {{ background: {acc if pomo_active else (theme.accent_rgba(26) if self._pomo_running else btn_bg)}; border: none; border-radius: 13px; }} "
            f"QPushButton:hover {{ background: {acc if pomo_active else btn_hov}; }}"
        )
        clip_active = (self._tab == "clipboard")
        self._clip_toggle_btn.setIcon(QIcon(theme.draw_vector_icon("clipboard", 13, acc_on if clip_active else tp)))
        self._clip_toggle_btn.setStyleSheet(
            f"QPushButton {{ background: {acc if clip_active else btn_bg}; border: none; border-radius: 13px; }} "
            f"QPushButton:hover {{ background: {acc if clip_active else btn_hov}; }}"
        )
        aud_active = (self._tab == "audio")
        self._audio_hub_btn.setIcon(QIcon(theme.draw_vector_icon("headset", 13, acc_on if aud_active else tp)))
        self._audio_hub_btn.setStyleSheet(
            f"QPushButton {{ background: {acc if aud_active else btn_bg}; border: none; border-radius: 13px; }} "
            f"QPushButton:hover {{ background: {acc if aud_active else btn_hov}; }}"
        )
        self._hide_btn.setIcon(QIcon(theme.draw_vector_icon("close", 11, ts)))
        self._hide_btn.setStyleSheet(
            f"QPushButton {{ background: {btn_bg}; border: none; border-radius: 13px; }} "
            f"QPushButton:hover {{ background: {btn_hov}; }}"
        )

    def _refresh_transport_icons(self):
        acc = theme.t("accent")
        light_bg = self._pill.is_light_surface()
        tp = "#101418" if light_bg else theme.t("text_primary")
        ts = "#424D59" if light_bg else theme.t("text_secondary")
        play_col = "#0B0E12" if light_bg else "#FFFFFF"
        hov_bg = "rgba(0,0,0,20)" if light_bg else "rgba(255,255,255,22)"
        muted = self._media_audio_muted or self._volume.get_mute()
        flyout_open = hasattr(self, "_vol_flyout") and self._vol_flyout.isVisible()
        lyrics_on = bool(self._settings.get("island_show_lyrics", True))
        self._mute_btn.setIcon(QIcon(theme.draw_vector_icon("mute" if muted else "volume", 14, theme.t("danger") if muted else (acc if flyout_open else ts))))
        self._prev_btn.setIcon(QIcon(theme.draw_vector_icon("prev", 16, tp)))
        self._play_btn.setIcon(QIcon(theme.draw_vector_icon("pause" if self._is_playing else "play", 20, play_col)))
        self._next_btn.setIcon(QIcon(theme.draw_vector_icon("next", 16, tp)))
        self._lyrics_toggle_btn.setIcon(QIcon(theme.draw_vector_icon("lyrics", 14, acc if lyrics_on else ts)))
        self._jump_btn.setIcon(QIcon(theme.draw_vector_icon("external", 13, ts)))

        for b in (self._mute_btn, self._prev_btn, self._play_btn, self._next_btn, self._jump_btn):
            rad = 17 if b is self._play_btn else 14
            b.setStyleSheet(
                f"QPushButton {{ background: transparent; border: none; border-radius: {rad}px; }} "
                f"QPushButton:hover {{ background: {hov_bg}; }}"
            )
        self._lyrics_toggle_btn.setStyleSheet(
            f"QPushButton {{ background: {theme.accent_rgba(30) if lyrics_on else 'transparent'}; "
            f"border: 1px solid {theme.accent_rgba(110) if lyrics_on else 'transparent'}; border-radius: 14px; }} "
            f"QPushButton:hover {{ background: {theme.accent_rgba(46) if lyrics_on else hov_bg}; }}"
        )

    def _build_vol_flyout(self) -> QFrame:
        box = QFrame(self)
        box.setObjectName("islandVolFlyout")
        box.setFixedSize(42, 116)
        col = QVBoxLayout(box)
        col.setContentsMargins(5, 7, 5, 7)
        col.setSpacing(5)
        col.setAlignment(Qt.AlignHCenter)

        self._app_vol_pct = QLabel("100%")
        self._app_vol_pct.setAlignment(Qt.AlignCenter)

        self._app_vol_slider = MinimalVolumeBar(
            self._on_media_app_vol_changed,
            on_drag_state=self._on_app_vol_drag_state,
        )
        self._app_vol_slider.setToolTip("Geser atau gulir roda mouse untuk volume aplikasi musik")

        col.addWidget(self._app_vol_pct)
        col.addWidget(self._app_vol_slider, 0, Qt.AlignHCenter)
        box.enterEvent = self._on_vol_flyout_enter
        box.leaveEvent = self._on_vol_flyout_leave
        return box

    def _toggle_lyrics_panel(self):
        self._settings["island_show_lyrics"] = not bool(self._settings.get("island_show_lyrics", True))
        save_settings(self._settings)
        self.apply_preferences()
        self._sync_animation_timers()

    def _set_tab(self, tab_key: str):
        self._tab = tab_key
        if hasattr(self, "_vol_flyout") and self._vol_flyout.isVisible():
            self._vol_flyout.hide()
            self._sync_window_mask()
        idx = 1 if tab_key == "clipboard" else (2 if tab_key == "pomodoro" else (3 if tab_key == "audio" else 0))
        self._body_stack.setCurrentIndex(idx)
        self._refresh_top_action_icons()
        if tab_key == "clipboard":
            self._rebuild_clipboard_view()
        elif tab_key == "audio":
            self._refresh_audio_view()
        if self._state == "expanded":
            self._animate_to_current()

    def _toggle_clipboard_mode(self):
        self._set_tab("media" if self._tab == "clipboard" else "clipboard")

    def _toggle_pomo_mode(self):
        self._set_tab("media" if self._tab == "pomodoro" else "pomodoro")

    def _toggle_audio_mode(self):
        self._set_tab("media" if self._tab == "audio" else "audio")

    def _reposition_toast(self):
        if not self._toast_lbl.isVisible():
            return
        pw = self._pill.width()
        ph = self._pill.height()
        if pw <= 40 or ph <= 40:
            return
        self._toast_lbl.adjustSize()
        tw = min(pw - 32, max(160, self._toast_lbl.sizeHint().width() + 20))
        th = max(24, self._toast_lbl.sizeHint().height())
        tx = (pw - tw) // 2
        ty = max(8, ph - th - 10)
        self._toast_lbl.setGeometry(tx, ty, tw, th)
        self._toast_lbl.raise_()

    def show_toast(self, message: str):
        if not message:
            return
        self._toast_text = message
        self._toast_lbl.setText(message)
        self._toast_lbl.show()
        self._reposition_toast()
        self._toast_timer.start(2200)

    def _clear_toast(self):
        self._toast_text = ""
        self._toast_lbl.hide()

    def _capture_clipboard(self):
        msg = self._clipboard.capture_from_system_clipboard()
        self.show_toast(msg or "Clipboard kosong atau tidak didukung")

    def _rebuild_clipboard_view(self):
        while self._clip_col.count():
            item = self._clip_col.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

        items = self._clipboard.items()
        if not items:
            empty = QLabel("Tarik & lepas file/gambar ke Dynamic Island, atau klik '+ Simpan Clipboard Sekarang'.")
            empty.setWordWrap(True)
            empty.setAlignment(Qt.AlignCenter)
            empty.setStyleSheet(f"color: {theme.t('text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 12px; padding: 24px 10px;")
            self._clip_col.addWidget(empty)
            self._clip_col.addStretch(1)
            return

        for it in items:
            self._clip_col.addWidget(self._make_clip_row(it))
        self._clip_col.addStretch(1)

    def _make_clip_row(self, it: dict) -> QFrame:
        acc = theme.t("accent")
        pinned = bool(it.get("pinned"))
        row_card = QFrame()
        row_card.setStyleSheet(
            f"QFrame {{ background: rgba(255,255,255,10); border: 1px solid {theme.accent_rgba(115) if pinned else 'rgba(255,255,255,18)'}; border-radius: 10px; }}"
        )
        r = QHBoxLayout(row_card)
        r.setContentsMargins(9, 5, 8, 5)
        r.setSpacing(8)

        icon_lbl = QLabel()
        icon_lbl.setFixedSize(22, 22)
        icon_lbl.setStyleSheet("border: none; background: transparent;")
        kind = it.get("kind", "text")
        content = it.get("content", "")
        if kind == "image" or (kind == "file" and os.path.splitext(content)[1].lower() in IMAGE_EXTS):
            pix = QPixmap(content)
            icon_lbl.setPixmap(pix.scaled(22, 22, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation) if not pix.isNull() else theme.draw_vector_icon("image", 14, acc))
        elif kind == "file":
            icon_lbl.setPixmap(self._icon_provider.icon(QFileInfo(content)).pixmap(18, 18))
        else:
            icon_lbl.setPixmap(theme.draw_vector_icon("clipboard", 14, acc))

        btn = DraggableClipButton(
            it,
            lambda item: self.show_toast(self._clipboard.copy_item_to_clipboard(item)),
            self._set_dragging_out,
        )
        btn.setStyleSheet(
            f"QPushButton {{ text-align: left; border: none; background: transparent; color: {theme.t('text_primary')}; "
            f"font-family: '{theme.FONT_UI}'; font-size: 12px; }}"
            f"QPushButton:hover {{ color: {acc}; }}"
        )

        pin_btn = QPushButton()
        pin_btn.setFixedSize(22, 22)
        pin_btn.setCursor(Qt.PointingHandCursor)
        pin_btn.setIcon(QIcon(theme.draw_vector_icon("pin", 11, acc if pinned else theme.t("text_muted"))))
        pin_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(255,255,255,20); }")
        pin_btn.clicked.connect(lambda checked=False, cid=it["id"]: self._clipboard.toggle_pin(cid))

        del_btn = QPushButton()
        del_btn.setFixedSize(22, 22)
        del_btn.setCursor(Qt.PointingHandCursor)
        del_btn.setIcon(QIcon(theme.draw_vector_icon("trash", 11, theme.t("text_muted"))))
        del_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 5px; } QPushButton:hover { background: rgba(244,63,94,45); }")
        del_btn.clicked.connect(lambda checked=False, cid=it["id"]: self._clipboard.remove_item(cid))

        r.addWidget(icon_lbl)
        r.addWidget(btn, 1)
        r.addWidget(pin_btn)
        r.addWidget(del_btn)
        return row_card

    def nudge_topmost(self):
        if self.isVisible():
            raise_window_topmost(int(self.winId()))

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))
        self._position_top_center()
        self.nudge_topmost()
        if self._settings.get("ui_animations", True):
            self._animate_entrance()

    def _animate_entrance(self):
        prev = getattr(self, "_entrance_anim", None)
        if prev is not None:
            prev.stop()
        end_pos = self.pos()
        start_pos = QPoint(end_pos.x(), end_pos.y() - 12)
        self.move(start_pos)
        p_anim = QPropertyAnimation(self, b"pos", self)
        p_anim.setDuration(220)
        p_anim.setEasingCurve(QEasingCurve.OutCubic)
        p_anim.setStartValue(start_pos)
        p_anim.setEndValue(end_pos)
        self._entrance_anim = p_anim
        p_anim.start()

    def _set_dragging_out(self, active: bool):
        self._dragging_out = active

    def _sync_window_mask(self, rect: QRect = None):
        r = rect if rect is not None else self._pill.geometry()
        if r.width() < 4 or r.height() < 4:
            return
        pad = 6 if self._state == "handle" else 4
        masked = r.adjusted(-pad, -pad, pad, pad).intersected(self.rect())
        if not masked.isEmpty():
            region = QRegion(masked)
            if hasattr(self, "_vol_flyout") and self._vol_flyout.isVisible():
                vf = self._vol_flyout.geometry().adjusted(-2, -8, 2, 2).intersected(self.rect())
                if not vf.isEmpty():
                    region = region.united(QRegion(vf))
            self.setMask(region)

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow() and self._state == "expanded" and not self._dragging_out:
            if (time.monotonic() - self._expanded_at) < 0.35:
                return
            local_cursor = self.mapFromGlobal(QCursor.pos())
            if self._pill.geometry().adjusted(-8, -8, 8, 8).contains(local_cursor):
                return
            if hasattr(self, "_vol_flyout") and self._vol_flyout.isVisible() and self._vol_flyout.geometry().adjusted(-8, -10, 8, 8).contains(local_cursor):
                return
            self._apply_state("collapsed", animate=True, persist=False)

    def dragEnterEvent(self, event):
        if event.mimeData().hasUrls() or event.mimeData().hasText():
            self._drop_hover = True
            self._apply_pill_style(self._state, self._media_visible)
            event.acceptProposedAction()
        else:
            event.ignore()

    def dragLeaveEvent(self, event):
        self._drop_hover = False
        self._apply_pill_style(self._state, self._media_visible)

    def dropEvent(self, event):
        self._drop_hover = False
        self._apply_pill_style(self._state, self._media_visible)
        mime = event.mimeData()
        added = 0
        if mime.hasUrls():
            for url in mime.urls()[:6]:
                if url.isLocalFile() and self._clipboard.add_file(url.toLocalFile()):
                    added += 1
        elif mime.hasText():
            if self._clipboard.add_text(mime.text()):
                added = 1
        if added:
            self._set_tab("clipboard")
            self._apply_state("expanded", animate=True, persist=False)
            self.show_toast(f"{added} item masuk ke Clipboard Shelf")
        event.acceptProposedAction()

    def enterEvent(self, event):
        super().enterEvent(event)
        if self._state == "collapsed" and not self._hovered:
            self._hovered = True
            self._animate_to_current()

    def leaveEvent(self, event):
        super().leaveEvent(event)
        if self._hovered:
            self._hovered = False
            if self._state == "collapsed":
                self._animate_to_current()

    def mousePressEvent(self, event):
        if hasattr(self, "_vol_flyout") and self._vol_flyout.isVisible():
            if not self._vol_flyout.geometry().contains(event.position().toPoint()):
                self._vol_flyout.hide()
                self._sync_window_mask()
        if event.button() == Qt.LeftButton and self._pill.geometry().contains(event.position().toPoint()):
            self._press_y = event.globalPosition().y()
            self._drag_triggered = False

    def mouseMoveEvent(self, event):
        if self._press_y is None or self._drag_triggered:
            return
        dy = event.globalPosition().y() - self._press_y
        if self._state == "handle" and dy >= 14:
            self._drag_triggered = True
            self._apply_state("collapsed", animate=True, persist=True)
        elif self._state == "collapsed" and dy <= -16:
            self._drag_triggered = True
            self._apply_state("handle", animate=True, persist=True)
        elif self._state == "collapsed" and dy >= 22:
            self._drag_triggered = True
            self._apply_state("expanded", animate=True, persist=False)
        elif self._state == "expanded" and dy <= -24:
            self._drag_triggered = True
            self._apply_state("collapsed", animate=True, persist=False)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self._press_y is not None and not self._drag_triggered:
            if self._pill.geometry().contains(event.position().toPoint()):
                if self._state == "handle":
                    self._apply_state("collapsed", animate=True, persist=True)
                elif self._state == "collapsed":
                    self._apply_state("expanded", animate=True, persist=False)
        self._press_y = None
        self._drag_triggered = False

    def contextMenuEvent(self, event):
        menu = QMenu(self)
        act_toggle = menu.addAction("Tarik Turun Dynamic Island" if self._state == "handle" else "Sembunyikan ke Garis Tipis")
        act_clip = menu.addAction("Buka Clipboard Shelf")
        act_music = menu.addAction("Lompat ke Pemutar Musik")
        act_audio = menu.addAction("Audio Hub & Mixer")
        act_cfg = menu.addAction("Pengaturan & Tema Vesper")
        menu.addSeparator()
        act_quit = menu.addAction("Keluar Vesper")
        chosen = menu.exec(event.globalPos())
        if chosen == act_toggle:
            self._apply_state("collapsed" if self._state == "handle" else "handle", animate=True, persist=True)
        elif chosen == act_clip:
            self._set_tab("clipboard")
            self._apply_state("expanded", animate=True, persist=False)
        elif chosen == act_music:
            self._on_jump_music()
        elif chosen == act_audio:
            self._set_tab("audio")
            self._apply_state("expanded", animate=True, persist=False)
        elif chosen == act_cfg:
            self._on_open_settings()
        elif chosen == act_quit:
            self._on_quit()

    def _position_top_center(self):
        screen = QApplication.primaryScreen()
        if not screen:
            return
        avail = screen.availableGeometry()
        x = avail.x() + (avail.width() - self.width()) // 2
        self.move(x, avail.y())
        self._sync_window_mask()

    def _pill_rect(self, state: str, media_active: bool) -> QRect:
        if state == "handle":
            w, h, y = HANDLE_W, HANDLE_H, 0
        elif state == "expanded":
            show_lyrics = bool(self._settings.get("island_show_lyrics", True))
            if self._tab == "clipboard":
                w, h = 440, EXPANDED_CLIP_H
            elif self._tab == "pomodoro":
                w, h = 396, 196
            elif self._tab == "audio":
                w, h = EXPANDED_AUDIO_W, EXPANDED_AUDIO_H
            elif media_active:
                w = EXPANDED_DUAL_W if show_lyrics else EXPANDED_SINGLE_W
                h = EXPANDED_MEDIA_H
            else:
                w = EXPANDED_DUAL_W if show_lyrics else EXPANDED_SINGLE_W
                h = EXPANDED_IDLE_H
            y = 6
        else:
            bump = 10 if self._hovered else 0
            pomo_extra = 58 if (self._pomo_running and self._settings.get("island_show_pomodoro", True)) else 0
            w = (MEDIA_COLLAPSED_W if media_active else IDLE_COLLAPSED_W) + bump + pomo_extra
            h = (MEDIA_COLLAPSED_H if media_active else IDLE_COLLAPSED_H) + (2 if self._hovered else 0)
            y = 6
        return QRect((self.width() - w) // 2, y, w, h)

    def _apply_pill_style(self, state: str, media_active: bool):
        if state == "handle" and not self._drop_hover:
            self._pill.configure(19.0, transparent=True, drop_glow=False)
            return
        rad = 26.0 if state == "expanded" else 19.0
        self._pill.configure(rad, transparent=False, drop_glow=self._drop_hover)

    def _animate_to_current(self):
        target = self._pill_rect(self._state, self._media_visible)
        self._anim.stop()
        if not self._settings.get("ui_animations", True):
            self._pill.setGeometry(target)
            self._sync_window_mask(target)
            return
        self._sync_window_mask(self._pill.geometry().united(target))
        self._anim.setStartValue(self._pill.geometry())
        self._anim.setEndValue(target)
        self._anim.start()

    def _apply_state(self, new_state: str, animate: bool = True, persist: bool = False):
        self._state = new_state
        if new_state != "expanded" and hasattr(self, "_vol_flyout"):
            self._vol_flyout.hide()
        if new_state != "expanded" and hasattr(self, "_toast_lbl"):
            self._toast_lbl.hide()
        if new_state == "expanded":
            self._expanded_at = time.monotonic()
        if persist:
            self._settings["island_hidden_handle"] = (new_state == "handle")
            save_settings(self._settings)
        self._apply_pill_style(new_state, self._media_visible)
        idx = 0 if new_state == "handle" else (2 if new_state == "expanded" else 1)
        self._stack.setCurrentIndex(idx)
        target = self._pill_rect(new_state, self._media_visible)
        if animate and self._settings.get("ui_animations", True):
            self._anim.stop()
            self._sync_window_mask(self._pill.geometry().united(target))
            self._anim.setStartValue(self._pill.geometry())
            self._anim.setEndValue(target)
            self._anim.start()
        else:
            self._pill.setGeometry(target)
            self._sync_window_mask(target)

        if new_state == "expanded":
            self._quick_sync_media()
            self.raise_()
            self.nudge_topmost()
            self.activateWindow()
        self._sync_animation_timers()

    def _apply_media_visibility(self, visible: bool, animate: bool = True):
        self._media_visible = visible
        self._mini_disc.setVisible(visible)
        self._track_lbl.setVisible(visible)
        self._spectrum.setVisible(visible)
        self._dot.setVisible(not visible)
        if visible:
            self._collapsed_row.setContentsMargins(10, 4, 12, 4)
            self._collapsed_row.setAlignment(Qt.AlignVCenter)
        else:
            self._collapsed_row.setContentsMargins(12, 4, 12, 4)
            self._collapsed_row.setAlignment(Qt.AlignCenter)
        if self._state != "handle":
            self._apply_pill_style(self._state, visible)
            if animate:
                self._animate_to_current()
            else:
                self._pill.setGeometry(self._pill_rect(self._state, visible))
                self._sync_window_mask()

    def _on_lyric_clicked(self, ts: float):
        if not self._settings.get("lyrics_click_seek", True):
            return
        if not self._current_media or ts is None:
            return
        offset_sec = float(getattr(self._current_media, "lyric_offset_sec", 0.0) or 0.0) + (
            float(self._settings.get("lyrics_offset_ms", 0) or 0) / 1000.0
        )
        dur = float(self._current_media.duration_sec or 0.0)
        target_ts = max(0.0, ts - offset_sec)
        if dur > 0:
            target_ts = min(dur, target_ts)
        if not self._current_media.can_seek or dur <= 0:
            if self._current_media.source == "win32" and hasattr(self._smtc, "set_win32_position"):
                self._smtc.set_win32_position(target_ts)
                self._lyrics_view.jump_preview_position(target_ts)
                if dur > 0:
                    rem = max(0.0, dur - target_ts)
                    self._pos_lbl.setText(f"-{format_duration(rem)}")
                    val = int(round((target_ts / dur) * 1000.0))
                    self._seek_slider.setValue(max(0, min(1000, val)))
                else:
                    self._pos_lbl.setText(format_duration(target_ts))
                self.show_toast(f"Lirik disinkronkan ke {format_duration(target_ts)} ({self._current_media.app_name} tidak mendukung seek Windows)")
                return
            if "foobar" in f"{self._current_media.app_id} {self._current_media.app_name}".lower():
                self.show_toast("Salin ulang folder verdant & restart foobar2000 untuk seek lirik")
                return
            self.show_toast(f"{self._current_media.app_name} belum mendukung lompat waktu dari lirik")
            return
        ok = self._smtc.seek_to(target_ts)
        if ok:
            rem = max(0.0, dur - target_ts)
            self._pos_lbl.setText(f"-{format_duration(rem)}")
            val = int(round((target_ts / dur) * 1000.0))
            self._seek_slider.setValue(max(0, min(1000, val)))
            self._lyrics_view.jump_preview_position(target_ts)
            QTimer.singleShot(280, self._quick_sync_media)

    def _on_seek_click_jump(self, val: int):
        if not self._current_media or not self._current_media.can_seek or self._current_media.duration_sec <= 0:
            return
        sec = (val / 1000.0) * self._current_media.duration_sec
        rem = max(0.0, self._current_media.duration_sec - sec)
        self._pos_lbl.setText(f"-{format_duration(rem)}")
        self._smtc.seek_to(sec)
        self._lyrics_view.jump_preview_position(sec)
        QTimer.singleShot(260, self._quick_sync_media)

    def _on_seek_press(self):
        self._seeking = True

    def _on_seek_move(self, val: int):
        if self._current_media and self._current_media.duration_sec > 0:
            sec = (val / 1000.0) * self._current_media.duration_sec
            rem = max(0.0, self._current_media.duration_sec - sec)
            self._pos_lbl.setText(f"-{format_duration(rem)}")

    def _on_seek_release(self):
        self._seeking = False
        if not self._current_media or not self._current_media.can_seek or self._current_media.duration_sec <= 0:
            return
        sec = (self._seek_slider.value() / 1000.0) * self._current_media.duration_sec
        self._smtc.seek_to(sec)
        self._lyrics_view.jump_preview_position(sec)
        QTimer.singleShot(260, self._quick_sync_media)

    def _do_toggle_play(self):
        if not self._smtc.toggle_play_pause():
            return
        self._is_playing = not self._is_playing
        self._lyrics_view.set_playing(self._is_playing)
        self._refresh_transport_icons()
        self._sync_animation_timers()

    def _do_next(self):
        self._smtc.next_track()
        QTimer.singleShot(300, self._quick_sync_media)

    def _do_prev(self):
        self._smtc.prev_track()
        QTimer.singleShot(300, self._quick_sync_media)

    def _on_source_pill_clicked(self):
        if len(self._sessions_list) > 1:
            self._open_media_source_menu()
            return
        if self._current_media is not None:
            self._on_jump_music()
            return
        if self._is_playing:
            self._set_tab("audio")
            return
        self._on_open_settings()

    def _open_media_source_menu(self):
        if len(self._sessions_list) <= 1:
            return
        self._dragging_out = True
        try:
            menu = QMenu(self)
            cur_id = self._current_media.app_id if self._current_media else ""
            actions = {}
            for s in self._sessions_list:
                prefix = "[Aktif] " if s.app_id == cur_id else ""
                state_tag = " (Play)" if s.is_playing else " (Pause)"
                act = menu.addAction(f"{prefix}{s.app_name} - {s.title[:26]}{state_tag}")
                actions[act] = s.app_id
            chosen = menu.exec(self._switch_btn.mapToGlobal(QPoint(0, self._switch_btn.height() + 4)))
            if chosen in actions:
                self._smtc.select_session(actions[chosen])
                self._quick_sync_media()
        finally:
            self._expanded_at = time.monotonic()
            self._dragging_out = False
            self.raise_()
            self.nudge_topmost()
            self.activateWindow()

    def _quick_sync_media(self):
        peak = self._volume.get_audio_peak()
        sessions, current = self._smtc.refresh(peak)
        self._apply_media_info(sessions, current, peak)

    def _find_media_audio_session(self, current):
        if current is None:
            return None
        sessions = list_app_audio_sessions()
        if not sessions:
            return None
        raw_id = (current.app_id or "").lower().strip()
        for pref in ("web:", "win32:"):
            if raw_id.startswith(pref):
                raw_id = raw_id[len(pref):]
        id_base = raw_id.split("!", 1)[0].split("_", 1)[0]
        if id_base.endswith(".exe"):
            id_base = id_base[:-4]
        name_low = (current.app_name or "").lower().strip()
        aliases = {
            "edge": "msedge",
            "microsoft edge": "msedge",
            "google chrome": "chrome",
            "brave browser": "brave",
            "mozilla firefox": "firefox",
        }
        alias_key = aliases.get(name_low, "")

        for s in sessions:
            sk = (s.get("key") or "").lower()
            sn = (s.get("name") or "").lower()
            if sk and (sk == id_base or sk == name_low or (alias_key and sk == alias_key) or sn == name_low):
                return s
        for s in sessions:
            sk = (s.get("key") or "").lower()
            if len(sk) >= 3 and (sk in raw_id or sk in name_low or (id_base and id_base in sk)):
                return s
        return None

    def _apply_media_app_vol_theme(self, light_bg: bool):
        tp = "#101418" if light_bg else theme.t("text_primary")
        r, g, b = self._pill.resolved_base_rgb()
        is_glass = (self._pill._surface_style == "glass")
        raw_a = max(0, min(255, int(theme.t("glass_alpha"))))
        alpha = max(24, min(244, raw_a + min(12, raw_a // 2))) if is_glass else 244
        bg = f"rgba({r}, {g}, {b}, {alpha})"
        bd = "rgba(15, 23, 42, 34)" if light_bg else "rgba(255, 255, 255, 36)"
        self._vol_flyout.setStyleSheet(
            f"QFrame#islandVolFlyout {{ background: {bg}; border: 1px solid {bd}; border-radius: 16px; }}"
        )
        self._app_vol_slider.set_style_state(light_bg, self._media_audio_muted)
        self._app_vol_pct.setStyleSheet(f"border: none; background: transparent; color: {tp}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px; font-weight: 700;")

    def _position_vol_flyout(self):
        pt = self._mute_btn.mapTo(self, QPoint(self._mute_btn.width() // 2, self._mute_btn.height()))
        pill_bot = self._pill.geometry().bottom()
        x = max(8, min(self.width() - self._vol_flyout.width() - 8, pt.x() - self._vol_flyout.width() // 2))
        y = min(self.height() - self._vol_flyout.height() - 4, pill_bot + 4)
        self._vol_flyout.move(x, y)
        self._vol_flyout.raise_()

    def _show_vol_flyout(self):
        self._vol_flyout_timer.stop()
        self._sync_media_app_volume(self._current_media, force=True)
        self._position_vol_flyout()
        if not self._vol_flyout.isVisible():
            self._vol_flyout.show()
            self._vol_flyout.raise_()
            self._sync_window_mask()
            self._refresh_transport_icons()

    def _on_vol_flyout_timeout(self):
        if self._app_vol_dragging:
            return
        local_win = self.mapFromGlobal(QCursor.pos())
        mute_rect = QRect(self._mute_btn.mapTo(self, QPoint(0, 0)), self._mute_btn.size()).adjusted(-6, -4, 6, 16)
        if self._vol_flyout.geometry().adjusted(-6, -14, 6, 6).contains(local_win) or mute_rect.contains(local_win):
            return
        self._vol_flyout.hide()
        self._sync_window_mask()
        self._refresh_transport_icons()

    def _on_mute_btn_enter(self, event):
        if self._state == "expanded" and self._tab == "media":
            self._show_vol_flyout()
        QPushButton.enterEvent(self._mute_btn, event)

    def _on_mute_btn_leave(self, event):
        self._vol_flyout_timer.start(240)
        QPushButton.leaveEvent(self._mute_btn, event)

    def _on_vol_flyout_enter(self, event):
        self._vol_flyout_timer.stop()
        QFrame.enterEvent(self._vol_flyout, event)

    def _on_vol_flyout_leave(self, event):
        if not self._app_vol_dragging:
            self._vol_flyout_timer.start(220)
        QFrame.leaveEvent(self._vol_flyout, event)

    def _on_app_vol_drag_state(self, dragging: bool):
        self._app_vol_dragging = bool(dragging)
        if not dragging:
            self._vol_flyout_timer.start(260)

    def _instant_mute_media_app(self):
        self._sync_media_app_volume(self._current_media, force=True)
        self._toggle_media_app_mute()

    def _on_mute_btn_wheel(self, event):
        dy = event.angleDelta().y()
        if dy == 0:
            return
        self._show_vol_flyout()
        step = 5 if dy > 0 else -5
        new_val = max(0, min(100, self._app_vol_slider.value() + step))
        self._app_vol_slider.setValue(new_val)
        self._on_media_app_vol_changed(new_val)
        self._vol_flyout_timer.start(1400)
        event.accept()

    def _sync_media_app_volume(self, current, force: bool = False):
        if not force and (self._state != "expanded" or self._tab != "media" or not self._vol_flyout.isVisible()):
            return
        if self._app_vol_dragging:
            return
        sess = self._find_media_audio_session(current)
        self._updating_app_vol = True
        try:
            if sess:
                self._media_audio_key = sess["key"]
                self._media_audio_name = sess["name"]
                self._media_audio_muted = bool(sess["muted"])
                vol = max(0, min(100, int(sess["volume"])))
                tip = f"Volume khusus {self._media_audio_name}"
            else:
                self._media_audio_key = ""
                self._media_audio_name = "Master"
                self._media_audio_muted = bool(self._volume.get_mute())
                vol = int(round(self._volume.get_volume() * 100.0))
                tip = "Master Volume"
            self._app_vol_slider.setValue(vol)
            self._app_vol_pct.setText("Mute" if self._media_audio_muted else f"{vol}%")
            self._app_vol_slider.setToolTip(tip)
            self._apply_media_app_vol_theme(self._pill.is_light_surface())
        finally:
            self._updating_app_vol = False

    def _on_media_app_vol_changed(self, val: int):
        if self._updating_app_vol:
            return
        if self._media_audio_key:
            set_app_session_volume(self._media_audio_key, val)
            if val > 0 and self._media_audio_muted:
                set_app_session_mute(self._media_audio_key, False)
                self._media_audio_muted = False
                self._apply_media_app_vol_theme(self._pill.is_light_surface())
        else:
            self._volume.set_volume(val / 100.0)
            if val > 0 and self._volume.get_mute():
                self._volume.set_mute(False)
                self._media_audio_muted = False
                self._apply_media_app_vol_theme(self._pill.is_light_surface())
        self._app_vol_pct.setText(f"{val}%")
        self._refresh_transport_icons()

    def _toggle_media_app_mute(self):
        if self._media_audio_key:
            new_mute = not self._media_audio_muted
            set_app_session_mute(self._media_audio_key, new_mute)
            self._media_audio_muted = new_mute
        else:
            new_mute = not self._volume.get_mute()
            self._volume.set_mute(new_mute)
            self._media_audio_muted = new_mute
        self._app_vol_pct.setText("Mute" if new_mute else f"{self._app_vol_slider.value()}%")
        self._apply_media_app_vol_theme(self._pill.is_light_surface())
        self._refresh_transport_icons()

    def _toggle_mute(self):
        self._volume.set_mute(not self._volume.get_mute())
        self._refresh_transport_icons()

    def _apply_media_info(self, sessions, current, peak: float):
        self._current_media = current
        self._sessions_list = list(sessions or [])
        now_ts = time.monotonic()
        audio_emitting = (peak >= AUDIO_PEAK_THRESHOLD and not self._volume.get_mute())
        if current is not None:
            if current.is_playing:
                self._last_audio_ts = now_ts
        elif audio_emitting:
            self._last_audio_ts = now_ts

        within_hold = (now_ts - self._last_audio_ts) <= AUDIO_HOLD_SECONDS and self._last_audio_ts > 0.0
        keep_expanded_paused = (self._state == "expanded" and self._tab == "media" and current is not None)
        show_media = bool(
            (current is not None and (current.is_playing or within_hold or keep_expanded_paused))
            or (current is None and audio_emitting)
        )
        if current is not None and show_media:
            self._is_playing = bool(current.is_playing)
            short_title = current.title if len(current.title) <= 23 else current.title[:22] + "..."
            self._track_lbl.setText(short_title)
            self._exp_song.setText(current.title[:24] + ("..." if len(current.title) > 24 else ""))
            self._exp_artist.setText((current.artist or current.app_name)[:28])
            if len(sessions) > 1:
                self._switch_btn.setText(f"{current.app_name} ({len(sessions)})")
                self._switch_btn.setToolTip("Klik untuk mengganti aplikasi media yang aktif di Dynamic Island")
            else:
                self._switch_btn.setText(current.app_name[:18])
                self._switch_btn.setToolTip(f"Sumber aktif: {current.app_name} — Klik untuk membuka aplikasinya")
            art_key = f"{current.app_id}|{current.artist}|{current.title}|{len(current.thumbnail_bytes)}"
            self._mini_disc.set_cover_bytes(current.thumbnail_bytes, art_key)
            self._big_disc.set_cover_bytes(current.thumbnail_bytes, art_key)

            live_pos = current.live_position()
            if current.duration_sec > 0:
                rem = max(0.0, current.duration_sec - live_pos)
                self._pos_lbl.setText(f"-{format_duration(rem)}")
                self._dur_lbl.setText(format_duration(current.duration_sec))
            else:
                self._pos_lbl.setText(format_duration(live_pos))
                self._dur_lbl.setText("--:--")

            seekable = bool(current.can_seek and current.duration_sec > 0)
            self._seek_slider.setEnabled(seekable)
            self._seek_slider.setCursor(Qt.PointingHandCursor if seekable else Qt.ArrowCursor)
            self._seek_slider.setToolTip(
                "Klik atau geser untuk memindahkan menit lagu"
                if seekable
                else f"{current.app_name} standar tidak membuka kontrol geser waktu ke Windows (seek aktif otomatis di Spotify, YouTube Music & Browser)"
            )
            if not self._seeking:
                val = int(round((live_pos / current.duration_sec) * 1000.0)) if current.duration_sec > 0 else 0
                self._seek_slider.setValue(max(0, min(1000, val)))

            if current.synced_lyrics:
                self._lyrics_view.set_lyrics_state(
                    f"{current.app_id}|{current.title}",
                    current.synced_lyrics,
                    live_pos,
                    current.duration_sec,
                    self._is_playing,
                    getattr(current, "lyric_offset_sec", 0.0),
                )
                self._lyrics_view.show()
                self._lyrics_scroll.hide()
            elif current.plain_lyrics:
                self._lyrics_plain.setText(current.plain_lyrics)
                self._lyrics_view.hide()
                self._lyrics_scroll.show()
            else:
                self._lyrics_view.set_placeholder("Lirik tidak ditemukan", "Putar lagu dengan judul & artis jelas")
                self._lyrics_view.show()
                self._lyrics_scroll.hide()
        elif audio_emitting:
            self._is_playing = True
            app_name = get_active_audio_app_name() or "Audio Aktif"
            self._track_lbl.setText(app_name)
            self._exp_song.setText(app_name)
            self._exp_artist.setText("Sedang memutar audio")
            self._switch_btn.setText(app_name[:18])
            self._switch_btn.setToolTip("Audio aktif — Klik untuk membuka Sound Mixer")
            self._lyrics_view.set_placeholder("Audio aktif terdeteksi", "")
            self._mini_disc.set_cover_bytes(b"", "")
            self._big_disc.set_cover_bytes(b"", "")
        else:
            self._is_playing = False
            self._exp_song.setText("Tidak ada lagu")
            self._exp_artist.setText("Putar musik untuk cover & lirik")
            self._switch_btn.setText(f"{datetime.now().strftime('%H:%M')}  Vesper")
            self._switch_btn.setToolTip("Klik untuk membuka Pengaturan Vesper")
            self._pos_lbl.setText("-00:00")
            self._dur_lbl.setText("00:00")
            self._seek_slider.setValue(0)
            self._seek_slider.setEnabled(False)
            self._lyrics_view.set_placeholder("Siap menampilkan lirik", "Drop file ke sini untuk Clipboard")
            self._mini_disc.set_cover_bytes(b"", "")
            self._big_disc.set_cover_bytes(b"", "")

        self._refresh_transport_icons()
        self._sync_media_app_volume(current if show_media else None)
        self._last_peak = peak
        if show_media != self._media_visible:
            self._apply_media_visibility(show_media, animate=True)
        self._sync_animation_timers()

    def _sync_animation_timers(self):
        playing_now = self._is_playing and self._media_visible
        collapsed_anim = playing_now and self._state == "collapsed"
        expanded_anim = playing_now and self._state == "expanded" and self._tab == "media"
        self._mini_disc.set_playing(collapsed_anim)
        self._spectrum.set_active(collapsed_anim, min(1.0, 0.38 + self._last_peak * 3.0))
        self._big_disc.set_playing(expanded_anim)
        self._lyrics_view.set_expanded_active(self._state == "expanded" and self._tab == "media")

    def update_media_push(self, media_sessions, active_media, peak: float):
        self._apply_media_info(media_sessions, active_media, peak)

    def update_snapshot(self, snap, media_sessions, active_media):
        now = datetime.now()
        self._clock_lbl.setText(now.strftime("%H:%M"))
        self._net_lbl.setText(_format_speed(getattr(snap, "net_down_bps", 0.0)))

        has_batt = bool(getattr(snap, "has_battery", False))
        charging = bool(getattr(snap, "is_charging", False))
        pct = float(snap.battery_percent) if has_batt else float(snap.cpu_percent)
        self._stat_icon.set_state(pct, has_batt, charging)
        self._stat_pct.setText(f"{pct:.0f}%")
        tip = (
            f"Baterai {pct:.0f}%" + (" (Mengisi daya)" if charging else "")
            if has_batt
            else f"Penggunaan CPU: {pct:.0f}%"
        )
        self._stat_icon.setToolTip(tip)
        self._stat_pct.setToolTip(tip)

        peak = self._volume.get_audio_peak()
        self._apply_media_info(media_sessions, active_media, peak)

        dot_color = theme.t("danger") if snap.cpu_percent >= 80 else (theme.t("warn") if snap.cpu_percent >= 55 else theme.t("accent"))
        if getattr(self, "_last_dot_color", None) != dot_color:
            self._last_dot_color = dot_color
            self._dot.setStyleSheet(f"background: {dot_color}; border-radius: 3px;")
