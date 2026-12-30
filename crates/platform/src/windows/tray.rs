//! Minimal native Win32 System Tray icon (`Shell_NotifyIconW`), context menu, and HKCU Run autostart.
//! Left-click / double-click opens Settings immediately; right-click opens quick menu.

use layo_core::config::Config;
use layo_core::rules::SwitchMode;
use std::cell::RefCell;
use std::process::Command;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_WRITE,
    REG_SZ,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, GetCursorPos, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;

pub const CMD_TOGGLE_ENABLED: usize = 1001;
pub const CMD_MODE_AUTO: usize = 1002;
pub const CMD_MODE_NOTIFY: usize = 1003;
pub const CMD_MODE_MANUAL: usize = 1004;
pub const CMD_OPEN_SETTINGS: usize = 1005;
pub const CMD_OPEN_CONFIG: usize = 1006;
pub const CMD_TOGGLE_AUTOSTART: usize = 1007;
pub const CMD_EXIT: usize = 1008;

thread_local! {
    static TRAY_CALLBACK: RefCell<Option<Box<dyn FnMut(usize)>>> = RefCell::new(None);
    static TRAY_STATE_FN: RefCell<Option<Box<dyn Fn() -> (bool, SwitchMode, bool)>>> = RefCell::new(None);
}

pub struct TrayIcon {
    hwnd: HWND,
    icon_active: HICON,
    icon_paused: HICON,
}

impl TrayIcon {
    pub fn create<F, S>(on_command: F, state_fn: S) -> Option<Self>
    where
        F: FnMut(usize) + 'static,
        S: Fn() -> (bool, SwitchMode, bool) + 'static,
    {
        TRAY_CALLBACK.with(|c| *c.borrow_mut() = Some(Box::new(on_command)));
        TRAY_STATE_FN.with(|s| *s.borrow_mut() = Some(Box::new(state_fn)));

        unsafe {
            let hinst = GetModuleHandleW(core::ptr::null());
            let class_name: Vec<u16> = "LayoTrayWindowClass\0".encode_utf16().collect();
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: core::ptr::null_mut(),
                hCursor: core::ptr::null_mut(),
                hbrBackground: core::ptr::null_mut(),
                lpszMenuName: core::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                hinst,
                core::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }

            let icon_active = create_monochrome_tray_icon(false);
            let icon_paused = create_monochrome_tray_icon(true);

            let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
            nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_ICON;
            nid.hIcon = icon_active;

            let tip: Vec<u16> = "Layo — Click for Settings".encode_utf16().collect();
            let copy_len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);

            Shell_NotifyIconW(NIM_ADD, &nid);
            Some(Self {
                hwnd,
                icon_active,
                icon_paused,
            })
        }
    }

    pub fn set_paused(&self, paused: bool) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
            nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_TIP;
            nid.hIcon = if paused { self.icon_paused } else { self.icon_active };
            let tip_str = if paused {
                "Layo (Paused) — Click for Settings"
            } else {
                "Layo (Active) — Click for Settings"
            };
            let tip: Vec<u16> = tip_str.encode_utf16().collect();
            let copy_len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
            nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.icon_active.is_null() {
                DestroyIcon(self.icon_active);
            }
            if !self.icon_paused.is_null() {
                DestroyIcon(self.icon_paused);
            }
        }
    }
}

pub fn spawn_settings_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--settings").spawn();
    }
}

unsafe fn create_monochrome_tray_icon(paused: bool) -> HICON {
    let mut color_pixels = [0u32; 16 * 16];
    let mut mask_bits = [0u8; 32];

    let bg = if paused { 0xFF52_525B } else { 0xFF18_181B };
    let fg = if paused { 0xFFA1_A1AA } else { 0xFFFF_FFFF };

    for y in 0..16usize {
        for x in 0..16usize {
            let in_rounded_box = !(x == 0 && y == 0)
                && !(x == 15 && y == 0)
                && !(x == 0 && y == 15)
                && !(x == 15 && y == 15);
            let is_l_glyph = (x >= 4 && x <= 6 && y >= 3 && y <= 12)
                || (x >= 4 && x <= 11 && y >= 10 && y <= 12);

            if !in_rounded_box {
                color_pixels[y * 16 + x] = 0x0000_0000;
                mask_bits[y * 2 + (x / 8)] |= 1 << (7 - (x % 8));
            } else if is_l_glyph {
                color_pixels[y * 16 + x] = fg;
            } else {
                color_pixels[y * 16 + x] = bg;
            }
        }
    }

    let hbm_color = CreateBitmap(16, 16, 1, 32, color_pixels.as_ptr() as *const core::ffi::c_void);
    let hbm_mask = CreateBitmap(16, 16, 1, 1, mask_bits.as_ptr() as *const core::ffi::c_void);
    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = CreateIconIndirect(&info);
    DeleteObject(hbm_color);
    DeleteObject(hbm_mask);
    hicon
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let ev = lparam as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                spawn_settings_window();
            } else if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_OPEN_SETTINGS => spawn_settings_window(),
                CMD_OPEN_CONFIG => {
                    let path = Config::config_path();
                    if !path.exists() {
                        let _ = Config::default().save_to_path(&path);
                    }
                    let _ = Command::new("notepad.exe").arg(path).spawn();
                }
                CMD_EXIT => PostQuitMessage(0),
                other => {
                    TRAY_CALLBACK.with(|c| {
                        if let Some(cb) = c.borrow_mut().as_mut() {
                            cb(other);
                        }
                    });
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let (enabled, mode, autostart) = TRAY_STATE_FN.with(|s| {
        s.borrow()
            .as_ref()
            .map(|f| f())
            .unwrap_or((true, SwitchMode::AutoFix, false))
    });

    let menu = CreatePopupMenu();
    let add_item = |id: usize, text: &str, checked: bool| {
        let wide: Vec<u16> = text.encode_utf16().chain(core::iter::once(0)).collect();
        let flags = MF_STRING | if checked { MF_CHECKED } else { 0 };
        AppendMenuW(menu, flags, id, wide.as_ptr());
    };

    add_item(CMD_OPEN_SETTINGS, "Open Settings...", false);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(
        CMD_TOGGLE_ENABLED,
        if enabled { "Layo Active" } else { "Layo Paused" },
        enabled,
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_MODE_AUTO, "Mode: Auto-Fix", mode == SwitchMode::AutoFix);
    add_item(CMD_MODE_NOTIFY, "Mode: Switch & Notify", mode == SwitchMode::SwitchNotify);
    add_item(CMD_MODE_MANUAL, "Mode: Manual Hotkey Only", mode == SwitchMode::ManualOnly);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_OPEN_CONFIG, "Edit config.toml", false);
    add_item(CMD_TOGGLE_AUTOSTART, "Start with Windows", autostart);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_EXIT, "Exit Layo", false);

    let mut pt: POINT = core::mem::zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, core::ptr::null());
    DestroyMenu(menu);
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let valname: Vec<u16> = "Layo\0".encode_utf16().collect();
        let mut hkey = core::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
            return Err("Failed to open HKCU Run registry key".into());
        }
        let res = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            let quoted: Vec<u16> = format!("\"{}\"\0", exe).encode_utf16().collect();
            RegSetValueExW(
                hkey,
                valname.as_ptr(),
                0,
                REG_SZ,
                quoted.as_ptr() as *const u8,
                (quoted.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(hkey, valname.as_ptr())
        };
        RegCloseKey(hkey);
        if res == 0 || !enabled {
            Ok(())
        } else {
            Err(format!("Registry error code {}", res))
        }
    }
}
