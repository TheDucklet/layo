//! Foreground window context, 4-signal gaming detector, lazy MSAA caret locator,
//! screen-luminance auto-theming, OS UI language detection, and working-set trimming.

use crate::CaretRect;
use crate::windows::layout::langid_to_iso639;
use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetDC, GetMonitorInfoW, GetPixel, MonitorFromPoint, MonitorFromWindow,
    ReleaseDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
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
    FindWindowW, GetClipCursor, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
    GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    SetForegroundWindow, ShowWindow, GUITHREADINFO, GWL_STYLE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SW_RESTORE, WS_CAPTION,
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

/// Lazily resolve `oleacc.dll!AccessibleObjectFromWindow` ONLY when Tier 1 caret fails!
/// Avoids mapping oleacc/COM DLLs into the daemon at startup (saves ~600 KB Private RAM!).
unsafe fn get_oleacc_fn() -> Option<AccessibleObjectFromWindowFn> {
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
    if hr != 0 || acc_ptr.is_null() {
        return None;
    }

    let vtable = *(acc_ptr as *const *const usize);
    let release_fn: extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vtable.add(2));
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
        vt: 3,
        r1: 0,
        r2: 0,
        r3: 0,
        val: 0,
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

/// Hint Windows to trim startup working-set pages once initialization completes.
pub fn trim_memory() {
    unsafe {
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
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
        if pid == 0 {
            return (String::new(), String::new());
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return (String::new(), String::new());
        }
        let mut buf = [0u16; 260];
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
}

/// If a Layo Settings window is already open, restore and focus it and return `true`.
pub fn focus_existing_settings_window() -> bool {
    let title: Vec<u16> = "Layo\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(core::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

/// 4-signal modern PC game detector (catches exclusive D3D fullscreen, cursor-locked 3D games,
/// windowed Steam/Epic/Riot/Roblox/Battle.net/Xbox games, and true borderless fullscreen games).
/// Never uses `CURSOR_SHOWING == 0` because Windows hides the mouse cursor while typing by default!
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
                | "code.exe"
                | "telegram.exe"
                | "discord.exe"
                | "windowsterminal.exe"
                | "notepad.exe"
                | "winword.exe"
                | "excel.exe"
                | "powerpnt.exe"
                | "obsidian.exe"
                | "notion.exe"
                | "slack.exe"
                | "layo.exe"
                | "powershell.exe"
                | "pwsh.exe"
                | "cmd.exe"
                | "conhost.exe"
        );

        // Signal 3: Active cursor confinement (`ClipCursor`) used by 3D/FPS/MOBA/RTS games
        // (ignores known desktop apps so window drag/menus never falsely trigger)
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

        // Signal 4: Borderless fullscreen windowed game (covers full monitor including taskbar,
        // has no caption bar, and is not a known desktop app)
        if !is_known_desktop_app && !proc_l.is_empty() {
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let has_caption = (style & WS_CAPTION) == WS_CAPTION;
                if !has_caption {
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

/// Accurate caret locator (Win32 -> lazy MSAA OBJID_CARET -> mouse cursor fallback).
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

/// Sample 1 screen pixel near `(x, y)` to detect whether the active editor/app is Dark or Light!
/// Takes ~5µs and 0 bytes RAM so the Sonoma bubble matches Dark Discord even on Light Windows.
pub fn sample_is_dark_at(x: i32, y: i32) -> Option<bool> {
    unsafe {
        let hdc = GetDC(core::ptr::null_mut());
        if hdc.is_null() {
            return None;
        }
        let col = GetPixel(hdc, x, y);
        ReleaseDC(core::ptr::null_mut(), hdc);
        if col == 0xFFFF_FFFF {
            return None;
        }
        let r = (col & 0xFF) as u32;
        let g = ((col >> 8) & 0xFF) as u32;
        let b = ((col >> 16) & 0xFF) as u32;
        let luma = (r * 299 + g * 587 + b * 114) / 1000;
        Some(luma < 128)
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

pub fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if hmon.is_null() {
            return (x.max(4), y.max(4));
        }
        let mut mi: MONITORINFO = core::mem::zeroed();
        mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let wa = mi.rcWork;
            let cx = x.clamp(wa.left + 4, (wa.right - w - 4).max(wa.left + 4));
            let cy = y.clamp(wa.top + 4, (wa.bottom - h - 4).max(wa.top + 4));
            return (cx, cy);
        }
        (x.max(4), y.max(4))
    }
}

/// Returns true if Windows is currently using Dark Mode for apps.
pub fn is_system_dark_mode() -> bool {
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
        let valname: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut hkey = core::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return true;
        }
        let mut data: u32 = 1;
        let mut size = core::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            valname.as_ptr(),
            core::ptr::null(),
            core::ptr::null_mut(),
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if ok == 0 {
            data == 0
        } else {
            true
        }
    }
}
