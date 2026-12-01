from dataclasses import dataclass
import json
import threading
import time
import urllib.parse
import urllib.request

from security_policy import is_safe_https_url

ALLOWED_WEATHER_HOSTS = ("api.open-meteo.com", "geocoding-api.open-meteo.com", "ipwho.is")
MAX_WEATHER_BYTES = 64 * 1024
REFRESH_INTERVAL_SEC = 900.0


@dataclass
class WeatherSnapshot:
    city: str = ""
    temp_c: float = 0.0
    high_c: float = 0.0
    low_c: float = 0.0
    humidity: int = 0
    condition: str = "Memuat..."
    icon_kind: str = "cloud"
    ready: bool = False


def _wmo_to_text_icon(code: int):
    if code == 0:
        return "Cerah", "sun"
    if code in (1, 2):
        return "Cerah Berawan", "sun"
    if code == 3:
        return "Berawan", "cloud"
    if code in (45, 48):
        return "Berkabut", "cloud"
    if code in (51, 53, 55, 56, 57):
        return "Gerimis", "rain"
    if code in (61, 63, 65, 66, 67, 80, 81, 82):
        return "Hujan", "rain"
    if code in (71, 73, 75, 77, 85, 86):
        return "Salju", "cloud"
    if code in (95, 96, 99):
        return "Badai Petir", "rain"
    return "Berawan", "cloud"


def _fetch_json(url: str, timeout: float = 5.0):
    if not is_safe_https_url(url, ALLOWED_WEATHER_HOSTS):
        return None
    req = urllib.request.Request(url, headers={"User-Agent": "VesperDesktop/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            if not is_safe_https_url(resp.geturl(), ALLOWED_WEATHER_HOSTS):
                return None
            raw = resp.read(MAX_WEATHER_BYTES + 1)
            if len(raw) > MAX_WEATHER_BYTES:
                return None
            return json.loads(raw.decode("utf-8", errors="replace"))
    except Exception:
        return None


def search_locations(query: str):
    clean = "".join(ch for ch in (query or "") if ch.isalpha() or ch in (" ", ".", "-")).strip()
    if sum(1 for ch in clean if ch.isalpha()) < 2:
        return []
    q = urllib.parse.urlencode({"name": clean[:60], "count": 10, "language": "id"})
    geo = _fetch_json(f"https://geocoding-api.open-meteo.com/v1/search?{q}")
    rows = []
    for item in (geo or {}).get("results") or []:
        name = (item.get("name") or "").strip()
        admin1 = (item.get("admin1") or "").strip()
        country = (item.get("country") or "").strip()
        lat = item.get("latitude")
        lon = item.get("longitude")
        if not name or lat is None or lon is None:
            continue
        parts = [p for p in (name, admin1, country) if p]
        short = f"{name}, {admin1}" if (admin1 and admin1.lower() != name.lower()) else name
        rows.append({
            "name": name,
            "short_label": short[:32],
            "full_label": ", ".join(parts)[:72],
            "lat": round(float(lat), 4),
            "lon": round(float(lon), 4),
        })
    return rows


class WeatherService:
    def __init__(self, settings: dict):
        self._settings = settings
        self._lock = threading.Lock()
        self._snap = WeatherSnapshot()
        self._last_fetch = 0.0
        self._last_loc_key = None
        self._inflight = False

    def get_snapshot(self) -> WeatherSnapshot:
        if not self._settings.get("weather_enabled", True):
            return WeatherSnapshot(city="", condition="Cuaca nonaktif", ready=False)
        city_query = (self._settings.get("weather_city") or "").strip()
        lat_val = self._settings.get("weather_lat")
        lon_val = self._settings.get("weather_lon")
        loc_key = (city_query.lower(), lat_val, lon_val)
        now = time.monotonic()
        need_fetch = (
            not self._inflight
            and (
                self._last_fetch == 0.0
                or loc_key != self._last_loc_key
                or (now - self._last_fetch) >= REFRESH_INTERVAL_SEC
            )
        )
        if need_fetch:
            self._inflight = True
            self._last_loc_key = loc_key
            threading.Thread(target=self._worker, args=(city_query, lat_val, lon_val), daemon=True).start()

        with self._lock:
            return WeatherSnapshot(**self._snap.__dict__)

    def force_refresh(self):
        self._last_fetch = 0.0

    def _worker(self, city_query: str, saved_lat, saved_lon):
        try:
            lat = saved_lat if isinstance(saved_lat, (int, float)) and -90.0 <= saved_lat <= 90.0 else None
            lon = saved_lon if isinstance(saved_lon, (int, float)) and -180.0 <= saved_lon <= 180.0 else None
            city_name = city_query

            if lat is None or lon is None:
                if city_query:
                    matches = search_locations(city_query)
                    if matches:
                        lat = matches[0]["lat"]
                        lon = matches[0]["lon"]
                        city_name = matches[0]["short_label"]
                else:
                    ip_info = _fetch_json("https://ipwho.is/")
                    if isinstance(ip_info, dict) and ip_info.get("success") is not False:
                        lat = ip_info.get("latitude")
                        lon = ip_info.get("longitude")
                        city_name = ip_info.get("city") or ip_info.get("region") or ""

            if lat is None or lon is None:
                lat, lon, city_name = -6.2088, 106.8456, "Jakarta"

            w_url = (
                "https://api.open-meteo.com/v1/forecast?"
                + urllib.parse.urlencode({
                    "latitude": f"{float(lat):.4f}",
                    "longitude": f"{float(lon):.4f}",
                    "current": "temperature_2m,relative_humidity_2m,weather_code",
                    "daily": "temperature_2m_max,temperature_2m_min",
                    "timezone": "auto",
                    "forecast_days": 1,
                })
            )
            data = _fetch_json(w_url)
            if isinstance(data, dict) and data.get("current"):
                cur = data["current"]
                daily = data.get("daily") or {}
                code = int(cur.get("weather_code", 3))
                cond, icon = _wmo_to_text_icon(code)
                hi_list = daily.get("temperature_2m_max") or [cur.get("temperature_2m", 0)]
                lo_list = daily.get("temperature_2m_min") or [cur.get("temperature_2m", 0)]
                snap = WeatherSnapshot(
                    city=str(city_name)[:24],
                    temp_c=float(cur.get("temperature_2m", 0.0)),
                    high_c=float(hi_list[0]),
                    low_c=float(lo_list[0]),
                    humidity=int(cur.get("relative_humidity_2m", 0)),
                    condition=cond,
                    icon_kind=icon,
                    ready=True,
                )
                with self._lock:
                    self._snap = snap
                    self._last_fetch = time.monotonic()
            else:
                with self._lock:
                    self._last_fetch = time.monotonic() - (REFRESH_INTERVAL_SEC - 120.0)
        except Exception:
            with self._lock:
                self._last_fetch = time.monotonic() - (REFRESH_INTERVAL_SEC - 120.0)
        finally:
            self._inflight = False
