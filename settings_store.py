import getpass
import json
import os
import shutil
from security_policy import is_safe_aumid, is_safe_local_executable, is_safe_web_url, validate_hex_color

APP_DATA_DIR = os.path.join(os.environ.get("APPDATA") or os.path.expanduser("~"), "Vesper")
LEGACY_VELA_DATA_DIR = os.path.join(os.environ.get("APPDATA") or os.path.expanduser("~"), "VelaLiquid")
SETTINGS_PATH = os.path.join(APP_DATA_DIR, "settings.json")
ICON_CACHE_DIR = os.path.join(APP_DATA_DIR, "icon_cache")
CLIP_CACHE_DIR = os.path.join(APP_DATA_DIR, "clip_cache")


def detect_default_music_player():
    local = os.environ.get("LOCALAPPDATA", "")
    roaming = os.environ.get("APPDATA", "")
    pf = os.environ.get("ProgramFiles", r"C:\Program Files")
    pf86 = os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")

    candidates = [
        ("MusicBee", os.path.join(pf86, "MusicBee", "MusicBee.exe")),
        ("MusicBee", os.path.join(pf, "MusicBee", "MusicBee.exe")),
        ("Spotify", os.path.join(roaming, "Spotify", "Spotify.exe")),
        ("Spotify", os.path.join(local, "Spotify", "Spotify.exe")),
        ("AIMP", os.path.join(pf86, "AIMP", "AIMP.exe")),
        ("foobar2000", os.path.join(pf, "foobar2000", "foobar2000.exe")),
        ("foobar2000", os.path.join(pf86, "foobar2000", "foobar2000.exe")),
        ("VLC", os.path.join(pf, "VideoLAN", "VLC", "vlc.exe")),
        ("VLC", os.path.join(pf86, "VideoLAN", "VLC", "vlc.exe")),
    ]
    for name, path in candidates:
        if os.path.isfile(path):
            return name, path
    return "", ""


def default_dock_apps():
    sys_root = os.environ.get("SystemRoot", r"C:\Windows")
    pf = os.environ.get("ProgramFiles", r"C:\Program Files")
    pf86 = os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")
    local = os.environ.get("LOCALAPPDATA", "")

    candidates = [
        ("Brave", os.path.join(pf, "BraveSoftware", "Brave-Browser", "Application", "brave.exe")),
        ("Brave", os.path.join(local, "BraveSoftware", "Brave-Browser", "Application", "brave.exe")),
        ("Chrome", os.path.join(pf, "Google", "Chrome", "Application", "chrome.exe")),
        ("Edge", os.path.join(pf86, "Microsoft", "Edge", "Application", "msedge.exe")),
        ("VS Code", os.path.join(local, "Programs", "Microsoft VS Code", "Code.exe")),
        ("Terminal", os.path.join(local, "Microsoft", "WindowsApps", "wt.exe")),
        ("Notepad", os.path.join(sys_root, "System32", "notepad.exe")),
    ]
    found = []
    seen = set()
    for name, path in candidates:
        if name in seen or not os.path.isfile(path):
            continue
        seen.add(name)
        auto_aumid = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App" if os.path.basename(path).lower() == "wt.exe" else ""
        found.append({"name": name, "path": path, "aumid": auto_aumid, "icon_path": "", "args": ""})
        if len(found) >= 5:
            break
    return found


def default_favorite_apps():
    base = [
        {"name": "YouTube", "path": "", "aumid": "", "url": "https://www.youtube.com", "icon_path": "", "args": ""},
        {"name": "ChatGPT", "path": "", "aumid": "", "url": "https://chatgpt.com", "icon_path": "", "args": ""},
        {"name": "Google", "path": "", "aumid": "", "url": "https://www.google.com", "icon_path": "", "args": ""},
    ]
    for app in default_dock_apps()[:3]:
        base.append(dict(app))
    return base


def default_settings():
    music_name, music_path = detect_default_music_player()
    return {
        "theme_preset": "acid_mint",
        "custom_accent": "",
        "glass_opacity": 196,
        "widget_opacity": -1,
        "glass_radius": 18,
        "glass_sheen": True,
        "ui_animations": True,
        "lyrics_animations": True,
        "lyrics_click_seek": True,
        "lyrics_offset_ms": 0,
        "dock_style": "pills",
        "dock_magnify": True,
        "dock_show_search": True,
        "dock_show_notes": True,
        "dock_show_color_picker": True,
        "dock_show_snip": True,
        "dock_show_widget_lock": True,
        "quick_notes_text": "",
        "show_island": True,
        "show_dock": True,
        "show_widgets": True,
        "autostart_enabled": False,
        "auto_check_updates": True,
        "onboarding_done": False,
        "preferred_browser_name": "",
        "preferred_browser_path": "",
        "auto_hide_fullscreen": True,
        "island_hidden_handle": False,
        "online_media_enrichment": True,
        "detect_web_media": True,
        "island_show_lyrics": True,
        "island_show_seek": True,
        "island_show_clipboard": True,
        "island_show_pomodoro": True,
        "island_surface_style": "solid",
        "island_bg_color": "",
        "widget_surface_style": "glass",
        "widget_bg_color": "",
        "widget_tile_styles": {},
        "dock_surface_style": "glass",
        "dock_bg_color": "",
        "widgets_topmost": False,
        "widgets_locked": False,
        "widget_layout_mode": "snap",
        "widgets_x": -1,
        "widgets_y": -1,
        "music_player_name": music_name,
        "music_player_path": music_path,
        "widget_clock": True,
        "widget_system": True,
        "widget_media": True,
        "widget_battery": True,
        "widget_weather": True,
        "widget_calendar": True,
        "widget_todo": True,
        "widget_favorites": True,
        "widget_search_bar": True,
        "search_greeting_name": (getpass.getuser() or "User")[:24],
        "favorite_apps": default_favorite_apps(),
        "weather_enabled": True,
        "weather_city": "",
        "weather_lat": None,
        "weather_lon": None,
        "widget_layouts": {},
        "dock_overlay_taskbar": True,
        "dock_auto_hide_win_taskbar": True,
        "dock_replace_win_taskbar": True,
        "dock_dodge_windows": True,
        "dock_width_percent": 100,
        "dock_height_px": 52,
        "dock_show_clock": True,
        "dock_show_weather": True,
        "dock_show_battery": True,
        "dock_show_cpu": True,
        "dock_show_gpu": True,
        "dock_show_ram": True,
        "dock_show_explorer": True,
        "dock_show_music_jump": True,
        "dock_show_running_apps": True,
        "dock_running_collapsed": False,
        "dock_show_clipboard": True,
        "dock_show_audio_hub": True,
        "dock_apps": default_dock_apps(),
        "clipboard_items": [],
        "todos_by_date": {},
        "todo_default_icon": "task",
        "todo_color_far": "#38BDF8",
        "todo_color_soon": "#F59E0B",
        "todo_color_urgent": "#F43F5E",
        "todo_urgent_days": 1,
        "todo_soon_days": 3,
        "todo_notify_enabled": True,
        "todo_show_banner": True,
        "ext_cal_enabled": False,
        "ext_cal_name": "Kalender Lain",
        "ext_cal_source": "",
        "ext_cal_color": "#2DD4BF",
    }


def _migrate_legacy_vela_data_if_needed():
    if os.path.isfile(SETTINGS_PATH):
        return
    legacy_settings = os.path.join(LEGACY_VELA_DATA_DIR, "settings.json")
    if not os.path.isfile(legacy_settings):
        return
    try:
        os.makedirs(APP_DATA_DIR, exist_ok=True)
        shutil.copy2(legacy_settings, SETTINGS_PATH)
        for sub in ("icon_cache", "clip_cache"):
            src_sub = os.path.join(LEGACY_VELA_DATA_DIR, sub)
            dst_sub = os.path.join(APP_DATA_DIR, sub)
            if os.path.isdir(src_sub) and not os.path.exists(dst_sub):
                shutil.copytree(src_sub, dst_sub)
    except OSError:
        pass


def load_settings():
    _migrate_legacy_vela_data_if_needed()
    defaults = default_settings()
    if not os.path.isfile(SETTINGS_PATH):
        save_settings(defaults)
        return defaults
    try:
        with open(SETTINGS_PATH, "r", encoding="utf-8") as fh:
            data = json.load(fh)
        if not isinstance(data, dict):
            return defaults
        merged = dict(defaults)
        for key, default_val in defaults.items():
            if key not in data:
                continue
            val = data[key]
            if key in ("dock_apps", "favorite_apps") and isinstance(val, list):
                valid_img_exts = {".png", ".jpg", ".jpeg", ".webp", ".bmp", ".ico"}
                clean = []
                for item in val:
                    if not isinstance(item, dict):
                        continue
                    aumid = str(item.get("aumid", "")).strip()
                    url = str(item.get("url", "")).strip()
                    path = str(item.get("path", "")).strip()
                    raw_ico = str(item.get("icon_path", "")).strip()
                    icon_path = raw_ico if (raw_ico and os.path.isfile(raw_ico) and os.path.splitext(raw_ico)[1].lower() in valid_img_exts) else ""
                    name = str(item.get("name", "App"))[:48]
                    if url:
                        ok_u, safe_u = is_safe_web_url(url)
                        if ok_u:
                            clean.append({"name": name, "path": "", "aumid": "", "url": safe_u, "icon_path": icon_path, "args": ""})
                        continue
                    if aumid and is_safe_aumid(aumid):
                        clean.append({"name": name, "path": "", "aumid": aumid, "url": "", "icon_path": icon_path, "args": ""})
                        continue
                    ok, safe_exe = is_safe_local_executable(path)
                    if ok:
                        stem = os.path.splitext(os.path.basename(safe_exe))[0].lower()
                        auto_aumid = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App" if stem in ("wt", "windowsterminal") else ""
                        clean.append({
                            "name": name,
                            "path": safe_exe,
                            "aumid": auto_aumid,
                            "url": "",
                            "icon_path": icon_path,
                            "args": str(item.get("args", ""))[:260],
                        })
                merged[key] = clean
            elif key == "clipboard_items" and isinstance(val, list):
                clips = []
                for item in val[:10]:
                    if not isinstance(item, dict):
                        continue
                    kind = item.get("kind", "")
                    content = str(item.get("content", ""))
                    if kind not in ("file", "text", "image") or not content:
                        continue
                    if kind in ("file", "image") and not os.path.exists(content):
                        continue
                    clips.append({
                        "id": str(item.get("id", ""))[:32],
                        "kind": kind,
                        "label": str(item.get("label", ""))[:80],
                        "content": content[:2000],
                        "pinned": bool(item.get("pinned", False)),
                        "ts": str(item.get("ts", ""))[:16],
                    })
                merged["clipboard_items"] = clips
            elif key == "todos_by_date" and isinstance(val, dict):
                valid_icons = {"task", "star", "flag", "bolt", "book", "briefcase", "bell", "heart"}
                clean_todos = {}
                for date_key, entries in val.items():
                    if not isinstance(date_key, str) or len(date_key) != 10 or not isinstance(entries, list):
                        continue
                    rows = []
                    for entry in entries[:30]:
                        if isinstance(entry, dict) and entry.get("text"):
                            ic = str(entry.get("icon", "")).strip().lower()
                            rows.append({
                                "id": str(entry.get("id", ""))[:32],
                                "text": str(entry.get("text", ""))[:120],
                                "done": bool(entry.get("done", False)),
                                "icon": ic if ic in valid_icons else "",
                            })
                    if rows:
                        clean_todos[date_key] = rows
                merged["todos_by_date"] = clean_todos
            elif key == "todo_default_icon":
                ic = str(val).strip().lower()
                merged[key] = ic if ic in {"task", "star", "flag", "bolt", "book", "briefcase", "bell", "heart"} else "task"
            elif key in ("todo_color_far", "todo_color_soon", "todo_color_urgent", "ext_cal_color"):
                hx = validate_hex_color(str(val))
                merged[key] = hx if hx else defaults[key]
            elif key == "ext_cal_name" and isinstance(val, str):
                merged[key] = val.strip()[:36] or defaults[key]
            elif key == "search_greeting_name" and isinstance(val, str):
                merged[key] = val.strip()[:24] or defaults[key]
            elif key == "preferred_browser_name" and isinstance(val, str):
                merged[key] = val.strip()[:48]
            elif key == "preferred_browser_path" and isinstance(val, str):
                raw_bp = val.strip()
                if raw_bp:
                    ok_bp, safe_bp = is_safe_local_executable(raw_bp)
                    merged[key] = safe_bp if ok_bp else ""
                else:
                    merged[key] = ""
            elif key == "ext_cal_source" and isinstance(val, str):
                merged[key] = val.strip()[:600]
            elif key == "todo_urgent_days" and isinstance(val, int):
                merged[key] = max(0, min(3, val))
            elif key == "todo_soon_days" and isinstance(val, int):
                merged[key] = max(2, min(14, val))
            elif key == "custom_accent":
                merged[key] = validate_hex_color(str(val))
            elif key in ("island_surface_style", "widget_surface_style", "dock_surface_style") and val in ("solid", "glass"):
                merged[key] = val
            elif key in ("island_bg_color", "widget_bg_color", "dock_bg_color"):
                merged[key] = validate_hex_color(str(val))
            elif key == "widget_tile_styles" and isinstance(val, dict):
                valid_tiles = {"clock", "weather", "system", "media", "battery", "calendar", "favorites", "searchbar"}
                clean_ts = {}
                for tk, spec in val.items():
                    if tk in valid_tiles and isinstance(spec, dict):
                        st = str(spec.get("style") or "").strip().lower()
                        st = st if st in ("solid", "glass") else ""
                        col = validate_hex_color(str(spec.get("color") or ""))
                        if st or col:
                            clean_ts[tk] = {"style": st, "color": col}
                merged["widget_tile_styles"] = clean_ts
            elif key == "glass_opacity" and isinstance(val, int) and not isinstance(val, bool):
                merged[key] = max(0, min(255, val))
            elif key == "widget_opacity" and isinstance(val, int) and not isinstance(val, bool):
                merged[key] = -1 if val < 0 else max(0, min(255, val))
            elif key == "glass_radius" and isinstance(val, int):
                merged[key] = max(8, min(26, val))
            elif key == "lyrics_offset_ms" and isinstance(val, int) and not isinstance(val, bool):
                merged[key] = max(-2000, min(2000, val))
            elif key == "dock_style" and val in ("pills", "bar", "capsule"):
                merged[key] = val
            elif key == "widget_layout_mode" and val in ("free", "locked", "snap"):
                merged[key] = val
            elif key == "quick_notes_text" and isinstance(val, str):
                merged[key] = val[:8000]
            elif key == "dock_width_percent" and isinstance(val, int):
                merged[key] = max(50, min(100, val))
            elif key == "dock_height_px" and isinstance(val, int):
                merged[key] = max(44, min(78, val))
            elif key == "weather_lat":
                merged[key] = round(float(val), 4) if isinstance(val, (int, float)) and -90.0 <= float(val) <= 90.0 else None
            elif key == "weather_lon":
                merged[key] = round(float(val), 4) if isinstance(val, (int, float)) and -180.0 <= float(val) <= 180.0 else None
            elif key == "widget_layouts" and isinstance(val, dict):
                clean_lay = {}
                for wk, rect in val.items():
                    if isinstance(wk, str) and isinstance(rect, dict):
                        entry = {}
                        for f in ("x", "y", "w", "h"):
                            if isinstance(rect.get(f), int):
                                entry[f] = rect[f]
                        if entry:
                            clean_lay[wk[:24]] = entry
                merged["widget_layouts"] = clean_lay
            elif isinstance(val, type(default_val)):
                merged[key] = val

        if not merged.get("music_player_path"):
            m_name, m_path = detect_default_music_player()
            if m_path:
                merged["music_player_name"] = m_name
                merged["music_player_path"] = m_path
        return merged
    except (OSError, ValueError, TypeError):
        return defaults


def save_settings(settings: dict):
    try:
        os.makedirs(APP_DATA_DIR, exist_ok=True)
        tmp = SETTINGS_PATH + ".tmp"
        with open(tmp, "w", encoding="utf-8") as fh:
            json.dump(settings, fh, indent=2, ensure_ascii=False)
        os.replace(tmp, SETTINGS_PATH)
    except OSError:
        pass


PROFILE_EXPORT_KEYS = (
    "theme_preset",
    "custom_accent",
    "glass_opacity",
    "widget_opacity",
    "glass_radius",
    "glass_sheen",
    "ui_animations",
    "lyrics_animations",
    "lyrics_click_seek",
    "lyrics_offset_ms",
    "dock_style",
    "dock_magnify",
    "dock_width_percent",
    "dock_height_px",
    "dock_overlay_taskbar",
    "dock_auto_hide_win_taskbar",
    "dock_replace_win_taskbar",
    "dock_dodge_windows",
    "dock_show_search",
    "dock_show_notes",
    "dock_show_color_picker",
    "dock_show_snip",
    "dock_show_widget_lock",
    "dock_show_clock",
    "dock_show_weather",
    "dock_show_battery",
    "dock_show_cpu",
    "dock_show_gpu",
    "dock_show_ram",
    "dock_show_explorer",
    "dock_show_music_jump",
    "dock_show_running_apps",
    "dock_show_clipboard",
    "dock_show_audio_hub",
    "show_island",
    "show_dock",
    "show_widgets",
    "auto_hide_fullscreen",
    "island_show_lyrics",
    "island_show_seek",
    "island_show_clipboard",
    "island_show_pomodoro",
    "island_surface_style",
    "island_bg_color",
    "widget_surface_style",
    "widget_bg_color",
    "widget_tile_styles",
    "dock_surface_style",
    "dock_bg_color",
    "widget_layout_mode",
    "widget_clock",
    "widget_system",
    "widget_media",
    "widget_battery",
    "widget_weather",
    "widget_calendar",
    "widget_todo",
    "widget_favorites",
    "widget_search_bar",
    "search_greeting_name",
    "todo_default_icon",
    "todo_color_far",
    "todo_color_soon",
    "todo_color_urgent",
    "todo_urgent_days",
    "todo_soon_days",
    "todo_notify_enabled",
    "todo_show_banner",
    "ext_cal_color",
)


def export_profile_to_file(settings: dict, file_path: str):
    payload = {"vesper_profile_version": 1, "settings": {}}
    for k in PROFILE_EXPORT_KEYS:
        if k in settings:
            payload["settings"][k] = settings[k]
    try:
        with open(file_path, "w", encoding="utf-8") as fh:
            json.dump(payload, fh, indent=2, ensure_ascii=False)
        return True, f"Profil berhasil diekspor ({len(payload['settings'])} pengaturan) ke {os.path.basename(file_path)}."
    except OSError:
        return False, "Gagal menyimpan file profil ke lokasi tersebut."


def import_profile_from_file(target_settings: dict, file_path: str):
    if not os.path.isfile(file_path) or os.path.getsize(file_path) > 256 * 1024:
        return False, "File profil tidak valid atau terlalu besar."
    try:
        with open(file_path, "r", encoding="utf-8") as fh:
            raw = json.load(fh)
        valid_ver = raw.get("vesper_profile_version") == 1 or raw.get("vela_profile_version") == 1
        if not isinstance(raw, dict) or not valid_ver or not isinstance(raw.get("settings"), dict):
            return False, "Format file bukan profil Vesper v1 (.json)."
        incoming = raw["settings"]
        defaults = default_settings()
        valid_icons = {"task", "star", "flag", "bolt", "book", "briefcase", "bell", "heart"}
        applied = 0
        for k in PROFILE_EXPORT_KEYS:
            if k not in incoming:
                continue
            v = incoming[k]
            dv = defaults[k]
            if k in ("custom_accent", "island_bg_color", "widget_bg_color", "dock_bg_color", "todo_color_far", "todo_color_soon", "todo_color_urgent", "ext_cal_color"):
                hx = validate_hex_color(str(v))
                target_settings[k] = hx if hx else ("" if k in ("custom_accent", "island_bg_color", "widget_bg_color", "dock_bg_color") else dv)
            elif k in ("island_surface_style", "widget_surface_style", "dock_surface_style") and v in ("solid", "glass"):
                target_settings[k] = v
            elif k == "widget_tile_styles" and isinstance(v, dict):
                valid_tiles = {"clock", "weather", "system", "media", "battery", "calendar", "favorites", "searchbar"}
                clean_ts = {}
                for tk, spec in v.items():
                    if tk in valid_tiles and isinstance(spec, dict):
                        st = str(spec.get("style") or "").strip().lower()
                        st = st if st in ("solid", "glass") else ""
                        col = validate_hex_color(str(spec.get("color") or ""))
                        if st or col:
                            clean_ts[tk] = {"style": st, "color": col}
                target_settings[k] = clean_ts
            elif k == "glass_opacity" and isinstance(v, int) and not isinstance(v, bool):
                target_settings[k] = max(0, min(255, v))
            elif k == "widget_opacity" and isinstance(v, int) and not isinstance(v, bool):
                target_settings[k] = -1 if v < 0 else max(0, min(255, v))
            elif k == "glass_radius" and isinstance(v, int):
                target_settings[k] = max(8, min(26, v))
            elif k == "lyrics_offset_ms" and isinstance(v, int) and not isinstance(v, bool):
                target_settings[k] = max(-2000, min(2000, v))
            elif k == "dock_style" and v in ("pills", "bar", "capsule"):
                target_settings[k] = v
            elif k == "widget_layout_mode" and v in ("free", "locked", "snap"):
                target_settings[k] = v
            elif k == "dock_width_percent" and isinstance(v, int):
                target_settings[k] = max(50, min(100, v))
            elif k == "dock_height_px" and isinstance(v, int):
                target_settings[k] = max(44, min(78, v))
            elif k == "todo_default_icon" and str(v) in valid_icons:
                target_settings[k] = str(v)
            elif k == "todo_urgent_days" and isinstance(v, int):
                target_settings[k] = max(0, min(3, v))
            elif k == "todo_soon_days" and isinstance(v, int):
                target_settings[k] = max(2, min(14, v))
            elif k == "search_greeting_name" and isinstance(v, str):
                target_settings[k] = v.strip()[:24] or dv
            elif isinstance(v, type(dv)):
                target_settings[k] = v
            else:
                continue
            applied += 1
        if applied == 0:
            return False, "Tidak ada pengaturan yang cocok di dalam file profil."
        return True, f"Berhasil memuat {applied} pengaturan profil."
    except Exception:
        return False, "Gagal membaca file profil JSON."
