import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import zipfile

from PySide6.QtCore import Qt, QThread, Signal
from PySide6.QtGui import QColor
from PySide6.QtWidgets import (
    QDialog,
    QHBoxLayout,
    QLabel,
    QProgressBar,
    QPushButton,
    QTextEdit,
    QVBoxLayout,
)

import theme
from version import APP_VERSION, GITHUB_REPO
from win32_native import apply_win11_acrylic

_ALLOWED_HOSTS = (
    "https://github.com/",
    "https://api.github.com/",
    "https://objects.githubusercontent.com/",
    "https://codeload.github.com/",
    "https://release-assets.githubusercontent.com/",
)

_ALLOWED_EXTS = {
    ".py",
    ".pyw",
    ".bat",
    ".ico",
    ".svg",
    ".png",
    ".ttf",
    ".txt",
    ".md",
}
_ALLOWED_EXACT = {"LICENSE", "requirements.txt"}
_MAX_ZIP_BYTES = 40 * 1024 * 1024
_NO_WIN = 0x08000000


def parse_version(raw: str):
    cleaned = str(raw or "").strip().lstrip("vV")
    nums = [int(x) for x in re.findall(r"\d+", cleaned)[:4]]
    while len(nums) < 3:
        nums.append(0)
    return tuple(nums)


def is_newer_version(latest: str, current: str = APP_VERSION) -> bool:
    return parse_version(latest) > parse_version(current)


def _find_curl() -> str:
    sys_curl = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "curl.exe")
    if os.path.isfile(sys_curl):
        return sys_curl
    return shutil.which("curl.exe") or shutil.which("curl") or ""


def _curl_fetch_text(url: str, headers=None, timeout: int = 18):
    curl = _find_curl()
    if not curl:
        return False, "curl tidak tersedia"
    cmd = [
        curl,
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        str(timeout),
        "-A",
        f"VesperDesktop/{APP_VERSION}",
    ]
    for k, v in (headers or {}).items():
        cmd.extend(["-H", f"{k}: {v}"])
    cmd.append(url)
    try:
        res = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout + 4,
            creationflags=_NO_WIN,
        )
        if res.returncode == 0 and res.stdout.strip():
            return True, res.stdout
        err = (res.stderr or "").strip().splitlines()[-1:] or ["gagal terhubung"]
        return False, err[0]
    except Exception as exc:
        return False, str(exc)


def _curl_resolve_redirect(url: str, timeout: int = 15) -> str:
    curl = _find_curl()
    if not curl:
        return ""
    cmd = [
        curl,
        "-sSLI",
        "--connect-timeout",
        "10",
        "--max-time",
        str(timeout),
        "-A",
        f"VesperDesktop/{APP_VERSION}",
        "-o",
        os.devnull,
        "-w",
        "%{url_effective}",
        url,
    ]
    try:
        res = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout + 4,
            creationflags=_NO_WIN,
        )
        if res.returncode == 0:
            return res.stdout.strip()
    except Exception:
        pass
    return ""


def _check_via_release_redirect(timeout: int = 12):
    latest_url = f"https://github.com/{GITHUB_REPO}/releases/latest"
    final_url = ""
    try:
        req = urllib.request.Request(
            latest_url,
            headers={"User-Agent": f"VesperDesktop/{APP_VERSION}"},
        )
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            final_url = str(resp.geturl() or "").strip()
    except Exception:
        final_url = _curl_resolve_redirect(latest_url, timeout=timeout + 4)

    m = re.search(r"/releases/tag/([^/?#]+)", final_url)
    if not m:
        return None
    tag = m.group(1).strip()
    latest = tag.lstrip("vV")
    return {
        "ok": True,
        "has_update": is_newer_version(latest, APP_VERSION),
        "current_version": APP_VERSION,
        "latest_version": latest,
        "tag": tag,
        "title": f"Vesper {tag}",
        "notes": "Pembaruan fitur dan perbaikan stabilitas terbaru tersedia di GitHub.",
        "download_url": f"https://github.com/{GITHUB_REPO}/releases/download/{tag}/Vesper-{tag}.zip",
        "html_url": final_url,
    }


def check_for_updates(timeout: int = 12) -> dict:
    url = f"https://api.github.com/repos/{GITHUB_REPO}/releases/latest"
    headers = {
        "User-Agent": f"VesperDesktop/{APP_VERSION}",
        "Accept": "application/vnd.github+json",
    }
    data = None
    last_err = ""
    http_code = None

    try:
        req = urllib.request.Request(url, headers=headers)
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = json.loads(resp.read().decode("utf-8", errors="replace"))
    except urllib.error.HTTPError as exc:
        http_code = exc.code
        last_err = f"HTTP {exc.code}"
    except Exception as exc:
        last_err = str(exc)

    if data is None and http_code != 404:
        ok_curl, body_or_err = _curl_fetch_text(url, headers={"Accept": "application/vnd.github+json"}, timeout=timeout + 6)
        if ok_curl:
            try:
                data = json.loads(body_or_err)
            except ValueError:
                data = None
        elif not last_err:
            last_err = body_or_err

    if data is None:
        fallback = _check_via_release_redirect(timeout=timeout)
        if fallback is not None:
            return fallback
        if http_code == 404:
            return {"ok": False, "error": "Belum ada rilis publik di GitHub."}
        detail = last_err[:110] if last_err else "koneksi terputus"
        return {"ok": False, "error": f"Tidak dapat terhubung ke GitHub ({detail}). Periksa koneksi internet atau antivirus Anda."}

    tag = str(data.get("tag_name") or "").strip()
    if not tag:
        return {"ok": False, "error": "Data versi rilis tidak ditemukan."}

    latest = tag.lstrip("vV")
    download_url = ""
    for asset in data.get("assets") or []:
        name = str(asset.get("name") or "").lower()
        dl = str(asset.get("browser_download_url") or "").strip()
        if name.endswith(".zip") and dl.startswith(_ALLOWED_HOSTS):
            download_url = dl
            break
    if not download_url:
        zb = str(data.get("zipball_url") or "").strip()
        if zb.startswith(_ALLOWED_HOSTS):
            download_url = zb
        else:
            download_url = f"https://github.com/{GITHUB_REPO}/archive/refs/tags/{tag}.zip"

    return {
        "ok": True,
        "has_update": is_newer_version(latest, APP_VERSION),
        "current_version": APP_VERSION,
        "latest_version": latest,
        "tag": tag,
        "title": str(data.get("name") or f"Vesper {tag}"),
        "notes": str(data.get("body") or "Pembaruan fitur dan perbaikan stabilitas.").strip(),
        "download_url": download_url,
        "html_url": str(data.get("html_url") or f"https://github.com/{GITHUB_REPO}/releases"),
    }


def _find_payload_root(extract_dir: str) -> str:
    if os.path.isfile(os.path.join(extract_dir, "vesper.pyw")):
        return extract_dir
    entries = [os.path.join(extract_dir, e) for e in os.listdir(extract_dir)]
    dirs = [e for e in entries if os.path.isdir(e)]
    if len(dirs) == 1 and os.path.isfile(os.path.join(dirs[0], "vesper.pyw")):
        return dirs[0]
    return ""


def _is_updatable_relpath(rel_path: str) -> bool:
    norm = rel_path.replace("\\", "/").lstrip("/")
    if not norm or norm.startswith(".") or "/." in norm:
        return False
    top = norm.split("/", 1)[0].lower()
    if top in ("python", "runtime", "__pycache__", ".git", ".github", "venv", ".venv"):
        return False
    base = os.path.basename(norm)
    if base in _ALLOWED_EXACT:
        return True
    ext = os.path.splitext(base)[1].lower()
    return ext in _ALLOWED_EXTS


def _download_zip_with_fallback(download_url: str, zip_path: str, progress_cb=None):
    try:
        req = urllib.request.Request(
            download_url,
            headers={"User-Agent": f"VesperDesktop/{APP_VERSION}"},
        )
        with urllib.request.urlopen(req, timeout=45) as resp:
            total = int(resp.headers.get("Content-Length") or 0)
            if total > _MAX_ZIP_BYTES:
                return False, "Ukuran paket pembaruan melebihi batas aman."
            written = 0
            with open(zip_path, "wb") as out:
                while True:
                    chunk = resp.read(65536)
                    if not chunk:
                        break
                    written += len(chunk)
                    if written > _MAX_ZIP_BYTES:
                        return False, "Ukuran paket pembaruan melebihi batas aman."
                    out.write(chunk)
                    if progress_cb:
                        pct = int(min(70, (written / total) * 70)) if total > 0 else 40
                        progress_cb(pct, "Mengunduh pembaruan...")
        return True, ""
    except Exception:
        pass

    curl = _find_curl()
    if not curl:
        return False, "Gagal mengunduh paket pembaruan dari GitHub."
    if progress_cb:
        progress_cb(35, "Mengunduh pembaruan lewat koneksi alternatif...")
    cmd = [
        curl,
        "-fsSL",
        "--connect-timeout",
        "15",
        "--max-time",
        "90",
        "-A",
        f"VesperDesktop/{APP_VERSION}",
        "-o",
        zip_path,
        download_url,
    ]
    try:
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=95, creationflags=_NO_WIN)
        if res.returncode != 0 or not os.path.isfile(zip_path):
            return False, "Gagal mengunduh paket pembaruan. Periksa koneksi internet Anda."
        if os.path.getsize(zip_path) > _MAX_ZIP_BYTES:
            return False, "Ukuran paket pembaruan melebihi batas aman."
        if progress_cb:
            progress_cb(70, "Unduhan selesai...")
        return True, ""
    except Exception as exc:
        return False, f"Gagal mengunduh pembaruan: {exc}"


def download_and_apply_update(download_url: str, app_dir: str, progress_cb=None):
    if not str(download_url or "").startswith(_ALLOWED_HOSTS):
        return False, "Alamat unduhan tidak valid."

    app_root = os.path.abspath(app_dir)
    tmp_dir = tempfile.mkdtemp(prefix="vesper_upd_")
    zip_path = os.path.join(tmp_dir, "update.zip")
    extract_dir = os.path.join(tmp_dir, "extracted")
    try:
        ok_dl, err_dl = _download_zip_with_fallback(download_url, zip_path, progress_cb=progress_cb)
        if not ok_dl:
            return False, err_dl

        if progress_cb:
            progress_cb(75, "Memverifikasi paket pembaruan...")

        os.makedirs(extract_dir, exist_ok=True)
        with zipfile.ZipFile(zip_path, "r") as zf:
            for member in zf.infolist():
                target = os.path.abspath(os.path.join(extract_dir, member.filename))
                if os.path.commonpath([extract_dir, target]) != extract_dir:
                    return False, "Paket pembaruan tidak valid (jalur file tidak aman)."
            zf.extractall(extract_dir)

        payload_root = _find_payload_root(extract_dir)
        if not payload_root:
            return False, "File utama Vesper tidak ditemukan di dalam paket pembaruan."

        if progress_cb:
            progress_cb(86, "Menerapkan file pembaruan...")

        copied = 0
        for root, dirs, files in os.walk(payload_root):
            dirs[:] = [d for d in dirs if d.lower() not in (".git", ".github", "__pycache__", "python", "runtime")]
            for fname in files:
                src_file = os.path.join(root, fname)
                rel = os.path.relpath(src_file, payload_root)
                if not _is_updatable_relpath(rel):
                    continue
                dst_file = os.path.join(app_root, rel)
                os.makedirs(os.path.dirname(dst_file), exist_ok=True)
                tmp_dst = dst_file + ".upd_tmp"
                shutil.copy2(src_file, tmp_dst)
                os.replace(tmp_dst, dst_file)
                copied += 1

        if copied == 0:
            return False, "Tidak ada file aplikasi yang berhasil diperbarui."

        if progress_cb:
            progress_cb(100, "Pembaruan selesai. Memulai ulang Vesper...")
        return True, f"Berhasil memperbarui {copied} file."
    except Exception as exc:
        return False, f"Gagal memasang pembaruan: {exc}"
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


def relaunch_vesper(app_dir: str):
    entry = os.path.join(os.path.abspath(app_dir), "vesper.pyw")
    py_exe = sys.executable
    pyw_candidate = os.path.join(os.path.dirname(py_exe), "pythonw.exe")
    runner = pyw_candidate if os.path.isfile(pyw_candidate) else py_exe
    flags = 0x00000008 | 0x00000200
    subprocess.Popen([runner, entry], cwd=os.path.abspath(app_dir), creationflags=flags)


class UpdateCheckThread(QThread):
    finished_check = Signal(dict)

    def __init__(self, parent=None):
        super().__init__(parent)

    def run(self):
        self.finished_check.emit(check_for_updates())


class UpdateApplyThread(QThread):
    progress = Signal(int, str)
    finished_apply = Signal(bool, str)

    def __init__(self, download_url: str, app_dir: str, parent=None):
        super().__init__(parent)
        self._url = download_url
        self._dir = app_dir

    def run(self):
        ok, msg = download_and_apply_update(
            self._url,
            self._dir,
            progress_cb=lambda p, txt: self.progress.emit(p, txt),
        )
        self.finished_apply.emit(ok, msg)


class UpdateDialog(QDialog):
    def __init__(self, info: dict, app_dir: str, on_restart_ready, parent=None):
        super().__init__(parent)
        self._info = info
        self._app_dir = app_dir
        self._on_restart_ready = on_restart_ready
        self._worker = None

        accent = theme.t("accent")
        accent_col = QColor(accent)
        lum = 0.299 * accent_col.red() + 0.587 * accent_col.green() + 0.114 * accent_col.blue()
        accent_on = "#07090B" if lum > 148 else "#FFFFFF"

        self.setWindowTitle("Pembaruan Vesper Tersedia")
        self.setWindowIcon(theme.make_vesper_icon(32))
        self.setFixedWidth(440)
        self.setStyleSheet(
            f"QDialog {{ background-color: #0E131B; color: {theme.t('text_primary')}; font-family: '{theme.FONT_UI}'; }}"
        )

        root = QVBoxLayout(self)
        root.setContentsMargins(22, 20, 22, 20)
        root.setSpacing(12)

        hdr = QHBoxLayout()
        hdr.setSpacing(12)
        ico = QLabel()
        ico.setPixmap(theme.make_vesper_pixmap(40))
        ico.setFixedSize(40, 40)
        hdr.addWidget(ico, 0, Qt.AlignTop)

        hcol = QVBoxLayout()
        hcol.setSpacing(2)
        title = QLabel(f"Vesper v{info['latest_version']} Tersedia")
        title.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_primary')}; font-size: 15px; font-weight: 700;")
        sub = QLabel(f"Versi terpasang saat ini: v{info['current_version']}  ->  Terbaru: v{info['latest_version']}")
        sub.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        hcol.addWidget(title)
        hcol.addWidget(sub)
        hdr.addLayout(hcol, 1)
        root.addLayout(hdr)

        notes = QTextEdit()
        notes.setReadOnly(True)
        notes.setPlainText(info.get("notes") or "Pembaruan fitur dan perbaikan stabilitas.")
        notes.setFixedHeight(124)
        notes.setStyleSheet(
            f"QTextEdit {{ background: rgba(255,255,255,7); border: 1px solid rgba(255,255,255,18); "
            f"border-radius: 10px; padding: 10px; color: {theme.t('text_primary')}; font-size: 11.5px; }}"
        )
        root.addWidget(notes)

        self._status = QLabel("Pengaturan widget, tema, dan runtime Python Anda tetap aman.")
        self._status.setWordWrap(True)
        self._status.setStyleSheet(f"background: transparent; border: none; color: {theme.t('text_secondary')}; font-size: 11px;")
        root.addWidget(self._status)

        self._bar = QProgressBar()
        self._bar.setRange(0, 100)
        self._bar.setValue(0)
        self._bar.setTextVisible(False)
        self._bar.setFixedHeight(6)
        self._bar.hide()
        self._bar.setStyleSheet(
            f"QProgressBar {{ background: rgba(255,255,255,16); border: none; border-radius: 3px; }}"
            f"QProgressBar::chunk {{ background: {accent}; border-radius: 3px; }}"
        )
        root.addWidget(self._bar)

        row = QHBoxLayout()
        row.setSpacing(8)
        row.addStretch(1)
        self._btn_later = QPushButton("Nanti Saja")
        self._btn_later.setCursor(Qt.PointingHandCursor)
        self._btn_later.setStyleSheet(
            f"QPushButton {{ background: rgba(255,255,255,11); color: {theme.t('text_primary')}; "
            "border: 1px solid rgba(255,255,255,24); border-radius: 8px; padding: 8px 14px; font-size: 11.5px; }"
            "QPushButton:hover { background: rgba(255,255,255,20); }"
        )
        self._btn_later.clicked.connect(self.reject)

        self._btn_update = QPushButton("Perbarui Sekarang")
        self._btn_update.setCursor(Qt.PointingHandCursor)
        self._btn_update.setStyleSheet(
            f"QPushButton {{ background: {accent}; color: {accent_on}; border: none; "
            "border-radius: 8px; padding: 8px 16px; font-size: 11.5px; font-weight: 700; }"
            f"QPushButton:hover {{ background: {accent_col.lighter(110).name()}; }}"
            "QPushButton:disabled { background: rgba(255,255,255,20); color: rgba(255,255,255,95); }"
        )
        self._btn_update.clicked.connect(self._start_update)

        row.addWidget(self._btn_later)
        row.addWidget(self._btn_update)
        root.addLayout(row)

    def showEvent(self, event):
        super().showEvent(event)
        apply_win11_acrylic(int(self.winId()))

    def _start_update(self):
        self._btn_update.setEnabled(False)
        self._btn_later.setEnabled(False)
        self._bar.show()
        self._bar.setValue(10)
        self._status.setText("Menghubungi GitHub untuk mengunduh pembaruan...")

        self._worker = UpdateApplyThread(self._info["download_url"], self._app_dir, self)
        self._worker.progress.connect(self._on_progress)
        self._worker.finished_apply.connect(self._on_finished)
        self._worker.start()

    def _on_progress(self, pct: int, text: str):
        self._bar.setValue(pct)
        self._status.setText(text)

    def _on_finished(self, ok: bool, msg: str):
        if ok:
            self._status.setText(msg)
            self.accept()
            if self._on_restart_ready:
                self._on_restart_ready()
            return
        self._status.setText(msg)
        self._btn_update.setEnabled(True)
        self._btn_later.setEnabled(True)
