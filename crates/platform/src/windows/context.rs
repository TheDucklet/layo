//! Foreground window context & 4-tier accurate caret locator on Windows:
//! 1. Legacy Win32 `GetGUIThreadInfo` (`rcCaret`)
//! 2. MSAA `AccessibleObjectFromWindow(hwnd, OBJID_CARET)` -> `IAccessible::accLocation`
//!    (works in Chrome, Edge, Firefox, Telegram Qt, Discord, VS Code, Office!)
//! 3. Focused control bounding rect (`GetWindowRect(hwndFocus)`)
//! 4. Mouse cursor fallback (`GetCursorPos`) + monitor work-area clamping

use crate::CaretRect;
use core::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, GUITHREADINFO, GWL_STYLE,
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

// IID_IAccessible = {618736E0-3C3D-11CF-810C-00AA00389B71}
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

#[link(name = "oleacc")]
extern "system" {
    fn AccessibleObjectFromWindow(
        hwnd: HWND,
        dw_id: u32,
        riid: *const Guid,
        ppv_object: *mut *mut c_void,
    ) -> i32;
}

/// Query MSAA `OBJID_CARET` -> `IAccessible::accLocation` (vtable slot 22).
/// Works across Chromium/Chrome/Edge, Firefox, Telegram (Qt), Electron/Discord/VS Code, and Office!
unsafe fn query_msaa_caret(hwnd: HWND) -> Option<CaretRect> {
    if hwnd.is_null() {
        return None;
    }
    let mut acc_ptr: *mut c_void = core::ptr::null_mut();
    let hr = AccessibleObjectFromWindow(hwnd, OBJID_CARET, &IID_IACCESSIBLE, &mut acc_ptr);
    if hr != 0 || acc_ptr.is_null() {
        return None;
    }

    // COM vtable: IUnknown(0..3), IDispatch(3..7), IAccessible::accLocation is slot 22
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
        vt: 3, // VT_I4
        r1: 0,
        r2: 0,
        r3: 0,
        val: 0, // CHILDID_SELF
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

/// Get the executable filename of the currently focused foreground window.
pub fn active_process_name() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return String::new();
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit('\\').next().unwrap_or(&full).to_string()
    }
}

/// Returns true if a fullscreen D3D game or presentation app is currently active.
pub fn is_fullscreen_game() -> bool {
    unsafe {
        let mut state = 0i32;
        if SHQueryUserNotificationState(&mut state) == 0 {
            return state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY;
        }
        false
    }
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

/// 4-tier accurate caret locator (Win32 -> MSAA OBJID_CARET -> focused control -> cursor fallback).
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

        // Tier 1: Legacy Win32 Caret (`rcCaret`)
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

        // Tier 2: MSAA OBJID_CARET on focused control AND foreground window (Chrome, Telegram, Discord, VS Code, Notepad)
        if has_gti && !gti.hwndFocus.is_null() {
            if let Some(r) = query_msaa_caret(gti.hwndFocus) {
                return Some(r);
            }
        }
        if let Some(r) = query_msaa_caret(hwnd) {
            return Some(r);
        }

        // Tier 3: Mouse cursor (much closer to where user is looking than far window corner!)
        let mut cursor_pt: POINT = core::mem::zeroed();
        if GetCursorPos(&mut cursor_pt) != 0 {
            return Some(CaretRect {
                x: cursor_pt.x + 12,
                y: cursor_pt.y,
                width: 2,
                height: 16,
            });
        }

        // Tier 4: Last-resort active window rect
        let mut win_rc: RECT = core::mem::zeroed();
        if GetWindowRect(hwnd, &mut win_rc) != 0 {
            return Some(CaretRect {
                x: (win_rc.left + win_rc.right) / 2,
                y: win_rc.top + 64,
                width: 2,
                height: 16,
            });
        }
        None
    }
}

/// Get DPI scale factor (e.g. 1.0, 1.25, 1.5, 2.0) for the active window.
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

/// Clamp `(x, y)` of a `(w, h)` popup inside the work area of the monitor containing `(x, y)`.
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
