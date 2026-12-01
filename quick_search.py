import ast
import operator
import os
import subprocess
from PySide6.QtCore import QEasingCurve, QFileInfo, QPropertyAnimation, QRect, QSize, Qt, QTimer, QUrl
from PySide6.QtGui import QDesktopServices, QIcon
from PySide6.QtWidgets import (
    QApplication,
    QFileIconProvider,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QPlainTextEdit,
    QPushButton,
    QVBoxLayout,
    QWidget,
)
from security_policy import is_safe_aumid, is_safe_local_executable, is_safe_web_url
from settings_store import save_settings
import theme
from win32_native import extract_uwp_icon_pixmap, hide_from_alt_tab, open_web_url, scan_all_installed_apps

_BIN_OPS = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: operator.truediv,
    ast.FloorDiv: operator.floordiv,
    ast.Mod: operator.mod,
    ast.Pow: operator.pow,
}
_UNARY_OPS = {
    ast.UAdd: operator.pos,
    ast.USub: operator.neg,
}


def safe_eval_math(expr: str):
    raw = (expr or "").strip().replace(",", ".")
    if not raw or len(raw) > 64:
        return None
    if not any(ch in raw for ch in "+-*/%()"):
        return None
    if any(ch not in "0123456789.+-*/%() " for ch in raw):
        return None
    try:
        tree = ast.parse(raw, mode="eval")
    except SyntaxError:
        return None

    def _eval(node, depth=0):
        if depth > 14:
            raise ValueError("deep")
        if isinstance(node, ast.Expression):
            return _eval(node.body, depth + 1)
        if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):
            return float(node.value)
        if isinstance(node, ast.UnaryOp) and type(node.op) in _UNARY_OPS:
            return _UNARY_OPS[type(node.op)](_eval(node.operand, depth + 1))
        if isinstance(node, ast.BinOp) and type(node.op) in _BIN_OPS:
            left = _eval(node.left, depth + 1)
            right = _eval(node.right, depth + 1)
            if isinstance(node.op, ast.Pow) and abs(right) > 50:
                raise ValueError("pow")
            if isinstance(node.op, (ast.Div, ast.FloorDiv, ast.Mod)) and right == 0:
                raise ValueError("zero")
            return _BIN_OPS[type(node.op)](left, right)
        raise ValueError("unsupported")

    try:
        val = _eval(tree)
        if abs(val) > 1e15:
            return None
        if float(val).is_integer():
            return f"{int(val):,}"
        return f"{val:,.4f}".rstrip("0").rstrip(".")
    except Exception:
        return None


def animate_slide_up(widget: QWidget, target_x: int, target_y: int):
    start_rect = QRect(target_x, target_y + 18, widget.width(), widget.height())
    end_rect = QRect(target_x, target_y, widget.width(), widget.height())
    widget.setGeometry(start_rect)
    widget.show()
    widget.activateWindow()
    anim = QPropertyAnimation(widget, b"geometry", widget)
    anim.setDuration(190)
    anim.setEasingCurve(QEasingCurve.OutCubic)
    anim.setStartValue(start_rect)
    anim.setEndValue(end_rect)
    widget._slide_anim = anim
    anim.start()


class QuickNotesPopover(QWidget):
    def __init__(self, settings: dict):
        super().__init__(None)
        self._settings = settings
        self._save_timer = QTimer(self)
        self._save_timer.setSingleShot(True)
        self._save_timer.setInterval(450)
        self._save_timer.timeout.connect(self._persist)

        self.setWindowTitle("Vesper Quick Notes")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setFixedSize(336, 310)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self._shell = theme.LiquidGlassFrame(self, alpha_offset=12)
        outer.addWidget(self._shell)

        col = QVBoxLayout(self._shell)
        col.setContentsMargins(14, 12, 14, 12)
        col.setSpacing(8)

        head = QHBoxLayout()
        self._icon = QLabel()
        self._title = QLabel("Quick Notes")
        self._saved_lbl = QLabel("Tersimpan")
        self._close_btn = QPushButton()
        self._close_btn.setFixedSize(24, 24)
        self._close_btn.setCursor(Qt.PointingHandCursor)
        self._close_btn.clicked.connect(self.hide)
        head.addWidget(self._icon)
        head.addWidget(self._title, 1)
        head.addWidget(self._saved_lbl)
        head.addWidget(self._close_btn)
        col.addLayout(head)

        self._editor = QPlainTextEdit(str(settings.get("quick_notes_text", "")))
        self._editor.setPlaceholderText("Tulis catatan cepat, link, atau ide di sini... (tersimpan otomatis)")
        self._editor.textChanged.connect(self._on_changed)
        col.addWidget(self._editor, 1)

        foot = QHBoxLayout()
        self._copy_btn = QPushButton("Salin Semua")
        self._copy_btn.setCursor(Qt.PointingHandCursor)
        self._copy_btn.clicked.connect(self._copy_all)
        self._clear_btn = QPushButton("Bersihkan")
        self._clear_btn.setCursor(Qt.PointingHandCursor)
        self._clear_btn.clicked.connect(self._editor.clear)
        foot.addWidget(self._copy_btn)
        foot.addStretch(1)
        foot.addWidget(self._clear_btn)
        col.addLayout(foot)

        self.apply_theme()

    def apply_theme(self):
        acc = theme.t("accent")
        acc_on = theme.t("accent_on")
        self._shell.update()
        self._icon.setPixmap(theme.draw_vector_icon("notes", 15, acc))
        self._title.setStyleSheet(f"color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 13px; font-weight: 700;")
        self._saved_lbl.setStyleSheet(f"color: {theme.t('text_muted')}; font-family: '{theme.FONT_MONO}'; font-size: 9.5px;")
        self._close_btn.setIcon(QIcon(theme.draw_vector_icon("close", 11, theme.t("text_secondary"))))
        self._close_btn.setStyleSheet("QPushButton { background: rgba(255,255,255,14); border: none; border-radius: 12px; } QPushButton:hover { background: rgba(255,255,255,30); }")
        self._editor.setStyleSheet(
            f"QPlainTextEdit {{ background: rgba(255,255,255,10); color: {theme.t('text_primary')}; "
            f"border: 1px solid rgba(255,255,255,24); border-radius: 11px; padding: 9px; "
            f"font-family: '{theme.FONT_UI}'; font-size: 12px; }} "
            f"QPlainTextEdit:focus {{ border-color: {acc}; }}"
        )
        self._copy_btn.setStyleSheet(
            f"QPushButton {{ background: {acc}; color: {acc_on}; border: none; border-radius: 8px; padding: 6px 11px; font-family: '{theme.FONT_UI}'; font-size: 11px; font-weight: 700; }} "
            f"QPushButton:hover {{ background: {theme.t('accent_soft')}; }}"
        )
        self._clear_btn.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,14); color: {theme.t('text_secondary')}; border: 1px solid rgba(255,255,255,22); border-radius: 8px; padding: 6px 11px; font-family: '{theme.FONT_UI}'; font-size: 11px; }} "
            f"QPushButton:hover {{ background: rgba(255,255,255,28); color: {theme.t('text_primary')}; }}"
        )

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow():
            self._persist()
            self.hide()

    def _on_changed(self):
        self._saved_lbl.setText("Menyimpan...")
        self._save_timer.start()

    def _persist(self):
        self._settings["quick_notes_text"] = self._editor.toPlainText()[:8000]
        save_settings(self._settings)
        self._saved_lbl.setText("Tersimpan")

    def _copy_all(self):
        txt = self._editor.toPlainText().strip()
        if txt:
            QApplication.clipboard().setText(txt)
            self._saved_lbl.setText("Disalin!")

    def popup_above_taskbar(self):
        screen = QApplication.primaryScreen()
        if screen:
            full = screen.geometry()
            x = full.x() + full.width() - self.width() - 96
            y = full.y() + full.height() - self.height() - 72
            animate_slide_up(self, max(full.x() + 12, x), max(full.y() + 12, y))
        else:
            self.show()
            self.activateWindow()
        self._editor.setFocus()


class QuickSearchWindow(QWidget):
    def __init__(self, settings: dict):
        super().__init__(None)
        self._settings = settings
        self._icon_provider = QFileIconProvider()
        self._apps_cache = []
        self._visible_rows = []

        self.setWindowTitle("Vesper Quick Search")
        self.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setFixedWidth(540)

        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        self._shell = theme.LiquidGlassFrame(self, alpha_offset=16)
        outer.addWidget(self._shell)

        col = QVBoxLayout(self._shell)
        col.setContentsMargins(14, 12, 14, 12)
        col.setSpacing(8)

        bar = QHBoxLayout()
        bar.setContentsMargins(0, 0, 0, 0)
        bar.setSpacing(10)
        self._s_icon = QLabel()
        self._s_icon.setFixedSize(20, 20)
        self._s_icon.setAlignment(Qt.AlignCenter)
        self._input = QLineEdit()
        self._input.setFixedHeight(34)
        self._input.setPlaceholderText("Cari aplikasi, hitung (mis. 25000*4), atau ketik link web...  [Esc tutup]")
        self._input.textChanged.connect(self._update_results)
        self._input.returnPressed.connect(self._execute_current)
        self._hint = QLabel("Alt+Space")
        self._hint.setFixedHeight(24)
        self._hint.setAlignment(Qt.AlignCenter)
        bar.addWidget(self._s_icon, 0, Qt.AlignVCenter)
        bar.addWidget(self._input, 1)
        bar.addWidget(self._hint, 0, Qt.AlignVCenter)
        col.addLayout(bar)

        self._list = QListWidget()
        self._list.setIconSize(QSize(24, 24))
        self._list.setUniformItemSizes(True)
        self._list.setSpacing(2)
        self._list.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._list.itemDoubleClicked.connect(self._execute_current)
        self._list.hide()
        col.addWidget(self._list)

        self.setFixedHeight(58)
        self.apply_theme()

    def set_apps_cache(self, apps):
        self._apps_cache = list(apps or [])

    def apply_theme(self):
        acc = theme.t("accent")
        self._shell.update()
        self._s_icon.setPixmap(theme.draw_vector_icon("search", 18, acc))
        self._input.setStyleSheet(
            f"QLineEdit {{ background: transparent; border: none; color: {theme.t('text_primary')}; "
            f"font-family: '{theme.FONT_UI}'; font-size: 14.5px; font-weight: 500; padding: 2px 0; }}"
        )
        self._hint.setStyleSheet(
            f"color: {theme.t('text_muted')}; background: rgba(255,255,255,12); border: 1px solid rgba(255,255,255,22); "
            f"border-radius: 6px; padding: 0 8px; font-family: '{theme.FONT_MONO}'; font-size: 9.5px;"
        )
        self._list.setStyleSheet(
            f"QListWidget {{ background: rgba(255,255,255,6); border: 1px solid rgba(255,255,255,20); border-radius: 11px; "
            f"padding: 6px; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; font-size: 12.5px; outline: none; }} "
            f"QListWidget::item {{ padding: 4px 10px; border-radius: 8px; }} "
            f"QListWidget::item:hover {{ background: rgba(255,255,255,16); }} "
            f"QListWidget::item:selected {{ background: {theme.accent_rgba(68)}; color: #FFFFFF; }} "
            f"QScrollBar:vertical {{ background: transparent; width: 6px; margin: 4px 1px; }} "
            f"QScrollBar::handle:vertical {{ background: rgba(255,255,255,44); border-radius: 3px; min-height: 24px; }} "
            f"QScrollBar::handle:vertical:hover {{ background: {acc}; }} "
            f"QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical, QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {{ background: transparent; height: 0px; }}"
        )

    def showEvent(self, event):
        super().showEvent(event)
        hide_from_alt_tab(int(self.winId()))

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == event.Type.ActivationChange and not self.isActiveWindow():
            self.hide()

    def keyPressEvent(self, event):
        if event.key() == Qt.Key_Escape:
            self.hide()
            return
        if event.key() in (Qt.Key_Down, Qt.Key_Up) and self._list.isVisible():
            row = self._list.currentRow()
            nxt = (row + (1 if event.key() == Qt.Key_Down else -1)) % max(1, self._list.count())
            self._list.setCurrentRow(nxt)
            return
        super().keyPressEvent(event)

    def toggle_center(self, initial_query: str = ""):
        q = (initial_query or "").strip()
        if self.isVisible() and not q:
            self.hide()
            return
        if not self._apps_cache:
            self._apps_cache = scan_all_installed_apps()
        self._input.blockSignals(True)
        self._input.setText(q)
        self._input.blockSignals(False)
        self._list.clear()
        self._list.hide()
        self.setFixedHeight(58)
        screen = QApplication.primaryScreen()
        if screen:
            avail = screen.availableGeometry()
            x = avail.x() + (avail.width() - self.width()) // 2
            y = avail.y() + int(avail.height() * 0.24)
            animate_slide_up(self, x, y)
        else:
            self.show()
            self.activateWindow()
        self._input.setFocus()
        if q:
            self._input.setCursorPosition(len(q))
            self._update_results(q)

    def _add_result_item(self, icon: QIcon, text: str):
        it = QListWidgetItem(icon, text)
        it.setSizeHint(QSize(0, 42))
        self._list.addItem(it)

    def _update_results(self, text: str):
        anim = getattr(self, "_slide_anim", None)
        if anim is not None:
            anim.stop()
        q = (text or "").strip()
        self._list.clear()
        self._visible_rows = []

        if not q:
            self._list.hide()
            self.setFixedHeight(58)
            return

        math_res = safe_eval_math(q)
        if math_res is not None:
            self._visible_rows.append({"kind": "math", "value": math_res})
            self._add_result_item(QIcon(theme.draw_vector_icon("copy", 16, theme.t("accent"))), f"= {math_res}   (Enter untuk salin)")

        low = q.lower()
        for app in self._settings.get("dock_apps", []):
            if app.get("url") and low in app.get("name", "").lower():
                self._visible_rows.append({"kind": "url", "url": app["url"], "name": app["name"]})
                self._add_result_item(QIcon(theme.draw_vector_icon("globe", 16, theme.t("accent"))), f"{app['name']}   [{app['url']}]")

        matched = 0
        for item in self._apps_cache:
            if low in item["name"].lower():
                self._visible_rows.append({"kind": "app", "item": item})
                if item.get("type") == "uwp":
                    pix = extract_uwp_icon_pixmap(item.get("aumid", ""), 48)
                    icon = QIcon(pix) if pix is not None else QIcon(theme.draw_vector_icon("external", 16, theme.t("accent")))
                    label = f"{item['name']}  [Store]"
                else:
                    icon = self._icon_provider.icon(QFileInfo(item["path"]))
                    label = item["name"]
                self._add_result_item(icon, label)
                matched += 1
                if matched >= 7:
                    break

        ok_u, safe_u = is_safe_web_url(q)
        if ok_u and "." in q:
            self._visible_rows.append({"kind": "url", "url": safe_u, "name": safe_u})
            self._add_result_item(QIcon(theme.draw_vector_icon("globe", 16, theme.t("accent"))), f"Buka link: {safe_u}")

        if self._visible_rows:
            vis_rows = min(6, len(self._visible_rows))
            list_h = vis_rows * 46 + 16
            self._list.setFixedHeight(list_h)
            self._list.show()
            self._list.setCurrentRow(0)
            self.setFixedHeight(58 + 8 + list_h)
        else:
            self._list.hide()
            self.setFixedHeight(58)

    def _execute_current(self):
        row = self._list.currentRow()
        if row < 0 or row >= len(self._visible_rows):
            return
        entry = self._visible_rows[row]
        kind = entry["kind"]
        if kind == "math":
            QApplication.clipboard().setText(entry["value"].replace(",", ""))
            self.hide()
            return
        if kind == "url":
            open_web_url(entry["url"], self._settings)
            self.hide()
            return
        if kind == "app":
            item = entry["item"]
            aumid = item.get("aumid", "")
            if aumid and is_safe_aumid(aumid):
                exp = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "explorer.exe")
                subprocess.Popen([exp, f"shell:AppsFolder\\{aumid}"], shell=False)
            else:
                ok, safe_exe = is_safe_local_executable(item.get("path", ""))
                if ok:
                    subprocess.Popen([safe_exe], shell=False, cwd=os.path.dirname(safe_exe))
            self.hide()
