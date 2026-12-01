from datetime import date, datetime, timedelta, timezone
import ipaddress
import os
import socket
import threading
import time
import urllib.parse
import urllib.request

MAX_ICS_BYTES = 2 * 1024 * 1024
REFRESH_INTERVAL_SEC = 1800


def normalize_calendar_source(raw: str):
    src = (raw or "").strip().strip('"')
    if not src:
        return "", ""
    low = src.lower()
    if low.startswith("webcal://"):
        src = "https://" + src[len("webcal://"):]
        low = src.lower()
    if low.startswith("https://"):
        return "url", src
    if low.endswith(".ics") and os.path.isfile(src):
        return "file", os.path.abspath(src)
    return "", ""


def is_safe_public_https_url(url: str) -> bool:
    try:
        parsed = urllib.parse.urlparse(url)
        if parsed.scheme != "https" or not parsed.hostname:
            return False
        host = parsed.hostname.strip().lower()
        if host in ("localhost", "127.0.0.1", "::1") or host.endswith(".local"):
            return False
        try:
            ip = ipaddress.ip_address(host)
            if ip.is_private or ip.is_loopback or ip.is_link_local or ip.is_reserved or ip.is_multicast:
                return False
        except ValueError:
            try:
                infos = socket.getaddrinfo(host, 443, proto=socket.IPPROTO_TCP)
                for info in infos[:4]:
                    ip = ipaddress.ip_address(info[4][0])
                    if ip.is_private or ip.is_loopback or ip.is_link_local or ip.is_reserved or ip.is_multicast:
                        return False
            except OSError:
                return False
        return True
    except Exception:
        return False


def _unescape_ics_text(val: str) -> str:
    return (
        val.replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
        .strip()
    )


def _parse_ics_dt(raw_val: str):
    val = (raw_val or "").strip()
    if len(val) == 8 and val.isdigit():
        try:
            d = date(int(val[0:4]), int(val[4:6]), int(val[6:8]))
            return d, "", True
        except ValueError:
            return None, "", True
    if len(val) >= 15 and val[8] == "T":
        try:
            y, m, d = int(val[0:4]), int(val[4:6]), int(val[6:8])
            hh, mm, ss = int(val[9:11]), int(val[11:13]), int(val[13:15])
            if val.endswith("Z"):
                dt_utc = datetime(y, m, d, hh, mm, ss, tzinfo=timezone.utc)
                dt_loc = dt_utc.astimezone()
                return dt_loc.date(), dt_loc.strftime("%H:%M"), False
            dt_loc = datetime(y, m, d, hh, mm, ss)
            return dt_loc.date(), dt_loc.strftime("%H:%M"), False
        except ValueError:
            return None, "", False
    return None, "", False


def parse_ics_events(ics_text: str, window_start: date = None, window_end: date = None):
    today = date.today()
    w_start = window_start or (today - timedelta(days=45))
    w_end = window_end or (today + timedelta(days=120))

    raw_lines = ics_text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    lines = []
    for ln in raw_lines:
        if ln.startswith((" ", "\t")) and lines:
            lines[-1] += ln[1:]
        else:
            lines.append(ln)

    events_by_date = {}
    in_event = False
    cur = {}

    def _emit(d_obj: date, title: str, time_str: str, all_day: bool):
        if d_obj < w_start or d_obj > w_end:
            return
        iso = d_obj.isoformat()
        bucket = events_by_date.setdefault(iso, [])
        key = (title, time_str)
        if not any((e["title"], e["time"]) == key for e in bucket):
            bucket.append({"title": title[:96], "time": time_str, "all_day": all_day})

    for ln in lines:
        if ln == "BEGIN:VEVENT":
            in_event = True
            cur = {}
            continue
        if ln == "END:VEVENT":
            in_event = False
            title = _unescape_ics_text(cur.get("SUMMARY", ""))
            d_start, t_str, all_day = _parse_ics_dt(cur.get("DTSTART", ""))
            if title and d_start is not None:
                rrule = cur.get("RRULE", "")
                if "FREQ=YEARLY" in rrule:
                    for yr in range(w_start.year, w_end.year + 1):
                        try:
                            _emit(date(yr, d_start.month, d_start.day), title, t_str, all_day)
                        except ValueError:
                            pass
                elif "FREQ=WEEKLY" in rrule and d_start <= w_end:
                    d_iter = d_start
                    if d_iter < w_start:
                        delta_weeks = ((w_start - d_iter).days // 7)
                        d_iter = d_iter + timedelta(weeks=delta_weeks)
                        while d_iter < w_start:
                            d_iter += timedelta(weeks=1)
                    while d_iter <= w_end:
                        _emit(d_iter, title, t_str, all_day)
                        d_iter += timedelta(weeks=1)
                else:
                    _emit(d_start, title, t_str, all_day)
                    d_end, _te, end_all_day = _parse_ics_dt(cur.get("DTEND", ""))
                    if d_end is not None and d_end > d_start:
                        last_day = (d_end - timedelta(days=1)) if end_all_day else d_end
                        span = min(7, (last_day - d_start).days)
                        for step in range(1, span + 1):
                            _emit(d_start + timedelta(days=step), title, "", True)
            cur = {}
            continue
        if not in_event or ":" not in ln:
            continue
        left, val = ln.split(":", 1)
        prop = left.split(";", 1)[0].strip().upper()
        if prop in ("SUMMARY", "DTSTART", "DTEND", "RRULE"):
            cur[prop] = val.strip()

    for iso in events_by_date:
        events_by_date[iso].sort(key=lambda e: (0 if e["all_day"] else 1, e["time"], e["title"].lower()))
    return events_by_date


class ExternalCalendarService:
    def __init__(self, settings: dict):
        self._settings = settings
        self._lock = threading.Lock()
        self._events = {}
        self._status = "Belum terhubung"
        self._last_fetch = 0.0
        self._fetching = False

    def get_events_map(self) -> dict:
        if not self._settings.get("ext_cal_enabled", False):
            return {}
        now = time.monotonic()
        if not self._fetching and (now - self._last_fetch) >= REFRESH_INTERVAL_SEC:
            self.trigger_refresh()
        with self._lock:
            return {k: list(v) for k, v in self._events.items()}

    def get_status(self) -> str:
        with self._lock:
            return self._status

    def force_refresh(self):
        self._last_fetch = 0.0
        self.trigger_refresh()

    def trigger_refresh(self):
        if not self._settings.get("ext_cal_enabled", False):
            with self._lock:
                self._events = {}
                self._status = "Nonaktif"
            return
        if self._fetching:
            return
        self._fetching = True
        threading.Thread(target=self._worker, daemon=True).start()

    def _worker(self):
        try:
            kind, src = normalize_calendar_source(self._settings.get("ext_cal_source", ""))
            if not kind:
                with self._lock:
                    self._events = {}
                    self._status = "Masukkan link .ics atau pilih file .ics"
                return

            raw_bytes = b""
            if kind == "file":
                if os.path.getsize(src) > MAX_ICS_BYTES:
                    with self._lock:
                        self._status = "File .ics terlalu besar (>2 MB)"
                    return
                with open(src, "rb") as fh:
                    raw_bytes = fh.read(MAX_ICS_BYTES)
            elif kind == "url":
                if not is_safe_public_https_url(src):
                    with self._lock:
                        self._status = "Link harus HTTPS publik yang valid"
                    return
                req = urllib.request.Request(src, headers={"User-Agent": "VesperDesktop/1.0"})
                with urllib.request.urlopen(req, timeout=8.0) as resp:
                    if not is_safe_public_https_url(resp.geturl()):
                        with self._lock:
                            self._status = "Redirect tidak aman diblokir"
                        return
                    raw_bytes = resp.read(MAX_ICS_BYTES + 1)
                    if len(raw_bytes) > MAX_ICS_BYTES:
                        with self._lock:
                            self._status = "Kalender terlalu besar (>2 MB)"
                        return

            text = raw_bytes.decode("utf-8", errors="replace")
            if "BEGIN:VCALENDAR" not in text:
                with self._lock:
                    self._events = {}
                    self._status = "Format bukan kalender iCal (.ics)"
                return

            parsed = parse_ics_events(text)
            total = sum(len(v) for v in parsed.values())
            with self._lock:
                self._events = parsed
                self._status = f"Tersinkron ({total} jadwal)"
        except Exception:
            with self._lock:
                self._status = "Gagal menyinkronkan (periksa link/internet)"
        finally:
            self._last_fetch = time.monotonic()
            self._fetching = False
