import atexit
import ctypes
from ctypes import wintypes
import getpass
import glob
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import winreg

from settings_store import ICON_CACHE_DIR

LOAD_LIBRARY_SEARCH_SYSTEM32 = 0x00000800

user32 = ctypes.WinDLL("user32.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
kernel32 = ctypes.WinDLL("kernel32.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
dwmapi = ctypes.WinDLL("dwmapi.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
shell32 = ctypes.WinDLL("shell32.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
ole32 = ctypes.WinDLL("ole32.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
gdi32 = ctypes.WinDLL("gdi32.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
pdh = ctypes.WinDLL("pdh.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)
iphlpapi = ctypes.WinDLL("iphlpapi.dll", use_last_error=True, winmode=LOAD_LIBRARY_SEARCH_SYSTEM32)

GWL_STYLE = -16
GWL_EXSTYLE = -20
WS_CAPTION = 0x00C00000
WS_THICKFRAME = 0x00040000
WS_EX_TOOLWINDOW = 0x00000080
WS_EX_APPWINDOW = 0x00040000
WS_EX_NOACTIVATE = 0x08000000
GA_ROOTOWNER = 3

DWMWA_EXTENDED_FRAME_BOUNDS = 9
DWMWA_CLOAKED = 14
DWMWA_USE_IMMERSIVE_DARK_MODE = 20
DWMWA_WINDOW_CORNER_PREFERENCE = 33
DWMWA_SYSTEMBACKDROP_TYPE = 38
DWMWCP_ROUND = 2
DWMSBT_TRANSIENTWINDOW = 3

WM_CLOSE = 0x0010
WM_APPCOMMAND = 0x0319
APPCOMMAND_MEDIA_NEXTTRACK = 11
APPCOMMAND_MEDIA_PREVIOUSTRACK = 12
APPCOMMAND_MEDIA_PLAY_PAUSE = 14
APPCOMMAND_MEDIA_FAST_FORWARD = 49
APPCOMMAND_MEDIA_REWIND = 50
SW_HIDE = 0
SW_MINIMIZE = 6
SW_RESTORE = 9
SW_SHOW = 5
GW_OWNER = 4
HWND_TOPMOST = -1
SWP_NOSIZE = 0x0001
SWP_NOMOVE = 0x0002
SWP_NOZORDER = 0x0004
SWP_NOACTIVATE = 0x0010
SWP_FRAMECHANGED = 0x0020
CREATE_NO_WINDOW = 0x08000000
TH32CS_SNAPPROCESS = 0x00000002
ERROR_ALREADY_EXISTS = 183


class FILETIME(ctypes.Structure):
    _fields_ = [("dwLowDateTime", wintypes.DWORD), ("dwHighDateTime", wintypes.DWORD)]

    def to_int(self) -> int:
        return (self.dwHighDateTime << 32) | self.dwLowDateTime


class MEMORYSTATUSEX(ctypes.Structure):
    _fields_ = [
        ("dwLength", wintypes.DWORD),
        ("dwMemoryLoad", wintypes.DWORD),
        ("ullTotalPhys", ctypes.c_uint64),
        ("ullAvailPhys", ctypes.c_uint64),
        ("ullTotalPageFile", ctypes.c_uint64),
        ("ullAvailPageFile", ctypes.c_uint64),
        ("ullTotalVirtual", ctypes.c_uint64),
        ("ullAvailVirtual", ctypes.c_uint64),
        ("ullAvailExtendedVirtual", ctypes.c_uint64),
    ]


class SYSTEM_POWER_STATUS(ctypes.Structure):
    _fields_ = [
        ("ACLineStatus", ctypes.c_ubyte),
        ("BatteryFlag", ctypes.c_ubyte),
        ("BatteryLifePercent", ctypes.c_ubyte),
        ("SystemStatusFlag", ctypes.c_ubyte),
        ("BatteryLifeTime", wintypes.DWORD),
        ("BatteryFullLifeTime", wintypes.DWORD),
    ]


class SYSTEM_BATTERY_STATE(ctypes.Structure):
    _fields_ = [
        ("AcOnLine", ctypes.c_ubyte),
        ("BatteryPresent", ctypes.c_ubyte),
        ("Charging", ctypes.c_ubyte),
        ("Discharging", ctypes.c_ubyte),
        ("Spare1", ctypes.c_ubyte * 3),
        ("Tag", ctypes.c_ubyte),
        ("MaxCapacity", wintypes.DWORD),
        ("RemainingCapacity", wintypes.DWORD),
        ("Rate", ctypes.c_long),
        ("EstimatedTime", wintypes.DWORD),
        ("DefaultAlert1", wintypes.DWORD),
        ("DefaultAlert2", wintypes.DWORD),
    ]


class PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [
        ("dwSize", wintypes.DWORD),
        ("cntUsage", wintypes.DWORD),
        ("th32ProcessID", wintypes.DWORD),
        ("th32DefaultHeapID", ctypes.POINTER(ctypes.c_ulong)),
        ("th32ModuleID", wintypes.DWORD),
        ("cntThreads", wintypes.DWORD),
        ("th32ParentProcessID", wintypes.DWORD),
        ("pcPriClassBase", wintypes.LONG),
        ("dwFlags", wintypes.DWORD),
        ("szExeFile", wintypes.WCHAR * 260),
    ]


class BITMAP(ctypes.Structure):
    _fields_ = [
        ("bmType", ctypes.c_long),
        ("bmWidth", ctypes.c_long),
        ("bmHeight", ctypes.c_long),
        ("bmWidthBytes", ctypes.c_long),
        ("bmPlanes", wintypes.WORD),
        ("bmBitsPixel", wintypes.WORD),
        ("bmBits", ctypes.c_void_p),
    ]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wintypes.DWORD),
        ("biWidth", ctypes.c_long),
        ("biHeight", ctypes.c_long),
        ("biPlanes", wintypes.WORD),
        ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD),
        ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", ctypes.c_long),
        ("biYPelsPerMeter", ctypes.c_long),
        ("biClrUsed", wintypes.DWORD),
        ("biClrImportant", wintypes.DWORD),
    ]


class GUID(ctypes.Structure):
    _fields_ = [
        ("Data1", wintypes.DWORD),
        ("Data2", wintypes.WORD),
        ("Data3", wintypes.WORD),
        ("Data4", ctypes.c_ubyte * 8),
    ]


def _make_guid(d1, d2, d3, d4_bytes):
    return GUID(d1, d2, d3, (ctypes.c_ubyte * 8)(*d4_bytes))


CLSID_MMDeviceEnumerator = _make_guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E])
IID_IMMDeviceEnumerator = _make_guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6])
IID_IAudioEndpointVolume = _make_guid(0x5CDF2C82, 0x841E, 0x4546, [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A])
IID_IAudioMeterInformation = _make_guid(0xC02216F6, 0x8C67, 0x4B5B, [0x9D, 0x00, 0xD0, 0x08, 0xE7, 0x3E, 0x00, 0x64])
CLSID_ShellLink = _make_guid(0x00021401, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46])
IID_IShellLinkW = _make_guid(0x000214F9, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46])
IID_IPersistFile = _make_guid(0x0000010B, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46])
IID_IShellItemImageFactory = _make_guid(0xBCC18B79, 0xBA16, 0x442F, [0x80, 0xC4, 0x8A, 0x59, 0xC3, 0x0C, 0x46, 0x3B])
GUID_NULL = _make_guid(0, 0, 0, [0] * 8)

kernel32.CreateMutexW.argtypes = [ctypes.c_void_p, wintypes.BOOL, wintypes.LPCWSTR]
kernel32.CreateMutexW.restype = wintypes.HANDLE
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
kernel32.CloseHandle.restype = wintypes.BOOL
kernel32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
kernel32.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]
kernel32.Process32FirstW.restype = wintypes.BOOL
kernel32.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]
kernel32.Process32NextW.restype = wintypes.BOOL
kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL

user32.GetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetWindowLongW.restype = wintypes.LONG
user32.SetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int, wintypes.LONG]
user32.SetWindowLongW.restype = wintypes.LONG
user32.GetForegroundWindow.restype = wintypes.HWND
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.restype = ctypes.c_int
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetClassNameW.restype = ctypes.c_int
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetWindowThreadProcessId.restype = wintypes.DWORD
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.GetWindowRect.restype = wintypes.BOOL
user32.GetDesktopWindow.restype = wintypes.HWND
user32.GetShellWindow.restype = wintypes.HWND
user32.GetSystemMetrics.argtypes = [ctypes.c_int]
user32.GetSystemMetrics.restype = ctypes.c_int
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.PostMessageW.restype = wintypes.BOOL
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.ShowWindow.restype = wintypes.BOOL
user32.IsIconic.argtypes = [wintypes.HWND]
user32.IsIconic.restype = wintypes.BOOL
user32.IsZoomed.argtypes = [wintypes.HWND]
user32.IsZoomed.restype = wintypes.BOOL
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsWindowVisible.restype = wintypes.BOOL


class MONITORINFO(ctypes.Structure):
    _fields_ = [
        ("cbSize", wintypes.DWORD),
        ("rcMonitor", wintypes.RECT),
        ("rcWork", wintypes.RECT),
        ("dwFlags", wintypes.DWORD),
    ]


user32.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
user32.MonitorFromWindow.restype = wintypes.HANDLE
user32.GetMonitorInfoW.argtypes = [wintypes.HANDLE, ctypes.POINTER(MONITORINFO)]
user32.GetMonitorInfoW.restype = wintypes.BOOL
user32.SetForegroundWindow.argtypes = [wintypes.HWND]
user32.SetForegroundWindow.restype = wintypes.BOOL
ENUM_WINDOWS_PROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumWindows.argtypes = [ENUM_WINDOWS_PROC, wintypes.LPARAM]
user32.EnumWindows.restype = wintypes.BOOL
user32.GetWindow.argtypes = [wintypes.HWND, wintypes.UINT]
user32.GetWindow.restype = wintypes.HWND
user32.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowW.restype = wintypes.HWND
user32.FindWindowExW.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowExW.restype = wintypes.HWND
user32.RegisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int, wintypes.UINT, wintypes.UINT]
user32.RegisterHotKey.restype = wintypes.BOOL
user32.UnregisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int]
user32.UnregisterHotKey.restype = wintypes.BOOL
user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.UINT]
user32.SetWindowPos.restype = wintypes.BOOL

dwmapi.DwmGetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]
dwmapi.DwmGetWindowAttribute.restype = ctypes.c_long
dwmapi.DwmSetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]
dwmapi.DwmSetWindowAttribute.restype = ctypes.c_long

shell32.SHCreateItemFromParsingName.argtypes = [wintypes.LPCWSTR, ctypes.c_void_p, ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p)]
shell32.SHCreateItemFromParsingName.restype = ctypes.c_long
shell32.ShellExecuteW.argtypes = [wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.c_int]
shell32.ShellExecuteW.restype = wintypes.HINSTANCE
try:
    shell32.SHQueryUserNotificationState.argtypes = [ctypes.POINTER(ctypes.c_int)]
    shell32.SHQueryUserNotificationState.restype = ctypes.c_long
except AttributeError:
    pass
kernel32.GetCurrentProcess.restype = wintypes.HANDLE
kernel32.SetProcessWorkingSetSize.argtypes = [wintypes.HANDLE, ctypes.c_size_t, ctypes.c_size_t]
kernel32.SetProcessWorkingSetSize.restype = wintypes.BOOL

gdi32.GetObjectW.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p]
gdi32.GetObjectW.restype = ctypes.c_int
gdi32.DeleteObject.argtypes = [wintypes.HANDLE]
gdi32.DeleteObject.restype = wintypes.BOOL
gdi32.CreateCompatibleDC.argtypes = [wintypes.HDC]
gdi32.CreateCompatibleDC.restype = wintypes.HDC
gdi32.DeleteDC.argtypes = [wintypes.HDC]
gdi32.DeleteDC.restype = wintypes.BOOL
gdi32.GetDIBits.argtypes = [wintypes.HDC, wintypes.HBITMAP, wintypes.UINT, wintypes.UINT, ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT]
gdi32.GetDIBits.restype = ctypes.c_int

ole32.CoInitializeEx.argtypes = [ctypes.c_void_p, wintypes.DWORD]
ole32.CoInitializeEx.restype = ctypes.c_long
ole32.CoCreateInstance.argtypes = [
    ctypes.POINTER(GUID), ctypes.c_void_p, wintypes.DWORD,
    ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p),
]
ole32.CoCreateInstance.restype = ctypes.c_long

pdh.PdhOpenQueryW.argtypes = [wintypes.LPCWSTR, ctypes.c_size_t, ctypes.POINTER(ctypes.c_void_p)]
pdh.PdhOpenQueryW.restype = ctypes.c_long
pdh.PdhAddCounterW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR, ctypes.c_size_t, ctypes.POINTER(ctypes.c_void_p)]
pdh.PdhAddCounterW.restype = ctypes.c_long
pdh.PdhCollectQueryData.argtypes = [ctypes.c_void_p]
pdh.PdhCollectQueryData.restype = ctypes.c_long
pdh.PdhGetFormattedCounterArrayW.argtypes = [
    ctypes.c_void_p, wintypes.DWORD,
    ctypes.POINTER(wintypes.DWORD), ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p,
]
pdh.PdhGetFormattedCounterArrayW.restype = ctypes.c_long
pdh.PdhCloseQuery.argtypes = [ctypes.c_void_p]
pdh.PdhCloseQuery.restype = ctypes.c_long

_UWP_NAME_TO_AUMID = {}
_UWP_PIXMAP_CACHE = {}


def _vtable_fn(com_ptr, index, restype, *argtypes):
    vtable = ctypes.cast(com_ptr, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
    fn_type = ctypes.WINFUNCTYPE(restype, ctypes.c_void_p, *argtypes)
    return fn_type(vtable[index])


def _com_release(com_ptr):
    if com_ptr and getattr(com_ptr, "value", None):
        _vtable_fn(com_ptr, 2, ctypes.c_ulong)(com_ptr)


def extract_uwp_icon_pixmap(aumid: str, size: int = 64):
    from PySide6.QtCore import QRectF, Qt
    from PySide6.QtGui import QImage, QPainter, QPainterPath, QPixmap
    from security_policy import is_safe_aumid

    if not is_safe_aumid(aumid):
        return None

    cache_key = (aumid.lower(), size)
    if cache_key in _UWP_PIXMAP_CACHE:
        return _UWP_PIXMAP_CACHE[cache_key]

    os.makedirs(ICON_CACHE_DIR, exist_ok=True)
    digest = hashlib.sha256(aumid.lower().encode("utf-8")).hexdigest()[:16]
    disk_path = os.path.join(ICON_CACHE_DIR, f"{digest}_{size}.png")
    if os.path.isfile(disk_path):
        pix = QPixmap(disk_path)
        if not pix.isNull():
            _UWP_PIXMAP_CACHE[cache_key] = pix
            return pix

    ole32.CoInitializeEx(None, 0x2)
    factory = ctypes.c_void_p()
    hr = shell32.SHCreateItemFromParsingName(
        f"shell:AppsFolder\\{aumid}",
        None,
        ctypes.byref(IID_IShellItemImageFactory),
        ctypes.byref(factory),
    )
    if hr != 0 or not factory.value:
        return None

    try:
        get_image = _vtable_fn(factory, 3, ctypes.c_long, ctypes.c_uint64, ctypes.c_int, ctypes.POINTER(wintypes.HBITMAP))
        hbm = wintypes.HBITMAP()
        packed = (size & 0xFFFFFFFF) | ((size & 0xFFFFFFFF) << 32)
        hr = get_image(factory, packed, 0x00, ctypes.byref(hbm))
        if hr != 0 or not hbm.value:
            return None
        try:
            bm = BITMAP()
            gdi32.GetObjectW(hbm, ctypes.sizeof(bm), ctypes.byref(bm))
            w, h = bm.bmWidth, bm.bmHeight
            if w <= 0 or h <= 0:
                return None
            bmi = BITMAPINFOHEADER()
            bmi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
            bmi.biWidth = w
            bmi.biHeight = -h
            bmi.biPlanes = 1
            bmi.biBitCount = 32
            bmi.biCompression = 0
            buf = (ctypes.c_ubyte * (w * h * 4))()
            hdc = gdi32.CreateCompatibleDC(None)
            gdi32.GetDIBits(hdc, hbm, 0, h, buf, ctypes.byref(bmi), 0)
            gdi32.DeleteDC(hdc)

            img = QImage(bytes(buf), w, h, w * 4, QImage.Format_ARGB32).copy()
            raw_pix = QPixmap.fromImage(img).scaled(size, size, Qt.KeepAspectRatio, Qt.SmoothTransformation)

            rounded = QPixmap(size, size)
            rounded.fill(Qt.transparent)
            p = QPainter(rounded)
            p.setRenderHint(QPainter.Antialiasing, True)
            p.setRenderHint(QPainter.SmoothPixmapTransform, True)
            clip = QPainterPath()
            clip.addRoundedRect(QRectF(0, 0, size, size), size * 0.22, size * 0.22)
            p.setClipPath(clip)
            ox = (size - raw_pix.width()) // 2
            oy = (size - raw_pix.height()) // 2
            p.drawPixmap(ox, oy, raw_pix)
            p.end()

            rounded.save(disk_path, "PNG")
            _UWP_PIXMAP_CACHE[cache_key] = rounded
            return rounded
        finally:
            gdi32.DeleteObject(hbm)
    except Exception:
        return None
    finally:
        _com_release(factory)


_KNOWN_UWP_ALIASES = {
    "wt": "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
    "windowsterminal": "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
    "windows terminal": "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
    "terminal": "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
}

ALLOWED_CUSTOM_ICON_EXTS = {".png", ".jpg", ".jpeg", ".webp", ".bmp", ".ico"}


def lookup_uwp_aumid_by_name(title: str, proc_name: str = "") -> str:
    for candidate in (proc_name, title):
        low = (candidate or "").strip().lower()
        if not low:
            continue
        if low in _UWP_NAME_TO_AUMID:
            return _UWP_NAME_TO_AUMID[low]
        if low in _KNOWN_UWP_ALIASES:
            return _KNOWN_UWP_ALIASES[low]
    if _UWP_NAME_TO_AUMID:
        for candidate in (title, proc_name):
            low = (candidate or "").strip().lower()
            if not low:
                continue
            for k, aumid in _UWP_NAME_TO_AUMID.items():
                if len(k) >= 4 and (k in low or low in k):
                    return aumid
    return ""


def resolve_uwp_aumid_for_path(exe_path: str, name: str = "") -> str:
    p = (exe_path or "").strip()
    stem = os.path.splitext(os.path.basename(p))[0].lower() if p else ""
    if stem in _KNOWN_UWP_ALIASES:
        return lookup_uwp_aumid_by_name(name, stem) or _KNOWN_UWP_ALIASES[stem]
    if p and "windowsapps" in p.lower():
        return lookup_uwp_aumid_by_name(name, stem)
    return ""


def import_custom_icon_image(src_path: str) -> str:
    from PySide6.QtCore import QRectF, Qt
    from PySide6.QtGui import QPainter, QPainterPath, QPixmap

    p = os.path.abspath((src_path or "").strip())
    if not os.path.isfile(p):
        return ""
    ext = os.path.splitext(p)[1].lower()
    if ext not in ALLOWED_CUSTOM_ICON_EXTS:
        return ""
    try:
        if os.path.getsize(p) > 5 * 1024 * 1024:
            return ""
        raw = QPixmap(p)
        if raw.isNull():
            return ""
        size = 128
        scaled = raw.scaled(size, size, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
        ox = max(0, (scaled.width() - size) // 2)
        oy = max(0, (scaled.height() - size) // 2)
        cropped = scaled.copy(ox, oy, min(size, scaled.width()), min(size, scaled.height()))

        rounded = QPixmap(size, size)
        rounded.fill(Qt.transparent)
        painter = QPainter(rounded)
        painter.setRenderHint(QPainter.Antialiasing, True)
        painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
        clip = QPainterPath()
        clip.addRoundedRect(QRectF(0, 0, size, size), size * 0.22, size * 0.22)
        painter.setClipPath(clip)
        painter.drawPixmap((size - cropped.width()) // 2, (size - cropped.height()) // 2, cropped)
        painter.end()

        os.makedirs(ICON_CACHE_DIR, exist_ok=True)
        with open(p, "rb") as fh:
            digest = hashlib.sha1(fh.read(65536)).hexdigest()[:16]
        dst = os.path.join(ICON_CACHE_DIR, f"custom_{digest}.png")
        if rounded.save(dst, "PNG"):
            return dst
    except Exception:
        return ""
    return ""


def load_custom_icon_pixmap(icon_path: str, size: int = 64):
    from PySide6.QtCore import Qt
    from PySide6.QtGui import QPixmap

    p = (icon_path or "").strip()
    if not p or not os.path.isfile(p):
        return None
    if os.path.splitext(p)[1].lower() not in ALLOWED_CUSTOM_ICON_EXTS:
        return None
    pix = QPixmap(p)
    if pix.isNull():
        return None
    return pix.scaled(size, size, Qt.KeepAspectRatio, Qt.SmoothTransformation)


def prime_uwp_app_index():
    from security_policy import is_safe_aumid
    if _UWP_NAME_TO_AUMID:
        return
    try:
        out = subprocess.check_output(
            ["powershell.exe", "-NoProfile", "-Command", "Get-StartApps | ConvertTo-Json -Compress"],
            creationflags=CREATE_NO_WINDOW,
            timeout=6,
        ).decode("utf-8", errors="replace").strip()
        if not out:
            return
        raw = json.loads(out)
        if isinstance(raw, dict):
            raw = [raw]
        for entry in raw:
            name = (entry.get("Name") or "").strip()
            aumid = (entry.get("AppID") or "").strip()
            if name and "!" in aumid and is_safe_aumid(aumid):
                _UWP_NAME_TO_AUMID[name.lower()] = aumid
    except Exception:
        pass


class PDH_FMT_COUNTERVALUE(ctypes.Structure):
    _fields_ = [
        ("CStatus", wintypes.DWORD),
        ("_pad", wintypes.DWORD),
        ("doubleValue", ctypes.c_double),
    ]


class PDH_FMT_COUNTERVALUE_ITEM_W(ctypes.Structure):
    _fields_ = [
        ("szName", wintypes.LPWSTR),
        ("FmtValue", PDH_FMT_COUNTERVALUE),
    ]


class GpuUsageMonitor:
    PDH_FMT_DOUBLE = 0x00000200
    PDH_MORE_DATA = 0x800007D2

    def __init__(self):
        self._query = ctypes.c_void_p()
        self._counter = ctypes.c_void_p()
        self._ready = False
        try:
            if pdh.PdhOpenQueryW(None, 0, ctypes.byref(self._query)) == 0:
                if pdh.PdhAddCounterW(self._query, r"\GPU Engine(*)\Utilization Percentage", 0, ctypes.byref(self._counter)) == 0:
                    pdh.PdhCollectQueryData(self._query)
                    self._ready = True
        except Exception:
            self._ready = False

    def read_percent(self):
        if not self._ready:
            return 0.0, "GPU: 0%"
        try:
            if pdh.PdhCollectQueryData(self._query) != 0:
                return 0.0, "GPU: 0%"
            buf_size = wintypes.DWORD(0)
            item_count = wintypes.DWORD(0)
            res = pdh.PdhGetFormattedCounterArrayW(
                self._counter, self.PDH_FMT_DOUBLE, ctypes.byref(buf_size), ctypes.byref(item_count), None
            )
            if (res & 0xFFFFFFFF) != self.PDH_MORE_DATA or buf_size.value == 0 or item_count.value == 0:
                return 0.0, "GPU: 0%"

            raw_buf = ctypes.create_string_buffer(buf_size.value)
            res = pdh.PdhGetFormattedCounterArrayW(
                self._counter, self.PDH_FMT_DOUBLE, ctypes.byref(buf_size), ctypes.byref(item_count), raw_buf
            )
            if res != 0:
                return 0.0, "GPU: 0%"

            arr_type = PDH_FMT_COUNTERVALUE_ITEM_W * item_count.value
            items = ctypes.cast(raw_buf, ctypes.POINTER(arr_type)).contents
            per_adapter_engine = {}
            for i in range(item_count.value):
                item = items[i]
                if item.FmtValue.CStatus != 0:
                    continue
                val = float(item.FmtValue.doubleValue)
                if val <= 0.0:
                    continue
                name = item.szName or ""
                luid_idx = name.find("luid_")
                phys_idx = name.find("_phys_")
                if luid_idx >= 0 and phys_idx > luid_idx:
                    adapter_key = name[luid_idx:phys_idx]
                    engine_key = name[phys_idx + 1:]
                else:
                    adapter_key = "gpu0"
                    engine_key = name
                eng_map = per_adapter_engine.setdefault(adapter_key, {})
                eng_map[engine_key] = eng_map.get(engine_key, 0.0) + val

            if not per_adapter_engine:
                return 0.0, "GPU: 0%"

            adapter_peaks = [min(100.0, max(per_adapter_engine[k].values())) for k in sorted(per_adapter_engine.keys())]
            top_gpu = max(adapter_peaks)
            detail = "  |  ".join([f"GPU {idx}: {p:.0f}%" for idx, p in enumerate(adapter_peaks)])
            return max(0.0, min(100.0, top_gpu)), detail
        except Exception:
            return 0.0, "GPU: 0%"

    def close(self):
        if self._query and self._query.value:
            try:
                pdh.PdhCloseQuery(self._query)
            except Exception:
                pass
            self._query = ctypes.c_void_p()
            self._ready = False


class TemperatureMonitor:
    PDH_FMT_DOUBLE = 0x00000200
    PDH_MORE_DATA = 0x800007D2

    def __init__(self):
        self._nvml = None
        self._nvml_handles = []
        self._pdh_query = ctypes.c_void_p()
        self._pdh_counter = ctypes.c_void_p()
        self._pdh_ready = False
        self._wmi_cpu_c = None
        self._wmi_gpu_c = None
        self._wmi_mode = None
        self._wmi_inflight = False
        self._wmi_last_ts = 0.0
        self._last_read_ts = 0.0
        self._cached = (None, None)
        self._lock = threading.Lock()

        for dll_name in ("nvml.dll", r"C:\Windows\System32\nvml.dll"):
            try:
                nv = ctypes.WinDLL(dll_name)
                if nv.nvmlInit_v2() == 0:
                    cnt = ctypes.c_uint(0)
                    if nv.nvmlDeviceGetCount_v2(ctypes.byref(cnt)) == 0 and cnt.value > 0:
                        for i in range(min(4, int(cnt.value))):
                            h = ctypes.c_void_p()
                            if nv.nvmlDeviceGetHandleByIndex_v2(i, ctypes.byref(h)) == 0 and h.value:
                                self._nvml_handles.append(h)
                    if self._nvml_handles:
                        self._nvml = nv
                        break
                    nv.nvmlShutdown()
            except Exception:
                continue

        try:
            if pdh.PdhOpenQueryW(None, 0, ctypes.byref(self._pdh_query)) == 0:
                if pdh.PdhAddCounterW(self._pdh_query, r"\Thermal Zone Information(*)\Temperature", 0, ctypes.byref(self._pdh_counter)) == 0:
                    pdh.PdhCollectQueryData(self._pdh_query)
                    self._pdh_ready = True
        except Exception:
            self._pdh_ready = False

    def _read_nvml_gpu_c(self):
        if self._nvml is None or not self._nvml_handles:
            return None
        temps = []
        for h in self._nvml_handles:
            try:
                t = ctypes.c_uint(0)
                if self._nvml.nvmlDeviceGetTemperature(h, 0, ctypes.byref(t)) == 0:
                    val = float(t.value)
                    if 10.0 <= val <= 125.0:
                        temps.append(val)
            except Exception:
                continue
        return max(temps) if temps else None

    def _read_pdh_cpu_c(self):
        if not self._pdh_ready:
            return None
        try:
            if pdh.PdhCollectQueryData(self._pdh_query) != 0:
                return None
            buf_size = wintypes.DWORD(0)
            item_count = wintypes.DWORD(0)
            res = pdh.PdhGetFormattedCounterArrayW(
                self._pdh_counter, self.PDH_FMT_DOUBLE, ctypes.byref(buf_size), ctypes.byref(item_count), None
            )
            if (res & 0xFFFFFFFF) != self.PDH_MORE_DATA or buf_size.value == 0 or item_count.value == 0:
                return None
            raw_buf = ctypes.create_string_buffer(buf_size.value)
            res = pdh.PdhGetFormattedCounterArrayW(
                self._pdh_counter, self.PDH_FMT_DOUBLE, ctypes.byref(buf_size), ctypes.byref(item_count), raw_buf
            )
            if res != 0:
                return None
            arr_type = PDH_FMT_COUNTERVALUE_ITEM_W * item_count.value
            items = ctypes.cast(raw_buf, ctypes.POINTER(arr_type)).contents
            vals = []
            for i in range(item_count.value):
                item = items[i]
                if item.FmtValue.CStatus != 0:
                    continue
                v = float(item.FmtValue.doubleValue)
                c = (v - 273.15) if v > 200.0 else v
                if 15.0 <= c <= 115.0:
                    vals.append(c)
            return max(vals) if vals else None
        except Exception:
            return None

    def _trigger_wmi_probe_async(self):
        now = time.monotonic()
        with self._lock:
            if self._wmi_mode == "none" or self._wmi_inflight:
                return
            if self._wmi_last_ts > 0.0 and (now - self._wmi_last_ts) < 4.5:
                return
            self._wmi_inflight = True
            self._wmi_last_ts = now

        def _worker():
            cpu_c = None
            gpu_c = None
            mode = self._wmi_mode
            ps = (
                "$res = @{cpu=$null; gpu=$null; mode='none'}; "
                "foreach ($ns in @('root/LibreHardwareMonitor','root/OpenHardwareMonitor')) { "
                "  try { "
                "    $s = Get-CimInstance -Namespace $ns -ClassName Sensor -ErrorAction Stop | Where-Object { $_.SensorType -eq 'Temperature' -and $_.Value -gt 15 -and $_.Value -lt 120 }; "
                "    if ($s) { "
                "      $c = $s | Where-Object { $_.Name -match 'Package|Tctl|Tdie|CPU Core|Core Max|Average' } | Select-Object -First 1; "
                "      if (-not $c) { $c = $s | Where-Object { $_.Identifier -match 'cpu' } | Select-Object -First 1 }; "
                "      $g = $s | Where-Object { $_.Identifier -match 'gpu' -and $_.Name -match 'Core|GPU' } | Select-Object -First 1; "
                "      if ($c) { $res.cpu = [math]::Round([double]$c.Value, 1); $res.mode = $ns }; "
                "      if ($g) { $res.gpu = [math]::Round([double]$g.Value, 1); $res.mode = $ns }; "
                "      break "
                "    } "
                "  } catch {} "
                "}; "
                "if ($res.cpu -eq $null) { "
                "  try { "
                "    $ac = Get-CimInstance -Namespace root/WMI -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction Stop | ForEach-Object { [math]::Round(($_.CurrentTemperature / 10.0) - 273.15, 1) } | Where-Object { $_ -ge 15 -and $_ -le 115 }; "
                "    if ($ac) { $res.cpu = ($ac | Measure-Object -Maximum).Maximum; if ($res.mode -eq 'none') { $res.mode = 'acpi' } } "
                "  } catch {} "
                "}; "
                "$res | ConvertTo-Json -Compress"
            )
            try:
                out = subprocess.check_output(
                    ["powershell.exe", "-NoProfile", "-Command", ps],
                    creationflags=CREATE_NO_WINDOW,
                    timeout=5,
                ).decode("utf-8", errors="replace").strip()
                if out:
                    data = json.loads(out)
                    if isinstance(data, dict):
                        if isinstance(data.get("cpu"), (int, float)) and 15.0 <= float(data["cpu"]) <= 115.0:
                            cpu_c = float(data["cpu"])
                        if isinstance(data.get("gpu"), (int, float)) and 10.0 <= float(data["gpu"]) <= 125.0:
                            gpu_c = float(data["gpu"])
                        mode = str(data.get("mode") or "none")
            except Exception:
                mode = "none"
            finally:
                with self._lock:
                    self._wmi_cpu_c = cpu_c
                    self._wmi_gpu_c = gpu_c
                    self._wmi_mode = mode if (cpu_c is not None or gpu_c is not None) else "none"
                    self._wmi_inflight = False

        threading.Thread(target=_worker, daemon=True).start()

    def read_temps(self):
        now = time.monotonic()
        if self._last_read_ts > 0.0 and (now - self._last_read_ts) < 2.0:
            return self._cached
        self._last_read_ts = now

        gpu_c = self._read_nvml_gpu_c()
        cpu_c = self._read_pdh_cpu_c()

        if cpu_c is None or gpu_c is None:
            self._trigger_wmi_probe_async()
            with self._lock:
                if cpu_c is None:
                    cpu_c = self._wmi_cpu_c
                if gpu_c is None:
                    gpu_c = self._wmi_gpu_c

        self._cached = (cpu_c, gpu_c)
        return self._cached

    def close(self):
        if self._nvml is not None:
            try:
                self._nvml.nvmlShutdown()
            except Exception:
                pass
            self._nvml = None
            self._nvml_handles = []
        if self._pdh_query and self._pdh_query.value:
            try:
                pdh.PdhCloseQuery(self._pdh_query)
            except Exception:
                pass
            self._pdh_query = ctypes.c_void_p()
            self._pdh_ready = False


def resolve_lnk_target(lnk_path: str) -> str:
    if not lnk_path or not os.path.isfile(lnk_path):
        return ""
    ole32.CoInitializeEx(None, 0x2)
    shell_link = ctypes.c_void_p()
    persist_file = ctypes.c_void_p()
    try:
        hr = ole32.CoCreateInstance(
            ctypes.byref(CLSID_ShellLink),
            None,
            1,
            ctypes.byref(IID_IShellLinkW),
            ctypes.byref(shell_link),
        )
        if hr != 0 or not shell_link.value:
            return ""
        qi = _vtable_fn(shell_link, 0, ctypes.c_long, ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p))
        if qi(shell_link, ctypes.byref(IID_IPersistFile), ctypes.byref(persist_file)) != 0 or not persist_file.value:
            return ""
        load_fn = _vtable_fn(persist_file, 5, ctypes.c_long, wintypes.LPCWSTR, wintypes.DWORD)
        if load_fn(persist_file, lnk_path, 0) != 0:
            return ""
        buf = ctypes.create_unicode_buffer(1024)
        get_path = _vtable_fn(shell_link, 3, ctypes.c_long, wintypes.LPWSTR, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD)
        if get_path(shell_link, buf, 1024, None, 0) == 0:
            return os.path.expandvars(buf.value.strip())
    except Exception:
        return ""
    finally:
        _com_release(persist_file)
        _com_release(shell_link)
    return ""


_NON_APP_NAME_RE = re.compile(
    r"(?:^uninstall\b|\buninstall\b|^remove\s|\breadme\b|\bhelp\b|\bmanual\b|\bdocumentation\b|\bwebsite\b|\bon the web\b|\blicense\b)",
    re.IGNORECASE,
)
_UNINSTALLER_EXE_RE = re.compile(r"^(?:unins\d*|uninstall|uninst|setup|updater|update|crashreporter|helper)\.exe$", re.IGNORECASE)


def _is_non_app_entry(name: str, exe_path: str = "") -> bool:
    nm = (name or "").strip()
    if not nm or _NON_APP_NAME_RE.search(nm):
        return True
    if exe_path:
        base = os.path.basename(exe_path)
        if _UNINSTALLER_EXE_RE.match(base):
            return True
    return False


def _resolve_known_folder_appid(appid: str) -> str:
    raw = (appid or "").strip()
    if not raw:
        return ""
    known = {
        "{6D809377-6AF0-444B-8957-A3773F02200E}": os.environ.get("ProgramFiles", r"C:\Program Files"),
        "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}": os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        "{905E63B6-C1BF-494E-B29C-65B732D3D21A}": os.environ.get("ProgramFiles", r"C:\Program Files"),
        "{F38BF404-1D43-42F2-9305-67DE0B28FC23}": os.environ.get("SystemRoot", r"C:\Windows"),
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}": os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32"),
        "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}": os.environ.get("LOCALAPPDATA", ""),
        "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}": os.environ.get("APPDATA", ""),
    }
    upper = raw.upper()
    for guid, base in known.items():
        if upper.startswith(guid) and base:
            rel = raw[len(guid):].lstrip("\\/")
            return os.path.join(base, rel)
    if len(raw) >= 3 and raw[1:3] in (":\\", ":/"):
        return raw
    return ""


def _extract_exe_from_reg_val(val: str) -> str:
    s = os.path.expandvars((val or "").strip())
    if not s:
        return ""
    if s.startswith('"'):
        end = s.find('"', 1)
        if end > 1:
            s = s[1:end]
    elif "," in s:
        s = s.split(",", 1)[0].strip()
    m = re.search(r"([A-Za-z]:\\[^\"*?<>|]+\.exe)", s, flags=re.IGNORECASE)
    return m.group(1).strip() if m else ""


def _scan_registry_installed_apps():
    from security_policy import is_safe_local_executable

    found = []
    seen = set()

    for hive in (winreg.HKEY_LOCAL_MACHINE, winreg.HKEY_CURRENT_USER):
        for sub in (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ):
            try:
                root_key = winreg.OpenKey(hive, sub)
            except OSError:
                continue
            try:
                idx = 0
                while True:
                    try:
                        sk_name = winreg.EnumKey(root_key, idx)
                        idx += 1
                    except OSError:
                        break
                    try:
                        sk = winreg.OpenKey(root_key, sk_name)
                    except OSError:
                        continue
                    try:
                        try:
                            if int(winreg.QueryValueEx(sk, "SystemComponent")[0]) == 1:
                                continue
                        except (OSError, ValueError, TypeError):
                            pass
                        try:
                            name = str(winreg.QueryValueEx(sk, "DisplayName")[0] or "").strip()
                        except OSError:
                            continue
                        if not name or _is_non_app_entry(name):
                            continue
                        exe_cand = ""
                        try:
                            di = str(winreg.QueryValueEx(sk, "DisplayIcon")[0] or "")
                            exe_cand = _extract_exe_from_reg_val(di)
                        except OSError:
                            pass
                        if not exe_cand or not os.path.isfile(exe_cand):
                            try:
                                inst = os.path.expandvars(str(winreg.QueryValueEx(sk, "InstallLocation")[0] or "").strip().strip('"'))
                                if inst and os.path.isdir(inst):
                                    exes = [
                                        os.path.join(inst, fn)
                                        for fn in os.listdir(inst)
                                        if fn.lower().endswith(".exe") and not _UNINSTALLER_EXE_RE.match(fn)
                                    ]
                                    if len(exes) == 1:
                                        exe_cand = exes[0]
                                    elif exes:
                                        toks = [t for t in re.split(r"[^a-z0-9]+", name.lower()) if len(t) >= 3]
                                        best = next((p for p in exes if any(t in os.path.basename(p).lower() for t in toks)), "")
                                        exe_cand = best or exes[0]
                            except OSError:
                                pass
                        ok, safe_exe = is_safe_local_executable(exe_cand)
                        if not ok or _is_non_app_entry(name, safe_exe):
                            continue
                        k_exe = os.path.normcase(safe_exe)
                        if k_exe in seen:
                            continue
                        seen.add(k_exe)
                        found.append({"name": name[:48], "path": safe_exe})
                    finally:
                        winreg.CloseKey(sk)
            finally:
                winreg.CloseKey(root_key)

        try:
            ap_root = winreg.OpenKey(hive, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths")
        except OSError:
            continue
        try:
            idx = 0
            while True:
                try:
                    ek = winreg.EnumKey(ap_root, idx)
                    idx += 1
                except OSError:
                    break
                if not ek.lower().endswith(".exe"):
                    continue
                try:
                    sk = winreg.OpenKey(ap_root, ek)
                    try:
                        val = str(winreg.QueryValueEx(sk, "")[0] or "")
                    finally:
                        winreg.CloseKey(sk)
                except OSError:
                    continue
                exe_cand = _extract_exe_from_reg_val(val)
                ok, safe_exe = is_safe_local_executable(exe_cand)
                if not ok:
                    continue
                stem = os.path.splitext(os.path.basename(safe_exe))[0]
                if _is_non_app_entry(stem, safe_exe):
                    continue
                k_exe = os.path.normcase(safe_exe)
                if k_exe in seen:
                    continue
                seen.add(k_exe)
                found.append({"name": stem[:48], "path": safe_exe})
        finally:
            winreg.CloseKey(ap_root)

    return found


def scan_installed_shortcuts():
    from security_policy import is_safe_local_executable

    roots = [
        os.path.join(os.environ.get("PROGRAMDATA", ""), r"Microsoft\Windows\Start Menu\Programs"),
        os.path.join(os.environ.get("APPDATA", ""), r"Microsoft\Windows\Start Menu\Programs"),
        os.path.join(os.path.expanduser("~"), "Desktop"),
        os.path.join(os.environ.get("PUBLIC", r"C:\Users\Public"), "Desktop"),
    ]
    seen_paths = set()
    results = []

    for root in roots:
        if not root or not os.path.isdir(root):
            continue
        for lnk in glob.glob(os.path.join(root, "**", "*.lnk"), recursive=True):
            name = os.path.splitext(os.path.basename(lnk))[0].strip()
            if _is_non_app_entry(name):
                continue
            target = resolve_lnk_target(lnk)
            ok, safe_exe = is_safe_local_executable(target)
            if not ok or _is_non_app_entry(name, safe_exe):
                continue
            key = os.path.normcase(safe_exe)
            if key in seen_paths:
                continue
            seen_paths.add(key)
            results.append({"name": name, "path": safe_exe})

    results.sort(key=lambda item: item["name"].lower())
    return results


def scan_all_installed_apps():
    from security_policy import is_safe_aumid, is_safe_local_executable

    desktop_apps = scan_installed_shortcuts()
    seen_names = {item["name"].lower() for item in desktop_apps}
    seen_paths = {os.path.normcase(item["path"]) for item in desktop_apps if item.get("path")}
    merged = [{"name": i["name"], "path": i["path"], "aumid": "", "type": "exe"} for i in desktop_apps]

    def _add_exe(name: str, exe_path: str):
        ok, safe_exe = is_safe_local_executable(exe_path)
        if not ok or _is_non_app_entry(name, safe_exe):
            return
        k_exe = os.path.normcase(safe_exe)
        low = name.strip().lower()
        if k_exe in seen_paths or low in seen_names:
            return
        seen_paths.add(k_exe)
        seen_names.add(low)
        merged.append({"name": name.strip()[:48], "path": safe_exe, "aumid": "", "type": "exe"})

    try:
        out = subprocess.check_output(
            ["powershell.exe", "-NoProfile", "-Command", "Get-StartApps | ConvertTo-Json -Compress"],
            creationflags=CREATE_NO_WINDOW,
            timeout=6,
        ).decode("utf-8", errors="replace").strip()
        if out:
            raw = json.loads(out)
            if isinstance(raw, dict):
                raw = [raw]
            for entry in raw:
                name = (entry.get("Name") or "").strip()
                aumid = (entry.get("AppID") or "").strip()
                if not name or not aumid:
                    continue
                low = name.lower()
                if "!" in aumid and is_safe_aumid(aumid):
                    _UWP_NAME_TO_AUMID[low] = aumid
                if _is_non_app_entry(name):
                    continue
                if "!" in aumid and is_safe_aumid(aumid):
                    if low not in seen_names:
                        seen_names.add(low)
                        merged.append({"name": name[:48], "path": "", "aumid": aumid, "type": "uwp"})
                else:
                    win32_path = _resolve_known_folder_appid(aumid)
                    if win32_path:
                        _add_exe(name, win32_path)
    except Exception:
        pass

    for item in _scan_registry_installed_apps():
        _add_exe(item["name"], item["path"])

    for win in list_open_taskbar_windows(os.getpid()):
        exe = (win.get("exe_path") or "").strip()
        pname = (win.get("proc_name") or "").strip()
        if exe and pname and pname.lower() not in ("explorer", "applicationframehost", "python", "pythonw"):
            _add_exe(pname, exe)

    merged.sort(key=lambda item: item["name"].lower())
    return merged


class APPBARDATA(ctypes.Structure):
    _fields_ = [
        ("cbSize", wintypes.DWORD),
        ("hWnd", wintypes.HWND),
        ("uCallbackMessage", wintypes.UINT),
        ("uEdge", wintypes.UINT),
        ("rc", wintypes.RECT),
        ("lParam", wintypes.LPARAM),
    ]


shell32.SHAppBarMessage.argtypes = [wintypes.DWORD, ctypes.POINTER(APPBARDATA)]
shell32.SHAppBarMessage.restype = ctypes.c_size_t


def get_windows_taskbar_autohide() -> bool:
    try:
        abd = APPBARDATA()
        abd.cbSize = ctypes.sizeof(APPBARDATA)
        abd.hWnd = user32.FindWindowW("Shell_TrayWnd", None)
        state = shell32.SHAppBarMessage(0x00000004, ctypes.byref(abd))
        return bool(state & 0x00000001)
    except Exception:
        return False


def set_windows_taskbar_autohide(enable: bool) -> bool:
    try:
        hwnd = user32.FindWindowW("Shell_TrayWnd", None)
        if not hwnd:
            return False
        abd = APPBARDATA()
        abd.cbSize = ctypes.sizeof(APPBARDATA)
        abd.hWnd = hwnd
        abd.lParam = 0x00000001 if enable else 0x00000000
        shell32.SHAppBarMessage(0x0000000A, ctypes.byref(abd))
        return True
    except Exception:
        return False


_WIN_TASKBAR_HARD_HIDDEN = False


def _find_all_win_taskbar_hwnds():
    hwnds = []
    primary = user32.FindWindowW("Shell_TrayWnd", None)
    if primary:
        hwnds.append(primary)
    sec = 0
    while True:
        sec = user32.FindWindowExW(0, sec, "Shell_SecondaryTrayWnd", None)
        if not sec:
            break
        hwnds.append(sec)
    return hwnds


def is_start_menu_open() -> bool:
    hwnd = user32.GetForegroundWindow()
    if not hwnd or not user32.IsWindowVisible(hwnd):
        return False
    pid = wintypes.DWORD(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if not pid.value:
        return False
    proc_low, _ = _get_hwnd_proc_info(pid.value)
    return proc_low in ("startmenuexperiencehost", "searchhost", "searchapp", "shellexperiencehost")


def set_windows_taskbar_hidden(hide: bool) -> bool:
    global _WIN_TASKBAR_HARD_HIDDEN
    try:
        hwnds = _find_all_win_taskbar_hwnds()
        if not hwnds:
            return False
        cmd = SW_HIDE if hide else SW_SHOW
        for h in hwnds:
            is_vis = bool(user32.IsWindowVisible(h))
            if (hide and is_vis) or (not hide and not is_vis):
                user32.ShowWindow(h, cmd)
        _WIN_TASKBAR_HARD_HIDDEN = bool(hide)
        return True
    except Exception:
        return False


def _restore_hard_hidden_taskbar_on_exit():
    if _WIN_TASKBAR_HARD_HIDDEN:
        set_windows_taskbar_hidden(False)


atexit.register(_restore_hard_hidden_taskbar_on_exit)


def get_windows_taskbar_height() -> int:
    try:
        hwnd = user32.FindWindowW("Shell_TrayWnd", None)
        if hwnd:
            rect = wintypes.RECT()
            if user32.GetWindowRect(hwnd, ctypes.byref(rect)):
                h = rect.bottom - rect.top
                if 24 <= h <= 140:
                    return int(h)
    except Exception:
        pass
    return 48


def raise_window_topmost(hwnd: int):
    if hwnd:
        user32.SetWindowPos(hwnd, wintypes.HWND(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)


def list_open_taskbar_windows(own_pid: int):
    fg_hwnd = user32.GetForegroundWindow()
    results = []

    def _cb(hwnd, _lp):
        if not user32.IsWindowVisible(hwnd):
            return True
        ex_style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
        if ex_style & WS_EX_TOOLWINDOW:
            return True
        if user32.GetWindow(hwnd, GW_OWNER) and not (ex_style & WS_EX_APPWINDOW):
            return True

        cloaked = ctypes.c_int(0)
        dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, ctypes.byref(cloaked), ctypes.sizeof(cloaked))
        if cloaked.value != 0:
            return True

        tbuf = ctypes.create_unicode_buffer(256)
        if user32.GetWindowTextW(hwnd, tbuf, 256) <= 0:
            return True
        title = tbuf.value.strip()
        if not title or title in ("Program Manager", "Windows Input Experience"):
            return True

        pid = wintypes.DWORD(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value <= 0 or pid.value == own_pid:
            return True

        exe = ""
        handle = kernel32.OpenProcess(0x1000, False, pid.value)
        if handle:
            try:
                buf = ctypes.create_unicode_buffer(1024)
                sz = wintypes.DWORD(1024)
                if kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(sz)):
                    exe = buf.value
            finally:
                kernel32.CloseHandle(handle)

        proc_name = os.path.splitext(os.path.basename(exe))[0] if exe else title
        if proc_name.lower() in ("textinputhost", "shellexperiencehost", "startmenuexperiencehost", "searchhost"):
            return True

        aumid = ""
        if proc_name.lower() == "applicationframehost" or "windowsapps" in exe.lower():
            aumid = lookup_uwp_aumid_by_name(title, proc_name)

        results.append({
            "hwnd": int(hwnd),
            "title": title,
            "exe_path": exe,
            "proc_name": proc_name,
            "aumid": aumid,
            "is_active": (hwnd == fg_hwnd),
        })
        return True

    user32.EnumWindows(ENUM_WINDOWS_PROC(_cb), 0)
    return results


def toggle_or_focus_window(hwnd: int):
    if not hwnd:
        return
    fg = user32.GetForegroundWindow()
    fg_root = user32.GetAncestor(fg, GA_ROOTOWNER) if fg else 0
    is_fg = (fg == hwnd or fg_root == hwnd)
    if is_fg and not user32.IsIconic(hwnd):
        user32.ShowWindow(hwnd, SW_MINIMIZE)
        return
    if user32.IsIconic(hwnd):
        user32.ShowWindow(hwnd, SW_RESTORE)
    else:
        user32.ShowWindow(hwnd, SW_SHOW)
    user32.SetForegroundWindow(hwnd)


def minimize_window(hwnd: int):
    if hwnd:
        user32.ShowWindow(hwnd, SW_MINIMIZE)


def close_window(hwnd: int):
    if hwnd:
        user32.PostMessageW(hwnd, WM_CLOSE, 0, 0)


def acquire_single_instance_mutex():
    user = getpass.getuser().replace("\\", "_")
    name = f"Local\\VesperShell_{user}"
    handle = kernel32.CreateMutexW(None, True, name)
    if not handle:
        return None, True
    if ctypes.get_last_error() == ERROR_ALREADY_EXISTS:
        kernel32.CloseHandle(handle)
        return None, False
    return handle, True


def register_alt_space_hotkey(hwnd: int, hotkey_id: int = 0x564C) -> bool:
    if not hwnd:
        return False
    return bool(user32.RegisterHotKey(hwnd, hotkey_id, 0x0001 | 0x4000, 0x20))


def unregister_alt_space_hotkey(hwnd: int, hotkey_id: int = 0x564C):
    if hwnd:
        user32.UnregisterHotKey(hwnd, hotkey_id)


def release_mutex(handle):
    if handle:
        kernel32.CloseHandle(handle)


def hide_from_alt_tab(hwnd: int):
    if not hwnd:
        return
    style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
    if not (style & WS_EX_TOOLWINDOW):
        user32.SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_TOOLWINDOW)
        user32.SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)


def set_window_no_activate(hwnd: int):
    if not hwnd:
        return
    style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
    target = style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
    if style != target:
        user32.SetWindowLongW(hwnd, GWL_EXSTYLE, target)
        user32.SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)


def _startup_lnk_path() -> str:
    appdata = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(appdata, "Microsoft", "Windows", "Start Menu", "Programs", "Startup", "Vesper.lnk")


def get_vesper_autostart_enabled() -> bool:
    return os.path.isfile(_startup_lnk_path())


def _resolve_vesper_pythonw(app_dir: str) -> str:
    base = os.path.abspath(app_dir)
    candidates = [
        os.path.join(base, "runtime", "pythonw.exe"),
        os.path.join(base, ".venv", "Scripts", "pythonw.exe"),
    ]
    exe = sys.executable or ""
    if exe:
        exe_dir = os.path.dirname(os.path.abspath(exe))
        candidates.append(os.path.join(exe_dir, "pythonw.exe"))
        if os.path.basename(exe).lower() == "pythonw.exe":
            candidates.append(os.path.abspath(exe))
    for path in candidates:
        if path and os.path.isfile(path):
            return os.path.abspath(path)
    return ""


def create_vesper_shortcut(lnk_path: str, app_dir: str) -> bool:
    try:
        base = os.path.abspath(app_dir)
        pyw = _resolve_vesper_pythonw(base)
        entry = os.path.join(base, "vesper.pyw")
        ico = os.path.join(base, "Vesper.ico")
        if not pyw or not os.path.isfile(entry):
            return False
        env = dict(os.environ)
        env["VESPER_LNK"] = lnk_path
        env["VESPER_PYW"] = pyw
        env["VESPER_ENTRY"] = entry
        env["VESPER_DIR"] = base
        env["VESPER_ICO"] = ico
        ps = (
            "$ws = New-Object -ComObject WScript.Shell; "
            "$sc = $ws.CreateShortcut($env:VESPER_LNK); "
            "$q = [char]34; "
            "$sc.TargetPath = $env:VESPER_PYW; "
            "$sc.Arguments = $q + $env:VESPER_ENTRY + $q; "
            "$sc.WorkingDirectory = $env:VESPER_DIR; "
            "$sc.Description = 'Vesper Desktop Shell'; "
            "if (Test-Path $env:VESPER_ICO) { $sc.IconLocation = $env:VESPER_ICO + ',0' }; "
            "$sc.Save()"
        )
        subprocess.run(
            ["powershell.exe", "-NoProfile", "-Command", ps],
            env=env,
            creationflags=CREATE_NO_WINDOW,
            timeout=8,
            check=True,
        )
        return os.path.isfile(lnk_path)
    except Exception:
        return False


def create_vesper_install_shortcuts(app_dir: str) -> bool:
    base = os.path.abspath(app_dir)
    ok_local = create_vesper_shortcut(os.path.join(base, "Vesper.lnk"), base)
    try:
        desktop = subprocess.check_output(
            ["powershell.exe", "-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"],
            creationflags=CREATE_NO_WINDOW,
            timeout=6,
        ).decode("utf-8", errors="replace").strip()
    except Exception:
        desktop = os.path.join(os.path.expanduser("~"), "Desktop")
    ok_desk = create_vesper_shortcut(os.path.join(desktop, "Vesper.lnk"), base) if desktop and os.path.isdir(desktop) else False
    return ok_local or ok_desk


def set_vesper_autostart_enabled(enable: bool, app_dir: str) -> bool:
    lnk = _startup_lnk_path()
    try:
        if not enable:
            if os.path.isfile(lnk):
                os.remove(lnk)
            return True
        return create_vesper_shortcut(lnk, app_dir)
    except Exception:
        return False


def apply_win11_acrylic(hwnd: int):
    if not hwnd:
        return
    dark = ctypes.c_int(1)
    dwmapi.DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ctypes.byref(dark), ctypes.sizeof(dark))
    corner = ctypes.c_int(DWMWCP_ROUND)
    dwmapi.DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ctypes.byref(corner), ctypes.sizeof(corner))
    backdrop = ctypes.c_int(DWMSBT_TRANSIENTWINDOW)
    dwmapi.DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, ctypes.byref(backdrop), ctypes.sizeof(backdrop))


VK_MEDIA_NEXT_TRACK = 0xB0
VK_MEDIA_PREV_TRACK = 0xB1
VK_MEDIA_PLAY_PAUSE = 0xB3
KEYEVENTF_EXTENDEDKEY = 0x0001
KEYEVENTF_KEYUP = 0x0002


def send_app_media_command(hwnd: int, app_cmd: int) -> bool:
    if not hwnd:
        return False
    lparam = (app_cmd & 0xFFFF) << 16
    return bool(user32.PostMessageW(hwnd, WM_APPCOMMAND, hwnd, lparam))


def send_global_media_key(vk_code: int) -> bool:
    try:
        user32.keybd_event(vk_code, 0, KEYEVENTF_EXTENDEDKEY, 0)
        user32.keybd_event(vk_code, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0)
        return True
    except Exception:
        return False


def find_app_window(exe_path: str, app_name: str = ""):
    target_exe = os.path.normcase(os.path.abspath(exe_path)) if exe_path else ""
    target_proc = os.path.splitext(os.path.basename(exe_path))[0].lower() if exe_path else (app_name or "").strip().lower()
    if not target_proc:
        return None, ""

    matches = []

    def _enum_cb(hwnd, _lp):
        pid = wintypes.DWORD(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value <= 0:
            return True
        handle = kernel32.OpenProcess(0x1000, False, pid.value)
        if not handle:
            return True
        exe = ""
        try:
            buf = ctypes.create_unicode_buffer(1024)
            sz = wintypes.DWORD(1024)
            if kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(sz)):
                exe = buf.value
        finally:
            kernel32.CloseHandle(handle)
        if not exe:
            return True

        proc = os.path.splitext(os.path.basename(exe))[0].lower()
        same_exe = bool(target_exe and os.path.normcase(os.path.abspath(exe)) == target_exe)
        if not (same_exe or proc == target_proc):
            return True

        tbuf = ctypes.create_unicode_buffer(256)
        user32.GetWindowTextW(hwnd, tbuf, 256)
        title = tbuf.value.strip()
        if not title:
            return True

        visible = bool(user32.IsWindowVisible(hwnd))
        matches.append((0 if visible else 1, -len(title), hwnd, title))
        return True

    user32.EnumWindows(ENUM_WINDOWS_PROC(_enum_cb), 0)
    if not matches:
        return None, ""
    matches.sort()
    return matches[0][2], matches[0][3]


def launch_local_executable(exe_path: str, args_list=None) -> bool:
    from security_policy import is_safe_local_executable

    ok, safe_exe = is_safe_local_executable(exe_path)
    if not ok:
        return False
    cmd = [safe_exe] + list(args_list or [])
    cwd = os.path.dirname(safe_exe)
    try:
        subprocess.Popen(cmd, shell=False, cwd=cwd)
        return True
    except OSError as exc:
        if getattr(exc, "winerror", 0) == 740:
            params = subprocess.list2cmdline(list(args_list or [])) if args_list else None
            rc = int(shell32.ShellExecuteW(None, "open", safe_exe, params, cwd, SW_SHOW) or 0)
            return rc > 32
        return False


def focus_or_launch_app(exe_path: str, app_name: str = "") -> bool:
    from security_policy import is_safe_local_executable

    hwnd, _title = find_app_window(exe_path, app_name)
    if hwnd and user32.IsWindowVisible(hwnd):
        toggle_or_focus_window(hwnd)
        return True

    ok, safe_exe = is_safe_local_executable(exe_path)
    if ok:
        if launch_local_executable(safe_exe):
            return True
        return False

    if hwnd:
        user32.ShowWindow(hwnd, SW_RESTORE)
        user32.SetForegroundWindow(hwnd)
        return True
    return False


def trim_process_working_set():
    try:
        h = kernel32.GetCurrentProcess()
        kernel32.SetProcessWorkingSetSize(h, ctypes.c_size_t(-1), ctypes.c_size_t(-1))
    except Exception:
        pass


_KNOWN_GAME_PROCS = {
    "robloxplayerbeta",
    "minecraft.windows",
    "valorant-win64-shipping",
    "genshinimpact",
    "starrail",
    "zenlesszonezero",
    "bh3",
    "cs2",
    "csgo",
    "dota2",
    "league of legends",
    "gta5",
    "r5apex",
    "fortniteclient-win64-shipping",
    "overwatch",
    "tslgame",
    "eldenring",
    "cyberpunk2077",
    "osu!",
    "rocketleague",
    "terraria",
    "stardew valley",
    "brawlhalla",
    "rainbowsix",
    "rainbowsix_vulkan",
    "cod",
    "warframe.x64",
    "destiny2",
    "narakabladepoint",
    "client-win64-shipping",
}

_GAME_LAUNCHER_PROCS = {
    "steam",
    "steamwebhelper",
    "epicgameslauncher",
    "epicwebhelper",
    "riotclientservices",
    "riotclientux",
    "riotclientuxrender",
    "hoyoplauncher",
    "hyp",
    "eadesktop",
    "ealocalhostsvc",
    "upc",
    "ubisoftconnect",
    "battle.net",
    "xboxapp",
    "xboxpcapp",
    "gog galaxy",
    "robloxstudiobeta",
}

_GAME_DIR_MARKERS = (
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\roblox\\versions\\",
    "robloxcorporation.roblox",
    "\\hoyoverse\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\xboxgames\\",
    "\\gog galaxy\\games\\",
    "\\wuthering waves\\",
)


def _is_game_process(proc_low: str, exe_path_low: str, title_low: str) -> bool:
    if not proc_low or proc_low in _GAME_LAUNCHER_PROCS:
        return False
    if proc_low in _KNOWN_GAME_PROCS:
        return True
    if proc_low.endswith("-win64-shipping") or proc_low.endswith("-win64-test"):
        return True
    if proc_low in ("javaw", "java") and "minecraft" in title_low:
        return True
    if proc_low in ("applicationframehost", "windows10universal") and (
        "roblox" in title_low or "minecraft" in title_low
    ):
        return True
    if exe_path_low:
        for marker in _GAME_DIR_MARKERS:
            if marker in exe_path_low:
                return True
    return False


def _get_window_monitor_rect(hwnd):
    hmon = user32.MonitorFromWindow(hwnd, 2)
    if hmon:
        mi = MONITORINFO()
        mi.cbSize = ctypes.sizeof(MONITORINFO)
        if user32.GetMonitorInfoW(hmon, ctypes.byref(mi)):
            return mi.rcMonitor
    rc = wintypes.RECT()
    rc.left = 0
    rc.top = 0
    rc.right = user32.GetSystemMetrics(0)
    rc.bottom = user32.GetSystemMetrics(1)
    return rc


def _get_hwnd_proc_info(pid_val: int):
    proc_low = ""
    exe_path_low = ""
    if not pid_val:
        return proc_low, exe_path_low
    handle = kernel32.OpenProcess(0x1000, False, pid_val)
    if handle:
        try:
            pbuf = ctypes.create_unicode_buffer(512)
            psz = wintypes.DWORD(512)
            if kernel32.QueryFullProcessImageNameW(handle, 0, pbuf, ctypes.byref(psz)):
                exe_path_low = pbuf.value.lower()
                proc_low = os.path.splitext(os.path.basename(exe_path_low))[0]
        finally:
            kernel32.CloseHandle(handle)
    return proc_low, exe_path_low


def _get_hwnd_class_low(hwnd) -> str:
    cbuf = ctypes.create_unicode_buffer(128)
    clen = user32.GetClassNameW(hwnd, cbuf, 128)
    return cbuf.value.strip().lower() if clen > 0 else ""


def _is_snipping_window(hwnd, proc_low: str, class_low: str) -> bool:
    if proc_low == "screenclippinghost":
        return True
    if class_low in ("screenclippinghost", "microsoft-windows-snippertoolbar", "microsoft-windows-snippercaptureform"):
        return True
    if "screenclipping" in class_low or "snippertoolbar" in class_low or "snippercapture" in class_low:
        return True
    if proc_low in ("snippingtool", "screensketch", "flameshot", "lightshot", "sharex"):
        style = user32.GetWindowLongW(hwnd, GWL_STYLE)
        is_borderless = ((style & (WS_CAPTION | WS_THICKFRAME)) == 0)
        if is_borderless:
            rect = wintypes.RECT()
            got_rect = (dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(rect), ctypes.sizeof(rect)) == 0)
            if not got_rect:
                got_rect = bool(user32.GetWindowRect(hwnd, ctypes.byref(rect)))
            if got_rect:
                mon = _get_window_monitor_rect(hwnd)
                mon_w = max(1, mon.right - mon.left)
                mon_h = max(1, mon.bottom - mon.top)
                if (rect.right - rect.left) >= mon_w * 0.85 and (rect.bottom - rect.top) >= mon_h * 0.85:
                    return True
    return False


def is_foreground_overlapping_rect(left: int, top: int, right: int, bottom: int, own_pid: int = 0) -> bool:
    hwnd = user32.GetForegroundWindow()
    if not hwnd or user32.IsIconic(hwnd) or not user32.IsWindowVisible(hwnd):
        return False
    if hwnd in (user32.GetDesktopWindow(), user32.GetShellWindow()):
        return False
    pid = wintypes.DWORD(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if own_pid and pid.value == own_pid:
        return False
    cls = _get_hwnd_class_low(hwnd)
    if cls in ("progman", "workerw", "shell_traywnd", "shell_secondarytraywnd", "notifyiconoverflowwindow", "windows.ui.core.corewindow"):
        return False
    rect = wintypes.RECT()
    got_rect = (dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(rect), ctypes.sizeof(rect)) == 0)
    if not got_rect:
        got_rect = bool(user32.GetWindowRect(hwnd, ctypes.byref(rect)))
    if not got_rect:
        return False
    return bool(rect.right > left and rect.left < right and rect.bottom > top and rect.top < bottom)


WS_EX_TOPMOST = 0x00000008
_CAPTURE_TOOL_PROCS = ("snippingtool", "screensketch", "screenclippinghost", "flameshot", "lightshot", "sharex")
_CAPTURE_PROC_CACHE = {"ts": 0.0, "has_any": False}


def _has_capture_tool_process() -> bool:
    now = time.monotonic()
    if now - _CAPTURE_PROC_CACHE["ts"] < 1.2:
        return _CAPTURE_PROC_CACHE["has_any"]
    running = list_running_process_names()
    found = any(p in running for p in _CAPTURE_TOOL_PROCS)
    _CAPTURE_PROC_CACHE["ts"] = now
    _CAPTURE_PROC_CACHE["has_any"] = found
    return found


def get_screen_capture_mode(own_pid: int = 0) -> str:
    for cls in ("ScreenClippingHost", "Microsoft-Windows-SnipperToolbar", "Microsoft-Windows-SnipperCaptureForm"):
        sh = user32.FindWindowW(cls, None)
        if sh and bool(user32.IsWindowVisible(sh)):
            return "full"

    if not _has_capture_tool_process():
        return ""

    fg_hwnd = user32.GetForegroundWindow()
    result = [""]

    def _cb(hwnd, _lp):
        if not user32.IsWindowVisible(hwnd) or user32.IsIconic(hwnd):
            return True
        pid = wintypes.DWORD(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if own_pid and pid.value == own_pid:
            return True

        class_low = _get_hwnd_class_low(hwnd)
        if "screenclipping" in class_low or "snippertoolbar" in class_low or "snippercapture" in class_low:
            result[0] = "full"
            return False

        ex_style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
        style = user32.GetWindowLongW(hwnd, GWL_STYLE)
        is_topmost = bool(ex_style & WS_EX_TOPMOST)
        is_borderless = ((style & (WS_CAPTION | WS_THICKFRAME)) == 0)
        is_fg = (hwnd == fg_hwnd)
        if not (is_topmost or is_borderless or is_fg):
            return True

        proc_low, _ = _get_hwnd_proc_info(pid.value)
        if proc_low not in _CAPTURE_TOOL_PROCS:
            return True

        if proc_low == "screenclippinghost":
            result[0] = "full"
            return False

        rect = wintypes.RECT()
        got_rect = (dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(rect), ctypes.sizeof(rect)) == 0)
        if not got_rect:
            got_rect = bool(user32.GetWindowRect(hwnd, ctypes.byref(rect)))
        if not got_rect:
            return True
        win_w = rect.right - rect.left
        win_h = rect.bottom - rect.top
        if win_w < 40 or win_h < 20:
            return True

        mon = _get_window_monitor_rect(hwnd)
        mon_w = max(1, mon.right - mon.left)
        mon_h = max(1, mon.bottom - mon.top)
        if is_borderless and win_w >= mon_w * 0.85 and win_h >= mon_h * 0.85:
            result[0] = "full"
            return False

        if (is_topmost or is_borderless) and rect.top <= mon.top + 120 and win_h <= 170:
            if is_fg:
                result[0] = "full"
                return False
            if result[0] != "full":
                result[0] = "top_bar"
        return True

    user32.EnumWindows(ENUM_WINDOWS_PROC(_cb), 0)
    return result[0]


def is_screen_snipping_active(own_pid: int = 0) -> bool:
    return bool(get_screen_capture_mode(own_pid))


def get_active_window_info(own_pid: int):
    hwnd = user32.GetForegroundWindow()
    if not hwnd:
        return "Desktop", False

    pid = wintypes.DWORD(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if pid.value == own_pid:
        return "Vesper", False

    buf = ctypes.create_unicode_buffer(256)
    length = user32.GetWindowTextW(hwnd, buf, 256)
    title = buf.value.strip() if length > 0 else ""

    if hwnd in (user32.GetDesktopWindow(), user32.GetShellWindow()) or title.lower() == "program manager":
        return "Desktop", False

    proc_low, exe_path_low = _get_hwnd_proc_info(pid.value)
    class_low = _get_hwnd_class_low(hwnd)
    if _is_snipping_window(hwnd, proc_low, class_low):
        return "Screen Snip", True

    if not title:
        return "Desktop", False

    is_full = False
    shell_procs = ("explorer", "startmenuexperiencehost", "searchhost", "shellexperiencehost", "textinputhost")
    if proc_low not in shell_procs:
        try:
            qstate = ctypes.c_int(0)
            if shell32.SHQueryUserNotificationState(ctypes.byref(qstate)) == 0 and qstate.value in (3, 4):
                is_full = True
        except Exception:
            pass
        if not is_full:
            rect = wintypes.RECT()
            got_rect = (dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(rect), ctypes.sizeof(rect)) == 0)
            if not got_rect:
                got_rect = bool(user32.GetWindowRect(hwnd, ctypes.byref(rect)))
            if got_rect:
                mon = _get_window_monitor_rect(hwnd)
                mon_w = max(1, mon.right - mon.left)
                mon_h = max(1, mon.bottom - mon.top)
                win_w = max(0, rect.right - rect.left)
                win_h = max(0, rect.bottom - rect.top)
                style = user32.GetWindowLongW(hwnd, GWL_STYLE)
                is_borderless = ((style & (WS_CAPTION | WS_THICKFRAME)) == 0)
                if is_borderless:
                    if rect.left <= mon.left + 2 and rect.top <= mon.top + 2 and rect.right >= mon.right - 2 and rect.bottom >= mon.bottom - 2:
                        is_full = True
                elif _is_game_process(proc_low, exe_path_low, title.lower()):
                    if bool(user32.IsZoomed(hwnd)) or (win_w >= mon_w * 0.85 and win_h >= mon_h * 0.85):
                        is_full = True

    if len(title) > 28:
        title = title[:27] + "..."
    return title, is_full


def list_running_process_names():
    names = set()
    snap = kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if not snap or snap == wintypes.HANDLE(-1).value:
        return names
    try:
        entry = PROCESSENTRY32W()
        entry.dwSize = ctypes.sizeof(PROCESSENTRY32W)
        if kernel32.Process32FirstW(snap, ctypes.byref(entry)):
            while True:
                exe = entry.szExeFile
                if exe:
                    names.add(os.path.splitext(exe)[0].lower())
                if not kernel32.Process32NextW(snap, ctypes.byref(entry)):
                    break
    finally:
        kernel32.CloseHandle(snap)
    return names


class MasterVolumeController:
    def __init__(self):
        self._endpoint = None
        self._meter = None
        self._init_com()

    def _init_com(self):
        enumerator = ctypes.c_void_p()
        device = ctypes.c_void_p()
        try:
            ole32.CoInitializeEx(None, 0x2)
            hr = ole32.CoCreateInstance(
                ctypes.byref(CLSID_MMDeviceEnumerator),
                None,
                23,
                ctypes.byref(IID_IMMDeviceEnumerator),
                ctypes.byref(enumerator),
            )
            if hr != 0 or not enumerator.value:
                return
            get_default = _vtable_fn(
                enumerator, 4, ctypes.c_long, ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p)
            )
            if get_default(enumerator, 0, 1, ctypes.byref(device)) != 0 or not device.value:
                return
            activate = _vtable_fn(
                device, 3, ctypes.c_long,
                ctypes.POINTER(GUID), wintypes.DWORD, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p),
            )
            endpoint = ctypes.c_void_p()
            if activate(device, ctypes.byref(IID_IAudioEndpointVolume), 23, None, ctypes.byref(endpoint)) == 0 and endpoint.value:
                self._endpoint = endpoint
            meter = ctypes.c_void_p()
            if activate(device, ctypes.byref(IID_IAudioMeterInformation), 23, None, ctypes.byref(meter)) == 0 and meter.value:
                self._meter = meter
        except Exception:
            self._endpoint = None
            self._meter = None
        finally:
            _com_release(device)
            _com_release(enumerator)

    def get_audio_peak(self) -> float:
        if not self._meter:
            return 0.0
        try:
            peak = ctypes.c_float(0.0)
            fn = _vtable_fn(self._meter, 3, ctypes.c_long, ctypes.POINTER(ctypes.c_float))
            if fn(self._meter, ctypes.byref(peak)) == 0:
                return float(peak.value)
        except Exception:
            pass
        return 0.0

    def get_volume(self) -> float:
        if not self._endpoint:
            return 0.5
        try:
            level = ctypes.c_float(0.5)
            fn = _vtable_fn(self._endpoint, 9, ctypes.c_long, ctypes.POINTER(ctypes.c_float))
            if fn(self._endpoint, ctypes.byref(level)) == 0:
                return max(0.0, min(1.0, float(level.value)))
        except Exception:
            pass
        return 0.5

    def set_volume(self, scalar: float):
        if not self._endpoint:
            return
        try:
            val = max(0.0, min(1.0, float(scalar)))
            fn = _vtable_fn(self._endpoint, 7, ctypes.c_long, ctypes.c_float, ctypes.POINTER(GUID))
            fn(self._endpoint, ctypes.c_float(val), ctypes.byref(GUID_NULL))
        except Exception:
            pass

    def get_mute(self) -> bool:
        if not self._endpoint:
            return False
        try:
            muted = wintypes.BOOL(False)
            fn = _vtable_fn(self._endpoint, 15, ctypes.c_long, ctypes.POINTER(wintypes.BOOL))
            if fn(self._endpoint, ctypes.byref(muted)) == 0:
                return bool(muted.value)
        except Exception:
            pass
        return False

    def set_mute(self, muted: bool):
        if not self._endpoint:
            return
        try:
            fn = _vtable_fn(self._endpoint, 14, ctypes.c_long, wintypes.BOOL, ctypes.POINTER(GUID))
            fn(self._endpoint, wintypes.BOOL(bool(muted)), ctypes.byref(GUID_NULL))
        except Exception:
            pass

    def close(self):
        _com_release(self._meter)
        self._meter = None
        _com_release(self._endpoint)
        self._endpoint = None

    def rebind(self):
        self.close()
        self._init_com()


class MIB_IFROW(ctypes.Structure):
    _fields_ = [
        ("wszName", wintypes.WCHAR * 256),
        ("dwIndex", wintypes.DWORD),
        ("dwType", wintypes.DWORD),
        ("dwMtu", wintypes.DWORD),
        ("dwSpeed", wintypes.DWORD),
        ("dwPhysAddrLen", wintypes.DWORD),
        ("bPhysAddr", ctypes.c_ubyte * 8),
        ("dwAdminStatus", wintypes.DWORD),
        ("dwOperStatus", wintypes.DWORD),
        ("dwLastChange", wintypes.DWORD),
        ("dwInOctets", wintypes.DWORD),
        ("dwInUcastPkts", wintypes.DWORD),
        ("dwInNUcastPkts", wintypes.DWORD),
        ("dwInDiscards", wintypes.DWORD),
        ("dwInErrors", wintypes.DWORD),
        ("dwInUnknownProtos", wintypes.DWORD),
        ("dwOutOctets", wintypes.DWORD),
        ("dwOutUcastPkts", wintypes.DWORD),
        ("dwOutNUcastPkts", wintypes.DWORD),
        ("dwOutDiscards", wintypes.DWORD),
        ("dwOutErrors", wintypes.DWORD),
        ("dwOutQLen", wintypes.DWORD),
        ("dwDescrLen", wintypes.DWORD),
        ("bDescr", ctypes.c_ubyte * 256),
    ]


iphlpapi.GetIfTable.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.ULONG), wintypes.BOOL]
iphlpapi.GetIfTable.restype = wintypes.DWORD


_powrprof_dll = None


def _get_powrprof():
    global _powrprof_dll
    if _powrprof_dll is None:
        _powrprof_dll = ctypes.WinDLL("powrprof.dll")
        _powrprof_dll.CallNtPowerInformation.argtypes = [
            ctypes.c_int,
            ctypes.c_void_p,
            wintypes.ULONG,
            ctypes.c_void_p,
            wintypes.ULONG,
        ]
        _powrprof_dll.CallNtPowerInformation.restype = ctypes.c_long
    return _powrprof_dll


kernel32.GetSystemPowerStatus.argtypes = [ctypes.POINTER(SYSTEM_POWER_STATUS)]
kernel32.GetSystemPowerStatus.restype = ctypes.c_bool


def read_battery_status():
    try:
        st = SYSTEM_BATTERY_STATE()
        rc = _get_powrprof().CallNtPowerInformation(5, None, 0, ctypes.byref(st), ctypes.sizeof(st))
        if rc == 0:
            if not st.BatteryPresent:
                return False, 100, True
            if st.MaxCapacity > 0:
                pct = int(round((float(st.RemainingCapacity) * 100.0) / float(st.MaxCapacity)))
                pct = max(0, min(100, pct))
                is_chg = bool(st.AcOnLine or st.Charging or (st.Rate > 0 and not st.Discharging))
                return True, pct, is_chg
    except Exception:
        pass

    try:
        pwr = SYSTEM_POWER_STATUS()
        if kernel32.GetSystemPowerStatus(ctypes.byref(pwr)):
            no_batt = bool(pwr.BatteryFlag & 128) or pwr.BatteryLifePercent == 255
            has_batt = not no_batt
            pct = 100 if no_batt else max(0, min(100, int(pwr.BatteryLifePercent)))
            is_chg = True if no_batt else bool(pwr.ACLineStatus == 1 or (pwr.BatteryFlag & 8))
            return has_batt, pct, is_chg
    except Exception:
        pass

    return False, 100, True


def read_total_rx_bytes() -> int:
    try:
        size = wintypes.ULONG(0)
        res = iphlpapi.GetIfTable(None, ctypes.byref(size), False)
        if res != 122 or size.value < 4 or size.value > 512 * 1024:
            return 0
        buf = ctypes.create_string_buffer(size.value)
        if iphlpapi.GetIfTable(buf, ctypes.byref(size), False) != 0:
            return 0
        count = ctypes.cast(buf, ctypes.POINTER(wintypes.DWORD)).contents.value
        total = 0
        row_sz = ctypes.sizeof(MIB_IFROW)
        base_addr = ctypes.addressof(buf) + 4
        for i in range(min(count, 64)):
            row = MIB_IFROW.from_address(base_addr + i * row_sz)
            if row.dwType != 24 and row.dwOperStatus >= 4:
                total += int(row.dwInOctets)
        return total
    except Exception:
        return 0


def get_system_drive_usage():
    root = os.path.splitdrive(os.environ.get("SystemRoot", "C:\\Windows"))[0] + "\\"
    try:
        usage = shutil.disk_usage(root)
        gb = 1024.0 ** 3
        total_gb = usage.total / gb
        free_gb = usage.free / gb
        used_pct = ((usage.total - usage.free) * 100.0 / usage.total) if usage.total > 0 else 0.0
        return used_pct, free_gb, total_gb
    except OSError:
        return 0.0, 0.0, 0.0


def _extract_exe_from_command(cmd: str) -> str:
    raw = (cmd or "").strip()
    if not raw:
        return ""
    if raw.startswith('"'):
        end = raw.find('"', 1)
        if end > 1:
            return raw[1:end].strip()
    low = raw.lower()
    idx = low.find(".exe")
    if idx > 0:
        return raw[:idx + 4].strip().strip('"')
    return raw.split()[0].strip('"')


def detect_installed_browsers():
    import winreg
    from security_policy import is_safe_local_executable

    found = []
    seen_paths = set()

    def _add(name: str, path: str):
        ok, safe_exe = is_safe_local_executable(path)
        if not ok:
            return
        norm = os.path.normcase(safe_exe)
        if norm in seen_paths:
            return
        seen_paths.add(norm)
        clean_name = (name or os.path.splitext(os.path.basename(safe_exe))[0]).strip()[:36]
        found.append({"name": clean_name, "path": safe_exe})

    for root in (winreg.HKEY_LOCAL_MACHINE, winreg.HKEY_CURRENT_USER):
        for reg_sub in (r"SOFTWARE\Clients\StartMenuInternet", r"SOFTWARE\WOW6432Node\Clients\StartMenuInternet"):
            try:
                with winreg.OpenKey(root, reg_sub) as base:
                    i = 0
                    while True:
                        try:
                            sub_name = winreg.EnumKey(base, i)
                        except OSError:
                            break
                        i += 1
                        if sub_name.upper() == "IEXPLORE.EXE":
                            continue
                        try:
                            with winreg.OpenKey(base, sub_name) as bkey:
                                try:
                                    disp, _ = winreg.QueryValueEx(bkey, "")
                                except OSError:
                                    disp = sub_name
                                with winreg.OpenKey(bkey, r"shell\open\command") as ckey:
                                    cmd, _ = winreg.QueryValueEx(ckey, "")
                                exe_path = _extract_exe_from_command(str(cmd))
                                if exe_path and os.path.basename(exe_path).lower() != "iexplore.exe":
                                    _add(str(disp), exe_path)
                        except OSError:
                            continue
            except OSError:
                continue

    pf = os.environ.get("ProgramFiles", r"C:\Program Files")
    pf86 = os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")
    la = os.environ.get("LOCALAPPDATA", "")
    known_candidates = (
        ("Google Chrome", os.path.join(pf, "Google", "Chrome", "Application", "chrome.exe")),
        ("Google Chrome", os.path.join(pf86, "Google", "Chrome", "Application", "chrome.exe")),
        ("Google Chrome", os.path.join(la, "Google", "Chrome", "Application", "chrome.exe")),
        ("Brave", os.path.join(pf, "BraveSoftware", "Brave-Browser", "Application", "brave.exe")),
        ("Brave", os.path.join(pf86, "BraveSoftware", "Brave-Browser", "Application", "brave.exe")),
        ("Brave", os.path.join(la, "BraveSoftware", "Brave-Browser", "Application", "brave.exe")),
        ("Microsoft Edge", os.path.join(pf86, "Microsoft", "Edge", "Application", "msedge.exe")),
        ("Microsoft Edge", os.path.join(pf, "Microsoft", "Edge", "Application", "msedge.exe")),
        ("Mozilla Firefox", os.path.join(pf, "Mozilla Firefox", "firefox.exe")),
        ("Mozilla Firefox", os.path.join(pf86, "Mozilla Firefox", "firefox.exe")),
        ("Opera GX", os.path.join(la, "Programs", "Opera GX", "opera.exe")),
        ("Opera", os.path.join(la, "Programs", "Opera", "opera.exe")),
        ("Vivaldi", os.path.join(la, "Vivaldi", "Application", "vivaldi.exe")),
        ("Vivaldi", os.path.join(pf, "Vivaldi", "Application", "vivaldi.exe")),
        ("Zen Browser", os.path.join(pf, "Zen Browser", "zen.exe")),
        ("Zen Browser", os.path.join(la, "Programs", "Zen Browser", "zen.exe")),
        ("LibreWolf", os.path.join(pf, "LibreWolf", "librewolf.exe")),
        ("Floorp", os.path.join(pf, "Ablaze Floorp", "floorp.exe")),
        ("Waterfox", os.path.join(pf, "Waterfox", "waterfox.exe")),
    )
    for label, path in known_candidates:
        _add(label, path)

    found.sort(key=lambda item: item["name"].lower())
    return found


def open_web_url(url: str, settings: dict = None) -> bool:
    from PySide6.QtCore import QUrl
    from PySide6.QtGui import QDesktopServices
    from security_policy import is_safe_local_executable, is_safe_web_url

    ok_u, safe_u = is_safe_web_url(url)
    if not ok_u:
        return False
    bpath = str((settings or {}).get("preferred_browser_path") or "").strip()
    if bpath:
        ok_b, safe_b = is_safe_local_executable(bpath)
        if ok_b:
            try:
                subprocess.Popen([safe_b, safe_u], shell=False)
                return True
            except OSError:
                pass
    return bool(QDesktopServices.openUrl(QUrl(safe_u)))
