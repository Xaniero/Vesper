import asyncio
from dataclasses import dataclass, field
import json
import os
import re
import tempfile
import threading
import time
import unicodedata
import urllib.parse
import urllib.request

from audio_control import list_app_audio_sessions
from security_policy import is_safe_https_url
from win32_native import (
    APPCOMMAND_MEDIA_NEXTTRACK,
    APPCOMMAND_MEDIA_PLAY_PAUSE,
    APPCOMMAND_MEDIA_PREVIOUSTRACK,
    VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK,
    find_app_window,
    list_open_taskbar_windows,
    send_app_media_command,
    send_global_media_key,
)

try:
    from winrt.windows.media.control import (
        GlobalSystemMediaTransportControlsSessionManager as MediaManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    )
    HAS_WINRT = True
except Exception:
    HAS_WINRT = False

try:
    from winrt.windows.storage.streams import DataReader
    HAS_STREAMS = True
except Exception:
    HAS_STREAMS = False

LRC_LINE_RE = re.compile(r"\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]\s*(.*)")
LRC_OFFSET_RE = re.compile(r"^\[offset\s*:\s*([+-]?\d+)\s*\]$", re.IGNORECASE)
ALLOWED_ART_HOSTS = ("itunes.apple.com", "*.mzstatic.com")
ALLOWED_LYRIC_HOSTS = ("lrclib.net",)
MAX_ART_BYTES = 512 * 1024
MAX_JSON_BYTES = 1024 * 1024
BROWSER_KEYS = ("brave", "chrome", "msedge", "firefox", "opera", "vivaldi", "arc", "zen", "waterfox")
DESKTOP_PLAYER_KEYS = (
    "foobar2000", "foobar", "musicbee", "aimp", "vlc", "winamp",
    "mediamonkey", "potplayer", "potplayermini", "potplayermini64",
    "dopamine", "strawberry", "clementine", "qmmp", "audacious", "mpv",
)
ARTIST_FIRST_PLAYERS = ("foobar", "aimp", "vlc", "winamp", "potplayer", "mediamonkey", "mpv", "strawberry", "clementine", "qmmp", "audacious")
AUDIO_EXT_RE = re.compile(r"\.(flac|mp3|m4a|opus|ogg|wav|aac|alac|wma|ape|wv|dsf|dff)$", re.IGNORECASE)
LEADING_TRACK_NUM_RE = re.compile(r"^\d{1,3}\s*(?:\.|-|\))\s+")
FOOBAR_BRIDGE_STATE = os.path.join(tempfile.gettempdir(), "vesper_fb2k_state.json")
FOOBAR_BRIDGE_CMD = os.path.join(tempfile.gettempdir(), "vesper_fb2k_cmd.json")
FOOBAR_BRIDGE_LYRICS = os.path.join(tempfile.gettempdir(), "vesper_fb2k_lyrics.json")
_FB_LYRICS_CACHE = {"mtime": -1.0, "data": None}


def _read_foobar_bridge_lyrics():
    try:
        if not os.path.isfile(FOOBAR_BRIDGE_LYRICS):
            return None
        mt = os.path.getmtime(FOOBAR_BRIDGE_LYRICS)
        if mt == _FB_LYRICS_CACHE["mtime"] and _FB_LYRICS_CACHE["data"] is not None:
            return _FB_LYRICS_CACHE["data"]
        with open(FOOBAR_BRIDGE_LYRICS, "r", encoding="utf-8") as fh:
            data = json.load(fh)
        if not isinstance(data, dict):
            return None
        rows = []
        for item in data.get("lines") or []:
            if isinstance(item, (list, tuple)) and len(item) >= 2:
                rows.append((float(item[0]), str(item[1])))
        parsed = {
            "path": str(data.get("path") or ""),
            "title": str(data.get("title") or ""),
            "synced": rows,
            "plain": str(data.get("plain") or ""),
        }
        _FB_LYRICS_CACHE["mtime"] = mt
        _FB_LYRICS_CACHE["data"] = parsed
        return parsed
    except Exception:
        return None


def _is_foobar_info(info) -> bool:
    if info is None:
        return False
    ident = f"{getattr(info, 'app_id', '')} {getattr(info, 'app_name', '')}".lower()
    return "foobar" in ident


def _read_foobar_bridge_state():
    try:
        if not os.path.isfile(FOOBAR_BRIDGE_STATE):
            return None
        age_mtime = abs(time.time() - os.path.getmtime(FOOBAR_BRIDGE_STATE))
        if age_mtime > 8.0:
            return None
        with open(FOOBAR_BRIDGE_STATE, "r", encoding="utf-8") as fh:
            data = json.load(fh)
        if not isinstance(data, dict):
            return None
        ts_ms = float(data.get("ts") or 0.0)
        if ts_ms > 0.0 and abs(time.time() - ts_ms / 1000.0) > 8.0:
            return None
        return data
    except Exception:
        return None


def _send_foobar_bridge_seek(seconds: float) -> bool:
    try:
        payload = {
            "id": str(time.time_ns()),
            "cmd": "seek",
            "sec": round(max(0.0, float(seconds)), 3),
            "ts": int(time.time() * 1000),
        }
        tmp_path = FOOBAR_BRIDGE_CMD + ".tmp"
        with open(tmp_path, "w", encoding="utf-8") as fh:
            json.dump(payload, fh)
        os.replace(tmp_path, FOOBAR_BRIDGE_CMD)
        return True
    except Exception:
        return False


def format_duration(sec: float) -> str:
    if sec < 0:
        sec = 0.0
    total = int(sec)
    m, s = divmod(total, 60)
    return f"{m:02d}:{s:02d}"


def parse_lrc(lrc_text: str):
    offset_sec = 0.0
    for line in (lrc_text or "").splitlines():
        om = LRC_OFFSET_RE.match(line.strip())
        if om:
            try:
                offset_sec = max(-15.0, min(15.0, int(om.group(1)) / 1000.0))
            except ValueError:
                pass
            break

    rows = []
    for line in (lrc_text or "").splitlines():
        matches = list(LRC_LINE_RE.finditer(line.strip()))
        if not matches:
            continue
        lyric_text = matches[-1].group(4).strip()
        if not lyric_text:
            continue
        for m in matches:
            mins = int(m.group(1))
            secs = int(m.group(2))
            frac_raw = m.group(3) or "0"
            frac = int(frac_raw) / (1000.0 if len(frac_raw) == 3 else (100.0 if len(frac_raw) == 2 else 10.0))
            ts = max(0.0, mins * 60.0 + secs + frac - offset_sec)
            rows.append((ts, lyric_text))
    rows.sort(key=lambda r: r[0])
    return rows


def _clean_search_piece(text: str) -> str:
    s = AUDIO_EXT_RE.sub("", (text or "").strip())
    s = re.sub(r"\([^)]*\)|\[[^\]]*\]", " ", s)
    s = LEADING_TRACK_NUM_RE.sub("", s.strip())
    s = re.sub(r"\b(feat\.?|ft\.?|official\s+video|official\s+audio|lyrics?|mv|hd|4k)\b", " ", s, flags=re.IGNORECASE)
    s = re.sub(r"\s+", " ", s).strip()
    return s


def _primary_artist(artist: str) -> str:
    if not artist:
        return ""
    parts = re.split(r"[;,/&]|(?:\s+x\s+)|(?:\s+feat\.?\s+)|(?:\s+ft\.?\s+)", artist, maxsplit=1, flags=re.IGNORECASE)
    return _clean_search_piece(parts[0])


@dataclass
class MediaSessionInfo:
    app_id: str
    app_name: str
    title: str
    artist: str
    is_playing: bool
    album: str = ""
    source: str = "smtc"
    hwnd: int = 0
    thumbnail_bytes: bytes = b""
    start_sec: float = 0.0
    position_sec: float = 0.0
    duration_sec: float = 0.0
    captured_monotonic: float = 0.0
    can_seek: bool = False
    lyric_offset_sec: float = 0.0
    synced_lyrics: list = field(default_factory=list)
    plain_lyrics: str = ""

    def live_position(self) -> float:
        pos = max(0.0, float(self.position_sec or 0.0))
        if self.is_playing and self.captured_monotonic > 0.0:
            elapsed = max(0.0, min(15.0, time.monotonic() - self.captured_monotonic))
            pos += elapsed
        if self.duration_sec > 0.0:
            pos = min(self.duration_sec, pos)
        return pos

    def active_lyric_entries(self, offset: int = 0):
        if not self.synced_lyrics:
            return -1, (None, ""), (None, ""), (None, "")
        idx = -1
        for i, (ts, _txt) in enumerate(self.synced_lyrics):
            if ts <= self.position_sec + 0.35:
                idx = i
            else:
                break
        if offset != 0:
            base = 0 if idx < 0 else idx
            idx = max(0, min(len(self.synced_lyrics) - 1, base + offset))
        if idx < 0:
            nxt = self.synced_lyrics[0]
            return -1, (None, ""), (None, "..."), (nxt[0], nxt[1])
        prev_e = self.synced_lyrics[idx - 1] if idx > 0 else (None, "")
        cur_e = self.synced_lyrics[idx]
        next_e = self.synced_lyrics[idx + 1] if idx + 1 < len(self.synced_lyrics) else (None, "")
        return idx, prev_e, cur_e, next_e

    def active_lyric_lines(self):
        _idx, prev_e, cur_e, next_e = self.active_lyric_entries(0)
        return prev_e[1], cur_e[1], next_e[1]


def _clean_app_name(app_id: str) -> str:
    if not app_id:
        return "Media"
    base = app_id.split("!")[0]
    base = os.path.basename(base)
    if base.lower().endswith(".exe"):
        base = base[:-4]
    low = base.lower()
    for needle, nice in (
        ("musicbee", "MusicBee"),
        ("spotify", "Spotify"),
        ("brave", "Brave Web"),
        ("chrome", "Chrome Web"),
        ("msedge", "Edge Web"),
        ("edge", "Edge Web"),
        ("firefox", "Firefox Web"),
        ("opera", "Opera Web"),
        ("vivaldi", "Vivaldi Web"),
        ("applemusic", "Apple Music"),
        ("vlc", "VLC"),
        ("aimp", "AIMP"),
        ("foobar", "foobar2000"),
    ):
        if needle in low:
            return nice
    return base[:18] if base else "Media"


def _is_browser_id(app_id_or_key: str) -> bool:
    low = (app_id_or_key or "").lower()
    return any(b in low for b in BROWSER_KEYS)


def _is_desktop_player_id(app_id_or_key: str) -> bool:
    low = (app_id_or_key or "").lower()
    return any(p in low for p in DESKTOP_PLAYER_KEYS)


def _parse_window_track_title(window_title: str, app_name: str):
    raw = (window_title or "").strip()
    app_low = (app_name or "").lower()
    raw = re.sub(r"\s*\[foobar2000[^\]]*\]\s*$", "", raw, flags=re.IGNORECASE).strip()
    raw = re.sub(r"\s*\[(paused|stopped)\]\s*$", "", raw, flags=re.IGNORECASE).strip()
    strip_suffixes = [
        f" - {app_name}", f" — {app_name}", f" | {app_name}",
        " - foobar2000", " - VLC media player", " - AIMP", " - MusicBee", " - Winamp",
        " - Brave", " - Google Chrome", " - Microsoft Edge", " - Mozilla Firefox",
        " - Opera", " - Vivaldi", " - YouTube Music", " - YouTube", " - SoundCloud",
        " | Spotify", " - Spotify",
    ]
    for _ in range(2):
        for suf in strip_suffixes:
            if raw.lower().endswith(suf.lower()):
                raw = raw[:-len(suf)].strip()
    if not raw or raw.lower() == app_low or raw.lower().startswith("foobar2000"):
        return app_name, ""

    fb_album = re.match(r"^(.+?)\s+-\s+\[[^\]]+\]\s+(.+)$", raw)
    if fb_album:
        artist = fb_album.group(1).strip()
        title_part = fb_album.group(2).strip()
        if " // " in title_part:
            tp_left, tp_right = title_part.split(" // ", 1)
            title_part = tp_left.strip()
            if tp_right.strip():
                artist = tp_right.strip()
        title_part = AUDIO_EXT_RE.sub("", title_part).strip()
        title_part = LEADING_TRACK_NUM_RE.sub("", title_part).strip()
        return title_part or app_name, artist

    if " - " in raw:
        parts = raw.split(" - ", 1)
        left, right = parts[0].strip(), parts[1].strip()
        right_clean = AUDIO_EXT_RE.sub("", right).strip()
        if any(p in app_low for p in ARTIST_FIRST_PLAYERS):
            left_clean = LEADING_TRACK_NUM_RE.sub("", left).strip()
            if " // " in right_clean:
                r_title, r_art = right_clean.split(" // ", 1)
                return r_title.strip(), r_art.strip() or left_clean
            return right_clean, left_clean
        if ";" in left or "," in left:
            return right_clean, left
        return AUDIO_EXT_RE.sub("", left).strip(), right_clean
    if " • " in raw:
        parts = raw.split(" • ", 1)
        return AUDIO_EXT_RE.sub("", parts[0].strip()).strip(), parts[1].strip()
    clean_single = LEADING_TRACK_NUM_RE.sub("", AUDIO_EXT_RE.sub("", raw).strip()).strip()
    return clean_single or app_name, ""


def _read_musicbee_local_art() -> bytes:
    appdata = os.environ.get("APPDATA", "")
    for rel in (
        r"MusicBee\InternalCache\NowPlaying.jpg",
        r"MusicBee\InternalCache\NowPlaying.png",
        r"MusicBee\NowPlaying.jpg",
        r"MusicBee\NowPlaying.png",
    ):
        path = os.path.join(appdata, rel)
        if os.path.isfile(path) and os.path.getsize(path) <= 4 * 1024 * 1024:
            try:
                with open(path, "rb") as fh:
                    return fh.read()
            except OSError:
                continue
    return b""


def _safe_https_get(url: str, allowed_hosts, max_bytes: int, timeout: float = 5.0) -> bytes:
    if not is_safe_https_url(url, allowed_hosts):
        return b""
    req = urllib.request.Request(url, headers={"User-Agent": "VesperDesktop/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            final_url = resp.geturl()
            if not is_safe_https_url(final_url, allowed_hosts):
                return b""
            data = resp.read(max_bytes + 1)
            if len(data) > max_bytes:
                return b""
            return data
    except Exception:
        return b""


def _pick_best_lrclib_row(rows: list, clean_t: str, prim_a: str, target_duration: float):
    synced_rows = [r for r in rows if isinstance(r, dict) and r.get("syncedLyrics")]
    pool = synced_rows if synced_rows else [r for r in rows if isinstance(r, dict) and r.get("plainLyrics")]
    if not pool:
        return None
    t_low = clean_t.lower()
    a_low = prim_a.lower()

    def _score(row):
        rt = _clean_search_piece(str(row.get("trackName") or "")).lower()
        ra = _primary_artist(str(row.get("artistName") or "")).lower()
        rdur = float(row.get("duration") or 0.0)
        pen = 0.0
        if target_duration > 15.0 and rdur > 0.0:
            diff = abs(rdur - target_duration)
            pen += diff * 4.0 if diff <= 6.0 else (24.0 + diff * 8.0)
        if rt != t_low:
            pen += 12.0 if (t_low in rt or rt in t_low) else 45.0
        if a_low and ra != a_low:
            pen += 8.0 if (a_low in ra or ra in a_low) else 35.0
        return pen

    return min(pool, key=_score)


def _fetch_lrclib_entry(title: str, artist: str, target_duration: float = 0.0):
    clean_t = _clean_search_piece(title)
    prim_a = _primary_artist(artist)
    if not clean_t:
        return [], "", 0.0

    # 1. Exact lookup with duration first (matches exact studio vs MV edit), then without duration
    if prim_a:
        get_queries = []
        if target_duration > 15.0:
            get_queries.append({"track_name": clean_t, "artist_name": prim_a, "duration": int(round(target_duration))})
        get_queries.append({"track_name": clean_t, "artist_name": prim_a})
        for params in get_queries:
            q1 = urllib.parse.urlencode(params)
            raw = _safe_https_get(f"https://lrclib.net/api/get?{q1}", ALLOWED_LYRIC_HOSTS, MAX_JSON_BYTES)
            if not raw:
                continue
            try:
                obj = json.loads(raw.decode("utf-8", errors="replace"))
                if isinstance(obj, dict) and obj.get("syncedLyrics"):
                    rdur = float(obj.get("duration") or 0.0)
                    if target_duration > 15.0 and rdur > 0.0 and abs(rdur - target_duration) > 5.0 and "duration" not in params:
                        break
                    return (
                        parse_lrc(obj.get("syncedLyrics") or ""),
                        (obj.get("plainLyrics") or "").strip(),
                        rdur,
                    )
            except Exception:
                pass

    # 2. Structured search scored by closest duration + title/artist accuracy
    search_urls = []
    if prim_a:
        search_urls.append(("normal", "https://lrclib.net/api/search?" + urllib.parse.urlencode({"track_name": clean_t, "artist_name": prim_a})))
        search_urls.append(("normal", "https://lrclib.net/api/search?" + urllib.parse.urlencode({"q": f"{prim_a} {clean_t}"})))
        search_urls.append(("swapped", "https://lrclib.net/api/search?" + urllib.parse.urlencode({"track_name": prim_a, "artist_name": clean_t})))
    else:
        search_urls.append(("normal", "https://lrclib.net/api/search?" + urllib.parse.urlencode({"q": clean_t})))

    for mode, url in search_urls:
        raw = _safe_https_get(url, ALLOWED_LYRIC_HOSTS, MAX_JSON_BYTES)
        if not raw:
            continue
        try:
            rows = json.loads(raw.decode("utf-8", errors="replace"))
            if not isinstance(rows, list) or not rows:
                continue
            cand_t = prim_a if mode == "swapped" else clean_t
            cand_a = clean_t if mode == "swapped" else prim_a
            best = _pick_best_lrclib_row(rows, cand_t, cand_a, target_duration)
            if best is not None:
                return (
                    parse_lrc(best.get("syncedLyrics") or ""),
                    (best.get("plainLyrics") or "").strip(),
                    float(best.get("duration") or 0.0),
                )
        except Exception:
            continue

    return [], "", 0.0


_JUNK_ART_HARD_RE = re.compile(
    r"\b(karaoke|in the style of|originally performed by|made famous by|tribute to|tribute)\b",
    re.IGNORECASE,
)
_JUNK_ART_SOFT_RE = re.compile(
    r"\b(instrumental|lullaby|music box|8-bit|ringtone|piano cover|acoustic cover|cover version|sped up|slowed|nightcore|remix|karaoke)\b",
    re.IGNORECASE,
)


def _norm_match_text(text: str) -> str:
    raw = unicodedata.normalize("NFKD", text or "")
    raw = "".join(ch for ch in raw if not unicodedata.combining(ch))
    raw = re.sub(r"[^\w\s]", " ", raw.lower())
    return re.sub(r"\s+", " ", raw).strip()


def _split_artists(artist: str) -> list:
    if not artist:
        return []
    parts = re.split(r"[;,/&]|(?:\s+x\s+)|(?:\s+feat\.?\s+)|(?:\s+ft\.?\s+)|(?:\s+with\s+)", artist, flags=re.IGNORECASE)
    out = []
    for p in parts:
        n = _norm_match_text(_clean_search_piece(p))
        if n and n not in out:
            out.append(n)
    return out


def _artist_match_penalty(user_artists: list, cand_artist: str):
    if not user_artists:
        return 0.0
    cand_full = _norm_match_text(cand_artist)
    if not cand_full:
        return None
    cand_list = _split_artists(cand_artist)
    cand_compact = cand_full.replace(" ", "")
    u0 = user_artists[0]
    u0_compact = u0.replace(" ", "")

    exact_u0 = (u0 in cand_list) or (u0 == cand_full) or (u0_compact and any(c.replace(" ", "") == u0_compact for c in cand_list))
    if exact_u0:
        if len(user_artists) > 1 and all(
            (ua in cand_list) or bool(re.search(rf"(?<!\w){re.escape(ua)}(?!\w)", cand_full))
            for ua in user_artists[:2]
        ):
            return -4.0
        return 0.0

    if re.search(rf"(?<!\w){re.escape(u0)}(?!\w)", cand_full):
        return 4.0
    if any(len(c) >= 2 and re.search(rf"(?<!\w){re.escape(c)}(?!\w)", u0) for c in cand_list):
        return 6.0
    if len(u0_compact) >= 3 and (u0_compact in cand_compact or (len(cand_compact) >= 3 and cand_compact in u0_compact)):
        return 8.0
    for ua in user_artists[1:]:
        if ua in cand_list or re.search(rf"(?<!\w){re.escape(ua)}(?!\w)", cand_full):
            return 14.0
    return None


def _pick_best_itunes_row(rows: list, title: str, artist: str, album: str = "", target_duration: float = 0.0):
    clean_t = _clean_search_piece(title)
    t_norm = _norm_match_text(clean_t)
    t_raw_norm = _norm_match_text(title)
    if not t_norm:
        return None, 999.0
    t_tokens = set(t_norm.split())
    user_artists = _split_artists(artist)
    alb_norm = _norm_match_text(_clean_search_piece(album))
    user_context = f"{title} {artist} {album}"

    best_row = None
    best_pen = 999.0

    for row in rows:
        if not isinstance(row, dict):
            continue
        if not row.get("artworkUrl100"):
            continue
        r_track = str(row.get("trackName") or "")
        r_artist = str(row.get("artistName") or "")
        r_album = str(row.get("collectionName") or "")
        if not r_track:
            continue

        a_pen = _artist_match_penalty(user_artists, r_artist)
        if a_pen is None:
            continue

        rt_norm = _norm_match_text(_clean_search_piece(r_track))
        rt_raw = _norm_match_text(r_track)
        if not rt_norm:
            continue

        if rt_norm == t_norm or rt_raw == t_raw_norm:
            t_pen = 0.0
        elif t_norm in rt_norm or rt_norm in t_norm:
            t_pen = 7.0
        else:
            rt_tokens = set(rt_norm.split())
            overlap = len(t_tokens & rt_tokens)
            ratio = overlap / max(1, len(t_tokens))
            if ratio < 0.5:
                continue
            t_pen = 16.0 + (1.0 - ratio) * 14.0

        cand_meta = f"{r_track} {r_artist} {r_album}"
        if _JUNK_ART_HARD_RE.search(cand_meta) and not _JUNK_ART_HARD_RE.search(user_context):
            continue

        pen = a_pen + t_pen
        for m in _JUNK_ART_SOFT_RE.finditer(cand_meta):
            if m.group(0).lower() not in user_context.lower():
                pen += 42.0
                break

        ra_norm = _norm_match_text(_clean_search_piece(r_album))
        if alb_norm and ra_norm:
            if alb_norm == ra_norm or alb_norm in ra_norm or ra_norm in alb_norm:
                pen -= 10.0
        if "various artists" in r_artist.lower() or "various artists" in r_album.lower():
            pen += 14.0

        rdur = float(row.get("trackTimeMillis") or 0.0) / 1000.0
        if target_duration > 15.0 and rdur > 0.0:
            diff = abs(rdur - target_duration)
            if diff <= 3.0:
                pen -= 4.0
            elif diff <= 7.0:
                pen += diff * 1.5
            else:
                pen += 12.0 + min(30.0, diff)

        if pen < best_pen:
            best_pen = pen
            best_row = row

    return best_row, best_pen


def _fetch_itunes_artwork(title: str, artist: str, album: str = "", target_duration: float = 0.0):
    clean_t = _clean_search_piece(title)
    prim_a = _primary_artist(artist)
    user_artists = _split_artists(artist)
    if not clean_t:
        return b"", 0.0

    queries = []
    if len(user_artists) > 1:
        queries.append({"term": f"{' '.join(user_artists[:2])} {clean_t}"[:96], "media": "music", "entity": "song", "limit": 15})
    if prim_a:
        queries.append({"term": f"{prim_a} {clean_t}"[:96], "media": "music", "entity": "song", "limit": 15})
        queries.append({"term": prim_a[:96], "media": "music", "entity": "song", "attribute": "artistTerm", "limit": 25})
        queries.append({"term": clean_t[:96], "media": "music", "entity": "song", "attribute": "songTerm", "limit": 20})
    else:
        queries.append({"term": clean_t[:96], "media": "music", "entity": "song", "limit": 15})

    seen_q = set()
    best_row = None
    best_pen = 999.0

    for params in queries:
        sig = tuple(sorted(params.items()))
        if sig in seen_q:
            continue
        seen_q.add(sig)
        it_url = "https://itunes.apple.com/search?" + urllib.parse.urlencode(params)
        it_raw = _safe_https_get(it_url, ALLOWED_ART_HOSTS, MAX_JSON_BYTES)
        if not it_raw:
            continue
        try:
            parsed = json.loads(it_raw.decode("utf-8", errors="replace"))
            results = parsed.get("results") or []
        except Exception:
            continue
        row, pen = _pick_best_itunes_row(results, title, artist, album=album, target_duration=target_duration)
        if row is not None and pen < best_pen:
            best_row = row
            best_pen = pen
            if best_pen <= 6.0:
                break

    if best_row is None:
        return b"", 0.0
    art_url = (best_row.get("artworkUrl100") or "").replace("100x100bb", "256x256bb")
    art_bytes = _safe_https_get(art_url, ALLOWED_ART_HOSTS, MAX_ART_BYTES) if art_url else b""
    dur = float(best_row.get("trackTimeMillis") or 0.0) / 1000.0
    return art_bytes, dur


class SmtcController:
    def __init__(self, settings: dict = None):
        self._settings = settings or {}
        self._loop = asyncio.new_event_loop()
        self._thread = threading.Thread(target=self._loop.run_forever, daemon=True)
        self._thread.start()
        self._mgr = None
        self._lock = threading.Lock()
        self._sessions_cache = []
        self._cached_infos = []
        self._cached_selected = None
        self._latest_peak = 0.0
        self._selected_app_id = None
        self._manual_selected_id = None
        self._thumb_cache = {}
        self._enrichment_cache = {}
        self._enrichment_inflight = set()
        self._win32_track_key = ""
        self._win32_elapsed = 0.0
        self._win32_last_ts = 0.0
        self._on_change_cb = None
        self._mgr_tokens = []
        self._bound_sessions = {}
        self._optimistic_play = None
        self._last_pushed_sig = None
        self._prev_playing_ids = set()
        self._stop_evt = threading.Event()
        self._wake_evt = threading.Event()
        self._poll_thread = threading.Thread(target=self._bg_poll_loop, daemon=True)
        self._poll_thread.start()

    def set_change_callback(self, cb):
        self._on_change_cb = cb

    def _notify_change_cb(self):
        cb = self._on_change_cb
        if cb is not None and not self._stop_evt.is_set():
            try:
                cb()
            except Exception:
                pass

    def _on_smtc_event(self, *_args):
        if not self._stop_evt.is_set():
            self._wake_evt.set()

    def _run(self, coro, timeout=1.0):
        if not HAS_WINRT:
            return None
        try:
            fut = asyncio.run_coroutine_threadsafe(coro, self._loop)
            return fut.result(timeout=timeout)
        except Exception:
            return None

    def _dispatch(self, coro):
        if not HAS_WINRT:
            return False
        try:
            asyncio.run_coroutine_threadsafe(coro, self._loop)
            return True
        except Exception:
            return False

    async def _ensure_mgr(self):
        if self._mgr is None:
            self._mgr = await asyncio.wait_for(MediaManager.request_async(), timeout=1.5)
            for add_name, rem_name in (
                ("add_sessions_changed", "remove_sessions_changed"),
                ("add_current_session_changed", "remove_current_session_changed"),
            ):
                try:
                    tok = getattr(self._mgr, add_name)(self._on_smtc_event)
                    self._mgr_tokens.append((rem_name, tok))
                except Exception:
                    pass
        return self._mgr

    def _sync_session_event_bindings(self, smtc_pairs):
        active_map = {info.app_id: sess for sess, info in smtc_pairs if sess is not None}
        for app_id in list(self._bound_sessions.keys()):
            old_sess, tokens = self._bound_sessions[app_id]
            if app_id not in active_map or active_map[app_id] is not old_sess:
                for rem_name, tok in tokens:
                    try:
                        getattr(old_sess, rem_name)(tok)
                    except Exception:
                        pass
                self._bound_sessions.pop(app_id, None)
        for app_id, sess in active_map.items():
            if app_id in self._bound_sessions:
                continue
            tokens = []
            for add_name, rem_name in (
                ("add_playback_info_changed", "remove_playback_info_changed"),
                ("add_media_properties_changed", "remove_media_properties_changed"),
                ("add_timeline_properties_changed", "remove_timeline_properties_changed"),
            ):
                try:
                    tok = getattr(sess, add_name)(self._on_smtc_event)
                    tokens.append((rem_name, tok))
                except Exception:
                    pass
            self._bound_sessions[app_id] = (sess, tokens)

    def _bg_poll_loop(self):
        while not self._stop_evt.is_set():
            self._wake_evt.clear()
            try:
                self._do_refresh_cycle(self._latest_peak)
            except Exception:
                pass
            wait_s = 0.85
            with self._lock:
                sel = self._cached_selected
                if sel is not None and sel.is_playing and _is_foobar_info(sel) and sel.can_seek:
                    wait_s = 0.22
            if self._wake_evt.wait(wait_s):
                if not self._stop_evt.is_set():
                    time.sleep(0.03)

    async def _read_thumbnail_bytes(self, thumb_ref, cache_key: str) -> bytes:
        if cache_key in self._thumb_cache:
            return self._thumb_cache[cache_key]
        if not HAS_STREAMS or thumb_ref is None:
            return b""
        try:
            stream = await thumb_ref.open_read_async()
            size = int(stream.size)
            if size <= 0 or size > 1024 * 1024:
                return b""
            reader = DataReader(stream)
            await reader.load_async(size)
            buf = bytearray(size)
            reader.read_bytes(buf)
            data = bytes(buf)
            if len(self._thumb_cache) >= 4:
                self._thumb_cache.clear()
            self._thumb_cache[cache_key] = data
            return data
        except Exception:
            return b""

    def _ensure_online_enrichment(self, title: str, artist: str, need_art: bool, duration_sec: float = 0.0, album: str = ""):
        if not self._settings.get("online_media_enrichment", True):
            return None
        clean_t = _clean_search_piece(title)
        prim_a = _primary_artist(artist)
        if not clean_t or len(clean_t) < 2:
            return None
        dur_bucket = int(round(duration_sec / 3.0)) if duration_sec > 15.0 else 0
        alb_key = _clean_search_piece(album).lower()
        key = f"{(artist or '').strip().lower()}|{clean_t.lower()}|{alb_key}|{dur_bucket}"
        with self._lock:
            if key in self._enrichment_cache:
                return self._enrichment_cache[key]
            if key in self._enrichment_inflight:
                return None
            self._enrichment_inflight.add(key)

        def _worker():
            art_bytes = b""
            synced = []
            plain = ""
            duration = 0.0
            try:
                synced, plain, duration = _fetch_lrclib_entry(title, artist, target_duration=duration_sec)
                if need_art:
                    eff_dur = duration_sec if duration_sec > 15.0 else duration
                    art_bytes, it_dur = _fetch_itunes_artwork(title, artist, album=album, target_duration=eff_dur)
                    if duration <= 0.0 and it_dur > 0.0:
                        duration = it_dur
            except Exception:
                pass
            finally:
                with self._lock:
                    if len(self._enrichment_cache) >= 12:
                        self._enrichment_cache.clear()
                    self._enrichment_cache[key] = {
                        "art": art_bytes,
                        "synced": synced,
                        "plain": plain,
                        "duration": duration,
                    }
                    self._enrichment_inflight.discard(key)
                self._wake_evt.set()

        threading.Thread(target=_worker, daemon=True).start()
        return None

    async def _fetch_smtc_sessions(self):
        mgr = await self._ensure_mgr()
        raw_sessions = list(mgr.get_sessions())
        allow_web = bool(self._settings.get("detect_web_media", True))
        result = []
        for s in raw_sessions:
            try:
                app_id = s.source_app_user_model_id or ""
                if not allow_web and _is_browser_id(app_id):
                    continue
                pb = s.get_playback_info()
                is_playing = (pb.playback_status == PlaybackStatus.PLAYING)
                props = await s.try_get_media_properties_async()
                title = (props.title or "").strip() if props else ""
                artist = (props.artist or "").strip() if props else ""
                album = (getattr(props, "album_title", "") or "").strip() if props else ""
                if not title and not is_playing:
                    continue

                cache_key = f"{app_id}|{artist}|{title}"
                thumb = await self._read_thumbnail_bytes(props.thumbnail if props else None, cache_key)

                start_sec = 0.0
                pos_sec = 0.0
                dur_sec = 0.0
                can_seek = False
                cap_mono = time.monotonic()
                try:
                    tl = s.get_timeline_properties()
                    if tl is not None:
                        start_s = tl.start_time.total_seconds()
                        end_s = tl.end_time.total_seconds()
                        pos_s = tl.position.total_seconds()
                        if end_s > start_s:
                            start_sec = start_s
                            dur_sec = end_s - start_s
                            pos_sec = max(0.0, pos_s - start_s)
                            cap_mono = time.monotonic()
                            if is_playing and tl.last_updated_time is not None:
                                now_dt = tl.last_updated_time.__class__.now(tl.last_updated_time.tzinfo)
                                delta = (now_dt - tl.last_updated_time).total_seconds()
                                if 0.0 < delta < 600.0:
                                    pos_sec = min(dur_sec, pos_sec + delta)
                            ctrl_ok = True
                            try:
                                if pb.controls is not None:
                                    ctrl_ok = bool(pb.controls.is_playback_position_enabled)
                            except Exception:
                                ctrl_ok = True
                            can_seek = ctrl_ok
                except Exception:
                    pass

                result.append((
                    s,
                    MediaSessionInfo(
                        app_id=app_id,
                        app_name=_clean_app_name(app_id),
                        title=title or _clean_app_name(app_id),
                        artist=artist,
                        album=album,
                        is_playing=is_playing,
                        source="smtc",
                        hwnd=0,
                        thumbnail_bytes=thumb,
                        start_sec=start_sec,
                        position_sec=pos_sec,
                        duration_sec=dur_sec,
                        captured_monotonic=cap_mono,
                        can_seek=can_seek,
                    ),
                ))
            except Exception:
                continue
        self._sync_session_event_bindings(result)
        return result

    def _probe_win32_and_web_fallbacks(self, smtc_pairs, audio_peak: float):
        extras = []
        audio_sessions = list_app_audio_sessions()
        smtc_low = " ".join((info.app_id + " " + info.app_name).lower() for _s, info in smtc_pairs)

        # 1. Preferred desktop player (e.g. MusicBee) if not already in SMTC
        pref_path = (self._settings.get("music_player_path") or "").strip()
        pref_name = (self._settings.get("music_player_name") or "").strip()
        proc_key = os.path.splitext(os.path.basename(pref_path))[0].lower() if pref_path else pref_name.lower()

        probed_keys = set()
        if proc_key and proc_key not in smtc_low:
            hwnd, win_title = find_app_window(pref_path, pref_name)
            sess_match = next((s for s in audio_sessions if s["key"] == proc_key), None)
            if hwnd or sess_match:
                probed_keys.add(proc_key)
                any_smtc_playing = any(info.is_playing for _s, info in smtc_pairs)
                display_name = pref_name or proc_key.capitalize()
                title, artist = _parse_window_track_title(win_title, display_name)
                if sess_match is not None:
                    is_playing = bool(sess_match["active"])
                else:
                    is_playing = (audio_peak >= 0.0025 and not any_smtc_playing and title != display_name)

                now = time.monotonic()
                track_key = f"{proc_key}|{artist}|{title}"
                if track_key != self._win32_track_key:
                    self._win32_track_key = track_key
                    self._win32_elapsed = 0.0
                    self._win32_last_ts = now
                else:
                    if is_playing and self._win32_last_ts > 0:
                        self._win32_elapsed += max(0.0, now - self._win32_last_ts)
                    self._win32_last_ts = now

                thumb = _read_musicbee_local_art() if "musicbee" in proc_key else b""
                extras.append((
                    None,
                    MediaSessionInfo(
                        app_id=f"win32:{proc_key}",
                        app_name=display_name,
                        title=title,
                        artist=artist,
                        is_playing=is_playing,
                        source="win32",
                        hwnd=hwnd or 0,
                        thumbnail_bytes=thumb,
                        position_sec=self._win32_elapsed,
                        duration_sec=0.0,
                        captured_monotonic=now,
                        can_seek=False,
                    ),
                ))

        # 1b. Other running desktop audio players (e.g. foobar2000, AIMP, VLC) not already in SMTC
        for sess in audio_sessions:
            key = (sess.get("key") or "").lower()
            if not key or key in probed_keys or key in smtc_low or not _is_desktop_player_id(key):
                continue
            hwnd, win_title = find_app_window(sess.get("exe_path", ""), sess.get("name", ""))
            if not win_title and not sess.get("active"):
                continue
            probed_keys.add(key)
            display_name = _clean_app_name(key)
            title, artist = _parse_window_track_title(win_title, display_name)
            is_playing = bool(sess.get("active"))
            now = time.monotonic()
            track_key = f"{key}|{artist}|{title}"
            if track_key != self._win32_track_key:
                self._win32_track_key = track_key
                self._win32_elapsed = 0.0
                self._win32_last_ts = now
            else:
                if is_playing and self._win32_last_ts > 0:
                    self._win32_elapsed += max(0.0, now - self._win32_last_ts)
                self._win32_last_ts = now
            thumb = _read_musicbee_local_art() if "musicbee" in key else b""
            extras.append((
                None,
                MediaSessionInfo(
                    app_id=f"win32:{key}",
                    app_name=display_name,
                    title=title,
                    artist=artist,
                    is_playing=is_playing,
                    source="win32",
                    hwnd=hwnd or 0,
                    thumbnail_bytes=thumb,
                    position_sec=self._win32_elapsed,
                    duration_sec=0.0,
                    captured_monotonic=now,
                    can_seek=False,
                ),
            ))

        # 1c. Open desktop audio player windows (covers WASAPI Exclusive / ASIO players like foobar2000)
        for win in list_open_taskbar_windows(os.getpid()):
            key = (win.get("proc_name") or "").lower()
            if not key or key in probed_keys or key in smtc_low or not _is_desktop_player_id(key):
                continue
            win_title = (win.get("title") or "").strip()
            if not win_title:
                continue
            display_name = _clean_app_name(key)
            title, artist = _parse_window_track_title(win_title, display_name)
            if not title or title.lower() == display_name.lower():
                continue
            probed_keys.add(key)
            paused_hint = bool(re.search(r"\[(paused|stopped)\]", win_title, flags=re.IGNORECASE))
            is_playing = not paused_hint
            now = time.monotonic()
            track_key = f"{key}|{artist}|{title}"
            if track_key != self._win32_track_key:
                self._win32_track_key = track_key
                self._win32_elapsed = 0.0
                self._win32_last_ts = now
            else:
                if is_playing and self._win32_last_ts > 0:
                    self._win32_elapsed += max(0.0, now - self._win32_last_ts)
                self._win32_last_ts = now
            thumb = _read_musicbee_local_art() if "musicbee" in key else b""
            extras.append((
                None,
                MediaSessionInfo(
                    app_id=f"win32:{key}",
                    app_name=display_name,
                    title=title,
                    artist=artist,
                    is_playing=is_playing,
                    source="win32",
                    hwnd=int(win.get("hwnd") or 0),
                    thumbnail_bytes=thumb,
                    position_sec=self._win32_elapsed,
                    duration_sec=0.0,
                    captured_monotonic=now,
                    can_seek=False,
                ),
            ))

        # 2. Fallback for lesser-known / obscure web music sites playing audio in browsers without SMTC metadata
        if self._settings.get("detect_web_media", True):
            for sess in audio_sessions:
                if not sess["active"]:
                    continue
                key = sess["key"]
                if not _is_browser_id(key) or key in smtc_low:
                    continue
                hwnd, win_title = find_app_window(sess.get("exe_path", ""), sess.get("name", ""))
                if not win_title:
                    continue
                nice = _clean_app_name(key)
                title, artist = _parse_window_track_title(win_title, nice)
                extras.append((
                    None,
                    MediaSessionInfo(
                        app_id=f"web:{key}",
                        app_name=nice,
                        title=title,
                        artist=artist,
                        is_playing=True,
                        source="win32",
                        hwnd=hwnd or 0,
                        thumbnail_bytes=b"",
                        position_sec=0.0,
                        duration_sec=0.0,
                        can_seek=False,
                    ),
                ))
        return extras

    def refresh(self, audio_peak: float = 0.0):
        self._latest_peak = float(audio_peak or 0.0)
        with self._lock:
            return list(self._cached_infos), self._cached_selected

    def _do_refresh_cycle(self, audio_peak: float = 0.0):
        smtc_pairs = self._run(self._fetch_smtc_sessions(), timeout=1.1) or []
        extra_pairs = self._probe_win32_and_web_fallbacks(smtc_pairs, audio_peak)

        pref_path = (self._settings.get("music_player_path") or "").strip()
        pref_key = os.path.splitext(os.path.basename(pref_path))[0].lower() if pref_path else (self._settings.get("music_player_name") or "").strip().lower()

        all_pairs = list(smtc_pairs) + extra_pairs

        fb_bridge = None
        fb_lyrics = None
        for _s, info in all_pairs:
            if not _is_foobar_info(info):
                continue
            if fb_bridge is None:
                fb_bridge = _read_foobar_bridge_state() or False
            if not fb_bridge or not fb_bridge.get("active"):
                continue
            bdur = float(fb_bridge.get("dur") or 0.0)
            bpos = float(fb_bridge.get("pos") or 0.0)
            bplay = bool(fb_bridge.get("playing"))
            bts = float(fb_bridge.get("ts") or 0.0)
            if bplay and bts > 0.0:
                delta = time.time() - (bts / 1000.0)
                if 0.0 < delta < 6.5:
                    bpos += delta
            if bdur > 0.0:
                info.duration_sec = bdur
                info.position_sec = max(0.0, min(bdur, bpos))
                info.captured_monotonic = time.monotonic()
                info.can_seek = True
            info.lyric_offset_sec = float(fb_bridge.get("ly_offset_ms") or 0.0) / 1000.0
            if info.source == "win32":
                info.is_playing = bplay
                if fb_bridge.get("title"):
                    info.title = str(fb_bridge["title"])
                if fb_bridge.get("artist"):
                    info.artist = str(fb_bridge["artist"])
            if fb_bridge.get("album") and not info.album:
                info.album = str(fb_bridge["album"])
            if fb_lyrics is None:
                fb_lyrics = _read_foobar_bridge_lyrics() or False
            if fb_lyrics:
                bpath = str(fb_bridge.get("path") or "")
                btitle = str(fb_bridge.get("title") or "").strip().lower()
                lpath = fb_lyrics.get("path") or ""
                ltitle = (fb_lyrics.get("title") or "").strip().lower()
                if (bpath and lpath and bpath == lpath) or (btitle and ltitle and btitle == ltitle):
                    if fb_lyrics.get("synced"):
                        info.synced_lyrics = fb_lyrics["synced"]
                    elif fb_lyrics.get("plain") and not info.plain_lyrics:
                        info.plain_lyrics = fb_lyrics["plain"]

        now_mono = time.monotonic()
        with self._lock:
            opt = self._optimistic_play
            prev_selected = self._cached_selected
        if opt is not None:
            opt_id, opt_playing, opt_deadline = opt
            if now_mono >= opt_deadline:
                with self._lock:
                    if self._optimistic_play == opt:
                        self._optimistic_play = None
            else:
                for _s, info in all_pairs:
                    if info.app_id == opt_id:
                        if info.is_playing == opt_playing:
                            with self._lock:
                                if self._optimistic_play == opt:
                                    self._optimistic_play = None
                        else:
                            info.is_playing = opt_playing
                            if not opt_playing and prev_selected is not None and prev_selected.app_id == opt_id:
                                info.position_sec = prev_selected.position_sec
                                info.captured_monotonic = prev_selected.captured_monotonic
                        break

        def _sort_key(pair):
            info = pair[1]
            is_pref = bool(pref_key and (pref_key in info.app_id.lower() or pref_key in info.app_name.lower()))
            if info.is_playing:
                rank = 0 if is_pref else (1 if info.source == "smtc" else 2)
            else:
                rank = 3 if is_pref else 4
            return (rank, info.app_name.lower())

        all_pairs.sort(key=_sort_key)

        with self._lock:
            self._sessions_cache = all_pairs
            infos = [p[1] for p in all_pairs]
            if not infos:
                self._selected_app_id = None
                self._manual_selected_id = None
                self._prev_playing_ids = set()
                self._cached_infos = []
                self._cached_selected = None
                return [], None

            cur_playing_ids = {i.app_id for i in infos if i.is_playing}
            newly_started = [i for i in infos if i.is_playing and i.app_id not in self._prev_playing_ids]
            self._prev_playing_ids = cur_playing_ids

            selected = None
            if self._manual_selected_id:
                for info in infos:
                    if info.app_id == self._manual_selected_id:
                        selected = info
                        self._selected_app_id = info.app_id
                        break
                if selected is None:
                    self._manual_selected_id = None

            if newly_started:
                fresh = newly_started[0]
                if selected is None or (fresh.app_id != selected.app_id and not selected.is_playing):
                    selected = fresh
                    self._selected_app_id = fresh.app_id
                    self._manual_selected_id = None

            if selected is None and self._selected_app_id:
                for info in infos:
                    if info.app_id == self._selected_app_id:
                        selected = info
                        break

            if selected is None or (not self._manual_selected_id and not selected.is_playing and infos[0].is_playing):
                selected = infos[0]
                self._selected_app_id = selected.app_id

        if selected is not None and selected.title != selected.app_name:
            enriched = self._ensure_online_enrichment(
                selected.title,
                selected.artist,
                need_art=(not selected.thumbnail_bytes),
                duration_sec=selected.duration_sec,
                album=selected.album,
            )
            if enriched:
                if not selected.thumbnail_bytes and enriched["art"]:
                    selected.thumbnail_bytes = enriched["art"]
                if not selected.synced_lyrics and enriched["synced"]:
                    selected.synced_lyrics = enriched["synced"]
                if not selected.plain_lyrics and enriched["plain"]:
                    selected.plain_lyrics = enriched["plain"]
                if selected.duration_sec <= 0.0 and enriched["duration"] > 0.0:
                    selected.duration_sec = enriched["duration"]
                    selected.position_sec = min(selected.position_sec, selected.duration_sec)

        pos_jumped = False
        if (
            selected is not None
            and prev_selected is not None
            and selected.app_id == prev_selected.app_id
            and selected.title == prev_selected.title
            and abs(selected.live_position() - prev_selected.live_position()) > 0.25
        ):
            pos_jumped = True

        sig = (
            (
                selected.app_id,
                selected.is_playing,
                selected.title,
                selected.artist,
                len(selected.thumbnail_bytes),
                len(selected.synced_lyrics),
                selected.can_seek,
                round(selected.lyric_offset_sec, 3),
            )
            if selected is not None
            else None,
            len(infos),
        )
        changed = False
        with self._lock:
            self._cached_infos = infos
            self._cached_selected = selected
            if sig != self._last_pushed_sig or pos_jumped:
                self._last_pushed_sig = sig
                changed = True
        if changed:
            self._notify_change_cb()
        return infos, selected

    def select_session(self, app_id: str):
        with self._lock:
            self._selected_app_id = app_id
            self._manual_selected_id = app_id
            self._last_pushed_sig = None
            for _s, info in self._sessions_cache:
                if info.app_id == app_id:
                    self._cached_selected = info
                    break
        self._notify_change_cb()
        self._wake_evt.set()

    def cycle_session(self, delta: int = 1):
        with self._lock:
            if len(self._sessions_cache) <= 1:
                return
            ids = [p[1].app_id for p in self._sessions_cache]
            cur = ids.index(self._selected_app_id) if self._selected_app_id in ids else 0
            nxt = ids[(cur + delta) % len(ids)]
            self._selected_app_id = nxt
            self._manual_selected_id = nxt
            self._last_pushed_sig = None
            self._cached_selected = self._sessions_cache[(cur + delta) % len(ids)][1]
        self._notify_change_cb()
        self._wake_evt.set()

    def _get_target_pair(self):
        with self._lock:
            if not self._sessions_cache:
                return None, None
            for pair in self._sessions_cache:
                if pair[1].app_id == self._selected_app_id:
                    return pair
            return self._sessions_cache[0]

    async def _toggle_and_wake(self, session, want_playing: bool):
        handled = False
        try:
            res = await (session.try_play_async() if want_playing else session.try_pause_async())
            handled = bool(res)
        except Exception:
            handled = False
        if not handled:
            try:
                handled = bool(await session.try_toggle_play_pause_async())
            except Exception:
                handled = False
        if not handled:
            send_global_media_key(VK_MEDIA_PLAY_PAUSE)
        await asyncio.sleep(0.08)
        self._wake_evt.set()

    async def _skip_and_wake(self, session, forward: bool):
        handled = False
        try:
            res = await (session.try_skip_next_async() if forward else session.try_skip_previous_async())
            handled = bool(res)
        except Exception:
            handled = False
        if not handled:
            send_global_media_key(VK_MEDIA_NEXT_TRACK if forward else VK_MEDIA_PREV_TRACK)
        await asyncio.sleep(0.08)
        self._wake_evt.set()

    def toggle_play_pause(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            ok = send_global_media_key(VK_MEDIA_PLAY_PAUSE)
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        now = time.monotonic()
        new_playing = not info.is_playing
        with self._lock:
            info.position_sec = info.live_position()
            info.captured_monotonic = now
            info.is_playing = new_playing
            self._optimistic_play = (info.app_id, new_playing, now + 0.90)
            self._last_pushed_sig = None
        if info.source == "win32" or session is None:
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_PLAY_PAUSE) if info.hwnd else False
            if not ok:
                ok = send_global_media_key(VK_MEDIA_PLAY_PAUSE)
            self._notify_change_cb()
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        ok = self._dispatch(self._toggle_and_wake(session, new_playing))
        if not ok:
            ok = send_global_media_key(VK_MEDIA_PLAY_PAUSE)
        self._notify_change_cb()
        return ok

    def next_track(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            ok = send_global_media_key(VK_MEDIA_NEXT_TRACK)
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        if info.source == "win32" or session is None:
            self._win32_elapsed = 0.0
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_NEXTTRACK) if info.hwnd else False
            if not ok:
                ok = send_global_media_key(VK_MEDIA_NEXT_TRACK)
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        ok = self._dispatch(self._skip_and_wake(session, True))
        if not ok:
            ok = send_global_media_key(VK_MEDIA_NEXT_TRACK)
        return ok

    def prev_track(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            ok = send_global_media_key(VK_MEDIA_PREV_TRACK)
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        if info.source == "win32" or session is None:
            self._win32_elapsed = 0.0
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_PREVIOUSTRACK) if info.hwnd else False
            if not ok:
                ok = send_global_media_key(VK_MEDIA_PREV_TRACK)
            threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        ok = self._dispatch(self._skip_and_wake(session, False))
        if not ok:
            ok = send_global_media_key(VK_MEDIA_PREV_TRACK)
        return ok

    def set_win32_position(self, seconds: float) -> bool:
        _session, info = self._get_target_pair()
        if info is None or info.source != "win32":
            return False
        sec = max(0.0, float(seconds))
        if info.duration_sec > 0:
            sec = min(info.duration_sec, sec)
        now = time.monotonic()
        with self._lock:
            self._win32_elapsed = sec
            self._win32_last_ts = now
            info.position_sec = sec
            info.captured_monotonic = now
            self._last_pushed_sig = None
        self._notify_change_cb()
        return True

    def seek_to(self, seconds: float) -> bool:
        session, info = self._get_target_pair()
        if info is None or not info.can_seek:
            return False
        sec = max(0.0, float(seconds))
        if info.duration_sec > 0:
            sec = min(info.duration_sec, sec)
        if _is_foobar_info(info) and _read_foobar_bridge_state() is not None:
            ok = _send_foobar_bridge_seek(sec)
            if ok:
                now = time.monotonic()
                with self._lock:
                    info.position_sec = sec
                    info.captured_monotonic = now
                    self._last_pushed_sig = None
                self._notify_change_cb()
                threading.Timer(0.18, self._wake_evt.set).start()
            return ok
        if info.source == "smtc" and session is not None:
            ticks = int((info.start_sec + sec) * 10_000_000)
            info.position_sec = sec
            ok = self._dispatch(session.try_change_playback_position_async(ticks))
            self._wake_evt.set()
            return ok
        return False

    def close(self):
        self._on_change_cb = None
        self._stop_evt.set()
        self._wake_evt.set()
        for _app_id, (sess, tokens) in list(self._bound_sessions.items()):
            for rem_name, tok in tokens:
                try:
                    getattr(sess, rem_name)(tok)
                except Exception:
                    pass
        self._bound_sessions.clear()
        if self._mgr is not None:
            for rem_name, tok in self._mgr_tokens:
                try:
                    getattr(self._mgr, rem_name)(tok)
                except Exception:
                    pass
        self._mgr_tokens.clear()
        try:
            self._loop.call_soon_threadsafe(self._loop.stop)
        except Exception:
            pass
