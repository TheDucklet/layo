//! Foreground window context inspection on Windows:
//! - Active process executable name
//! - Fullscreen D3D game detection
//! - Password field detection (`ES_PASSWORD`)
//! - Caret screen coordinates (with graceful active-window fallback)
//! - Windows light/dark theme detection

use crate::CaretRect;
use windows_sys::Win32::Foundation::{CloseHandle, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    GUITHREADINFO, GWL_STYLE,
};

const ES_PASSWORD: i32 = 0x0020;

/// Get the executable filename of the currently focused foreground window (e.g. `Telegram.exe`).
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

/// Get screen coordinates of the active text caret, falling back cleanly to the
/// top-right interior corner of the foreground window if the app does not expose `rcCaret`.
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
        if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndCaret.is_null() {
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

        // Graceful fallback: near top-right corner of the active window
        let mut win_rc: RECT = core::mem::zeroed();
        if GetWindowRect(hwnd, &mut win_rc) != 0 {
            return Some(CaretRect {
                x: (win_rc.right - 130).max(win_rc.left + 16),
                y: win_rc.top + 46,
                width: 2,
                height: 16,
            });
        }
        None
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
