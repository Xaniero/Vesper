from datetime import datetime
import os
from PySide6.QtCore import QPoint, QRect, QRectF, Qt
from PySide6.QtGui import QColor, QFont, QPainter, QPen, QPixmap
from PySide6.QtWidgets import QApplication, QWidget
from settings_store import CLIP_CACHE_DIR
import theme
from win32_native import hide_from_alt_tab


class ScreenColorPickerOverlay(QWidget):
    def __init__(self, on_picked):
        super().__init__(None)
        self._on_picked = on_picked
        self._shot = QPixmap()
        self._img = None
        self._dpr = 1.0
        self._cursor_pos = QPoint(0, 0)
        self._cur_color = QColor("#FFFFFF")

        self.setWindowTitle("Vesper Color Picker")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setCursor(Qt.CrossCursor)
        self.setMouseTracking(True)

    def start_capture(self):
        screen = QApplication.primaryScreen()
        if not screen:
            return
        geo = screen.geometry()
        self._dpr = float(screen.devicePixelRatio() or 1.0)
        self._shot = screen.grabWindow(0)
        self._img = self._shot.toImage()
        self.setGeometry(geo)
        self._cursor_pos = self.mapFromGlobal(self.cursor().pos())
        self._sample_at(self._cursor_pos)
        self.show()
        self.raise_()
        self.activateWindow()
        hide_from_alt_tab(int(self.winId()))

    def _sample_at(self, pt: QPoint):
        if self._img is None or self._img.isNull():
            return
        ix = max(0, min(self._img.width() - 1, int(round(pt.x() * self._dpr))))
        iy = max(0, min(self._img.height() - 1, int(round(pt.y() * self._dpr))))
        self._cur_color = self._img.pixelColor(ix, iy)

    def mouseMoveEvent(self, event):
        self._cursor_pos = event.position().toPoint()
        self._sample_at(self._cursor_pos)
        self.update()

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._sample_at(event.position().toPoint())
            hx = self._cur_color.name().upper()
            QApplication.clipboard().setText(hx)
            self.hide()
            if self._on_picked:
                self._on_picked(hx)
        elif event.button() == Qt.RightButton:
            self.hide()

    def hideEvent(self, event):
        super().hideEvent(event)
        self._shot = QPixmap()
        self._img = None

    def keyPressEvent(self, event):
        if event.key() == Qt.Key_Escape:
            self.hide()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        if not self._shot.isNull():
            p.drawPixmap(self.rect(), self._shot)

        cx, cy = self._cursor_pos.x(), self._cursor_pos.y()
        acc = QColor(theme.t("accent"))
        card_w, card_h = 152, 54
        lx = cx + 22 if cx + 22 + card_w < self.width() - 10 else cx - 22 - card_w
        ly = cy + 22 if cy + 22 + card_h < self.height() - 10 else cy - 22 - card_h

        box = QRectF(lx, ly, card_w, card_h)
        p.setBrush(QColor(11, 14, 17, 236))
        p.setPen(QPen(acc, 1.5))
        p.drawRoundedRect(box, 12, 12)

        p.setBrush(self._cur_color)
        p.setPen(QPen(QColor(255, 255, 255, 160), 1.0))
        p.drawRoundedRect(QRectF(lx + 10, ly + 11, 32, 32), 8, 8)

        p.setPen(QColor("#FFFFFF"))
        f1 = QFont(theme.FONT_MONO, 10)
        f1.setPixelSize(13)
        f1.setWeight(QFont.Bold)
        p.setFont(f1)
        p.drawText(QRectF(lx + 50, ly + 9, 96, 18), Qt.AlignLeft | Qt.AlignVCenter, self._cur_color.name().upper())

        p.setPen(QColor(190, 200, 210, 200))
        f2 = QFont(theme.FONT_UI, 9)
        f2.setPixelSize(10)
        p.setFont(f2)
        p.drawText(QRectF(lx + 50, ly + 28, 96, 16), Qt.AlignLeft | Qt.AlignVCenter, "Klik: Salin | Esc")
        p.end()


class ScreenSnipOverlay(QWidget):
    def __init__(self, on_saved):
        super().__init__(None)
        self._on_saved = on_saved
        self._shot = QPixmap()
        self._dpr = 1.0
        self._start = None
        self._end = None

        self.setWindowTitle("Vesper Screen Snip")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setCursor(Qt.CrossCursor)
        self.setMouseTracking(True)

    def start_capture(self):
        screen = QApplication.primaryScreen()
        if not screen:
            return
        geo = screen.geometry()
        self._dpr = float(screen.devicePixelRatio() or 1.0)
        self._shot = screen.grabWindow(0)
        self._start = None
        self._end = None
        self.setGeometry(geo)
        self.show()
        self.raise_()
        self.activateWindow()
        hide_from_alt_tab(int(self.winId()))

    def _selection_rect(self) -> QRect:
        if self._start is None or self._end is None:
            return QRect()
        return QRect(self._start, self._end).normalized()

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._start = event.position().toPoint()
            self._end = self._start
            self.update()
        elif event.button() == Qt.RightButton:
            self.hide()

    def mouseMoveEvent(self, event):
        if self._start is not None:
            self._end = event.position().toPoint()
            self.update()

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self._start is not None:
            self._end = event.position().toPoint()
            sel = self._selection_rect()
            shot_ref = self._shot
            self.hide()
            if sel.width() >= 12 and sel.height() >= 12 and not shot_ref.isNull():
                crop_rect = QRect(
                    int(round(sel.x() * self._dpr)),
                    int(round(sel.y() * self._dpr)),
                    int(round(sel.width() * self._dpr)),
                    int(round(sel.height() * self._dpr)),
                )
                cropped = shot_ref.copy(crop_rect)
                if not cropped.isNull():
                    os.makedirs(CLIP_CACHE_DIR, exist_ok=True)
                    stamp = datetime.now().strftime("%Y%m%d_%H%M%S")
                    out_path = os.path.join(CLIP_CACHE_DIR, f"snip_{stamp}.png")
                    if cropped.save(out_path, "PNG"):
                        QApplication.clipboard().setPixmap(cropped)
                        if self._on_saved:
                            self._on_saved(out_path)
            self._start = None
            self._end = None
            self._shot = QPixmap()

    def hideEvent(self, event):
        super().hideEvent(event)
        self._shot = QPixmap()
        self._start = None
        self._end = None

    def keyPressEvent(self, event):
        if event.key() == Qt.Key_Escape:
            self.hide()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        if not self._shot.isNull():
            p.drawPixmap(self.rect(), self._shot)
        p.fillRect(self.rect(), QColor(5, 7, 10, 128))

        sel = self._selection_rect()
        acc = QColor(theme.t("accent"))
        if sel.width() > 2 and sel.height() > 2:
            src_r = QRectF(
                sel.x() * self._dpr,
                sel.y() * self._dpr,
                sel.width() * self._dpr,
                sel.height() * self._dpr,
            )
            p.drawPixmap(QRectF(sel), self._shot, src_r)
            p.setPen(QPen(acc, 2.0))
            p.setBrush(Qt.NoBrush)
            p.drawRect(sel)

            badge = f"{sel.width()} x {sel.height()}"
            bx = sel.x()
            by = sel.y() - 28 if sel.y() >= 34 else sel.bottom() + 8
            p.setBrush(QColor(11, 14, 17, 232))
            p.setPen(QPen(acc, 1.0))
            p.drawRoundedRect(QRectF(bx, by, 92, 22), 6, 6)
            p.setPen(QColor("#FFFFFF"))
            f = QFont(theme.FONT_MONO, 9)
            f.setPixelSize(11)
            f.setWeight(QFont.Bold)
            p.setFont(f)
            p.drawText(QRectF(bx, by, 92, 22), Qt.AlignCenter, badge)
        else:
            pill = QRectF((self.width() - 320) / 2.0, 26, 320, 34)
            p.setBrush(QColor(11, 14, 17, 232))
            p.setPen(QPen(acc, 1.2))
            p.drawRoundedRect(pill, 10, 10)
            p.setPen(QColor("#FFFFFF"))
            f = QFont(theme.FONT_UI, 10)
            f.setPixelSize(12)
            f.setWeight(QFont.DemiBold)
            p.setFont(f)
            p.drawText(pill, Qt.AlignCenter, "Seret area layar untuk tangkap  |  Esc batal")
        p.end()
