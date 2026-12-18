use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::platform::to_wide;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Headphone,
    Keyboard,
    Gamepad,
    Other,
}

#[derive(Debug, Clone)]
pub struct PeripheralBattery {
    pub name: String,
    pub percent: u8,
    pub charging: bool,
    pub kind: DeviceKind,
}

#[derive(Debug, Clone, Default)]
pub struct PeripheralSnapshot {
    pub devices: Vec<PeripheralBattery>,
}

pub struct PeripheralBatteryService {
    enabled: Arc<AtomicBool>,
    refresh_flag: Arc<AtomicBool>,
    latest: Arc<Mutex<PeripheralSnapshot>>,
}

impl PeripheralBatteryService {
    pub fn start(enabled: bool) -> Self {
        let en = Arc::new(AtomicBool::new(enabled));
        let rf = Arc::new(AtomicBool::new(true));
        let latest = Arc::new(Mutex::new(PeripheralSnapshot::default()));

        let en_bg = Arc::clone(&en);
        let rf_bg = Arc::clone(&rf);
        let latest_bg = Arc::clone(&latest);

        std::thread::Builder::new()
            .name("vesper-periph-bat".to_string())
            .spawn(move || {
                let mut last_poll = Instant::now() - Duration::from_secs(60);
                loop {
                    let is_on = en_bg.load(Ordering::Relaxed);
                    if !is_on {
                        if let Ok(mut g) = latest_bg.lock() {
                            if !g.devices.is_empty() {
                                g.devices.clear();
                            }
                        }
                        std::thread::sleep(Duration::from_millis(800));
                        continue;
                    }
                    let want = rf_bg.swap(false, Ordering::Relaxed)
                        || last_poll.elapsed() >= Duration::from_secs(12);
                    if want {
                        let devs = scan_wireless_batteries();
                        if let Ok(mut g) = latest_bg.lock() {
                            g.devices = devs;
                        }
                        last_poll = Instant::now();
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            })
            .ok();

        Self {
            enabled: en,
            refresh_flag: rf,
            latest,
        }
    }

    pub fn set_enabled(&self, on: bool) {
        let prev = self.enabled.swap(on, Ordering::Relaxed);
        if on && !prev {
            self.refresh_flag.store(true, Ordering::Relaxed);
        } else if !on {
            if let Ok(mut g) = self.latest.lock() {
                g.devices.clear();
            }
        }
    }

    pub fn refresh_now(&self) {
        if self.enabled.load(Ordering::Relaxed) {
            self.refresh_flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> PeripheralSnapshot {
        self.latest.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DevGuid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DevPropKey {
    fmtid: DevGuid,
    pid: u32,
}

#[repr(C)]
struct SpDevInfoData {
    cb_size: u32,
    class_guid: DevGuid,
    dev_inst: u32,
    reserved: usize,
}

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: DevGuid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version_number: u16,
}

#[repr(C)]
#[derive(Default)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_ALLCLASSES: u32 = 0x0000_0004;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
const DEVPROP_TYPE_BYTE: u32 = 0x0000_0003;
const DEVPROP_TYPE_UINT32: u32 = 0x0000_0007;
const DEVPROP_TYPE_GUID: u32 = 0x0000_000D;
const DEVPROP_TYPE_STRING: u32 = 0x0000_0012;
const GENERIC_READ_FLAG: u32 = 0x8000_0000;
const GENERIC_WRITE_FLAG: u32 = 0x4000_0000;

const DEVPKEY_BATTERY_LEVEL: DevPropKey = DevPropKey {
    fmtid: DevGuid {
        d1: 0x104ea319,
        d2: 0x6ee2,
        d3: 0x4701,
        d4: [0xbd, 0x47, 0x8d, 0xdb, 0xf4, 0x25, 0xbb, 0xe5],
    },
    pid: 2,
};

const DEVPKEY_DEVICE_FRIENDLY_NAME: DevPropKey = DevPropKey {
    fmtid: DevGuid {
        d1: 0xa45c254e,
        d2: 0xdf1c,
        d3: 0x4efd,
        d4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    },
    pid: 14,
};

const DEVPKEY_DEVICE_DESC: DevPropKey = DevPropKey {
    fmtid: DevGuid {
        d1: 0xa45c254e,
        d2: 0xdf1c,
        d3: 0x4efd,
        d4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    },
    pid: 2,
};

const DEVPKEY_DEVICE_CONTAINER_ID: DevPropKey = DevPropKey {
    fmtid: DevGuid {
        d1: 0x8c7ed206,
        d2: 0x3f8a,
        d3: 0x4827,
        d4: [0xb3, 0xab, 0xae, 0x9e, 0x1f, 0xae, 0xfc, 0x6c],
    },
    pid: 2,
};

type SetupDiGetClassDevsWFn =
    unsafe extern "system" fn(*const DevGuid, *const u16, *mut c_void, u32) -> HANDLE;
type SetupDiEnumDeviceInfoFn = unsafe extern "system" fn(HANDLE, u32, *mut SpDevInfoData) -> i32;
type SetupDiGetDevicePropertyWFn = unsafe extern "system" fn(
    HANDLE,
    *const SpDevInfoData,
    *const DevPropKey,
    *mut u32,
    *mut u8,
    u32,
    *mut u32,
    u32,
) -> i32;
type SetupDiEnumDeviceInterfacesFn = unsafe extern "system" fn(
    HANDLE,
    *const c_void,
    *const DevGuid,
    u32,
    *mut SpDeviceInterfaceData,
) -> i32;
type SetupDiGetDeviceInterfaceDetailWFn = unsafe extern "system" fn(
    HANDLE,
    *const SpDeviceInterfaceData,
    *mut c_void,
    u32,
    *mut u32,
    *mut c_void,
) -> i32;
type SetupDiDestroyDeviceInfoListFn = unsafe extern "system" fn(HANDLE) -> i32;

type HidDGetHidGuidFn = unsafe extern "system" fn(*mut DevGuid);
type HidDGetAttributesFn = unsafe extern "system" fn(HANDLE, *mut HiddAttributes) -> u8;
type HidDGetStringFn = unsafe extern "system" fn(HANDLE, *mut c_void, u32) -> u8;
type HidDGetPreparsedDataFn = unsafe extern "system" fn(HANDLE, *mut *mut c_void) -> u8;
type HidDFreePreparsedDataFn = unsafe extern "system" fn(*mut c_void) -> u8;
type HidPGetCapsFn = unsafe extern "system" fn(*mut c_void, *mut HidpCaps) -> i32;
type HidDFeatureFn = unsafe extern "system" fn(HANDLE, *mut c_void, u32) -> u8;

#[repr(C)]
#[derive(Default)]
struct XInputBatteryInfo {
    battery_type: u8,
    battery_level: u8,
}

type XInputGetBatteryInfoFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInfo) -> u32;

pub fn scan_wireless_batteries() -> Vec<PeripheralBattery> {
    let mut out = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut seen_containers: HashSet<[u8; 16]> = HashSet::new();

    scan_pnp_batteries(&mut out, &mut seen_names, &mut seen_containers);
    scan_hid_dongle_batteries(&mut out, &mut seen_names);
    scan_xinput_batteries(&mut out, &mut seen_names);

    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.truncate(8);
    out
}

fn scan_pnp_batteries(
    out: &mut Vec<PeripheralBattery>,
    seen_names: &mut HashSet<String>,
    seen_containers: &mut HashSet<[u8; 16]>,
) {
    unsafe {
        let dll = to_wide("setupapi.dll");
        let Ok(hm) = LoadLibraryW(PCWSTR(dll.as_ptr())) else { return };
        let get_devs: Option<SetupDiGetClassDevsWFn> =
            GetProcAddress(hm, windows::core::s!("SetupDiGetClassDevsW"))
                .map(|f| std::mem::transmute(f));
        let enum_info: Option<SetupDiEnumDeviceInfoFn> =
            GetProcAddress(hm, windows::core::s!("SetupDiEnumDeviceInfo"))
                .map(|f| std::mem::transmute(f));
        let get_prop: Option<SetupDiGetDevicePropertyWFn> =
            GetProcAddress(hm, windows::core::s!("SetupDiGetDevicePropertyW"))
                .map(|f| std::mem::transmute(f));
        let destroy_list: Option<SetupDiDestroyDeviceInfoListFn> =
            GetProcAddress(hm, windows::core::s!("SetupDiDestroyDeviceInfoList"))
                .map(|f| std::mem::transmute(f));

        let (Some(get_devs), Some(enum_info), Some(get_prop), Some(destroy_list)) =
            (get_devs, enum_info, get_prop, destroy_list)
        else {
            return;
        };

        let hdev = get_devs(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        );
        if hdev.0.is_null() || hdev == INVALID_HANDLE_VALUE {
            return;
        }

        let mut info = SpDevInfoData {
            cb_size: size_of::<SpDevInfoData>() as u32,
            class_guid: DevGuid { d1: 0, d2: 0, d3: 0, d4: [0; 8] },
            dev_inst: 0,
            reserved: 0,
        };
        let mut idx = 0u32;
        while enum_info(hdev, idx, &mut info) != 0 {
            idx += 1;
            let mut ptype = 0u32;
            let mut bat_buf = [0u8; 4];
            let mut req = 0u32;
            if get_prop(
                hdev,
                &info,
                &DEVPKEY_BATTERY_LEVEL,
                &mut ptype,
                bat_buf.as_mut_ptr(),
                bat_buf.len() as u32,
                &mut req,
                0,
            ) == 0
            {
                continue;
            }
            let pct_opt = if ptype == DEVPROP_TYPE_BYTE && req >= 1 {
                Some(bat_buf[0])
            } else if ptype == DEVPROP_TYPE_UINT32 && req >= 4 {
                let v = u32::from_le_bytes(bat_buf);
                if v <= 100 { Some(v as u8) } else { None }
            } else {
                None
            };
            let Some(pct) = pct_opt else { continue };
            if pct > 100 {
                continue;
            }

            let raw_name = read_pnp_string(hdev, &info, &DEVPKEY_DEVICE_FRIENDLY_NAME, get_prop)
                .or_else(|| read_pnp_string(hdev, &info, &DEVPKEY_DEVICE_DESC, get_prop))
                .unwrap_or_default();
            let clean = clean_peripheral_name(&raw_name);
            if clean.is_empty() {
                continue;
            }
            let low = clean.to_lowercase();
            if low.contains("microsoft acpi") || low.contains("control method battery") {
                continue;
            }

            let mut cid_type = 0u32;
            let mut cid_buf = [0u8; 16];
            let mut cid_req = 0u32;
            let has_cid = get_prop(
                hdev,
                &info,
                &DEVPKEY_DEVICE_CONTAINER_ID,
                &mut cid_type,
                cid_buf.as_mut_ptr(),
                16,
                &mut cid_req,
                0,
            ) != 0
                && cid_type == DEVPROP_TYPE_GUID
                && cid_req == 16
                && cid_buf.iter().any(|&b| b != 0);

            if has_cid && !seen_containers.insert(cid_buf) {
                continue;
            }
            if !seen_names.insert(low) {
                continue;
            }

            let kind = classify_device_kind(&raw_name, &clean);
            out.push(PeripheralBattery {
                name: clean,
                percent: pct,
                charging: false,
                kind,
            });
        }

        let _ = destroy_list(hdev);
    }
}

fn scan_hid_dongle_batteries(
    out: &mut Vec<PeripheralBattery>,
    seen_names: &mut HashSet<String>,
) {
    unsafe {
        let Ok(h_setup) = LoadLibraryW(PCWSTR(to_wide("setupapi.dll").as_ptr())) else { return };
        let Ok(h_hid) = LoadLibraryW(PCWSTR(to_wide("hid.dll").as_ptr())) else { return };

        let get_devs: Option<SetupDiGetClassDevsWFn> =
            GetProcAddress(h_setup, windows::core::s!("SetupDiGetClassDevsW"))
                .map(|f| std::mem::transmute(f));
        let enum_if: Option<SetupDiEnumDeviceInterfacesFn> =
            GetProcAddress(h_setup, windows::core::s!("SetupDiEnumDeviceInterfaces"))
                .map(|f| std::mem::transmute(f));
        let get_det: Option<SetupDiGetDeviceInterfaceDetailWFn> =
            GetProcAddress(h_setup, windows::core::s!("SetupDiGetDeviceInterfaceDetailW"))
                .map(|f| std::mem::transmute(f));
        let destroy_list: Option<SetupDiDestroyDeviceInfoListFn> =
            GetProcAddress(h_setup, windows::core::s!("SetupDiDestroyDeviceInfoList"))
                .map(|f| std::mem::transmute(f));

        let get_hid_guid: Option<HidDGetHidGuidFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetHidGuid"))
                .map(|f| std::mem::transmute(f));
        let get_attr: Option<HidDGetAttributesFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetAttributes"))
                .map(|f| std::mem::transmute(f));
        let get_prod: Option<HidDGetStringFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetProductString"))
                .map(|f| std::mem::transmute(f));
        let get_mfg: Option<HidDGetStringFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetManufacturerString"))
                .map(|f| std::mem::transmute(f));
        let get_pp: Option<HidDGetPreparsedDataFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetPreparsedData"))
                .map(|f| std::mem::transmute(f));
        let free_pp: Option<HidDFreePreparsedDataFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_FreePreparsedData"))
                .map(|f| std::mem::transmute(f));
        let get_caps: Option<HidPGetCapsFn> =
            GetProcAddress(h_hid, windows::core::s!("HidP_GetCaps"))
                .map(|f| std::mem::transmute(f));
        let set_feat: Option<HidDFeatureFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_SetFeature"))
                .map(|f| std::mem::transmute(f));
        let get_feat: Option<HidDFeatureFn> =
            GetProcAddress(h_hid, windows::core::s!("HidD_GetFeature"))
                .map(|f| std::mem::transmute(f));

        let (
            Some(get_devs),
            Some(enum_if),
            Some(get_det),
            Some(destroy_list),
            Some(get_hid_guid),
            Some(get_attr),
            Some(get_prod),
            Some(get_mfg),
            Some(get_pp),
            Some(free_pp),
            Some(get_caps),
            Some(set_feat),
            Some(get_feat),
        ) = (
            get_devs, enum_if, get_det, destroy_list, get_hid_guid, get_attr, get_prod, get_mfg,
            get_pp, free_pp, get_caps, set_feat, get_feat,
        )
        else {
            return;
        };

        let mut hid_guid = DevGuid { d1: 0, d2: 0, d3: 0, d4: [0; 8] };
        get_hid_guid(&mut hid_guid);

        let hdev = get_devs(
            &hid_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if hdev.0.is_null() || hdev == INVALID_HANDLE_VALUE {
            return;
        }

        let mut seen_vid_pid: HashSet<(u16, u16)> = HashSet::new();
        let mut if_data = SpDeviceInterfaceData {
            cb_size: size_of::<SpDeviceInterfaceData>() as u32,
            interface_class_guid: DevGuid { d1: 0, d2: 0, d3: 0, d4: [0; 8] },
            flags: 0,
            reserved: 0,
        };

        let mut idx = 0u32;
        while enum_if(hdev, std::ptr::null(), &hid_guid, idx, &mut if_data) != 0 {
            idx += 1;
            let mut req = 0u32;
            let _ = get_det(hdev, &if_data, std::ptr::null_mut(), 0, &mut req, std::ptr::null_mut());
            if req < 8 || req > 4096 {
                continue;
            }
            let mut detail_buf = vec![0u8; req as usize];
            let cb_struct: u32 = if size_of::<usize>() == 8 { 8 } else { 6 };
            detail_buf[..4].copy_from_slice(&cb_struct.to_le_bytes());
            if get_det(
                hdev,
                &if_data,
                detail_buf.as_mut_ptr() as *mut c_void,
                req,
                &mut req,
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }

            let path_u16: Vec<u16> = detail_buf[4..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&w| w != 0)
                .collect();
            let path_str = String::from_utf16_lossy(&path_u16);
            let path_low = path_str.to_lowercase();

            if !is_candidate_wireless_hid_path(&path_low) {
                continue;
            }

            let mut wide_path = path_u16;
            wide_path.push(0);
            let Ok(fh) = CreateFileW(
                PCWSTR(wide_path.as_ptr()),
                GENERIC_READ_FLAG | GENERIC_WRITE_FLAG,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) else {
                continue;
            };
            if fh == INVALID_HANDLE_VALUE || fh.0.is_null() {
                continue;
            }

            let mut attr = HiddAttributes {
                size: size_of::<HiddAttributes>() as u32,
                vendor_id: 0,
                product_id: 0,
                version_number: 0,
            };
            if get_attr(fh, &mut attr) == 0 {
                let _ = CloseHandle(fh);
                continue;
            }
            let vp = (attr.vendor_id, attr.product_id);
            if seen_vid_pid.contains(&vp) {
                let _ = CloseHandle(fh);
                continue;
            }

            let mut caps = HidpCaps::default();
            let mut pp: *mut c_void = std::ptr::null_mut();
            let has_caps = get_pp(fh, &mut pp) != 0 && !pp.is_null();
            if has_caps {
                let _ = get_caps(pp, &mut caps);
                let _ = free_pp(pp);
            }

            let reading = if is_aurora_vendor(attr.vendor_id) && caps.feature_report_byte_length == 65 {
                query_aurora_65_battery(fh, set_feat, get_feat)
            } else if is_compx_vendor(attr.vendor_id)
                && (caps.feature_report_byte_length == 17
                    || (caps.usage_page == 0xFF02 && caps.input_report_byte_length == 17))
            {
                query_compx_17_battery(fh, set_feat, get_feat)
            } else {
                None
            };

            if let Some((pct, charging)) = reading {
                let prod = read_hid_string(fh, get_prod);
                let mfg = read_hid_string(fh, get_mfg);
                let raw_name = if !prod.is_empty() {
                    prod
                } else if !mfg.is_empty() {
                    format!("{mfg} Wireless")
                } else {
                    default_vendor_name(attr.vendor_id, attr.product_id).to_string()
                };
                let clean = clean_peripheral_name(&raw_name);
                let low = clean.to_lowercase();
                if !clean.is_empty() && seen_names.insert(low) {
                    seen_vid_pid.insert(vp);
                    let mut kind = classify_device_kind(&raw_name, &clean);
                    if kind == DeviceKind::Other
                        && (is_aurora_vendor(attr.vendor_id) || is_compx_vendor(attr.vendor_id))
                    {
                        kind = DeviceKind::Mouse;
                    }
                    out.push(PeripheralBattery {
                        name: clean,
                        percent: pct,
                        charging,
                        kind,
                    });
                }
            }

            let _ = CloseHandle(fh);
        }

        let _ = destroy_list(hdev);
    }
}

fn is_aurora_vendor(vid: u16) -> bool {
    matches!(vid, 0x373E | 0x3554 | 0x37B0)
}

fn is_compx_vendor(vid: u16) -> bool {
    matches!(vid, 0x373B | 0x373E | 0x3554 | 0x37B0 | 0x248A | 0x1EA7)
}

fn is_candidate_wireless_hid_path(path_low: &str) -> bool {
    const VIDS: [&str; 6] = [
        "vid_373e", "vid_373b", "vid_3554", "vid_37b0", "vid_248a", "vid_1ea7",
    ];
    VIDS.iter().any(|v| path_low.contains(v))
}

fn default_vendor_name(vid: u16, pid: u16) -> &'static str {
    match (vid, pid) {
        (0x373E, 0x001E) => "Lamzu Maya X",
        (0x373E, _) => "Lamzu Mouse",
        (0x373B, _) => "ATK / VXE Mouse",
        (0x3554, _) => "Wireless Mouse",
        _ => "Wireless Device",
    }
}

unsafe fn read_hid_string(fh: HANDLE, getter: HidDGetStringFn) -> String {
    let mut buf = [0u16; 128];
    if getter(fh, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32) == 0 {
        return String::new();
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..nul]).trim().to_string()
}

unsafe fn query_aurora_65_battery(
    fh: HANDLE,
    set_feat: HidDFeatureFn,
    get_feat: HidDFeatureFn,
) -> Option<(u8, bool)> {
    let mut req = [0u8; 65];
    req[0] = 0x00;
    req[3] = 0x02;
    req[4] = 0x02;
    req[6] = 0x83;
    if set_feat(fh, req.as_mut_ptr() as *mut c_void, req.len() as u32) == 0 {
        return None;
    }
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(45));
        let mut resp = [0u8; 65];
        resp[0] = 0x00;
        if get_feat(fh, resp.as_mut_ptr() as *mut c_void, resp.len() as u32) == 0 {
            continue;
        }
        if let Some(parsed) = parse_aurora_65_response(&resp) {
            return Some(parsed);
        }
    }
    None
}

pub fn parse_aurora_65_response(resp: &[u8]) -> Option<(u8, bool)> {
    if resp.len() >= 9 && resp[1] == 0xA1 && resp[4] == 0x02 && resp[6] == 0x83 {
        let charging = resp[7] != 0;
        let pct = resp[8];
        if pct <= 100 {
            return Some((pct, charging));
        }
    }
    None
}

unsafe fn query_compx_17_battery(
    fh: HANDLE,
    set_feat: HidDFeatureFn,
    get_feat: HidDFeatureFn,
) -> Option<(u8, bool)> {
    let mut req = [0u8; 17];
    req[0] = 0x08;
    req[1] = 0x04;
    req[16] = 0x49;
    if set_feat(fh, req.as_mut_ptr() as *mut c_void, req.len() as u32) == 0 {
        return None;
    }
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(35));
        let mut resp = [0u8; 17];
        resp[0] = 0x08;
        if get_feat(fh, resp.as_mut_ptr() as *mut c_void, resp.len() as u32) == 0 {
            continue;
        }
        if let Some(parsed) = parse_compx_17_response(&resp) {
            return Some(parsed);
        }
    }
    None
}

pub fn parse_compx_17_response(resp: &[u8]) -> Option<(u8, bool)> {
    if resp.len() >= 10 && resp[0] == 0x08 && resp[1] == 0x04 {
        let pct = resp[6];
        let charging = resp[7] != 0;
        if (1..=100).contains(&pct) {
            return Some((pct, charging));
        }
        if resp[8] >= 1 && resp[8] <= 100 {
            return Some((resp[8], resp[7] == 2));
        }
    }
    None
}

unsafe fn read_pnp_string(
    hdev: HANDLE,
    info: &SpDevInfoData,
    key: &DevPropKey,
    get_prop: SetupDiGetDevicePropertyWFn,
) -> Option<String> {
    let mut ptype = 0u32;
    let mut buf = [0u16; 256];
    let mut req = 0u32;
    if get_prop(
        hdev,
        info,
        key,
        &mut ptype,
        buf.as_mut_ptr() as *mut u8,
        (buf.len() * 2) as u32,
        &mut req,
        0,
    ) == 0
        || ptype != DEVPROP_TYPE_STRING
        || req < 2
    {
        return None;
    }
    let words = ((req as usize) / 2).min(buf.len());
    let nul = buf[..words].iter().position(|&c| c == 0).unwrap_or(words);
    let s = String::from_utf16_lossy(&buf[..nul]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn scan_xinput_batteries(out: &mut Vec<PeripheralBattery>, seen_names: &mut HashSet<String>) {
    unsafe {
        let mut hm = LoadLibraryW(PCWSTR(to_wide("xinput1_4.dll").as_ptr())).ok();
        if hm.is_none() {
            hm = LoadLibraryW(PCWSTR(to_wide("xinput1_3.dll").as_ptr())).ok();
        }
        let Some(hm) = hm else { return };
        let Some(get_bat): Option<XInputGetBatteryInfoFn> =
            GetProcAddress(hm, windows::core::s!("XInputGetBatteryInformation"))
                .map(|f| std::mem::transmute(f))
        else {
            return;
        };

        for slot in 0..4u32 {
            let mut bi = XInputBatteryInfo::default();
            if get_bat(slot, 0, &mut bi) != 0 {
                continue;
            }
            if bi.battery_type != 2 && bi.battery_type != 3 {
                continue;
            }
            let pct = match bi.battery_level {
                0 => 5,
                1 => 25,
                2 => 65,
                _ => 100,
            };
            let name = if slot == 0 {
                "Xbox Controller".to_string()
            } else {
                format!("Xbox Controller {}", slot + 1)
            };
            if seen_names.insert(name.to_lowercase()) {
                out.push(PeripheralBattery {
                    name,
                    percent: pct,
                    charging: false,
                    kind: DeviceKind::Gamepad,
                });
            }
        }
    }
}

pub fn clean_peripheral_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    let suffixes = [
        " Hands-Free AG Audio",
        " Hands-Free Audio",
        " Hands-Free AG",
        " Hands-Free",
        " Avrcp Transport",
        " Stereo",
        " LE Audio",
        " Audio",
        " HID Device",
        " System Control",
        " 8K Dongle",
        " 4K Dongle",
        " Receiver",
        " Dongle",
    ];
    for suf in suffixes {
        if s.len() > suf.len() && s.to_lowercase().ends_with(&suf.to_lowercase()) {
            let keep = s.len() - suf.len();
            s.truncate(keep);
            s = s.trim().to_string();
        }
    }
    s
}

pub fn classify_device_kind(raw: &str, clean: &str) -> DeviceKind {
    let low = format!("{} {}", raw, clean).to_lowercase();
    if low.contains("mouse")
        || low.contains("g pro")
        || low.contains("mx master")
        || low.contains("mx anywhere")
        || low.contains("viper")
        || low.contains("deathadder")
        || low.contains("basilisk")
        || low.contains("superlight")
        || low.contains("aerox")
        || low.contains("pulsar")
        || low.contains("lamzu")
        || low.contains("maya")
        || low.contains("thorn")
        || low.contains("atlantis")
        || low.contains("paro")
        || low.contains("vxe")
        || low.contains("atk")
        || low.contains("scyrox")
        || low.contains("attack shark")
        || low.contains("fantech")
    {
        DeviceKind::Mouse
    } else if low.contains("headphone")
        || low.contains("headset")
        || low.contains("earbud")
        || low.contains("airpods")
        || low.contains("buds")
        || low.contains("hands-free")
        || low.contains("audio")
        || low.contains("wh-")
        || low.contains("wf-")
        || low.contains("jbl")
        || low.contains("beats")
        || low.contains("bose")
        || low.contains("sennheiser")
        || low.contains("arctis")
        || low.contains("cloud")
        || low.contains("barracuda")
        || low.contains("soundcore")
        || low.contains("otogai")
        || low.contains("tws")
    {
        DeviceKind::Headphone
    } else if low.contains("keyboard")
        || low.contains("kbd")
        || low.contains("keychron")
        || low.contains("mx keys")
    {
        DeviceKind::Keyboard
    } else if low.contains("xbox")
        || low.contains("controller")
        || low.contains("dualsense")
        || low.contains("dualshock")
        || low.contains("gamepad")
        || low.contains("joy-con")
        || low.contains("8bitdo")
    {
        DeviceKind::Gamepad
    } else {
        DeviceKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_handsfree_names_and_classifies_devices() {
        assert_eq!(clean_peripheral_name("WH-1000XM5 Hands-Free AG Audio"), "WH-1000XM5");
        assert_eq!(clean_peripheral_name("TWS Hands-Free AG"), "TWS");
        assert_eq!(clean_peripheral_name("LAMZU Maya X 8K Dongle"), "LAMZU Maya X");
        assert_eq!(classify_device_kind("WH-1000XM5 Hands-Free AG Audio", "WH-1000XM5"), DeviceKind::Headphone);
        assert_eq!(classify_device_kind("LAMZU Maya X", "LAMZU Maya X"), DeviceKind::Mouse);
        assert_eq!(classify_device_kind("Keychron K2 Keyboard", "Keychron K2"), DeviceKind::Keyboard);
        assert_eq!(classify_device_kind("Xbox Wireless Controller", "Xbox Wireless Controller"), DeviceKind::Gamepad);
    }

    #[test]
    fn parses_aurora_and_compx_hid_battery_reports() {
        let mut aurora = [0u8; 65];
        aurora[1] = 0xA1;
        aurora[4] = 0x02;
        aurora[6] = 0x83;
        aurora[7] = 1;
        aurora[8] = 84;
        assert_eq!(parse_aurora_65_response(&aurora), Some((84, true)));

        let mut compx = [0u8; 17];
        compx[0] = 0x08;
        compx[1] = 0x04;
        compx[6] = 65;
        compx[7] = 0;
        assert_eq!(parse_compx_17_response(&compx), Some((65, false)));
    }
}
