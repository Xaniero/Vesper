use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct WeatherSnapshot {
    pub loaded: bool,
    pub city: String,
    pub temp_c: f32,
    #[allow(dead_code)]
    pub feels_like_c: f32,
    pub high_c: f32,
    pub low_c: f32,
    #[allow(dead_code)]
    pub wind_kmh: f32,
    pub desc: String,
    pub glyph: &'static str,
}

impl Default for WeatherSnapshot {
    fn default() -> Self {
        Self {
            loaded: false,
            city: "Memuat cuaca...".to_string(),
            temp_c: 0.0,
            feels_like_c: 0.0,
            high_c: 0.0,
            low_c: 0.0,
            wind_kmh: 0.0,
            desc: "Menghubungkan".to_string(),
            glyph: "cloud",
        }
    }
}

#[derive(Debug, Clone)]
struct WeatherConfig {
    enabled: bool,
    city: String,
    lat: Option<f64>,
    lon: Option<f64>,
    force_refresh: bool,
}

pub struct WeatherService {
    snap: Arc<Mutex<WeatherSnapshot>>,
    cfg: Arc<Mutex<WeatherConfig>>,
    stop: Arc<AtomicBool>,
}

impl WeatherService {
    pub fn start(enabled: bool, city: String, lat: Option<f64>, lon: Option<f64>) -> Self {
        let snap = Arc::new(Mutex::new(WeatherSnapshot::default()));
        let cfg = Arc::new(Mutex::new(WeatherConfig {
            enabled,
            city,
            lat,
            lon,
            force_refresh: true,
        }));
        let stop = Arc::new(AtomicBool::new(false));

        let snap_bg = Arc::clone(&snap);
        let cfg_bg = Arc::clone(&cfg);
        let stop_bg = Arc::clone(&stop);

        thread::spawn(move || {
            let mut last_fetch = Instant::now() - Duration::from_secs(3600);
            while !stop_bg.load(Ordering::Relaxed) {
                let (enabled, city, lat, lon, force) = {
                    let mut g = cfg_bg.lock().unwrap();
                    let f = g.force_refresh;
                    g.force_refresh = false;
                    (g.enabled, g.city.clone(), g.lat, g.lon, f)
                };
                if enabled && (force || last_fetch.elapsed() >= Duration::from_secs(900)) {
                    if let Some(w) = fetch_weather(&city, lat, lon) {
                        *snap_bg.lock().unwrap() = w;
                        last_fetch = Instant::now();
                    } else {
                        last_fetch = Instant::now() - Duration::from_secs(780);
                    }
                }
                for _ in 0..20 {
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if cfg_bg.lock().unwrap().force_refresh {
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
        });

        Self { snap, cfg, stop }
    }

    pub fn update_config(&self, enabled: bool, city: String, lat: Option<f64>, lon: Option<f64>) {
        let mut g = self.cfg.lock().unwrap();
        let changed = g.enabled != enabled || g.city != city || g.lat != lat || g.lon != lon;
        g.enabled = enabled;
        g.city = city;
        g.lat = lat;
        g.lon = lon;
        if changed {
            g.force_refresh = true;
        }
    }

    pub fn refresh_now(&self) {
        self.cfg.lock().unwrap().force_refresh = true;
    }

    pub fn snapshot(&self) -> WeatherSnapshot {
        self.snap.lock().unwrap().clone()
    }
}

impl Drop for WeatherService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn wmo_info(code: i32) -> (&'static str, &'static str) {
    match code {
        0 => ("Cerah", "sun"),
        1 | 2 => ("Cerah Berawan", "sun"),
        3 => ("Berawan", "cloud"),
        45 | 48 => ("Berkabut", "cloud"),
        51 | 53 | 55 | 56 | 57 => ("Gerimis", "rain"),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ("Hujan", "rain"),
        71 | 73 | 75 | 77 | 85 | 86 => ("Salju", "cloud"),
        95 | 96 | 99 => ("Badai Petir", "rain"),
        _ => ("Berawan", "cloud"),
    }
}

fn fetch_weather(city: &str, lat: Option<f64>, lon: Option<f64>) -> Option<WeatherSnapshot> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(5))
        .build();

    let (resolved_city, rlat, rlon) = if let (Some(la), Some(lo)) = (lat, lon) {
        let label = if city.trim().is_empty() { "Lokasi Anda".to_string() } else { city.trim().to_string() };
        (label, la, lo)
    } else if !city.trim().is_empty() {
        geocode_city(&agent, city.trim())?
    } else {
        geolocate_ip(&agent).unwrap_or_else(|| ("Jakarta".to_string(), -6.2088, 106.8456))
    };

    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={rlat:.4}&longitude={rlon:.4}&current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1"
    );
    let resp = agent.get(&url).set("User-Agent", "VesperRS/2.0").call().ok()?;
    let json: serde_json::Value = resp.into_json().ok()?;
    let cur = json.get("current")?;
    let temp = cur.get("temperature_2m")?.as_f64()? as f32;
    let feels = cur.get("apparent_temperature").and_then(|v| v.as_f64()).unwrap_or(temp as f64) as f32;
    let wind = cur.get("wind_speed_10m").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let code = cur.get("weather_code").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let high = json
        .pointer("/daily/temperature_2m_max/0")
        .and_then(|v| v.as_f64())
        .unwrap_or(temp as f64) as f32;
    let low = json
        .pointer("/daily/temperature_2m_min/0")
        .and_then(|v| v.as_f64())
        .unwrap_or(temp as f64) as f32;
    let (desc, glyph) = wmo_info(code);

    Some(WeatherSnapshot {
        loaded: true,
        city: resolved_city,
        temp_c: temp,
        feels_like_c: feels,
        high_c: high,
        low_c: low,
        wind_kmh: wind,
        desc: desc.to_string(),
        glyph,
    })
}

fn geocode_city(agent: &ureq::Agent, city: &str) -> Option<(String, f64, f64)> {
    let encoded: String = city
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=1&language=id&format=json");
    let json: serde_json::Value = agent.get(&url).call().ok()?.into_json().ok()?;
    let first = json.pointer("/results/0")?;
    let name = first.get("name")?.as_str()?.to_string();
    let lat = first.get("latitude")?.as_f64()?;
    let lon = first.get("longitude")?.as_f64()?;
    Some((name, lat, lon))
}

fn geolocate_ip(agent: &ureq::Agent) -> Option<(String, f64, f64)> {
    let json: serde_json::Value = agent
        .get("https://ipwho.is/")
        .set("User-Agent", "VesperRS/2.0")
        .call()
        .ok()?
        .into_json()
        .ok()?;
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    let city = json.get("city").and_then(|v| v.as_str()).unwrap_or("Lokasi Anda").to_string();
    let lat = json.get("latitude")?.as_f64()?;
    let lon = json.get("longitude")?.as_f64()?;
    Some((city, lat, lon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_wmo_weather_codes() {
        assert_eq!(wmo_info(0), ("Cerah", "sun"));
        assert_eq!(wmo_info(61), ("Hujan", "rain"));
        assert_eq!(wmo_info(3), ("Berawan", "cloud"));
    }
}
