from datetime import datetime
import os
import uuid
from PySide6.QtCore import QMimeData, QUrl
from PySide6.QtGui import QPixmap
from PySide6.QtWidgets import QApplication
from settings_store import CLIP_CACHE_DIR, save_settings

MAX_CLIP_ITEMS = 10
IMAGE_EXTS = {".png", ".jpg", ".jpeg", ".bmp", ".gif", ".webp"}


class ClipboardShelf:
    def __init__(self, settings: dict):
        self._settings = settings
        self._listeners = []

    def subscribe(self, fn):
        if fn not in self._listeners:
            self._listeners.append(fn)

    def _notify(self):
        for fn in list(self._listeners):
            try:
                fn()
            except Exception:
                pass

    def items(self):
        raw = self._settings.setdefault("clipboard_items", [])
        valid = []
        changed = False
        for it in raw:
            kind = it.get("kind", "")
            content = it.get("content", "")
            if kind in ("file", "image") and not os.path.exists(content):
                changed = True
                continue
            valid.append(it)
        if changed:
            self._settings["clipboard_items"] = valid
            save_settings(self._settings)
        return valid

    def _trim(self):
        arr = self._settings.setdefault("clipboard_items", [])
        while len(arr) > MAX_CLIP_ITEMS:
            unpinned_idx = next((i for i in range(len(arr) - 1, -1, -1) if not arr[i].get("pinned")), None)
            idx = unpinned_idx if unpinned_idx is not None else len(arr) - 1
            removed = arr.pop(idx)
            if removed.get("kind") == "image":
                self._remove_cached_image(removed.get("content", ""))

    @staticmethod
    def _remove_cached_image(path: str):
        try:
            if path and os.path.normcase(os.path.dirname(os.path.abspath(path))) == os.path.normcase(os.path.abspath(CLIP_CACHE_DIR)):
                if os.path.isfile(path):
                    os.remove(path)
        except OSError:
            pass

    def add_file(self, full_path: str) -> bool:
        full = os.path.abspath(full_path)
        if full.startswith("\\\\") or not os.path.exists(full):
            return False
        arr = self._settings.setdefault("clipboard_items", [])
        for existing in arr:
            if existing.get("kind") == "file" and os.path.normcase(existing.get("content", "")) == os.path.normcase(full):
                arr.remove(existing)
                arr.insert(0, existing)
                save_settings(self._settings)
                self._notify()
                return True

        label = os.path.basename(full) or full
        arr.insert(0, {
            "id": uuid.uuid4().hex[:12],
            "kind": "file",
            "label": label[:80],
            "content": full,
            "pinned": False,
            "ts": datetime.now().strftime("%H:%M"),
        })
        self._trim()
        save_settings(self._settings)
        self._notify()
        return True

    def add_text(self, text: str) -> bool:
        clean = (text or "").strip()
        if not clean:
            return False
        arr = self._settings.setdefault("clipboard_items", [])
        for existing in arr:
            if existing.get("kind") == "text" and existing.get("content") == clean[:2000]:
                arr.remove(existing)
                arr.insert(0, existing)
                save_settings(self._settings)
                self._notify()
                return True

        one_line = " ".join(clean.splitlines())
        label = one_line[:52] + ("..." if len(one_line) > 52 else "")
        arr.insert(0, {
            "id": uuid.uuid4().hex[:12],
            "kind": "text",
            "label": label,
            "content": clean[:2000],
            "pinned": False,
            "ts": datetime.now().strftime("%H:%M"),
        })
        self._trim()
        save_settings(self._settings)
        self._notify()
        return True

    def capture_from_system_clipboard(self) -> str:
        cb = QApplication.clipboard()
        mime = cb.mimeData()
        if mime is None:
            return ""
        if mime.hasUrls():
            added = 0
            for url in mime.urls()[:5]:
                if url.isLocalFile() and self.add_file(url.toLocalFile()):
                    added += 1
            if added:
                return f"{added} file disimpan ke Clipboard Shelf"
        if mime.hasImage():
            pix = cb.pixmap()
            if not pix.isNull():
                os.makedirs(CLIP_CACHE_DIR, exist_ok=True)
                cid = uuid.uuid4().hex[:12]
                out_path = os.path.join(CLIP_CACHE_DIR, f"clip_{cid}.png")
                if pix.save(out_path, "PNG"):
                    arr = self._settings.setdefault("clipboard_items", [])
                    arr.insert(0, {
                        "id": cid,
                        "kind": "image",
                        "label": f"Gambar {pix.width()}x{pix.height()}",
                        "content": out_path,
                        "pinned": False,
                        "ts": datetime.now().strftime("%H:%M"),
                    })
                    self._trim()
                    save_settings(self._settings)
                    self._notify()
                    return "Gambar dari clipboard disimpan"
        if mime.hasText():
            txt = mime.text().strip()
            if txt and self.add_text(txt):
                return "Teks dari clipboard disimpan"
        return ""

    def copy_item_to_clipboard(self, item: dict) -> str:
        cb = QApplication.clipboard()
        kind = item.get("kind", "")
        content = item.get("content", "")
        if kind == "text":
            cb.setText(content)
            return "Teks disalin ke clipboard"
        if kind == "image" and os.path.isfile(content):
            pix = QPixmap(content)
            if not pix.isNull():
                cb.setPixmap(pix)
                return "Gambar disalin ke clipboard"
        if kind == "file" and os.path.exists(content):
            mime = QMimeData()
            mime.setUrls([QUrl.fromLocalFile(content)])
            mime.setText(content)
            cb.setMimeData(mime)
            return f"Siap tempel (Ctrl+V): {item.get('label', '')}"
        return ""

    def toggle_pin(self, item_id: str):
        for it in self._settings.get("clipboard_items", []):
            if it.get("id") == item_id:
                it["pinned"] = not it.get("pinned", False)
                save_settings(self._settings)
                self._notify()
                return

    def remove_item(self, item_id: str):
        arr = self._settings.get("clipboard_items", [])
        for it in list(arr):
            if it.get("id") == item_id:
                arr.remove(it)
                if it.get("kind") == "image":
                    self._remove_cached_image(it.get("content", ""))
                save_settings(self._settings)
                self._notify()
                return

    def clear_unpinned(self):
        arr = self._settings.get("clipboard_items", [])
        kept = []
        for it in arr:
            if it.get("pinned"):
                kept.append(it)
            elif it.get("kind") == "image":
                self._remove_cached_image(it.get("content", ""))
        self._settings["clipboard_items"] = kept
        save_settings(self._settings)
        self._notify()
