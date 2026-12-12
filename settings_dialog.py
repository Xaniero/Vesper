import copy
import os
from PySide6.QtCore import QFileInfo, QRectF, QSize, Qt, QTimer, QUrl
from PySide6.QtGui import QColor, QDesktopServices, QIcon, QPainter, QPen, QPixmap
from PySide6.QtWidgets import (
    QAbstractButton,
    QApplication,
    QColorDialog,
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
    QPushButton,
    QScrollArea,
    QSlider,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)
from security_policy import is_safe_local_executable
from version import APP_VERSION
from settings_store import (
    detect_default_music_player,
    export_profile_to_file,
    import_profile_from_file,
    save_settings,
)
import theme
from weather_service import search_locations
from win32_native import apply_win11_acrylic, detect_installed_browsers, resolve_lnk_target


def _scrollbar_qss(accent: str) -> str:
    return f"""
    QScrollBar:vertical {{
        background: transparent;
        width: 7px;
        margin: 4px 1px 4px 1px;
    }}
    QScrollBar::handle:vertical {{
        background: rgba(255, 255, 255, 42);
        border-radius: 3px;
        min-height: 28px;
    }}
    QScrollBar::handle:vertical:hover {{
        background: {accent};
    }}
    QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical,
    QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {{
        background: transparent;
        height: 0px;
    }}
    """


def _slider_qss(accent: str) -> str:
    return f"""
    QSlider::groove:horizontal {{
        height: 4px;
        border-radius: 2px;
        background: rgba(255, 255, 255, 24);
    }}
    QSlider::sub-page:horizontal {{
        height: 4px;
        border-radius: 2px;
        background: {accent};
    }}
    QSlider::handle:horizontal {{
        width: 14px;
        height: 14px;
        margin: -5px 0;
        border-radius: 7px;
        background: #F4F6F8;
        border: 2px solid {accent};
    }}
    QSlider::handle:horizontal:hover {{
        background: #FFFFFF;
    }}
    """


class VesperToggleSwitch(QAbstractButton):
    def __init__(self, checked: bool = False, accent_hex: str = None, parent=None):
        super().__init__(parent)
        self.setCheckable(True)
        self.setChecked(bool(checked))
        self.setCursor(Qt.PointingHandCursor)
        self.setFixedSize(36, 20)
        self._accent = QColor(accent_hex or theme.t("accent"))
        self._hovered = False

    def set_accent(self, accent_hex: str):
        self._accent = QColor(accent_hex)
        self.update()

    def enterEvent(self, event):
        self._hovered = True
        self.update()
        super().enterEvent(event)

    def leaveEvent(self, event):
        self._hovered = False
        self.update()
        super().leaveEvent(event)

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        w, h = float(self.width()), float(self.height())
        r = h / 2.0

        if self.isChecked():
            track_col = QColor(self._accent)
            border_col = QColor(255, 255, 255, 58 if self._hovered else 28)
            lum = 0.299 * track_col.red() + 0.587 * track_col.green() + 0.114 * track_col.blue()
            knob_col = QColor("#07090B") if lum > 148 else QColor("#FFFFFF")
            kx = w - h + 3.0
        else:
            track_col = QColor(255, 255, 255, 30 if self._hovered else 20)
            border_col = QColor(255, 255, 255, 58 if self._hovered else 36)
            knob_col = QColor(224, 230, 236, 225)
            kx = 3.0

        p.setBrush(track_col)
        p.setPen(QPen(border_col, 1.0))
        p.drawRoundedRect(QRectF(0.5, 0.5, w - 1.0, h - 1.0), r, r)

        knob_d = h - 6.0
        p.setPen(Qt.NoPen)
        p.setBrush(knob_col)
        p.drawEllipse(QRectF(kx, 3.0, knob_d, knob_d))
        p.end()


class ToggleSettingRow(QWidget):
    def __init__(self, title: str, checked: bool, subtitle: str = "", compact: bool = False, parent=None):
        super().__init__(parent)
        self.setCursor(Qt.PointingHandCursor)
        self.switch = VesperToggleSwitch(checked=checked)

        row = QHBoxLayout(self)
        row.setContentsMargins(2, 3 if compact else 5, 2, 3 if compact else 5)
        row.setSpacing(10)

        text_col = QVBoxLayout()
        text_col.setContentsMargins(0, 0, 0, 0)
        text_col.setSpacing(1)

        self._title_lbl = QLabel(title)
        self._title_lbl.setWordWrap(not compact)
        self._title_lbl.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; "
            f"font-size: {'11.5px' if compact else '12px'}; font-weight: {'500' if compact else '600'};"
        )
        text_col.addWidget(self._title_lbl)

        if subtitle:
            sub_lbl = QLabel(subtitle)
            sub_lbl.setWordWrap(True)
            sub_lbl.setStyleSheet(
                f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;"
            )
            text_col.addWidget(sub_lbl)

        row.addLayout(text_col, 1)
        row.addWidget(self.switch, 0, Qt.AlignVCenter)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton:
            self.switch.toggle()
        super().mouseReleaseEvent(event)

    def isChecked(self) -> bool:
        return self.switch.isChecked()

    def setChecked(self, val: bool):
        self.switch.setChecked(bool(val))

    def set_accent(self, accent_hex: str):
        self.switch.set_accent(accent_hex)


class WeatherLocationDialog(QDialog):
    QUICK_REGIONS = (
        ("Otomatis", "", None, None),
        ("Jakarta", "Jakarta", -6.2088, 106.8456),
        ("Bandung", "Bandung, Jawa Barat", -6.9175, 107.6191),
        ("Surabaya", "Surabaya, Jawa Timur", -7.2575, 112.7521),
        ("Yogyakarta", "Yogyakarta", -7.7956, 110.3695),
        ("Semarang", "Semarang, Jawa Tengah", -6.9667, 110.4167),
        ("Denpasar", "Denpasar, Bali", -8.6705, 115.2126),
        ("Medan", "Medan, Sumatera Utara", 3.5952, 98.6722),
        ("Makassar", "Makassar, Sulawesi Selatan", -5.1477, 119.4327),
        ("Malang", "Malang, Jawa Timur", -7.9666, 112.6326),
    )

    def __init__(self, current_city: str = "", parent=None):
        super().__init__(parent)
        self.selected_location = None
        self._results = []

        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        self.setWindowTitle("Pilih Daerah Cuaca - Vesper")
        self.setWindowIcon(theme.make_vesper_icon(32))
        self.setFixedSize(454, 474)
        self.setStyleSheet(
            f"QDialog {{ background-color: #0D1013; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; }}"
            + _scrollbar_qss(acc)
        )

        col = QVBoxLayout(self)
        col.setContentsMargins(18, 16, 18, 16)
        col.setSpacing(10)

        title = QLabel("Pilih Daerah Cuaca")
        title.setStyleSheet(f"color: {theme.t('text_primary')}; font-size: 15px; font-weight: 700;")
        sub = QLabel("Cari kecamatan, kabupaten, kota, atau negara mana saja.")
        sub.setStyleSheet(f"color: {theme.t('text_secondary')}; font-size: 11px;")
        col.addWidget(title)
        col.addWidget(sub)

        search_row = QHBoxLayout()
        search_row.setSpacing(6)
        self._query = QLineEdit(current_city)
        self._query.setPlaceholderText("Ketik nama daerah (mis. Denpasar, Depok, Sleman, Tokyo)...")
        self._query.setStyleSheet(
            f"QLineEdit {{ background: #14181D; color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,34); border-radius: 9px; padding: 8px 11px; font-size: 12px; }} "
            f"QLineEdit:focus {{ border-color: {acc}; }}"
        )
        self._query.returnPressed.connect(self._do_search)

        search_btn = QPushButton("Cari")
        search_btn.setCursor(Qt.PointingHandCursor)
        search_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 9px; padding: 8px 15px; font-size: 12px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        search_btn.clicked.connect(self._do_search)
        search_row.addWidget(self._query, 1)
        search_row.addWidget(search_btn)
        col.addLayout(search_row)

        self._status = QLabel("")
        self._status.setStyleSheet(f"color: {theme.t('text_secondary')}; font-size: 10.5px;")
        self._status.hide()
        col.addWidget(self._status)

        quick_lbl = QLabel("Pilihan Cepat")
        quick_lbl.setStyleSheet(f"color: {theme.t('text_secondary')}; font-size: 11px; font-weight: 700;")
        col.addWidget(quick_lbl)

        qgrid = QGridLayout()
        qgrid.setSpacing(6)
        for idx, (btn_txt, label, lat, lon) in enumerate(self.QUICK_REGIONS):
            qb = QPushButton(btn_txt)
            qb.setCursor(Qt.PointingHandCursor)
            qb.setStyleSheet(
                f"QPushButton {{ background: rgba(255,255,255,10); color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,22); border-radius: 8px; padding: 6px 6px; font-size: 11px; }} "
                f"QPushButton:hover {{ border-color: {acc}; background: {theme.accent_rgba(32)}; }}"
            )
            qb.clicked.connect(lambda checked=False, lb=label, la=lat, lo=lon: self._choose_direct(lb, la, lo))
            qgrid.addWidget(qb, idx // 5, idx % 5)
        col.addLayout(qgrid)

        self._list = QListWidget()
        self._list.setStyleSheet(
            f"QListWidget {{ background: #0A0C0F; border: 1px solid rgba(255,255,255,22); border-radius: 10px; padding: 5px; color: {theme.t('text_primary')}; font-size: 12px; outline: none; }} "
            f"QListWidget::item {{ padding: 7px 9px; border-radius: 7px; }} "
            f"QListWidget::item:hover {{ background: rgba(255,255,255,14); }} "
            f"QListWidget::item:selected {{ background: {theme.accent_rgba(62)}; color: #FFFFFF; }}"
        )
        self._list.itemDoubleClicked.connect(self._accept_row)
        col.addWidget(self._list, 1)

        footer = QHBoxLayout()
        footer.setSpacing(8)
        cancel_btn = QPushButton("Batal")
        cancel_btn.setCursor(Qt.PointingHandCursor)
        cancel_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,12); color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,24); border-radius: 8px; padding: 7px 14px; font-size: 11.5px; }} "
            "QPushButton:hover { background: rgba(255,255,255,24); }"
        )
        cancel_btn.clicked.connect(self.reject)

        pick_btn = QPushButton("Gunakan Daerah Terpilih")
        pick_btn.setCursor(Qt.PointingHandCursor)
        pick_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 8px; padding: 7px 14px; font-size: 11.5px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        pick_btn.clicked.connect(self._accept_row)
        footer.addStretch(1)
        footer.addWidget(cancel_btn)
        footer.addWidget(pick_btn)
        col.addLayout(footer)
        self._query.setFocus()

    def showEvent(self, event):
        super().showEvent(event)
        screen = QApplication.primaryScreen()
        if screen:
            avail = screen.availableGeometry()
            x = avail.x() + max(12, (avail.width() - self.width()) // 2)
            y = avail.y() + max(24, (avail.height() - 80 - self.height()) // 2)
            self.move(x, y)
        apply_win11_acrylic(int(self.winId()))

    def _do_search(self):
        raw = self._query.text().strip()
        letters = sum(1 for ch in raw if ch.isalpha())
        if letters < 2 or any(not (ch.isalpha() or ch in (" ", ".", "-")) for ch in raw):
            self._status.setText("Masukkan nama kota/daerah yang valid (hanya huruf, spasi, titik, strip).")
            self._status.setStyleSheet(f"color: {theme.t('danger')}; font-size: 10.5px;")
            self._status.show()
            return
        self._status.setText("Mencari daerah...")
        self._status.setStyleSheet(f"color: {theme.t('text_secondary')}; font-size: 10.5px;")
        self._status.show()
        self._list.clear()
        self._results = search_locations(raw)
        if not self._results:
            self._status.setText(f"Daerah '{raw}' tidak ditemukan. Coba nama kota/kabupaten terdekat.")
            return
        self._status.setText(f"Ditemukan {len(self._results)} daerah. Klik dua kali untuk memilih:")
        for row in self._results:
            item = QListWidgetItem(f"{row['full_label']}   ({row['lat']}, {row['lon']})")
            self._list.addItem(item)
        self._list.setCurrentRow(0)

    def _choose_direct(self, label: str, lat, lon):
        self.selected_location = {"city": label, "lat": lat, "lon": lon}
        self.accept()

    def _accept_row(self):
        idx = self._list.currentRow()
        if 0 <= idx < len(self._results):
            r = self._results[idx]
            self.selected_location = {"city": r["short_label"], "lat": r["lat"], "lon": r["lon"]}
            self.accept()


class VesperSettingsDialog(QDialog):
    NAV_ITEMS = (
        ("umum", "Umum", "settings", "Modul Utama & Pintasan", "Aktifkan atau nonaktifkan modul inti Vesper sesuai alur kerja Anda."),
        ("studio", "Studio Warna", "eyedropper", "Studio Warna Total & Per Komponen", "Ubah tema secara total dalam 1 klik, atau atur warna Widget, Dock, Dynamic Island, dan Aksen satu per satu."),
        ("tema", "Tema & Kaca", "sun", "Tema & Material Kaca", "Sesuaikan warna aksen, kepadatan kaca, kelengkungan sudut, dan efek kilau."),
        ("taskbar", "Taskbar", "windows", "Floating Taskbar", "Pilih gaya taskbar, ukuran panjang dan tinggi, serta elemen yang tampil."),
        ("island", "Dynamic Island", "music", "Dynamic Island & Media", "Atur deteksi musik lokal maupun web, lirik sinkron, dan Clipboard Shelf."),
        ("widgets", "Widgets & Cuaca", "widgets", "Glass Widgets & Cuaca", "Pilih mode tata letak widget melayang, lokasi cuaca, dan modul aktif."),
        ("todo", "To-Do & Kalender", "bell", "To-Do Interaktif & Pengingat", "Kustomisasi ikon tugas, warna tenggat tanggal kalender, dan notifikasi."),
        ("panduan", "Panduan", "book", "Panduan Penggunaan Vesper", "Panduan singkat fitur Vesper serta tombol Mode Hemat untuk PC spek rendah."),
    )

    def __init__(self, settings: dict, app_picker_cls, on_apply, on_check_updates=None, on_start_tour=None, parent=None):
        super().__init__(parent)
        self._settings = settings
        self._original_snapshot = copy.deepcopy(settings)
        self._initializing = True
        self._saved_cleanly = False
        self._app_picker_cls = app_picker_cls
        self._on_apply = on_apply
        self._on_check_updates = on_check_updates
        self._on_start_tour = on_start_tour
        self._checkboxes = {}
        self._preset_btns = {}
        self._nav_btns = {}
        self._dock_style_btns = {}
        self._island_style_btns = {}
        self._island_color_btns = []
        self._studio_pack_btns = {}
        self._studio_comp_controls = {}
        self._widget_page_style_btns = {}
        self._widget_page_color_btns = []
        self._tile_selector_btns = {}
        self._tile_style_btns = {}
        self._tile_color_btns = []
        self._selected_tile_key = "clock"
        self._wmode_btns = {}
        self._todo_icon_btns = {}
        self._todo_color_swatches = {}
        self._todo_color_hex_lbls = {}
        self._browser_btns = []
        self._icon_provider = QFileIconProvider()
        self._sliders = []
        self._active_nav = "umum"

        self._preview_timer = QTimer(self)
        self._preview_timer.setSingleShot(True)
        self._preview_timer.setInterval(45)
        self._preview_timer.timeout.connect(self._flush_live_preview)

        self._selected_preset = settings.get("theme_preset", "acid_mint")
        if self._selected_preset not in theme.THEME_PRESETS:
            self._selected_preset = "acid_mint"
        self._custom_accent = settings.get("custom_accent", "")
        self._dock_style = settings.get("dock_style", "pills")
        self._island_surface_style = str(settings.get("island_surface_style") or "solid")
        if self._island_surface_style not in ("solid", "glass"):
            self._island_surface_style = "solid"
        self._island_bg_color = str(settings.get("island_bg_color") or "")
        self._widget_surface_style = str(settings.get("widget_surface_style") or "glass")
        if self._widget_surface_style not in ("solid", "glass"):
            self._widget_surface_style = "glass"
        self._widget_bg_color = str(settings.get("widget_bg_color") or "")
        wop = settings.get("widget_opacity", -1)
        self._widget_opacity = int(wop) if isinstance(wop, int) and not isinstance(wop, bool) else -1
        self._syncing_opacity = False
        self._widget_op_sliders = []
        self._widget_tile_styles = copy.deepcopy(settings.get("widget_tile_styles") or {})
        self._dock_surface_style = str(settings.get("dock_surface_style") or "glass")
        if self._dock_surface_style not in ("solid", "glass"):
            self._dock_surface_style = "glass"
        self._dock_bg_color = str(settings.get("dock_bg_color") or "")
        self._widget_mode = settings.get("widget_layout_mode", "snap")
        self._weather_city = str(settings.get("weather_city", ""))
        self._weather_lat = settings.get("weather_lat")
        self._weather_lon = settings.get("weather_lon")
        self._todo_default_icon = str(settings.get("todo_default_icon", "task"))
        if self._todo_default_icon not in theme.TODO_ICON_KEYS:
            self._todo_default_icon = "task"
        self._todo_colors = {
            "far": str(settings.get("todo_color_far") or "#38BDF8"),
            "soon": str(settings.get("todo_color_soon") or "#F59E0B"),
            "urgent": str(settings.get("todo_color_urgent") or "#F43F5E"),
        }
        self._ext_cal_color = str(settings.get("ext_cal_color") or "#2DD4BF")
        self._preferred_browser_name = str(settings.get("preferred_browser_name") or "")
        self._preferred_browser_path = str(settings.get("preferred_browser_path") or "")
        self._installed_browsers = detect_installed_browsers()

        self.setWindowTitle("Pengaturan Vesper")
        self.setWindowIcon(theme.make_vesper_icon(32, self._preview_accent()))
        self._fit_and_center_above_dock()
        self._apply_dialog_chrome_css(self._preview_accent())

        root = QHBoxLayout(self)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)

        nav_rail = QFrame()
        nav_rail.setFixedWidth(198)
        nav_rail.setStyleSheet(
            "QFrame { background-color: #080A0C; border: none; border-right: 1px solid rgba(255, 255, 255, 18); }"
        )
        nav_col = QVBoxLayout(nav_rail)
        nav_col.setContentsMargins(14, 18, 14, 14)
        nav_col.setSpacing(4)

        brand_row = QHBoxLayout()
        brand_row.setContentsMargins(4, 0, 4, 12)
        brand_row.setSpacing(10)
        self._logo = QLabel()
        self._logo.setFixedSize(32, 32)
        self._logo.setStyleSheet("background: transparent; border: none;")

        brand_txt = QVBoxLayout()
        brand_txt.setContentsMargins(0, 0, 0, 0)
        brand_txt.setSpacing(0)
        b_name = QLabel("Vesper")
        b_name.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 15px; font-weight: 700;")
        b_sub = QLabel("Control Center")
        b_sub.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        brand_txt.addWidget(b_name)
        brand_txt.addWidget(b_sub)
        brand_row.addWidget(self._logo)
        brand_row.addLayout(brand_txt, 1)
        nav_col.addLayout(brand_row)

        nav_col.addWidget(self._make_hairline())
        nav_col.addSpacing(8)

        for key, label, icon_kind, _ptitle, _psub in self.NAV_ITEMS:
            btn = QPushButton(f"  {label.replace('&', '&&')}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(36)
            btn.setIconSize(QSize(15, 15))
            btn.clicked.connect(lambda checked=False, k=key: self.select_page(k))
            self._nav_btns[key] = (btn, icon_kind)
            nav_col.addWidget(btn)

        nav_col.addStretch(1)
        nav_col.addWidget(self._make_hairline())
        nav_col.addSpacing(8)

        badge_row = QHBoxLayout()
        badge_row.setContentsMargins(6, 2, 6, 2)
        badge_row.setSpacing(8)
        self._rail_dot = QLabel()
        self._rail_dot.setFixedSize(10, 10)
        badge_txt = QVBoxLayout()
        badge_txt.setContentsMargins(0, 0, 0, 0)
        badge_txt.setSpacing(0)
        self._rail_theme_name = QLabel("")
        self._rail_theme_name.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 11px; font-weight: 600;"
        )
        self._rail_theme_hex = QLabel("")
        self._rail_theme_hex.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;"
        )
        badge_txt.addWidget(self._rail_theme_name)
        badge_txt.addWidget(self._rail_theme_hex)
        badge_row.addWidget(self._rail_dot, 0, Qt.AlignVCenter)
        badge_row.addLayout(badge_txt, 1)
        nav_col.addLayout(badge_row)

        content_pane = QWidget()
        content_pane.setStyleSheet("background-color: #0D1013;")
        pane_col = QVBoxLayout(content_pane)
        pane_col.setContentsMargins(0, 0, 0, 0)
        pane_col.setSpacing(0)

        header_bar = QFrame()
        header_bar.setStyleSheet("QFrame { background: transparent; border: none; border-bottom: 1px solid rgba(255, 255, 255, 16); }")
        h_col = QVBoxLayout(header_bar)
        h_col.setContentsMargins(24, 16, 24, 13)
        h_col.setSpacing(2)
        self._page_title = QLabel("")
        self._page_title.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 16px; font-weight: 700;"
        )
        self._page_sub = QLabel("")
        self._page_sub.setWordWrap(True)
        self._page_sub.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11.5px;"
        )
        h_col.addWidget(self._page_title)
        h_col.addWidget(self._page_sub)
        pane_col.addWidget(header_bar)

        self._stack = QStackedWidget()
        self._stack.setStyleSheet("background: transparent;")
        self._page_index = {}
        page_builders = {
            "umum": self._build_general_page,
            "studio": self._build_studio_page,
            "tema": self._build_theme_page,
            "taskbar": self._build_taskbar_page,
            "island": self._build_island_page,
            "widgets": self._build_widgets_page,
            "todo": self._build_todo_page,
            "panduan": self._build_guide_page,
        }
        for idx, (key, _label, _ico, _pt, _ps) in enumerate(self.NAV_ITEMS):
            self._page_index[key] = idx
            self._stack.addWidget(self._wrap_scroll(page_builders[key]()))
        pane_col.addWidget(self._stack, 1)

        footer_bar = QFrame()
        footer_bar.setStyleSheet("QFrame { background: #0A0D10; border: none; border-top: 1px solid rgba(255, 255, 255, 16); }")
        f_row = QHBoxLayout(footer_bar)
        f_row.setContentsMargins(24, 12, 24, 12)
        f_row.setSpacing(8)

        hint_lbl = QLabel("Pratinjau langsung aktif.")
        hint_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")

        self._cancel_btn = QPushButton("Batal")
        self._cancel_btn.setCursor(Qt.PointingHandCursor)
        self._cancel_btn.setStyleSheet(self._btn_css())
        self._cancel_btn.clicked.connect(self.reject)

        self._save_btn = QPushButton("Simpan Perubahan")
        self._save_btn.setCursor(Qt.PointingHandCursor)
        self._save_btn.clicked.connect(self._save_and_close)

        f_row.addWidget(hint_lbl, 1)
        f_row.addWidget(self._cancel_btn)
        f_row.addWidget(self._save_btn)
        pane_col.addWidget(footer_bar)

        root.addWidget(nav_rail)
        root.addWidget(content_pane, 1)

        self.select_page("umum")
        self._refresh_accent_preview()
        self._sync_widget_opacity_controls()
        self._refresh_music_label()
        self._refresh_city_label()
        self._initializing = False

    def _fit_and_center_above_dock(self):
        screen = QApplication.primaryScreen()
        dock_h = max(44, min(78, int(self._settings.get("dock_height_px", 52))))
        bottom_reserve = dock_h + 48
        top_reserve = 52
        if screen:
            avail = screen.availableGeometry()
            w = min(780, max(640, avail.width() - 40))
            max_h = max(400, avail.height() - bottom_reserve - top_reserve)
            h = min(560, max_h)
            self.setFixedSize(w, h)
            x = avail.x() + max(12, (avail.width() - w) // 2)
            safe_h = max(h, avail.height() - bottom_reserve - top_reserve)
            y = avail.y() + top_reserve + max(0, (safe_h - h) // 2)
            max_y = avail.y() + avail.height() - bottom_reserve - h
            y = max(avail.y() + 18, min(y, max_y))
            self.move(x, y)
        else:
            self.setFixedSize(780, 560)

    def showEvent(self, event):
        super().showEvent(event)
        self._fit_and_center_above_dock()
        QTimer.singleShot(0, self._fit_and_center_above_dock)
        apply_win11_acrylic(int(self.winId()))

    def _preview_accent(self) -> str:
        return self._custom_accent or theme.THEME_PRESETS[self._selected_preset]["accent"]

    def _preview_accent_on(self) -> str:
        col = QColor(self._preview_accent())
        lum = 0.299 * col.red() + 0.587 * col.green() + 0.114 * col.blue()
        return "#07090B" if lum > 148 else "#FFFFFF"

    def _apply_dialog_chrome_css(self, accent: str):
        self.setStyleSheet(
            f"QDialog {{ background-color: #0D1013; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; }}"
            + _scrollbar_qss(accent)
        )

    def _wrap_scroll(self, content: QWidget) -> QScrollArea:
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        scroll.setStyleSheet("QScrollArea { background: transparent; border: none; }")
        scroll.setWidget(content)
        return scroll

    def _make_page_container(self):
        page = QWidget()
        page.setStyleSheet("background: transparent;")
        col = QVBoxLayout(page)
        col.setContentsMargins(24, 18, 22, 20)
        col.setSpacing(14)
        return page, col

    def _make_section_heading(self, text: str) -> QLabel:
        lbl = QLabel(text)
        lbl.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 12.5px; font-weight: 700;"
        )
        return lbl

    def _make_hairline(self) -> QFrame:
        line = QFrame()
        line.setFixedHeight(1)
        line.setStyleSheet("background: rgba(255, 255, 255, 16); border: none;")
        return line

    def _add_toggle(self, lay, key: str, title: str, subtitle: str = "", compact: bool = False):
        row = ToggleSettingRow(title, bool(self._settings.get(key, True)), subtitle=subtitle, compact=compact)
        row.switch.toggled.connect(lambda _c: self._schedule_live_preview(immediate=True))
        self._checkboxes[key] = row
        lay.addWidget(row)
        return row

    def _add_toggle_grid(self, parent_col: QVBoxLayout, items):
        grid = QGridLayout()
        grid.setContentsMargins(0, 0, 0, 0)
        grid.setHorizontalSpacing(18)
        grid.setVerticalSpacing(4)
        for idx, (key, label) in enumerate(items):
            row = ToggleSettingRow(label, bool(self._settings.get(key, True)), compact=True)
            row.switch.toggled.connect(lambda _c: self._schedule_live_preview(immediate=True))
            self._checkboxes[key] = row
            grid.addWidget(row, idx // 2, idx % 2)
        parent_col.addLayout(grid)

    def _make_slider_row(self, label: str, min_v: int, max_v: int, cur_v: int, fmt_fn):
        row = QHBoxLayout()
        row.setSpacing(12)
        lbl = QLabel(label)
        lbl.setFixedWidth(134)
        lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11.5px;")

        slider = QSlider(Qt.Horizontal)
        slider.setRange(min_v, max_v)
        slider.setValue(max(min_v, min(max_v, int(cur_v))))
        slider.setCursor(Qt.PointingHandCursor)
        self._sliders.append(slider)

        val_lbl = QLabel(fmt_fn(slider.value()))
        val_lbl.setFixedWidth(68)
        val_lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        val_lbl.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
            f"padding: 3px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px; font-weight: 700;"
        )
        slider.valueChanged.connect(lambda v, vl=val_lbl, fn=fmt_fn: (vl.setText(fn(v)), self._schedule_live_preview(immediate=False)))

        row.addWidget(lbl)
        row.addWidget(slider, 1)
        row.addWidget(val_lbl)
        return row, slider

    def _effective_widget_opacity(self) -> int:
        base = int(self._opacity_slider.value()) if hasattr(self, "_opacity_slider") else int(self._settings.get("glass_opacity", 196))
        return base if self._widget_opacity < 0 else max(0, min(255, self._widget_opacity))

    def _make_widget_opacity_row(self) -> QHBoxLayout:
        row = QHBoxLayout()
        row.setSpacing(10)
        lbl = QLabel("Transparansi Widget")
        lbl.setFixedWidth(134)
        lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11.5px;")

        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 255)
        eff = self._effective_widget_opacity()
        slider.setValue(eff)
        slider.setCursor(Qt.PointingHandCursor)
        self._sliders.append(slider)

        val_lbl = QLabel(f"{int(round(eff * 100 / 255))}%")
        val_lbl.setFixedWidth(54)
        val_lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        val_lbl.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
            f"padding: 3px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px; font-weight: 700;"
        )

        reset_btn = QPushButton("Otomatis")
        reset_btn.setCursor(Qt.PointingHandCursor)
        reset_btn.setFixedWidth(84)
        reset_btn.setToolTip("Samakan transparansi widget dengan slider Kepadatan Kaca global")
        reset_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255, 255, 255, 10); color: {theme.t('text_primary')}; "
            "border: 1px solid rgba(255, 255, 255, 22); border-radius: 7px; padding: 4px 8px; font-size: 10.5px; font-weight: 500; } "
            "QPushButton:hover { background: rgba(255, 255, 255, 20); border-color: rgba(255, 255, 255, 44); } "
            f"QPushButton:disabled {{ background: rgba(255, 255, 255, 5); color: {theme.t('text_muted')}; border-color: rgba(255, 255, 255, 12); }}"
        )
        slider.valueChanged.connect(self._on_widget_opacity_changed)
        reset_btn.clicked.connect(self._reset_widget_opacity)
        self._widget_op_sliders.append((slider, val_lbl, reset_btn))

        row.addWidget(lbl)
        row.addWidget(slider, 1)
        row.addWidget(val_lbl)
        row.addWidget(reset_btn)
        return row

    def _sync_widget_opacity_controls(self):
        if self._syncing_opacity:
            return
        self._syncing_opacity = True
        try:
            eff = self._effective_widget_opacity()
            pct = f"{int(round(eff * 100 / 255))}%"
            custom = self._widget_opacity >= 0
            for sl, vl, rbtn in self._widget_op_sliders:
                sl.setValue(eff)
                vl.setText(pct)
                rbtn.setEnabled(custom)
                rbtn.setText("Ikuti Global" if custom else "Otomatis")
        finally:
            self._syncing_opacity = False

    def _on_global_opacity_changed(self, _val: int):
        if self._syncing_opacity:
            return
        if self._widget_opacity < 0:
            self._sync_widget_opacity_controls()

    def _on_widget_opacity_changed(self, val: int):
        if self._initializing or self._syncing_opacity:
            return
        self._widget_opacity = max(0, min(255, int(val)))
        if self._widget_surface_style == "solid":
            self._widget_surface_style = "glass"
            self._refresh_studio_controls()
        self._sync_widget_opacity_controls()
        self._schedule_live_preview(immediate=False)

    def _reset_widget_opacity(self):
        self._widget_opacity = -1
        self._sync_widget_opacity_controls()
        self._schedule_live_preview(immediate=True)

    def _btn_css(self) -> str:
        return (
            f"QPushButton {{ background: rgba(255, 255, 255, 11); color: {theme.t('text_primary')}; "
            "border: 1px solid rgba(255, 255, 255, 24); border-radius: 8px; padding: 7px 12px; font-size: 11.5px; font-weight: 500; } "
            "QPushButton:hover { background: rgba(255, 255, 255, 22); border-color: rgba(255, 255, 255, 48); }"
        )

    def _build_general_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Modul Aktif"))
        self._add_toggle(col, "show_island", "Dynamic Island", "Kapsul media, lirik, telemetri jaringan, dan clipboard di atas layar.")
        self._add_toggle(col, "show_dock", "Floating Taskbar", "Dock peluncur aplikasi, pintasan web, dan monitor cepat di bawah layar.")
        self._add_toggle(col, "show_widgets", "Glass Widgets", "Widget jam, cuaca, monitor sistem, media, dan kalender To-Do melayang.")
        self._add_toggle(col, "auto_hide_fullscreen", "Sembunyikan Saat Fullscreen", "Otomatis menyembunyikan overlay saat bermain game atau menonton video penuh.")
        self._add_toggle(col, "autostart_enabled", "Jalankan Otomatis Saat Windows Menyala", "Menaruh pintasan ringan di folder Startup Windows (tanpa perlu izin Administrator).")

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading(f"Pembaruan & Panduan (Vesper v{APP_VERSION})"))
        self._add_toggle(col, "auto_check_updates", "Cek Pembaruan Otomatis Saat Mulai", "Memeriksa rilis terbaru Vesper dari GitHub secara senyap di latar belakang.")

        upd_row = QHBoxLayout()
        upd_row.setSpacing(8)
        btn_check_upd = QPushButton("Cek Pembaruan Sekarang")
        btn_check_upd.setCursor(Qt.PointingHandCursor)
        btn_check_upd.setStyleSheet(self._btn_css())
        btn_check_upd.clicked.connect(self._trigger_check_updates)

        btn_tour = QPushButton("Ulangi Tour Pengenalan")
        btn_tour.setCursor(Qt.PointingHandCursor)
        btn_tour.setStyleSheet(self._btn_css())
        btn_tour.clicked.connect(self._trigger_start_tour)

        upd_row.addWidget(btn_check_upd)
        upd_row.addWidget(btn_tour)
        upd_row.addStretch(1)
        col.addLayout(upd_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Browser Utama untuk Shortcut Link"))
        br_note = QLabel("Pilih browser yang otomatis dipakai saat membuka link web dari Taskbar, Widget Favorites, Search Bar, atau Quick Search.")
        br_note.setWordWrap(True)
        br_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(br_note)

        br_grid = QGridLayout()
        br_grid.setSpacing(7)
        options = [{"name": "Bawaan Windows", "path": ""}] + list(self._installed_browsers)
        for idx, opt in enumerate(options):
            bname = opt["name"]
            bpath = opt["path"]
            btn = QPushButton(f"  {bname}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(36)
            btn.setIconSize(QSize(16, 16))
            if bpath:
                btn.setIcon(self._icon_provider.icon(QFileInfo(bpath)))
                btn.setToolTip(bpath)
            else:
                btn.setToolTip("Mengikuti browser default Windows Anda")
            btn.clicked.connect(lambda checked=False, n=("" if not bpath else bname), p=bpath: self._pick_browser(n, p))
            self._browser_btns.append((btn, bpath))
            br_grid.addWidget(btn, idx // 3, idx % 3)
        col.addLayout(br_grid)

        br_foot = QHBoxLayout()
        br_foot.setSpacing(8)
        self._browser_lbl = QLabel("")
        self._browser_lbl.setWordWrap(True)
        self._browser_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        br_custom_btn = QPushButton("Pilih .exe Lain...")
        br_custom_btn.setCursor(Qt.PointingHandCursor)
        br_custom_btn.setStyleSheet(self._btn_css())
        br_custom_btn.clicked.connect(self._browse_custom_browser)
        br_foot.addWidget(self._browser_lbl, 1)
        br_foot.addWidget(br_custom_btn)
        col.addLayout(br_foot)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Pintasan & Interaksi Cepat"))

        shortcuts = (
            ("Alt + Space", "Buka Quick Search & kalkulator instan dari mana saja"),
            ("Klik Kanan Dock", "Akses cepat Pengaturan, tambah aplikasi, atau keluar"),
            ("Drag & Drop File", "Simpan file ke Clipboard Shelf atau sematkan .exe"),
            ("Logo Vesper (Capsule)", "Klik ikon Vesper di sisi kiri kapsul untuk Pengaturan"),
        )
        for key_txt, desc_txt in shortcuts:
            srow = QHBoxLayout()
            srow.setSpacing(12)
            k_lbl = QLabel(key_txt)
            k_lbl.setFixedWidth(164)
            k_lbl.setAlignment(Qt.AlignCenter)
            k_lbl.setStyleSheet(
                f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
                f"padding: 4px 8px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px;"
            )
            d_lbl = QLabel(desc_txt)
            d_lbl.setWordWrap(True)
            d_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
            srow.addWidget(k_lbl, 0, Qt.AlignVCenter)
            srow.addWidget(d_lbl, 1, Qt.AlignVCenter)
            col.addLayout(srow)

        col.addStretch(1)
        return page

    def _build_studio_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Tema Total (Ubah Semua Sekaligus dalam 1 Klik)"))
        tot_note = QLabel(
            "Menyelaraskan warna Glass Widgets, Floating Dock, Dynamic Island, dan Aksen secara bersamaan. "
            "Pilih Frost Ice atau Pure Snow bila ingin tampilan serba putih/frost yang serasi dan tetap mudah dibaca."
        )
        tot_note.setWordWrap(True)
        tot_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(tot_note)

        pack_grid = QGridLayout()
        pack_grid.setSpacing(8)
        for idx, (pkey, pack) in enumerate(theme.FULL_THEME_PACKS.items()):
            btn = QPushButton(f"  {pack['label']}\n  {pack['subtitle']}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(48)
            btn.setIconSize(QSize(24, 24))
            btn.clicked.connect(lambda checked=False, k=pkey: self._apply_full_theme_pack(k))
            self._studio_pack_btns[pkey] = btn
            pack_grid.addWidget(btn, idx // 2, idx % 2)
        col.addLayout(pack_grid)

        sync_row = QHBoxLayout()
        sync_row.setSpacing(8)
        btn_sync_island = QPushButton("Samakan Semua dari Dynamic Island")
        btn_sync_island.setCursor(Qt.PointingHandCursor)
        btn_sync_island.setStyleSheet(self._btn_css())
        btn_sync_island.clicked.connect(self._sync_all_from_island)

        btn_sync_widget = QPushButton("Samakan Semua dari Widget")
        btn_sync_widget.setCursor(Qt.PointingHandCursor)
        btn_sync_widget.setStyleSheet(self._btn_css())
        btn_sync_widget.clicked.connect(self._sync_all_from_widget)

        btn_reset_all = QPushButton("Reset Semua")
        btn_reset_all.setCursor(Qt.PointingHandCursor)
        btn_reset_all.setStyleSheet(self._btn_css())
        btn_reset_all.clicked.connect(self._reset_all_surface_colors)

        sync_row.addWidget(btn_sync_island, 1)
        sync_row.addWidget(btn_sync_widget, 1)
        sync_row.addWidget(btn_reset_all)
        col.addLayout(sync_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Kustomisasi Per Komponen (Ubah 1 Per 1 Secara Terpisah)"))
        comp_note = QLabel("Atur warna dan gaya (Liquid Glass atau Solid) tiap bagian secara mandiri tanpa memengaruhi komponen lainnya.")
        comp_note.setWordWrap(True)
        comp_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(comp_note)

        acc_card = QFrame()
        acc_card.setStyleSheet("QFrame { background: rgba(255,255,255,6); border: 1px solid rgba(255,255,255,16); border-radius: 12px; }")
        ac_lay = QVBoxLayout(acc_card)
        ac_lay.setContentsMargins(14, 12, 14, 12)
        ac_lay.setSpacing(8)
        ac_head = QHBoxLayout()
        ac_title = QLabel("Warna Aksen Global")
        ac_title.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 12px; font-weight: 700;")
        self._studio_acc_hex = QLabel("")
        self._studio_acc_hex.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px;")
        ac_head.addWidget(ac_title, 1)
        ac_head.addWidget(self._studio_acc_hex)
        ac_lay.addLayout(ac_head)

        ac_row = QHBoxLayout()
        ac_row.setSpacing(8)
        self._studio_acc_swatch = QLabel()
        self._studio_acc_swatch.setFixedSize(26, 26)
        ac_pick = QPushButton("Pilih Warna Aksen...")
        ac_pick.setCursor(Qt.PointingHandCursor)
        ac_pick.setStyleSheet(self._btn_css())
        ac_pick.clicked.connect(self._pick_custom_color)
        ac_reset = QPushButton("Reset Aksen")
        ac_reset.setCursor(Qt.PointingHandCursor)
        ac_reset.setStyleSheet(self._btn_css())
        ac_reset.clicked.connect(self._clear_custom_color)
        ac_row.addWidget(self._studio_acc_swatch)
        ac_row.addWidget(ac_pick, 1)
        ac_row.addWidget(ac_reset)
        ac_lay.addLayout(ac_row)
        col.addWidget(acc_card)

        for role_key, title, subtitle in (
            ("widget", "Glass Widgets (Semua)", "Warna dan gaya Liquid Glass / Solid untuk seluruh kartu widget sekaligus"),
            ("dock", "Floating Dock", "Warna dan gaya Liquid Glass / Solid untuk Taskbar bawah"),
            ("island", "Dynamic Island", "Warna dan gaya Solid / Liquid Glass untuk kapsul atas layar"),
        ):
            col.addWidget(self._make_component_color_card(role_key, title, subtitle))

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Kustomisasi Tiap Widget Satuan (Opsional)"))
        tile_note = QLabel(
            "Ingin Jam bergaya Solid Frost sementara Kalender tetap Liquid Glass Gelap? "
            "Pilih widget tertentu di bawah lalu atur gaya dan warnanya sendiri."
        )
        tile_note.setWordWrap(True)
        tile_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(tile_note)

        tile_card = QFrame()
        tile_card.setStyleSheet("QFrame { background: rgba(255,255,255,6); border: 1px solid rgba(255,255,255,16); border-radius: 12px; }")
        tc_lay = QVBoxLayout(tile_card)
        tc_lay.setContentsMargins(14, 12, 14, 12)
        tc_lay.setSpacing(9)

        tile_grid = QGridLayout()
        tile_grid.setSpacing(6)
        tile_items = (
            ("clock", "Jam"),
            ("weather", "Cuaca"),
            ("system", "Monitor PC"),
            ("media", "Media"),
            ("battery", "Baterai"),
            ("calendar", "Kalender"),
            ("favorites", "Favorites"),
            ("searchbar", "Search Bar"),
        )
        for idx, (tk, tlbl) in enumerate(tile_items):
            tb = QPushButton(tlbl)
            tb.setCursor(Qt.PointingHandCursor)
            tb.setFixedHeight(30)
            tb.clicked.connect(lambda checked=False, k=tk: self._select_tile_for_studio(k))
            self._tile_selector_btns[tk] = tb
            tile_grid.addWidget(tb, idx // 4, idx % 4)
        tc_lay.addLayout(tile_grid)

        tm_row = QHBoxLayout()
        tm_row.setSpacing(6)
        for m_key, m_lbl in (("", "Ikuti Global"), ("glass", "Liquid Glass"), ("solid", "Warna Solid")):
            mb = QPushButton(m_lbl)
            mb.setCursor(Qt.PointingHandCursor)
            mb.setFixedHeight(32)
            mb.clicked.connect(lambda checked=False, mk=m_key: self._pick_tile_style(mk))
            self._tile_style_btns[m_key] = mb
            tm_row.addWidget(mb, 1)
        tc_lay.addLayout(tm_row)

        tsw_grid = QGridLayout()
        tsw_grid.setSpacing(6)
        for idx, (lbl, hx) in enumerate(theme.SURFACE_SWATCHES):
            sb = QPushButton(f" {lbl}")
            sb.setCursor(Qt.PointingHandCursor)
            sb.setFixedHeight(30)
            sb.setIconSize(QSize(11, 11))
            sb.clicked.connect(lambda checked=False, c=hx: self._pick_tile_color(c))
            self._tile_color_btns.append((sb, hx))
            tsw_grid.addWidget(sb, idx // 3, idx % 3)
        tc_lay.addLayout(tsw_grid)

        tf_row = QHBoxLayout()
        tf_row.setSpacing(8)
        self._tile_swatch_box = QLabel()
        self._tile_swatch_box.setFixedSize(24, 24)
        self._tile_status_lbl = QLabel("")
        self._tile_status_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;")
        t_pick = QPushButton("Pilih Warna...")
        t_pick.setCursor(Qt.PointingHandCursor)
        t_pick.setStyleSheet(self._btn_css())
        t_pick.clicked.connect(self._browse_tile_color)
        t_rst = QPushButton("Reset Widget Ini")
        t_rst.setCursor(Qt.PointingHandCursor)
        t_rst.setStyleSheet(self._btn_css())
        t_rst.clicked.connect(self._reset_selected_tile_style)
        tf_row.addWidget(self._tile_swatch_box)
        tf_row.addWidget(self._tile_status_lbl, 1)
        tf_row.addWidget(t_pick)
        tf_row.addWidget(t_rst)
        tc_lay.addLayout(tf_row)

        col.addWidget(tile_card)

        col.addStretch(1)
        return page

    def _make_component_color_card(self, role_key: str, title: str, subtitle: str) -> QFrame:
        card = QFrame()
        card.setStyleSheet("QFrame { background: rgba(255,255,255,6); border: 1px solid rgba(255,255,255,16); border-radius: 12px; }")
        lay = QVBoxLayout(card)
        lay.setContentsMargins(14, 12, 14, 12)
        lay.setSpacing(8)

        head = QHBoxLayout()
        head.setSpacing(8)
        h_col = QVBoxLayout()
        h_col.setSpacing(1)
        t_lbl = QLabel(title)
        t_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 12px; font-weight: 700;")
        s_lbl = QLabel(subtitle)
        s_lbl.setWordWrap(True)
        s_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        h_col.addWidget(t_lbl)
        h_col.addWidget(s_lbl)

        mode_row = QHBoxLayout()
        mode_row.setSpacing(5)
        mode_btns = {}
        for m_key, m_lbl in (("glass", "Liquid Glass"), ("solid", "Warna Solid")):
            mb = QPushButton(m_lbl)
            mb.setCursor(Qt.PointingHandCursor)
            mb.setFixedHeight(30)
            mb.setMinimumWidth(84)
            mb.clicked.connect(lambda checked=False, rk=role_key, mk=m_key: self._pick_component_style(rk, mk))
            mode_btns[m_key] = mb
            mode_row.addWidget(mb)

        head.addLayout(h_col, 1)
        head.addLayout(mode_row)
        lay.addLayout(head)

        sw_grid = QGridLayout()
        sw_grid.setSpacing(6)
        sw_btns = []
        for idx, (lbl, hx) in enumerate(theme.SURFACE_SWATCHES):
            sb = QPushButton(f" {lbl}")
            sb.setCursor(Qt.PointingHandCursor)
            sb.setFixedHeight(30)
            sb.setIconSize(QSize(11, 11))
            sb.clicked.connect(lambda checked=False, rk=role_key, c=hx: self._pick_component_color(rk, c))
            sw_btns.append((sb, hx))
            sw_grid.addWidget(sb, idx // 3, idx % 3)
        lay.addLayout(sw_grid)

        foot = QHBoxLayout()
        foot.setSpacing(8)
        swatch_box = QLabel()
        swatch_box.setFixedSize(24, 24)
        hex_lbl = QLabel("")
        hex_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_MONO}'; font-size: 10.5px;")
        pick_btn = QPushButton("Pilih Warna...")
        pick_btn.setCursor(Qt.PointingHandCursor)
        pick_btn.setStyleSheet(self._btn_css())
        pick_btn.clicked.connect(lambda checked=False, rk=role_key: self._browse_component_color(rk))
        rst_btn = QPushButton("Ikuti Default")
        rst_btn.setCursor(Qt.PointingHandCursor)
        rst_btn.setStyleSheet(self._btn_css())
        rst_btn.clicked.connect(lambda checked=False, rk=role_key: self._pick_component_color(rk, ""))
        foot.addWidget(swatch_box)
        foot.addWidget(hex_lbl, 1)
        foot.addWidget(pick_btn)
        foot.addWidget(rst_btn)
        lay.addLayout(foot)

        self._studio_comp_controls[role_key] = {
            "mode_btns": mode_btns,
            "sw_btns": sw_btns,
            "swatch_box": swatch_box,
            "hex_lbl": hex_lbl,
        }
        return card

    def _build_theme_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Palet Warna"))
        grid = QGridLayout()
        grid.setSpacing(8)
        for idx, (key, preset) in enumerate(theme.THEME_PRESETS.items()):
            btn = QPushButton(f"  {preset['label']}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(38)
            btn.clicked.connect(lambda checked=False, k=key: self._pick_preset(k))
            self._preset_btns[key] = btn
            grid.addWidget(btn, idx // 3, idx % 3)
        col.addLayout(grid)

        custom_row = QHBoxLayout()
        custom_row.setSpacing(8)
        self._swatch_lbl = QLabel("")
        self._swatch_lbl.setFixedSize(28, 28)

        self._custom_btn = QPushButton("Pilih Warna Aksen Kustom...")
        self._custom_btn.setCursor(Qt.PointingHandCursor)
        self._custom_btn.setStyleSheet(self._btn_css())
        self._custom_btn.clicked.connect(self._pick_custom_color)

        reset_clr = QPushButton("Ikuti Template")
        reset_clr.setCursor(Qt.PointingHandCursor)
        reset_clr.setStyleSheet(self._btn_css())
        reset_clr.clicked.connect(self._clear_custom_color)

        custom_row.addWidget(self._swatch_lbl)
        custom_row.addWidget(self._custom_btn, 1)
        custom_row.addWidget(reset_clr)
        col.addLayout(custom_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Material Liquid Glass"))

        op_row, self._opacity_slider = self._make_slider_row(
            "Kepadatan Kaca",
            0,
            255,
            self._settings.get("glass_opacity", 196),
            lambda v: f"{int(round(v * 100 / 255))}%",
        )
        self._opacity_slider.valueChanged.connect(self._on_global_opacity_changed)
        col.addLayout(op_row)
        col.addLayout(self._make_widget_opacity_row())

        rad_row, self._radius_slider = self._make_slider_row(
            "Kelengkungan Sudut",
            8,
            26,
            self._settings.get("glass_radius", 18),
            lambda v: f"{v}px",
        )
        col.addLayout(rad_row)

        self._add_toggle(
            col,
            "glass_sheen",
            "Kilau Liquid Glass",
            "Tambahkan refleksi spekular halus dan bingkai refraksi di tepi atas panel.",
        )
        self._add_toggle(
            col,
            "ui_animations",
            "Animasi Halus Taskbar & Dynamic Island",
            "Efek geser dan transisi halus saat Taskbar atau Dynamic Island muncul/berubah ukuran (bisa dimatikan di PC spek rendah).",
        )

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Ekspor & Impor Profil Setup"))
        prof_note = QLabel("Bagikan tema, transparansi kaca, gaya taskbar, dan susunan modul ke teman lewat 1 file .json (tanpa membawa data pribadi, To-Do, atau riwayat Clipboard).")
        prof_note.setWordWrap(True)
        prof_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(prof_note)

        prof_row = QHBoxLayout()
        prof_row.setSpacing(8)
        exp_btn = QPushButton("Ekspor Profil (.json)...")
        exp_btn.setCursor(Qt.PointingHandCursor)
        exp_btn.setStyleSheet(self._btn_css())
        exp_btn.clicked.connect(self._export_profile)

        imp_btn = QPushButton("Impor Profil (.json)...")
        imp_btn.setCursor(Qt.PointingHandCursor)
        imp_btn.setStyleSheet(self._btn_css())
        imp_btn.clicked.connect(self._import_profile)

        prof_row.addWidget(exp_btn, 1)
        prof_row.addWidget(imp_btn, 1)
        col.addLayout(prof_row)

        self._profile_status_lbl = QLabel("")
        self._profile_status_lbl.setWordWrap(True)
        self._profile_status_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        self._profile_status_lbl.hide()
        col.addWidget(self._profile_status_lbl)

        col.addStretch(1)
        return page

    def _build_taskbar_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Gaya Taskbar"))
        style_row = QHBoxLayout()
        style_row.setSpacing(8)
        for mode, title, desc in (
            ("pills", "Segmented Pills", "3 kapsul melayang terpisah"),
            ("capsule", "Centered Capsule", "1 kapsul ringkas di tengah"),
            ("bar", "Unified Bar", "1 bar kaca memanjang penuh"),
        ):
            btn = QPushButton(f"{title}\n{desc}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(52)
            btn.clicked.connect(lambda checked=False, m=mode: self._pick_dock_style(m))
            self._dock_style_btns[mode] = btn
            style_row.addWidget(btn, 1)
        col.addLayout(style_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Dimensi & Posisi"))

        w_row, self._width_slider = self._make_slider_row(
            "Panjang Taskbar",
            50,
            100,
            self._settings.get("dock_width_percent", 100),
            lambda v: f"{v}%",
        )
        col.addLayout(w_row)

        quick_w = QHBoxLayout()
        quick_w.setSpacing(6)
        quick_w.addSpacing(146)
        for label, pct in (("Pendek 62%", 62), ("Sedang 82%", 82), ("Penuh 100%", 100)):
            qb = QPushButton(label)
            qb.setCursor(Qt.PointingHandCursor)
            qb.setStyleSheet(self._btn_css())
            qb.clicked.connect(lambda checked=False, val=pct: self._width_slider.setValue(val))
            quick_w.addWidget(qb, 1)
        col.addLayout(quick_w)

        h_row, self._height_slider = self._make_slider_row(
            "Tinggi Taskbar",
            44,
            78,
            self._settings.get("dock_height_px", 52),
            lambda v: f"{v}px",
        )
        col.addLayout(h_row)

        self._add_toggle(
            col,
            "dock_auto_hide_win_taskbar",
            "Sembunyikan Taskbar Bawaan Windows Otomatis",
            "Taskbar bawaan otomatis kembali normal saat Vesper ditutup.",
        )
        self._add_toggle(
            col,
            "dock_replace_win_taskbar",
            "Timpa Penuh Taskbar Windows (Sembunyikan Total)",
            "Menghilangkan Taskbar bawaan Windows sepenuhnya agar tidak muncul saat kursor di tepi bawah. Otomatis pulih saat Vesper keluar.",
        )
        self._add_toggle(
            col,
            "dock_overlay_taskbar",
            "Timpa Posisi Taskbar di Dasar Layar",
            "Menempatkan dock Vesper tepat di area dasar monitor.",
        )
        self._add_toggle(
            col,
            "dock_dodge_windows",
            "Sembunyi Otomatis Saat Aplikasi Menutupi Dock",
            "Dock otomatis turun saat browser/aplikasi dibuka maksimal agar tidak menghalangi tampilan, lalu muncul saat kursor diarahkan ke tepi bawah layar.",
        )
        self._add_toggle(
            col,
            "dock_magnify",
            "Efek Dock Magnify Saat Hover",
            "Perbesar ikon secara halus saat kursor diarahkan ke tombol dock.",
        )

        win_tb_row = QHBoxLayout()
        win_tb_row.setSpacing(8)
        tb_note = QLabel("Pengaturan taskbar bawaan Windows dapat dibuka langsung jika diperlukan.")
        tb_note.setWordWrap(True)
        tb_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        tb_open_btn = QPushButton("Buka Taskbar Windows...")
        tb_open_btn.setCursor(Qt.PointingHandCursor)
        tb_open_btn.setStyleSheet(self._btn_css())
        tb_open_btn.clicked.connect(lambda: QDesktopServices.openUrl(QUrl("ms-settings:taskbar")))
        win_tb_row.addWidget(tb_note, 1)
        win_tb_row.addWidget(tb_open_btn)
        col.addLayout(win_tb_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Elemen di Taskbar"))
        self._add_toggle_grid(
            col,
            (
                ("dock_show_running_apps", "Aplikasi Sedang Dibuka"),
                ("dock_show_explorer", "File Explorer"),
                ("dock_show_music_jump", "Pintasan Pemutar Musik"),
                ("dock_show_search", "Quick Search (Alt+Space)"),
                ("dock_show_notes", "Quick Notes"),
                ("dock_show_color_picker", "Color Picker (Eyedropper)"),
                ("dock_show_snip", "Tangkap Layar (Snip)"),
                ("dock_show_widget_lock", "Tombol Kunci Posisi Widget"),
                ("dock_show_clipboard", "Clipboard Shelf"),
                ("dock_show_audio_hub", "Audio Hub & Mixer"),
                ("dock_show_clock", "Jam & Tanggal"),
                ("dock_show_weather", "Indikator Cuaca Mini"),
                ("dock_show_battery", "Ring Baterai Mini"),
                ("dock_show_cpu", "Monitor CPU"),
                ("dock_show_gpu", "Monitor GPU"),
                ("dock_show_ram", "Monitor RAM"),
            ),
        )

        col.addStretch(1)
        return page

    def _build_island_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Tampilan & Warna Dynamic Island"))
        surf_row = QHBoxLayout()
        surf_row.setSpacing(8)
        for mode, title, desc in (
            ("solid", "Solid", "Warna pekat && kontras tajam"),
            ("glass", "Liquid Glass", "Kaca transparan seperti widget"),
        ):
            btn = QPushButton(f"{title}\n{desc}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(52)
            btn.clicked.connect(lambda checked=False, m=mode: self._pick_island_surface(m))
            self._island_style_btns[mode] = btn
            surf_row.addWidget(btn, 1)
        col.addLayout(surf_row)

        quick_clrs = QGridLayout()
        quick_clrs.setSpacing(6)
        for idx, (cname, chex) in enumerate((
            ("Default", ""),
            ("Obsidian", "#090B0E"),
            ("Midnight", "#0D162B"),
            ("Emerald", "#0A1F1A"),
            ("Plum", "#200F1E"),
            ("Frost", "#E6ECF2"),
        )):
            cb = QPushButton(f"  {cname}")
            cb.setCursor(Qt.PointingHandCursor)
            cb.setFixedHeight(32)
            cb.clicked.connect(lambda checked=False, hx=chex: self._pick_island_color(hx))
            self._island_color_btns.append((cb, chex))
            quick_clrs.addWidget(cb, idx // 3, idx % 3)
        col.addLayout(quick_clrs)

        ic_row = QHBoxLayout()
        ic_row.setSpacing(8)
        self._island_swatch = QLabel("")
        self._island_swatch.setFixedSize(26, 26)
        self._island_hex_lbl = QLabel("")
        self._island_hex_lbl.setFixedWidth(78)
        self._island_hex_lbl.setAlignment(Qt.AlignCenter)
        self._island_hex_lbl.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
            f"padding: 4px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;"
        )
        pick_ic_btn = QPushButton("Pilih Warna Kustom...")
        pick_ic_btn.setCursor(Qt.PointingHandCursor)
        pick_ic_btn.setStyleSheet(self._btn_css())
        pick_ic_btn.clicked.connect(self._browse_island_color)

        reset_ic_btn = QPushButton("Reset Default")
        reset_ic_btn.setCursor(Qt.PointingHandCursor)
        reset_ic_btn.setStyleSheet(self._btn_css())
        reset_ic_btn.clicked.connect(lambda: self._pick_island_color(""))

        ic_row.addWidget(self._island_swatch)
        ic_row.addWidget(self._island_hex_lbl)
        ic_row.addWidget(pick_ic_btn, 1)
        ic_row.addWidget(reset_ic_btn)
        col.addLayout(ic_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Media, Web Player & Lirik"))
        self._add_toggle(
            col,
            "detect_web_media",
            "Deteksi Musik dari Browser Web",
            "Mendeteksi YouTube Music, Spotify Web, maupun pemutar web lainnya.",
        )
        self._add_toggle(
            col,
            "online_media_enrichment",
            "Cover Album & Lirik Otomatis (Online)",
            "Mengambil cover resolusi tinggi dan lirik sinkron jika pemutar tidak menyediakannya.",
        )
        self._add_toggle(
            col,
            "island_show_lyrics",
            "Tampilkan Lirik Sinkron",
            "Menampilkan 3 baris lirik aktif di sisi kanan kapsul Dynamic Island.",
        )
        self._add_toggle(
            col,
            "lyrics_animations",
            "Animasi Transisi Lirik",
            "Efek fade halus setiap kali baris lirik berpindah (bisa dimatikan untuk menghemat resource).",
        )
        self._add_toggle(
            col,
            "lyrics_click_seek",
            "Klik Lirik untuk Lompat Menit Lagu",
            "Klik atau gulir roda mouse pada baris lirik untuk langsung melompat ke bagian lagu tersebut (khusus pemutar SMTC).",
        )
        off_row, self._lyrics_offset_slider = self._make_slider_row(
            "Kalibrasi Lirik",
            -2000,
            2000,
            int(self._settings.get("lyrics_offset_ms", 0) or 0),
            lambda v: f"{v / 1000.0:+.2f}s",
        )
        self._lyrics_offset_slider.setSingleStep(50)
        self._lyrics_offset_slider.setPageStep(100)
        reset_off_btn = QPushButton("Reset")
        reset_off_btn.setCursor(Qt.PointingHandCursor)
        reset_off_btn.setStyleSheet(self._btn_css())
        reset_off_btn.clicked.connect(lambda: self._lyrics_offset_slider.setValue(0))
        off_row.addWidget(reset_off_btn)
        col.addLayout(off_row)

        off_note = QLabel("Geser ke kanan (+) jika lirik terasa terlambat, atau ke kiri (-) jika lirik muncul terlalu cepat (misal audio Bluetooth / video musik).")
        off_note.setWordWrap(True)
        off_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(off_note)
        self._add_toggle(
            col,
            "island_show_seek",
            "Tampilkan Waktu & Slider Lagu",
            "Menampilkan durasi berjalan, sisa waktu, dan slider seek (untuk pemutar SMTC).",
        )
        self._add_toggle(
            col,
            "island_show_clipboard",
            "Tampilkan Clipboard Shelf di Island",
            "Akses cepat riwayat teks, gambar, dan file drag-and-drop dari atas layar.",
        )
        self._add_toggle(
            col,
            "island_show_pomodoro",
            "Tampilkan Focus / Pomodoro Timer di Island",
            "Timer fokus 15/25/45 menit & istirahat 5 menit dengan badge hitung mundur di kapsul Dynamic Island.",
        )

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Pintasan Pemutar Musik Utama"))

        self._music_lbl = QLabel("")
        self._music_lbl.setWordWrap(True)
        self._music_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        col.addWidget(self._music_lbl)

        m_btns = QHBoxLayout()
        m_btns.setSpacing(8)
        choose_btn = QPushButton("Pilih Aplikasi Musik...")
        choose_btn.setCursor(Qt.PointingHandCursor)
        choose_btn.setStyleSheet(self._btn_css())
        choose_btn.clicked.connect(self._pick_music_app)

        auto_btn = QPushButton("Deteksi Otomatis")
        auto_btn.setCursor(Qt.PointingHandCursor)
        auto_btn.setStyleSheet(self._btn_css())
        auto_btn.clicked.connect(self._auto_detect_music)

        m_btns.addWidget(choose_btn)
        m_btns.addWidget(auto_btn)
        m_btns.addStretch(1)
        col.addLayout(m_btns)

        col.addStretch(1)
        return page

    def _build_widgets_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Tampilan & Warna Widget (Solid / Liquid Glass)"))
        ws_row = QHBoxLayout()
        ws_row.setSpacing(8)
        for mkey, mtitle, msub in (
            ("glass", "Liquid Glass", "Kaca transparan dengan kilau halus"),
            ("solid", "Warna Solid", "Permukaan padat tegas tanpa tembus latar"),
        ):
            wb = QPushButton(f"{mtitle}\n{msub}")
            wb.setCursor(Qt.PointingHandCursor)
            wb.setFixedHeight(48)
            wb.clicked.connect(lambda checked=False, m=mkey: self._pick_component_style("widget", m))
            self._widget_page_style_btns[mkey] = wb
            ws_row.addWidget(wb, 1)
        col.addLayout(ws_row)

        wc_grid = QGridLayout()
        wc_grid.setSpacing(6)
        for idx, (lbl, hx) in enumerate(theme.SURFACE_SWATCHES):
            cb = QPushButton(f" {lbl}")
            cb.setCursor(Qt.PointingHandCursor)
            cb.setFixedHeight(32)
            cb.setIconSize(QSize(11, 11))
            cb.clicked.connect(lambda checked=False, c=hx: self._pick_component_color("widget", c))
            self._widget_page_color_btns.append((cb, hx))
            wc_grid.addWidget(cb, idx // 3, idx % 3)
        col.addLayout(wc_grid)

        wf_row = QHBoxLayout()
        wf_row.setSpacing(8)
        self._widget_page_swatch = QLabel("")
        self._widget_page_swatch.setFixedSize(26, 26)
        self._widget_page_hex = QLabel("")
        self._widget_page_hex.setFixedWidth(84)
        self._widget_page_hex.setAlignment(Qt.AlignCenter)
        self._widget_page_hex.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
            f"padding: 4px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;"
        )
        wpick = QPushButton("Pilih Warna Kustom...")
        wpick.setCursor(Qt.PointingHandCursor)
        wpick.setStyleSheet(self._btn_css())
        wpick.clicked.connect(lambda: self._browse_component_color("widget"))
        wrst = QPushButton("Reset Default")
        wrst.setCursor(Qt.PointingHandCursor)
        wrst.setStyleSheet(self._btn_css())
        wrst.clicked.connect(lambda: self._pick_component_color("widget", ""))
        wf_row.addWidget(self._widget_page_swatch)
        wf_row.addWidget(self._widget_page_hex)
        wf_row.addWidget(wpick, 1)
        wf_row.addWidget(wrst)
        col.addLayout(wf_row)
        col.addLayout(self._make_widget_opacity_row())

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Mode Tata Letak Widget"))
        wm_row = QHBoxLayout()
        wm_row.setSpacing(8)
        for mkey, mlabel, msub in (
            ("free", "Bebas + Lock", "Geser bebas, lalu kunci"),
            ("locked", "Terkunci Rapi", "Tersusun otomatis di kanan"),
            ("snap", "Nempel Rapi", "Menempel magnetis ke tepi"),
        ):
            mb = QPushButton(f"{mlabel}\n{msub}")
            mb.setCursor(Qt.PointingHandCursor)
            mb.setFixedHeight(52)
            mb.clicked.connect(lambda checked=False, k=mkey: self._pick_widget_mode(k))
            self._wmode_btns[mkey] = mb
            wm_row.addWidget(mb, 1)
        col.addLayout(wm_row)

        self._wmode_desc = QLabel("")
        self._wmode_desc.setWordWrap(True)
        self._wmode_desc.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        col.addWidget(self._wmode_desc)

        self._add_toggle(
            col,
            "widgets_locked",
            "Kunci Posisi & Ukuran Widget",
            "Mencegah widget bergeser atau berubah ukuran secara tidak sengaja.",
        )

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Cuaca & Lokasi"))

        self._add_toggle(
            col,
            "weather_enabled",
            "Aktifkan Layanan Cuaca",
            "Pembaruan cuaca berkala tiap 15 menit via Open-Meteo.",
        )

        city_row = QHBoxLayout()
        city_row.setSpacing(10)
        self._city_lbl = QLabel("")
        self._city_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 11.5px;")
        pick_city_btn = QPushButton("Pilih Daerah...")
        pick_city_btn.setCursor(Qt.PointingHandCursor)
        pick_city_btn.setStyleSheet(self._btn_css())
        pick_city_btn.clicked.connect(self._open_weather_picker)
        city_row.addWidget(self._city_lbl, 1)
        city_row.addWidget(pick_city_btn)
        col.addLayout(city_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Widget yang Ditampilkan"))
        self._add_toggle_grid(
            col,
            (
                ("widget_clock", "Jam Analog & Digital"),
                ("widget_weather", "Cuaca Melayang"),
                ("widget_system", "Monitor CPU / GPU / RAM"),
                ("widget_media", "Pemutar Musik + Cover"),
                ("widget_battery", "Baterai / Daya"),
                ("widget_calendar", "Kalender Interaktif"),
                ("widget_todo", "To-Do List Kalender"),
                ("widget_favorites", "Favorites (Grid App & Web)"),
                ("widget_search_bar", "Search Bar + Sapaan"),
            ),
        )

        greet_row = QHBoxLayout()
        greet_row.setSpacing(10)
        glbl = QLabel("Nama Sapaan Search Bar")
        glbl.setFixedWidth(154)
        glbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        self._greeting_input = QLineEdit(str(self._settings.get("search_greeting_name") or ""))
        self._greeting_input.setMaxLength(24)
        self._greeting_input.setPlaceholderText("Contoh: Dam / Nama Anda")
        self._greeting_input.setStyleSheet(
            f"QLineEdit {{ background: #14181D; color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,28); border-radius: 8px; padding: 6px 10px; font-size: 11.5px; }} "
            f"QLineEdit:focus {{ border-color: {theme.t('accent')}; }}"
        )
        self._greeting_input.textChanged.connect(lambda _t: self._schedule_live_preview(immediate=False, delay_ms=420))
        greet_row.addWidget(glbl)
        greet_row.addWidget(self._greeting_input, 1)
        col.addLayout(greet_row)

        col.addStretch(1)
        return page

    def _build_todo_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Ikon Default Tugas"))
        icon_note = QLabel("Pilih ikon bawaan untuk tugas baru. Ikon per tugas juga bisa diganti langsung dari widget Kalender.")
        icon_note.setWordWrap(True)
        icon_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")
        col.addWidget(icon_note)

        igrid = QGridLayout()
        igrid.setSpacing(7)
        for idx, (ikey, ilabel) in enumerate(theme.TODO_ICON_OPTIONS):
            btn = QPushButton(f"  {ilabel}")
            btn.setCursor(Qt.PointingHandCursor)
            btn.setFixedHeight(36)
            btn.setIconSize(QSize(14, 14))
            btn.clicked.connect(lambda checked=False, k=ikey: self._pick_todo_default_icon(k))
            self._todo_icon_btns[ikey] = btn
            igrid.addWidget(btn, idx // 4, idx % 4)
        col.addLayout(igrid)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Warna Tenggat Tanggal di Kalender"))

        for tier, label, desc in (
            ("far", "Masih Lama", "Tanggal tugas masih jauh dari tenggat"),
            ("soon", "Sudah Dekat", "Tanggal tugas mulai mendekati tenggat"),
            ("urgent", "Mendesak / Hari Ini", "Hari ini, besok, atau melewati tenggat"),
        ):
            crow = QHBoxLayout()
            crow.setSpacing(10)
            sw = QLabel()
            sw.setFixedSize(24, 24)
            self._todo_color_swatches[tier] = sw

            tcol = QVBoxLayout()
            tcol.setContentsMargins(0, 0, 0, 0)
            tcol.setSpacing(1)
            tl = QLabel(label)
            tl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 11.5px; font-weight: 600;")
            dl = QLabel(desc)
            dl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10px;")
            tcol.addWidget(tl)
            tcol.addWidget(dl)

            hx_lbl = QLabel("")
            hx_lbl.setFixedWidth(68)
            hx_lbl.setAlignment(Qt.AlignCenter)
            hx_lbl.setStyleSheet(
                f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
                f"padding: 3px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;"
            )
            self._todo_color_hex_lbls[tier] = hx_lbl

            pick_b = QPushButton("Ubah Warna...")
            pick_b.setCursor(Qt.PointingHandCursor)
            pick_b.setStyleSheet(self._btn_css())
            pick_b.clicked.connect(lambda checked=False, k=tier: self._pick_todo_tier_color(k))

            crow.addWidget(sw)
            crow.addLayout(tcol, 1)
            crow.addWidget(hx_lbl)
            crow.addWidget(pick_b)
            col.addLayout(crow)

        reset_row = QHBoxLayout()
        reset_todo_btn = QPushButton("Reset Warna Default (Biru / Kuning / Merah)")
        reset_todo_btn.setCursor(Qt.PointingHandCursor)
        reset_todo_btn.setStyleSheet(self._btn_css())
        reset_todo_btn.clicked.connect(self._reset_todo_colors)
        reset_row.addWidget(reset_todo_btn)
        reset_row.addStretch(1)
        col.addLayout(reset_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Ambang Hari & Notifikasi Pengingat"))

        u_row, self._todo_urgent_slider = self._make_slider_row(
            "Batas Mendesak",
            0,
            3,
            self._settings.get("todo_urgent_days", 1),
            lambda v: "Hari ini" if v == 0 else f"<= {v} hari",
        )
        col.addLayout(u_row)

        s_row, self._todo_soon_slider = self._make_slider_row(
            "Batas Dekat",
            2,
            14,
            self._settings.get("todo_soon_days", 3),
            lambda v: f"<= {v} hari",
        )
        col.addLayout(s_row)

        self._todo_urgent_slider.valueChanged.connect(
            lambda v: self._todo_soon_slider.setValue(v + 1) if self._todo_soon_slider.value() <= v else None
        )
        self._todo_soon_slider.valueChanged.connect(
            lambda v: self._todo_urgent_slider.setValue(v - 1) if self._todo_urgent_slider.value() >= v else None
        )

        self._add_toggle(
            col,
            "todo_show_banner",
            "Banner Pengingat di Widget Kalender",
            "Tampilkan strip informasi tugas mendesak/dekat yang bisa diklik langsung ke tanggalnya.",
        )
        self._add_toggle(
            col,
            "todo_notify_enabled",
            "Notifikasi Pengingat Tenggat (Windows Tray)",
            "Kirim notifikasi saat ada tugas hari ini, besok, atau mendekati tenggat (nonaktif otomatis saat game fullscreen).",
        )

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Sambungkan ke Kalender Lain (Google / Outlook / iCloud / .ics)"))

        self._add_toggle(
            col,
            "ext_cal_enabled",
            "Aktifkan Sinkronisasi Kalender Eksternal",
            "Menampilkan jadwal dari Google Calendar, Outlook, Apple iCloud, atau file .ics lokal di tanggal Kalender Vesper.",
        )

        ext_name_row = QHBoxLayout()
        ext_name_row.setSpacing(10)
        en_lbl = QLabel("Nama Kalender")
        en_lbl.setFixedWidth(116)
        en_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        self._ext_cal_name_input = QLineEdit(str(self._settings.get("ext_cal_name") or "Kalender Lain"))
        self._ext_cal_name_input.setPlaceholderText("Mis. Google Calendar / Jadwal Kuliah")
        self._ext_cal_name_input.setStyleSheet(
            f"QLineEdit {{ background: #14181D; color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,28); border-radius: 8px; padding: 6px 10px; font-size: 11.5px; }} "
            f"QLineEdit:focus {{ border-color: {theme.t('accent')}; }}"
        )
        self._ext_cal_name_input.textChanged.connect(lambda _t: self._schedule_live_preview(immediate=False, delay_ms=420))
        ext_name_row.addWidget(en_lbl)
        ext_name_row.addWidget(self._ext_cal_name_input, 1)
        col.addLayout(ext_name_row)

        ext_src_row = QHBoxLayout()
        ext_src_row.setSpacing(8)
        self._ext_cal_src_input = QLineEdit(str(self._settings.get("ext_cal_source") or ""))
        self._ext_cal_src_input.setPlaceholderText("Tempel link iCal (.ics / webcal://) atau pilih file .ics...")
        self._ext_cal_src_input.setStyleSheet(
            f"QLineEdit {{ background: #14181D; color: {theme.t('text_primary')}; border: 1px solid rgba(255,255,255,28); border-radius: 8px; padding: 6px 10px; font-size: 11px; }} "
            f"QLineEdit:focus {{ border-color: {theme.t('accent')}; }}"
        )
        self._ext_cal_src_input.textChanged.connect(lambda _t: self._schedule_live_preview(immediate=False, delay_ms=420))
        pick_ics_btn = QPushButton("Pilih File .ics...")
        pick_ics_btn.setCursor(Qt.PointingHandCursor)
        pick_ics_btn.setStyleSheet(self._btn_css())
        pick_ics_btn.clicked.connect(self._pick_ics_file)
        ext_src_row.addWidget(self._ext_cal_src_input, 1)
        ext_src_row.addWidget(pick_ics_btn)
        col.addLayout(ext_src_row)

        ext_clr_row = QHBoxLayout()
        ext_clr_row.setSpacing(10)
        self._ext_cal_swatch = QLabel()
        self._ext_cal_swatch.setFixedSize(22, 22)
        ec_lbl = QLabel("Warna Penanda Jadwal Eksternal")
        ec_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        self._ext_cal_hex_lbl = QLabel("")
        self._ext_cal_hex_lbl.setFixedWidth(68)
        self._ext_cal_hex_lbl.setAlignment(Qt.AlignCenter)
        self._ext_cal_hex_lbl.setStyleSheet(
            f"background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,18); border-radius: 6px; "
            f"padding: 3px 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;"
        )
        ec_btn = QPushButton("Ubah Warna...")
        ec_btn.setCursor(Qt.PointingHandCursor)
        ec_btn.setStyleSheet(self._btn_css())
        ec_btn.clicked.connect(self._pick_ext_cal_color)
        ext_clr_row.addWidget(self._ext_cal_swatch)
        ext_clr_row.addWidget(ec_lbl, 1)
        ext_clr_row.addWidget(self._ext_cal_hex_lbl)
        ext_clr_row.addWidget(ec_btn)
        col.addLayout(ext_clr_row)

        ics_hint = QLabel("Google Calendar: Setelan -> pilih kalender -> Integrasikan kalender -> salin Alamat rahasia dalam format iCal (.ics).")
        ics_hint.setWordWrap(True)
        ics_hint.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_muted')}; font-size: 10px;")
        col.addWidget(ics_hint)

        col.addStretch(1)
        return page

    def _build_guide_page(self) -> QWidget:
        page, col = self._make_page_container()

        col.addWidget(self._make_section_heading("Mode Cepat Untuk Spesifikasi PC"))
        perf_note = QLabel("Jika digunakan di laptop/PC spesifikasi rendah, aktifkan Mode Hemat untuk mematikan animasi dan kilau kaca sekaligus.")
        perf_note.setWordWrap(True)
        perf_note.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        col.addWidget(perf_note)

        perf_row = QHBoxLayout()
        perf_row.setSpacing(8)
        lite_btn = QPushButton("Aktifkan Mode Hemat (PC Spek Rendah)")
        lite_btn.setCursor(Qt.PointingHandCursor)
        lite_btn.setStyleSheet(self._btn_css())
        lite_btn.clicked.connect(lambda: self._apply_perf_preset(low_spec=True))

        full_btn = QPushButton("Aktifkan Visual Penuh + Animasi")
        full_btn.setCursor(Qt.PointingHandCursor)
        full_btn.setStyleSheet(self._btn_css())
        full_btn.clicked.connect(lambda: self._apply_perf_preset(low_spec=False))

        perf_row.addWidget(lite_btn, 1)
        perf_row.addWidget(full_btn, 1)
        col.addLayout(perf_row)

        col.addWidget(self._make_hairline())
        col.addWidget(self._make_section_heading("Cara Menggunakan Vesper"))

        guides = (
            (
                "Taskbar & Aplikasi",
                "Klik ikon aplikasi 1x untuk membuka/memfokuskan, klik 1x lagi untuk langsung minimize. Klik tombol '+' untuk menambah aplikasi Desktop, Microsoft Store, atau link Web. Klik logo Vesper di kiri untuk Pengaturan dan tombol Power merah di kanan untuk keluar Vesper.",
            ),
            (
                "Dynamic Island, Musik & Lirik",
                "Klik kapsul di atas layar untuk membuka kontrol musik dan lirik. Anda bisa menggeser slider waktu, menggulir roda mouse di area lirik untuk menelusuri lirik, dan mengklik baris lirik mana saja agar lagu langsung lompat ke menit tersebut (aktif di Spotify, YouTube Music, browser, dan MusicBee dengan plugin SMTC). Tarik kapsul ke atas untuk menyembunyikan sementara.",
            ),
            (
                "Clipboard Shelf (Drag & Drop)",
                "Seret file, gambar, atau teks dari komputer langsung ke Dynamic Island atau Taskbar untuk menyimpannya sementara. Item di dalam Clipboard Shelf bisa langsung diseret balik keluar ke WhatsApp, Browser, atau Explorer.",
            ),
            (
                "Widget Favorites (Grid App & Web)",
                "Klik ikon '+' di pojok kanan atas widget Favorites (atau seret file .exe langsung ke widget) untuk menaruh aplikasi dan situs favorit Anda. Klik kanan ikon untuk menghapusnya.",
            ),
            (
                "Kalender, To-Do & Kalender Lain",
                "Klik tanggal mana saja di Kalender untuk menambah tugas, lalu klik ikon tugas untuk mengganti logonya. Warna tanggal otomatis berubah sesuai tenggat (Biru = lama, Kuning = dekat, Merah = mendesak). Untuk menyambungkan Google Calendar / Outlook / iCloud, buka tab 'To-Do & Kalender' dan tempel link iCal (.ics).",
            ),
            (
                "Quick Search, Widget Search Bar & Kalkulator (Alt + Space)",
                "Tekan Alt + Space dari mana saja atau ketik langsung di Widget Search Bar (dengan sapaan nama kustom) untuk mencari aplikasi, membuka link web, atau menghitung cepat (contoh: 25000*4 lalu tekan Enter untuk menyalin hasilnya).",
            ),
            (
                "Focus / Pomodoro Timer di Dynamic Island",
                "Buka Dynamic Island lalu klik ikon jam/timer di bar atas untuk memilih sesi fokus 15/25/45 menit atau istirahat 5 menit. Saat kapsul ditutup, sisa waktu tetap tampil ringkas di pill dan memberi notifikasi saat selesai.",
            ),
            (
                "Quick Color Picker & Tangkap Layar (Snip)",
                "Klik ikon pipet (Eyedropper) di Taskbar untuk mengambil kode warna #HEX dari mana saja di layar, atau klik ikon kamera untuk memotong area layar. Hasilnya otomatis disalin ke Windows Clipboard dan masuk ke Clipboard Shelf.",
            ),
            (
                "Autostart & Ekspor/Impor Profil Setup",
                "Aktifkan 'Jalankan Otomatis Saat Windows Menyala' di tab Umum agar Vesper langsung aktif saat login. Gunakan tombol Ekspor/Impor Profil (.json) di tab Tema & Kaca untuk berbagi tema dan tata letak ke teman dengan aman.",
            ),
            (
                "Mengatur Posisi Widget",
                "Geser widget dari bagian mana saja dan ubah ukuran dari sudut kanan bawah. Pilih 3 mode tata letak di tab 'Widgets & Cuaca' (Bebas + Lock, Terkunci Rapi, atau Nempel Rapi), atau klik ikon gembok di pojok widget Jam.",
            ),
        )
        for heading, body in guides:
            h_lbl = QLabel(heading)
            h_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 12px; font-weight: 700;")
            b_lbl = QLabel(body)
            b_lbl.setWordWrap(True)
            b_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
            col.addWidget(h_lbl)
            col.addWidget(b_lbl)

        col.addStretch(1)
        return page

    def _apply_perf_preset(self, low_spec: bool):
        val = not low_spec
        for key in ("ui_animations", "lyrics_animations", "glass_sheen", "dock_magnify"):
            if key in self._checkboxes:
                self._checkboxes[key].setChecked(val)
        self._schedule_live_preview(immediate=True)

    def select_page(self, key: str):
        if key not in self._page_index:
            return
        self._active_nav = key
        self._stack.setCurrentIndex(self._page_index[key])
        for k, _label, _ico, ptitle, psub in self.NAV_ITEMS:
            if k == key:
                self._page_title.setText(ptitle)
                self._page_sub.setText(psub)
                break
        self._refresh_nav_styles()

    def _refresh_nav_styles(self):
        acc = self._preview_accent()
        c = QColor(acc)
        tint_bg = f"rgba({c.red()}, {c.green()}, {c.blue()}, 26)"
        tint_bd = f"rgba({c.red()}, {c.green()}, {c.blue()}, 96)"
        for key, (btn, icon_kind) in self._nav_btns.items():
            active = (key == self._active_nav)
            ico_col = acc if active else theme.t("text_secondary")
            btn.setIcon(QIcon(theme.draw_vector_icon(icon_kind, 15, ico_col)))
            if active:
                btn.setStyleSheet(
                    f"QPushButton {{ background: {tint_bg}; color: #F5F7F9; border: 1px solid {tint_bd}; "
                    f"border-radius: 9px; text-align: left; padding: 0 10px; font-size: 12px; font-weight: 700; }}"
                )
            else:
                btn.setStyleSheet(
                    f"QPushButton {{ background: transparent; color: {theme.t('text_secondary')}; border: 1px solid transparent; "
                    f"border-radius: 9px; text-align: left; padding: 0 10px; font-size: 12px; font-weight: 500; }} "
                    "QPushButton:hover { background: rgba(255, 255, 255, 11); color: #E5EAEF; }"
                )

    def _pick_preset(self, key: str):
        self._selected_preset = key
        self._custom_accent = ""
        self._refresh_accent_preview()
        self._schedule_live_preview(immediate=True)

    def _pick_custom_color(self):
        cur = self._preview_accent()
        color = QColorDialog.getColor(QColor(cur), self, "Pilih Warna Aksen Kustom Vesper")
        if color.isValid():
            self._custom_accent = color.name().upper()
            self._refresh_accent_preview()
            self._schedule_live_preview(immediate=True)

    def _clear_custom_color(self):
        self._custom_accent = ""
        self._refresh_accent_preview()
        self._schedule_live_preview(immediate=True)

    def _export_profile(self):
        self._write_controls_to_settings()
        path, _ = QFileDialog.getSaveFileName(
            self,
            "Ekspor Profil Setup Vesper",
            "vesper_profile.json",
            "Vesper Profile (*.json)",
        )
        if not path:
            return
        if not path.lower().endswith(".json"):
            path += ".json"
        ok, msg = export_profile_to_file(self._settings, path)
        self._profile_status_lbl.setText(msg)
        self._profile_status_lbl.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('ok') if ok else theme.t('danger')}; font-size: 10.5px; font-weight: 600;"
        )
        self._profile_status_lbl.show()

    def _import_profile(self):
        path, _ = QFileDialog.getOpenFileName(
            self,
            "Impor Profil Setup Vesper",
            "",
            "Vesper Profile (*.json)",
        )
        if not path:
            return
        ok, msg = import_profile_from_file(self._settings, path)
        if ok:
            self._sync_controls_from_settings()
            self._schedule_live_preview(immediate=True)
        self._profile_status_lbl.setText(msg)
        self._profile_status_lbl.setStyleSheet(
            f"background: transparent; border: none; color: {theme.t('ok') if ok else theme.t('danger')}; font-size: 10.5px; font-weight: 600;"
        )
        self._profile_status_lbl.show()

    def _trigger_check_updates(self):
        if callable(self._on_check_updates):
            self._on_check_updates()

    def _trigger_start_tour(self):
        if callable(self._on_start_tour):
            self.accept()
            self._on_start_tour()

    def _sync_controls_from_settings(self):
        prev_init = self._initializing
        self._initializing = True
        try:
            preset = self._settings.get("theme_preset", "acid_mint")
            self._selected_preset = preset if preset in theme.THEME_PRESETS else "acid_mint"
            self._custom_accent = str(self._settings.get("custom_accent") or "")
            self._dock_style = str(self._settings.get("dock_style") or "pills")
            surf = str(self._settings.get("island_surface_style") or "solid")
            self._island_surface_style = surf if surf in ("solid", "glass") else "solid"
            self._island_bg_color = str(self._settings.get("island_bg_color") or "")
            wsurf = str(self._settings.get("widget_surface_style") or "glass")
            self._widget_surface_style = wsurf if wsurf in ("solid", "glass") else "glass"
            self._widget_bg_color = str(self._settings.get("widget_bg_color") or "")
            wop = self._settings.get("widget_opacity", -1)
            self._widget_opacity = int(wop) if isinstance(wop, int) and not isinstance(wop, bool) else -1
            self._widget_tile_styles = copy.deepcopy(self._settings.get("widget_tile_styles") or {})
            dsurf = str(self._settings.get("dock_surface_style") or "glass")
            self._dock_surface_style = dsurf if dsurf in ("solid", "glass") else "glass"
            self._dock_bg_color = str(self._settings.get("dock_bg_color") or "")
            self._widget_mode = str(self._settings.get("widget_layout_mode") or "snap")
            icon_k = str(self._settings.get("todo_default_icon") or "task")
            self._todo_default_icon = icon_k if icon_k in theme.TODO_ICON_KEYS else "task"
            self._todo_colors = {
                "far": str(self._settings.get("todo_color_far") or "#38BDF8"),
                "soon": str(self._settings.get("todo_color_soon") or "#F59E0B"),
                "urgent": str(self._settings.get("todo_color_urgent") or "#F43F5E"),
            }
            self._ext_cal_color = str(self._settings.get("ext_cal_color") or "#2DD4BF")

            self._opacity_slider.setValue(int(self._settings.get("glass_opacity", 196)))
            self._sync_widget_opacity_controls()
            self._radius_slider.setValue(int(self._settings.get("glass_radius", 18)))
            self._width_slider.setValue(int(self._settings.get("dock_width_percent", 100)))
            self._height_slider.setValue(int(self._settings.get("dock_height_px", 52)))
            self._todo_urgent_slider.setValue(int(self._settings.get("todo_urgent_days", 1)))
            self._todo_soon_slider.setValue(int(self._settings.get("todo_soon_days", 3)))
            self._lyrics_offset_slider.setValue(int(self._settings.get("lyrics_offset_ms", 0) or 0))
            self._greeting_input.setText(str(self._settings.get("search_greeting_name") or ""))
            for key, cb in self._checkboxes.items():
                if key in self._settings:
                    cb.setChecked(bool(self._settings[key]))
            self._refresh_accent_preview()
        finally:
            self._initializing = prev_init

    def _refresh_accent_preview(self):
        acc = self._preview_accent()
        acc_on = self._preview_accent_on()
        c = QColor(acc)

        self._apply_dialog_chrome_css(acc)
        self.setWindowIcon(theme.make_vesper_icon(32, acc))
        self._logo.setPixmap(theme.make_vesper_pixmap(32, acc))
        self._swatch_lbl.setStyleSheet(f"background: {acc}; border: 1px solid rgba(255,255,255,95); border-radius: 7px;")
        self._rail_dot.setStyleSheet(f"background: {acc}; border: none; border-radius: 5px;")
        preset_label = "Aksen Kustom" if self._custom_accent else theme.THEME_PRESETS[self._selected_preset]["label"]
        self._rail_theme_name.setText(preset_label)
        self._rail_theme_hex.setText(acc.upper())

        self._save_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 8px; padding: 7px 16px; font-size: 11.5px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: rgba({min(255, c.red() + 24)}, {min(255, c.green() + 24)}, {min(255, c.blue() + 24)}, 255); }}"
        )

        s_css = _slider_qss(acc)
        for sl in self._sliders:
            sl.setStyleSheet(s_css)
        for row in self._checkboxes.values():
            row.set_accent(acc)

        for key, btn in self._preset_btns.items():
            pr = theme.THEME_PRESETS[key]
            selected = (key == self._selected_preset and not self._custom_accent)
            dot = QColor(pr["accent"])
            pix = QPixmap(12, 12)
            pix.fill(Qt.transparent)
            dp = QPainter(pix)
            dp.setRenderHint(QPainter.Antialiasing, True)
            dp.setPen(Qt.NoPen)
            dp.setBrush(dot)
            dp.drawEllipse(1, 1, 10, 10)
            dp.end()
            btn.setIcon(QIcon(pix))
            bg_css = f"rgba({dot.red()}, {dot.green()}, {dot.blue()}, 30)" if selected else "rgba(255, 255, 255, 9)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; "
                f"color: {theme.t('text_primary')}; "
                f"border: {'1.5px' if selected else '1px'} solid {pr['accent'] if selected else 'rgba(255,255,255,22)'}; "
                f"border-radius: 9px; text-align: left; padding-left: 10px; font-size: 11.5px; font-weight: {'700' if selected else '500'}; }} "
                f"QPushButton:hover {{ border-color: {pr['accent']}; background-color: rgba(255,255,255,16); }}"
            )

        self._refresh_nav_styles()
        self._refresh_browser_btns()
        self._refresh_dock_style_btns()
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._refresh_widget_mode_btns()
        self._refresh_todo_controls()

    def _get_component_state(self, role_key: str):
        if role_key == "widget":
            return self._widget_surface_style, self._widget_bg_color
        if role_key == "dock":
            return self._dock_surface_style, self._dock_bg_color
        return self._island_surface_style, self._island_bg_color

    def _pick_component_style(self, role_key: str, mode: str):
        clean = "solid" if mode == "solid" else "glass"
        if role_key == "widget":
            self._widget_surface_style = clean
        elif role_key == "dock":
            self._dock_surface_style = clean
        else:
            self._island_surface_style = clean
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _pick_component_color(self, role_key: str, hex_code: str):
        clean = (hex_code or "").strip().upper()
        if role_key == "widget":
            self._widget_bg_color = clean
        elif role_key == "dock":
            self._dock_bg_color = clean
        else:
            self._island_bg_color = clean
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _browse_component_color(self, role_key: str):
        _st, cur = self._get_component_state(role_key)
        titles = {
            "widget": "Pilih Warna Latar Glass Widgets",
            "dock": "Pilih Warna Latar Floating Dock",
            "island": "Pilih Warna Latar Dynamic Island",
        }
        color = QColorDialog.getColor(QColor(cur or "#0F172A"), self, titles.get(role_key, "Pilih Warna"))
        if color.isValid():
            self._pick_component_color(role_key, color.name().upper())

    def _apply_full_theme_pack(self, pack_key: str):
        pack = theme.FULL_THEME_PACKS.get(pack_key)
        if not pack:
            return
        self._selected_preset = pack["theme_preset"]
        self._custom_accent = pack["custom_accent"]
        self._widget_bg_color = pack["widget_bg_color"]
        self._widget_surface_style = pack["widget_surface_style"]
        self._widget_opacity = -1
        self._widget_tile_styles = {}
        self._dock_bg_color = pack["dock_bg_color"]
        self._dock_surface_style = pack["dock_surface_style"]
        self._island_bg_color = pack["island_bg_color"]
        self._island_surface_style = pack["island_surface_style"]
        if "glass_opacity" in pack:
            self._opacity_slider.setValue(int(pack["glass_opacity"]))
        self._sync_widget_opacity_controls()
        self._refresh_accent_preview()
        self._schedule_live_preview(immediate=True)

    def _select_tile_for_studio(self, tile_key: str):
        self._selected_tile_key = tile_key
        self._refresh_studio_controls()

    def _pick_tile_style(self, mode: str):
        tk = self._selected_tile_key
        spec = dict(self._widget_tile_styles.get(tk) or {})
        spec["style"] = mode if mode in ("solid", "glass") else ""
        if spec.get("style") or spec.get("color"):
            self._widget_tile_styles[tk] = spec
        else:
            self._widget_tile_styles.pop(tk, None)
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _pick_tile_color(self, hex_code: str):
        tk = self._selected_tile_key
        spec = dict(self._widget_tile_styles.get(tk) or {})
        spec["color"] = (hex_code or "").strip().upper()
        if spec.get("style") or spec.get("color"):
            self._widget_tile_styles[tk] = spec
        else:
            self._widget_tile_styles.pop(tk, None)
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _browse_tile_color(self):
        tk = self._selected_tile_key
        spec = self._widget_tile_styles.get(tk) or {}
        cur = spec.get("color") or self._widget_bg_color or "#0F172A"
        color = QColorDialog.getColor(QColor(cur), self, f"Pilih Warna Khusus Widget ({tk})")
        if color.isValid():
            self._pick_tile_color(color.name().upper())

    def _reset_selected_tile_style(self):
        self._widget_tile_styles.pop(self._selected_tile_key, None)
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _sync_all_from_island(self):
        self._widget_bg_color = self._island_bg_color
        self._widget_surface_style = self._island_surface_style
        self._widget_opacity = -1
        self._widget_tile_styles = {}
        self._dock_bg_color = self._island_bg_color
        self._dock_surface_style = self._island_surface_style
        self._sync_widget_opacity_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _sync_all_from_widget(self):
        self._dock_bg_color = self._widget_bg_color
        self._dock_surface_style = self._widget_surface_style
        self._island_bg_color = self._widget_bg_color
        self._island_surface_style = self._widget_surface_style
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _reset_all_surface_colors(self):
        self._custom_accent = ""
        self._widget_bg_color = ""
        self._widget_surface_style = "glass"
        self._widget_opacity = -1
        self._widget_tile_styles = {}
        self._dock_bg_color = ""
        self._dock_surface_style = "glass"
        self._island_bg_color = ""
        self._island_surface_style = "solid"
        self._opacity_slider.setValue(196)
        self._sync_widget_opacity_controls()
        self._refresh_accent_preview()
        self._schedule_live_preview(immediate=True)

    def _make_dual_swatch_icon(self, surface_hex: str, accent_hex: str) -> QIcon:
        pix = QPixmap(24, 24)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        p.setRenderHint(QPainter.Antialiasing, True)
        surf_col = QColor(surface_hex) if surface_hex else QColor(14, 18, 22)
        p.setPen(QPen(QColor(255, 255, 255, 130), 1.2))
        p.setBrush(surf_col)
        p.drawRoundedRect(QRectF(1.5, 1.5, 21, 21), 6, 6)
        p.setPen(QPen(QColor(255, 255, 255, 190), 1.0))
        p.setBrush(QColor(accent_hex))
        p.drawEllipse(12, 12, 9, 9)
        p.end()
        return QIcon(pix)

    def _refresh_studio_controls(self):
        acc = self._preview_accent()
        c = QColor(acc)

        if hasattr(self, "_studio_acc_swatch"):
            self._studio_acc_swatch.setStyleSheet(f"background: {acc}; border: 1px solid rgba(255,255,255,105); border-radius: 7px;")
            self._studio_acc_hex.setText(f"{acc.upper()} ({'Kustom' if self._custom_accent else theme.THEME_PRESETS[self._selected_preset]['label']})")

        for pkey, btn in self._studio_pack_btns.items():
            pack = theme.FULL_THEME_PACKS[pkey]
            p_acc = pack["custom_accent"] or theme.THEME_PRESETS[pack["theme_preset"]]["accent"]
            matched = (
                self._widget_bg_color.upper() == pack["widget_bg_color"].upper()
                and self._widget_surface_style == pack["widget_surface_style"]
                and self._dock_bg_color.upper() == pack["dock_bg_color"].upper()
                and self._dock_surface_style == pack["dock_surface_style"]
                and self._island_bg_color.upper() == pack["island_bg_color"].upper()
                and self._island_surface_style == pack["island_surface_style"]
                and self._custom_accent.upper() == pack["custom_accent"].upper()
            )
            btn.setIcon(self._make_dual_swatch_icon(pack["widget_bg_color"], p_acc))
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if matched else "rgba(255, 255, 255, 8)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if matched else theme.t('text_primary')}; "
                f"border: {'1.5px' if matched else '1px'} solid {acc if matched else 'rgba(255,255,255,22)'}; "
                f"border-radius: 10px; text-align: left; padding: 4px 10px; font-size: 11px; font-weight: {'700' if matched else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; background-color: rgba(255,255,255,15); }}"
            )

        for role_key, ctrl in self._studio_comp_controls.items():
            cur_style, cur_hex = self._get_component_state(role_key)
            cur_up = cur_hex.upper()
            for m_key, mb in ctrl["mode_btns"].items():
                active = (cur_style == m_key)
                bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 32)" if active else "rgba(255, 255, 255, 9)"
                mb.setStyleSheet(
                    f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                    f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                    f"border-radius: 7px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                    f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
                )
            for sb, hx in ctrl["sw_btns"]:
                active = (cur_up == hx.upper())
                dot = QColor(hx) if hx else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
                pix = QPixmap(10, 10)
                pix.fill(Qt.transparent)
                dp = QPainter(pix)
                dp.setRenderHint(QPainter.Antialiasing, True)
                dp.setPen(QPen(QColor(255, 255, 255, 130), 1.0))
                dp.setBrush(dot)
                dp.drawEllipse(1, 1, 8, 8)
                dp.end()
                sb.setIcon(QIcon(pix))
                sb.setStyleSheet(
                    f"QPushButton {{ background-color: {'rgba(' + str(c.red()) + ',' + str(c.green()) + ',' + str(c.blue()) + ',26)' if active else 'rgba(255,255,255,9)'}; "
                    f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                    f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,20)'}; "
                    f"border-radius: 8px; text-align: left; padding-left: 8px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                    f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
                )
            preview_col = QColor(cur_hex) if cur_hex else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
            ctrl["swatch_box"].setStyleSheet(f"background: {preview_col.name()}; border: 1px solid rgba(255,255,255,115); border-radius: 6px;")
            mode_txt = "Solid" if cur_style == "solid" else "Liquid Glass"
            ctrl["hex_lbl"].setText(f"{cur_up if cur_up else 'Default Gelap'}  -  {mode_txt}")

        for mkey, wb in self._widget_page_style_btns.items():
            active = (self._widget_surface_style == mkey)
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if active else "rgba(255, 255, 255, 9)"
            wb.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 10px; padding: 6px 8px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        w_up = self._widget_bg_color.upper()
        for cb, hx in self._widget_page_color_btns:
            active = (w_up == hx.upper())
            dot = QColor(hx) if hx else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
            pix = QPixmap(10, 10)
            pix.fill(Qt.transparent)
            dp = QPainter(pix)
            dp.setRenderHint(QPainter.Antialiasing, True)
            dp.setPen(QPen(QColor(255, 255, 255, 130), 1.0))
            dp.setBrush(dot)
            dp.drawEllipse(1, 1, 8, 8)
            dp.end()
            cb.setIcon(QIcon(pix))
            cb.setStyleSheet(
                f"QPushButton {{ background-color: {'rgba(' + str(c.red()) + ',' + str(c.green()) + ',' + str(c.blue()) + ',26)' if active else 'rgba(255,255,255,9)'}; "
                f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,20)'}; "
                f"border-radius: 8px; text-align: left; padding-left: 8px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        if hasattr(self, "_widget_page_swatch"):
            wcol = QColor(self._widget_bg_color) if self._widget_bg_color else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
            self._widget_page_swatch.setStyleSheet(f"background: {wcol.name()}; border: 1px solid rgba(255,255,255,110); border-radius: 7px;")
            self._widget_page_hex.setText(w_up if w_up else "DEFAULT")

        sel_tk = self._selected_tile_key
        for tk, tb in self._tile_selector_btns.items():
            active = (tk == sel_tk)
            has_custom = bool(self._widget_tile_styles.get(tk))
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 34)" if active else ("rgba(255,255,255,14)" if has_custom else "rgba(255,255,255,7)")
            tb.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if (active or has_custom) else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else ('rgba(255,255,255,48)' if has_custom else 'rgba(255,255,255,18)')}; "
                f"border-radius: 8px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        cur_spec = self._widget_tile_styles.get(sel_tk) or {}
        cur_t_style = str(cur_spec.get("style") or "")
        cur_t_hex = str(cur_spec.get("color") or "").upper()
        for m_key, mb in self._tile_style_btns.items():
            active = (cur_t_style == m_key)
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 30)" if active else "rgba(255,255,255,9)"
            mb.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,20)'}; "
                f"border-radius: 8px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        for sb, hx in self._tile_color_btns:
            active = (cur_t_hex == hx.upper())
            dot = QColor(hx) if hx else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
            pix = QPixmap(10, 10)
            pix.fill(Qt.transparent)
            dp = QPainter(pix)
            dp.setRenderHint(QPainter.Antialiasing, True)
            dp.setPen(QPen(QColor(255, 255, 255, 130), 1.0))
            dp.setBrush(dot)
            dp.drawEllipse(1, 1, 8, 8)
            dp.end()
            sb.setIcon(QIcon(pix))
            sb.setStyleSheet(
                f"QPushButton {{ background-color: {'rgba(' + str(c.red()) + ',' + str(c.green()) + ',' + str(c.blue()) + ',26)' if active else 'rgba(255,255,255,9)'}; "
                f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,20)'}; "
                f"border-radius: 8px; text-align: left; padding-left: 8px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        if hasattr(self, "_tile_swatch_box"):
            tcol = QColor(cur_t_hex) if cur_t_hex else (QColor(self._widget_bg_color) if self._widget_bg_color else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"]))
            self._tile_swatch_box.setStyleSheet(f"background: {tcol.name()}; border: 1px solid rgba(255,255,255,115); border-radius: 6px;")
            st_lbl = "Solid" if cur_t_style == "solid" else ("Liquid Glass" if cur_t_style == "glass" else "Ikuti Global")
            self._tile_status_lbl.setText(f"{cur_t_hex if cur_t_hex else 'Ikuti Global'}  -  {st_lbl}")

    def _pick_island_surface(self, mode: str):
        self._island_surface_style = "glass" if mode == "glass" else "solid"
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _pick_island_color(self, hex_code: str):
        self._island_bg_color = (hex_code or "").strip().upper()
        self._refresh_island_appearance_controls()
        self._refresh_studio_controls()
        self._schedule_live_preview(immediate=True)

    def _browse_island_color(self):
        cur = self._island_bg_color or "#090B0E"
        color = QColorDialog.getColor(QColor(cur), self, "Pilih Warna Latar Dynamic Island")
        if color.isValid():
            self._pick_island_color(color.name().upper())

    def _refresh_island_appearance_controls(self):
        acc = self._preview_accent()
        c = QColor(acc)
        for mode, btn in self._island_style_btns.items():
            active = (self._island_surface_style == mode)
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if active else "rgba(255, 255, 255, 9)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 10px; padding: 6px 8px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        cur_hex = self._island_bg_color.upper()
        for btn, chex in self._island_color_btns:
            active = (cur_hex == chex.upper())
            dot = QColor(chex) if chex else QColor(*theme.THEME_PRESETS[self._selected_preset]["surface_rgb"])
            pix = QPixmap(10, 10)
            pix.fill(Qt.transparent)
            dp = QPainter(pix)
            dp.setRenderHint(QPainter.Antialiasing, True)
            dp.setPen(QPen(QColor(255, 255, 255, 130), 1.0))
            dp.setBrush(dot)
            dp.drawEllipse(1, 1, 8, 8)
            dp.end()
            btn.setIcon(QIcon(pix))
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {'rgba(' + str(c.red()) + ',' + str(c.green()) + ',' + str(c.blue()) + ',26)' if active else 'rgba(255,255,255,9)'}; "
                f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 8px; text-align: left; padding-left: 7px; font-size: 10.5px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        if cur_hex:
            sw_col = cur_hex
            self._island_hex_lbl.setText(cur_hex)
        else:
            sr, sg, sb = theme.THEME_PRESETS[self._selected_preset]["surface_rgb"] if self._island_surface_style == "glass" else (8, 10, 12)
            sw_col = f"rgb({sr},{sg},{sb})"
            self._island_hex_lbl.setText("Default")
        self._island_swatch.setStyleSheet(f"background: {sw_col}; border: 1px solid rgba(255,255,255,110); border-radius: 6px;")

    def _pick_browser(self, name: str, path: str):
        self._preferred_browser_name = name
        self._preferred_browser_path = path
        self._refresh_browser_btns()
        self._schedule_live_preview(immediate=True)

    def _browse_custom_browser(self):
        path, _ = QFileDialog.getOpenFileName(
            self,
            "Pilih Browser (.exe atau .lnk)",
            os.environ.get("ProgramFiles", r"C:\Program Files"),
            "Browser Executable (*.exe *.lnk)",
        )
        if not path:
            return
        ext = os.path.splitext(path)[1].lower()
        target = resolve_lnk_target(path) if ext == ".lnk" else path
        ok, safe_exe = is_safe_local_executable(target)
        if not ok:
            self._browser_lbl.setText("File tidak valid. Pilih file .exe browser lokal.")
            self._browser_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('danger')}; font-size: 10.5px;")
            return
        name = os.path.splitext(os.path.basename(path))[0][:36]
        self._pick_browser(name, safe_exe)

    def _refresh_browser_btns(self):
        acc = self._preview_accent()
        c = QColor(acc)
        cur_norm = os.path.normcase(self._preferred_browser_path) if self._preferred_browser_path else ""
        matched_any = False
        for btn, bpath in self._browser_btns:
            bnorm = os.path.normcase(bpath) if bpath else ""
            active = (bnorm == cur_norm)
            if active:
                matched_any = True
            if not bpath:
                btn.setIcon(QIcon(theme.draw_vector_icon("globe", 15, acc if active else theme.t("text_secondary"))))
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if active else "rgba(255, 255, 255, 9)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 9px; text-align: left; padding-left: 9px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        if self._preferred_browser_path:
            label = self._preferred_browser_name or os.path.splitext(os.path.basename(self._preferred_browser_path))[0]
            extra = " (kustom)" if not matched_any else ""
            self._browser_lbl.setText(f"Browser aktif: {label}{extra}")
        else:
            self._browser_lbl.setText("Browser aktif: Bawaan Windows")
        self._browser_lbl.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 10.5px;")

    def _pick_todo_default_icon(self, icon_key: str):
        self._todo_default_icon = icon_key
        self._refresh_todo_controls()
        self._schedule_live_preview(immediate=True)

    def _pick_todo_tier_color(self, tier: str):
        cur = self._todo_colors.get(tier, "#38BDF8")
        color = QColorDialog.getColor(QColor(cur), self, f"Pilih Warna Status To-Do ({tier})")
        if color.isValid():
            self._todo_colors[tier] = color.name().upper()
            self._refresh_todo_controls()
            self._schedule_live_preview(immediate=True)

    def _reset_todo_colors(self):
        self._todo_colors = {"far": "#38BDF8", "soon": "#F59E0B", "urgent": "#F43F5E"}
        self._refresh_todo_controls()
        self._schedule_live_preview(immediate=True)

    def _pick_ics_file(self):
        path, _ = QFileDialog.getOpenFileName(self, "Pilih File Kalender iCal (.ics)", "", "iCalendar Files (*.ics)")
        if path:
            self._ext_cal_src_input.setText(path)
            self._checkboxes["ext_cal_enabled"].setChecked(True)
            self._schedule_live_preview(immediate=True)

    def _pick_ext_cal_color(self):
        color = QColorDialog.getColor(QColor(self._ext_cal_color), self, "Pilih Warna Kalender Eksternal")
        if color.isValid():
            self._ext_cal_color = color.name().upper()
            self._refresh_todo_controls()
            self._schedule_live_preview(immediate=True)

    def _refresh_todo_controls(self):
        acc = self._preview_accent()
        c = QColor(acc)
        for ikey, btn in self._todo_icon_btns.items():
            active = (ikey == self._todo_default_icon)
            btn.setIcon(QIcon(theme.draw_vector_icon(ikey, 14, acc if active else theme.t("text_secondary"))))
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if active else "rgba(255, 255, 255, 9)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 9px; text-align: left; padding-left: 9px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )
        for tier, sw in self._todo_color_swatches.items():
            hx = self._todo_colors.get(tier, "#38BDF8")
            sw.setStyleSheet(f"background: {hx}; border: 1px solid rgba(255,255,255,110); border-radius: 6px;")
            self._todo_color_hex_lbls[tier].setText(hx.upper())
        self._ext_cal_swatch.setStyleSheet(f"background: {self._ext_cal_color}; border: 1px solid rgba(255,255,255,110); border-radius: 6px;")
        self._ext_cal_hex_lbl.setText(self._ext_cal_color.upper())

    def _pick_dock_style(self, mode: str):
        self._dock_style = mode
        self._refresh_dock_style_btns()
        self._schedule_live_preview(immediate=True)

    def _refresh_dock_style_btns(self):
        acc = self._preview_accent()
        c = QColor(acc)
        for mode, btn in self._dock_style_btns.items():
            active = (self._dock_style == mode)
            bg_css = f"rgba({c.red()}, {c.green()}, {c.blue()}, 28)" if active else "rgba(255, 255, 255, 9)"
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {bg_css}; "
                f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 10px; padding: 6px 8px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )

    def _pick_widget_mode(self, mode: str):
        self._widget_mode = mode
        self._refresh_widget_mode_btns()
        self._schedule_live_preview(immediate=True)

    def _refresh_widget_mode_btns(self):
        acc = self._preview_accent()
        c = QColor(acc)
        descs = {
            "free": "Geser & ubah ukuran tiap widget ke mana saja, lalu gunakan tombol gembok agar posisinya tetap diam.",
            "locked": "Semua widget otomatis tersusun sejajar rapi di sisi kanan layar dan terkunci permanen.",
            "snap": "Bebas geser & ubah ukuran dengan snap magnetis agar tiap widget menempel rapi tanpa tumpang tindih.",
        }
        self._wmode_desc.setText(descs.get(self._widget_mode, ""))
        for mode, btn in self._wmode_btns.items():
            active = (self._widget_mode == mode)
            btn.setStyleSheet(
                f"QPushButton {{ background-color: {'rgba(' + str(c.red()) + ',' + str(c.green()) + ',' + str(c.blue()) + ',28)' if active else 'rgba(255,255,255,9)'}; "
                f"color: {'#F5F7F9' if active else theme.t('text_secondary')}; "
                f"border: {'1.5px' if active else '1px'} solid {acc if active else 'rgba(255,255,255,22)'}; "
                f"border-radius: 10px; padding: 6px 8px; font-size: 11px; font-weight: {'700' if active else '500'}; }} "
                f"QPushButton:hover {{ border-color: {acc}; color: #F5F7F9; }}"
            )

    def _refresh_music_label(self):
        name = self._settings.get("music_player_name") or "Otomatis (semua pemutar lokal & web)"
        self._music_lbl.setText(f"Pemutar aktif saat ini: {name}")

    def _pick_music_app(self):
        dlg = self._app_picker_cls(self, allow_uwp=False)
        if dlg.exec() == QDialog.Accepted and dlg.selected_app:
            self._settings["music_player_name"] = dlg.selected_app["name"]
            self._settings["music_player_path"] = dlg.selected_app["path"]
            self._refresh_music_label()
            self._schedule_live_preview(immediate=True)

    def _auto_detect_music(self):
        name, path = detect_default_music_player()
        self._settings["music_player_name"] = name
        self._settings["music_player_path"] = path
        self._refresh_music_label()
        self._schedule_live_preview(immediate=True)

    def _refresh_city_label(self):
        label = self._weather_city if self._weather_city else "Otomatis (sesuai lokasi jaringan)"
        self._city_lbl.setText(f"Daerah Cuaca: {label}")

    def _open_weather_picker(self):
        dlg = WeatherLocationDialog(self._weather_city, self)
        if dlg.exec() == QDialog.Accepted and dlg.selected_location:
            self._weather_city = dlg.selected_location["city"]
            self._weather_lat = dlg.selected_location["lat"]
            self._weather_lon = dlg.selected_location["lon"]
            self._refresh_city_label()
            self._schedule_live_preview(immediate=True)

    def _write_controls_to_settings(self):
        self._settings["theme_preset"] = self._selected_preset
        self._settings["custom_accent"] = self._custom_accent
        self._settings["dock_style"] = self._dock_style
        self._settings["island_surface_style"] = self._island_surface_style
        self._settings["island_bg_color"] = self._island_bg_color
        self._settings["widget_surface_style"] = self._widget_surface_style
        self._settings["widget_bg_color"] = self._widget_bg_color
        self._settings["widget_tile_styles"] = copy.deepcopy(self._widget_tile_styles)
        self._settings["dock_surface_style"] = self._dock_surface_style
        self._settings["dock_bg_color"] = self._dock_bg_color
        self._settings["widget_layout_mode"] = self._widget_mode
        self._settings["glass_opacity"] = int(self._opacity_slider.value())
        self._settings["widget_opacity"] = int(self._widget_opacity)
        self._settings["glass_radius"] = int(self._radius_slider.value())
        self._settings["dock_width_percent"] = int(self._width_slider.value())
        self._settings["dock_height_px"] = int(self._height_slider.value())
        self._settings["weather_city"] = self._weather_city
        self._settings["weather_lat"] = self._weather_lat
        self._settings["weather_lon"] = self._weather_lon
        self._settings["todo_default_icon"] = self._todo_default_icon
        self._settings["todo_color_far"] = self._todo_colors["far"]
        self._settings["todo_color_soon"] = self._todo_colors["soon"]
        self._settings["todo_color_urgent"] = self._todo_colors["urgent"]
        self._settings["todo_urgent_days"] = int(self._todo_urgent_slider.value())
        self._settings["todo_soon_days"] = int(self._todo_soon_slider.value())
        self._settings["lyrics_offset_ms"] = int(self._lyrics_offset_slider.value())
        self._settings["ext_cal_name"] = self._ext_cal_name_input.text().strip()[:36] or "Kalender Lain"
        self._settings["ext_cal_source"] = self._ext_cal_src_input.text().strip()[:600]
        self._settings["ext_cal_color"] = self._ext_cal_color
        self._settings["preferred_browser_name"] = self._preferred_browser_name
        self._settings["preferred_browser_path"] = self._preferred_browser_path
        gname = "".join(ch for ch in self._greeting_input.text() if ch >= " ").strip()[:24]
        self._settings["search_greeting_name"] = gname or "User"
        for key, cb in self._checkboxes.items():
            self._settings[key] = cb.isChecked()

    def _invoke_apply(self, live_preview: bool):
        if not self._on_apply:
            return
        try:
            self._on_apply(live_preview=live_preview)
        except TypeError:
            self._on_apply()

    def _schedule_live_preview(self, immediate: bool = False, delay_ms: int = 45):
        if self._initializing:
            return
        if immediate:
            self._preview_timer.stop()
            self._flush_live_preview()
        else:
            self._preview_timer.start(delay_ms)

    def _flush_live_preview(self):
        if self._initializing:
            return
        self._write_controls_to_settings()
        self._invoke_apply(live_preview=True)

    def reject(self):
        self._preview_timer.stop()
        if not self._saved_cleanly:
            self._settings.clear()
            self._settings.update(copy.deepcopy(self._original_snapshot))
            self._invoke_apply(live_preview=False)
        super().reject()

    def _save_and_close(self):
        self._preview_timer.stop()
        self._saved_cleanly = True
        self._write_controls_to_settings()
        save_settings(self._settings)
        self._invoke_apply(live_preview=False)
        self.accept()
