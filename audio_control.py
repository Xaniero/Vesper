import ctypes
from ctypes import wintypes
import os
from win32_native import (
    CLSID_MMDeviceEnumerator,
    GUID,
    GUID_NULL,
    IID_IMMDeviceEnumerator,
    _com_release,
    _make_guid,
    _vtable_fn,
    kernel32,
    ole32,
)

DEVICE_STATE_ACTIVE = 0x00000001
E_RENDER = 0
E_CAPTURE = 1
STGM_READ = 0
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000

CLSID_PolicyConfigClient = _make_guid(0x870AF99C, 0x171D, 0x4F9E, [0xAF, 0x0D, 0xE6, 0x3D, 0xF4, 0x0C, 0x2B, 0xC9])
IID_IPolicyConfig = _make_guid(0xF8679F50, 0x850A, 0x41CF, [0x9C, 0x72, 0x43, 0x0F, 0x29, 0x02, 0x90, 0xC8])
IID_IAudioSessionManager2 = _make_guid(0x77AA99A0, 0x1BD6, 0x484F, [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F])
IID_IAudioSessionControl2 = _make_guid(0xBFB7FF88, 0x7239, 0x4FC9, [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D])
IID_ISimpleAudioVolume = _make_guid(0x87CE5498, 0x68D6, 0x44E5, [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8])

ole32.CoTaskMemFree.argtypes = [ctypes.c_void_p]
ole32.CoTaskMemFree.restype = None
ole32.PropVariantClear.argtypes = [ctypes.c_void_p]
ole32.PropVariantClear.restype = ctypes.c_long


class PROPERTYKEY(ctypes.Structure):
    _fields_ = [("fmtid", GUID), ("pid", wintypes.DWORD)]


class PROPVARIANT(ctypes.Structure):
    _fields_ = [
        ("vt", wintypes.WORD),
        ("wReserved1", wintypes.WORD),
        ("wReserved2", wintypes.WORD),
        ("wReserved3", wintypes.WORD),
        ("pwszVal", ctypes.c_void_p),
        ("pad", ctypes.c_void_p),
    ]


PKEY_Device_FriendlyName = PROPERTYKEY(
    _make_guid(0xA45C254E, 0xDF1C, 0x4EFD, [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0]),
    14,
)


def _get_process_exe_path(pid: int) -> str:
    if pid <= 0:
        return ""
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return ""
    try:
        buf = ctypes.create_unicode_buffer(1024)
        size = wintypes.DWORD(1024)
        if kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size)):
            return buf.value
    finally:
        kernel32.CloseHandle(handle)
    return ""


def _read_device_id(device_ptr) -> str:
    id_ptr = ctypes.c_void_p()
    get_id = _vtable_fn(device_ptr, 5, ctypes.c_long, ctypes.POINTER(ctypes.c_void_p))
    if get_id(device_ptr, ctypes.byref(id_ptr)) == 0 and id_ptr.value:
        try:
            return ctypes.wstring_at(id_ptr.value)
        finally:
            ole32.CoTaskMemFree(id_ptr)
    return ""


def _read_device_name(device_ptr) -> str:
    store = ctypes.c_void_p()
    open_store = _vtable_fn(device_ptr, 4, ctypes.c_long, wintypes.DWORD, ctypes.POINTER(ctypes.c_void_p))
    if open_store(device_ptr, STGM_READ, ctypes.byref(store)) != 0 or not store.value:
        return "Audio Device"
    try:
        pv = PROPVARIANT()
        get_val = _vtable_fn(store, 5, ctypes.c_long, ctypes.POINTER(PROPERTYKEY), ctypes.POINTER(PROPVARIANT))
        if get_val(store, ctypes.byref(PKEY_Device_FriendlyName), ctypes.byref(pv)) == 0:
            try:
                if pv.vt == 31 and pv.pwszVal:
                    return ctypes.wstring_at(pv.pwszVal)
            finally:
                ole32.PropVariantClear(ctypes.byref(pv))
    finally:
        _com_release(store)
    return "Audio Device"


def _create_enumerator():
    ole32.CoInitializeEx(None, 0x2)
    enumerator = ctypes.c_void_p()
    hr = ole32.CoCreateInstance(
        ctypes.byref(CLSID_MMDeviceEnumerator),
        None,
        23,
        ctypes.byref(IID_IMMDeviceEnumerator),
        ctypes.byref(enumerator),
    )
    if hr != 0 or not enumerator.value:
        return None
    return enumerator


def list_audio_devices(data_flow: int):
    enumerator = _create_enumerator()
    if not enumerator:
        return []
    collection = ctypes.c_void_p()
    default_dev = ctypes.c_void_p()
    devices = []
    try:
        default_id = ""
        get_def = _vtable_fn(enumerator, 4, ctypes.c_long, ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p))
        if get_def(enumerator, data_flow, 0, ctypes.byref(default_dev)) == 0 and default_dev.value:
            default_id = _read_device_id(default_dev)

        enum_fn = _vtable_fn(enumerator, 3, ctypes.c_long, ctypes.c_int, wintypes.DWORD, ctypes.POINTER(ctypes.c_void_p))
        if enum_fn(enumerator, data_flow, DEVICE_STATE_ACTIVE, ctypes.byref(collection)) != 0 or not collection.value:
            return []

        count = wintypes.UINT(0)
        get_cnt = _vtable_fn(collection, 3, ctypes.c_long, ctypes.POINTER(wintypes.UINT))
        if get_cnt(collection, ctypes.byref(count)) != 0:
            return []

        item_fn = _vtable_fn(collection, 4, ctypes.c_long, wintypes.UINT, ctypes.POINTER(ctypes.c_void_p))
        for i in range(count.value):
            dev = ctypes.c_void_p()
            if item_fn(collection, i, ctypes.byref(dev)) == 0 and dev.value:
                try:
                    dev_id = _read_device_id(dev)
                    name = _read_device_name(dev)
                    devices.append({
                        "id": dev_id,
                        "name": name,
                        "is_default": (dev_id == default_id and bool(dev_id)),
                    })
                finally:
                    _com_release(dev)
    except Exception:
        return []
    finally:
        _com_release(default_dev)
        _com_release(collection)
        _com_release(enumerator)
    return devices


def set_default_audio_device(device_id: str) -> bool:
    if not device_id:
        return False
    ole32.CoInitializeEx(None, 0x2)
    policy = ctypes.c_void_p()
    try:
        hr = ole32.CoCreateInstance(
            ctypes.byref(CLSID_PolicyConfigClient),
            None,
            23,
            ctypes.byref(IID_IPolicyConfig),
            ctypes.byref(policy),
        )
        if hr != 0 or not policy.value:
            return False
        set_def = _vtable_fn(policy, 13, ctypes.c_long, wintypes.LPCWSTR, ctypes.c_int)
        ok = True
        for role in (0, 1, 2):
            if set_def(policy, device_id, role) != 0:
                ok = False
        return ok
    except Exception:
        return False
    finally:
        _com_release(policy)


def _iter_audio_sessions():
    enumerator = _create_enumerator()
    if not enumerator:
        return
    device = ctypes.c_void_p()
    mgr = ctypes.c_void_p()
    sess_enum = ctypes.c_void_p()
    try:
        get_def = _vtable_fn(enumerator, 4, ctypes.c_long, ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p))
        if get_def(enumerator, E_RENDER, 0, ctypes.byref(device)) != 0 or not device.value:
            return
        activate = _vtable_fn(
            device, 3, ctypes.c_long,
            ctypes.POINTER(GUID), wintypes.DWORD, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p),
        )
        if activate(device, ctypes.byref(IID_IAudioSessionManager2), 23, None, ctypes.byref(mgr)) != 0 or not mgr.value:
            return
        get_enum = _vtable_fn(mgr, 5, ctypes.c_long, ctypes.POINTER(ctypes.c_void_p))
        if get_enum(mgr, ctypes.byref(sess_enum)) != 0 or not sess_enum.value:
            return
        cnt = ctypes.c_int(0)
        get_cnt = _vtable_fn(sess_enum, 3, ctypes.c_long, ctypes.POINTER(ctypes.c_int))
        if get_cnt(sess_enum, ctypes.byref(cnt)) != 0:
            return
        get_sess = _vtable_fn(sess_enum, 4, ctypes.c_long, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p))
        for i in range(cnt.value):
            ctrl = ctypes.c_void_p()
            if get_sess(sess_enum, i, ctypes.byref(ctrl)) != 0 or not ctrl.value:
                continue
            ctrl2 = ctypes.c_void_p()
            vol = ctypes.c_void_p()
            try:
                qi = _vtable_fn(ctrl, 0, ctypes.c_long, ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p))
                if qi(ctrl, ctypes.byref(IID_IAudioSessionControl2), ctypes.byref(ctrl2)) != 0 or not ctrl2.value:
                    continue
                if qi(ctrl, ctypes.byref(IID_ISimpleAudioVolume), ctypes.byref(vol)) != 0 or not vol.value:
                    continue
                yield ctrl, ctrl2, vol
            finally:
                _com_release(vol)
                _com_release(ctrl2)
                _com_release(ctrl)
    finally:
        _com_release(sess_enum)
        _com_release(mgr)
        _com_release(device)
        _com_release(enumerator)


def list_app_audio_sessions():
    own_pid = os.getpid()
    by_key = {}
    for ctrl, ctrl2, vol in _iter_audio_sessions():
        state = ctypes.c_int(0)
        _vtable_fn(ctrl, 3, ctypes.c_long, ctypes.POINTER(ctypes.c_int))(ctrl, ctypes.byref(state))
        if state.value == 2:
            continue
        pid = wintypes.DWORD(0)
        _vtable_fn(ctrl2, 14, ctypes.c_long, ctypes.POINTER(wintypes.DWORD))(ctrl2, ctypes.byref(pid))
        is_sys = (pid.value == 0) or (_vtable_fn(ctrl2, 15, ctypes.c_long)(ctrl2) == 0)
        if pid.value == own_pid:
            continue
        if is_sys or pid.value == 0:
            key, name, exe_path = "system_sounds", "System Sounds", ""
        else:
            exe_path = _get_process_exe_path(pid.value)
            if not exe_path:
                continue
            base = os.path.splitext(os.path.basename(exe_path))[0]
            key = base.lower()
            name = base[:1].upper() + base[1:]

        level = ctypes.c_float(1.0)
        _vtable_fn(vol, 4, ctypes.c_long, ctypes.POINTER(ctypes.c_float))(vol, ctypes.byref(level))
        muted = wintypes.BOOL(False)
        _vtable_fn(vol, 6, ctypes.c_long, ctypes.POINTER(wintypes.BOOL))(vol, ctypes.byref(muted))

        existing = by_key.get(key)
        if existing is None or state.value == 1:
            by_key[key] = {
                "key": key,
                "name": name,
                "exe_path": exe_path,
                "volume": int(round(max(0.0, min(1.0, float(level.value))) * 100.0)),
                "muted": bool(muted.value),
                "active": (state.value == 1),
            }

    sessions = list(by_key.values())
    sessions.sort(key=lambda s: (0 if s["active"] else 1, 1 if s["key"] == "system_sounds" else 0, s["name"].lower()))
    return sessions


def get_active_audio_app_name() -> str:
    for s in list_app_audio_sessions():
        if s["active"] and s["key"] != "system_sounds":
            return s["name"]
    return ""


def set_app_session_volume(app_key: str, percent: int):
    scalar = max(0.0, min(1.0, percent / 100.0))
    for _ctrl, ctrl2, vol in _iter_audio_sessions():
        pid = wintypes.DWORD(0)
        _vtable_fn(ctrl2, 14, ctypes.c_long, ctypes.POINTER(wintypes.DWORD))(ctrl2, ctypes.byref(pid))
        is_sys = (pid.value == 0) or (_vtable_fn(ctrl2, 15, ctypes.c_long)(ctrl2) == 0)
        exe = "" if is_sys else _get_process_exe_path(pid.value)
        key = "system_sounds" if (is_sys or not exe) else os.path.splitext(os.path.basename(exe))[0].lower()
        if key == app_key:
            _vtable_fn(vol, 3, ctypes.c_long, ctypes.c_float, ctypes.POINTER(GUID))(vol, ctypes.c_float(scalar), ctypes.byref(GUID_NULL))


def set_app_session_mute(app_key: str, muted: bool):
    for _ctrl, ctrl2, vol in _iter_audio_sessions():
        pid = wintypes.DWORD(0)
        _vtable_fn(ctrl2, 14, ctypes.c_long, ctypes.POINTER(wintypes.DWORD))(ctrl2, ctypes.byref(pid))
        is_sys = (pid.value == 0) or (_vtable_fn(ctrl2, 15, ctypes.c_long)(ctrl2) == 0)
        exe = "" if is_sys else _get_process_exe_path(pid.value)
        key = "system_sounds" if (is_sys or not exe) else os.path.splitext(os.path.basename(exe))[0].lower()
        if key == app_key:
            _vtable_fn(vol, 5, ctypes.c_long, wintypes.BOOL, ctypes.POINTER(GUID))(vol, wintypes.BOOL(bool(muted)), ctypes.byref(GUID_NULL))
