import asyncio
from dataclasses import dataclass, field
import json
import os
import re
import threading
import time
import urllib.parse
import urllib.request

from audio_control import list_app_audio_sessions
from security_policy import is_safe_https_url
from win32_native import (
    APPCOMMAND_MEDIA_NEXTTRACK,
    APPCOMMAND_MEDIA_PLAY_PAUSE,
    APPCOMMAND_MEDIA_PREVIOUSTRACK,
    find_app_window,
    send_app_media_command,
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
ALLOWED_ART_HOSTS = ("itunes.apple.com", "*.mzstatic.com")
ALLOWED_LYRIC_HOSTS = ("lrclib.net",)
MAX_ART_BYTES = 512 * 1024
MAX_JSON_BYTES = 1024 * 1024
BROWSER_KEYS = ("brave", "chrome", "msedge", "firefox", "opera", "vivaldi", "arc", "zen", "waterfox")


def format_duration(sec: float) -> str:
    if sec < 0:
        sec = 0.0
    total = int(sec)
    m, s = divmod(total, 60)
    return f"{m:02d}:{s:02d}"


def parse_lrc(lrc_text: str):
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
            rows.append((mins * 60.0 + secs + frac, lyric_text))
    rows.sort(key=lambda r: r[0])
    return rows


def _clean_search_piece(text: str) -> str:
    s = re.sub(r"\([^)]*\)|\[[^\]]*\]", " ", text or "")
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
    source: str = "smtc"
    hwnd: int = 0
    thumbnail_bytes: bytes = b""
    start_sec: float = 0.0
    position_sec: float = 0.0
    duration_sec: float = 0.0
    can_seek: bool = False
    synced_lyrics: list = field(default_factory=list)
    plain_lyrics: str = ""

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


def _parse_window_track_title(window_title: str, app_name: str):
    raw = (window_title or "").strip()
    strip_suffixes = [
        f" - {app_name}", f" — {app_name}", f" | {app_name}",
        " - Brave", " - Google Chrome", " - Microsoft Edge", " - Mozilla Firefox",
        " - Opera", " - Vivaldi", " - YouTube Music", " - YouTube", " - SoundCloud",
        " | Spotify", " - Spotify",
    ]
    for _ in range(2):
        for suf in strip_suffixes:
            if raw.lower().endswith(suf.lower()):
                raw = raw[:-len(suf)].strip()
    if not raw or raw.lower() == app_name.lower():
        return app_name, ""
    if " - " in raw:
        parts = raw.split(" - ", 1)
        left, right = parts[0].strip(), parts[1].strip()
        if ";" in left or "," in left:
            return right, left
        return left, right
    if " • " in raw:
        parts = raw.split(" • ", 1)
        return parts[0].strip(), parts[1].strip()
    return raw, ""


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


def _fetch_lrclib_entry(title: str, artist: str):
    clean_t = _clean_search_piece(title)
    prim_a = _primary_artist(artist)
    if not clean_t:
        return [], "", 0.0

    # 1. Exact lightweight single-track lookup (~4 KB)
    if prim_a:
        q1 = urllib.parse.urlencode({"track_name": clean_t, "artist_name": prim_a})
        raw = _safe_https_get(f"https://lrclib.net/api/get?{q1}", ALLOWED_LYRIC_HOSTS, MAX_JSON_BYTES)
        if raw:
            try:
                obj = json.loads(raw.decode("utf-8", errors="replace"))
                if isinstance(obj, dict) and (obj.get("syncedLyrics") or obj.get("plainLyrics")):
                    return (
                        parse_lrc(obj.get("syncedLyrics") or ""),
                        (obj.get("plainLyrics") or "").strip(),
                        float(obj.get("duration") or 0.0),
                    )
            except Exception:
                pass

    # 2. Structured search with cleaned primary artist + title, then general query fallback
    search_urls = []
    if prim_a:
        search_urls.append("https://lrclib.net/api/search?" + urllib.parse.urlencode({"track_name": clean_t, "artist_name": prim_a}))
        search_urls.append("https://lrclib.net/api/search?" + urllib.parse.urlencode({"q": f"{prim_a} {clean_t}"}))
    else:
        search_urls.append("https://lrclib.net/api/search?" + urllib.parse.urlencode({"q": clean_t}))

    for url in search_urls:
        raw = _safe_https_get(url, ALLOWED_LYRIC_HOSTS, MAX_JSON_BYTES)
        if not raw:
            continue
        try:
            rows = json.loads(raw.decode("utf-8", errors="replace"))
            if not isinstance(rows, list) or not rows:
                continue
            best = next((r for r in rows if r.get("syncedLyrics")), None)
            if best is None:
                best = next((r for r in rows if r.get("plainLyrics")), None)
            if best is not None:
                return (
                    parse_lrc(best.get("syncedLyrics") or ""),
                    (best.get("plainLyrics") or "").strip(),
                    float(best.get("duration") or 0.0),
                )
        except Exception:
            continue

    return [], "", 0.0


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
        self._stop_evt = threading.Event()
        self._wake_evt = threading.Event()
        self._poll_thread = threading.Thread(target=self._bg_poll_loop, daemon=True)
        self._poll_thread.start()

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
        return self._mgr

    def _bg_poll_loop(self):
        while not self._stop_evt.is_set():
            try:
                self._do_refresh_cycle(self._latest_peak)
            except Exception:
                pass
            self._wake_evt.wait(1.1)
            self._wake_evt.clear()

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

    def _ensure_online_enrichment(self, title: str, artist: str, need_art: bool):
        if not self._settings.get("online_media_enrichment", True):
            return None
        clean_t = _clean_search_piece(title)
        prim_a = _primary_artist(artist)
        if not clean_t or len(clean_t) < 2:
            return None
        key = f"{prim_a.lower()}|{clean_t.lower()}"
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
                synced, plain, duration = _fetch_lrclib_entry(title, artist)
                if need_art:
                    q = f"{prim_a} {clean_t}".strip() if prim_a else clean_t
                    it_url = "https://itunes.apple.com/search?" + urllib.parse.urlencode({"term": q[:96], "entity": "song", "limit": 1})
                    it_raw = _safe_https_get(it_url, ALLOWED_ART_HOSTS, MAX_JSON_BYTES)
                    if it_raw:
                        parsed = json.loads(it_raw.decode("utf-8", errors="replace"))
                        results = parsed.get("results") or []
                        if results:
                            art_url = (results[0].get("artworkUrl100") or "").replace("100x100bb", "256x256bb")
                            if art_url:
                                art_bytes = _safe_https_get(art_url, ALLOWED_ART_HOSTS, MAX_ART_BYTES)
                            if duration <= 0.0 and results[0].get("trackTimeMillis"):
                                duration = float(results[0]["trackTimeMillis"]) / 1000.0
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
                if not title and not is_playing:
                    continue

                cache_key = f"{app_id}|{title}"
                thumb = await self._read_thumbnail_bytes(props.thumbnail if props else None, cache_key)

                start_sec = 0.0
                pos_sec = 0.0
                dur_sec = 0.0
                can_seek = False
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
                        is_playing=is_playing,
                        source="smtc",
                        hwnd=0,
                        thumbnail_bytes=thumb,
                        start_sec=start_sec,
                        position_sec=pos_sec,
                        duration_sec=dur_sec,
                        can_seek=can_seek,
                    ),
                ))
            except Exception:
                continue
        return result

    def _probe_win32_and_web_fallbacks(self, smtc_pairs, audio_peak: float):
        extras = []
        audio_sessions = list_app_audio_sessions()
        smtc_low = " ".join((info.app_id + " " + info.app_name).lower() for _s, info in smtc_pairs)

        # 1. Preferred desktop player (e.g. MusicBee) if not already in SMTC
        pref_path = (self._settings.get("music_player_path") or "").strip()
        pref_name = (self._settings.get("music_player_name") or "").strip()
        proc_key = os.path.splitext(os.path.basename(pref_path))[0].lower() if pref_path else pref_name.lower()

        if proc_key and proc_key not in smtc_low:
            hwnd, win_title = find_app_window(pref_path, pref_name)
            sess_match = next((s for s in audio_sessions if s["key"] == proc_key), None)
            if hwnd or sess_match:
                any_smtc_playing = any(info.is_playing for _s, info in smtc_pairs)
                display_name = pref_name or proc_key.capitalize()
                title, artist = _parse_window_track_title(win_title, display_name)
                audio_active = bool(sess_match and sess_match["active"])
                is_playing = audio_active or (audio_peak >= 0.0025 and not any_smtc_playing and title != display_name)

                now = time.monotonic()
                track_key = f"{artist}|{title}"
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
                self._cached_infos = []
                self._cached_selected = None
                return [], None

            selected = None
            if self._manual_selected_id:
                for info in infos:
                    if info.app_id == self._manual_selected_id:
                        selected = info
                        self._selected_app_id = info.app_id
                        break
                if selected is None:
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
            enriched = self._ensure_online_enrichment(selected.title, selected.artist, need_art=(not selected.thumbnail_bytes))
            if enriched:
                if not selected.thumbnail_bytes and enriched["art"]:
                    selected.thumbnail_bytes = enriched["art"]
                if enriched["synced"]:
                    selected.synced_lyrics = enriched["synced"]
                if enriched["plain"]:
                    selected.plain_lyrics = enriched["plain"]
                if selected.duration_sec <= 0.0 and enriched["duration"] > 0.0:
                    selected.duration_sec = enriched["duration"]
                    selected.position_sec = min(selected.position_sec, selected.duration_sec)

        with self._lock:
            self._cached_infos = infos
            self._cached_selected = selected
        return infos, selected

    def select_session(self, app_id: str):
        with self._lock:
            self._selected_app_id = app_id
            self._manual_selected_id = app_id
            for _s, info in self._sessions_cache:
                if info.app_id == app_id:
                    self._cached_selected = info
                    break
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
            self._cached_selected = self._sessions_cache[(cur + delta) % len(ids)][1]
        self._wake_evt.set()

    def _get_target_pair(self):
        with self._lock:
            if not self._sessions_cache:
                return None, None
            for pair in self._sessions_cache:
                if pair[1].app_id == self._selected_app_id:
                    return pair
            return self._sessions_cache[0]

    def toggle_play_pause(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            return False
        if info.source == "win32":
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_PLAY_PAUSE)
            self._wake_evt.set()
            return ok
        ok = self._dispatch(session.try_toggle_play_pause_async())
        self._wake_evt.set()
        return ok

    def next_track(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            return False
        if info.source == "win32":
            self._win32_elapsed = 0.0
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_NEXTTRACK)
            self._wake_evt.set()
            return ok
        ok = self._dispatch(session.try_skip_next_async())
        self._wake_evt.set()
        return ok

    def prev_track(self) -> bool:
        session, info = self._get_target_pair()
        if info is None:
            return False
        if info.source == "win32":
            self._win32_elapsed = 0.0
            ok = send_app_media_command(info.hwnd, APPCOMMAND_MEDIA_PREVIOUSTRACK)
            self._wake_evt.set()
            return ok
        ok = self._dispatch(session.try_skip_previous_async())
        self._wake_evt.set()
        return ok

    def seek_to(self, seconds: float) -> bool:
        session, info = self._get_target_pair()
        if info is None or not info.can_seek:
            return False
        sec = max(0.0, float(seconds))
        if info.duration_sec > 0:
            sec = min(info.duration_sec, sec)
        if info.source == "smtc" and session is not None:
            ticks = int((info.start_sec + sec) * 10_000_000)
            info.position_sec = sec
            ok = self._dispatch(session.try_change_playback_position_async(ticks))
            self._wake_evt.set()
            return ok
        return False

    def close(self):
        self._stop_evt.set()
        self._wake_evt.set()
        try:
            self._loop.call_soon_threadsafe(self._loop.stop)
        except Exception:
            pass
