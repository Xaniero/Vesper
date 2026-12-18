use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

use crate::platform::local_datetime;

const MAX_ICS_BYTES: usize = 3 * 1024 * 1024;
const POLL_INTERVAL_SECS: u64 = 1800;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEvent {
    pub title: String,
    pub time_label: String,
    pub calendar_name: String,
    pub all_day: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CalendarSnapshot {
    pub events_by_date: HashMap<String, Vec<CalendarEvent>>,
    pub status: String,
    pub total_events: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarSource {
    HttpsUrl(String),
    LocalFile(PathBuf),
}

#[derive(Debug, Clone)]
struct CalendarConfig {
    enabled: bool,
    name: String,
    source: String,
    force_refresh: bool,
}

pub struct ExternalCalendarService {
    snap: Arc<Mutex<CalendarSnapshot>>,
    cfg: Arc<Mutex<CalendarConfig>>,
    stop: Arc<AtomicBool>,
}

impl ExternalCalendarService {
    pub fn start(enabled: bool, name: String, source: String) -> Self {
        let snap = Arc::new(Mutex::new(CalendarSnapshot {
            events_by_date: HashMap::new(),
            status: if enabled && !source.trim().is_empty() {
                "Menghubungkan kalender...".to_string()
            } else {
                "Kalender eksternal nonaktif".to_string()
            },
            total_events: 0,
        }));
        let cfg = Arc::new(Mutex::new(CalendarConfig {
            enabled,
            name,
            source,
            force_refresh: enabled,
        }));
        let stop = Arc::new(AtomicBool::new(false));

        let snap_bg = Arc::clone(&snap);
        let cfg_bg = Arc::clone(&cfg);
        let stop_bg = Arc::clone(&stop);

        thread::spawn(move || {
            let mut last_fetch = Instant::now() - Duration::from_secs(POLL_INTERVAL_SECS + 60);
            while !stop_bg.load(Ordering::Relaxed) {
                let (enabled, name, source, force) = {
                    let mut g = cfg_bg.lock().unwrap();
                    let f = g.force_refresh;
                    g.force_refresh = false;
                    (g.enabled, g.name.clone(), g.source.clone(), f)
                };

                if !enabled || source.trim().is_empty() {
                    if force {
                        let mut sg = snap_bg.lock().unwrap();
                        sg.events_by_date.clear();
                        sg.total_events = 0;
                        sg.status = if !enabled {
                            "Kalender eksternal nonaktif".to_string()
                        } else {
                            "Tempel link .ics / webcal:// atau pilih file .ics".to_string()
                        };
                    }
                } else if force || last_fetch.elapsed() >= Duration::from_secs(POLL_INTERVAL_SECS) {
                    let cal_name = if name.trim().is_empty() {
                        "Kalender Lain"
                    } else {
                        name.trim()
                    };
                    match fetch_and_parse_calendar(&source, cal_name) {
                        Ok(events) => {
                            let total: usize = events.values().map(|v| v.len()).sum();
                            let mut sg = snap_bg.lock().unwrap();
                            sg.events_by_date = events;
                            sg.total_events = total;
                            sg.status = format!("Tersinkron ({total} jadwal)");
                            last_fetch = Instant::now();
                        }
                        Err(err) => {
                            let mut sg = snap_bg.lock().unwrap();
                            sg.status = err;
                            last_fetch = Instant::now() - Duration::from_secs(POLL_INTERVAL_SECS - 120);
                        }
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

    pub fn update_config(&self, enabled: bool, name: String, source: String) {
        let mut g = self.cfg.lock().unwrap();
        let changed = g.enabled != enabled || g.name != name || g.source != source;
        g.enabled = enabled;
        g.name = name;
        g.source = source;
        if changed {
            g.force_refresh = true;
        }
    }

    pub fn refresh_now(&self) {
        self.cfg.lock().unwrap().force_refresh = true;
    }

    pub fn snapshot(&self) -> CalendarSnapshot {
        self.snap.lock().unwrap().clone()
    }
}

impl Drop for ExternalCalendarService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn normalize_calendar_source(raw: &str) -> Result<CalendarSource, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Sumber kalender kosong".to_string());
    }
    let low = trimmed.to_lowercase();
    if low.starts_with("webcal://") {
        let https = format!("https://{}", &trimmed[9..]);
        validate_public_https_url(&https)?;
        return Ok(CalendarSource::HttpsUrl(https));
    }
    if low.starts_with("https://") {
        validate_public_https_url(trimmed)?;
        return Ok(CalendarSource::HttpsUrl(trimmed.to_string()));
    }
    if low.starts_with("http://") {
        return Err("Link kalender wajib memakai HTTPS atau webcal://".to_string());
    }
    let p = PathBuf::from(trimmed);
    if p.extension().and_then(|s| s.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("ics")) {
        if p.is_file() {
            return Ok(CalendarSource::LocalFile(p));
        }
        return Err("File .ics tidak ditemukan di path tersebut".to_string());
    }
    Err("Gunakan link https:// / webcal:// atau file lokal .ics".to_string())
}

fn validate_public_https_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("HTTPS://"))
        .ok_or_else(|| "URL wajib https://".to_string())?;
    let host_port = rest.split('/').next().unwrap_or("").split('?').next().unwrap_or("");
    let host = host_port.split('@').next_back().unwrap_or("").split(':').next().unwrap_or("").trim();
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") || host.contains("..") {
        return Err("Host kalender tidak valid".to_string());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_private_ip(ip) {
            return Err("Alamat IP lokal tidak diizinkan".to_string());
        }
        return Ok(());
    }
    let port: u16 = host_port
        .split(':')
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(443);
    if let Ok(addrs) = (host, port).to_socket_addrs() {
        for addr in addrs {
            if is_private_ip(addr.ip()) {
                return Err("Host mengarah ke jaringan lokal".to_string());
            }
        }
    }
    Ok(())
}

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn fetch_and_parse_calendar(source: &str, cal_name: &str) -> Result<HashMap<String, Vec<CalendarEvent>>, String> {
    let raw_text = match normalize_calendar_source(source)? {
        CalendarSource::LocalFile(p) => read_local_ics(&p)?,
        CalendarSource::HttpsUrl(url) => download_ics(&url)?,
    };
    let dt = local_datetime();
    let tz_offset_min = local_tz_offset_minutes();
    Ok(parse_ics_events(&raw_text, cal_name, dt.year, dt.month, dt.day, tz_offset_min))
}

fn read_local_ics(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|_| "Gagal membaca file .ics".to_string())?;
    if meta.len() as usize > MAX_ICS_BYTES {
        return Err("Ukuran file .ics terlalu besar (>3 MB)".to_string());
    }
    let bytes = fs::read(path).map_err(|_| "Gagal membuka file .ics".to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn download_ics(url: &str) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .redirects(3)
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", "VesperCalendarSync/2.0")
        .call()
        .map_err(|_| "Gagal mengunduh link .ics (cek koneksi / URL)".to_string())?;
    let mut buf = Vec::new();
    let mut reader = resp.into_reader().take((MAX_ICS_BYTES + 1) as u64);
    reader
        .read_to_end(&mut buf)
        .map_err(|_| "Gagal membaca data kalender .ics".to_string())?;
    if buf.len() > MAX_ICS_BYTES {
        return Err("Data kalender terlalu besar (>3 MB)".to_string());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub fn local_tz_offset_minutes() -> i32 {
    unsafe {
        let loc = GetLocalTime();
        let utc = GetSystemTime();
        let loc_total = ymd_to_days(loc.wYear as i32, loc.wMonth as u32, loc.wDay as u32) * 1440
            + (loc.wHour as i32) * 60
            + (loc.wMinute as i32);
        let utc_total = ymd_to_days(utc.wYear as i32, utc.wMonth as u32, utc.wDay as u32) * 1440
            + (utc.wHour as i32) * 60
            + (utc.wMinute as i32);
        loc_total - utc_total
    }
}

fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    for line in norm.split('\n') {
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
            }
        } else {
            out.push(line.to_string());
        }
    }
    out
}

fn unescape_ics_text(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    let mut chars = val.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedIcsDate {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    all_day: bool,
}

fn parse_ics_dt(raw: &str, tz_offset_min: i32) -> Option<ParsedIcsDate> {
    let s = raw.trim();
    if s.len() < 8 {
        return None;
    }
    let y: i32 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(4..6)?.parse().ok()?;
    let d: u32 = s.get(6..8)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    if s.len() == 8 {
        return Some(ParsedIcsDate {
            year: y,
            month: m,
            day: d,
            hour: 0,
            minute: 0,
            all_day: true,
        });
    }
    if !s.as_bytes().get(8).map_or(false, |&b| b == b'T' || b == b't') || s.len() < 13 {
        return Some(ParsedIcsDate {
            year: y,
            month: m,
            day: d,
            hour: 0,
            minute: 0,
            all_day: true,
        });
    }
    let hh: i32 = s.get(9..11)?.parse().ok()?;
    let mm: i32 = s.get(11..13)?.parse().ok()?;
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return None;
    }
    let is_utc = s.ends_with('Z') || s.ends_with('z');
    let mut total_min = hh * 60 + mm + if is_utc { tz_offset_min } else { 0 };
    let mut day_delta = 0i32;
    while total_min >= 1440 {
        total_min -= 1440;
        day_delta += 1;
    }
    while total_min < 0 {
        total_min += 1440;
        day_delta -= 1;
    }
    let base_jdn = ymd_to_days(y, m, d);
    let (ny, nm, nd) = days_to_ymd(base_jdn + day_delta);
    Some(ParsedIcsDate {
        year: ny,
        month: nm,
        day: nd,
        hour: (total_min / 60) as u32,
        minute: (total_min % 60) as u32,
        all_day: false,
    })
}

pub fn ymd_to_days(y: i32, m: u32, d: u32) -> i32 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u32;
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i32) - 719_468
}

pub fn days_to_ymd(z: i32) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i32) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y_final = if m <= 2 { y + 1 } else { y };
    (y_final, m, d)
}

fn day_of_week_monday0(days_since_epoch: i32) -> u32 {
    // 1970-01-01 was Thursday (3 in Mon=0..Sun=6)
    (days_since_epoch + 3).rem_euclid(7) as u32
}

pub fn days_between_iso(from_iso: &str, to_iso: &str) -> Option<i32> {
    let (y1, m1, d1) = parse_iso_ymd(from_iso)?;
    let (y2, m2, d2) = parse_iso_ymd(to_iso)?;
    Some(ymd_to_days(y2, m2, d2) - ymd_to_days(y1, m1, d1))
}

fn parse_iso_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

fn format_iso(y: i32, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn max_day_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

pub fn parse_ics_events(
    raw_text: &str,
    cal_name: &str,
    ref_year: i32,
    ref_month: u32,
    ref_day: u32,
    tz_offset_min: i32,
) -> HashMap<String, Vec<CalendarEvent>> {
    let mut events: HashMap<String, Vec<CalendarEvent>> = HashMap::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let lines = unfold_ics_lines(raw_text);
    let ref_days = ymd_to_days(ref_year, ref_month, ref_day);
    let win_start = ref_days - 90;
    let win_end = ref_days + 365;

    let mut in_event = false;
    let mut summary = String::new();
    let mut dtstart_raw = String::new();
    let mut dtend_raw = String::new();
    let mut rrule_raw = String::new();

    for line in lines {
        let up = line.trim().to_uppercase();
        if up == "BEGIN:VEVENT" {
            in_event = true;
            summary.clear();
            dtstart_raw.clear();
            dtend_raw.clear();
            rrule_raw.clear();
            continue;
        }
        if up == "END:VEVENT" {
            if in_event && !dtstart_raw.is_empty() {
                if let Some(st) = parse_ics_dt(&dtstart_raw, tz_offset_min) {
                    let title = if summary.trim().is_empty() {
                        "Jadwal".to_string()
                    } else {
                        summary.chars().take(72).collect()
                    };
                    let time_label = if st.all_day {
                        "Seharian".to_string()
                    } else {
                        format!("{:02}:{:02}", st.hour, st.minute)
                    };
                    let st_days = ymd_to_days(st.year, st.month, st.day);
                    let mut span_days = 1i32;
                    if let Some(en) = parse_ics_dt(&dtend_raw, tz_offset_min) {
                        let en_days = ymd_to_days(en.year, en.month, en.day);
                        let diff = if st.all_day && en.all_day {
                            en_days - st_days
                        } else {
                            (en_days - st_days) + 1
                        };
                        span_days = diff.clamp(1, 7);
                    }

                    let mut target_days: Vec<i32> = Vec::new();
                    let rrule_up = rrule_raw.to_uppercase();
                    if rrule_up.contains("FREQ=YEARLY") {
                        for yr in (ref_year - 1)..=(ref_year + 1) {
                            let md = st.day.min(max_day_in_month(yr, st.month));
                            let base = ymd_to_days(yr, st.month, md);
                            for offset in 0..span_days {
                                target_days.push(base + offset);
                            }
                        }
                    } else if rrule_up.contains("FREQ=WEEKLY") {
                        let mut bydays: Vec<u32> = Vec::new();
                        for part in rrule_up.split(';') {
                            if let Some(list) = part.strip_prefix("BYDAY=") {
                                for code in list.split(',') {
                                    let idx = match code.trim() {
                                        "MO" => Some(0),
                                        "TU" => Some(1),
                                        "WE" => Some(2),
                                        "TH" => Some(3),
                                        "FR" => Some(4),
                                        "SA" => Some(5),
                                        "SU" => Some(6),
                                        _ => None,
                                    };
                                    if let Some(i) = idx {
                                        bydays.push(i);
                                    }
                                }
                            }
                        }
                        if bydays.is_empty() {
                            bydays.push(day_of_week_monday0(st_days));
                        }
                        let start_d = win_start.max(st_days);
                        let end_d = ref_days + 180;
                        for d in start_d..=end_d {
                            if bydays.contains(&day_of_week_monday0(d)) {
                                target_days.push(d);
                            }
                        }
                    } else {
                        for offset in 0..span_days {
                            let d = st_days + offset;
                            if d >= win_start && d <= win_end {
                                target_days.push(d);
                            }
                        }
                    }

                    for d in target_days {
                        let (yy, mm, dd) = days_to_ymd(d);
                        let iso = format_iso(yy, mm, dd);
                        let dedup_key = (iso.clone(), title.clone(), time_label.clone());
                        if seen.insert(dedup_key) {
                            events.entry(iso).or_default().push(CalendarEvent {
                                title: title.clone(),
                                time_label: time_label.clone(),
                                calendar_name: cal_name.to_string(),
                                all_day: st.all_day,
                            });
                        }
                    }
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once(':') else {
            continue;
        };
        let key_base = key_raw.split(';').next().unwrap_or("").trim().to_uppercase();
        match key_base.as_str() {
            "SUMMARY" => summary = unescape_ics_text(val_raw),
            "DTSTART" => dtstart_raw = val_raw.trim().to_string(),
            "DTEND" => dtend_raw = val_raw.trim().to_string(),
            "RRULE" => rrule_raw = val_raw.trim().to_string(),
            _ => {}
        }
    }

    for list in events.values_mut() {
        list.sort_by(|a, b| {
            (!a.all_day)
                .cmp(&(!b.all_day))
                .then_with(|| a.time_label.cmp(&b.time_label))
                .then_with(|| a.title.cmp(&b.title))
        });
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_webcal_and_rejects_unsafe_sources() {
        let ok = normalize_calendar_source("webcal://calendar.google.com/calendar/ical/test/basic.ics");
        assert!(matches!(ok, Ok(CalendarSource::HttpsUrl(ref u)) if u.starts_with("https://calendar.google.com/")));
        assert!(normalize_calendar_source("http://example.com/a.ics").is_err());
        assert!(normalize_calendar_source("https://127.0.0.1/cal.ics").is_err());
        assert!(normalize_calendar_source("---").is_err());
    }

    #[test]
    fn parses_single_utc_all_day_yearly_and_weekly_events() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
SUMMARY:Rapat\\, Tim\r\n\
DTSTART:20261219T020000Z\r\n\
DTEND:20261219T030000Z\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
SUMMARY:Libur Nasional\r\n\
DTSTART;VALUE=DATE:20261225\r\n\
DTEND;VALUE=DATE:20261227\r\n\
RRULE:FREQ=YEARLY\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
SUMMARY:Kuliah Pagi\r\n\
DTSTART:20261214T083000\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        // +480 min = UTC+8 (WITA)
        let evs = parse_ics_events(ics, "Google", 2026, 12, 18, 480);
        let dec19 = evs.get("2026-12-19").expect("dec19 event");
        assert_eq!(dec19[0].title, "Rapat, Tim");
        assert_eq!(dec19[0].time_label, "10:00");
        assert!(!dec19[0].all_day);

        let dec25 = evs.get("2026-12-25").expect("dec25 all-day");
        assert_eq!(dec25[0].title, "Libur Nasional");
        assert!(dec25[0].all_day);
        assert!(evs.contains_key("2026-12-26"));
        assert!(evs.contains_key("2027-12-25"));

        // 2026-12-21 is Monday
        let dec21 = evs.get("2026-12-21").expect("weekly Monday event");
        assert_eq!(dec21[0].title, "Kuliah Pagi");
        assert_eq!(dec21[0].time_label, "08:30");
    }

    #[test]
    fn calculates_iso_date_differences() {
        assert_eq!(days_between_iso("2026-12-18", "2026-12-18"), Some(0));
        assert_eq!(days_between_iso("2026-12-18", "2026-12-19"), Some(1));
        assert_eq!(days_between_iso("2026-12-18", "2026-12-21"), Some(3));
        assert_eq!(days_between_iso("2026-12-18", "2026-12-15"), Some(-3));
    }
}
