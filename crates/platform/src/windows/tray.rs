//! Crisp High-DPI Windows System Tray icon (`Shell_NotifyIconW`) with:
//! - True 32-bit BGRA DIBSection / PE `.ico` resource icon (never blank on Windows 11 High-DPI!)
//! - `TaskbarCreated` message handler so Explorer restarts never drop the tray icon
//! - Localized right-click menu matching OS/config language (`ru`, `uk`, `en`, etc.)
//! - Left-click / double-click immediately opens Settings with current session stats

use crate::windows::context::system_ui_lang;
use layo_core::config::Config;
use layo_core::rules::SwitchMode;
use std::cell::RefCell;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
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
    DestroyIcon, DestroyMenu, DestroyWindow, GetCursorPos, GetSystemMetrics, LoadImageW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TrackPopupMenu, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, SM_CXSMICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;
pub const WM_TRAY_UPDATE: u32 = WM_APP + 2;

pub const CMD_TOGGLE_ENABLED: usize = 1001;
pub const CMD_MODE_AUTO: usize = 1002;
pub const CMD_MODE_NOTIFY: usize = 1003;
pub const CMD_MODE_MANUAL: usize = 1004;
pub const CMD_OPEN_SETTINGS: usize = 1005;
pub const CMD_OPEN_CONFIG: usize = 1006;
pub const CMD_TOGGLE_AUTOSTART: usize = 1007;
pub const CMD_EXIT: usize = 1008;

const ICON_ACTIVE_RGBA: &[u8] = include_bytes!("../../../../assets/layo_32.rgba");
const ICON_PAUSED_RGBA: &[u8] = include_bytes!("../../../../assets/layo_paused_32.rgba");

static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static TRAY_CALLBACK: RefCell<Option<Box<dyn FnMut(usize)>>> = RefCell::new(None);
    static TRAY_STATE_FN: RefCell<Option<Box<dyn Fn() -> TrayMenuState>>> = RefCell::new(None);
    static TRAY_READD_FN: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
    static TRAY_UPDATE_FN: RefCell<Option<Box<dyn Fn(bool, u32)>>> = RefCell::new(None);
}

#[derive(Clone, Debug)]
pub struct TrayMenuState {
    pub enabled: bool,
    pub mode: SwitchMode,
    pub autostart: bool,
    pub ui_lang: String,
    pub fixed_count: u32,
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
        S: Fn() -> TrayMenuState + 'static,
    {
        TRAY_CALLBACK.with(|c| *c.borrow_mut() = Some(Box::new(on_command)));
        TRAY_STATE_FN.with(|s| *s.borrow_mut() = Some(Box::new(state_fn)));

        unsafe {
            let msg_name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
            WM_TASKBAR_CREATED.store(RegisterWindowMessageW(msg_name.as_ptr()), Ordering::Relaxed);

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

            // Load crisp multi-DPI icon from embedded PE resource ID 1, with 32-bit DIBSection fallback
            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let pe_icon = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) as HICON;
            let icon_active = if !pe_icon.is_null() {
                pe_icon
            } else {
                create_dib_icon_32(ICON_ACTIVE_RGBA)
            };
            let icon_paused = create_dib_icon_32(ICON_PAUSED_RGBA);

            add_tray_icon(hwnd, icon_active, "Layo");

            let hwnd_copy = hwnd;
            let active_copy = icon_active;
            let paused_copy = icon_paused;
            TRAY_READD_FN.with(|r| {
                *r.borrow_mut() = Some(Box::new(move || {
                    let enabled = TRAY_STATE_FN
                        .with(|s| s.borrow().as_ref().map(|f| f().enabled))
                        .unwrap_or(true);
                    if enabled {
                        add_tray_icon(hwnd_copy, active_copy, "Layo");
                    } else {
                        add_tray_icon(hwnd_copy, paused_copy, "Layo (Paused)");
                    }
                }));
            });
            TRAY_UPDATE_FN.with(|u| {
                *u.borrow_mut() = Some(Box::new(move |enabled, fixed_count| {
                    modify_tray_icon(
                        hwnd_copy,
                        if enabled { active_copy } else { paused_copy },
                        enabled,
                        fixed_count,
                    );
                }));
            });

            Some(Self {
                hwnd,
                icon_active,
                icon_paused,
            })
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.update_status(!paused, 0);
    }

    /// 100% non-blocking (~1 µs) tray tooltip update safe to call from `WH_KEYBOARD_LL`!
    /// Never invokes blocking `Shell_NotifyIconW` IPC inside the low-level keyboard hook.
    pub fn post_update_status(&self, enabled: bool, fixed_count: u32) {
        if !self.hwnd.is_null() {
            unsafe {
                PostMessageW(
                    self.hwnd,
                    WM_TRAY_UPDATE,
                    if enabled { 1 } else { 0 },
                    fixed_count as isize,
                );
            }
        }
    }

    pub fn update_status(&self, enabled: bool, fixed_count: u32) {
        unsafe {
            modify_tray_icon(
                self.hwnd,
                if enabled { self.icon_active } else { self.icon_paused },
                enabled,
                fixed_count,
            );
        }
    }
}

unsafe fn modify_tray_icon(hwnd: HWND, hicon: HICON, enabled: bool, fixed_count: u32) {
    let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
    nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_TIP;
    nid.hIcon = hicon;
    let tip_str = if !enabled {
        "Layo (Пауза)".to_string()
    } else if fixed_count > 0 {
        format!("Layo · исправлено: {}", fixed_count)
    } else {
        "Layo · активен".to_string()
    };
    let tip: Vec<u16> = tip_str.encode_utf16().collect();
    let copy_len = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn add_tray_icon(hwnd: HWND, hicon: HICON, tooltip: &str) {
    let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
    nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = hicon;

    let tip: Vec<u16> = tooltip.encode_utf16().collect();
    let copy_len = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);

    Shell_NotifyIconW(NIM_ADD, &nid);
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
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

pub fn spawn_settings_window(fixed_count: u32) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .arg("--settings")
            .arg("--fixed-count")
            .arg(fixed_count.to_string())
            .spawn();
    }
}

/// Create a true 32-bit BGRA alpha-blended `HICON` from a 32×32 RGBA slice using `CreateDIBSection`.
unsafe fn create_dib_icon_32(rgba: &[u8]) -> HICON {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 32,
            biHeight: -32, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [core::mem::zeroed()],
    };

    let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
    let hbm_color = CreateDIBSection(
        core::ptr::null_mut(),
        &bmi,
        DIB_RGB_COLORS,
        &mut bits,
        core::ptr::null_mut(),
        0,
    );
    if hbm_color.is_null() || bits.is_null() {
        return core::ptr::null_mut();
    }

    let dst = core::slice::from_raw_parts_mut(bits as *mut u8, 32 * 32 * 4);
    for i in 0..(32 * 32) {
        let o = i * 4;
        // RGBA -> BGRA
        dst[o] = rgba[o + 2];
        dst[o + 1] = rgba[o + 1];
        dst[o + 2] = rgba[o];
        dst[o + 3] = rgba[o + 3];
    }

    let mask_zero = [0u8; 32 * 4];
    let hbm_mask = CreateBitmap(32, 32, 1, 1, mask_zero.as_ptr() as *const core::ffi::c_void);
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
    let tb_msg = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
    if tb_msg != 0 && msg == tb_msg {
        TRAY_READD_FN.with(|r| {
            if let Some(f) = r.borrow().as_ref() {
                f();
            }
        });
        return 0;
    }

    match msg {
        WM_TRAY_UPDATE => {
            let enabled = wparam != 0;
            let fixed_count = lparam as u32;
            TRAY_UPDATE_FN.with(|u| {
                if let Some(f) = u.borrow().as_ref() {
                    f(enabled, fixed_count);
                }
            });
            0
        }
        WM_TRAY_ICON => {
            let ev = lparam as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                let cnt = TRAY_STATE_FN
                    .with(|s| s.borrow().as_ref().map(|f| f().fixed_count))
                    .unwrap_or(0);
                spawn_settings_window(cnt);
            } else if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_OPEN_SETTINGS => {
                    let cnt = TRAY_STATE_FN
                        .with(|s| s.borrow().as_ref().map(|f| f().fixed_count))
                        .unwrap_or(0);
                    spawn_settings_window(cnt);
                }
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

fn resolved_lang(ui_lang: &str) -> &str {
    if ui_lang.eq_ignore_ascii_case("auto") || ui_lang.is_empty() {
        system_ui_lang()
    } else {
        ui_lang
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let st = TRAY_STATE_FN
        .with(|s| s.borrow().as_ref().map(|f| f()))
        .unwrap_or(TrayMenuState {
            enabled: true,
            mode: SwitchMode::AutoFix,
            autostart: false,
            ui_lang: "auto".into(),
            fixed_count: 0,
        });

    let lang = resolved_lang(&st.ui_lang);
    let (
        s_settings,
        s_active,
        s_paused,
        s_auto,
        s_notify,
        s_manual,
        s_config,
        s_autostart,
        s_exit,
    ) = match lang {
        "ru" => (
            "Открыть настройки...",
            "Layo активен",
            "Layo на паузе",
            "Режим: Автоисправление",
            "Режим: Только переключение",
            "Режим: Только по хоткею",
            "Открыть config.toml",
            "Автозапуск",
            "Выход",
        ),
        "uk" => (
            "Відкрити налаштування...",
            "Layo активний",
            "Layo на паузі",
            "Режим: Автовиправлення",
            "Режим: Тільки перемикання",
            "Режим: Тільки гаряча клавіша",
            "Відкрити config.toml",
            "Автозапуск",
            "Вихід",
        ),
        _ => (
            "Open Settings...",
            "Layo Active",
            "Layo Paused",
            "Mode: Auto-Fix",
            "Mode: Switch & Notify",
            "Mode: Manual Hotkey Only",
            "Edit config.toml",
            "Autostart",
            "Exit Layo",
        ),
    };

    let menu = CreatePopupMenu();
    let add_item = |id: usize, text: &str, checked: bool| {
        let wide: Vec<u16> = text.encode_utf16().chain(core::iter::once(0)).collect();
        let flags = MF_STRING | if checked { MF_CHECKED } else { 0 };
        AppendMenuW(menu, flags, id, wide.as_ptr());
    };

    add_item(CMD_OPEN_SETTINGS, s_settings, false);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(
        CMD_TOGGLE_ENABLED,
        if st.enabled { s_active } else { s_paused },
        st.enabled,
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_MODE_AUTO, s_auto, st.mode == SwitchMode::AutoFix);
    add_item(CMD_MODE_NOTIFY, s_notify, st.mode == SwitchMode::SwitchNotify);
    add_item(CMD_MODE_MANUAL, s_manual, st.mode == SwitchMode::ManualOnly);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_OPEN_CONFIG, s_config, false);
    add_item(CMD_TOGGLE_AUTOSTART, s_autostart, st.autostart);
    AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
    add_item(CMD_EXIT, s_exit, false);

    let mut pt: POINT = core::mem::zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, core::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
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
