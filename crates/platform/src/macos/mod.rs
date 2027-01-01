//! Real macOS native backend for Layo:
//! - Global event capture via `CGEventTapCreate` + `CFRunLoop`
//! - Dynamic layout introspection & switching via Carbon `TIS` + `UCKeyTranslate`
//! - Atomic Unicode replacement via `CGEventKeyboardSetUnicodeString` tagged with `LAYO_MAGIC`
//! - Native password protection (`IsSecureEventInputEnabled`), `Cmd+Z` Undo, LaunchAgent autostart

use crate::wav::synth_wav;
use layo_core::buffer::KeyStroke;
use layo_core::config::Config;
use layo_core::engine::{Engine, EngineAction, FeedbackKind, InputEvent};
use layo_core::keymap::{script_for_lang, LayoutId, LayoutMap, LayoutTable};
use layo_core::packs::registry_for_languages;
use layo_core::snippets::{expand_clipboard_placeholder, needs_clipboard_placeholder};
use std::ffi::c_void;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const LAYO_MAGIC: i64 = 0x4C41_594F;

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_SESSION_EVENT_TAP: u32 = 1;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;

const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const K_CG_EVENT_KEY_DOWN: u32 = 10;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
const K_CG_EVENT_SOURCE_USER_DATA: u32 = 42;

const FLAG_ALPHA_SHIFT: u64 = 0x0001_0000; // CapsLock
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_ALTERNATE: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;

static RELOAD_FLAG: AtomicBool = AtomicBool::new(false);

type CFRef = *const c_void;
type CGEventRef = *mut c_void;
type CGEventTapProxy = *mut c_void;
type CGEventTapCallBack =
    unsafe extern "C" fn(CGEventTapProxy, u32, CGEventRef, *mut c_void) -> CGEventRef;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISPropertyInputSourceCategory: CFRef;
    static kTISCategoryKeyboardInputSource: CFRef;
    static kTISPropertyInputSourceIsSelectCapable: CFRef;
    static kTISPropertyInputSourceLanguages: CFRef;
    static kTISPropertyUnicodeKeyLayoutData: CFRef;

    fn IsSecureEventInputEnabled() -> u8;
    fn TISCreateInputSourceList(properties: CFRef, include_all: u8) -> CFRef;
    fn TISCopyCurrentKeyboardInputSource() -> CFRef;
    fn TISSelectInputSource(source: CFRef) -> i32;
    fn TISGetInputSourceProperty(source: CFRef, property_key: CFRef) -> CFRef;
    fn UCKeyTranslate(
        key_layout_ptr: *const c_void,
        virtual_key_code: u16,
        key_action: u16,
        modifier_key_state: u32,
        keyboard_type: u32,
        key_translate_options: u32,
        dead_key_state: *mut u32,
        max_string_length: usize,
        actual_string_length: *mut usize,
        unicode_string: *mut u16,
    ) -> i32;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFRef;
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFRef) -> u8;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: u8);
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventCreateKeyboardEvent(source: CFRef, virtual_key: u16, key_down: u8) -> CGEventRef;
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, len: usize, unicode_string: *const u16);
    fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioServicesCreateSystemSoundID(in_file_url: CFRef, out_sound_id: *mut u32) -> i32;
    fn AudioServicesPlaySystemSound(in_sound_id: u32);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: CFRef;
    static kCFBooleanTrue: CFRef;

    fn CFRelease(cf: CFRef);
    fn CFRetain(cf: CFRef) -> CFRef;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CFRef,
        buffer: *const u8,
        buf_len: isize,
        is_directory: u8,
    ) -> CFRef;
    fn CFArrayGetCount(arr: CFRef) -> isize;
    fn CFArrayGetValueAtIndex(arr: CFRef, idx: isize) -> CFRef;
    fn CFDataGetBytePtr(data: CFRef) -> *const c_void;
    fn CFStringGetCString(
        the_string: CFRef,
        buffer: *mut std::ffi::c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFDictionaryCreate(
        allocator: CFRef,
        keys: *const CFRef,
        values: *const CFRef,
        num_values: isize,
        key_callbacks: CFRef,
        value_callbacks: CFRef,
    ) -> CFRef;
    fn CFMachPortCreateRunLoopSource(allocator: CFRef, port: *mut c_void, order: isize) -> CFRef;
    fn CFRunLoopGetCurrent() -> CFRef;
    fn CFRunLoopAddSource(rl: CFRef, source: CFRef, mode: CFRef);
    fn CFRunLoopRun();
}

extern "C" fn handle_sigusr1(_sig: libc::c_int) {
    RELOAD_FLAG.store(true, Ordering::Relaxed);
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn ensure_mac_sound_id(kind: FeedbackKind, name: &str) -> u32 {
    let path = std::env::temp_dir().join(name);
    let wav = synth_wav(kind);
    if std::fs::write(&path, &wav).is_err() {
        return 0;
    }
    let path_str = path.to_string_lossy();
    let bytes = path_str.as_bytes();
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(
            core::ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            0,
        );
        if url.is_null() {
            return 0;
        }
        let mut sid = 0u32;
        let status = AudioServicesCreateSystemSoundID(url, &mut sid);
        CFRelease(url);
        if status == 0 { sid } else { 0 }
    }
}

pub fn play_feedback(kind: FeedbackKind) {
    static SID_SWITCH: OnceLock<u32> = OnceLock::new();
    static SID_UNDO: OnceLock<u32> = OnceLock::new();
    static SID_FIX: OnceLock<u32> = OnceLock::new();
    let sid = match kind {
        FeedbackKind::LayoutSwitch => *SID_SWITCH.get_or_init(|| ensure_mac_sound_id(kind, "layo_snd_switch.wav")),
        FeedbackKind::Undo => *SID_UNDO.get_or_init(|| ensure_mac_sound_id(kind, "layo_snd_undo.wav")),
        FeedbackKind::Fix => *SID_FIX.get_or_init(|| ensure_mac_sound_id(kind, "layo_snd_fix.wav")),
    };
    if sid != 0 {
        unsafe {
            AudioServicesPlaySystemSound(sid);
        }
    }
}

pub fn play_test_sound() {
    play_feedback(FeedbackKind::LayoutSwitch);
}

fn read_mac_clipboard() -> Option<String> {
    let out = Command::new("pbpaste").output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// Map macOS ANSI virtual keycodes to normalized PS/2 Set-1 scancodes used by `layo-core`.
fn mac_vk_to_scancode(vk: u16) -> Option<u16> {
    let sc = match vk {
        0x00 => 0x1E, // A
        0x01 => 0x1F, // S
        0x02 => 0x20, // D
        0x03 => 0x21, // F
        0x04 => 0x23, // H
        0x05 => 0x22, // G
        0x06 => 0x2C, // Z
        0x07 => 0x2D, // X
        0x08 => 0x2E, // C
        0x09 => 0x2F, // V
        0x0B => 0x30, // B
        0x0C => 0x10, // Q
        0x0D => 0x11, // W
        0x0E => 0x12, // E
        0x0F => 0x13, // R
        0x10 => 0x15, // Y
        0x11 => 0x14, // T
        0x12 => 0x02, // 1
        0x13 => 0x03, // 2
        0x14 => 0x04, // 3
        0x15 => 0x05, // 4
        0x16 => 0x07, // 6
        0x17 => 0x06, // 5
        0x18 => 0x0D, // =
        0x19 => 0x0A, // 9
        0x1A => 0x08, // 7
        0x1B => 0x0C, // -
        0x1C => 0x09, // 8
        0x1D => 0x0B, // 0
        0x1E => 0x1B, // ]
        0x1F => 0x18, // O
        0x20 => 0x16, // U
        0x21 => 0x1A, // [
        0x22 => 0x17, // I
        0x23 => 0x19, // P
        0x25 => 0x26, // L
        0x26 => 0x24, // J
        0x27 => 0x28, // '
        0x28 => 0x25, // K
        0x29 => 0x27, // ;
        0x2A => 0x2B, // \ (RU \ / UK ґ)
        0x2B => 0x33, // ,
        0x2C => 0x35, // /
        0x2D => 0x31, // N
        0x2E => 0x32, // M
        0x2F => 0x34, // .
        0x32 => 0x29, // `
        0x0A => 0x56, // ISO extra key
        _ => return None,
    };
    Some(sc)
}

unsafe fn probe_uc_key(layout_ptr: *const c_void, mac_vk: u16, shift: bool) -> String {
    let mut dead_state: u32 = 0;
    let mut actual_len: usize = 0;
    let mut buf = [0u16; 8];
    let mods: u32 = if shift { 0x02 } else { 0 };
    let st = UCKeyTranslate(
        layout_ptr,
        mac_vk,
        0, // kUCKeyActionDown
        mods,
        40, // LMGetKbdType fallback ANSI
        1,  // kUCKeyTranslateNoDeadKeysBit
        &mut dead_state,
        buf.len(),
        &mut actual_len,
        buf.as_mut_ptr(),
    );
    if st == 0 && actual_len > 0 {
        String::from_utf16_lossy(&buf[..actual_len])
    } else {
        String::new()
    }
}

/// Dynamically enumerate all selectable macOS keyboard layouts using Carbon `TIS` + `UCKeyTranslate`.
pub fn query_installed_layouts() -> LayoutTable {
    let mut maps = Vec::new();
    unsafe {
        let keys = [
            kTISPropertyInputSourceCategory,
            kTISPropertyInputSourceIsSelectCapable,
        ];
        let vals = [kTISCategoryKeyboardInputSource, kCFBooleanTrue];
        let filter = CFDictionaryCreate(
            core::ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            2,
            core::ptr::null(),
            core::ptr::null(),
        );
        let list = TISCreateInputSourceList(filter, 0);
        if !filter.is_null() {
            CFRelease(filter);
        }
        if list.is_null() {
            return LayoutTable::default();
        }
        let count = CFArrayGetCount(list);
        for i in 0..count {
            let src = CFArrayGetValueAtIndex(list, i);
            if src.is_null() {
                continue;
            }
            let langs = TISGetInputSourceProperty(src, kTISPropertyInputSourceLanguages);
            let mut lang_code = String::from("en");
            if !langs.is_null() && CFArrayGetCount(langs) > 0 {
                let first = CFArrayGetValueAtIndex(langs, 0);
                let mut cbuf = [0 as std::ffi::c_char; 32];
                if CFStringGetCString(first, cbuf.as_mut_ptr(), cbuf.len() as isize, 0x0800_0100) != 0
                {
                    let raw = std::ffi::CStr::from_ptr(cbuf.as_ptr())
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    if let Some(p) = raw.split(&['-', '_'][..]).next() {
                        if !p.is_empty() {
                            lang_code = p.to_string();
                        }
                    }
                }
            }
            let data = TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData);
            if data.is_null() {
                continue;
            }
            let layout_ptr = CFDataGetBytePtr(data);
            if layout_ptr.is_null() {
                continue;
            }
            // Retain TISInputSourceRef pointer as LayoutId so TISSelectInputSource works directly!
            CFRetain(src);
            let id = src as usize as LayoutId;
            let (script, is_rtl) = script_for_lang(&lang_code);
            let mut lmap = LayoutMap::new(id, &lang_code, script, is_rtl);
            for mac_vk in 0u16..=0x32u16 {
                if let Some(sc) = mac_vk_to_scancode(mac_vk) {
                    let normal = probe_uc_key(layout_ptr, mac_vk, false);
                    let shifted = probe_uc_key(layout_ptr, mac_vk, true);
                    if !normal.is_empty() || !shifted.is_empty() {
                        lmap.set_key(sc, &normal, &shifted, "");
                    }
                }
            }
            maps.push(lmap);
        }
        CFRelease(list);
    }
    LayoutTable::new(maps)
}

unsafe fn current_tis_layout_id() -> LayoutId {
    let cur = TISCopyCurrentKeyboardInputSource();
    if cur.is_null() {
        return 0;
    }
    let id = cur as usize as LayoutId;
    CFRelease(cur);
    id
}

unsafe fn post_mac_key(vk: u16, unicode: Option<&[u16]>) {
    for &down in &[1u8, 0u8] {
        let ev = CGEventCreateKeyboardEvent(core::ptr::null(), vk, down);
        if ev.is_null() {
            continue;
        }
        // Clear inherited physical modifiers (`Cmd`/`Ctrl`/`Shift`) so Undo never sends `Cmd+Delete`!
        CGEventSetFlags(ev, 0);
        if let Some(chunk) = unicode {
            CGEventKeyboardSetUnicodeString(ev, chunk.len(), chunk.as_ptr());
        }
        CGEventSetIntegerValueField(ev, K_CG_EVENT_SOURCE_USER_DATA, LAYO_MAGIC);
        CGEventPost(K_CG_HID_EVENT_TAP, ev);
        CFRelease(ev as CFRef);
    }
}

unsafe fn send_mac_replacement(backspace_count: usize, text: &str, delimiter: Option<char>) {
    for _ in 0..backspace_count {
        post_mac_key(51, None); // kVK_Delete
    }

    let utf16: Vec<u16> = text.encode_utf16().collect();
    for chunk in utf16.chunks(16) {
        post_mac_key(0, Some(chunk));
    }

    if let Some(d) = delimiter {
        match d {
            '\r' | '\n' => post_mac_key(36, None), // kVK_Return
            '\t' => post_mac_key(48, None),        // kVK_Tab
            other => {
                let mut tmp = [0u16; 2];
                let slice = other.encode_utf16(&mut tmp);
                post_mac_key(0, Some(slice));
            }
        }
    }
}

struct MacTapState {
    engine: Engine<'static>,
    tap_port: *mut c_void,
}

unsafe extern "C" fn event_tap_callback(
    _proxy: CGEventTapProxy,
    ev_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if user_info.is_null() {
        return event;
    }
    let st = &mut *(user_info as *mut MacTapState);

    // Re-enable CGEventTap automatically if macOS disables it on timeout/sleep!
    if ev_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT || ev_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT {
        if !st.tap_port.is_null() {
            CGEventTapEnable(st.tap_port, 1);
        }
        return event;
    }

    if RELOAD_FLAG.swap(false, Ordering::Relaxed) {
        let cfg = Config::load_from_path(&Config::config_path());
        st.engine.reload_config(cfg);
        if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
            st.engine.rules.load_ignore_text(&ign);
        }
    }

    if ev_type == K_CG_EVENT_LEFT_MOUSE_DOWN || ev_type == K_CG_EVENT_RIGHT_MOUSE_DOWN {
        st.engine.process_event(InputEvent::MouseClicked);
        return event;
    }

    if ev_type != K_CG_EVENT_KEY_DOWN {
        return event;
    }

    if CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_USER_DATA) == LAYO_MAGIC {
        return event;
    }

    let vk = CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) as u16;
    let flags = CGEventGetFlags(event);
    let shift = (flags & FLAG_SHIFT) != 0;
    let caps = (flags & FLAG_ALPHA_SHIFT) != 0;
    let cmd = (flags & FLAG_COMMAND) != 0;
    let ctrl = (flags & FLAG_CONTROL) != 0;
    let alt = (flags & FLAG_ALTERNATE) != 0;
    let is_pw = IsSecureEventInputEnabled() != 0;
    let ts = now_ms();

    // Native macOS Undo: `Cmd+Z` (keycode 6) or `Esc` (keycode 53)
    if ((cmd && !alt && !ctrl && !shift && vk == 6) || (!cmd && !ctrl && !alt && vk == 53))
        && st.engine.has_pending_undo(ts)
    {
        if let EngineAction::UndoReplace {
            target_layout,
            backspace_count,
            restore_text,
            ..
        } = st.engine.process_event(InputEvent::UndoPressed { timestamp_ms: ts })
        {
            TISSelectInputSource(target_layout as usize as CFRef);
            send_mac_replacement(backspace_count, &restore_text, None);
            if st.engine.config.sound_enabled {
                play_feedback(FeedbackKind::Undo);
            }
            return core::ptr::null_mut();
        }
    }

    if cmd || ctrl {
        st.engine.process_event(InputEvent::ResetContext);
        return event;
    }

    let cur_layout = current_tis_layout_id();
    let action = match vk {
        51 => st.engine.process_event(InputEvent::Backspace),
        123 | 124 => st.engine.process_event(InputEvent::CursorNavigated),
        125 | 126 | 115 | 119 => st.engine.process_event(InputEvent::MouseClicked),
        49 | 36 | 48 => {
            let ch = match vk {
                36 => '\r',
                48 => '\t',
                _ => ' ',
            };
            st.engine.process_event(InputEvent::Delimiter {
                ch,
                current_layout: cur_layout,
                process_name: String::new(),
                is_password: is_pw,
                is_fullscreen_game: false,
                timestamp_ms: ts,
            })
        }
        other => {
            if let Some(sc) = mac_vk_to_scancode(other) {
                st.engine.process_event(InputEvent::KeyDown {
                    key: KeyStroke {
                        scancode: sc,
                        shift,
                        caps_lock: caps,
                        altgr: alt,
                        produced_len: 0,
                    },
                    current_layout: cur_layout,
                    process_name: String::new(),
                    is_password: is_pw,
                    is_fullscreen_game: false,
                    timestamp_ms: ts,
                })
            } else {
                EngineAction::None
            }
        }
    };

    match action {
        EngineAction::AutoReplace {
            target_layout,
            backspace_count,
            replacement,
            delimiter,
            feedback,
            ..
        } => {
            TISSelectInputSource(target_layout as usize as CFRef);
            let final_text = if needs_clipboard_placeholder(&replacement) {
                let clip = read_mac_clipboard();
                expand_clipboard_placeholder(&replacement, clip.as_deref())
            } else {
                replacement
            };
            send_mac_replacement(backspace_count, &final_text, delimiter);
            if st.engine.config.sound_enabled {
                play_feedback(feedback);
            }
            core::ptr::null_mut()
        }
        EngineAction::FixCapsLock {
            backspace_count,
            replacement,
            delimiter,
            ..
        } => {
            send_mac_replacement(backspace_count, &replacement, delimiter);
            if st.engine.config.sound_enabled {
                play_feedback(FeedbackKind::Fix);
            }
            core::ptr::null_mut()
        }
        EngineAction::SwitchOnly { target_layout, .. } => {
            TISSelectInputSource(target_layout as usize as CFRef);
            if st.engine.config.sound_enabled {
                play_feedback(FeedbackKind::LayoutSwitch);
            }
            event
        }
        EngineAction::SwallowKey => core::ptr::null_mut(),
        _ => event,
    }
}

pub fn run_daemon(_headless: bool) -> Result<(), String> {
    let trusted = unsafe {
        if AXIsProcessTrusted() != 0 {
            true
        } else {
            // Trigger native macOS system Accessibility permission prompt dialog!
            let keys = [kAXTrustedCheckOptionPrompt];
            let vals = [kCFBooleanTrue];
            let opts = CFDictionaryCreate(
                core::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                core::ptr::null(),
                core::ptr::null(),
            );
            let ok = AXIsProcessTrustedWithOptions(opts) != 0;
            if !opts.is_null() {
                CFRelease(opts);
            }
            ok
        }
    };
    if !trusted {
        return Err(
            "macOS Accessibility permission prompt opened: enable Layo in System Settings -> Privacy & Security -> Accessibility, then launch Layo again."
                .into(),
        );
    }

    let pid_path = pid_file_path();
    if let Some(parent) = pid_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&pid_path, std::process::id().to_string());

    unsafe {
        libc::signal(libc::SIGUSR1, handle_sigusr1 as usize);
    }

    let cfg_path = Config::config_path();
    if !cfg_path.exists() {
        let def = Config::default();
        let _ = def.save_to_path(&cfg_path);
        if def.start_with_os {
            let _ = set_autostart(true);
        }
    }
    let cfg = Config::load_from_path(&cfg_path);
    let layouts = query_installed_layouts();
    let codes: Vec<&str> = layouts.layouts.iter().map(|l| l.lang_code.as_str()).collect();
    let models = registry_for_languages(&codes);
    let mut engine = Engine::new(cfg, layouts, models);
    engine.set_tz_offset_secs(crate::local_tz_offset_secs());
    if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ign);
    }

    let state = Box::into_raw(Box::new(MacTapState {
        engine,
        tap_port: core::ptr::null_mut(),
    }));
    let mask = (1u64 << K_CG_EVENT_KEY_DOWN)
        | (1u64 << K_CG_EVENT_LEFT_MOUSE_DOWN)
        | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DOWN);

    unsafe {
        let tap = CGEventTapCreate(
            K_CG_SESSION_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_DEFAULT,
            mask,
            event_tap_callback,
            state as *mut c_void,
        );
        if tap.is_null() {
            let _ = Box::from_raw(state);
            return Err("Failed to create macOS CGEventTap (check Input Monitoring & Accessibility permissions).".into());
        }
        (*state).tap_port = tap;
        let src = CFMachPortCreateRunLoopSource(core::ptr::null(), tap, 0);
        let rl = CFRunLoopGetCurrent();
        CFRunLoopAddSource(rl, src, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, 1);
        CFRunLoopRun();
    }
    Ok(())
}

pub fn signal_config_reload() {
    if let Ok(pid_str) = std::fs::read_to_string(pid_file_path()) {
        if let Ok(pid) = pid_str.trim().parse::<libc::pid_t>() {
            unsafe {
                libc::kill(pid, libc::SIGUSR1);
            }
        }
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let plist_path = PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join("com.theducklet.layo.plist");

    if !enabled {
        let _ = std::fs::remove_file(plist_path);
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.theducklet.layo</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
</dict>
</plist>
"#
    );

    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(plist_path, plist).map_err(|e| e.to_string())
}

fn pid_file_path() -> PathBuf {
    Config::config_dir().join("layo.pid")
}
