//! Dynamic Windows keyboard layout introspection via `GetKeyboardLayoutList` + `ToUnicodeEx`.
//! Supports ISO scan code `0x56` and dead-key detection (`ToUnicodeEx == -1`).

use layo_core::keymap::{script_for_lang, LayoutId, LayoutMap, LayoutTable};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, MapVirtualKeyExW, ToUnicodeEx, HKL,
    MAPVK_VSC_TO_VK_EX, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowThreadProcessId, GUITHREADINFO,
};

/// Query all currently installed Windows keyboard layouts and build a complete `LayoutTable`.
pub fn query_installed_layouts() -> LayoutTable {
    unsafe {
        let count = GetKeyboardLayoutList(0, core::ptr::null_mut());
        if count <= 0 {
            return LayoutTable::default();
        }
        let mut hkls = vec![core::ptr::null_mut(); count as usize];
        let actual = GetKeyboardLayoutList(count, hkls.as_mut_ptr());
        hkls.truncate(actual.max(0) as usize);

        let mut maps = Vec::with_capacity(hkls.len());
        for hkl in hkls {
            let id = hkl as usize as LayoutId;
            let lang_id = (hkl as usize & 0xFFFF) as u16;
            let lang_code = langid_to_iso639(lang_id);
            let (script, is_rtl) = script_for_lang(lang_code);
            let mut lmap = LayoutMap::new(id, lang_code, script, is_rtl);

            // Probe all main alphanumeric + punctuation keys (0x02..=0x35) plus ISO key 0x56
            let scancodes = (0x02u16..=0x35u16).chain(core::iter::once(0x56u16));
            for sc in scancodes {
                let vk = MapVirtualKeyExW(sc as u32, MAPVK_VSC_TO_VK_EX, hkl);
                if vk == 0 {
                    continue;
                }
                let (normal, is_dead) = probe_key(vk, sc as u32, false, false, hkl);
                let (shifted, _) = probe_key(vk, sc as u32, true, false, hkl);
                let (altgr, _) = probe_key(vk, sc as u32, false, true, hkl);
                if !normal.is_empty() || !shifted.is_empty() || !altgr.is_empty() || is_dead {
                    lmap.set_key_ext(sc, &normal, &shifted, &altgr, is_dead);
                }
            }
            maps.push(lmap);
        }

        LayoutTable::new(maps)
    }
}

/// Probe a single physical key without disturbing Windows' internal dead-key state (`flags = 0x04`).
/// Returns `(output_string, is_dead_key)`.
unsafe fn probe_key(vk: u32, sc: u32, shift: bool, altgr: bool, hkl: HKL) -> (String, bool) {
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT as usize] = 0x80;
    }
    if altgr {
        state[VK_CONTROL as usize] = 0x80;
        state[VK_MENU as usize] = 0x80;
    }
    let mut buf = [0u16; 8];
    let len = ToUnicodeEx(vk, sc, state.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, 0x04, hkl);
    if len == -1 {
        return (String::new(), true);
    }
    if len > 0 {
        let s = String::from_utf16_lossy(&buf[..len as usize]);
        if s.chars().all(|c| !c.is_control()) {
            return (s, false);
        }
    }
    (String::new(), false)
}

/// Resolve `(top_hwnd, input_hwnd, input_thread_id)` for the active foreground window,
/// properly diving into `GUITHREADINFO.hwndFocus` and UWP `ApplicationFrameWindow` -> `CoreWindow`!
pub fn foreground_input_target() -> (HWND, HWND, u32) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return (core::ptr::null_mut(), core::ptr::null_mut(), 0);
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let mut gti: GUITHREADINFO = core::mem::zeroed();
        gti.cbSize = core::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndFocus.is_null() {
            let mut fpid = 0u32;
            let ftid = GetWindowThreadProcessId(gti.hwndFocus, &mut fpid);
            if ftid != 0 {
                return (hwnd, gti.hwndFocus, ftid);
            }
        }

        // UWP apps (`ApplicationFrameWindow`) host their real input thread inside a child `Windows.UI.Core.CoreWindow`
        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
        if clen > 0 {
            let cname = String::from_utf16_lossy(&cls[..clen as usize]);
            if cname == "ApplicationFrameWindow" {
                struct CoreSearch {
                    found_hwnd: HWND,
                    found_tid: u32,
                    frame_pid: u32,
                }
                unsafe extern "system" fn find_core_cb(child: HWND, lp: LPARAM) -> i32 {
                    let st = &mut *(lp as *mut CoreSearch);
                    let mut cpid = 0u32;
                    let ctid = GetWindowThreadProcessId(child, &mut cpid);
                    if cpid != 0 && cpid != st.frame_pid && ctid != 0 {
                        st.found_hwnd = child;
                        st.found_tid = ctid;
                        return 0;
                    }
                    1
                }
                let mut search = CoreSearch {
                    found_hwnd: core::ptr::null_mut(),
                    found_tid: 0,
                    frame_pid: pid,
                };
                EnumChildWindows(hwnd, Some(find_core_cb), &mut search as *mut _ as LPARAM);
                if !search.found_hwnd.is_null() && search.found_tid != 0 {
                    return (hwnd, search.found_hwnd, search.found_tid);
                }
            }
        }

        (hwnd, hwnd, tid)
    }
}

/// Query the active keyboard layout (`HKL`) of the foreground window's real input thread.
pub fn foreground_layout() -> LayoutId {
    unsafe {
        let (_, _, target_tid) = foreground_input_target();
        GetKeyboardLayout(target_tid) as usize as LayoutId
    }
}

/// Map Windows Primary Language ID (`LANGID & 0x3FF`) to ISO 639-1 two-letter code.
pub fn langid_to_iso639(lang_id: u16) -> &'static str {
    match lang_id & 0x03FF {
        0x01 => "ar",
        0x02 => "bg",
        0x04 => "zh",
        0x05 => "cs",
        0x06 => "da",
        0x07 => "de",
        0x08 => "el",
        0x09 => "en",
        0x0A => "es",
        0x0B => "fi",
        0x0C => "fr",
        0x0D => "he",
        0x0E => "hu",
        0x10 => "it",
        0x11 => "ja",
        0x12 => "ko",
        0x13 => "nl",
        0x14 => "no",
        0x15 => "pl",
        0x16 => "pt",
        0x18 => "ro",
        0x19 => "ru",
        0x1A => "sr",
        0x1B => "sk",
        0x1D => "sv",
        0x1E => "th",
        0x1F => "tr",
        0x22 => "uk",
        0x23 => "be",
        0x29 => "fa",
        0x2A => "vi",
        0x2B => "hy",
        0x37 => "ka",
        0x3F => "kk",
        _ => "en",
    }
}
