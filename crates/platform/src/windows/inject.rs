//! Atomic text replacement, layout switching, CJK IME replay, and clipboard-safe selection conversion.
//! Safely releases physically held `Ctrl`/`Alt` before `VK_BACK` (prevents `Ctrl+Backspace` word wipe on Undo!).

use layo_core::keymap::{LayoutId, LayoutTable};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, VkKeyScanW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_LCONTROL, VK_LMENU,
    VK_MENU, VK_RCONTROL, VK_RMENU,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, GUITHREADINFO,
    WM_INPUTLANGCHANGEREQUEST,
};

/// Unique signature placed in `KEYBDINPUT.dwExtraInfo` to prevent hook feedback loops.
pub const LAYO_MAGIC: usize = 0x4C41_594F;

const CF_UNICODETEXT: u32 = 13;

/// Switch the OS keyboard layout of the active foreground window to `target`.
pub fn switch_layout(target: LayoutId) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return;
        }
        let lparam = target as usize as isize;
        PostMessageW(hwnd, WM_INPUTLANGCHANGEREQUEST, 0, lparam);

        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let mut gti: GUITHREADINFO = core::mem::zeroed();
        gti.cbSize = core::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndFocus.is_null() && gti.hwndFocus != hwnd {
            PostMessageW(gti.hwndFocus, WM_INPUTLANGCHANGEREQUEST, 0, lparam);
        }
    }
}

/// Atomically send `backspace_count` Backspaces followed by `text` (and optional `delimiter`) via Unicode `SendInput`.
/// Releases physically held `Ctrl`/`Alt` first so `Ctrl+Z` Undo never turns `VK_BACK` into `Ctrl+Backspace`,
/// and splits Backspace vs Unicode into two batches with a 4 ms pause so Chromium/Telegram/Win11 Notepad never drop chars!
pub fn replace_text(backspace_count: usize, text: &str, delimiter: Option<char>) {
    let mut erase_inputs: Vec<INPUT> = Vec::with_capacity((backspace_count + 6) * 2);

    // Release Ctrl/Alt modifiers if currently held (crucial when triggered by `Ctrl+Z` Undo!)
    unsafe {
        for &mod_vk in &[VK_LCONTROL, VK_RCONTROL, VK_CONTROL, VK_LMENU, VK_RMENU, VK_MENU] {
            if (GetAsyncKeyState(mod_vk as i32) as u16 & 0x8000) != 0 {
                erase_inputs.push(vk_input(mod_vk, true));
            }
        }
    }

    for _ in 0..backspace_count {
        erase_inputs.push(vk_input(VK_BACK, false));
        erase_inputs.push(vk_input(VK_BACK, true));
    }

    if !erase_inputs.is_empty() {
        send_batch(&erase_inputs);
        if !text.is_empty() || delimiter.is_some() {
            thread::sleep(Duration::from_millis(4));
        }
    }

    let mut type_inputs: Vec<INPUT> = Vec::with_capacity((text.len() + 2) * 2);
    for unit in text.encode_utf16() {
        type_inputs.push(unicode_input(unit, false));
        type_inputs.push(unicode_input(unit, true));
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

/// Erase typed characters and replay raw ASCII keys as real VK strokes so Windows native CJK IME opens candidates.
pub fn replay_ascii_to_ime(backspace_count: usize, latin_keys: &str) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity((backspace_count + latin_keys.len()) * 2);
    for _ in 0..backspace_count {
        inputs.push(vk_input(VK_BACK, false));
        inputs.push(vk_input(VK_BACK, true));
    }
    send_batch(&inputs);

    thread::sleep(Duration::from_millis(15));

    let mut ime_inputs: Vec<INPUT> = Vec::with_capacity(latin_keys.len() * 2);
    for ch in latin_keys.chars() {
        let vk_res = unsafe { VkKeyScanW(ch as u16) };
        if vk_res != -1 {
            let vk = (vk_res & 0xFF) as u16;
            ime_inputs.push(vk_input(vk, false));
            ime_inputs.push(vk_input(vk, true));
        }
    }
    send_batch(&ime_inputs);
}

/// Convert currently selected text in the active app using a clipboard save/restore round-trip.
pub fn convert_selected_text(table: &LayoutTable, current_layout: LayoutId) -> Option<(String, String)> {
    if table.layouts.len() < 2 {
        return None;
    }
    let saved = read_clipboard_text();
    let seq_before = unsafe { GetClipboardSequenceNumber() };

    let copy_seq = [
        vk_input(VK_CONTROL, false),
        vk_input(b'C' as u16, false),
        vk_input(b'C' as u16, true),
        vk_input(VK_CONTROL, true),
    ];
    send_batch(&copy_seq);

    for _ in 0..9 {
        thread::sleep(Duration::from_millis(10));
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            break;
        }
    }

    let selected = read_clipboard_text()?;
    if selected.is_empty() {
        if let Some(prev) = saved {
            write_clipboard_text(&prev);
        }
        return None;
    }

    let cur_idx = table
        .layouts
        .iter()
        .position(|l| l.id == current_layout)
        .unwrap_or(0);
    let next_idx = (cur_idx + 1) % table.layouts.len();
    let from_badge = table.layouts[cur_idx].badge.clone();
    let to_layout = table.layouts[next_idx].id;
    let to_badge = table.layouts[next_idx].badge.clone();

    if let Some(converted) = table.convert_text(&selected, current_layout, to_layout) {
        switch_layout(to_layout);
        replace_text(0, &converted, None);
    }

    if let Some(prev) = saved {
        write_clipboard_text(&prev);
    }

    Some((from_badge, to_badge))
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
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                core::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT, hmem as *mut core::ffi::c_void);
            }
        }
        CloseClipboard();
    }
}
