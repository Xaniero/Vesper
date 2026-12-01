from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QGuiApplication, QLinearGradient, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import (
    QDialog,
    QFrame,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QVBoxLayout,
    QWidget,
)

import theme
from version import APP_VERSION


TOUR_STEPS = (
    {
        "anchor": "center",
        "badge": "PENGENALAN",
        "icon": "vesper",
        "title": "Selamat Datang di Vesper",
        "subtitle": f"Liquid Glass Desktop Suite v{APP_VERSION} untuk Windows 10 & 11",
        "body": "Tour singkat ini memandu 4 area utama Vesper agar Anda langsung nyaman memakainya dalam 30 detik. Anda dapat melewatinya kapan saja.",
        "tips": (
            ("Dynamic Island", "Kapsul atas untuk kontrol musik, lirik sinkron, jaringan, dan Pomodoro."),
            ("Floating Dock", "Peluncur aplikasi bawah dengan tombol Kunci Widget terdedikasi."),
            ("Glass Widgets", "Jam, cuaca, monitor PC, kalender To-Do, dan pencarian cepat."),
        ),
    },
    {
        "anchor": "top",
        "badge": "AREA ATAS LAYAR",
        "icon": "music",
        "title": "Dynamic Island & Lirik Sinkron",
        "subtitle": "Arahkan kursor atau klik kapsul di atas layar",
        "body": "Kapsul atas otomatis menampilkan lagu yang sedang diputar lengkap dengan kontrol media, durasi, serta lirik yang mengikuti tempo.",
        "tips": (
            ("Tampil / Sembunyikan Lirik", "Klik tombol ikon lirik di sisi kanan kapsul bila ingin tampilan lebih ringkas."),
            ("Pomodoro & Clipboard", "Gunakan ikon timer dan clipboard di bar atas kapsul untuk fokus kerja."),
            ("Aman Saat Gaming", "Kapsul otomatis bersembunyi saat game fullscreen, tapi tetap tampil saat Chrome maximize."),
        ),
    },
    {
        "anchor": "bottom",
        "badge": "AREA BAWAH LAYAR",
        "icon": "windows",
        "title": "Floating Dock & Tombol Kunci",
        "subtitle": "Kelola aplikasi favorit dan status widget dari satu baris",
        "body": "Dock bawah menggantikan peluncur cepat harian Anda. Klik 1x untuk membuka aplikasi, klik lagi untuk minimize.",
        "tips": (
            ("Tambah Aplikasi / Web", "Klik tombol '+' untuk menambah file .exe, aplikasi Microsoft Store, atau link website."),
            ("Kunci Posisi Widget", "Klik ikon gembok di Dock untuk mengunci atau membuka geser widget kapan saja."),
            ("Menu Klik Kanan", "Klik kanan ikon aplikasi atau tombol musik untuk mengganti ikon, membuka pengaturan, atau menghapus."),
        ),
    },
    {
        "anchor": "center",
        "badge": "WIDGET MELAYANG",
        "icon": "widgets",
        "title": "Geser & Ubah Ukuran Widget",
        "subtitle": "Ukuran teks otomatis menyesuaikan saat widget diperbesar",
        "body": "Selama status gembok terbuka, Anda bebas memindahkan setiap kartu widget dan menarik tepinya untuk memperbesar atau memperkecil tampilan.",
        "tips": (
            ("Font Adaptif", "Memperbesar widget otomatis memperbesar font agar selalu nyaman dibaca."),
            ("Kalender & To-Do", "Klik tanggal di Kalender untuk menambah pengingat, atau sambungkan kalender .ics."),
            ("Kunci Setelah Rapi", "Aktifkan ikon gembok di Dock agar tata letak tidak bergeser tidak sengaja."),
        ),
    },
    {
        "anchor": "center",
        "badge": "KUSTOMISASI & UPDATE",
        "icon": "settings",
        "title": "Tema, Profil & Auto-Update",
        "subtitle": "Semua pengaturan ada di ikon logo Vesper di sisi kiri Dock",
        "body": "Ubah palet warna aksen, pilih tampilan Dynamic Island (Solid atau Liquid Glass), atur browser utama, hingga berbagi setup lewat file profil.",
        "tips": (
            ("Auto-Update Otomatis", "Setiap ada rilis baru di GitHub, Vesper akan memberi tahu agar Anda bisa update 1 klik."),
            ("Ekspor Profil (.json)", "Simpan tema dan susunan widget Anda untuk dipindahkan atau dibagikan ke teman."),
            ("Ulangi Tour Kapan Saja", "Tour ini dapat dibuka kembali lewat Pengaturan -> Umum atau ikon System Tray."),
        ),
    },
)


class OnboardingTourDialog(QDialog):
    def __init__(self, on_finish=None, on_open_settings=None, parent=None):
        super().__init__(parent)
        self._step = 0
        self._on_finish = on_finish
        self._on_open_settings = on_open_settings
        self._completed_notified = False
        self._drag_pos = None

        self.setWindowTitle("Panduan Cepat Vesper")
        self.setWindowIcon(theme.make_vesper_icon(32))
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.Dialog | Qt.WindowStaysOnTopHint)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setFixedWidth(496)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(12, 12, 12, 12)
        outer.setSpacing(0)

        self._card = QWidget(self)
        self._card.setStyleSheet("background: transparent;")
        col = QVBoxLayout(self._card)
        col.setContentsMargins(24, 22, 24, 20)
        col.setSpacing(12)

        top_row = QHBoxLayout()
        top_row.setSpacing(10)
        self._badge = QLabel("")
        self._badge.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,22); "
            f"border-radius: 10px; padding: 3px 10px; color: {theme.t('accent')}; "
            f"font-family: '{theme.FONT_MONO}'; font-size: 9.5px; font-weight: 700; letter-spacing: 0.7px;"
        )
        self._step_lbl = QLabel("")
        self._step_lbl.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_muted')}; "
            f"font-family: '{theme.FONT_MONO}'; font-size: 10.5px; font-weight: 600;"
        )
        self._btn_skip = QPushButton("Lewati")
        self._btn_skip.setCursor(Qt.PointingHandCursor)
        self._btn_skip.setStyleSheet(
            f"QPushButton {{ background: transparent; border: none; color: {theme.t('text_secondary')}; "
            "font-size: 11px; padding: 2px 6px; }"
            f"QPushButton:hover {{ color: {theme.t('text_primary')}; }}"
        )
        self._btn_skip.clicked.connect(self._finish_tour)

        top_row.addWidget(self._badge)
        top_row.addStretch(1)
        top_row.addWidget(self._step_lbl)
        top_row.addWidget(self._btn_skip)
        col.addLayout(top_row)

        self._progress_row = QHBoxLayout()
        self._progress_row.setSpacing(6)
        self._segments = []
        for _ in TOUR_STEPS:
            seg = QFrame()
            seg.setFixedHeight(4)
            self._segments.append(seg)
            self._progress_row.addWidget(seg, 1)
        col.addLayout(self._progress_row)

        hero = QHBoxLayout()
        hero.setSpacing(14)
        self._icon_box = QLabel()
        self._icon_box.setFixedSize(48, 48)
        self._icon_box.setAlignment(Qt.AlignCenter)
        hero.addWidget(self._icon_box, 0, Qt.AlignTop)

        h_text = QVBoxLayout()
        h_text.setContentsMargins(0, 0, 0, 0)
        h_text.setSpacing(2)
        self._title = QLabel("")
        self._title.setWordWrap(True)
        self._title.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; "
            f"font-family: '{theme.FONT_UI}'; font-size: 16.5px; font-weight: 700;"
        )
        self._subtitle = QLabel("")
        self._subtitle.setWordWrap(True)
        self._subtitle.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_secondary')}; "
            f"font-family: '{theme.FONT_UI}'; font-size: 11.5px;"
        )
        h_text.addWidget(self._title)
        h_text.addWidget(self._subtitle)
        hero_wrap = QWidget()
        hero_wrap.setStyleSheet("background: transparent;")
        hero_wrap.setLayout(h_text)
        hero.addWidget(hero_wrap, 1, Qt.AlignVCenter)
        col.addLayout(hero)

        self._body = QLabel("")
        self._body.setWordWrap(True)
        self._body.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; "
            f"font-family: '{theme.FONT_UI}'; font-size: 12px; line-height: 1.45;"
        )
        col.addWidget(self._body)

        self._tips_container = QFrame()
        self._tips_container.setStyleSheet(
            "QFrame { background: rgba(255,255,255,7); border: 1px solid rgba(255,255,255,16); border-radius: 12px; }"
        )
        self._tips_lay = QVBoxLayout(self._tips_container)
        self._tips_lay.setContentsMargins(14, 12, 14, 12)
        self._tips_lay.setSpacing(9)
        self._tip_rows = []
        for _ in range(3):
            trow = QHBoxLayout()
            trow.setSpacing(10)
            dot_col = QVBoxLayout()
            dot_col.setContentsMargins(0, 6, 0, 0)
            dot_col.setSpacing(0)
            dot = QFrame()
            dot.setFixedSize(6, 6)
            dot_col.addWidget(dot, 0, Qt.AlignTop)
            dot_col.addStretch(1)
            tcol = QVBoxLayout()
            tcol.setSpacing(2)
            th = QLabel("")
            th.setStyleSheet(
                f"background: transparent; border: none; color: {theme.t('text_primary')}; "
                f"font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 700;"
            )
            td = QLabel("")
            td.setWordWrap(True)
            td.setStyleSheet(
                f"background: transparent; border: none; color: {theme.t('text_secondary')}; "
                f"font-family: '{theme.FONT_UI}'; font-size: 11px;"
            )
            tcol.addWidget(th)
            tcol.addWidget(td)
            trow.addLayout(dot_col, 0)
            trow.addLayout(tcol, 1)
            self._tips_lay.addLayout(trow)
            self._tip_rows.append((dot, th, td))
        col.addWidget(self._tips_container)

        foot = QHBoxLayout()
        foot.setSpacing(8)
        self._btn_prev = QPushButton("Sebelumnya")
        self._btn_prev.setCursor(Qt.PointingHandCursor)
        self._btn_prev.clicked.connect(self._prev_step)

        self._btn_settings = QPushButton("Buka Pengaturan")
        self._btn_settings.setCursor(Qt.PointingHandCursor)
        self._btn_settings.clicked.connect(self._finish_and_open_settings)
        self._btn_settings.hide()

        self._btn_next = QPushButton("Lanjut")
        self._btn_next.setCursor(Qt.PointingHandCursor)
        self._btn_next.clicked.connect(self._next_step)

        foot.addWidget(self._btn_prev)
        foot.addStretch(1)
        foot.addWidget(self._btn_settings)
        foot.addWidget(self._btn_next)
        col.addLayout(foot)

        outer.addWidget(self._card)
        self._apply_button_styles()
        self._render_step()

    def _apply_button_styles(self):
        accent = theme.t("accent")
        ac = QColor(accent)
        lum = 0.299 * ac.red() + 0.587 * ac.green() + 0.114 * ac.blue()
        on_acc = "#07090B" if lum > 148 else "#FFFFFF"

        sec_css = (
            f"QPushButton {{ background: rgba(255,255,255,10); color: {theme.t('text_primary')}; "
            "border: 1px solid rgba(255,255,255,22); border-radius: 9px; padding: 8px 14px; font-size: 11.5px; font-weight: 500; }"
            "QPushButton:hover { background: rgba(255,255,255,20); border-color: rgba(255,255,255,40); }"
            "QPushButton:disabled { color: rgba(255,255,255,60); background: rgba(255,255,255,5); border-color: rgba(255,255,255,10); }"
        )
        pri_css = (
            f"QPushButton {{ background: {accent}; color: {on_acc}; border: none; "
            "border-radius: 9px; padding: 8px 18px; font-size: 11.5px; font-weight: 700; }"
            f"QPushButton:hover {{ background: {ac.lighter(110).name()}; }}"
        )
        self._btn_prev.setStyleSheet(sec_css)
        self._btn_settings.setStyleSheet(sec_css)
        self._btn_next.setStyleSheet(pri_css)

    def _render_step(self):
        accent = theme.t("accent")
        data = TOUR_STEPS[self._step]
        total = len(TOUR_STEPS)

        self._badge.setText(data["badge"])
        self._step_lbl.setText(f"Langkah {self._step + 1} dari {total}")
        self._title.setText(data["title"])
        self._subtitle.setText(data["subtitle"])
        self._body.setText(data["body"])

        for idx, seg in enumerate(self._segments):
            color = accent if idx <= self._step else "rgba(255, 255, 255, 22)"
            seg.setStyleSheet(f"background: {color}; border: none; border-radius: 2px;")

        if data["icon"] == "vesper":
            self._icon_box.setStyleSheet("background: transparent; border: none;")
            self._icon_box.setPixmap(theme.make_vesper_pixmap(48))
        else:
            self._icon_box.setStyleSheet(
                "background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,24); border-radius: 14px;"
            )
            self._icon_box.setPixmap(theme.draw_vector_icon(data["icon"], 24, accent))

        for (dot, th, td), (heading, desc) in zip(self._tip_rows, data["tips"]):
            dot.setStyleSheet(f"background: {accent}; border: none; border-radius: 3px;")
            th.setText(heading)
            td.setText(desc)

        is_last = self._step == total - 1
        self._btn_prev.setEnabled(self._step > 0)
        self._btn_settings.setVisible(is_last and callable(self._on_open_settings))
        self._btn_next.setText("Mulai Pakai Vesper" if is_last else "Lanjut")

        self._tips_container.updateGeometry()
        self._card.updateGeometry()
        self.layout().activate()
        hint_h = self.layout().sizeHint().height()
        self.setFixedHeight(max(390, hint_h + 6))
        self._position_for_anchor(data["anchor"])
        self.update()

    def _position_for_anchor(self, anchor: str):
        scr = QGuiApplication.primaryScreen()
        if not scr:
            return
        geo = scr.availableGeometry()
        w, h = self.width(), self.height()
        x = geo.left() + (geo.width() - w) // 2
        if anchor == "top":
            y = geo.top() + 86
        elif anchor == "bottom":
            y = geo.bottom() - h - 104
        else:
            y = geo.top() + (geo.height() - h) // 2
        y = max(geo.top() + 24, min(geo.bottom() - h - 24, y))
        self.move(x, y)

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        rect = QRectF(12, 12, self.width() - 24, self.height() - 24)
        rad = 20.0

        accent = QColor(theme.t("accent"))
        bg = QLinearGradient(rect.topLeft(), rect.bottomRight())
        bg.setColorAt(0.0, QColor(17, 23, 36, 244))
        bg.setColorAt(0.6, QColor(11, 15, 24, 246))
        bg.setColorAt(1.0, QColor(8, 10, 16, 248))
        p.setPen(Qt.NoPen)
        p.setBrush(bg)
        p.drawRoundedRect(rect, rad, rad)

        clip = QPainterPath()
        clip.addRoundedRect(rect, rad, rad)
        p.save()
        p.setClipPath(clip)
        sheen = QLinearGradient(rect.left(), rect.top(), rect.left(), rect.top() + 90)
        sheen.setColorAt(0.0, QColor(255, 255, 255, 20))
        sheen.setColorAt(1.0, QColor(255, 255, 255, 0))
        p.setBrush(sheen)
        p.drawRect(QRectF(rect.left(), rect.top(), rect.width(), 90))
        p.restore()

        rim = QLinearGradient(rect.topLeft(), rect.bottomRight())
        rim.setColorAt(0.0, QColor(255, 255, 255, 86))
        rim.setColorAt(0.45, QColor(accent.red(), accent.green(), accent.blue(), 135))
        rim.setColorAt(1.0, QColor(255, 255, 255, 34))
        p.setBrush(Qt.NoBrush)
        p.setPen(QPen(rim, 1.4))
        p.drawRoundedRect(rect.adjusted(0.7, 0.7, -0.7, -0.7), rad, rad)

        anchor = TOUR_STEPS[self._step]["anchor"]
        cx = rect.center().x()
        if anchor == "top":
            tri = QPainterPath()
            tri.moveTo(cx, rect.top() - 9)
            tri.lineTo(cx - 9, rect.top() + 1)
            tri.lineTo(cx + 9, rect.top() + 1)
            tri.closeSubpath()
            p.setPen(Qt.NoPen)
            p.setBrush(QColor(accent.red(), accent.green(), accent.blue(), 220))
            p.drawPath(tri)
        elif anchor == "bottom":
            tri = QPainterPath()
            tri.moveTo(cx, rect.bottom() + 9)
            tri.lineTo(cx - 9, rect.bottom() - 1)
            tri.lineTo(cx + 9, rect.bottom() - 1)
            tri.closeSubpath()
            p.setPen(Qt.NoPen)
            p.setBrush(QColor(accent.red(), accent.green(), accent.blue(), 220))
            p.drawPath(tri)

        p.end()

    def keyPressEvent(self, event):
        if event.key() == Qt.Key_Escape:
            self._finish_tour()
        elif event.key() in (Qt.Key_Right, Qt.Key_Return, Qt.Key_Enter):
            self._next_step()
        elif event.key() == Qt.Key_Left:
            self._prev_step()
        else:
            super().keyPressEvent(event)

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._drag_pos = event.globalPosition().toPoint() - self.frameGeometry().topLeft()
            event.accept()

    def mouseMoveEvent(self, event):
        if self._drag_pos is not None and (event.buttons() & Qt.LeftButton):
            self.move(event.globalPosition().toPoint() - self._drag_pos)
            event.accept()

    def mouseReleaseEvent(self, event):
        self._drag_pos = None

    def _prev_step(self):
        if self._step > 0:
            self._step -= 1
            self._render_step()

    def _next_step(self):
        if self._step < len(TOUR_STEPS) - 1:
            self._step += 1
            self._render_step()
        else:
            self._finish_tour()

    def _mark_done(self):
        if not self._completed_notified:
            self._completed_notified = True
            if callable(self._on_finish):
                self._on_finish()

    def _finish_tour(self):
        self._mark_done()
        self.accept()

    def _finish_and_open_settings(self):
        self._mark_done()
        self.accept()
        if callable(self._on_open_settings):
            self._on_open_settings()

    def closeEvent(self, event):
        self._mark_done()
        super().closeEvent(event)
