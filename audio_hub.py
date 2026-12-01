import os
from PySide6.QtCore import QFileInfo, QSize, Qt
from PySide6.QtGui import QIcon
from PySide6.QtWidgets import (
    QApplication,
    QFileIconProvider,
    QFrame,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QScrollArea,
    QSlider,
    QVBoxLayout,
    QWidget,
)
from audio_control import (
    E_CAPTURE,
    E_RENDER,
    list_app_audio_sessions,
    list_audio_devices,
    set_app_session_mute,
    set_app_session_volume,
    set_default_audio_device,
)
from quick_search import animate_slide_up
import theme
from win32_native import hide_from_alt_tab


class AudioHubWindow(QWidget):
    def __init__(self, master_volume):
        super().__init__(None)
        self._master = master_volume
        self._icon_provider = QFileIconProvider()
        self._active_tab = "mixer"
        self._updating_master = False

        self.setWindowTitle("Vesper Audio Hub")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setFixedSize(372, 438)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)

        self._shell = theme.LiquidGlassFrame(self, alpha_offset=14)
        self._shell.setObjectName("audioShell")
        outer.addWidget(self._shell)

        col = QVBoxLayout(self._shell)
        col.setContentsMargins(14, 13, 14, 13)
        col.setSpacing(10)

        head = QHBoxLayout()
        self._h_icon = QLabel()
        self._h_title = QLabel("Audio Hub & Mixer")
        self._close_btn = QPushButton()
        self._close_btn.setFixedSize(24, 24)
        self._close_btn.setCursor(Qt.PointingHandCursor)
        self._close_btn.clicked.connect(self.hide)

        head.addWidget(self._h_icon)
        head.addWidget(self._h_title, 1)
        head.addWidget(self._close_btn)
        col.addLayout(head)

        self._master_card = QFrame()
        self._master_card.setObjectName("masterCard")
        m_row = QHBoxLayout(self._master_card)
        m_row.setContentsMargins(10, 8, 10, 8)
        m_row.setSpacing(8)

        self._master_mute_btn = QPushButton()
        self._master_mute_btn.setFixedSize(28, 28)
        self._master_mute_btn.setCursor(Qt.PointingHandCursor)
        self._master_mute_btn.clicked.connect(self._toggle_master_mute)

        m_mid = QVBoxLayout()
        m_mid.setSpacing(3)
        m_top = QHBoxLayout()
        self._master_lbl = QLabel("Master Volume")
        self._master_pct = QLabel("50%")
        m_top.addWidget(self._master_lbl)
        m_top.addStretch(1)
        m_top.addWidget(self._master_pct)

        self._master_slider = QSlider(Qt.Horizontal)
        self._master_slider.setRange(0, 100)
        self._master_slider.valueChanged.connect(self._on_master_slider)

        m_mid.addLayout(m_top)
        m_mid.addWidget(self._master_slider)
        m_row.addWidget(self._master_mute_btn)
        m_row.addLayout(m_mid, 1)
        col.addWidget(self._master_card)

        tabs = QHBoxLayout()
        tabs.setSpacing(6)
        self._tab_btns = {}
        for key, label in (("mixer", "Mixer"), ("output", "Output"), ("input", "Input Mic")):
            btn = QPushButton(label)
            btn.setCursor(Qt.PointingHandCursor)
            btn.clicked.connect(lambda checked=False, k=key: self._select_tab(k))
            self._tab_btns[key] = btn
            tabs.addWidget(btn, 1)
        col.addLayout(tabs)

        self._scroll = QScrollArea()
        self._scroll.setWidgetResizable(True)
        self._scroll.setFrameShape(QFrame.NoFrame)
        self._scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._scroll.setStyleSheet("QScrollArea { background: transparent; border: none; }")

        self._content_host = QWidget()
        self._content_host.setStyleSheet("background: transparent;")
        self._content_col = QVBoxLayout(self._content_host)
        self._content_col.setContentsMargins(0, 2, 0, 2)
        self._content_col.setSpacing(7)
        self._scroll.setWidget(self._content_host)
        col.addWidget(self._scroll, 1)

        self.apply_theme()

    def apply_theme(self):
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        self._shell.update()
        self._h_icon.setPixmap(theme.draw_vector_icon("headset", 16, acc))
        self._h_title.setStyleSheet(
            f"color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 13.5px; font-weight: 700;"
        )
        self._close_btn.setIcon(QIcon(theme.draw_vector_icon("close", 11, theme.t("text_secondary"))))
        self._close_btn.setStyleSheet(
            "QPushButton { background: rgba(255,255,255,14); border: none; border-radius: 12px; } "
            "QPushButton:hover { background: rgba(255,255,255,32); }"
        )
        self._master_card.setStyleSheet(
            "QFrame#masterCard { background: rgba(255,255,255,10); border: 1px solid rgba(255,255,255,24); border-radius: 11px; }"
        )
        self._master_lbl.setStyleSheet(
            f"color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; font-weight: 600;"
        )
        self._master_pct.setStyleSheet(
            f"color: {acc}; font-family: '{theme.FONT_MONO}'; font-size: 11px; font-weight: 700;"
        )
        self._master_slider.setStyleSheet(self._slider_css(acc))
        self._master_mute_btn.setStyleSheet(
            "QPushButton { background: rgba(255,255,255,14); border: none; border-radius: 8px; } "
            "QPushButton:hover { background: rgba(255,255,255,28); }"
        )
        self._refresh_tab_styles(acc, acc_on)
        if self.isVisible():
            self.refresh_all()

    def _slider_css(self, accent_hex: str) -> str:
        return (
            "QSlider::groove:horizontal { height: 4px; background: rgba(255,255,255,34); border-radius: 2px; } "
            f"QSlider::sub-page:horizontal {{ background: {accent_hex}; border-radius: 2px; }} "
            "QSlider::handle:horizontal { width: 12px; height: 12px; margin: -4px 0; border-radius: 6px; background: #FFFFFF; }"
        )

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow():
            self.hide()

    def popup_above_taskbar(self):
        self.refresh_all()
        screen = QApplication.primaryScreen()
        if screen:
            full = screen.geometry()
            x = full.x() + full.width() - self.width() - 18
            y = full.y() + full.height() - self.height() - 72
            animate_slide_up(self, max(full.x() + 12, x), max(full.y() + 12, y))
        else:
            self.show()
            self.activateWindow()

    def _refresh_tab_styles(self, acc: str = None, acc_on: str = None):
        acc = acc or theme.t("accent")
        acc_on = acc_on or theme.t("accent_on")
        for key, btn in self._tab_btns.items():
            active = (key == self._active_tab)
            btn.setStyleSheet(
                f"""
                QPushButton {{
                    background: {acc if active else 'rgba(255,255,255,12)'};
                    color: {acc_on if active else theme.t('text_secondary')};
                    border: 1px solid {acc if active else 'rgba(255,255,255,22)'};
                    border-radius: 8px;
                    padding: 6px 8px;
                    font-family: '{theme.FONT_UI}';
                    font-size: 11px;
                    font-weight: 700;
                }}
                QPushButton:hover {{ background: {acc if active else 'rgba(255,255,255,24)'}; }}
                """
            )

    def _select_tab(self, key: str):
        self._active_tab = key
        self._refresh_tab_styles()
        self._rebuild_content()

    def _refresh_master(self):
        self._updating_master = True
        try:
            pct = int(round(self._master.get_volume() * 100.0))
            muted = self._master.get_mute()
            self._master_slider.setValue(pct)
            self._master_pct.setText("Mute" if muted else f"{pct}%")
            self._master_mute_btn.setIcon(
                QIcon(theme.draw_vector_icon("mute" if muted else "volume", 15, theme.t("danger") if muted else theme.t("text_primary")))
            )
        finally:
            self._updating_master = False

    def _toggle_master_mute(self):
        self._master.set_mute(not self._master.get_mute())
        self._refresh_master()

    def _on_master_slider(self, val: int):
        if self._updating_master:
            return
        self._master.set_volume(val / 100.0)
        if val > 1 and self._master.get_mute():
            self._master.set_mute(False)
        self._master_pct.setText(f"{val}%")

    def refresh_all(self):
        self._refresh_master()
        self._refresh_tab_styles()
        self._rebuild_content()

    def _clear_content(self):
        while self._content_col.count():
            item = self._content_col.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.setParent(None)
                w.deleteLater()

    def _rebuild_content(self):
        self._clear_content()
        if self._active_tab == "mixer":
            sessions = list_app_audio_sessions()
            if not sessions:
                empty = QLabel("Belum ada aplikasi yang memutar suara.")
                empty.setAlignment(Qt.AlignCenter)
                empty.setStyleSheet(f"color: {theme.t('text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; padding: 26px 8px;")
                self._content_col.addWidget(empty)
            else:
                for sess in sessions:
                    self._content_col.addWidget(self._make_mixer_row(sess))
        elif self._active_tab == "output":
            self._populate_device_list(E_RENDER, "headset")
        else:
            self._populate_device_list(E_CAPTURE, "mic")
        self._content_col.addStretch(1)

    def _populate_device_list(self, flow: int, icon_kind: str):
        devices = list_audio_devices(flow)
        if not devices:
            lbl = QLabel("Tidak ada perangkat audio aktif.")
            lbl.setAlignment(Qt.AlignCenter)
            lbl.setStyleSheet(f"color: {theme.t('text_muted')}; font-family: '{theme.FONT_UI}'; font-size: 11.5px; padding: 24px 8px;")
            self._content_col.addWidget(lbl)
            return

        acc = theme.t("accent")
        for dev in devices:
            is_def = dev["is_default"]
            btn = QPushButton()
            btn.setCursor(Qt.PointingHandCursor)
            btn.setMinimumHeight(42)
            btn.setIcon(QIcon(theme.draw_vector_icon(icon_kind, 15, acc if is_def else theme.t("text_secondary"))))
            btn.setIconSize(QSize(16, 16))
            btn.setText(("  [Aktif] " if is_def else "  ") + dev["name"])
            btn.setStyleSheet(
                f"""
                QPushButton {{
                    text-align: left;
                    padding: 8px 11px;
                    background: {theme.accent_rgba(34) if is_def else 'rgba(255,255,255,10)'};
                    border: 1px solid {theme.accent_rgba(165) if is_def else 'rgba(255,255,255,22)'};
                    border-radius: 10px;
                    color: {theme.t('text_primary')};
                    font-family: '{theme.FONT_UI}';
                    font-size: 11.5px;
                    font-weight: {'700' if is_def else '500'};
                }}
                QPushButton:hover {{ background: {theme.accent_rgba(52)}; border-color: {acc}; }}
                """
            )
            btn.clicked.connect(lambda checked=False, did=dev["id"], fl=flow: self._switch_device(did, fl))
            self._content_col.addWidget(btn)

    def _switch_device(self, device_id: str, flow: int):
        set_default_audio_device(device_id)
        if flow == E_RENDER:
            self._master.rebind()
            self._refresh_master()
        self._rebuild_content()

    def _make_mixer_row(self, sess: dict) -> QFrame:
        acc = theme.t("accent")
        card = QFrame()
        card.setStyleSheet(
            f"""
            QFrame {{
                background: rgba(255,255,255,10);
                border: 1px solid {theme.accent_rgba(92) if sess['active'] else 'rgba(255,255,255,20)'};
                border-radius: 10px;
            }}
            """
        )
        row = QHBoxLayout(card)
        row.setContentsMargins(9, 7, 9, 7)
        row.setSpacing(8)

        icon_lbl = QLabel()
        icon_lbl.setFixedSize(22, 22)
        icon_lbl.setStyleSheet("border: none; background: transparent;")
        exe = sess.get("exe_path", "")
        if exe and os.path.isfile(exe):
            icon_lbl.setPixmap(self._icon_provider.icon(QFileInfo(exe)).pixmap(20, 20))
        else:
            icon_lbl.setPixmap(theme.draw_vector_icon("volume", 15, theme.t("text_secondary")))

        mid = QVBoxLayout()
        mid.setSpacing(3)
        top = QHBoxLayout()
        name_lbl = QLabel(sess["name"][:22])
        name_lbl.setStyleSheet(f"border: none; background: transparent; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 600;")
        pct_lbl = QLabel("Mute" if sess["muted"] else f"{sess['volume']}%")
        pct_lbl.setStyleSheet(f"border: none; background: transparent; color: {theme.t('text_secondary')}; font-family: '{theme.FONT_MONO}'; font-size: 10px;")
        top.addWidget(name_lbl)
        top.addStretch(1)
        top.addWidget(pct_lbl)

        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setValue(sess["volume"])
        slider.setStyleSheet(self._slider_css(acc if sess["active"] else theme.t("accent_soft")))
        slider.valueChanged.connect(lambda v, k=sess["key"], pl=pct_lbl: self._change_app_vol(k, v, pl))

        mid.addLayout(top)
        mid.addWidget(slider)

        mute_btn = QPushButton()
        mute_btn.setFixedSize(24, 24)
        mute_btn.setCursor(Qt.PointingHandCursor)
        mute_btn.setIcon(QIcon(theme.draw_vector_icon("mute" if sess["muted"] else "volume", 13, theme.t("danger") if sess["muted"] else theme.t("text_secondary"))))
        mute_btn.setStyleSheet("QPushButton { background: transparent; border: none; border-radius: 6px; } QPushButton:hover { background: rgba(255,255,255,24); }")
        mute_btn.clicked.connect(lambda checked=False, k=sess["key"], m=sess["muted"]: (set_app_session_mute(k, not m), self._rebuild_content()))

        row.addWidget(icon_lbl)
        row.addLayout(mid, 1)
        row.addWidget(mute_btn)
        return card

    def _change_app_vol(self, key: str, val: int, pct_lbl: QLabel):
        set_app_session_volume(key, val)
        pct_lbl.setText(f"{val}%")
