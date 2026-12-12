use std::collections::BTreeMap;

use windows::core::{GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateExpired,
    EDataFlow, ERole, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};

use crate::platform::{get_hwnd_proc_info, to_wide};

#[derive(Debug, Clone)]
pub struct AudioSessionItem {
    pub proc_name: String,
    pub display_name: String,
    pub volume_pct: u8,
    pub muted: bool,
}

#[derive(Debug, Clone)]
pub struct AudioDeviceItem {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AudioMixerSnapshot {
    pub master_pct: u8,
    pub master_muted: bool,
    pub active_output_name: String,
    pub outputs: Vec<AudioDeviceItem>,
    pub inputs: Vec<AudioDeviceItem>,
    pub sessions: Vec<AudioSessionItem>,
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut std::ffi::c_void, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    _reserved: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}

#[repr(C)]
struct IPolicyConfigRaw {
    vtbl: *const IPolicyConfigVtbl,
}

fn pretty_proc_name(stem: &str) -> String {
    match stem {
        "chrome" => "Chrome".to_string(),
        "brave" => "Brave".to_string(),
        "msedge" => "Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "foobar2000" => "foobar2000".to_string(),
        "spotify" => "Spotify".to_string(),
        "discord" => "Discord".to_string(),
        "vlc" => "VLC".to_string(),
        "musicbee" => "MusicBee".to_string(),
        "aimp" => "AIMP".to_string(),
        "telegram" => "Telegram".to_string(),
        "obs64" => "OBS Studio".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "App".to_string(),
            }
        }
    }
}

pub fn capture_audio_snapshot() -> AudioMixerSnapshot {
    let mut out = AudioMixerSnapshot {
        master_pct: 100,
        master_muted: false,
        active_output_name: "Default Output".to_string(),
        outputs: Vec::new(),
        inputs: Vec::new(),
        sessions: Vec::new(),
    };

    unsafe {
        let Ok(enm): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };

        let mut default_id = String::new();
        if let Ok(def_dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            if let Ok(pw) = def_dev.GetId() {
                if let Ok(s) = pw.to_string() {
                    default_id = s;
                }
                CoTaskMemFree(Some(pw.0 as *const _));
            }
            if let Ok(ep) = def_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                let v = ep.GetMasterVolumeLevelScalar().unwrap_or(1.0);
                let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                out.master_pct = (v * 100.0).round().clamp(0.0, 100.0) as u8;
                out.master_muted = m;
            }
            if let Ok(mgr) = def_dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(senum) = mgr.GetSessionEnumerator() {
                    let count = senum.GetCount().unwrap_or(0);
                    let mut by_proc: BTreeMap<String, AudioSessionItem> = BTreeMap::new();
                    for i in 0..count {
                        let Ok(ctrl) = senum.GetSession(i) else { continue };
                        if ctrl.GetState().ok() == Some(AudioSessionStateExpired) {
                            continue;
                        }
                        let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                            continue;
                        };
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                        if pid == 0 {
                            continue;
                        }
                        let (proc_low, _) = get_hwnd_proc_info(pid);
                        if proc_low.is_empty() || proc_low == "audiodg" || proc_low == "svchost" {
                            continue;
                        }
                        let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                        let v = (sav.GetMasterVolume().unwrap_or(1.0) * 100.0)
                            .round()
                            .clamp(0.0, 100.0) as u8;
                        let m = sav.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        by_proc
                            .entry(proc_low.clone())
                            .and_modify(|e| {
                                e.volume_pct = e.volume_pct.max(v);
                                e.muted = e.muted && m;
                            })
                            .or_insert_with(|| AudioSessionItem {
                                display_name: pretty_proc_name(&proc_low),
                                proc_name: proc_low,
                                volume_pct: v,
                                muted: m,
                            });
                    }
                    out.sessions = by_proc.into_values().take(6).collect();
                }
            }
        }

        out.outputs = enumerate_devices(&enm, eRender, &default_id);
        if let Some(def) = out.outputs.iter().find(|d| d.is_default) {
            out.active_output_name = def.name.clone();
        }
        let mut def_in_id = String::new();
        if let Ok(def_in) = enm.GetDefaultAudioEndpoint(eCapture, eMultimedia) {
            if let Ok(pw) = def_in.GetId() {
                if let Ok(s) = pw.to_string() {
                    def_in_id = s;
                }
                CoTaskMemFree(Some(pw.0 as *const _));
            }
        }
        out.inputs = enumerate_devices(&enm, eCapture, &def_in_id);
    }

    out
}

unsafe fn enumerate_devices(
    enm: &IMMDeviceEnumerator,
    flow: EDataFlow,
    default_id: &str,
) -> Vec<AudioDeviceItem> {
    let mut list = Vec::new();
    let Ok(coll) = enm.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
        return list;
    };
    let cnt = coll.GetCount().unwrap_or(0);
    for i in 0..cnt {
        let Ok(dev) = coll.Item(i) else { continue };
        let id = match dev.GetId() {
            Ok(pw) => {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const _));
                s
            }
            Err(_) => continue,
        };
        let name = dev
            .OpenPropertyStore(STGM_READ)
            .ok()
            .and_then(|st| st.GetValue(&PKEY_Device_FriendlyName).ok())
            .map(|pv| pv.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Device {}", i + 1));
        let is_default = !default_id.is_empty() && id == default_id;
        list.push(AudioDeviceItem { id, name, is_default });
    }
    list
}

pub fn set_master_volume(pct: u8) {
    let pct = pct.min(100);
    unsafe {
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

pub fn toggle_master_mute() {
    unsafe {
        if let Ok(enm) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                if let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = ep.SetMute(!cur, std::ptr::null());
                }
            }
        }
    }
}

pub fn set_session_volume(proc_name: &str, pct: u8) {
    let target = proc_name.to_lowercase();
    let pct = pct.min(100);
    unsafe {
        let Ok(enm): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) else { return };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> = dev.Activate(CLSCTX_ALL, None) else { return };
        let Ok(senum) = mgr.GetSessionEnumerator() else { return };
        let count = senum.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = senum.GetSession(i) else { continue };
            let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else { continue };
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let (p_low, _) = get_hwnd_proc_info(pid);
            if p_low == target {
                if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = sav.SetMasterVolume(pct as f32 / 100.0, std::ptr::null());
                    if pct > 0 {
                        let _ = sav.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

pub fn toggle_session_mute(proc_name: &str) {
    let target = proc_name.to_lowercase();
    unsafe {
        let Ok(enm): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dev) = enm.GetDefaultAudioEndpoint(eRender, eMultimedia) else { return };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> = dev.Activate(CLSCTX_ALL, None) else { return };
        let Ok(senum) = mgr.GetSessionEnumerator() else { return };
        let count = senum.GetCount().unwrap_or(0);
        let mut desired_mute: Option<bool> = None;
        for i in 0..count {
            let Ok(ctrl) = senum.GetSession(i) else { continue };
            let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else { continue };
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let (p_low, _) = get_hwnd_proc_info(pid);
            if p_low == target {
                if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                    let next = *desired_mute.get_or_insert_with(|| {
                        !sav.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                    });
                    let _ = sav.SetMute(next, std::ptr::null());
                }
            }
        }
    }
}

pub fn set_default_audio_device(device_id: &str) -> bool {
    if device_id.is_empty() {
        return false;
    }
    unsafe {
        let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = windows::Win32::System::Com::CoCreateInstance::<_, windows::core::IUnknown>(
            &CLSID_POLICY_CONFIG_CLIENT,
            None,
            CLSCTX_ALL,
        );
        let Ok(unk) = hr else { return false };
        if unk.query(&IID_POLICY_CONFIG, &mut raw).is_err() || raw.is_null() {
            return false;
        }
        let pc = raw as *mut IPolicyConfigRaw;
        let wide = to_wide(device_id);
        let r1 = ((*(*pc).vtbl).set_default_endpoint)(raw, PCWSTR(wide.as_ptr()), eConsole);
        let r2 = ((*(*pc).vtbl).set_default_endpoint)(raw, PCWSTR(wide.as_ptr()), eMultimedia);
        let _ = ((*(*pc).vtbl).set_default_endpoint)(raw, PCWSTR(wide.as_ptr()), eCommunications);
        ((*(*pc).vtbl).release)(raw);
        r1.is_ok() || r2.is_ok()
    }
}
