use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, BOOL, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HWND, LPARAM,
    MAX_PATH, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRoundRectRgn, DeleteDC,
    DeleteObject, EnumDisplaySettingsW, GetDC, GetMonitorInfoW, GetPixel, MonitorFromPoint,
    MonitorFromWindow, ReleaseDC, SelectObject, SetWindowRgn, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DEVMODEW, DIB_RGB_COLORS, ENUM_CURRENT_SETTINGS, HRGN, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST, RGN_OR, SRCCOPY,
};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
};
use windows::Win32::System::Power::{CallNtPowerInformation, GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemTimeAsFileTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW,
    SetProcessWorkingSetSize, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_EnumItems, DragAcceptFiles, DragFinish, DragQueryFileW,
    FOLDERID_AppsFolder, FileOpenDialog, FileSaveDialog, IEnumShellItems, IFileOpenDialog,
    IFileSaveDialog, IShellItem, KF_FLAG_DEFAULT, SHAppBarMessage, SHCreateItemFromParsingName,
    SHDoDragDrop, SHGetKnownFolderItem, SHQueryUserNotificationState, ShellExecuteW, ABE_BOTTOM,
    ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_SETSTATE, ABS_AUTOHIDE,
    APPBARDATA, DROPFILES, FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, HDROP,
    QUNS_RUNNING_D3D_FULL_SCREEN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowExW, FindWindowW, GetAncestor, GetClassNameW,
    GetCursorPos, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetSystemMetrics,
    GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GA_ROOTOWNER, GWLP_HWNDPARENT, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, HWND_BOTTOM,
    HWND_NOTOPMOST, HWND_TOPMOST, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE,
    WM_APPCOMMAND, WM_CLOSE, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_THICKFRAME,
};

static TASKBAR_HARD_HIDDEN: AtomicBool = AtomicBool::new(false);
static TASKBAR_AUTOHIDE_MODIFIED: AtomicBool = AtomicBool::new(false);
static ORIG_TASKBAR_AUTOHIDE: AtomicBool = AtomicBool::new(false);

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn now_filetime_100ns() -> i64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    (((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)) as i64
}

type TimePeriodFn = unsafe extern "system" fn(u32) -> u32;

pub struct HighResTimerGuard {
    end_fn: Option<TimePeriodFn>,
}

impl HighResTimerGuard {
    pub fn enable_1ms() -> Self {
        let dll = to_wide("winmm.dll");
        unsafe {
            if let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) {
                if let (Some(beg), Some(end)) = (
                    GetProcAddress(hmod, windows::core::s!("timeBeginPeriod")),
                    GetProcAddress(hmod, windows::core::s!("timeEndPeriod")),
                ) {
                    let begin_fn: TimePeriodFn = std::mem::transmute(beg);
                    let end_fn: TimePeriodFn = std::mem::transmute(end);
                    if begin_fn(1) == 0 {
                        return Self { end_fn: Some(end_fn) };
                    }
                }
            }
        }
        Self { end_fn: None }
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        if let Some(f) = self.end_fn {
            unsafe {
                let _ = f(1);
            }
        }
    }
}

pub fn acquire_single_instance() -> Option<HANDLE> {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let name = to_wide(&format!("Local\\VesperRS_{user}"));
    unsafe {
        let h = CreateMutexW(None, true, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(h)
    }
}

pub fn find_all_taskbar_hwnds() -> Vec<HWND> {
    let mut hwnds = Vec::new();
    let primary_cls = to_wide("Shell_TrayWnd");
    let sec_cls = to_wide("Shell_SecondaryTrayWnd");
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR(primary_cls.as_ptr()), PCWSTR::null()) {
            if !h.0.is_null() {
                hwnds.push(h);
            }
        }
        let mut cur = HWND::default();
        loop {
            match FindWindowExW(HWND::default(), cur, PCWSTR(sec_cls.as_ptr()), PCWSTR::null()) {
                Ok(h) if !h.0.is_null() => {
                    hwnds.push(h);
                    cur = h;
                }
                _ => break,
            }
        }
    }
    hwnds
}

pub fn get_taskbar_autohide() -> bool {
    let cls = to_wide("Shell_TrayWnd");
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) else {
            return false;
        };
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut abd);
        (state & (ABS_AUTOHIDE as usize)) != 0
    }
}

pub fn set_taskbar_autohide(enable: bool) -> bool {
    let cls = to_wide("Shell_TrayWnd");
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) else {
            return false;
        };
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            lParam: LPARAM(if enable { ABS_AUTOHIDE as isize } else { 0 }),
            ..Default::default()
        };
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
        true
    }
}

pub fn set_taskbar_hidden(hide: bool) -> bool {
    let hwnds = find_all_taskbar_hwnds();
    if hwnds.is_empty() {
        return false;
    }
    let cmd = if hide { SW_HIDE } else { SW_SHOW };
    unsafe {
        for h in hwnds {
            let vis = IsWindowVisible(h).as_bool();
            if (hide && vis) || (!hide && !vis) {
                let _ = ShowWindow(h, cmd);
            }
        }
    }
    TASKBAR_HARD_HIDDEN.store(hide, Ordering::SeqCst);
    true
}

pub struct TaskbarGuard;

impl TaskbarGuard {
    pub fn init() -> Self {
        ORIG_TASKBAR_AUTOHIDE.store(get_taskbar_autohide(), Ordering::SeqCst);
        Self
    }

    pub fn sync(&self, show_dock: bool, auto_hide: bool, replace_hard: bool) {
        let want_replace = show_dock && replace_hard;
        let want_auto = show_dock && (want_replace || auto_hide);
        let orig = ORIG_TASKBAR_AUTOHIDE.load(Ordering::SeqCst);

        if want_auto && !TASKBAR_AUTOHIDE_MODIFIED.load(Ordering::SeqCst) {
            if !orig && set_taskbar_autohide(true) {
                TASKBAR_AUTOHIDE_MODIFIED.store(true, Ordering::SeqCst);
            }
        } else if !want_auto && TASKBAR_AUTOHIDE_MODIFIED.load(Ordering::SeqCst) {
            if !orig {
                set_taskbar_autohide(false);
            }
            TASKBAR_AUTOHIDE_MODIFIED.store(false, Ordering::SeqCst);
        }

        if want_replace {
            if !is_start_menu_open() {
                set_taskbar_hidden(true);
            }
        } else if TASKBAR_HARD_HIDDEN.load(Ordering::SeqCst) {
            set_taskbar_hidden(false);
        }
    }

    pub fn restore_now() {
        if TASKBAR_HARD_HIDDEN.swap(false, Ordering::SeqCst) {
            set_taskbar_hidden(false);
        }
        if TASKBAR_AUTOHIDE_MODIFIED.swap(false, Ordering::SeqCst)
            && !ORIG_TASKBAR_AUTOHIDE.load(Ordering::SeqCst)
        {
            set_taskbar_autohide(false);
        }
    }
}

impl Drop for TaskbarGuard {
    fn drop(&mut self) {
        Self::restore_now();
    }
}

type GetAppUserModelIdFn = unsafe extern "system" fn(HANDLE, *mut u32, *mut u16) -> i32;

pub fn get_process_aumid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let k32_w = to_wide("kernel32.dll");
        let k32 = LoadLibraryW(PCWSTR(k32_w.as_ptr())).ok()?;
        let func: GetAppUserModelIdFn =
            std::mem::transmute(GetProcAddress(k32, windows::core::s!("GetApplicationUserModelId"))?);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let rc = func(h, &mut len, buf.as_mut_ptr());
        let _ = CloseHandle(h);
        if rc == 0 && len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }
}

pub fn resolve_real_window_pid(hwnd: HWND, pid: u32, proc_low: &str) -> u32 {
    if proc_low != "applicationframehost" {
        return pid;
    }
    struct ChildCtx {
        host_pid: u32,
        real_pid: u32,
    }
    unsafe extern "system" fn child_cb(child: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut ChildCtx);
        let mut cpid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut cpid));
        if cpid != 0 && cpid != ctx.host_pid {
            ctx.real_pid = cpid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = ChildCtx { host_pid: pid, real_pid: pid };
    unsafe {
        let _ = EnumChildWindows(hwnd, Some(child_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.real_pid
}

pub fn get_hwnd_proc_info(pid: u32) -> (String, String) {
    if pid == 0 {
        return (String::new(), String::new());
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (String::new(), String::new());
        };
        let mut buf = [0u16; 1024];
        let mut sz = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut sz).is_ok();
        let _ = CloseHandle(h);
        if !ok || sz == 0 {
            return (String::new(), String::new());
        }
        let path = String::from_utf16_lossy(&buf[..sz as usize]);
        let stem = Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        (stem, path)
    }
}

pub fn get_hwnd_class_low(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize]).trim().to_lowercase()
}

pub fn get_window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize]).trim().to_string()
}

pub fn is_start_menu_open() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        let (proc_low, _) = get_hwnd_proc_info(pid);
        matches!(
            proc_low.as_str(),
            "startmenuexperiencehost" | "searchhost" | "searchapp" | "shellexperiencehost"
        )
    }
}

pub fn primary_monitor_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcMonitor;
        }
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    }
}

pub fn monitor_rect_at_point(x: i32, y: i32) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcMonitor;
        }
        primary_monitor_rect()
    }
}

pub fn primary_work_area_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcWork;
        }
        primary_monitor_rect()
    }
}

pub fn monitor_work_area_at_point(x: i32, y: i32) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcWork;
        }
        primary_work_area_rect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEdge {
    Left,
    Top,
    Right,
    Bottom,
    None,
}

impl TaskbarEdge {
    pub fn label_id(self) -> &'static str {
        match self {
            Self::Left => "Kiri",
            Self::Top => "Atas",
            Self::Right => "Kanan",
            Self::Bottom => "Bawah",
            Self::None => "Tersembunyi",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WindowsTaskbarInfo {
    pub edge: TaskbarEdge,
    pub rect: RECT,
}

pub fn get_windows_taskbar_info() -> WindowsTaskbarInfo {
    let cls = to_wide("Shell_TrayWnd");
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) else {
            return WindowsTaskbarInfo { edge: TaskbarEdge::None, rect: RECT::default() };
        };
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        if SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) != 0 {
            let edge = match abd.uEdge {
                x if x == ABE_LEFT => TaskbarEdge::Left,
                x if x == ABE_TOP => TaskbarEdge::Top,
                x if x == ABE_RIGHT => TaskbarEdge::Right,
                x if x == ABE_BOTTOM => TaskbarEdge::Bottom,
                _ => TaskbarEdge::Bottom,
            };
            return WindowsTaskbarInfo { edge, rect: abd.rc };
        }
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_ok() {
            let w = (rc.right - rc.left).abs();
            let h = (rc.bottom - rc.top).abs();
            let mon = primary_monitor_rect();
            let edge = if h > w {
                if rc.left <= mon.left + 8 { TaskbarEdge::Left } else { TaskbarEdge::Right }
            } else if rc.top <= mon.top + 8 {
                TaskbarEdge::Top
            } else {
                TaskbarEdge::Bottom
            };
            return WindowsTaskbarInfo { edge, rect: rc };
        }
        WindowsTaskbarInfo { edge: TaskbarEdge::Bottom, rect: RECT::default() }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DisplayProfile {
    pub logical_w: i32,
    pub logical_h: i32,
    pub physical_w: i32,
    pub physical_h: i32,
    pub dpi_scale: f32,
    pub is_laptop: bool,
    pub taskbar: WindowsTaskbarInfo,
    pub work_rect: RECT,
}

pub fn detect_display_profile() -> DisplayProfile {
    let mon = primary_monitor_rect();
    let work = primary_work_area_rect();
    let lw = (mon.right - mon.left).max(800);
    let lh = (mon.bottom - mon.top).max(600);
    let dpi = primary_dpi_scale();
    let pw = ((lw as f32) * dpi).round() as i32;
    let ph = ((lh as f32) * dpi).round() as i32;
    let mut sps = SYSTEM_POWER_STATUS::default();
    let is_laptop = unsafe { GetSystemPowerStatus(&mut sps).is_ok() && (sps.BatteryFlag & 128) == 0 };
    let taskbar = get_windows_taskbar_info();
    DisplayProfile {
        logical_w: lw,
        logical_h: lh,
        physical_w: pw,
        physical_h: ph,
        dpi_scale: dpi,
        is_laptop,
        taskbar,
        work_rect: work,
    }
}

pub fn cursor_pos() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

pub fn raise_topmost(hwnd: HWND) {
    if !hwnd.0.is_null() {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[allow(dead_code)]
pub fn apply_window_region(hwnd: HWND, rects: &[(i32, i32, i32, i32, i32)]) {
    if hwnd.0.is_null() || rects.is_empty() {
        return;
    }
    unsafe {
        let mut combined: Option<HRGN> = None;
        for &(l, t, r, b, rad) in rects {
            let rgn = CreateRoundRectRgn(l, t, r + 1, b + 1, rad * 2, rad * 2);
            if rgn.0.is_null() {
                continue;
            }
            if let Some(acc) = combined {
                let _ = CombineRgn(acc, acc, rgn, RGN_OR);
                let _ = DeleteObject(rgn);
            } else {
                combined = Some(rgn);
            }
        }
        if let Some(rgn) = combined {
            if SetWindowRgn(hwnd, rgn, false) == 0 {
                let _ = DeleteObject(rgn);
            }
        }
    }
}

pub fn get_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let res = (|| -> Option<String> {
            let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(h.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 16384 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(h.0));
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() { None } else { Some(trimmed) }
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn set_clipboard_text(text: &str) -> bool {
    let wide = to_wide(text);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let ok = (|| -> bool {
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(hmem.0)).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}

pub fn enable_file_drop(hwnd: HWND) {
    if !hwnd.0.is_null() {
        unsafe {
            DragAcceptFiles(hwnd, true);
        }
    }
}

pub fn extract_dropped_files(hdrop_raw: usize) -> Vec<String> {
    if hdrop_raw == 0 {
        return Vec::new();
    }
    let hdrop = HDROP(hdrop_raw as *mut _);
    let mut out = Vec::new();
    unsafe {
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None).min(12);
        for i in 0..count {
            let needed = DragQueryFileW(hdrop, i, None);
            if needed == 0 || needed > 4096 {
                continue;
            }
            let mut buf = vec![0u16; (needed as usize) + 1];
            let written = DragQueryFileW(hdrop, i, Some(&mut buf));
            if written > 0 {
                let s = String::from_utf16_lossy(&buf[..written as usize]).trim().to_string();
                if !s.is_empty() && Path::new(&s).exists() {
                    out.push(s);
                }
            }
        }
        DragFinish(hdrop);
    }
    out
}

pub fn get_clipboard_files() -> Vec<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return Vec::new();
        }
        let out = (|| -> Vec<String> {
            let Ok(h) = GetClipboardData(CF_HDROP.0 as u32) else {
                return Vec::new();
            };
            let hdrop = HDROP(h.0);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None).min(12);
            let mut paths = Vec::new();
            for i in 0..count {
                let needed = DragQueryFileW(hdrop, i, None);
                if needed == 0 || needed > 4096 {
                    continue;
                }
                let mut buf = vec![0u16; (needed as usize) + 1];
                let written = DragQueryFileW(hdrop, i, Some(&mut buf));
                if written > 0 {
                    let s = String::from_utf16_lossy(&buf[..written as usize]).trim().to_string();
                    if !s.is_empty() && Path::new(&s).exists() {
                        paths.push(s);
                    }
                }
            }
            paths
        })();
        let _ = CloseClipboard();
        out
    }
}

pub fn set_clipboard_files(paths: &[&str]) -> bool {
    let valid: Vec<Vec<u16>> = paths
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty() && Path::new(p).exists())
        .map(to_wide)
        .collect();
    if valid.is_empty() {
        return false;
    }
    let header_bytes = size_of::<DROPFILES>();
    let utf16_units: usize = valid.iter().map(|v| v.len()).sum::<usize>() + 1;
    let total_bytes = header_bytes + utf16_units * 2;
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let ok = (|| -> bool {
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) else {
                return false;
            };
            let base = GlobalLock(hmem) as *mut u8;
            if base.is_null() {
                return false;
            }
            let df = DROPFILES {
                pFiles: header_bytes as u32,
                pt: POINT::default(),
                fNC: BOOL(0),
                fWide: BOOL(1),
            };
            std::ptr::write_unaligned(base as *mut DROPFILES, df);
            let mut dst = base.add(header_bytes) as *mut u16;
            for w in &valid {
                std::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
                dst = dst.add(w.len());
            }
            *dst = 0;
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_HDROP.0 as u32, HANDLE(hmem.0)).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}

pub fn start_file_drag_out(owner: HWND, path: &str) -> bool {
    let p = path.trim();
    if p.is_empty() || !Path::new(p).exists() {
        return false;
    }
    let wide = to_wide(p);
    unsafe {
        let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) else {
            return false;
        };
        let Ok(data_obj) = item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) else {
            return false;
        };
        SHDoDragDrop(owner, &data_obj, None, DROPEFFECT_COPY).is_ok()
    }
}

pub fn classify_clipboard_file_kind(path: &str) -> &'static str {
    let p = Path::new(path);
    if p.is_dir() {
        return "folder";
    }
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico") {
        "image"
    } else {
        "file"
    }
}

#[allow(dead_code)]
pub fn open_windows_search() {
    unsafe {
        keybd_event(0x5B, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(0x53, 0, Default::default(), 0);
        keybd_event(0x53, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(0x5B, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
    }
}

pub fn is_autostart_enabled() -> bool {
    let sub = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let val = to_wide("VesperRS");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut sz = 0u32;
        let ok = RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, None, None, Some(&mut sz)).is_ok() && sz > 2;
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    let sub = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let val = to_wide("VesperRS");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_SET_VALUE, &mut hkey).is_err() {
            return false;
        }
        let ok = if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.to_string_lossy());
                let wide = to_wide(&cmd);
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            RegDeleteValueW(hkey, PCWSTR(val.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn find_desktop_shell_owner() -> Option<HWND> {
    unsafe {
        let prog_cls = to_wide("Progman");
        let def_cls = to_wide("SHELLDLL_DefView");
        let progman = FindWindowW(PCWSTR(prog_cls.as_ptr()), PCWSTR::null()).ok();
        if let Some(pm) = progman {
            if !pm.0.is_null() {
                if let Ok(dv) = FindWindowExW(pm, HWND::default(), PCWSTR(def_cls.as_ptr()), PCWSTR::null()) {
                    if !dv.0.is_null() {
                        return Some(pm);
                    }
                }
            }
        }
        struct FindCtx {
            def_cls: Vec<u16>,
            found: HWND,
        }
        unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let ctx = &mut *(lp.0 as *mut FindCtx);
            let cls = get_hwnd_class_low(hwnd);
            if cls == "workerw" {
                if let Ok(dv) = FindWindowExW(hwnd, HWND::default(), PCWSTR(ctx.def_cls.as_ptr()), PCWSTR::null()) {
                    if !dv.0.is_null() {
                        ctx.found = hwnd;
                        return BOOL(0);
                    }
                }
            }
            BOOL(1)
        }
        let mut ctx = FindCtx { def_cls, found: HWND::default() };
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
        if !ctx.found.0.is_null() {
            return Some(ctx.found);
        }
        progman.filter(|h| !h.0.is_null())
    }
}

pub fn set_window_desktop_z(hwnd: HWND, topmost: bool) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        if topmost {
            let _ = SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        } else {
            if let Some(owner) = find_desktop_shell_owner() {
                let _ = SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner.0 as isize);
            }
            let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub weekday: u32, // 0=Sun..6=Sat
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn local_datetime() -> LocalDateTime {
    let st = unsafe { GetLocalTime() };
    LocalDateTime {
        year: st.wYear as i32,
        month: st.wMonth as u32,
        day: st.wDay as u32,
        weekday: st.wDayOfWeek as u32,
        hour: st.wHour as u32,
        minute: st.wMinute as u32,
        second: st.wSecond as u32,
    }
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

pub fn first_weekday_monday_based(year: i32, month: u32) -> u32 {
    // Sakamoto's algorithm -> 0=Sun..6=Sat, then convert to 0=Mon..6=Sun
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + t[(month.clamp(1, 12) - 1) as usize] + 1) % 7;
    let sun0 = ((sun0 + 7) % 7) as u32;
    (sun0 + 6) % 7
}

pub fn indonesian_day_name(weekday_sun0: u32) -> &'static str {
    match weekday_sun0 % 7 {
        0 => "Minggu",
        1 => "Senin",
        2 => "Selasa",
        3 => "Rabu",
        4 => "Kamis",
        5 => "Jumat",
        _ => "Sabtu",
    }
}

pub fn indonesian_month_short(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "Mei",
        6 => "Jun",
        7 => "Jul",
        8 => "Agu",
        9 => "Sep",
        10 => "Okt",
        11 => "Nov",
        12 => "Des",
        _ => "",
    }
}

pub fn indonesian_month_full(month: u32) -> &'static str {
    match month {
        1 => "Januari",
        2 => "Februari",
        3 => "Maret",
        4 => "April",
        5 => "Mei",
        6 => "Juni",
        7 => "Juli",
        8 => "Agustus",
        9 => "September",
        10 => "Oktober",
        11 => "November",
        12 => "Desember",
        _ => "",
    }
}

#[derive(Debug, Clone)]
pub struct OpenWindow {
    pub hwnd: isize,
    pub title: String,
    pub exe_path: String,
    pub proc_name: String,
    pub is_active: bool,
}

pub fn list_open_taskbar_windows(own_pid: u32) -> Vec<OpenWindow> {
    struct Ctx {
        own_pid: u32,
        fg: HWND,
        out: Vec<OpenWindow>,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            if !owner.0.is_null() && (ex_style & WS_EX_APPWINDOW.0) == 0 {
                return BOOL(1);
            }
        }
        let mut cloaked: i32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            size_of::<i32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let title = get_window_title(hwnd);
        if title.is_empty() || title == "Program Manager" || title == "Windows Input Experience" {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        let (raw_proc, raw_exe) = get_hwnd_proc_info(pid);
        let real_pid = resolve_real_window_pid(hwnd, pid, &raw_proc);
        let (proc_low, mut exe_path) = if real_pid != pid {
            get_hwnd_proc_info(real_pid)
        } else {
            (raw_proc, raw_exe)
        };
        if matches!(
            proc_low.as_str(),
            "textinputhost" | "shellexperiencehost" | "startmenuexperiencehost" | "searchhost"
        ) {
            return BOOL(1);
        }
        if let Some(aumid) = get_process_aumid(real_pid) {
            exe_path = format!(r"shell:AppsFolder\{aumid}");
        }
        let proc_name = if proc_low.is_empty() { title.clone() } else { proc_low };
        ctx.out.push(OpenWindow {
            hwnd: hwnd.0 as isize,
            title,
            exe_path,
            proc_name,
            is_active: hwnd == ctx.fg,
        });
        BOOL(1)
    }

    let mut ctx = Ctx {
        own_pid,
        fg: unsafe { GetForegroundWindow() },
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

pub fn list_running_process_names() -> HashSet<String> {
    let mut set = HashSet::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return set;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(MAX_PATH as usize);
                let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if let Some(stem) = Path::new(&exe).file_stem().and_then(|s| s.to_str()) {
                    set.insert(stem.to_lowercase());
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    set
}

pub fn toggle_or_focus_window(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let fg = GetForegroundWindow();
        let fg_root = if !fg.0.is_null() { GetAncestor(fg, GA_ROOTOWNER) } else { HWND::default() };
        if (fg == hwnd || fg_root == hwnd) && !IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn close_window(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn sample_screen_pixel(x: i32, y: i32) -> (u8, u8, u8) {
    unsafe {
        let hdc = GetDC(HWND::default());
        if hdc.0.is_null() {
            return (16, 242, 160);
        }
        let col = GetPixel(hdc, x, y).0;
        let _ = ReleaseDC(HWND::default(), hdc);
        let r = (col & 0xFF) as u8;
        let g = ((col >> 8) & 0xFF) as u8;
        let b = ((col >> 16) & 0xFF) as u8;
        (r, g, b)
    }
}

pub fn minimize_window(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = ShowWindow(HWND(hwnd_raw as *mut _), SW_MINIMIZE);
        }
    }
}

pub fn toggle_maximize_window(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn active_foreground_app_info(own_pid: u32) -> (String, isize) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return ("Vesper".to_string(), 0);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return ("Vesper".to_string(), 0);
        }
        let (raw_proc, raw_exe) = get_hwnd_proc_info(pid);
        let real_pid = resolve_real_window_pid(fg, pid, &raw_proc);
        let (_, exe) = if real_pid != pid {
            get_hwnd_proc_info(real_pid)
        } else {
            (raw_proc, raw_exe)
        };
        let stem = Path::new(&exe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim();
        let pretty = match stem.to_lowercase().as_str() {
            "explorer" => "File Explorer".to_string(),
            "code" => "VS Code".to_string(),
            "brave" => "Brave".to_string(),
            "chrome" => "Chrome".to_string(),
            "msedge" => "Edge".to_string(),
            "firefox" => "Firefox".to_string(),
            "windowsterminal" | "wt" => "Terminal".to_string(),
            "foobar2000" => "foobar2000".to_string(),
            "spotify" => "Spotify".to_string(),
            "notepad" => "Notepad".to_string(),
            "discord" => "Discord".to_string(),
            "whatsapp" | "whatsapp.root" => "WhatsApp".to_string(),
            "calculatorapp" => "Calculator".to_string(),
            "systemsettings" => "Settings".to_string(),
            "winstore.app" => "Microsoft Store".to_string(),
            "photos" | "microsoft.photos" => "Photos".to_string(),
            "applicationframehost" => {
                let t = get_window_title(fg);
                if t.is_empty() { "App".to_string() } else { t }
            }
            "" => "Desktop".to_string(),
            _ => {
                let mut ch = stem.chars();
                match ch.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
                    None => "Desktop".to_string(),
                }
            }
        };
        (pretty, fg.0 as isize)
    }
}

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub path: String,
    pub category: String,
}

pub fn scan_installed_apps() -> Vec<InstalledApp> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    fn walk_dir(dir: &Path, depth: u8, seen: &mut HashSet<String>, out: &mut Vec<InstalledApp>) {
        if depth > 4 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk_dir(&p, depth + 1, seen, out);
                continue;
            }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if ext != "lnk" && ext != "url" {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
            let clean = stem.trim();
            if clean.is_empty() {
                continue;
            }
            let low = clean.to_lowercase();
            if low.contains("uninstall")
                || low.contains("readme")
                || low.contains("manual")
                || low.contains("help")
                || low.contains("website")
                || low.contains("documentation")
                || low.contains("release notes")
            {
                continue;
            }
            if seen.insert(low) {
                let cat = dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Aplikasi")
                    .to_string();
                out.push(InstalledApp {
                    name: clean.to_string(),
                    path: p.to_string_lossy().to_string(),
                    category: cat,
                });
            }
        }
    }

    // Enumerate Microsoft Store / UWP / MSIX apps via Windows shell:AppsFolder
    scan_uwp_apps_folder(&mut seen, &mut apps);

    if let Ok(pd) = std::env::var("ProgramData") {
        walk_dir(
            &Path::new(&pd).join("Microsoft").join("Windows").join("Start Menu").join("Programs"),
            0,
            &mut seen,
            &mut apps,
        );
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        walk_dir(
            &Path::new(&ad).join("Microsoft").join("Windows").join("Start Menu").join("Programs"),
            0,
            &mut seen,
            &mut apps,
        );
    }
    for env_key in ["USERPROFILE", "PUBLIC"] {
        if let Ok(base) = std::env::var(env_key) {
            let desk = Path::new(&base).join("Desktop");
            if let Ok(rd) = std::fs::read_dir(&desk) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                    if ext != "lnk" && ext != "url" && ext != "exe" {
                        continue;
                    }
                    let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
                    let clean = stem.trim();
                    let low = clean.to_lowercase();
                    if clean.is_empty() || low.contains("uninstall") || low.contains("vesper") {
                        continue;
                    }
                    if seen.insert(low) {
                        apps.push(InstalledApp {
                            name: clean.to_string(),
                            path: p.to_string_lossy().to_string(),
                            category: "Desktop".to_string(),
                        });
                    }
                }
            }
        }
    }
    for w in list_open_taskbar_windows(std::process::id()) {
        if w.exe_path.is_empty() {
            continue;
        }
        let is_shell = w.exe_path.to_lowercase().starts_with("shell:");
        if !is_shell && !Path::new(&w.exe_path).is_file() {
            continue;
        }
        let stem = if is_shell {
            w.title.trim()
        } else {
            Path::new(&w.exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&w.proc_name)
                .trim()
        };
        let low = stem.to_lowercase();
        if stem.is_empty() || low == "explorer" || low == "applicationframehost" {
            continue;
        }
        if seen.insert(low) {
            let mut ch = stem.chars();
            let pretty = match ch.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
                None => stem.to_string(),
            };
            apps.push(InstalledApp {
                name: pretty,
                path: w.exe_path,
                category: "Aktif".to_string(),
            });
        }
    }

    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let builtins = [
        ("File Explorer", format!(r"{sys}\explorer.exe")),
        ("Notepad", format!(r"{sys}\System32\notepad.exe")),
        ("Calculator", format!(r"{sys}\System32\calc.exe")),
        ("Task Manager", format!(r"{sys}\System32\Taskmgr.exe")),
        ("Paint", format!(r"{sys}\System32\mspaint.exe")),
        ("Command Prompt", format!(r"{sys}\System32\cmd.exe")),
        ("PowerShell", format!(r"{sys}\System32\WindowsPowerShell\v1.0\powershell.exe")),
    ];
    for (name, path) in builtins {
        if Path::new(&path).is_file() && seen.insert(name.to_lowercase()) {
            apps.push(InstalledApp {
                name: name.to_string(),
                path,
                category: "Windows".to_string(),
            });
        }
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn scan_uwp_apps_folder(seen: &mut HashSet<String>, out: &mut Vec<InstalledApp>) {
    unsafe {
        let Ok(folder): windows::core::Result<IShellItem> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, HANDLE::default())
        else {
            return;
        };
        let Ok(enm): windows::core::Result<IEnumShellItems> =
            folder.BindToHandler(None, &BHID_EnumItems)
        else {
            return;
        };
        let mut batch: [Option<IShellItem>; 16] = Default::default();
        loop {
            let mut fetched = 0u32;
            if enm.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            for item_opt in batch.iter_mut().take(fetched as usize) {
                let Some(item) = item_opt.take() else { continue };
                let name = match item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                    Ok(pw) => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const _));
                        s.trim().to_string()
                    }
                    Err(_) => continue,
                };
                let parsing = match item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) {
                    Ok(pw) => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const _));
                        s.trim().to_string()
                    }
                    Err(_) => continue,
                };
                if name.is_empty() || parsing.is_empty() {
                    continue;
                }
                let low = name.to_lowercase();
                if low.contains("uninstall")
                    || low.contains("readme")
                    || low.contains("manual")
                    || low.contains("release notes")
                    || low.contains("documentation")
                {
                    continue;
                }
                let is_store_aumid = parsing.contains('!');
                if seen.insert(low) {
                    out.push(InstalledApp {
                        name,
                        path: format!(r"shell:AppsFolder\{parsing}"),
                        category: if is_store_aumid { "Microsoft Store".to_string() } else { "Aplikasi".to_string() },
                    });
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileSearchResult {
    pub name: String,
    pub path: String,
    pub folder: String,
    pub is_dir: bool,
}

pub fn search_user_files(query: &str, limit: usize) -> Vec<FileSearchResult> {
    let q = query.trim().to_lowercase();
    let Some(home) = std::env::var_os("USERPROFILE") else {
        return Vec::new();
    };
    let home = std::path::PathBuf::from(home);
    let roots = [
        ("Desktop", home.join("Desktop")),
        ("Documents", home.join("Documents")),
        ("Downloads", home.join("Downloads")),
    ];
    let mut out = Vec::new();
    let mut visited = 0usize;

    fn scan(
        dir: &Path,
        label: &str,
        q: &str,
        depth: u8,
        limit: usize,
        visited: &mut usize,
        out: &mut Vec<FileSearchResult>,
    ) {
        if depth > 2 || out.len() >= limit || *visited > 600 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            *visited += 1;
            if out.len() >= limit || *visited > 600 {
                break;
            }
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else { continue };
            if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let is_dir = p.is_dir();
            if q.is_empty() || name.to_lowercase().contains(q) {
                out.push(FileSearchResult {
                    name: name.to_string(),
                    path: p.to_string_lossy().to_string(),
                    folder: label.to_string(),
                    is_dir,
                });
            }
            if is_dir && depth < 1 && !q.is_empty() {
                scan(&p, label, q, depth + 1, limit, visited, out);
            }
        }
    }

    for (label, root) in roots {
        if root.is_dir() {
            scan(&root, label, &q, 0, limit, &mut visited, &mut out);
        }
    }
    out
}

pub fn open_shell_item(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let verb = to_wide("open");
    let target = to_wide(trimmed);
    unsafe {
        let r = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
        (r.0 as isize) > 32
    }
}

pub fn browse_app_file(owner: HWND) -> Option<(String, String)> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        let title = to_wide("Pilih Aplikasi (.exe / .lnk)");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let f1_name = to_wide("Aplikasi (*.exe; *.lnk; *.url)");
        let f1_spec = to_wide("*.exe;*.lnk;*.url");
        let f2_name = to_wide("Semua File (*.*)");
        let f2_spec = to_wide("*.*");
        let filters = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(f1_name.as_ptr()), pszSpec: PCWSTR(f1_spec.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: PCWSTR(f2_name.as_ptr()), pszSpec: PCWSTR(f2_spec.as_ptr()) },
        ];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        let path = path?;
        let name = Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Aplikasi")
            .trim()
            .to_string();
        if name.is_empty() {
            return None;
        }
        Some((name, path))
    }
}

pub fn browse_open_json_file(owner: HWND) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        let title = to_wide("Impor Template Profil Vesper (.json)");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let f1_name = to_wide("Profil Vesper (*.json)");
        let f1_spec = to_wide("*.json");
        let f2_name = to_wide("Semua File (*.*)");
        let f2_spec = to_wide("*.*");
        let filters = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(f1_name.as_ptr()), pszSpec: PCWSTR(f1_spec.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: PCWSTR(f2_name.as_ptr()), pszSpec: PCWSTR(f2_spec.as_ptr()) },
        ];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        path
    }
}

pub fn browse_save_json_file(owner: HWND, default_name: &str) -> Option<String> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        let title = to_wide("Ekspor Template Profil Vesper (.json)");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let def_ext = to_wide("json");
        let _ = dialog.SetDefaultExtension(PCWSTR(def_ext.as_ptr()));
        let def_fn = to_wide(default_name);
        let _ = dialog.SetFileName(PCWSTR(def_fn.as_ptr()));
        let f1_name = to_wide("Profil Vesper (*.json)");
        let f1_spec = to_wide("*.json");
        let filters = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(f1_name.as_ptr()), pszSpec: PCWSTR(f1_spec.as_ptr()) },
        ];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        path
    }
}

pub fn browse_open_ics_file(owner: HWND) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        let title = to_wide("Pilih File Kalender iCal (.ics)");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let f1_name = to_wide("Kalender iCal (*.ics)");
        let f1_spec = to_wide("*.ics");
        let f2_name = to_wide("Semua File (*.*)");
        let f2_spec = to_wide("*.*");
        let filters = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(f1_name.as_ptr()), pszSpec: PCWSTR(f1_spec.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: PCWSTR(f2_name.as_ptr()), pszSpec: PCWSTR(f2_spec.as_ptr()) },
        ];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        path
    }
}

pub fn launch_local_exe(exe_path: &str, args: &str) -> bool {
    let trimmed = exe_path.trim();
    if trimmed.to_lowercase().starts_with("shell:") {
        return open_shell_item(trimmed);
    }
    let p = Path::new(trimmed);
    if !p.is_file() {
        return false;
    }
    let cwd = p.parent().unwrap_or_else(|| Path::new("."));
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let shell_launch = || -> bool {
        let verb = to_wide("open");
        let file = to_wide(trimmed);
        let dir = to_wide(&cwd.to_string_lossy());
        let params_w = if args.trim().is_empty() {
            None
        } else {
            Some(to_wide(args.trim()))
        };
        let rc = unsafe {
            ShellExecuteW(
                HWND::default(),
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                params_w.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
                PCWSTR(dir.as_ptr()),
                SW_SHOW,
            )
        };
        (rc.0 as isize) > 32
    };
    if matches!(ext.as_str(), "lnk" | "url" | "appref-ms" | "bat" | "cmd") {
        return shell_launch();
    }
    let mut cmd = std::process::Command::new(p);
    cmd.current_dir(cwd);
    if !args.trim().is_empty() {
        cmd.arg(args.trim());
    }
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) if matches!(e.raw_os_error(), Some(740) | Some(193)) => shell_launch(),
        Err(_) => false,
    }
}

pub fn normalize_web_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let low = trimmed.to_lowercase();
    let candidate = if low.starts_with("https://") || low.starts_with("http://") {
        trimmed.to_string()
    } else if low.contains("://") || low.starts_with("javascript:") || low.starts_with("file:") || low.starts_with("data:") {
        return None;
    } else {
        format!("https://{trimmed}")
    };
    let rest = candidate
        .strip_prefix("https://")
        .or_else(|| candidate.strip_prefix("http://"))?;
    let host_port = rest.split('/').next().unwrap_or("").split('?').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("").trim();
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") || host.contains("--") {
        return None;
    }
    if host != "localhost" && !host.contains('.') {
        return None;
    }
    let valid_host = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    let has_alpha = host.chars().any(|c| c.is_ascii_alphabetic());
    if !valid_host || !has_alpha {
        return None;
    }
    Some(candidate)
}

pub fn open_url_default(url: &str) -> bool {
    let Some(safe_u) = normalize_web_url(url) else {
        return false;
    };
    let verb = to_wide("open");
    let target = to_wide(&safe_u);
    let rc = unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        )
    };
    (rc.0 as isize) > 32
}

pub fn open_url_with_browser(url: &str, browser_path: &str) -> bool {
    let Some(safe_u) = normalize_web_url(url) else {
        return false;
    };
    let bp = browser_path.trim();
    if !bp.is_empty() && Path::new(bp).is_file() {
        if std::process::Command::new(bp).arg(&safe_u).spawn().is_ok() {
            return true;
        }
    }
    open_url_default(&safe_u)
}

pub fn open_explorer() {
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let exp = format!(r"{sys}\explorer.exe");
    let _ = std::process::Command::new(exp).spawn();
}

pub fn send_global_media_key(vk: u8) {
    unsafe {
        keybd_event(vk, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(vk, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
    }
}

pub fn send_app_media_command(hwnd_raw: isize, app_cmd: u16) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let lparam = LPARAM(((app_cmd as usize) << 16) as isize);
    unsafe { PostMessageW(HWND(hwnd_raw as *mut _), WM_APPCOMMAND, WPARAM(hwnd_raw as usize), lparam).is_ok() }
}

pub fn primary_dpi_scale() -> f32 {
    let mon = primary_monitor_rect();
    let log_w = (mon.right - mon.left).max(1) as f32;
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() };
    if ok && dm.dmPelsWidth >= 640 {
        let ratio = (dm.dmPelsWidth as f32) / log_w;
        if (0.75..=4.0).contains(&ratio) {
            return ratio;
        }
    }
    1.0
}

pub fn is_foreground_overlapping_top_bar(bar_h_logical: i32, own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || IsIconic(fg).as_bool() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        if fg == GetDesktopWindow() || fg == GetShellWindow() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == own_pid {
            return false;
        }
        let cls = get_hwnd_class_low(fg);
        if matches!(
            cls.as_str(),
            "progman"
                | "workerw"
                | "shell_traywnd"
                | "shell_secondarytraywnd"
                | "notifyiconoverflowwindow"
                | "windows.ui.core.corewindow"
        ) {
            return false;
        }
        let mon = primary_monitor_rect();
        let scale = primary_dpi_scale();
        let mut r = RECT::default();
        let (top_log, bot_log, left_log, right_log) = if DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            (
                (r.top as f32 / scale).round() as i32,
                (r.bottom as f32 / scale).round() as i32,
                (r.left as f32 / scale).round() as i32,
                (r.right as f32 / scale).round() as i32,
            )
        } else if GetWindowRect(fg, &mut r).is_ok() {
            (r.top, r.bottom, r.left, r.right)
        } else {
            return false;
        };
        let on_primary = right_log > mon.left + 20 && left_log < mon.right - 20;
        on_primary && top_log < mon.top + bar_h_logical - 2 && bot_log > mon.top + 8
    }
}

pub fn is_foreground_overlapping_rect(rect_target: RECT, own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || IsIconic(fg).as_bool() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        if fg == GetDesktopWindow() || fg == GetShellWindow() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == own_pid {
            return false;
        }
        let cls = get_hwnd_class_low(fg);
        if matches!(
            cls.as_str(),
            "progman" | "workerw" | "shell_traywnd" | "shell_secondarytraywnd" | "notifyiconoverflowwindow" | "windows.ui.core.corewindow"
        ) {
            return false;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(fg, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err()
            && GetWindowRect(fg, &mut r).is_err()
        {
            return false;
        }
        r.right > rect_target.left
            && r.left < rect_target.right
            && r.bottom > rect_target.top
            && r.top < rect_target.bottom
    }
}

pub fn is_foreground_fullscreen(own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() || fg == GetDesktopWindow() || fg == GetShellWindow() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == own_pid {
            return false;
        }
        let (proc_low, _) = get_hwnd_proc_info(pid);
        if matches!(
            proc_low.as_str(),
            "explorer" | "startmenuexperiencehost" | "searchhost" | "shellexperiencehost" | "textinputhost"
        ) {
            return false;
        }
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN {
                return true;
            }
        }
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) == 0 {
            let mut r = RECT::default();
            if GetWindowRect(fg, &mut r).is_ok() {
                let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let m = mi.rcMonitor;
                    if r.left <= m.left + 2 && r.top <= m.top + 2 && r.right >= m.right - 2 && r.bottom >= m.bottom - 2 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    None,
    TopBar,
    Full,
}

pub struct CaptureDetector {
    last_proc_check: Instant,
    has_capture_proc: bool,
}

impl CaptureDetector {
    pub fn new() -> Self {
        Self {
            last_proc_check: Instant::now() - Duration::from_secs(5),
            has_capture_proc: false,
        }
    }

    pub fn detect(&mut self, own_pid: u32) -> CaptureMode {
        for cls in ["ScreenClippingHost", "Microsoft-Windows-SnipperToolbar", "Microsoft-Windows-SnipperCaptureForm"] {
            let w = to_wide(cls);
            unsafe {
                if let Ok(h) = FindWindowW(PCWSTR(w.as_ptr()), PCWSTR::null()) {
                    if !h.0.is_null() && IsWindowVisible(h).as_bool() {
                        return CaptureMode::Full;
                    }
                }
            }
        }
        if self.last_proc_check.elapsed() >= Duration::from_millis(1200) {
            let procs = list_running_process_names();
            self.has_capture_proc = ["snippingtool", "screensketch", "screenclippinghost", "flameshot", "lightshot", "sharex"]
                .iter()
                .any(|p| procs.contains(*p));
            self.last_proc_check = Instant::now();
        }
        if !self.has_capture_proc {
            return CaptureMode::None;
        }
        struct Ctx {
            own_pid: u32,
            fg: HWND,
            mode: CaptureMode,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let ctx = &mut *(lp.0 as *mut Ctx);
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.own_pid {
                return BOOL(1);
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let st = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let is_topmost = (ex & WS_EX_TOPMOST.0) != 0;
            let is_borderless = (st & (WS_CAPTION.0 | WS_THICKFRAME.0)) == 0;
            let is_fg = hwnd == ctx.fg;
            if !(is_topmost || is_borderless || is_fg) {
                return BOOL(1);
            }
            let (proc_low, _) = get_hwnd_proc_info(pid);
            if !matches!(proc_low.as_str(), "snippingtool" | "screensketch" | "screenclippinghost" | "flameshot" | "lightshot" | "sharex") {
                return BOOL(1);
            }
            if proc_low == "screenclippinghost" {
                ctx.mode = CaptureMode::Full;
                return BOOL(0);
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return BOOL(1);
            }
            let win_w = r.right - r.left;
            let win_h = r.bottom - r.top;
            let mon = primary_monitor_rect();
            let mon_w = (mon.right - mon.left).max(1);
            let mon_h = (mon.bottom - mon.top).max(1);
            if is_borderless && (win_w as f32) >= (mon_w as f32) * 0.85 && (win_h as f32) >= (mon_h as f32) * 0.85 {
                ctx.mode = CaptureMode::Full;
                return BOOL(0);
            }
            if (is_topmost || is_borderless) && r.top <= mon.top + 120 && win_h <= 170 {
                if ctx.mode != CaptureMode::Full {
                    ctx.mode = CaptureMode::TopBar;
                }
            }
            BOOL(1)
        }
        let mut ctx = Ctx {
            own_pid,
            fg: unsafe { GetForegroundWindow() },
            mode: CaptureMode::None,
        };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
        }
        ctx.mode
    }
}

pub fn trim_working_set() {
    unsafe {
        let h = GetCurrentProcess();
        let _ = SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
    }
}

#[derive(Debug, Clone, Default)]
pub struct SystemSnapshot {
    pub cpu_percent: f32,
    pub cpu_temp_c: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub ram_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub has_battery: bool,
    pub battery_percent: u8,
    pub is_charging: bool,
    pub net_down_bps: f64,
    pub fullscreen: bool,
}

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct SystemBatteryState {
    ac_on_line: u8,
    battery_present: u8,
    charging: u8,
    discharging: u8,
    spare1: [u8; 3],
    tag: u8,
    max_capacity: u32,
    remaining_capacity: u32,
    rate: i32,
    estimated_time: u32,
    default_alert1: u32,
    default_alert2: u32,
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlCountFn = unsafe extern "C" fn(*mut u32) -> i32;
type NvmlHandleFn = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;
type NvmlTempFn = unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32;
type NvmlUtilFn = unsafe extern "C" fn(*mut std::ffi::c_void, *mut NvmlUtilization) -> i32;

struct NvmlReader {
    handle: *mut std::ffi::c_void,
    temp_fn: NvmlTempFn,
    util_fn: Option<NvmlUtilFn>,
    shutdown_fn: NvmlShutdownFn,
}

unsafe impl Send for NvmlReader {}

impl NvmlReader {
    fn try_open() -> Option<Self> {
        let dll = to_wide(r"C:\Windows\System32\nvml.dll");
        unsafe {
            let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
            let init: NvmlInitFn = std::mem::transmute(GetProcAddress(hmod, windows::core::s!("nvmlInit_v2"))?);
            let shutdown_fn: NvmlShutdownFn = std::mem::transmute(GetProcAddress(hmod, windows::core::s!("nvmlShutdown"))?);
            let count_fn: NvmlCountFn = std::mem::transmute(GetProcAddress(hmod, windows::core::s!("nvmlDeviceGetCount_v2"))?);
            let handle_fn: NvmlHandleFn = std::mem::transmute(GetProcAddress(hmod, windows::core::s!("nvmlDeviceGetHandleByIndex_v2"))?);
            let temp_fn: NvmlTempFn = std::mem::transmute(GetProcAddress(hmod, windows::core::s!("nvmlDeviceGetTemperature"))?);
            let util_fn: Option<NvmlUtilFn> = GetProcAddress(hmod, windows::core::s!("nvmlDeviceGetUtilizationRates"))
                .map(|f| std::mem::transmute(f));
            if init() != 0 {
                return None;
            }
            let mut cnt = 0u32;
            if count_fn(&mut cnt) != 0 || cnt == 0 {
                shutdown_fn();
                return None;
            }
            let mut dev: *mut std::ffi::c_void = std::ptr::null_mut();
            if handle_fn(0, &mut dev) != 0 || dev.is_null() {
                shutdown_fn();
                return None;
            }
            Some(Self {
                handle: dev,
                temp_fn,
                util_fn,
                shutdown_fn,
            })
        }
    }

    fn read_temp(&self) -> Option<f32> {
        let mut t = 0u32;
        let rc = unsafe { (self.temp_fn)(self.handle, 0, &mut t) };
        if rc == 0 && (10..=125).contains(&t) {
            Some(t as f32)
        } else {
            None
        }
    }

    fn read_util(&self) -> Option<f32> {
        let f = self.util_fn?;
        let mut u = NvmlUtilization::default();
        let rc = unsafe { f(self.handle, &mut u) };
        if rc == 0 && u.gpu <= 100 {
            Some(u.gpu as f32)
        } else {
            None
        }
    }
}

struct PdhMonitor {
    query: isize,
    cpu_temp_counter: isize,
    gpu_util_counter: isize,
    primed: bool,
}

impl PdhMonitor {
    fn try_open() -> Option<Self> {
        unsafe {
            let mut query: isize = 0;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 || query == 0 {
                return None;
            }
            let mut cpu_temp_counter: isize = 0;
            let tz_path = to_wide(r"\Thermal Zone Information(*)\Temperature");
            let _ = PdhAddEnglishCounterW(query, PCWSTR(tz_path.as_ptr()), 0, &mut cpu_temp_counter);

            let mut gpu_util_counter: isize = 0;
            let gpu_path = to_wide(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
            let _ = PdhAddEnglishCounterW(query, PCWSTR(gpu_path.as_ptr()), 0, &mut gpu_util_counter);

            let _ = PdhCollectQueryData(query);
            Some(Self {
                query,
                cpu_temp_counter,
                gpu_util_counter,
                primed: true,
            })
        }
    }

    fn collect(&mut self) -> (Option<f32>, Option<f32>) {
        if self.query == 0 {
            return (None, None);
        }
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return (None, None);
            }
            if !self.primed {
                self.primed = true;
                return (None, None);
            }
            let cpu_t = if self.cpu_temp_counter != 0 {
                read_pdh_array_values(self.cpu_temp_counter)
                    .into_iter()
                    .filter_map(|v| {
                        let c = if v > 200.0 { v - 273.15 } else { v };
                        if (15.0..=115.0).contains(&c) { Some(c as f32) } else { None }
                    })
                    .reduce(f32::max)
            } else {
                None
            };
            let gpu_u = if self.gpu_util_counter != 0 {
                let vals = read_pdh_array_values(self.gpu_util_counter);
                if vals.is_empty() {
                    None
                } else {
                    let sum: f64 = vals.into_iter().filter(|v| *v >= 0.0 && *v <= 100.0).sum();
                    Some(sum.clamp(0.0, 100.0) as f32)
                }
            } else {
                None
            };
            (cpu_t, gpu_u)
        }
    }
}

impl Drop for PdhMonitor {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

unsafe fn read_pdh_array_values(counter: isize) -> Vec<f64> {
    let mut buf_size = 0u32;
    let mut count = 0u32;
    let st = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut buf_size, &mut count, None);
    if st != PDH_MORE_DATA || buf_size == 0 || count == 0 {
        return Vec::new();
    }
    let item_sz = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let cap = (buf_size as usize + item_sz - 1) / item_sz;
    let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity(cap);
    buf.set_len(cap);
    let st2 = PdhGetFormattedCounterArrayW(
        counter,
        PDH_FMT_DOUBLE,
        &mut buf_size,
        &mut count,
        Some(buf.as_mut_ptr()),
    );
    if st2 != 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for item in buf.iter().take(count as usize) {
        if item.FmtValue.CStatus == 0 {
            let v = item.FmtValue.Anonymous.doubleValue;
            if v.is_finite() {
                out.push(v);
            }
        }
    }
    out
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown_fn)();
        }
    }
}

pub struct SystemMonitor {
    own_pid: u32,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    primed: bool,
    prev_rx: u64,
    prev_rx_ts: Instant,
    nvml: Option<NvmlReader>,
    pdh: Option<PdhMonitor>,
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_total_rx_bytes() -> u64 {
    unsafe {
        let mut tbl: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut tbl).is_err() || tbl.is_null() {
            return 0;
        }
        let count = (*tbl).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*tbl).Table.as_ptr(), count);
        let mut total = 0u64;
        for row in rows {
            if row.Type == 24 {
                continue;
            }
            total = total.saturating_add(row.InOctets);
        }
        FreeMibTable(tbl as *const _);
        total
    }
}

fn read_battery_live() -> (bool, u8, bool) {
    let mut state = SystemBatteryState::default();
    let status = unsafe {
        CallNtPowerInformation(
            windows::Win32::System::Power::SystemBatteryState,
            None,
            0,
            Some(&mut state as *mut _ as *mut _),
            size_of::<SystemBatteryState>() as u32,
        )
    };
    if status.is_ok() && state.battery_present != 0 && state.max_capacity > 0 {
        let pct = ((state.remaining_capacity as f64 / state.max_capacity as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8;
        return (true, pct, state.ac_on_line != 0 || state.charging != 0);
    }
    let mut sps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut sps).is_ok() } {
        let has = sps.BatteryFlag != 128 && sps.BatteryFlag != 255 && sps.BatteryLifePercent <= 100;
        return (has, sps.BatteryLifePercent.min(100), sps.ACLineStatus == 1);
    }
    (false, 100, true)
}

impl SystemMonitor {
    pub fn new(own_pid: u32) -> Self {
        let mut m = Self {
            own_pid,
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            primed: false,
            prev_rx: read_total_rx_bytes(),
            prev_rx_ts: Instant::now(),
            nvml: NvmlReader::try_open(),
            pdh: PdhMonitor::try_open(),
        };
        let _ = m.read_cpu();
        m
    }

    fn read_cpu(&mut self) -> f32 {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() } {
            return 0.0;
        }
        let ci = ft_to_u64(idle);
        let ck = ft_to_u64(kernel);
        let cu = ft_to_u64(user);
        if !self.primed {
            self.prev_idle = ci;
            self.prev_kernel = ck;
            self.prev_user = cu;
            self.primed = true;
            return 0.0;
        }
        let di = ci.saturating_sub(self.prev_idle);
        let dt = ck.saturating_sub(self.prev_kernel).saturating_add(cu.saturating_sub(self.prev_user));
        self.prev_idle = ci;
        self.prev_kernel = ck;
        self.prev_user = cu;
        if dt == 0 {
            return 0.0;
        }
        (((dt.saturating_sub(di)) as f64 * 100.0) / (dt as f64)).clamp(0.0, 100.0) as f32
    }

    pub fn capture(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::default();
        snap.cpu_percent = self.read_cpu();
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut mem).is_ok() } && mem.ullTotalPhys > 0 {
            let gb = 1024.0_f64.powi(3);
            snap.ram_percent = mem.dwMemoryLoad as f32;
            snap.ram_total_gb = (mem.ullTotalPhys as f64 / gb) as f32;
            snap.ram_used_gb = ((mem.ullTotalPhys - mem.ullAvailPhys) as f64 / gb) as f32;
        }
        let (hb, bp, ch) = read_battery_live();
        snap.has_battery = hb;
        snap.battery_percent = bp;
        snap.is_charging = ch;

        let cur_rx = read_total_rx_bytes();
        let dt = self.prev_rx_ts.elapsed().as_secs_f64();
        if dt > 0.2 && cur_rx >= self.prev_rx {
            snap.net_down_bps = (cur_rx - self.prev_rx) as f64 / dt;
        }
        self.prev_rx = cur_rx;
        self.prev_rx_ts = Instant::now();
        let (pdh_cpu_t, pdh_gpu_u) = self.pdh.as_mut().map_or((None, None), |p| p.collect());
        snap.cpu_temp_c = pdh_cpu_t;
        snap.gpu_temp_c = self.nvml.as_ref().and_then(|n| n.read_temp());
        snap.gpu_percent = self.nvml.as_ref().and_then(|n| n.read_util()).or(pdh_gpu_u);
        snap.fullscreen = is_foreground_fullscreen(self.own_pid);
        snap
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayItemKind {
    App,
    WindowsSecurity,
    SafeRemoveUsb,
    QuickSettings,
}

#[derive(Debug, Clone)]
pub struct TrayAppItem {
    pub name: String,
    pub exe_path: String,
    pub icon_png: Vec<u8>,
    pub proc_low: String,
    pub kind: TrayItemKind,
}

fn expand_known_folder_path(raw: &str) -> String {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let sys32 = format!(r"{sys}\System32");
    let repls = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", pf.as_str()),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", pf86.as_str()),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", sys32.as_str()),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", sys.as_str()),
    ];
    let up = raw.to_uppercase();
    for (guid, target) in repls {
        if up.starts_with(guid) {
            return format!("{target}{}", &raw[guid.len()..]);
        }
    }
    raw.to_string()
}

fn reg_read_sz(hkey: HKEY, name: &str) -> Option<String> {
    let wname = to_wide(name);
    let mut len = 0u32;
    let ok = unsafe {
        RegQueryValueExW(hkey, PCWSTR(wname.as_ptr()), None, None, None, Some(&mut len)).is_ok()
    };
    if !ok || len < 2 || len > 4096 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize + 1) / 2];
    let ok2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut len),
        )
        .is_ok()
    };
    if !ok2 {
        return None;
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..nul]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn running_process_paths(own_pid: u32) -> HashMap<String, (u32, String)> {
    let mut map = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if pe.th32ProcessID != 0 && pe.th32ProcessID != own_pid {
                    let nul = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&pe.szExeFile[..nul]);
                    let stem = Path::new(&exe_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if !stem.is_empty() && !map.contains_key(&stem) {
                        let (_, full) = get_hwnd_proc_info(pe.th32ProcessID);
                        if !full.is_empty() {
                            map.insert(stem, (pe.th32ProcessID, full));
                        }
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

pub fn list_running_tray_apps(own_pid: u32) -> Vec<TrayAppItem> {
    let running = running_process_paths(own_pid);
    let mut items = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let root_path = to_wide(r"Control Panel\NotifyIconSettings");
    let mut root_key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(root_path.as_ptr()), 0, KEY_READ, &mut root_key).is_ok() } {
        let mut idx = 0u32;
        loop {
            let mut sub_buf = [0u16; 256];
            let mut sub_len = sub_buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    root_key,
                    idx,
                    PWSTR(sub_buf.as_mut_ptr()),
                    &mut sub_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            idx += 1;
            if rc.is_err() {
                break;
            }
            let sub_name = String::from_utf16_lossy(&sub_buf[..sub_len as usize]);
            let sub_w = to_wide(&sub_name);
            let mut sub_key = HKEY::default();
            if unsafe { RegOpenKeyExW(root_key, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut sub_key).is_err() } {
                continue;
            }
            let raw_exe = reg_read_sz(sub_key, "ExecutablePath");
            let tip = reg_read_sz(sub_key, "InitialTooltip").unwrap_or_default();
            unsafe {
                let _ = RegCloseKey(sub_key);
            }
            let Some(raw_exe) = raw_exe else { continue };
            let expanded = expand_known_folder_path(&raw_exe);
            let stem = Path::new(&expanded)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if stem.is_empty()
                || matches!(
                    stem.as_str(),
                    "explorer" | "vesper" | "securityhealthsystray" | "taskmgr" | "pythonw" | "shellhost"
                )
            {
                continue;
            }
            let Some((live_pid, live_path)) = running.get(&stem) else {
                continue;
            };
            if !seen.insert(stem.clone()) {
                continue;
            }
            let pretty = if !tip.is_empty() && tip.chars().count() <= 32 {
                tip
            } else {
                match stem.as_str() {
                    "whatsapp" | "whatsapp.root" => "WhatsApp".to_string(),
                    "phoneexperiencehost" | "yourphone" => "Phone Link".to_string(),
                    "nvcontainer" | "nvdisplay.container" | "nvtray" => "NVIDIA Control".to_string(),
                    "powertoys.awake" => "PowerToys Awake".to_string(),
                    "playitd-tray" => "Playit.gg".to_string(),
                    "lenovo ainow launcher" => "Lenovo AI Now".to_string(),
                    _ => {
                        let mut ch = stem.chars();
                        match ch.next() {
                            Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
                            None => stem.clone(),
                        }
                    }
                }
            };
            let exe_or_shell = get_process_aumid(*live_pid)
                .map(|aumid| format!(r"shell:AppsFolder\{aumid}"))
                .unwrap_or_else(|| live_path.clone());
            let icon_png = find_uwp_logo_png(live_path).unwrap_or_default();
            items.push(TrayAppItem {
                name: pretty,
                exe_path: exe_or_shell,
                icon_png,
                proc_low: stem,
                kind: TrayItemKind::App,
            });
            if items.len() >= 13 {
                break;
            }
        }
        unsafe {
            let _ = RegCloseKey(root_key);
        }
    }

    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let sec_exe = format!(r"{sys}\System32\SecurityHealthSystray.exe");
    items.push(TrayAppItem {
        name: "Windows Security".to_string(),
        exe_path: if Path::new(&sec_exe).is_file() { sec_exe } else { String::new() },
        icon_png: Vec::new(),
        proc_low: "securityhealthsystray".to_string(),
        kind: TrayItemKind::WindowsSecurity,
    });
    items.push(TrayAppItem {
        name: "Cabut USB Aman".to_string(),
        exe_path: String::new(),
        icon_png: Vec::new(),
        proc_low: String::new(),
        kind: TrayItemKind::SafeRemoveUsb,
    });
    items
}

pub fn find_uwp_logo_png(exe_path: &str) -> Option<Vec<u8>> {
    if !exe_path.to_lowercase().contains("windowsapps") {
        return None;
    }
    let dir = Path::new(exe_path).parent()?;
    for sub in [dir.join("Assets"), dir.join("Images"), dir.to_path_buf()] {
        let Ok(rd) = std::fs::read_dir(&sub) else { continue };
        let mut best: Option<(u8, std::path::PathBuf)> = None;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()).map_or(true, |x| !x.eq_ignore_ascii_case("png")) {
                continue;
            }
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            let score = if name.contains("targetsize-48") || name.contains("targetsize-44") {
                5
            } else if name.contains("square44x44logo") && !name.contains("contrast") {
                4
            } else if name.contains("appicon") || name.contains("applist") {
                3
            } else if name.contains("storelogo") || name.contains("logo") {
                2
            } else {
                0
            };
            if score > 0 && best.as_ref().map_or(true, |(bs, _)| score > *bs) {
                best = Some((score, p));
            }
        }
        if let Some((_, p)) = best {
            if let Ok(bytes) = std::fs::read(&p) {
                if !bytes.is_empty() && bytes.len() < 512 * 1024 {
                    return Some(bytes);
                }
            }
        }
    }
    None
}

fn restore_hidden_window_by_proc(target_proc: &str) -> bool {
    struct SearchCtx {
        target: String,
        found: isize,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut SearchCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        let (p_low, _) = get_hwnd_proc_info(pid);
        if p_low != ctx.target {
            return BOOL(1);
        }
        let title = get_window_title(hwnd);
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let has_frame = (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) != 0;
        if !title.is_empty() && has_frame {
            ctx.found = hwnd.0 as isize;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = SearchCtx {
        target: target_proc.to_lowercase(),
        found: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    if ctx.found != 0 {
        let h = HWND(ctx.found as *mut _);
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
        return true;
    }
    false
}

pub fn trigger_tray_item(item: &TrayAppItem, open_wins: &[OpenWindow]) {
    match item.kind {
        TrayItemKind::WindowsSecurity => {
            let _ = open_shell_item("windowsdefender://");
        }
        TrayItemKind::SafeRemoveUsb => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["shell32.dll,Control_RunDLL", "hotplug.dll"])
                .spawn();
        }
        TrayItemKind::QuickSettings => {
            unsafe {
                keybd_event(0x5B, 0, KEYEVENTF_EXTENDEDKEY, 0);
                keybd_event(0x41, 0, Default::default(), 0);
                keybd_event(0x41, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(0x5B, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
            }
        }
        TrayItemKind::App => {
            let p = item.proc_low.as_str();
            if let Some(w) = open_wins.iter().find(|w| w.proc_name.to_lowercase() == p) {
                toggle_or_focus_window(w.hwnd);
                return;
            }
            if p.contains("whatsapp") {
                if open_shell_item("whatsapp:") {
                    return;
                }
            } else if p == "phoneexperiencehost" || p == "yourphone" {
                if open_shell_item("ms-phone:") {
                    return;
                }
            } else if p == "steam" {
                if open_shell_item("steam://open/main") {
                    return;
                }
            } else if p == "spotify" {
                if open_shell_item("spotify:") {
                    return;
                }
            } else if p == "discord" {
                if restore_hidden_window_by_proc("discord") {
                    return;
                }
                if let Ok(local) = std::env::var("LOCALAPPDATA") {
                    let upd = format!(r"{local}\Discord\Update.exe");
                    if Path::new(&upd).is_file() {
                        let _ = std::process::Command::new(upd)
                            .args(["--processStart", "Discord.exe"])
                            .spawn();
                        return;
                    }
                }
            } else if p.starts_with("nv") && (p.contains("container") || p.contains("display") || p.contains("tray") || p.contains("sphelper")) {
                let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
                let nv_app = format!(r"{pf}\NVIDIA Corporation\NVIDIA App\CEF\NVIDIA App.exe");
                if Path::new(&nv_app).is_file() && launch_local_exe(&nv_app, "") {
                    return;
                }
                let _ = open_shell_item(r"shell:AppsFolder\NVIDIACorp.NVIDIAControlPanel_56jybvy8sckqj!NVIDIACorp.NVIDIAControlPanel");
                return;
            } else if p.starts_with("powertoys") {
                if restore_hidden_window_by_proc("powertoys.settings") || restore_hidden_window_by_proc("powertoys") {
                    return;
                }
                let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
                let pt = format!(r"{pf}\PowerToys\PowerToys.exe");
                if Path::new(&pt).is_file() && launch_local_exe(&pt, "") {
                    return;
                }
            }

            if restore_hidden_window_by_proc(p) {
                return;
            }
            if !item.exe_path.is_empty() {
                if !launch_local_exe(&item.exe_path, "") {
                    let _ = open_shell_item(&item.exe_path);
                }
            }
        }
    }
}

pub fn close_tray_app_graceful(proc_low: &str) -> bool {
    let target = proc_low.trim().to_lowercase();
    if target.is_empty() {
        return false;
    }
    struct CloseCtx {
        target: String,
        sent: bool,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut CloseCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        let (p_low, _) = get_hwnd_proc_info(pid);
        if p_low == ctx.target {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            ctx.sent = true;
        }
        BOOL(1)
    }
    let mut ctx = CloseCtx { target, sent: false };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.sent
}

pub fn terminate_tray_app_process(proc_low: &str, own_pid: u32) -> bool {
    let target = proc_low.trim().to_lowercase();
    if target.is_empty()
        || matches!(
            target.as_str(),
            "explorer" | "csrss" | "winlogon" | "lsass" | "services" | "svchost" | "dwm" | "vesper"
        )
    {
        return false;
    }
    let mut killed = false;
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if pe.th32ProcessID != 0 && pe.th32ProcessID != own_pid {
                    let nul = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&pe.szExeFile[..nul]);
                    let stem = Path::new(&exe_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if stem == target {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pe.th32ProcessID) {
                            if TerminateProcess(h, 0).is_ok() {
                                killed = true;
                            }
                            let _ = CloseHandle(h);
                        }
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    killed
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WinGuid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const GUID_VIDEO_SUBGROUP: WinGuid = WinGuid {
    d1: 0x7516b95f,
    d2: 0xf776,
    d3: 0x4464,
    d4: [0x8c, 0x53, 0x06, 0x16, 0x7f, 0x40, 0xcc, 0x99],
};
const GUID_VIDEO_BRIGHTNESS: WinGuid = WinGuid {
    d1: 0xaded5e82,
    d2: 0xb909,
    d3: 0x4619,
    d4: [0x99, 0x49, 0xf5, 0xd7, 0x1d, 0xac, 0x0b, 0xcb],
};

type PowerGetActiveSchemeFn = unsafe extern "system" fn(*mut std::ffi::c_void, *mut *mut WinGuid) -> u32;
type PowerReadValueFn = unsafe extern "system" fn(*mut std::ffi::c_void, *const WinGuid, *const WinGuid, *const WinGuid, *mut u32) -> u32;
type PowerWriteValueFn = unsafe extern "system" fn(*mut std::ffi::c_void, *const WinGuid, *const WinGuid, *const WinGuid, u32) -> u32;
type PowerSetActiveSchemeFn = unsafe extern "system" fn(*mut std::ffi::c_void, *const WinGuid) -> u32;
type LocalFreeFn = unsafe extern "system" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void;

pub fn get_display_brightness() -> u8 {
    unsafe {
        let dll = to_wide("powrprof.dll");
        let Ok(hm) = LoadLibraryW(PCWSTR(dll.as_ptr())) else { return 80 };
        let k32_w = to_wide("kernel32.dll");
        let k32 = LoadLibraryW(PCWSTR(k32_w.as_ptr())).ok();
        let get_scheme: Option<PowerGetActiveSchemeFn> = GetProcAddress(hm, windows::core::s!("PowerGetActiveScheme")).map(|f| std::mem::transmute(f));
        let read_ac: Option<PowerReadValueFn> = GetProcAddress(hm, windows::core::s!("PowerReadACValueIndex")).map(|f| std::mem::transmute(f));
        let read_dc: Option<PowerReadValueFn> = GetProcAddress(hm, windows::core::s!("PowerReadDCValueIndex")).map(|f| std::mem::transmute(f));
        let local_free: Option<LocalFreeFn> = k32.and_then(|k| GetProcAddress(k, windows::core::s!("LocalFree")).map(|f| std::mem::transmute(f)));
        let (Some(gs), Some(rac), Some(rdc)) = (get_scheme, read_ac, read_dc) else { return 80 };

        let mut scheme: *mut WinGuid = std::ptr::null_mut();
        if gs(std::ptr::null_mut(), &mut scheme) != 0 || scheme.is_null() {
            return 80;
        }
        let mut sps = SYSTEM_POWER_STATUS::default();
        let on_ac = GetSystemPowerStatus(&mut sps).is_ok() && sps.ACLineStatus == 1;
        let mut val = 80u32;
        let ok = if on_ac {
            rac(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, &GUID_VIDEO_BRIGHTNESS, &mut val) == 0
        } else {
            rdc(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, &GUID_VIDEO_BRIGHTNESS, &mut val) == 0
        };
        if let Some(lf) = local_free {
            let _ = lf(scheme as *mut _);
        }
        if ok { (val as u8).min(100) } else { 80 }
    }
}

pub fn set_display_brightness(pct: u8) {
    let v = pct.clamp(5, 100) as u32;
    unsafe {
        let dll = to_wide("powrprof.dll");
        let Ok(hm) = LoadLibraryW(PCWSTR(dll.as_ptr())) else { return };
        let k32_w = to_wide("kernel32.dll");
        let k32 = LoadLibraryW(PCWSTR(k32_w.as_ptr())).ok();
        let get_scheme: Option<PowerGetActiveSchemeFn> = GetProcAddress(hm, windows::core::s!("PowerGetActiveScheme")).map(|f| std::mem::transmute(f));
        let write_ac: Option<PowerWriteValueFn> = GetProcAddress(hm, windows::core::s!("PowerWriteACValueIndex")).map(|f| std::mem::transmute(f));
        let write_dc: Option<PowerWriteValueFn> = GetProcAddress(hm, windows::core::s!("PowerWriteDCValueIndex")).map(|f| std::mem::transmute(f));
        let set_scheme: Option<PowerSetActiveSchemeFn> = GetProcAddress(hm, windows::core::s!("PowerSetActiveScheme")).map(|f| std::mem::transmute(f));
        let local_free: Option<LocalFreeFn> = k32.and_then(|k| GetProcAddress(k, windows::core::s!("LocalFree")).map(|f| std::mem::transmute(f)));
        let (Some(gs), Some(wac), Some(wdc), Some(ss)) = (get_scheme, write_ac, write_dc, set_scheme) else { return };

        let mut scheme: *mut WinGuid = std::ptr::null_mut();
        if gs(std::ptr::null_mut(), &mut scheme) != 0 || scheme.is_null() {
            return;
        }
        let _ = wac(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, &GUID_VIDEO_BRIGHTNESS, v);
        let _ = wdc(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, &GUID_VIDEO_BRIGHTNESS, v);
        let _ = ss(std::ptr::null_mut(), scheme);
        if let Some(lf) = local_free {
            let _ = lf(scheme as *mut _);
        }
    }
}

pub fn capture_blurred_screen_region(x: i32, y: i32, w: i32, h: i32) -> Option<(u32, u32, Vec<u8>)> {
    if w < 16 || h < 16 || w > 2400 || h > 1600 {
        return None;
    }
    unsafe {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.0.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.0.is_null() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hbmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        };
        let old = SelectObject(mem_dc, hbmp);
        let ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, x, y, SRCCOPY).is_ok();
        let raw = if ok && !bits.is_null() {
            std::slice::from_raw_parts(bits as *const u8, (w as usize) * (h as usize) * 4).to_vec()
        } else {
            Vec::new()
        };
        SelectObject(mem_dc, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
        if raw.is_empty() {
            return None;
        }

        // Downsample 4x and apply 3-pass separable box blur (silky macOS Gaussian blur in <0.3ms)
        let dw = ((w as usize) / 4).max(8);
        let dh = ((h as usize) / 4).max(8);
        let mut buf = vec![0u8; dw * dh * 4];
        let sw = w as usize;
        let sh = h as usize;
        for dy in 0..dh {
            let sy = (dy * 4 + 2).min(sh - 1);
            for dx in 0..dw {
                let sx = (dx * 4 + 2).min(sw - 1);
                let si = (sy * sw + sx) * 4;
                let di = (dy * dw + dx) * 4;
                buf[di] = raw[si];
                buf[di + 1] = raw[si + 1];
                buf[di + 2] = raw[si + 2];
                buf[di + 3] = 255;
            }
        }
        let mut tmp = vec![0u8; dw * dh * 4];
        let rad = 5isize;
        for _ in 0..3 {
            // Horizontal pass
            for row in 0..dh {
                for col in 0..dw {
                    let (mut b, mut g, mut r, mut cnt) = (0u32, 0u32, 0u32, 0u32);
                    for k in -rad..=rad {
                        let c = (col as isize + k).clamp(0, dw as isize - 1) as usize;
                        let i = (row * dw + c) * 4;
                        b += buf[i] as u32;
                        g += buf[i + 1] as u32;
                        r += buf[i + 2] as u32;
                        cnt += 1;
                    }
                    let di = (row * dw + col) * 4;
                    tmp[di] = (b / cnt) as u8;
                    tmp[di + 1] = (g / cnt) as u8;
                    tmp[di + 2] = (r / cnt) as u8;
                    tmp[di + 3] = 255;
                }
            }
            // Vertical pass
            for row in 0..dh {
                for col in 0..dw {
                    let (mut b, mut g, mut r, mut cnt) = (0u32, 0u32, 0u32, 0u32);
                    for k in -rad..=rad {
                        let rr = (row as isize + k).clamp(0, dh as isize - 1) as usize;
                        let i = (rr * dw + col) * 4;
                        b += tmp[i] as u32;
                        g += tmp[i + 1] as u32;
                        r += tmp[i + 2] as u32;
                        cnt += 1;
                    }
                    let di = (row * dw + col) * 4;
                    buf[di] = (b / cnt) as u8;
                    buf[di + 1] = (g / cnt) as u8;
                    buf[di + 2] = (r / cnt) as u8;
                    buf[di + 3] = 255;
                }
            }
        }
        Some((dw as u32, dh as u32, buf))
    }
}

pub fn format_speed(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        "0 KB/s".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_taskbar_and_system_snapshot() {
        let hwnds = find_all_taskbar_hwnds();
        assert!(!hwnds.is_empty());
        let mut mon = SystemMonitor::new(std::process::id());
        let snap = mon.capture();
        assert!(snap.ram_total_gb > 0.5);
    }

    #[test]
    fn calendar_math_matches_known_dates() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(first_weekday_monday_based(2026, 12), 1);
    }

    #[test]
    fn normalizes_and_validates_web_urls() {
        assert_eq!(normalize_web_url("youtube.com"), Some("https://youtube.com".to_string()));
        assert_eq!(normalize_web_url("https://github.com/user"), Some("https://github.com/user".to_string()));
        assert_eq!(normalize_web_url("http://localhost:3000"), Some("http://localhost:3000".to_string()));
        assert_eq!(normalize_web_url("---"), None);
        assert_eq!(normalize_web_url("javascript:alert(1)"), None);
        assert_eq!(normalize_web_url("not a url"), None);
    }

    #[test]
    fn classifies_clipboard_file_kinds() {
        assert_eq!(classify_clipboard_file_kind(r"C:\photo.png"), "image");
        assert_eq!(classify_clipboard_file_kind(r"C:\photo.JPG"), "image");
        assert_eq!(classify_clipboard_file_kind(r"C:\report.pdf"), "file");
    }
}
