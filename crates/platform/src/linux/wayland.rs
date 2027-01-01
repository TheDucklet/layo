//! Linux Wayland backend for Layo (`evdev` + `/dev/uinput` + automatic `pkexec` GUI permission prompt).
//! Works across GNOME Wayland, KDE Plasma Wayland, Hyprland, Sway, and wlroots compositors
//! without X11/XWayland limitations!

use crate::linux::{build_standard_map, now_ms, play_feedback, read_linux_clipboard, set_autostart, RELOAD_FLAG};
use layo_core::buffer::KeyStroke;
use layo_core::config::Config;
use layo_core::engine::{Engine, EngineAction, FeedbackKind, InputEvent};
use layo_core::keymap::{LayoutId, LayoutMap, LayoutTable};
use layo_core::packs::registry_for_languages;
use layo_core::snippets::{expand_clipboard_placeholder, needs_clipboard_placeholder};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::io::{AsRawFd, RawFd};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const SYN_REPORT: u16 = 0x00;

const KEY_BACKSPACE: u16 = 14;
const KEY_TAB: u16 = 15;
const KEY_ENTER: u16 = 28;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_Z: u16 = 44;
const KEY_RIGHTSHIFT: u16 = 54;
const KEY_LEFTALT: u16 = 56;
const KEY_SPACE: u16 = 57;
const KEY_CAPSLOCK: u16 = 58;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_RIGHTALT: u16 = 100;
const KEY_HOME: u16 = 102;
const KEY_UP: u16 = 103;
const KEY_PAGEUP: u16 = 104;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_END: u16 = 107;
const KEY_DOWN: u16 = 108;
const KEY_PAGEDOWN: u16 = 109;
const KEY_DELETE: u16 = 111;
const KEY_PAUSE: u16 = 119;
const KEY_LEFTMETA: u16 = 125;

// Linux ioctl request numbers for evdev & uinput on x86_64/aarch64
const EVIOCGNAME_128: libc::c_ulong = 0x8080_4506;
const EVIOCGBIT_KEY_96: libc::c_ulong = 0x8060_4521;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawInputEvent {
    tv_sec: libc::c_long,
    tv_usec: libc::c_long,
    ev_type: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
struct UinputUserDev {
    name: [u8; 80],
    id_bustype: u16,
    id_vendor: u16,
    id_product: u16,
    id_version: u16,
    ff_effects_max: u32,
    absmax: [i32; 64],
    absmin: [i32; 64],
    absfuzz: [i32; 64],
    absflat: [i32; 64],
}

struct VirtualKeyboard {
    file: File,
}

impl VirtualKeyboard {
    fn create() -> Result<Self, String> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/uinput")
            .map_err(|e| format!("Cannot open /dev/uinput: {}", e))?;

        let fd = file.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT as _, EV_KEY as libc::c_int) < 0 {
                return Err("UI_SET_EVBIT(EV_KEY) failed".into());
            }
            if libc::ioctl(fd, UI_SET_EVBIT as _, EV_SYN as libc::c_int) < 0 {
                return Err("UI_SET_EVBIT(EV_SYN) failed".into());
            }
            for code in 1..=126 {
                let _ = libc::ioctl(fd, UI_SET_KEYBIT as _, code as libc::c_int);
            }
        }

        let mut dev = UinputUserDev {
            name: [0u8; 80],
            id_bustype: 0x03, // BUS_USB
            id_vendor: 0x1209,
            id_product: 0x4C59,
            id_version: 1,
            ff_effects_max: 0,
            absmax: [0; 64],
            absmin: [0; 64],
            absfuzz: [0; 64],
            absflat: [0; 64],
        };
        let label = b"Layo Virtual Keyboard";
        dev.name[..label.len()].copy_from_slice(label);

        let raw_bytes = unsafe {
            core::slice::from_raw_parts(
                (&dev as *const UinputUserDev) as *const u8,
                core::mem::size_of::<UinputUserDev>(),
            )
        };
        file.write_all(raw_bytes)
            .map_err(|e| format!("uinput write failed: {}", e))?;

        unsafe {
            if libc::ioctl(fd, UI_DEV_CREATE as _) < 0 {
                return Err("UI_DEV_CREATE failed".into());
            }
        }
        thread::sleep(Duration::from_millis(80));
        Ok(Self { file })
    }

    fn emit(&mut self, ev_type: u16, code: u16, value: i32) {
        let ev = RawInputEvent {
            tv_sec: 0,
            tv_usec: 0,
            ev_type,
            code,
            value,
        };
        let bytes = unsafe {
            core::slice::from_raw_parts(
                (&ev as *const RawInputEvent) as *const u8,
                core::mem::size_of::<RawInputEvent>(),
            )
        };
        let _ = self.file.write_all(bytes);
    }

    fn sync(&mut self) {
        self.emit(EV_SYN, SYN_REPORT, 0);
    }

    fn tap_key(&mut self, code: u16) {
        self.emit(EV_KEY, code, 1);
        self.sync();
        self.emit(EV_KEY, code, 0);
        self.sync();
    }

    fn tap_combo(&mut self, modifier: u16, key: u16) {
        self.emit(EV_KEY, modifier, 1);
        self.sync();
        self.emit(EV_KEY, key, 1);
        self.sync();
        self.emit(EV_KEY, key, 0);
        self.sync();
        self.emit(EV_KEY, modifier, 0);
        self.sync();
    }

    fn release_modifiers(&mut self) {
        for &m in &[
            KEY_LEFTCTRL,
            KEY_RIGHTCTRL,
            KEY_LEFTSHIFT,
            KEY_RIGHTSHIFT,
            KEY_LEFTALT,
            KEY_RIGHTALT,
        ] {
            self.emit(EV_KEY, m, 0);
        }
        self.sync();
    }

    fn send_replacement(&mut self, bs_count: usize, target_map: &LayoutMap, text: &str, delim: Option<char>) {
        self.release_modifiers();
        for _ in 0..bs_count {
            self.tap_key(KEY_BACKSPACE);
        }
        thread::sleep(Duration::from_millis(6));

        for opt_k in target_map.text_to_keys(text) {
            if let Some(ks) = opt_k {
                if ks.shift {
                    self.emit(EV_KEY, KEY_LEFTSHIFT, 1);
                    self.sync();
                }
                self.tap_key(ks.scancode);
                if ks.shift {
                    self.emit(EV_KEY, KEY_LEFTSHIFT, 0);
                    self.sync();
                }
            }
        }

        if let Some(d) = delim {
            match d {
                ' ' => self.tap_key(KEY_SPACE),
                '\r' | '\n' => self.tap_key(KEY_ENTER),
                '\t' => self.tap_key(KEY_TAB),
                punct => {
                    if let Some(Some(ks)) = target_map.text_to_keys(&punct.to_string()).into_iter().next() {
                        if ks.shift {
                            self.emit(EV_KEY, KEY_LEFTSHIFT, 1);
                            self.sync();
                        }
                        self.tap_key(ks.scancode);
                        if ks.shift {
                            self.emit(EV_KEY, KEY_LEFTSHIFT, 0);
                            self.sync();
                        }
                    }
                }
            }
        }
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY as _);
        }
    }
}

/// Automatically request native Polkit (`pkexec`) GUI permission on Wayland if the current
/// user lacks read/write access to `/dev/uinput` or `/dev/input/event*`.
fn ensure_wayland_input_permissions() -> Result<(), String> {
    let can_uinput = OpenOptions::new().read(true).write(true).open("/dev/uinput").is_ok();
    let has_kbd = !discover_keyboard_devices().is_empty();
    if can_uinput && has_kbd {
        return Ok(());
    }

    let user = std::env::var("USER").unwrap_or_default();
    let user_safe = !user.is_empty()
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !user_safe {
        return Err(
            "Wayland input access required: add your user to the `input` group and allow /dev/uinput."
                .into(),
        );
    }

    let setup_script = format!(
        "modprobe uinput 2>/dev/null || true; \
         printf 'KERNEL==\"uinput\", MODE=\"0660\", GROUP=\"input\", OPTIONS+=\"static_node=uinput\"\\n\
         SUBSYSTEM==\"input\", KERNEL==\"event*\", GROUP=\"input\", MODE=\"0660\"\\n' > /etc/udev/rules.d/99-layo.rules; \
         usermod -aG input {u} 2>/dev/null || true; \
         udevadm control --reload-rules 2>/dev/null || true; \
         udevadm trigger 2>/dev/null || true; \
         if command -v setfacl >/dev/null 2>&1; then \
           setfacl -m u:{u}:rw /dev/uinput /dev/input/event* 2>/dev/null || true; \
         else \
           chgrp input /dev/uinput /dev/input/event* 2>/dev/null || true; \
           chmod g+rw /dev/uinput /dev/input/event* 2>/dev/null || true; \
         fi",
        u = user
    );

    let status = Command::new("pkexec")
        .args(["sh", "-c", &setup_script])
        .status();

    match status {
        Ok(st) if st.success() => {
            thread::sleep(Duration::from_millis(120));
            let ok_now = OpenOptions::new().read(true).write(true).open("/dev/uinput").is_ok()
                && !discover_keyboard_devices().is_empty();
            if ok_now {
                Ok(())
            } else {
                Err(
                    "Permissions were configured via Polkit (`input` group + udev rule). \
                     Please log out and back in once to activate Wayland input access."
                        .into(),
                )
            }
        }
        _ => Err(
            "Wayland permission prompt was cancelled or `pkexec` is unavailable. \
             Grant access to `/dev/input/event*` and `/dev/uinput` (group `input`) to run Layo on Wayland."
                .into(),
        ),
    }
}

fn discover_keyboard_devices() -> Vec<File> {
    let mut devices = Vec::new();
    for idx in 0..64 {
        let path = format!("/dev/input/event{}", idx);
        let Ok(file) = OpenOptions::new().read(true).open(&path) else {
            continue;
        };
        let fd = file.as_raw_fd();

        // Skip our own virtual keyboard to prevent event echo loops!
        let mut name_buf = [0u8; 128];
        let name_len = unsafe { libc::ioctl(fd, EVIOCGNAME_128 as _, name_buf.as_mut_ptr()) };
        if name_len > 0 {
            let name = String::from_utf8_lossy(&name_buf[..(name_len as usize).min(128)]);
            if name.contains("Layo Virtual Keyboard") {
                continue;
            }
        }

        // Check EV_KEY bitmask for KEY_Q (16) and KEY_ENTER (28) to identify real keyboards
        let mut key_bits = [0u8; 96];
        let ok = unsafe { libc::ioctl(fd, EVIOCGBIT_KEY_96 as _, key_bits.as_mut_ptr()) };
        if ok < 0 {
            continue;
        }
        let has_q = (key_bits[16 / 8] & (1 << (16 % 8))) != 0;
        let has_enter = (key_bits[28 / 8] & (1 << (28 % 8))) != 0;
        if has_q && has_enter {
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
            devices.push(file);
        }
    }
    devices
}

/// Detect Wayland keyboard layouts from GNOME `gsettings`, `localectl`, or locale fallback.
pub fn query_wayland_layouts() -> LayoutTable {
    let mut codes: Vec<String> = Vec::new();

    // 1. GNOME Wayland `gsettings`
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for part in text.split('\'') {
                let trimmed = part.trim();
                if matches!(
                    trimmed,
                    "us" | "gb" | "ru" | "ua" | "de" | "fr" | "es" | "it" | "pl" | "ar" | "il" | "kr"
                ) {
                    let norm = match trimmed {
                        "us" | "gb" => "en",
                        "ua" => "uk",
                        "il" => "he",
                        "kr" => "ko",
                        other => other,
                    };
                    if !codes.iter().any(|c| c == norm) {
                        codes.push(norm.to_string());
                    }
                }
            }
        }
    }

    // 2. Fallback: `localectl status`
    if codes.is_empty() {
        if let Ok(out) = Command::new("localectl").arg("status").output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if let Some(rest) = line.trim().strip_prefix("X11 Layout:") {
                        for tok in rest.split(',') {
                            let norm = match tok.trim() {
                                "us" | "gb" => "en",
                                "ua" => "uk",
                                "il" => "he",
                                "kr" => "ko",
                                other if !other.is_empty() => other,
                                _ => continue,
                            };
                            if !codes.iter().any(|c| c == norm) {
                                codes.push(norm.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    if codes.is_empty() {
        codes.push("en".into());
        codes.push("ru".into());
    } else if codes.len() == 1 && codes[0] == "en" {
        codes.push("ru".into());
    }

    let maps = codes
        .iter()
        .enumerate()
        .map(|(i, code)| build_standard_map(i as LayoutId, code))
        .collect();
    LayoutTable::new(maps)
}

fn switch_wayland_layout(
    vkbd: &mut VirtualKeyboard,
    current_group: &mut LayoutId,
    target: LayoutId,
    layout_count: usize,
) {
    if *current_group == target || layout_count < 2 {
        return;
    }

    // Native compositor IPC where supported (Hyprland, Sway, KDE Plasma)
    let mut switched = false;
    if std::env::var("HYPRLAND_INSTANCE_SIGNATURE").is_ok() {
        if let Ok(st) = Command::new("hyprctl")
            .args(["switchxkblayout", "all", &target.to_string()])
            .status()
        {
            switched = st.success();
        }
    } else if std::env::var("SWAYSOCK").is_ok() {
        if let Ok(st) = Command::new("swaymsg")
            .args(["input", "type:keyboard", "xkb_switch_layout", &target.to_string()])
            .status()
        {
            switched = st.success();
        }
    } else if std::env::var("KDE_FULL_SESSION").is_ok() {
        if let Ok(st) = Command::new("qdbus")
            .args(["org.kde.keyboard", "/Layouts", "setLayout", &target.to_string()])
            .status()
        {
            switched = st.success();
        }
    }

    // Universal Wayland fallback (GNOME & other compositors): Super+Space cycles layout cleanly
    if !switched {
        let steps = ((target as usize + layout_count) - (*current_group as usize % layout_count))
            % layout_count;
        for _ in 0..steps.max(1) {
            vkbd.tap_combo(KEY_LEFTMETA, KEY_SPACE);
            thread::sleep(Duration::from_millis(18));
        }
    }

    *current_group = target;
    thread::sleep(Duration::from_millis(20));
}

/// Run the native Linux Wayland daemon (`evdev` + `uinput` + automatic `pkexec` permission request).
pub fn run_wayland_daemon() -> Result<(), String> {
    ensure_wayland_input_permissions()?;

    let mut devices = discover_keyboard_devices();
    if devices.is_empty() {
        return Err("No readable keyboard devices found under /dev/input/event*.".into());
    }

    let mut vkbd = VirtualKeyboard::create()?;

    let cfg_path = Config::config_path();
    if !cfg_path.exists() {
        let def = Config::default();
        let _ = def.save_to_path(&cfg_path);
        if def.start_with_os {
            let _ = set_autostart(true);
        }
    }
    let cfg = Config::load_from_path(&cfg_path);
    let layouts = query_wayland_layouts();
    let layout_count = layouts.layouts.len();
    let codes: Vec<&str> = layouts.layouts.iter().map(|l| l.lang_code.as_str()).collect();
    let models = registry_for_languages(&codes);
    let mut engine = Engine::new(cfg, layouts, models);
    engine.set_tz_offset_secs(crate::local_tz_offset_secs());
    if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ign);
    }

    let mut current_group: LayoutId = 0;
    let mut shift_l = false;
    let mut shift_r = false;
    let mut ctrl_l = false;
    let mut ctrl_r = false;
    let mut alt_l = false;
    let mut alt_r = false;
    let mut meta_l = false;
    let mut caps_on = false;
    let mut ignore_until_ms: u64 = 0;

    let mut poll_fds: Vec<libc::pollfd> = devices
        .iter()
        .map(|f| libc::pollfd {
            fd: f.as_raw_fd() as RawFd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();

    let ev_size = core::mem::size_of::<RawInputEvent>();
    let mut raw_buf = [0u8; 64];

    loop {
        if RELOAD_FLAG.swap(false, Ordering::Relaxed) {
            let new_cfg = Config::load_from_path(&Config::config_path());
            engine.reload_config(new_cfg);
            if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
                engine.rules.load_ignore_text(&ign);
            }
        }

        let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), poll_fds.len() as libc::nfds_t, 500) };
        if ready <= 0 {
            continue;
        }

        for idx in 0..devices.len() {
            if (poll_fds[idx].revents & libc::POLLIN) == 0 {
                continue;
            }
            while let Ok(n) = devices[idx].read(&mut raw_buf[..ev_size]) {
                if n < ev_size {
                    break;
                }
                let ev: RawInputEvent =
                    unsafe { core::ptr::read_unaligned(raw_buf.as_ptr() as *const RawInputEvent) };
                if ev.ev_type != EV_KEY {
                    continue;
                }

                let pressed = ev.value == 1 || ev.value == 2;
                let released = ev.value == 0;

                match ev.code {
                    KEY_LEFTSHIFT => {
                        shift_l = pressed;
                        continue;
                    }
                    KEY_RIGHTSHIFT => {
                        shift_r = pressed;
                        continue;
                    }
                    KEY_LEFTCTRL => {
                        ctrl_l = pressed;
                        continue;
                    }
                    KEY_RIGHTCTRL => {
                        ctrl_r = pressed;
                        continue;
                    }
                    KEY_LEFTALT => {
                        alt_l = pressed;
                        continue;
                    }
                    KEY_RIGHTALT => {
                        alt_r = pressed;
                        continue;
                    }
                    KEY_LEFTMETA => {
                        meta_l = pressed;
                        continue;
                    }
                    KEY_CAPSLOCK if ev.value == 1 => {
                        caps_on = !caps_on;
                        continue;
                    }
                    _ => {}
                }

                if released || ev.value != 1 {
                    continue;
                }

                let ts = now_ms();
                if ts < ignore_until_ms {
                    continue;
                }

                let shift = shift_l || shift_r;
                let ctrl = ctrl_l || ctrl_r;
                let alt = alt_l;
                let altgr = alt_r;

                // Track manual Super+Space layout toggle so `current_group` stays synced!
                if meta_l && ev.code == KEY_SPACE && layout_count >= 2 {
                    current_group = ((current_group as usize + 1) % layout_count) as LayoutId;
                    engine.process_event(InputEvent::ResetContext);
                    continue;
                }

                // Ctrl+Z Undo
                if ctrl && !alt && !shift && ev.code == KEY_Z && engine.has_pending_undo(ts) {
                    if let EngineAction::UndoReplace {
                        target_layout,
                        backspace_count,
                        restore_text,
                        ..
                    } = engine.process_event(InputEvent::UndoPressed { timestamp_ms: ts })
                    {
                        if let Some(tmap) = engine.layouts.by_id(target_layout).cloned() {
                            ignore_until_ms = now_ms() + 180;
                            switch_wayland_layout(&mut vkbd, &mut current_group, target_layout, layout_count);
                            vkbd.send_replacement(backspace_count, &tmap, &restore_text, None);
                            if engine.config.sound_enabled {
                                play_feedback(FeedbackKind::Undo);
                            }
                        }
                        continue;
                    }
                }

                // Shift+Pause -> Convert Last Line
                if shift && !ctrl && !alt && ev.code == KEY_PAUSE {
                    if let EngineAction::AutoReplace {
                        target_layout,
                        backspace_count,
                        replacement,
                        delimiter,
                        ..
                    } = engine.process_event(InputEvent::ConvertLinePressed {
                        current_layout: current_group,
                        timestamp_ms: ts,
                    }) {
                        if let Some(tmap) = engine.layouts.by_id(target_layout).cloned() {
                            ignore_until_ms = now_ms() + 180;
                            switch_wayland_layout(&mut vkbd, &mut current_group, target_layout, layout_count);
                            vkbd.send_replacement(backspace_count, &tmap, &replacement, delimiter);
                        }
                    }
                    continue;
                }

                if ctrl || alt || meta_l {
                    engine.process_event(InputEvent::ResetContext);
                    continue;
                }

                let action = match ev.code {
                    KEY_BACKSPACE => engine.process_event(InputEvent::Backspace),
                    KEY_LEFT | KEY_RIGHT => engine.process_event(InputEvent::CursorNavigated),
                    KEY_UP | KEY_DOWN | KEY_HOME | KEY_END | KEY_PAGEUP | KEY_PAGEDOWN => {
                        engine.process_event(InputEvent::MouseClicked)
                    }
                    KEY_DELETE => engine.process_event(InputEvent::ResetContext),
                    KEY_SPACE | KEY_ENTER | KEY_TAB => {
                        let ch = match ev.code {
                            KEY_ENTER => '\r',
                            KEY_TAB => '\t',
                            _ => ' ',
                        };
                        engine.process_event(InputEvent::Delimiter {
                            ch,
                            current_layout: current_group,
                            process_name: String::new(),
                            is_password: false,
                            is_fullscreen_game: false,
                            timestamp_ms: ts,
                        })
                    }
                    sc if (0x02..=0x35).contains(&sc) || sc == 0x56 => {
                        engine.process_event(InputEvent::KeyDown {
                            key: KeyStroke {
                                scancode: sc,
                                shift,
                                caps_lock: caps_on,
                                altgr,
                                produced_len: 0,
                            },
                            current_layout: current_group,
                            process_name: String::new(),
                            is_password: false,
                            is_fullscreen_game: false,
                            timestamp_ms: ts,
                        })
                    }
                    _ => EngineAction::None,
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
                        if let Some(tmap) = engine.layouts.by_id(target_layout).cloned() {
                            let extra = if delimiter.is_some() { 1 } else { 0 };
                            ignore_until_ms = now_ms() + 180;
                            switch_wayland_layout(
                                &mut vkbd,
                                &mut current_group,
                                target_layout,
                                layout_count,
                            );
                            let final_text = if needs_clipboard_placeholder(&replacement) {
                                let clip = read_linux_clipboard();
                                expand_clipboard_placeholder(&replacement, clip.as_deref())
                            } else {
                                replacement
                            };
                            vkbd.send_replacement(backspace_count + extra, &tmap, &final_text, delimiter);
                            if engine.config.sound_enabled {
                                play_feedback(feedback);
                            }
                        }
                    }
                    EngineAction::FixCapsLock {
                        backspace_count,
                        replacement,
                        delimiter,
                        ..
                    } => {
                        if let Some(tmap) = engine.layouts.by_id(current_group).cloned() {
                            let extra = if delimiter.is_some() { 1 } else { 0 };
                            ignore_until_ms = now_ms() + 180;
                            vkbd.tap_key(KEY_CAPSLOCK);
                            caps_on = false;
                            vkbd.send_replacement(backspace_count + extra, &tmap, &replacement, delimiter);
                            if engine.config.sound_enabled {
                                play_feedback(FeedbackKind::Fix);
                            }
                        }
                    }
                    EngineAction::SwitchOnly { target_layout, .. } => {
                        ignore_until_ms = now_ms() + 100;
                        switch_wayland_layout(&mut vkbd, &mut current_group, target_layout, layout_count);
                        if engine.config.sound_enabled {
                            play_feedback(FeedbackKind::LayoutSwitch);
                        }
                    }
                    EngineAction::SwallowKey => {
                        ignore_until_ms = now_ms() + 80;
                        vkbd.tap_key(KEY_BACKSPACE);
                    }
                    _ => {}
                }
            }
        }
    }
}
