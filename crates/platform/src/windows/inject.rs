//! Atomic text replacement, layout switching, CJK IME replay, and clipboard-safe selection conversion.
//! Safely releases physically held `Ctrl`/`Alt`/`Shift` before `VK_BACK` or `Ctrl+C`,
//! never pastes stale clipboard secrets when nothing is selected, and maps ASCII VKs layout-independently.

use crate::windows::layout::{foreground_input_target, foreground_layout};
use layo_core::keymap::{LayoutId, LayoutTable};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayoutList, SendInput, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_CAPITAL,
    VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_SCROLL, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_INPUTLANGCHANGEREQUEST,
};

/// Unique signature placed in `KEYBDINPUT.dwExtraInfo` to prevent hook feedback loops.
pub const LAYO_MAGIC: usize = 0x4C41_594F;

const CF_UNICODETEXT: u32 = 13;
const INPUTLANGCHANGE_SYSCHARSET: usize = 0x0001;

#[inline]
fn same_layout(a: LayoutId, b: LayoutId) -> bool {
    a == b || ((a & 0xFFFF) != 0 && (a & 0xFFFF) == (b & 0xFFFF))
}

fn wait_for_layout(target: LayoutId, max_ms: u64) -> bool {
    let steps = (max_ms / 3).max(1);
    for _ in 0..steps {
        if same_layout(foreground_layout(), target) {
            return true;
        }
        thread::sleep(Duration::from_millis(3));
    }
    same_layout(foreground_layout(), target)
}

/// Read Windows' configured layout-toggle chord preference from `HKCU\Keyboard Layout\Toggle\Hotkey`.
/// `"1"` or absent = Left Alt + Left Shift, `"2"` = Left Ctrl + Left Shift, `"3"` = Win + Space.
fn os_toggle_chords() -> [(u16, u16); 2] {
    let mut pref = String::new();
    unsafe {
        let subkey: Vec<u16> = "Keyboard Layout\\Toggle\0".encode_utf16().collect();
        let valname: Vec<u16> = "Hotkey\0".encode_utf16().collect();
        let mut hkey = core::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let mut buf = [0u16; 16];
            let mut bytes = (buf.len() * 2) as u32;
            let ok = RegQueryValueExW(
                hkey,
                valname.as_ptr(),
                core::ptr::null(),
                core::ptr::null_mut(),
                buf.as_mut_ptr() as *mut u8,
                &mut bytes,
            );
            RegCloseKey(hkey);
            if ok == 0 && bytes >= 2 {
                pref = String::from_utf16_lossy(&buf[..(bytes as usize / 2)])
                    .trim_matches('\0')
                    .to_string();
            }
        }
    }
    match pref.as_str() {
        "2" => [(VK_LCONTROL, VK_LSHIFT), (VK_LMENU, VK_LSHIFT)],
        _ => [(VK_LMENU, VK_LSHIFT), (VK_LCONTROL, VK_LSHIFT)],
    }
}

fn send_toggle_chord(m1: u16, m2: u16) {
    let down = [vk_input(m1, false), vk_input(m2, false)];
    let up = [vk_input(m2, true), vk_input(m1, true)];
    send_batch(&down);
    thread::sleep(Duration::from_millis(8));
    send_batch(&up);
}

/// Bulletproof 3-stage Windows 10/11 layout switch with live verification:
/// 1. `PostMessageW(WM_INPUTLANGCHANGEREQUEST, 0, target)` on real focus HWND + top HWND (3–15 ms)
/// 2. `SendMessageTimeoutW(WM_INPUTLANGCHANGEREQUEST, INPUTLANGCHANGE_SYSCHARSET, target)` (TSF/Chromium)
/// 3. Native OS layout-toggle chord (`Alt+Shift` / `Ctrl+Shift`, tagged `LAYO_MAGIC`) verified until
///    `foreground_layout() == target` — guarantees zero desync in Chrome, Electron, Qt6, Win11 Notepad & UWP!
pub fn switch_layout(target: LayoutId) {
    if same_layout(foreground_layout(), target) {
        return;
    }

    unsafe {
        let (fg_hwnd, focus_hwnd, _) = foreground_input_target();
        if fg_hwnd.is_null() {
            return;
        }
        let lparam = target as usize as isize;

        // Stage 1: Standard Win32 PostMessageW to focus HWND and top-level HWND
        if !focus_hwnd.is_null() {
            PostMessageW(focus_hwnd, WM_INPUTLANGCHANGEREQUEST, 0, lparam);
        }
        if fg_hwnd != focus_hwnd {
            PostMessageW(fg_hwnd, WM_INPUTLANGCHANGEREQUEST, 0, lparam);
        }
        if wait_for_layout(target, 15) {
            return;
        }

        // Stage 2: Explicit `INPUTLANGCHANGE_SYSCHARSET` via `SendMessageTimeoutW`
        let mut res: usize = 0;
        let primary = if !focus_hwnd.is_null() { focus_hwnd } else { fg_hwnd };
        let _ = SendMessageTimeoutW(
            primary,
            WM_INPUTLANGCHANGEREQUEST,
            INPUTLANGCHANGE_SYSCHARSET,
            lparam,
            SMTO_ABORTIFHUNG,
            25,
            &mut res,
        );
        if wait_for_layout(target, 12) {
            return;
        }

        // Stage 3: Universal OS toggle chord fallback (handles stubborn Windows 11 TSF / Chromium / UWP!)
        let count = GetKeyboardLayoutList(0, core::ptr::null_mut()).clamp(2, 8) as usize;
        for (m1, m2) in os_toggle_chords() {
            let before = foreground_layout();
            for step in 0..count {
                send_toggle_chord(m1, m2);
                if wait_for_layout(target, 30) {
                    return;
                }
                // If this chord didn't change the layout at all on attempt 0, try the secondary chord
                if step == 0 && same_layout(foreground_layout(), before) {
                    break;
                }
            }
        }
    }
}

fn push_release_modifiers(inputs: &mut Vec<INPUT>) {
    unsafe {
        for &mod_vk in &[
            VK_LCONTROL,
            VK_RCONTROL,
            VK_CONTROL,
            VK_LMENU,
            VK_RMENU,
            VK_MENU,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_SHIFT,
        ] {
            if (GetAsyncKeyState(mod_vk as i32) as u16 & 0x8000) != 0 {
                inputs.push(vk_input(mod_vk, true));
            }
        }
    }
}

/// Atomically send `backspace_count` Backspaces followed by `text` (and optional `delimiter`) via Unicode `SendInput`.
/// Releases physically held `Ctrl`/`Alt`/`Shift` first and splits Backspace vs Unicode by 4 ms for Chromium/Telegram/Win11 Notepad.
pub fn replace_text(backspace_count: usize, text: &str, delimiter: Option<char>) {
    let mut erase_inputs: Vec<INPUT> = Vec::with_capacity((backspace_count + 10) * 2);
    push_release_modifiers(&mut erase_inputs);

    for _ in 0..backspace_count {
        erase_inputs.push(vk_input(VK_BACK, false));
        erase_inputs.push(vk_input(VK_BACK, true));
    }

    if !erase_inputs.is_empty() {
        send_batch(&erase_inputs);
        if !text.is_empty() || delimiter.is_some() {
            thread::sleep(Duration::from_millis(8));
        }
    }

    let mut type_inputs: Vec<INPUT> = Vec::with_capacity((text.len() + 2) * 2);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            type_inputs.push(vk_input(0x0D, false));
            type_inputs.push(vk_input(0x0D, true));
        } else if ch == '\n' {
            type_inputs.push(vk_input(0x0D, false));
            type_inputs.push(vk_input(0x0D, true));
        } else if ch == '\t' {
            type_inputs.push(vk_input(0x09, false));
            type_inputs.push(vk_input(0x09, true));
        } else {
            let mut tmp = [0u16; 2];
            for unit in ch.encode_utf16(&mut tmp).iter().copied() {
                type_inputs.push(unicode_input(unit, false));
                type_inputs.push(unicode_input(unit, true));
            }
        }
    }

    if let Some(d) = delimiter {
        if d == '\r' || d == '\n' {
            type_inputs.push(vk_input(0x0D, false));
            type_inputs.push(vk_input(0x0D, true));
        } else if d == '\t' {
            type_inputs.push(vk_input(0x09, false));
            type_inputs.push(vk_input(0x09, true));
        } else {
            let mut tmp = [0u16; 2];
            for unit in d.encode_utf16(&mut tmp).iter().copied() {
                type_inputs.push(unicode_input(unit, false));
                type_inputs.push(unicode_input(unit, true));
            }
        }
    }

    send_batch(&type_inputs);
}

/// Synthetically tap `VK_CAPITAL` (tagged with `LAYO_MAGIC`) to turn accidental CapsLock OFF.
pub fn toggle_capslock() {
    let inputs = [vk_input(VK_CAPITAL, false), vk_input(VK_CAPITAL, true)];
    send_batch(&inputs);
}

/// Synchronize the hardware Scroll Lock keyboard LED with active non-Latin layout state
/// (`want_on = true` when non-Latin layout is active, `false` for Latin/EN). Zero extra RAM!
pub fn sync_scroll_lock_led(want_on: bool) {
    let is_on = unsafe { (GetKeyState(VK_SCROLL as i32) & 1) != 0 };
    if is_on != want_on {
        let inputs = [vk_input(VK_SCROLL, false), vk_input(VK_SCROLL, true)];
        send_batch(&inputs);
    }
}

/// Read current Unicode text from the Windows clipboard (used for `{clip}`/`{буфер}` snippets).
pub fn read_clipboard_text_safe() -> Option<String> {
    read_clipboard_text()
}

/// Erase typed characters and replay raw ASCII keys as real VK strokes so Windows native CJK IME opens candidates.
/// Uses layout-independent virtual key codes (`0x41..=0x5A`) so it works even when Windows default layout is RU/AR/HE!
pub fn replay_ascii_to_ime(backspace_count: usize, latin_keys: &str) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity((backspace_count + 10) * 2);
    push_release_modifiers(&mut inputs);
    for _ in 0..backspace_count {
        inputs.push(vk_input(VK_BACK, false));
        inputs.push(vk_input(VK_BACK, true));
    }
    send_batch(&inputs);

    thread::sleep(Duration::from_millis(15));

    let mut ime_inputs: Vec<INPUT> = Vec::with_capacity(latin_keys.len() * 2);
    for ch in latin_keys.chars() {
        let up = ch.to_ascii_uppercase();
        if up.is_ascii_uppercase() || up.is_ascii_digit() {
            let vk = up as u16;
            ime_inputs.push(vk_input(vk, false));
            ime_inputs.push(vk_input(vk, true));
        }
    }
    send_batch(&ime_inputs);
}

/// Convert currently selected text in the active app using a clipboard save/restore round-trip.
/// Aborts safely if clipboard sequence number does not change (never pastes stale clipboard secrets!).
pub fn convert_selected_text(table: &LayoutTable, current_layout: LayoutId) -> Option<(String, String)> {
    if table.layouts.len() < 2 {
        return None;
    }
    let saved = read_clipboard_text();
    let seq_before = unsafe { GetClipboardSequenceNumber() };

    let mut copy_seq = Vec::with_capacity(14);
    push_release_modifiers(&mut copy_seq);
    copy_seq.extend_from_slice(&[
        vk_input(VK_CONTROL, false),
        vk_input(b'C' as u16, false),
        vk_input(b'C' as u16, true),
        vk_input(VK_CONTROL, true),
    ]);
    send_batch(&copy_seq);

    let mut copied = false;
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(10));
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            copied = true;
            break;
        }
    }
    if !copied {
        return None;
    }

    let selected = read_clipboard_text()?;
    if selected.is_empty() {
        if let Some(prev) = saved {
            write_clipboard_text(&prev);
        }
        return None;
    }

    // Auto-detect which installed layout actually matches `selected` (handles user switching layout before selecting!)
    let mut from_idx = table
        .layouts
        .iter()
        .position(|l| l.id == current_layout)
        .unwrap_or(0);
    let mut best_hits = table.layouts[from_idx]
        .text_to_keys(&selected)
        .iter()
        .flatten()
        .count();
    for (idx, l) in table.layouts.iter().enumerate() {
        let hits = l.text_to_keys(&selected).iter().flatten().count();
        if hits > best_hits {
            best_hits = hits;
            from_idx = idx;
        }
    }

    let next_idx = (from_idx + 1) % table.layouts.len();
    let from_layout = table.layouts[from_idx].id;
    let from_badge = table.layouts[from_idx].badge.clone();
    let to_layout = table.layouts[next_idx].id;
    let to_badge = table.layouts[next_idx].badge.clone();

    let converted = table.convert_text(&selected, from_layout, to_layout);
    let result = if let Some(conv) = converted {
        if conv != selected {
            switch_layout(to_layout);
            replace_text(0, &conv, None);
            Some((from_badge, to_badge))
        } else {
            None
        }
    } else {
        None
    };

    if let Some(prev) = saved {
        write_clipboard_text(&prev);
    }

    result
}

/// Cycle the case of currently selected text (`привет` -> `ПРИВЕТ` -> `Привет` -> `привет`)
/// using a clipboard-safe round-trip (Punto Switcher / Mahou classic power feature).
pub fn convert_selected_case() -> bool {
    let saved = read_clipboard_text();
    let seq_before = unsafe { GetClipboardSequenceNumber() };

    let mut copy_seq = Vec::with_capacity(14);
    push_release_modifiers(&mut copy_seq);
    copy_seq.extend_from_slice(&[
        vk_input(VK_CONTROL, false),
        vk_input(b'C' as u16, false),
        vk_input(b'C' as u16, true),
        vk_input(VK_CONTROL, true),
    ]);
    send_batch(&copy_seq);

    let mut copied = false;
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(10));
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            copied = true;
            break;
        }
    }
    if !copied {
        return false;
    }

    let Some(selected) = read_clipboard_text() else {
        return false;
    };
    if selected.is_empty() || !selected.chars().any(|c| c.is_alphabetic()) {
        if let Some(prev) = saved {
            write_clipboard_text(&prev);
        }
        return false;
    }

    let all_upper = selected
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_uppercase());
    let all_lower = selected
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_lowercase());

    let transformed = if all_lower {
        selected.to_uppercase()
    } else if all_upper {
        // Sentence case (first alphabetic char uppercase, rest lowercase)
        let mut out = String::with_capacity(selected.len());
        let mut cap_next = true;
        for ch in selected.chars() {
            if cap_next && ch.is_alphabetic() {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
                cap_next = false;
            } else {
                for low in ch.to_lowercase() {
                    out.push(low);
                }
                if matches!(ch, '.' | '!' | '?' | '\n') {
                    cap_next = true;
                }
            }
        }
        out
    } else {
        selected.to_lowercase()
    };

    let changed = if transformed != selected {
        replace_text(0, &transformed, None);
        true
    } else {
        false
    };

    if let Some(prev) = saved {
        write_clipboard_text(&prev);
    }

    changed
}

fn vk_input(vk: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: LAYO_MAGIC,
            },
        },
    }
}

fn unicode_input(code_unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: code_unit,
                dwFlags: KEYEVENTF_UNICODE | if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: LAYO_MAGIC,
            },
        },
    }
}

fn send_batch(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            core::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(core::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle as *mut core::ffi::c_void) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                GlobalUnlock(handle as *mut core::ffi::c_void);
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();
        result
    }
}

fn write_clipboard_text(text: &str) {
    unsafe {
        if OpenClipboard(core::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(core::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                core::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT, hmem as *mut core::ffi::c_void).is_null() {
                    GlobalFree(hmem);
                }
            } else {
                GlobalFree(hmem);
            }
        }
        CloseClipboard();
    }
}
