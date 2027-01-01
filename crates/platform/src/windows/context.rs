//! Foreground window context, 4-signal gaming detector, lazy COM-initialized MSAA caret locator,
//! multi-monitor safe clamping, OS UI language detection, and working-set trimming.

use crate::CaretRect;
use crate::windows::layout::langid_to_iso639;
use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetDC, GetMonitorInfoW, GetPixel, MonitorFromPoint, MonitorFromWindow,
    ReleaseDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetClipCursor, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
    GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, IsZoomed, SetForegroundWindow, ShowWindow, GUITHREADINFO, GWL_STYLE,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SW_RESTORE, WS_CAPTION, WS_THICKFRAME,
};

const ES_PASSWORD: i32 = 0x0020;
const OBJID_CARET: u32 = 0xFFFF_FFF8;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_IACCESSIBLE: Guid = Guid {
    data1: 0x6187_36E0,
    data2: 0x3C3D,
    data3: 0x11CF,
    data4: [0x81, 0x0C, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

#[repr(C)]
struct Variant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: i64,
    #[cfg(target_pointer_width = "64")]
    pad: i64,
}

type AccessibleObjectFromWindowFn = unsafe extern "system" fn(
    hwnd: HWND,
    dw_id: u32,
    riid: *const Guid,
    ppv_object: *mut *mut c_void,
) -> i32;

// Lazy-loaded `oleacc.dll` function pointer (0 = uninitialized, 1 = unavailable, else fn ptr)
static OLEACC_FN: AtomicUsize = AtomicUsize::new(0);

/// Lazily initialize STA COM on the calling thread and resolve `oleacc.dll!AccessibleObjectFromWindow`
/// ONLY when Tier 1 caret fails! Avoids mapping oleacc/COM DLLs into the daemon at startup!
unsafe fn get_oleacc_fn() -> Option<AccessibleObjectFromWindowFn> {
    std::thread_local! {
        static COM_INIT: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    }
    COM_INIT.with(|flag| {
        if !flag.get() {
            let _ = CoInitializeEx(core::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            flag.set(true);
        }
    });
    let cached = OLEACC_FN.load(Ordering::Relaxed);
    if cached == 1 {
        return None;
    }
    if cached != 0 {
        return Some(core::mem::transmute(cached));
    }
    let dll: Vec<u16> = "oleacc.dll\0".encode_utf16().collect();
    let hmod = LoadLibraryW(dll.as_ptr());
    if hmod.is_null() {
        OLEACC_FN.store(1, Ordering::Relaxed);
        return None;
    }
    let proc = GetProcAddress(hmod, b"AccessibleObjectFromWindow\0".as_ptr());
    match proc {
        Some(f) => {
            let addr = f as usize;
            OLEACC_FN.store(addr, Ordering::Relaxed);
            Some(core::mem::transmute(addr))
        }
        None => {
            OLEACC_FN.store(1, Ordering::Relaxed);
            None
        }
    }
}

unsafe fn query_msaa_caret(hwnd: HWND) -> Option<CaretRect> {
    if hwnd.is_null() {
        return None;
    }
    let func = get_oleacc_fn()?;
    let mut acc_ptr: *mut c_void = core::ptr::null_mut();
    let hr = func(hwnd, OBJID_CARET, &IID_IACCESSIBLE, &mut acc_ptr);
    if acc_ptr.is_null() {
        return None;
    }

    let vtable = *(acc_ptr as *const *const usize);
    let release_fn: extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vtable.add(2));

    // Always Release COM pointer even on S_FALSE (1) to prevent cross-process proxy leaks!
    if hr != 0 {
        release_fn(acc_ptr);
        return None;
    }

    let acc_location_fn: extern "system" fn(
        *mut c_void,
        *mut i32,
        *mut i32,
        *mut i32,
        *mut i32,
        Variant,
    ) -> i32 = core::mem::transmute(*vtable.add(22));

    let mut x = 0i32;
    let mut y = 0i32;
    let mut w = 0i32;
    let mut h = 0i32;
    let child_self = Variant {
        vt: 3, // VT_I4 (CHILDID_SELF = 0)
        r1: 0,
        r2: 0,
        r3: 0,
        val: 0,
        #[cfg(target_pointer_width = "64")]
        pad: 0,
    };

    let loc_hr = acc_location_fn(acc_ptr, &mut x, &mut y, &mut w, &mut h, child_self);
    release_fn(acc_ptr);

    if loc_hr == 0 && (x != 0 || y != 0) && h > 0 && h < 300 {
        Some(CaretRect {
            x,
            y,
            width: w.max(2),
            height: h.max(14),
        })
    } else {
        None
    }
}

/// Detect the Windows OS display language (e.g., `"ru"`, `"en"`, `"uk"`, `"de"`).
pub fn system_ui_lang() -> &'static str {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    langid_to_iso639(lang_id)
}

/// Return the local timezone offset from UTC in seconds (e.g. `+10800` for Moscow UTC+3)
/// with zero external crates, used for `{date}` / `{time}` snippet placeholders.
pub fn local_tz_offset_secs() -> i32 {
    #[repr(C)]
    struct SystemTimeWin {
        _fields: [u16; 8],
    }
    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTimeWin,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTimeWin,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(lp_tzi: *mut TimeZoneInfo) -> u32;
    }
    unsafe {
        let mut tzi: TimeZoneInfo = core::mem::zeroed();
        let state = GetTimeZoneInformation(&mut tzi);
        let active_bias_min = match state {
            2 => tzi.bias + tzi.daylight_bias, // TIME_ZONE_ID_DAYLIGHT
            1 => tzi.bias + tzi.standard_bias, // TIME_ZONE_ID_STANDARD
            _ => tzi.bias,
        };
        // Windows bias satisfies: UTC = local + bias_minutes -> local_offset = -bias_minutes * 60
        -active_bias_min * 60
    }
}

/// Hint Windows to trim working-set pages so background daemon stays lean (< 2 MB RAM).
pub fn trim_memory() {
    unsafe {
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

/// Query `(exe_filename, full_path_lowercase)` for a given Win32 `pid` using a 1024-char buffer.
unsafe fn process_info_for_pid(pid: u32) -> (String, String) {
    if pid == 0 {
        return (String::new(), String::new());
    }
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if handle.is_null() {
        return (String::new(), String::new());
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
    CloseHandle(handle);
    if ok == 0 || len == 0 {
        return (String::new(), String::new());
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let name = full.rsplit('\\').next().unwrap_or(&full).to_string();
    (name, full.to_ascii_lowercase())
}

/// Get `(exe_filename, full_path_lowercase)` of the foreground window.
pub fn active_process_info() -> (String, String) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return (String::new(), String::new());
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        process_info_for_pid(pid)
    }
}

/// If a Layo Settings window (owned by our Layo executable, NOT an Explorer folder named `"Layo"`!)
/// is already open, focus it (restoring only if minimized) and return `true`.
pub fn focus_existing_settings_window() -> bool {
    let title: Vec<u16> = "Layo\0".encode_utf16().collect();
    let self_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_else(|| "layo.exe".into());

    unsafe {
        let hwnd = FindWindowW(core::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let (proc_name, _) = process_info_for_pid(pid);
            if proc_name.to_ascii_lowercase() == self_name {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
                return true;
            }
        }
    }
    false
}

/// 4-signal modern PC game detector (catches exclusive D3D fullscreen, cursor-locked 3D games,
/// windowed Steam/Epic/Riot/Roblox/Battle.net/Xbox games, and true borderless fullscreen games).
/// Never uses `CURSOR_SHOWING == 0` (Windows hides cursor while typing!) and never false-positives
/// on maximized custom-titlebar desktop apps!
pub fn is_gaming_context(process_name: &str, full_path_lower: &str) -> bool {
    unsafe {
        // Signal 1: Exclusive D3D fullscreen
        let mut state = 0i32;
        if SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN {
            return true;
        }

        // Signal 2: Known game store installation paths (works even in windowed games!)
        for marker in &[
            "\\steamapps\\common\\",
            "\\epic games\\",
            "\\riot games\\",
            "\\roblox\\",
            "\\battle.net\\",
            "\\xboxgames\\",
            "\\gog galaxy\\games\\",
            "\\ubisoft game launcher\\games\\",
            "\\ea games\\",
            "\\.minecraft\\",
        ] {
            if full_path_lower.contains(marker) {
                return true;
            }
        }

        let proc_l = process_name.to_ascii_lowercase();
        let is_known_desktop_app = matches!(
            proc_l.as_str(),
            "explorer.exe"
                | "chrome.exe"
                | "msedge.exe"
                | "firefox.exe"
                | "brave.exe"
                | "opera.exe"
                | "vivaldi.exe"
                | "browser.exe"
                | "arc.exe"
                | "code.exe"
                | "cursor.exe"
                | "antigravity.exe"
                | "windsurf.exe"
                | "idea64.exe"
                | "pycharm64.exe"
                | "clion64.exe"
                | "webstorm64.exe"
                | "rider64.exe"
                | "goland64.exe"
                | "notepad++.exe"
                | "sublime_text.exe"
                | "figma.exe"
                | "postman.exe"
                | "telegram.exe"
                | "discord.exe"
                | "whatsapp.exe"
                | "viber.exe"
                | "teams.exe"
                | "ms-teams.exe"
                | "zoom.exe"
                | "windowsterminal.exe"
                | "notepad.exe"
                | "winword.exe"
                | "excel.exe"
                | "powerpnt.exe"
                | "obsidian.exe"
                | "notion.exe"
                | "slack.exe"
                | "spotify.exe"
                | "layo.exe"
                | "powershell.exe"
                | "pwsh.exe"
                | "cmd.exe"
                | "conhost.exe"
        );

        // Signal 3: Active cursor confinement (`ClipCursor`) used by 3D/FPS/MOBA/RTS games
        if !is_known_desktop_app && !proc_l.is_empty() {
            let mut clip: RECT = core::mem::zeroed();
            if GetClipCursor(&mut clip) != 0 {
                let clip_w = clip.right - clip.left;
                let clip_h = clip.bottom - clip.top;
                let virt_w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let virt_h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                if clip_w > 0
                    && clip_h > 0
                    && virt_w > 0
                    && virt_h > 0
                    && (clip_w < virt_w - 16 || clip_h < virt_h - 16)
                {
                    return true;
                }
            }
        }

        // Signal 4: True borderless fullscreen game (non-maximized, no caption, no thick resize frame,
        // covers entire monitor rect)
        if !is_known_desktop_app && !proc_l.is_empty() {
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() && IsZoomed(hwnd) == 0 {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let has_caption = (style & WS_CAPTION) == WS_CAPTION;
                let has_resize_frame = (style & WS_THICKFRAME) != 0;
                if !has_caption && !has_resize_frame {
                    let mut wrc: RECT = core::mem::zeroed();
                    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    if !hmon.is_null() && GetWindowRect(hwnd, &mut wrc) != 0 {
                        let mut mi: MONITORINFO = core::mem::zeroed();
                        mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
                        if GetMonitorInfoW(hmon, &mut mi) != 0 {
                            let m = mi.rcMonitor;
                            if wrc.left <= m.left
                                && wrc.top <= m.top
                                && wrc.right >= m.right
                                && wrc.bottom >= m.bottom
                            {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

/// Returns true if the currently focused Win32 edit control has `ES_PASSWORD` style.
pub fn is_password_field() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let mut gti: GUITHREADINFO = core::mem::zeroed();
        gti.cbSize = core::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndFocus.is_null() {
            let style = GetWindowLongW(gti.hwndFocus, GWL_STYLE);
            if (style & ES_PASSWORD) != 0 {
                return true;
            }
        }
        false
    }
}

/// Accurate caret locator (Win32 -> lazy COM MSAA OBJID_CARET -> mouse cursor fallback).
pub fn caret_screen_rect() -> Option<CaretRect> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let mut gti: GUITHREADINFO = core::mem::zeroed();
        gti.cbSize = core::mem::size_of::<GUITHREADINFO>() as u32;
        let has_gti = GetGUIThreadInfo(tid, &mut gti) != 0;

        // Tier 1: Legacy Win32 Caret
        if has_gti && !gti.hwndCaret.is_null() {
            let rc = gti.rcCaret;
            let has_rect = (rc.right - rc.left) > 0 || (rc.bottom - rc.top) > 0;
            if has_rect {
                let mut pt = POINT { x: rc.left, y: rc.top };
                if ClientToScreen(gti.hwndCaret, &mut pt) != 0 && (pt.x != 0 || pt.y != 0) {
                    return Some(CaretRect {
                        x: pt.x,
                        y: pt.y,
                        width: (rc.right - rc.left).max(2),
                        height: (rc.bottom - rc.top).max(16),
                    });
                }
            }
        }

        // Tier 2: Lazy MSAA OBJID_CARET (Chrome, Edge, Telegram, Discord, VS Code, Office)
        if has_gti && !gti.hwndFocus.is_null() {
            if let Some(r) = query_msaa_caret(gti.hwndFocus) {
                return Some(r);
            }
        }
        if let Some(r) = query_msaa_caret(hwnd) {
            return Some(r);
        }

        // Tier 3: Mouse cursor fallback
        let mut cursor_pt: POINT = core::mem::zeroed();
        if GetCursorPos(&mut cursor_pt) != 0 {
            return Some(CaretRect {
                x: cursor_pt.x + 10,
                y: cursor_pt.y,
                width: 2,
                height: 16,
            });
        }
        None
    }
}

/// Read Windows `AppsUseLightTheme` registry key (`true` = Dark Mode, `false` = Light Mode).
pub fn is_system_dark_mode() -> bool {
    unsafe {
        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let valname: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut hkey = core::ptr::null_mut();
        let mut dark = true;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let mut data: u32 = 1;
            let mut size = core::mem::size_of::<u32>() as u32;
            if RegQueryValueExW(
                hkey,
                valname.as_ptr(),
                core::ptr::null(),
                core::ptr::null_mut(),
                &mut data as *mut u32 as *mut u8,
                &mut size,
            ) == 0
            {
                dark = data == 0;
            }
            RegCloseKey(hkey);
        }
        dark
    }
}

/// Sample 3 pixels slightly away from the caret to determine median background darkness
/// (avoids flipping theme if 1 pixel lands on a text glyph or cursor!).
pub fn sample_is_dark_at(x: i32, y: i32) -> Option<bool> {
    unsafe {
        let hdc = GetDC(core::ptr::null_mut());
        if hdc.is_null() {
            return None;
        }
        let mut dark_votes = 0u8;
        let mut valid = 0u8;
        for (dx, dy) in [(14, 2), (22, 2), (14, 10)] {
            let col = GetPixel(hdc, x + dx, y + dy);
            if col != 0xFFFF_FFFF {
                let r = (col & 0xFF) as u32;
                let g = ((col >> 8) & 0xFF) as u32;
                let b = ((col >> 16) & 0xFF) as u32;
                let luma = (r * 299 + g * 587 + b * 114) / 1000;
                if luma < 128 {
                    dark_votes += 1;
                }
                valid += 1;
            }
        }
        ReleaseDC(core::ptr::null_mut(), hdc);
        if valid == 0 {
            None
        } else {
            Some(dark_votes * 2 >= valid)
        }
    }
}

pub fn active_dpi_scale() -> f32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if !hwnd.is_null() {
            let dpi = GetDpiForWindow(hwnd);
            if dpi >= 96 {
                return (dpi as f32 / 96.0).clamp(1.0, 2.5);
            }
        }
        1.0
    }
}

/// Clamp `(x, y, w, h)` to the work area of the monitor containing `(anchor_x, anchor_y)`.
/// Preserves negative coordinates on left/top secondary monitors!
pub fn clamp_to_monitor_anchored(
    anchor_x: i32,
    anchor_y: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> (i32, i32) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: anchor_x, y: anchor_y }, MONITOR_DEFAULTTONEAREST);
        if hmon.is_null() {
            return (x, y);
        }
        let mut mi: MONITORINFO = core::mem::zeroed();
        mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let wa = mi.rcWork;
        let cx = x.clamp(wa.left + 4, (wa.right - w - 4).max(wa.left + 4));
            let cy = y.clamp(wa.top + 4, (wa.bottom - h - 4).max(wa.top + 4));
            return (cx, cy);
        }
        (x, y)
    }
}

/// Enumerate currently running visible user desktop applications as `(FriendlyName, exe_name)`,
/// strictly excluding Windows system utilities (`System32`, `SysWOW64`, `SystemApps`, `explorer`,
/// `svchost`, `RuntimeBroker`, `SearchHost`, etc.) so typing `win` shows real user apps (like Word
/// or Windows Terminal), never OS background junk!
pub fn enumerate_user_apps() -> Vec<(String, String)> {
    use std::collections::HashMap;

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        if tlen <= 0 {
            return 1;
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let (exe_name, full_lower) = process_info_for_pid(pid);
        if exe_name.is_empty() {
            return 1;
        }

        let exe_low = exe_name.to_ascii_lowercase();

        // Exclude Windows OS system utilities & background hosts
        let is_win_sys_dir = full_lower.contains("\\windows\\system32\\")
            || full_lower.contains("\\windows\\syswow64\\")
            || full_lower.contains("\\windows\\systemapps\\")
            || full_lower.contains("\\windows\\immersivecontrolpanel\\")
            || full_lower.contains("\\windows\\winsxs\\");
        if is_win_sys_dir {
            return 1;
        }

        if matches!(
            exe_low.as_str(),
            "explorer.exe"
                | "layo.exe"
                | "searchhost.exe"
                | "searchapp.exe"
                | "startmenuexperiencehost.exe"
                | "shellexperiencehost.exe"
                | "textinputhost.exe"
                | "applicationframehost.exe"
                | "runtimebroker.exe"
                | "lockapp.exe"
                | "systemsettings.exe"
                | "taskmgr.exe"
                | "dwm.exe"
                | "ctfmon.exe"
                | "sihost.exe"
                | "svchost.exe"
                | "dllhost.exe"
                | "conhost.exe"
                | "widgetservice.exe"
                | "widgets.exe"
                | "phoneexperiencehost.exe"
                | "securityhealthsystray.exe"
                | "nvidia overlay.exe"
                | "gamebar.exe"
        ) {
            return 1;
        }

        let raw_title = String::from_utf16_lossy(&title_buf[..tlen as usize]);
        let clean_name = friendly_app_label(&exe_name, &raw_title);
        let map = &mut *(lparam as *mut HashMap<String, (String, String)>);
        map.entry(exe_low).or_insert((clean_name, exe_name));
        1
    }

    let mut found: HashMap<String, (String, String)> = HashMap::new();
    unsafe {
        EnumWindows(Some(enum_cb), &mut found as *mut _ as LPARAM);
    }
    let mut list: Vec<(String, String)> = found.into_values().collect();
    list.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    list
}

fn friendly_app_label(exe_name: &str, _window_title: &str) -> String {
    let low = exe_name.to_ascii_lowercase();
    match low.as_str() {
        "chrome.exe" => return "Google Chrome".into(),
        "msedge.exe" => return "Microsoft Edge".into(),
        "firefox.exe" => return "Mozilla Firefox".into(),
        "brave.exe" => return "Brave Browser".into(),
        "opera.exe" => return "Opera".into(),
        "vivaldi.exe" => return "Vivaldi".into(),
        "browser.exe" => return "Yandex Browser".into(),
        "telegram.exe" => return "Telegram".into(),
        "discord.exe" => return "Discord".into(),
        "code.exe" => return "Visual Studio Code".into(),
        "cursor.exe" => return "Cursor".into(),
        "antigravity.exe" => return "Antigravity".into(),
        "windowsterminal.exe" => return "Windows Terminal".into(),
        "winword.exe" => return "Microsoft Word".into(),
        "excel.exe" => return "Microsoft Excel".into(),
        "powerpnt.exe" => return "Microsoft PowerPoint".into(),
        "outlook.exe" | "olk.exe" => return "Microsoft Outlook".into(),
        "obsidian.exe" => return "Obsidian".into(),
        "notion.exe" => return "Notion".into(),
        "slack.exe" => return "Slack".into(),
        "spotify.exe" => return "Spotify".into(),
        "steam.exe" => return "Steam".into(),
        "notepad.exe" => return "Notepad".into(),
        "notepad++.exe" => return "Notepad++".into(),
        "idea64.exe" => return "IntelliJ IDEA".into(),
        "pycharm64.exe" => return "PyCharm".into(),
        "clion64.exe" => return "CLion".into(),
        "webstorm64.exe" => return "WebStorm".into(),
        "rider64.exe" => return "JetBrains Rider".into(),
        "figma.exe" => return "Figma".into(),
        "blender.exe" => return "Blender".into(),
        "obs64.exe" => return "OBS Studio".into(),
        "vlc.exe" => return "VLC Media Player".into(),
        "postman.exe" => return "Postman".into(),
        "v2raytun.exe" => return "V2RayTun".into(),
        _ => {}
    }

    // Use clean capitalized executable stem (never a truncated document/chat tab title!)
    let stem = exe_name
        .strip_suffix(".exe")
        .or_else(|| exe_name.strip_suffix(".EXE"))
        .unwrap_or(exe_name);
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => exe_name.to_string(),
    }
}
