use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::Interface;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as MediaManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

use crate::platform::{
    get_hwnd_proc_info, list_open_taskbar_windows, now_filetime_100ns, send_app_media_command,
    send_global_media_key,
};

const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;
const APPCOMMAND_MEDIA_NEXTTRACK: u16 = 11;
const APPCOMMAND_MEDIA_PREVIOUSTRACK: u16 = 12;
const APPCOMMAND_MEDIA_PLAY_PAUSE: u16 = 14;

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub ts: f64,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct MediaInfo {
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub is_win32: bool,
    pub hwnd: isize,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub captured_at: Option<Instant>,
    pub can_seek: bool,
    pub lyric_offset_sec: f64,
    pub art_bytes: Vec<u8>,
    pub synced_lyrics: Vec<LyricLine>,
    pub plain_lyrics: String,
}

impl MediaInfo {
    pub fn live_position(&self) -> f64 {
        let mut pos = self.position_sec.max(0.0);
        if self.is_playing {
            if let Some(t0) = self.captured_at {
                pos += t0.elapsed().as_secs_f64().min(15.0);
            }
        }
        if self.duration_sec > 0.0 {
            pos = pos.min(self.duration_sec);
        }
        pos
    }
}

#[derive(Debug, Clone, Default)]
pub struct MediaSnapshot {
    pub sessions: Vec<MediaInfo>,
    pub selected: Option<MediaInfo>,
}

#[derive(Debug, Clone)]
enum MediaCmd {
    TogglePlayPause,
    Next,
    Prev,
    Seek(f64),
    #[allow(dead_code)]
    SelectApp(String),
    CycleNext,
}

#[derive(Debug, Clone)]
struct EnrichedEntry {
    art: Vec<u8>,
    synced: Vec<LyricLine>,
    plain: String,
    duration: f64,
}

pub struct MediaController {
    snapshot: Arc<Mutex<MediaSnapshot>>,
    cmds: Arc<Mutex<Vec<MediaCmd>>>,
    stop: Arc<AtomicBool>,
    online_enrichment: Arc<AtomicBool>,
    detect_web: Arc<AtomicBool>,
}

impl MediaController {
    pub fn start(online_enrichment: bool, detect_web: bool) -> Self {
        let snapshot = Arc::new(Mutex::new(MediaSnapshot::default()));
        let cmds = Arc::new(Mutex::new(Vec::<MediaCmd>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let online_flag = Arc::new(AtomicBool::new(online_enrichment));
        let web_flag = Arc::new(AtomicBool::new(detect_web));

        let snap_bg = Arc::clone(&snapshot);
        let cmds_bg = Arc::clone(&cmds);
        let stop_bg = Arc::clone(&stop);
        let online_bg = Arc::clone(&online_flag);
        let web_bg = Arc::clone(&web_flag);

        thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let enrich_cache: Arc<Mutex<HashMap<String, EnrichedEntry>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let enrich_inflight: Arc<Mutex<HashSet<String>>> =
                Arc::new(Mutex::new(HashSet::new()));
            let mut selected_id: Option<String> = None;
            let mut win32_key = String::new();
            let mut win32_elapsed = 0.0f64;
            let mut win32_last = Instant::now();
            let mut web_key = String::new();
            let mut web_last_track: Option<(String, String, String, isize)> = None;
            let mut web_elapsed = 0.0f64;
            let mut web_last = Instant::now();
            let mut smtc_fallback_pos: HashMap<String, (f64, Instant)> = HashMap::new();
            let mut thumb_cache: HashMap<String, Vec<u8>> = HashMap::new();

            let mut mgr = MediaManager::RequestAsync()
                .ok()
                .and_then(|op| op.get().ok());
            let mut last_mgr_retry = Instant::now();

            while !stop_bg.load(Ordering::Relaxed) {
                if mgr.is_none() && last_mgr_retry.elapsed() >= Duration::from_secs(5) {
                    mgr = MediaManager::RequestAsync()
                        .ok()
                        .and_then(|op| op.get().ok());
                    last_mgr_retry = Instant::now();
                }
                let pending_cmds: Vec<MediaCmd> = {
                    let mut g = cmds_bg.lock().unwrap();
                    std::mem::take(&mut *g)
                };

                let mut sessions_out: Vec<MediaInfo> = Vec::new();
                let mut smtc_sessions = Vec::new();

                if let Some(ref m) = mgr {
                    if let Ok(list) = m.GetSessions() {
                        let allow_web = web_bg.load(Ordering::Relaxed);
                        for i in 0..list.Size().unwrap_or(0) {
                            let Ok(s) = list.GetAt(i) else { continue };
                            let app_id = s
                                .SourceAppUserModelId()
                                .map(|h| h.to_string())
                                .unwrap_or_default();
                            if !allow_web && is_browser_id(&app_id) {
                                continue;
                            }
                            let Ok(pb) = s.GetPlaybackInfo() else { continue };
                            let is_playing = pb.PlaybackStatus().ok() == Some(PlaybackStatus::Playing);
                            let props = s.TryGetMediaPropertiesAsync().ok().and_then(|o| o.get().ok());
                            let title = props
                                .as_ref()
                                .and_then(|p| p.Title().ok())
                                .map(|h| h.to_string().trim().to_string())
                                .unwrap_or_default();
                            let artist = props
                                .as_ref()
                                .and_then(|p| p.Artist().ok())
                                .map(|h| h.to_string().trim().to_string())
                                .unwrap_or_default();
                            let album = props
                                .as_ref()
                                .and_then(|p| p.AlbumTitle().ok())
                                .map(|h| h.to_string().trim().to_string())
                                .unwrap_or_default();
                            if title.is_empty() && !is_playing {
                                continue;
                            }

                            let ckey = format!("{app_id}|{artist}|{title}");
                            let art_bytes = if let Some(b) = thumb_cache.get(&ckey) {
                                b.clone()
                            } else {
                                let data = props
                                    .as_ref()
                                    .and_then(|p| p.Thumbnail().ok())
                                    .and_then(|t| read_thumbnail_bytes(&t))
                                    .unwrap_or_default();
                                if !data.is_empty() {
                                    if thumb_cache.len() >= 12 {
                                        thumb_cache.clear();
                                    }
                                    thumb_cache.insert(ckey, data.clone());
                                }
                                data
                            };

                            let mut pos_sec = 0.0f64;
                            let mut dur_sec = 0.0f64;
                            let mut can_seek = false;
                            if let Ok(tl) = s.GetTimelineProperties() {
                                let start_s = tl.StartTime().map(|d| d.Duration as f64 / 10_000_000.0).unwrap_or(0.0);
                                let end_s = tl.EndTime().map(|d| d.Duration as f64 / 10_000_000.0).unwrap_or(0.0);
                                let pos_s = tl.Position().map(|d| d.Duration as f64 / 10_000_000.0).unwrap_or(0.0);
                                if end_s > start_s {
                                    dur_sec = end_s - start_s;
                                    pos_sec = (pos_s - start_s).clamp(0.0, dur_sec);
                                    if is_playing {
                                        if let Ok(last_upd) = tl.LastUpdatedTime() {
                                            if last_upd.UniversalTime > 0 {
                                                let delta = (now_filetime_100ns() - last_upd.UniversalTime) as f64 / 10_000_000.0;
                                                if delta > 0.0 && delta < 600.0 {
                                                    pos_sec = (pos_sec + delta).min(dur_sec);
                                                }
                                            }
                                        }
                                    }
                                    can_seek = pb
                                        .Controls()
                                        .and_then(|c| c.IsPlaybackPositionEnabled())
                                        .unwrap_or(true);
                                }
                            }

                            // Fallback elapsed clock when SMTC player omits timeline (e.g. end_s == 0)
                            let track_sig = format!("{app_id}|{artist}|{title}");
                            if dur_sec <= 0.0 {
                                let now = Instant::now();
                                let entry = smtc_fallback_pos
                                    .entry(track_sig)
                                    .or_insert((0.0, now));
                                if is_playing {
                                    entry.0 += now.duration_since(entry.1).as_secs_f64().min(5.0);
                                }
                                entry.1 = now;
                                pos_sec = entry.0;
                            } else {
                                smtc_fallback_pos.remove(&track_sig);
                            }

                            let nice = clean_app_name(&app_id);
                            let info = MediaInfo {
                                app_id: app_id.clone(),
                                app_name: nice.clone(),
                                title: if title.is_empty() { nice } else { title },
                                artist,
                                album,
                                is_playing,
                                is_win32: false,
                                hwnd: 0,
                                position_sec: pos_sec,
                                duration_sec: dur_sec,
                                captured_at: Some(Instant::now()),
                                can_seek,
                                lyric_offset_sec: 0.0,
                                art_bytes,
                                synced_lyrics: Vec::new(),
                                plain_lyrics: String::new(),
                            };
                            smtc_sessions.push((s, info.app_id.clone(), info.duration_sec));
                            sessions_out.push(info);
                        }
                    }
                }

                // Desktop player & Web Browser window fallback (foobar2000 / YouTube / Spotify Web when SMTC misses them)
                let smtc_ids_low: String = sessions_out
                    .iter()
                    .map(|i| format!("{} {}", i.app_id, i.app_name).to_lowercase())
                    .collect::<Vec<_>>()
                    .join(" ");
                let open_wins = list_open_taskbar_windows(std::process::id());
                for win in &open_wins {
                    let key = win.proc_name.to_lowercase();
                    if !is_desktop_player(&key) || smtc_ids_low.contains(&key) {
                        continue;
                    }
                    let nice = clean_app_name(&key);
                    let (title, artist) = parse_window_track_title(&win.title, &nice);
                    if title.is_empty() || title.eq_ignore_ascii_case(&nice) {
                        continue;
                    }
                    let low_w = win.title.to_lowercase();
                    let is_playing = !(low_w.contains("[paused]") || low_w.contains("[stopped]"));
                    let tk = format!("{key}|{artist}|{title}");
                    let now = Instant::now();
                    if tk != win32_key {
                        win32_key = tk;
                        win32_elapsed = 0.0;
                    } else if is_playing {
                        win32_elapsed += now.duration_since(win32_last).as_secs_f64().min(5.0);
                    }
                    win32_last = now;
                    sessions_out.push(MediaInfo {
                        app_id: format!("win32:{key}"),
                        app_name: nice,
                        title,
                        artist,
                        album: String::new(),
                        is_playing,
                        is_win32: true,
                        hwnd: win.hwnd,
                        position_sec: win32_elapsed,
                        duration_sec: 0.0,
                        captured_at: Some(now),
                        can_seek: false,
                        lyric_offset_sec: 0.0,
                        art_bytes: Vec::new(),
                        synced_lyrics: Vec::new(),
                        plain_lyrics: String::new(),
                    });
                    break;
                }

                // Universal Web Browser fallback (YouTube / YouTube Music / Spotify Web / SoundCloud via WASAPI + Window Title)
                if web_bg.load(Ordering::Relaxed) {
                    let has_smtc_browser = sessions_out
                        .iter()
                        .any(|i| !i.is_win32 && is_browser_id(&i.app_id) && (i.is_playing || !i.title.is_empty()));
                    if !has_smtc_browser {
                        let active_audio = unsafe { active_wasapi_audio_procs() };
                        let mut found_web: Option<(String, String, String, String, isize, bool)> = None;
                        for win in &open_wins {
                            let key = win.proc_name.to_lowercase();
                            if !is_browser_id(&key) {
                                continue;
                            }
                            if let Some((title, artist, site)) = parse_browser_media_title(&win.title) {
                                let playing = active_audio.contains(&key);
                                let app_label = format!("{site} ({})", clean_app_name(&key).replace(" Web", ""));
                                if playing || found_web.is_none() {
                                    found_web = Some((key.clone(), app_label, title, artist, win.hwnd, playing));
                                    if playing {
                                        break;
                                    }
                                }
                            }
                        }
                        if found_web.is_none() {
                            if let Some((prev_key, prev_lbl, prev_title, prev_hwnd)) = &web_last_track {
                                if active_audio.contains(prev_key) {
                                    let (t, a) = prev_title
                                        .split_once('\x1f')
                                        .map(|(x, y)| (x.to_string(), y.to_string()))
                                        .unwrap_or_else(|| (prev_title.clone(), String::new()));
                                    found_web = Some((prev_key.clone(), prev_lbl.clone(), t, a, *prev_hwnd, true));
                                }
                            }
                        }
                        if let Some((bkey, app_label, title, artist, hwnd, is_playing)) = found_web {
                            web_last_track = Some((
                                bkey.clone(),
                                app_label.clone(),
                                format!("{title}\x1f{artist}"),
                                hwnd,
                            ));
                            let now = Instant::now();
                            let tk = format!("{bkey}|{artist}|{title}");
                            if tk != web_key {
                                web_key = tk;
                                web_elapsed = 0.0;
                            } else if is_playing {
                                web_elapsed += now.duration_since(web_last).as_secs_f64().min(5.0);
                            }
                            web_last = now;
                            sessions_out.push(MediaInfo {
                                app_id: format!("web:{bkey}"),
                                app_name: app_label,
                                title,
                                artist,
                                album: String::new(),
                                is_playing,
                                is_win32: true,
                                hwnd,
                                position_sec: web_elapsed,
                                duration_sec: 0.0,
                                captured_at: Some(now),
                                can_seek: false,
                                lyric_offset_sec: 0.0,
                                art_bytes: Vec::new(),
                                synced_lyrics: Vec::new(),
                                plain_lyrics: String::new(),
                            });
                        }
                    } else {
                        web_last_track = None;
                    }
                }

                // Enrich any foobar2000 session (SMTC or Win32) with %TEMP%\vesper_fb2k_state.json + lyrics!
                if let Some(fb) = read_foobar_bridge_state() {
                    let mut applied = false;
                    for info in &mut sessions_out {
                        if is_foobar_info(info) {
                            apply_foobar_bridge(info, &fb);
                            applied = true;
                        }
                    }
                    if !applied && fb.active && !fb.title.is_empty() {
                        let hwnd = list_open_taskbar_windows(std::process::id())
                            .into_iter()
                            .find(|w| w.proc_name.to_lowercase().contains("foobar"))
                            .map(|w| w.hwnd)
                            .unwrap_or(0);
                        let mut info = MediaInfo {
                            app_id: "bridge:foobar2000".to_string(),
                            app_name: "foobar2000".to_string(),
                            title: fb.title.clone(),
                            artist: fb.artist.clone(),
                            album: fb.album.clone(),
                            is_playing: fb.playing,
                            is_win32: true,
                            hwnd,
                            ..Default::default()
                        };
                        apply_foobar_bridge(&mut info, &fb);
                        sessions_out.push(info);
                    }
                }

                sessions_out.sort_by_key(|i| (!i.is_playing, i.is_win32, i.app_name.to_lowercase()));

                // Process queued user commands
                for cmd in pending_cmds {
                    match cmd {
                        MediaCmd::SelectApp(id) => selected_id = Some(id),
                        MediaCmd::CycleNext => {
                            if sessions_out.len() > 1 {
                                let cur_idx = selected_id
                                    .as_ref()
                                    .and_then(|sid| sessions_out.iter().position(|x| &x.app_id == sid))
                                    .unwrap_or(0);
                                selected_id = Some(sessions_out[(cur_idx + 1) % sessions_out.len()].app_id.clone());
                            }
                        }
                        MediaCmd::TogglePlayPause => {
                            let target = selected_id
                                .as_ref()
                                .and_then(|sid| sessions_out.iter().find(|x| &x.app_id == sid))
                                .or_else(|| sessions_out.first());
                            if let Some(t) = target {
                                if t.is_win32 {
                                    if !send_app_media_command(t.hwnd, APPCOMMAND_MEDIA_PLAY_PAUSE) {
                                        send_global_media_key(VK_MEDIA_PLAY_PAUSE);
                                    }
                                } else if let Some((sess, _, _)) = smtc_sessions.iter().find(|(_, id, _)| id == &t.app_id) {
                                    let ok = sess
                                        .TryTogglePlayPauseAsync()
                                        .ok()
                                        .and_then(|o| o.get().ok())
                                        .unwrap_or(false);
                                    if !ok {
                                        send_global_media_key(VK_MEDIA_PLAY_PAUSE);
                                    }
                                }
                            } else {
                                send_global_media_key(VK_MEDIA_PLAY_PAUSE);
                            }
                        }
                        MediaCmd::Next => {
                            let target = selected_id
                                .as_ref()
                                .and_then(|sid| sessions_out.iter().find(|x| &x.app_id == sid))
                                .or_else(|| sessions_out.first());
                            if let Some(t) = target {
                                if t.is_win32 {
                                    win32_elapsed = 0.0;
                                    if !send_app_media_command(t.hwnd, APPCOMMAND_MEDIA_NEXTTRACK) {
                                        send_global_media_key(VK_MEDIA_NEXT_TRACK);
                                    }
                                } else if let Some((sess, _, _)) = smtc_sessions.iter().find(|(_, id, _)| id == &t.app_id) {
                                    let _ = sess.TrySkipNextAsync().ok().and_then(|o| o.get().ok());
                                }
                            } else {
                                send_global_media_key(VK_MEDIA_NEXT_TRACK);
                            }
                        }
                        MediaCmd::Prev => {
                            let target = selected_id
                                .as_ref()
                                .and_then(|sid| sessions_out.iter().find(|x| &x.app_id == sid))
                                .or_else(|| sessions_out.first());
                            if let Some(t) = target {
                                if t.is_win32 {
                                    win32_elapsed = 0.0;
                                    if !send_app_media_command(t.hwnd, APPCOMMAND_MEDIA_PREVIOUSTRACK) {
                                        send_global_media_key(VK_MEDIA_PREV_TRACK);
                                    }
                                } else if let Some((sess, _, _)) = smtc_sessions.iter().find(|(_, id, _)| id == &t.app_id) {
                                    let _ = sess.TrySkipPreviousAsync().ok().and_then(|o| o.get().ok());
                                }
                            } else {
                                send_global_media_key(VK_MEDIA_PREV_TRACK);
                            }
                        }
                        MediaCmd::Seek(sec) => {
                            let target = selected_id
                                .as_ref()
                                .and_then(|sid| sessions_out.iter().find(|x| &x.app_id == sid))
                                .or_else(|| sessions_out.first());
                            if let Some(t) = target {
                                if is_foobar_info(t) && read_foobar_bridge_state().is_some() {
                                    write_foobar_bridge_seek(sec);
                                } else if t.is_win32 {
                                    win32_elapsed = sec.max(0.0);
                                    win32_last = Instant::now();
                                } else if t.can_seek {
                                    if let Some((sess, _, _)) = smtc_sessions.iter().find(|(_, id, _)| id == &t.app_id) {
                                        let ticks = (sec.max(0.0) * 10_000_000.0) as i64;
                                        let _ = sess.TryChangePlaybackPositionAsync(ticks).ok().and_then(|o| o.get().ok());
                                    }
                                } else {
                                    let sig = format!("{}|{}|{}", t.app_id, t.artist, t.title);
                                    smtc_fallback_pos.insert(sig, (sec.max(0.0), Instant::now()));
                                }
                            }
                        }
                    }
                }

                // Resolve active selection
                let mut selected = selected_id
                    .as_ref()
                    .and_then(|sid| sessions_out.iter().find(|x| &x.app_id == sid).cloned());
                if selected.is_none() || (!selected.as_ref().unwrap().is_playing && sessions_out.first().map_or(false, |f| f.is_playing)) {
                    selected = sessions_out.first().cloned();
                    selected_id = selected.as_ref().map(|s| s.app_id.clone());
                }

                // Online enrichment (LRCLIB + artist-verified iTunes art)
                if online_bg.load(Ordering::Relaxed) {
                    if let Some(ref mut sel) = selected {
                        let ekey = format!(
                            "{}|{}|{}",
                            sel.artist.to_lowercase(),
                            clean_search_piece(&sel.title).to_lowercase(),
                            if sel.duration_sec > 15.0 { (sel.duration_sec / 3.0).round() as i32 } else { 0 }
                        );
                        let cached = enrich_cache.lock().unwrap().get(&ekey).cloned();
                        if let Some(ent) = cached {
                            if sel.art_bytes.is_empty() && !ent.art.is_empty() {
                                sel.art_bytes = ent.art;
                            }
                            if sel.synced_lyrics.is_empty() && !ent.synced.is_empty() {
                                sel.synced_lyrics = ent.synced;
                            }
                            if sel.plain_lyrics.is_empty() && !ent.plain.is_empty() {
                                sel.plain_lyrics = ent.plain;
                            }
                            if sel.duration_sec <= 0.0 && ent.duration > 0.0 {
                                sel.duration_sec = ent.duration;
                            }
                        } else if !sel.title.is_empty() && sel.title != sel.app_name {
                            let mut inf = enrich_inflight.lock().unwrap();
                            if !inf.contains(&ekey) {
                                inf.insert(ekey.clone());
                                let title_c = sel.title.clone();
                                let artist_c = sel.artist.clone();
                                let album_c = sel.album.clone();
                                let need_art = sel.art_bytes.is_empty();
                                let dur_c = sel.duration_sec;
                                let cache_ref = Arc::clone(&enrich_cache);
                                let inf_ref = Arc::clone(&enrich_inflight);
                                thread::spawn(move || {
                                    let (synced, plain, mut dur) = fetch_lrclib(&title_c, &artist_c, dur_c);
                                    let mut art = Vec::new();
                                    if need_art {
                                        let eff_dur = if dur_c > 15.0 { dur_c } else { dur };
                                        let (ab, idur) = fetch_itunes_art(&title_c, &artist_c, &album_c, eff_dur);
                                        art = ab;
                                        if dur <= 0.0 && idur > 0.0 {
                                            dur = idur;
                                        }
                                    }
                                    {
                                        let mut cg = cache_ref.lock().unwrap();
                                        if !art.is_empty() || !synced.is_empty() || !plain.is_empty() {
                                            if cg.len() >= 20 {
                                                cg.clear();
                                            }
                                            cg.insert(ekey.clone(), EnrichedEntry { art, synced, plain, duration: dur });
                                        }
                                    }
                                    inf_ref.lock().unwrap().remove(&ekey);
                                });
                            }
                        }
                    }
                }

                if let Ok(mut sg) = snap_bg.lock() {
                    sg.sessions = sessions_out;
                    sg.selected = selected;
                }
                thread::sleep(Duration::from_millis(450));
            }
        });

        Self {
            snapshot,
            cmds,
            stop,
            online_enrichment: online_flag,
            detect_web: web_flag,
        }
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn toggle_play_pause(&self) {
        self.cmds.lock().unwrap().push(MediaCmd::TogglePlayPause);
    }

    pub fn next_track(&self) {
        self.cmds.lock().unwrap().push(MediaCmd::Next);
    }

    pub fn prev_track(&self) {
        self.cmds.lock().unwrap().push(MediaCmd::Prev);
    }

    pub fn seek_to(&self, sec: f64) {
        self.cmds.lock().unwrap().push(MediaCmd::Seek(sec));
    }

    pub fn cycle_session(&self) {
        self.cmds.lock().unwrap().push(MediaCmd::CycleNext);
    }

    pub fn set_flags(&self, online: bool, detect_web: bool) {
        self.online_enrichment.store(online, Ordering::Relaxed);
        self.detect_web.store(detect_web, Ordering::Relaxed);
    }
}

impl Drop for MediaController {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn read_thumbnail_bytes(
    thumb: &windows::Storage::Streams::IRandomAccessStreamReference,
) -> Option<Vec<u8>> {
    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let _ = stream.Seek(0);
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()? as usize;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

fn is_browser_id(s: &str) -> bool {
    let low = s.to_lowercase();
    ["brave", "chrome", "msedge", "firefox", "opera", "vivaldi", "arc", "zen", "floorp", "thorium", "waterfox"]
        .iter()
        .any(|k| low.contains(k))
}

pub fn parse_browser_media_title(window_title: &str) -> Option<(String, String, &'static str)> {
    let mut raw = window_title.trim().to_string();
    if raw.is_empty() {
        return None;
    }
    // Strip trailing browser brand names
    let browser_sufs = [
        " - Google Chrome",
        " - Brave",
        " - Microsoft Edge",
        " - Mozilla Firefox",
        " - Opera",
        " - Opera GX",
        " - Vivaldi",
        " - Arc",
        " - Zen Browser",
        " - Floorp",
        " - Thorium",
        " — Mozilla Firefox",
        " — Zen Browser",
    ];
    for suf in browser_sufs {
        if raw.len() > suf.len() && raw.to_lowercase().ends_with(&suf.to_lowercase()) {
            raw.truncate(raw.len() - suf.len());
            raw = raw.trim().to_string();
            break;
        }
    }
    // Strip leading notification count like "(2) " or "(14) "
    if raw.starts_with('(') {
        if let Some(end_p) = raw.find(')') {
            if end_p > 1 && raw[1..end_p].chars().all(|c| c.is_ascii_digit()) {
                raw = raw[end_p + 1..].trim().to_string();
            }
        }
    }
    let site_markers: [(&str, &str); 6] = [
        (" - YouTube Music", "YouTube Music"),
        (" - YouTube", "YouTube"),
        (" - SoundCloud", "SoundCloud"),
        (" | SoundCloud", "SoundCloud"),
        (" - Twitch", "Twitch"),
        (" • Spotify", "Spotify Web"),
    ];
    let mut site: Option<&'static str> = None;
    for (suf, label) in site_markers {
        if raw.len() > suf.len() && raw.to_lowercase().ends_with(&suf.to_lowercase()) {
            raw.truncate(raw.len() - suf.len());
            raw = raw.trim().to_string();
            site = Some(label);
            break;
        }
    }
    if site.is_none() {
        let low = raw.to_lowercase();
        for (marker, label) in [
            (" - youtube music - ", "YouTube Music"),
            (" - youtube - ", "YouTube"),
            (" - soundcloud - ", "SoundCloud"),
        ] {
            if let Some(pos) = low.rfind(marker) {
                raw.truncate(pos);
                raw = raw.trim().to_string();
                site = Some(label);
                break;
            }
        }
    }
    let site_name = site?;
    if raw.is_empty()
        || raw.eq_ignore_ascii_case("YouTube")
        || raw.eq_ignore_ascii_case("YouTube Music")
        || raw.eq_ignore_ascii_case("Home")
        || raw.eq_ignore_ascii_case("Subscriptions")
    {
        return None;
    }
    if let Some((left, right)) = raw.split_once(" - ") {
        let a = left.trim().to_string();
        let t = right.trim().to_string();
        if !t.is_empty() {
            return Some((t, a, site_name));
        }
    }
    Some((raw, site_name.to_string(), site_name))
}

fn is_desktop_player(s: &str) -> bool {
    let low = s.to_lowercase();
    ["foobar2000", "foobar", "musicbee", "aimp", "vlc", "winamp", "potplayer", "mpv"]
        .iter()
        .any(|k| low.contains(k))
}

pub fn clean_app_name(app_id: &str) -> String {
    let base = app_id.split('!').next().unwrap_or(app_id);
    let base = std::path::Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(base);
    let low = base.to_lowercase();
    for (needle, nice) in [
        ("foobar", "foobar2000"),
        ("musicbee", "MusicBee"),
        ("spotify", "Spotify"),
        ("brave", "Brave Web"),
        ("chrome", "Chrome Web"),
        ("msedge", "Edge Web"),
        ("firefox", "Firefox Web"),
        ("vlc", "VLC"),
        ("aimp", "AIMP"),
        ("applemusic", "Apple Music"),
    ] {
        if low.contains(needle) {
            return nice.to_string();
        }
    }
    if base.is_empty() {
        "Media".to_string()
    } else {
        base.chars().take(18).collect()
    }
}

pub fn strip_audio_ext(s: &str) -> &str {
    let low = s.to_lowercase();
    for ext in [".flac", ".mp3", ".m4a", ".opus", ".ogg", ".wav", ".aac", ".alac", ".wma"] {
        if low.ends_with(ext) {
            return &s[..s.len() - ext.len()];
        }
    }
    s
}

pub fn parse_window_track_title(window_title: &str, app_name: &str) -> (String, String) {
    let mut raw = window_title.trim().to_string();
    // Strip trailing [foobar2000...] and [paused]/[stopped]
    for _ in 0..2 {
        if let Some(pos) = raw.rfind('[') {
            if raw.ends_with(']') {
                let tag = raw[pos + 1..raw.len() - 1].to_lowercase();
                if tag.contains("foobar2000") || tag == "paused" || tag == "stopped" {
                    raw = raw[..pos].trim().to_string();
                }
            }
        }
    }
    for suf in [" - foobar2000", " - VLC media player", " - AIMP", " - MusicBee", " - Spotify"] {
        if raw.to_lowercase().ends_with(&suf.to_lowercase()) {
            raw.truncate(raw.len() - suf.len());
            raw = raw.trim().to_string();
        }
    }
    if raw.is_empty() || raw.eq_ignore_ascii_case(app_name) || raw.to_lowercase().starts_with("foobar2000") {
        return (app_name.to_string(), String::new());
    }
    // foobar2000 default: Artist - [Album #01] Title [// Track Artist]
    if let Some((left, right)) = raw.split_once(" - ") {
        let r = right.trim();
        if r.starts_with('[') {
            if let Some(end_b) = r.find(']') {
                let mut artist = left.trim().to_string();
                let mut title = r[end_b + 1..].trim().to_string();
                if let Some((t_l, t_r)) = title.split_once(" // ") {
                    let new_title = t_l.trim().to_string();
                    let new_art = t_r.trim().to_string();
                    title = new_title;
                    if !new_art.is_empty() {
                        artist = new_art;
                    }
                }
                title = strip_audio_ext(&title).trim().to_string();
                return (title, artist);
            }
        }
        let app_low = app_name.to_lowercase();
        if ["foobar", "aimp", "vlc", "winamp", "mpv"].iter().any(|p| app_low.contains(p)) {
            let t = strip_audio_ext(r).trim().to_string();
            return (t, left.trim().to_string());
        }
        return (strip_audio_ext(left.trim()).trim().to_string(), strip_audio_ext(r).trim().to_string());
    }
    (strip_audio_ext(&raw).trim().to_string(), String::new())
}

pub fn clean_search_piece(s: &str) -> String {
    let mut base = strip_audio_ext(s.trim()).to_string();
    // Strip common YouTube/channel suffixes
    for suf in [" - Topic", " - topic", " VEVO", "VEVO", " Official", " official"] {
        if base.ends_with(suf) && base.len() > suf.len() + 1 {
            base.truncate(base.len() - suf.len());
            base = base.trim().to_string();
        }
    }
    let mut out = String::with_capacity(base.len());
    let mut depth_p = 0i32;
    let mut depth_b = 0i32;
    for ch in base.chars() {
        match ch {
            '(' => depth_p += 1,
            ')' => depth_p = (depth_p - 1).max(0),
            '[' => depth_b += 1,
            ']' => depth_b = (depth_b - 1).max(0),
            _ if depth_p == 0 && depth_b == 0 => out.push(ch),
            _ => {}
        }
    }
    // Strip leading track numbers like "01. " or "02 - "
    let trimmed = out.trim();
    let stripped_num = {
        let bytes = trimmed.as_bytes();
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if (1..=3).contains(&i) && i < bytes.len() && matches!(bytes[i], b'.' | b'-' | b')') {
            trimmed[i + 1..].trim_start_matches([' ', '-', '.'])
        } else {
            trimmed
        }
    };
    stripped_num
        .split_whitespace()
        .filter(|w| {
            let low = w.to_lowercase();
            !matches!(low.as_str(), "official" | "video" | "audio" | "lyrics" | "lyric" | "mv" | "m/v" | "hd" | "4k" | "feat." | "feat" | "ft." | "ft")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn norm_cmp(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_artists(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split([',', ';', '&', '/']) {
        let n = norm_cmp(&clean_search_piece(part));
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn artist_match_penalty(user_artists: &[String], cand_artist: &str) -> Option<f64> {
    let Some(u0) = user_artists.first() else {
        return Some(0.0);
    };
    let cand_full = norm_cmp(cand_artist);
    if cand_full.is_empty() {
        return None;
    }
    let cand_list = split_artists(cand_artist);
    let cand_compact = cand_full.replace(' ', "");
    let u0_compact = u0.replace(' ', "");

    let exact_u0 = cand_list.contains(u0)
        || &cand_full == u0
        || (!u0_compact.is_empty() && cand_list.iter().any(|c| c.replace(' ', "") == u0_compact));
    if exact_u0 {
        if user_artists.len() > 1 && user_artists[..2].iter().all(|ua| cand_full.contains(ua)) {
            return Some(-4.0);
        }
        return Some(0.0);
    }
    if cand_full.contains(u0) {
        return Some(4.0);
    }
    if cand_list.iter().any(|c| c.len() >= 2 && u0.contains(c.as_str())) {
        return Some(6.0);
    }
    if u0_compact.len() >= 3 && (cand_compact.contains(&u0_compact) || (cand_compact.len() >= 3 && u0_compact.contains(&cand_compact))) {
        return Some(8.0);
    }
    for ua in &user_artists[1..] {
        if cand_list.contains(ua) || cand_full.contains(ua) {
            return Some(14.0);
        }
    }
    None
}

pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut offset_sec = 0.0f64;
    let mut rows = Vec::new();
    for line in lrc.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[offset:").or_else(|| trimmed.strip_prefix("[OFFSET:")) {
            if let Some(num) = rest.strip_suffix(']') {
                if let Ok(ms) = num.trim().parse::<i64>() {
                    offset_sec = (ms as f64 / 1000.0).clamp(-15.0, 15.0);
                }
            }
            continue;
        }
        let mut cursor = trimmed;
        let mut timestamps = Vec::new();
        while cursor.starts_with('[') {
            let Some(end) = cursor.find(']') else { break };
            let tag = &cursor[1..end];
            if let Some((m_s, s_s)) = tag.split_once(':') {
                if let Ok(mins) = m_s.parse::<u32>() {
                    if let Ok(secs) = s_s.parse::<f64>() {
                        timestamps.push((mins as f64 * 60.0 + secs - offset_sec).max(0.0));
                        cursor = &cursor[end + 1..];
                        continue;
                    }
                }
            }
            break;
        }
        let lyric = cursor.trim();
        if !lyric.is_empty() {
            for ts in timestamps {
                rows.push(LyricLine { ts, text: lyric.to_string() });
            }
        }
    }
    rows.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    rows
}

fn fetch_lrclib(title: &str, artist: &str, target_dur: f64) -> (Vec<LyricLine>, String, f64) {
    let ct = clean_search_piece(title);
    let artists = split_artists(artist);
    let pa = artists.first().cloned().unwrap_or_default();
    if ct.len() < 2 {
        return (Vec::new(), String::new(), 0.0);
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();

    // 1. Exact /api/get lookup first (faster & exact duration match)
    if !pa.is_empty() {
        let mut get_tries: Vec<Vec<(&str, String)>> = Vec::new();
        if target_dur > 15.0 {
            get_tries.push(vec![
                ("track_name", ct.clone()),
                ("artist_name", pa.clone()),
                ("duration", format!("{}", target_dur.round() as i32)),
            ]);
        }
        get_tries.push(vec![("track_name", ct.clone()), ("artist_name", pa.clone())]);
        for params in get_tries {
            let mut req = agent.get("https://lrclib.net/api/get").set("User-Agent", "VesperRS/2.0");
            for (k, v) in &params {
                req = req.query(k, v);
            }
            if let Ok(resp) = req.call() {
                if let Ok(obj) = resp.into_json::<serde_json::Value>() {
                    if let Some(sl) = obj.get("syncedLyrics").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        let rdur = obj.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let synced = parse_lrc(sl);
                        if !synced.is_empty() {
                            let plain = obj.get("plainLyrics").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                            return (synced, plain, rdur);
                        }
                    }
                }
            }
        }
    }

    let queries: Vec<Vec<(&str, String)>> = if !pa.is_empty() {
        vec![
            vec![("track_name", ct.clone()), ("artist_name", pa.clone())],
            vec![("q", format!("{pa} {ct}"))],
            vec![("track_name", pa.clone()), ("artist_name", ct.clone())],
        ]
    } else {
        vec![vec![("q", ct.clone())]]
    };
    for params in queries {
        let mut req = agent.get("https://lrclib.net/api/search").set("User-Agent", "VesperRS/2.0");
        for (k, v) in &params {
            req = req.query(k, v);
        }
        let Ok(resp) = req.call() else { continue };
        let Ok(rows) = resp.into_json::<Vec<serde_json::Value>>() else { continue };
        let mut best: Option<(&serde_json::Value, f64)> = None;
        let t_low = norm_cmp(&ct);
        for row in &rows {
            let has_sync = row.get("syncedLyrics").and_then(|v| v.as_str()).map_or(false, |s| !s.is_empty());
            let has_plain = row.get("plainLyrics").and_then(|v| v.as_str()).map_or(false, |s| !s.is_empty());
            if !has_sync && !has_plain {
                continue;
            }
            let rt = norm_cmp(&clean_search_piece(row.get("trackName").and_then(|v| v.as_str()).unwrap_or("")));
            let ra = norm_cmp(row.get("artistName").and_then(|v| v.as_str()).unwrap_or(""));
            let rdur = row.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let mut pen = if has_sync { 0.0 } else { 30.0 };
            if rt != t_low {
                pen += if rt.contains(&t_low) || t_low.contains(&rt) { 10.0 } else { 40.0 };
            }
            if !pa.is_empty() && !ra.contains(&pa) {
                pen += 35.0;
            }
            if target_dur > 15.0 && rdur > 0.0 {
                let d = (rdur - target_dur).abs();
                pen += if d <= 5.0 { d * 3.0 } else { 20.0 + d * 6.0 };
            }
            if best.map_or(true, |(_, bp)| pen < bp) {
                best = Some((row, pen));
            }
        }
        if let Some((row, _)) = best {
            let synced = parse_lrc(row.get("syncedLyrics").and_then(|v| v.as_str()).unwrap_or(""));
            let plain = row.get("plainLyrics").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let dur = row.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            return (synced, plain, dur);
        }
    }
    (Vec::new(), String::new(), 0.0)
}

fn fetch_itunes_art(title: &str, artist: &str, album: &str, target_dur: f64) -> (Vec<u8>, f64) {
    let ct = clean_search_piece(title);
    let t_norm = norm_cmp(&ct);
    if t_norm.len() < 2 {
        return (Vec::new(), 0.0);
    }
    let user_artists = split_artists(artist);
    let alb_norm = norm_cmp(&clean_search_piece(album));
    let user_ctx = format!("{} {} {}", title, artist, album).to_lowercase();
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();

    let mut terms = Vec::new();
    if user_artists.len() > 1 {
        terms.push((format!("{} {} {}", user_artists[0], user_artists[1], ct), None));
    }
    if let Some(pa) = user_artists.first() {
        terms.push((format!("{pa} {ct}"), None));
        terms.push((pa.clone(), Some("artistTerm")));
    } else {
        terms.push((ct.clone(), None));
    }

    let mut best_url = String::new();
    let mut best_dur = 0.0f64;
    let mut best_pen = 999.0f64;

    for (term, attr) in terms {
        let mut req = agent
            .get("https://itunes.apple.com/search")
            .set("User-Agent", "VesperRS/2.0")
            .query("term", &term)
            .query("media", "music")
            .query("entity", "song")
            .query("limit", if attr.is_some() { "25" } else { "15" });
        if let Some(a) = attr {
            req = req.query("attribute", a);
        }
        let Ok(resp) = req.call() else { continue };
        let Ok(json) = resp.into_json::<serde_json::Value>() else { continue };
        let Some(rows) = json.get("results").and_then(|v| v.as_array()) else { continue };
        for row in rows {
            let Some(art_url) = row.get("artworkUrl100").and_then(|v| v.as_str()) else { continue };
            let r_track = row.get("trackName").and_then(|v| v.as_str()).unwrap_or("");
            let r_artist = row.get("artistName").and_then(|v| v.as_str()).unwrap_or("");
            let r_album = row.get("collectionName").and_then(|v| v.as_str()).unwrap_or("");
            let Some(a_pen) = artist_match_penalty(&user_artists, r_artist) else {
                continue;
            };

            let rt_norm = norm_cmp(&clean_search_piece(r_track));
            let t_pen = if rt_norm == t_norm {
                0.0
            } else if rt_norm.contains(&t_norm) || t_norm.contains(&rt_norm) {
                8.0
            } else {
                continue;
            };

            let cand_low = format!("{r_track} {r_artist} {r_album}").to_lowercase();
            if ["karaoke", "in the style of", "originally performed by", "tribute"]
                .iter()
                .any(|j| cand_low.contains(j) && !user_ctx.contains(j))
            {
                continue;
            }
            let mut pen = a_pen + t_pen;
            if ["instrumental", "piano cover", "lullaby", "8-bit", "sped up", "slowed", "nightcore"]
                .iter()
                .any(|j| cand_low.contains(j) && !user_ctx.contains(j))
            {
                pen += 42.0;
            }
            if !alb_norm.is_empty() && norm_cmp(&clean_search_piece(r_album)).contains(&alb_norm) {
                pen -= 10.0;
            }
            let rdur = row.get("trackTimeMillis").and_then(|v| v.as_f64()).unwrap_or(0.0) / 1000.0;
            if target_dur > 15.0 && rdur > 0.0 {
                let d = (rdur - target_dur).abs();
                if d <= 3.0 {
                    pen -= 4.0;
                } else if d <= 7.0 {
                    pen += d * 1.5;
                } else {
                    pen += 12.0 + d.min(30.0);
                }
            }
            if pen < best_pen {
                best_pen = pen;
                best_url = art_url.replace("100x100bb", "256x256bb");
                best_dur = rdur;
            }
        }
        if best_pen <= 6.0 {
            break;
        }
    }

    if best_url.is_empty() {
        return (Vec::new(), 0.0);
    }
    if let Ok(resp) = agent.get(&best_url).set("User-Agent", "VesperRS/2.0").call() {
        let mut bytes = Vec::new();
        let mut reader = resp.into_reader();
        if std::io::Read::read_to_end(&mut std::io::Read::take(&mut reader, 512 * 1024), &mut bytes).is_ok() {
            return (bytes, best_dur);
        }
    }
    (Vec::new(), best_dur)
}

pub fn get_app_or_master_volume(app_hint: &str) -> (u8, bool) {
    if app_hint.to_lowercase().contains("foobar") {
        if let Some(fb) = read_foobar_bridge_state() {
            if let Some(v) = fb.vol {
                return (v, fb.muted.unwrap_or(v == 0));
            }
        }
    }
    unsafe {
        if let Some((vol, muted)) = find_wasapi_app_volume(app_hint, None, None) {
            return (vol, muted);
        }
        let Ok(enm): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return (100, false);
        };
        let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
            return (100, false);
        };
        let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return (100, false);
        };
        let v = ep.GetMasterVolumeLevelScalar().unwrap_or(1.0);
        let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        ((v * 100.0).round().clamp(0.0, 100.0) as u8, m)
    }
}

pub fn set_app_or_master_volume(app_hint: &str, pct: u8) {
    let pct = pct.min(100);
    if app_hint.to_lowercase().contains("foobar") {
        if let Some(fb) = read_foobar_bridge_state() {
            if fb.vol.is_some() {
                write_foobar_bridge_volume(pct);
                return;
            }
        }
    }
    unsafe {
        if find_wasapi_app_volume(app_hint, Some(pct), None).is_some() {
            return;
        }
        if let Ok(enm) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                if let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let _ = ep.SetMasterVolumeLevelScalar(pct as f32 / 100.0, std::ptr::null());
                    if pct > 0 {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

pub fn toggle_app_or_master_mute(app_hint: &str) -> (u8, bool) {
    if app_hint.to_lowercase().contains("foobar") {
        if let Some(fb) = read_foobar_bridge_state() {
            if let Some(v) = fb.vol {
                let next_muted = !fb.muted.unwrap_or(v == 0);
                write_foobar_bridge_mute();
                return (v, next_muted);
            }
        }
    }
    unsafe {
        if let Some((vol, muted)) = find_wasapi_app_volume(app_hint, None, Some(true)) {
            return (vol, muted);
        }
        if let Ok(enm) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                if let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = ep.SetMute(!cur, std::ptr::null());
                    let v = (ep.GetMasterVolumeLevelScalar().unwrap_or(1.0) * 100.0).round() as u8;
                    return (v, !cur);
                }
            }
        }
    }
    (100, false)
}

unsafe fn find_wasapi_app_volume(
    app_hint: &str,
    set_pct: Option<u8>,
    toggle_mute: Option<bool>,
) -> Option<(u8, bool)> {
    let hint = app_hint.to_lowercase();
    if hint.is_empty() {
        return None;
    }
    let enm: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let dev = enm.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
    let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None).ok()?;
    let enumerator = mgr.GetSessionEnumerator().ok()?;
    let count = enumerator.GetCount().ok()?;
    let mut matched = None;
    for i in 0..count {
        let Ok(ctrl) = enumerator.GetSession(i) else { continue };
        let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else { continue };
        let pid = ctrl2.GetProcessId().unwrap_or(0);
        if pid == 0 {
            continue;
        }
        let (proc_low, _) = get_hwnd_proc_info(pid);
        if proc_low.is_empty() {
            continue;
        }
        if hint.contains(&proc_low) || proc_low.contains(&hint) {
            if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                if let Some(p) = set_pct {
                    let _ = sav.SetMasterVolume(p as f32 / 100.0, std::ptr::null());
                    if p > 0 {
                        let _ = sav.SetMute(false, std::ptr::null());
                    }
                }
                if toggle_mute == Some(true) {
                    let cur = sav.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = sav.SetMute(!cur, std::ptr::null());
                }
                let v = (sav.GetMasterVolume().unwrap_or(1.0) * 100.0).round().clamp(0.0, 100.0) as u8;
                let m = sav.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                matched = Some((v, m));
            }
        }
    }
    matched
}

unsafe fn active_wasapi_audio_procs() -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(enm) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
        return out;
    };
    let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
        return out;
    };
    let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
        return out;
    };
    let Ok(enumerator) = mgr.GetSessionEnumerator() else {
        return out;
    };
    let count = enumerator.GetCount().unwrap_or(0);
    for i in 0..count {
        let Ok(ctrl) = enumerator.GetSession(i) else { continue };
        if ctrl.GetState().ok() != Some(AudioSessionStateActive) {
            continue;
        }
        let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else { continue };
        let pid = ctrl2.GetProcessId().unwrap_or(0);
        if pid == 0 {
            continue;
        }
        let (proc_low, _) = get_hwnd_proc_info(pid);
        if !proc_low.is_empty() {
            out.insert(proc_low);
        }
    }
    out
}

pub fn format_duration(sec: f64) -> String {
    let s = sec.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

struct FoobarBridgeState {
    active: bool,
    playing: bool,
    pos: f64,
    dur: f64,
    ts_ms: f64,
    ly_offset_ms: f64,
    vol: Option<u8>,
    muted: Option<bool>,
    title: String,
    artist: String,
    album: String,
    path: String,
}

fn pct_to_fb_db(pct: u8) -> f64 {
    if pct == 0 {
        -100.0
    } else {
        (20.0 * (pct as f64 / 100.0).log10()).clamp(-100.0, 0.0)
    }
}

fn fb_db_to_pct(db: f64) -> u8 {
    if db <= -99.5 {
        0
    } else {
        (10.0_f64.powf(db.clamp(-100.0, 0.0) / 20.0) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8
    }
}

fn is_foobar_info(info: &MediaInfo) -> bool {
    let ident = format!("{} {}", info.app_id, info.app_name).to_lowercase();
    ident.contains("foobar")
}

fn foobar_bridge_state_path() -> std::path::PathBuf {
    std::env::temp_dir().join("vesper_fb2k_state.json")
}

fn foobar_bridge_cmd_path() -> std::path::PathBuf {
    std::env::temp_dir().join("vesper_fb2k_cmd.json")
}

fn foobar_bridge_lyrics_path() -> std::path::PathBuf {
    std::env::temp_dir().join("vesper_fb2k_lyrics.json")
}

fn parse_foobar_bridge_json(raw: &str, now_sec: f64) -> Option<FoobarBridgeState> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
    if !active {
        return None;
    }
    let ts_ms = v.get("ts").and_then(|x| x.as_f64()).unwrap_or(0.0);
    if ts_ms > 0.0 && (now_sec - ts_ms / 1000.0).abs() > 8.5 {
        return None;
    }
    let vol = v
        .get("vol")
        .and_then(|x| x.as_f64())
        .map(|f| f.round().clamp(0.0, 100.0) as u8)
        .or_else(|| v.get("vol_db").and_then(|x| x.as_f64()).map(fb_db_to_pct));
    let muted = v.get("muted").and_then(|x| x.as_bool());
    Some(FoobarBridgeState {
        active,
        playing: v.get("playing").and_then(|x| x.as_bool()).unwrap_or(false),
        pos: v.get("pos").and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0),
        dur: v.get("dur").and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0),
        ts_ms,
        ly_offset_ms: v.get("ly_offset_ms").and_then(|x| x.as_f64()).unwrap_or(0.0),
        vol,
        muted,
        title: v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
        artist: v.get("artist").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
        album: v.get("album").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
        path: v.get("path").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

fn read_foobar_bridge_state() -> Option<FoobarBridgeState> {
    let path = foobar_bridge_state_path();
    let meta = std::fs::metadata(&path).ok()?;
    if let Ok(modified) = meta.modified() {
        if let Ok(age) = std::time::SystemTime::now().duration_since(modified) {
            if age.as_secs_f64() > 8.5 {
                return None;
            }
        }
    }
    let raw = std::fs::read_to_string(&path).ok()?;
    let now_sec = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    parse_foobar_bridge_json(&raw, now_sec)
}

fn read_foobar_bridge_lyrics(bpath: &str, btitle: &str) -> Option<(Vec<LyricLine>, String)> {
    let raw = std::fs::read_to_string(foobar_bridge_lyrics_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let lpath = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
    let ltitle = v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_lowercase();
    let bt_low = btitle.trim().to_lowercase();
    let matched = (!bpath.is_empty() && !lpath.is_empty() && bpath == lpath)
        || (!bt_low.is_empty() && !ltitle.is_empty() && bt_low == ltitle);
    if !matched {
        return None;
    }
    let mut synced = Vec::new();
    if let Some(arr) = v.get("lines").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(pair) = item.as_array() {
                if pair.len() >= 2 {
                    if let (Some(ts), Some(txt)) = (pair[0].as_f64(), pair[1].as_str()) {
                        synced.push(LyricLine { ts, text: txt.to_string() });
                    }
                }
            }
        }
    }
    let plain = v.get("plain").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    Some((synced, plain))
}

fn apply_foobar_bridge(info: &mut MediaInfo, fb: &FoobarBridgeState) {
    let now_sec = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let mut bpos = fb.pos;
    if fb.playing && fb.ts_ms > 0.0 {
        let delta = now_sec - (fb.ts_ms / 1000.0);
        if delta > 0.0 && delta < 6.5 {
            bpos += delta;
        }
    }
    if fb.dur > 0.0 {
        info.duration_sec = fb.dur;
        info.position_sec = bpos.clamp(0.0, fb.dur);
        info.captured_at = Some(Instant::now());
        info.can_seek = true;
    }
    info.lyric_offset_sec = fb.ly_offset_ms / 1000.0;
    if info.is_win32 {
        info.is_playing = fb.playing;
        if !fb.title.is_empty() {
            info.title = fb.title.clone();
        }
        if !fb.artist.is_empty() {
            info.artist = fb.artist.clone();
        }
    }
    if !fb.album.is_empty() && info.album.is_empty() {
        info.album = fb.album.clone();
    }
    if let Some((synced, plain)) = read_foobar_bridge_lyrics(&fb.path, &fb.title) {
        if !synced.is_empty() {
            info.synced_lyrics = synced;
        } else if !plain.is_empty() && info.plain_lyrics.is_empty() {
            info.plain_lyrics = plain;
        }
    }
}

fn write_foobar_bridge_cmd(payload: serde_json::Value) {
    let dst = foobar_bridge_cmd_path();
    let tmp = dst.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string(&payload) {
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, &dst);
        }
    }
}

fn write_foobar_bridge_seek(sec: f64) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    write_foobar_bridge_cmd(serde_json::json!({
        "id": format!("{}", now_ms),
        "cmd": "seek",
        "sec": (sec.max(0.0) * 1000.0).round() / 1000.0,
        "ts": now_ms,
    }));
}

fn write_foobar_bridge_volume(pct: u8) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let db = (pct_to_fb_db(pct) * 100.0).round() / 100.0;
    write_foobar_bridge_cmd(serde_json::json!({
        "id": format!("{}", now_ms),
        "cmd": "volume",
        "vol": pct,
        "db": db,
        "ts": now_ms,
    }));
}

fn write_foobar_bridge_mute() {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    write_foobar_bridge_cmd(serde_json::json!({
        "id": format!("{}", now_ms),
        "cmd": "mute",
        "ts": now_ms,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_foobar_window_titles() {
        assert_eq!(
            parse_window_track_title("Coldplay - [Parachutes #05] Yellow   [foobar2000]", "foobar2000"),
            ("Yellow".into(), "Coldplay".into())
        );
        assert_eq!(
            parse_window_track_title("Various Artists - [OST #02] Sparkle // RADWIMPS   [foobar2000 v2.1]", "foobar2000"),
            ("Sparkle".into(), "RADWIMPS".into())
        );
        assert_eq!(
            parse_window_track_title("Adele - Hello.flac   [foobar2000]", "foobar2000"),
            ("Hello".into(), "Adele".into())
        );
    }

    #[test]
    fn parses_lrc_with_offset() {
        let lrc = "[offset:500]\n[00:10.00]Hello\n[00:15.50]World\n";
        let rows = parse_lrc(lrc);
        assert_eq!(rows.len(), 2);
        assert!((rows[0].ts - 9.5).abs() < 0.01);
        assert_eq!(rows[1].text, "World");
    }

    #[test]
    fn matches_youtube_topic_and_multi_artists() {
        let u = split_artists("IVE - Topic");
        assert_eq!(u, vec!["ive".to_string()]);
        assert!(artist_match_penalty(&u, "IVE").is_some());
        assert!(artist_match_penalty(&u, "Coldplay").is_none());
        assert_eq!(clean_search_piece("01. All Night (Official MV)"), "All Night");
    }

    #[test]
    fn parses_vesper_fb2k_bridge_payload() {
        let now_sec = 1_700_000_000.0;
        let raw = r#"{"active":true,"playing":true,"pos":125.4,"dur":271.0,"vol":75,"muted":false,"ts":1700000000000,"title":"redrum","artist":"21 Savage","album":"american dream"}"#;
        let st = parse_foobar_bridge_json(raw, now_sec).unwrap();
        assert!(st.playing);
        assert!((st.pos - 125.4).abs() < 0.01);
        assert!((st.dur - 271.0).abs() < 0.01);
        assert_eq!(st.vol, Some(75));
        assert_eq!(st.muted, Some(false));
        assert_eq!(st.title, "redrum");
        assert!((pct_to_fb_db(100) - 0.0).abs() < 0.01);
        assert_eq!(fb_db_to_pct(-100.0), 0);
        assert_eq!(fb_db_to_pct(0.0), 100);
    }

    #[test]
    fn parses_youtube_and_web_browser_window_titles() {
        assert_eq!(
            parse_browser_media_title("(2) DopeNation - Kakalika (Lyrics) - YouTube - Google Chrome"),
            Some(("Kakalika (Lyrics)".into(), "DopeNation".into(), "YouTube"))
        );
        assert_eq!(
            parse_browser_media_title("IVE - Wild Bird - YouTube Music - Brave"),
            Some(("Wild Bird".into(), "IVE".into(), "YouTube Music"))
        );
        assert_eq!(parse_browser_media_title("YouTube - Google Chrome"), None);
    }
}
