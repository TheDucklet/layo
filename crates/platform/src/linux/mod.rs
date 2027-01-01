//! Real Linux X11 + Wayland backend for Layo:
//! - Wayland sessions (`WAYLAND_DISPLAY` set): pure Rust `evdev` + `/dev/uinput` with automatic
//!   Polkit (`pkexec`) GUI permission request dialog (`wayland.rs`)
//! - X11 sessions: pure Rust `x11rb` (`XRecord` global capture + `XKB` group switch + `XTest`)
//! - XDG autostart + `SIGUSR1` config hot-reload

pub mod wayland;

use crate::wav::synth_wav;
use layo_core::buffer::KeyStroke;
use layo_core::config::Config;
use layo_core::engine::{Engine, EngineAction, FeedbackKind, InputEvent};
use layo_core::keymap::{script_for_lang, LayoutId, LayoutMap, LayoutTable};
use layo_core::packs::registry_for_languages;
use layo_core::snippets::{expand_clipboard_placeholder, needs_clipboard_placeholder};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use x11rb::connection::Connection;
use x11rb::protocol::record::{self, ConnectionExt as RecordExt};
use x11rb::protocol::xkb::{self, ConnectionExt as XkbExt};
use x11rb::protocol::xproto::{self, ConnectionExt as XprotoExt};
use x11rb::protocol::xtest::ConnectionExt as XtestExt;

pub(crate) static RELOAD_FLAG: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_sigusr1(_sig: libc::c_int) {
    RELOAD_FLAG.store(true, Ordering::Relaxed);
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn ensure_linux_wav(kind: FeedbackKind, name: &str) -> Option<PathBuf> {
    let path = std::env::temp_dir().join(name);
    if !path.exists() {
        std::fs::write(&path, synth_wav(kind)).ok()?;
    }
    Some(path)
}

/// Play a short non-blocking synthesized chime on Linux via PipeWire (`pw-play`),
/// PulseAudio (`paplay`), or ALSA (`aplay`). Silently no-ops if no audio tool is present.
pub(crate) fn play_feedback(kind: FeedbackKind) {
    static WAV_SW: OnceLock<Option<PathBuf>> = OnceLock::new();
    static WAV_UN: OnceLock<Option<PathBuf>> = OnceLock::new();
    static WAV_FX: OnceLock<Option<PathBuf>> = OnceLock::new();

    let path_opt = match kind {
        FeedbackKind::LayoutSwitch => WAV_SW.get_or_init(|| ensure_linux_wav(kind, "layo_snd_switch.wav")),
        FeedbackKind::Undo => WAV_UN.get_or_init(|| ensure_linux_wav(kind, "layo_snd_undo.wav")),
        FeedbackKind::Fix => WAV_FX.get_or_init(|| ensure_linux_wav(kind, "layo_snd_fix.wav")),
    };
    let Some(path) = path_opt else {
        return;
    };
    let p = path.clone();
    std::thread::spawn(move || {
        for (cmd, extra) in [("pw-play", None), ("paplay", None), ("aplay", Some("-q"))] {
            let mut c = Command::new(cmd);
            if let Some(arg) = extra {
                c.arg(arg);
            }
            if let Ok(mut child) = c.arg(&p).spawn() {
                let _ = child.wait();
                return;
            }
        }
    });
}

pub fn play_test_sound() {
    play_feedback(FeedbackKind::LayoutSwitch);
}

pub(crate) fn read_linux_clipboard() -> Option<String> {
    for (cmd, args) in [
        ("wl-paste", &["-n"][..]),
        ("xclip", &["-o", "-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--output"][..]),
    ] {
        if let Ok(out) = Command::new(cmd).args(args).output() {
            if out.status.success() {
                return Some(String::from_utf8_lossy(&out.stdout).into_owned());
            }
        }
    }
    None
}

/// Convert X11 evdev keycode (`scancode + 8`) to normalized PS/2 Set-1 scancode.
#[inline]
fn x11_keycode_to_scancode(kc: u8) -> u16 {
    kc.saturating_sub(8) as u16
}

pub(crate) fn build_standard_map(group_id: LayoutId, lang: &str) -> LayoutMap {
    let (script, rtl) = script_for_lang(lang);
    let mut m = LayoutMap::new(group_id, lang, script, rtl);
    if lang == "ru" {
        for (sc, n, s) in [
            (0x02, "1", "!"), (0x05, "4", ";"), (0x07, "6", ":"), (0x08, "7", "?"),
            (0x0A, "9", "("), (0x0B, "0", ")"), (0x0C, "-", "_"), (0x10, "й", "Й"), (0x11, "ц", "Ц"), (0x12, "у", "У"),
            (0x13, "к", "К"), (0x14, "е", "Е"), (0x15, "н", "Н"), (0x16, "г", "Г"),
            (0x17, "ш", "Ш"), (0x18, "щ", "Щ"), (0x19, "з", "З"), (0x1A, "х", "Х"),
            (0x1B, "ъ", "Ъ"), (0x1E, "ф", "Ф"), (0x1F, "ы", "Ы"), (0x20, "в", "В"),
            (0x21, "а", "А"), (0x22, "п", "П"), (0x23, "р", "Р"), (0x24, "о", "О"),
            (0x25, "л", "Л"), (0x26, "д", "Д"), (0x27, "ж", "Ж"), (0x28, "э", "Э"),
            (0x29, "ё", "Ё"), (0x2C, "я", "Я"), (0x2D, "ч", "Ч"), (0x2E, "с", "С"),
            (0x2F, "м", "М"), (0x30, "и", "И"), (0x31, "т", "Т"), (0x32, "ь", "Ь"),
            (0x33, "б", "Б"), (0x34, "ю", "Ю"), (0x35, ".", ","),
        ] {
            m.set_key(sc, n, s, "");
        }
    } else {
        for (sc, n, s) in [
            (0x02, "1", "!"), (0x05, "4", "$"), (0x07, "6", "^"), (0x08, "7", "&"),
            (0x0A, "9", "("), (0x0B, "0", ")"), (0x0C, "-", "_"),
            (0x10, "q", "Q"), (0x11, "w", "W"), (0x12, "e", "E"), (0x13, "r", "R"),
            (0x14, "t", "T"), (0x15, "y", "Y"), (0x16, "u", "U"), (0x17, "i", "I"),
            (0x18, "o", "O"), (0x19, "p", "P"), (0x1A, "[", "{"), (0x1B, "]", "}"),
            (0x1E, "a", "A"), (0x1F, "s", "S"), (0x20, "d", "D"), (0x21, "f", "F"),
            (0x22, "g", "G"), (0x23, "h", "H"), (0x24, "j", "J"), (0x25, "k", "K"),
            (0x26, "l", "L"), (0x27, ";", ":"), (0x28, "'", "\""), (0x29, "`", "~"),
            (0x2C, "z", "Z"), (0x2D, "x", "X"), (0x2E, "c", "C"), (0x2F, "v", "V"),
            (0x30, "b", "B"), (0x31, "n", "N"), (0x32, "m", "M"), (0x33, ",", "<"),
            (0x34, ".", ">"), (0x35, "/", "?"),
        ] {
            m.set_key(sc, n, s, "");
        }
    }
    m
}

/// Query installed keyboard layout groups on Linux (Wayland or X11).
pub fn query_installed_layouts() -> LayoutTable {
    if std::env::var("WAYLAND_DISPLAY").is_ok() && std::env::var("DISPLAY").is_err() {
        return wayland::query_wayland_layouts();
    }
    let mut maps = Vec::new();
    if let Ok((conn, _)) = x11rb::connect(None) {
        if conn.xkb_use_extension(1, 0).ok().and_then(|c| c.reply().ok()).is_some() {
            if let Ok(names) = conn
                .xkb_get_names(
                    xkb::ID::USE_CORE_KBD.into(),
                    xkb::NameDetail::GROUP_NAMES,
                )
                .ok()
                .and_then(|c| c.reply().ok())
                .ok_or(())
            {
                if let Some(groups) = names.value_list.groups {
                    for (idx, atom) in groups.iter().enumerate() {
                        if *atom == 0 {
                            continue;
                        }
                        let name = conn
                            .get_atom_name(*atom)
                            .ok()
                            .and_then(|c| c.reply().ok())
                            .map(|r| String::from_utf8_lossy(&r.name).to_ascii_lowercase())
                            .unwrap_or_default();
                        let code = if name.contains("russian") {
                            "ru"
                        } else if name.contains("ukrainian") {
                            "uk"
                        } else if name.contains("german") {
                            "de"
                        } else if name.contains("french") {
                            "fr"
                        } else if name.contains("spanish") {
                            "es"
                        } else if name.contains("arabic") {
                            "ar"
                        } else if name.contains("hebrew") {
                            "he"
                        } else if name.contains("korean") {
                            "ko"
                        } else {
                            "en"
                        };
                        maps.push(build_standard_map(idx as LayoutId, code));
                    }
                }
            }
        }
    }

    if maps.is_empty() {
        maps.push(build_standard_map(0, "en"));
    }
    LayoutTable::new(maps)
}

fn current_x11_group<C: Connection>(conn: &C) -> LayoutId {
    conn.xkb_get_state(xkb::ID::USE_CORE_KBD.into())
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|s| u8::from(s.group) as LayoutId)
        .unwrap_or(0)
}

fn active_x11_process<C: Connection>(
    conn: &C,
    root: u32,
    active_atom: u32,
    pid_atom: u32,
) -> String {
    if active_atom == 0 || pid_atom == 0 {
        return String::new();
    }
    let win = conn
        .get_property(false, root, active_atom, xproto::AtomEnum::WINDOW, 0, 1)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().and_then(|mut it| it.next()))
        .unwrap_or(0);
    if win == 0 {
        return String::new();
    }
    let pid = conn
        .get_property(false, win, pid_atom, xproto::AtomEnum::CARDINAL, 0, 1)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().and_then(|mut it| it.next()))
        .unwrap_or(0);
    if pid == 0 {
        return String::new();
    }
    std::fs::read_to_string(format!("/proc/{}/comm", pid))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn switch_x11_group<C: Connection>(conn: &C, group: LayoutId) {
    let grp = match group {
        0 => xkb::Group::M1,
        1 => xkb::Group::M2,
        2 => xkb::Group::M3,
        _ => xkb::Group::M4,
    };
    let _ = conn.xkb_latch_lock_state(
        xkb::ID::USE_CORE_KBD.into(),
        xproto::ModMask::default(),
        xproto::ModMask::default(),
        true,
        grp,
        xproto::ModMask::default(),
        false,
        0,
    );
    let _ = conn.flush();
}

fn xtest_send_backspaces_and_keys<C: Connection>(
    conn: &C,
    root: u32,
    bs_count: usize,
    target_map: &LayoutMap,
    text: &str,
    delimiter: Option<char>,
) {
    // Release physically held Ctrl/Shift modifiers first so Undo never sends `Ctrl+BackSpace`
    // and shifted delimiters (`!`, `?`) never type the replacement in ALL CAPS!
    for &mod_kc in &[37u8, 105, 50, 62] {
        let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, mod_kc, 0, root, 0, 0, 0);
    }

    // Keycode 22 = BackSpace on standard evdev/X11
    for _ in 0..bs_count {
        let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 22, 0, root, 0, 0, 0);
        let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 22, 0, root, 0, 0, 0);
    }

    for opt_k in target_map.text_to_keys(text) {
        if let Some(ks) = opt_k {
            let kc = (ks.scancode + 8) as u8;
            if ks.shift {
                let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 50, 0, root, 0, 0, 0);
            }
            let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, kc, 0, root, 0, 0, 0);
            let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, kc, 0, root, 0, 0, 0);
            if ks.shift {
                let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 50, 0, root, 0, 0, 0);
            }
        }
    }

    if let Some(d) = delimiter {
        match d {
            ' ' => {
                let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 65, 0, root, 0, 0, 0);
                let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 65, 0, root, 0, 0, 0);
            }
            '\r' | '\n' => {
                let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 36, 0, root, 0, 0, 0);
                let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 36, 0, root, 0, 0, 0);
            }
            '\t' => {
                let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 23, 0, root, 0, 0, 0);
                let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 23, 0, root, 0, 0, 0);
            }
            punct => {
                if let Some(Some(ks)) = target_map.text_to_keys(&punct.to_string()).into_iter().next() {
                    let kc = (ks.scancode + 8) as u8;
                    if ks.shift {
                        let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 50, 0, root, 0, 0, 0);
                    }
                    let _ = conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, kc, 0, root, 0, 0, 0);
                    let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, kc, 0, root, 0, 0, 0);
                    if ks.shift {
                        let _ = conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 50, 0, root, 0, 0, 0);
                    }
                }
            }
        }
    }
    let _ = conn.flush();
}

/// Start the Linux X11 background daemon using `XRecord` (global capture) + `XKB` + `XTest`.
pub fn run_daemon(_headless: bool) -> Result<(), String> {
    let pid_path = pid_file_path();
    if let Some(parent) = pid_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&pid_path, std::process::id().to_string());

    unsafe {
        libc::signal(libc::SIGUSR1, handle_sigusr1 as usize);
    }

    // Native Wayland support (`evdev` + `/dev/uinput` + automatic `pkexec` GUI permission prompt)
    if std::env::var("WAYLAND_DISPLAY").is_ok() {
        return wayland::run_wayland_daemon();
    }

    let (ctrl_conn, screen_num) =
        x11rb::connect(None).map_err(|e| format!("Failed to connect to X11 display: {}", e))?;
    let (data_conn, _) =
        x11rb::connect(None).map_err(|e| format!("Failed to open XRecord connection: {}", e))?;

    let root = ctrl_conn.setup().roots[screen_num].root;
    let _ = ctrl_conn.xkb_use_extension(1, 0);
    let _ = data_conn.record_query_version(1, 13);
    let active_atom = ctrl_conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0);
    let pid_atom = ctrl_conn
        .intern_atom(false, b"_NET_WM_PID")
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0);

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

    let ctx_id = ctrl_conn
        .generate_id()
        .map_err(|e| format!("XRecord id error: {}", e))?;
    let range = record::Range {
        core_requests: record::Range8 { first: 0, last: 0 },
        core_replies: record::Range8 { first: 0, last: 0 },
        ext_requests: record::ExtRange {
            major: record::Range8 { first: 0, last: 0 },
            minor: record::Range16 { first: 0, last: 0 },
        },
        ext_replies: record::ExtRange {
            major: record::Range8 { first: 0, last: 0 },
            minor: record::Range16 { first: 0, last: 0 },
        },
        delivered_events: record::Range8 { first: 0, last: 0 },
        device_events: record::Range8 {
            first: xproto::KEY_PRESS_EVENT,
            last: xproto::BUTTON_PRESS_EVENT,
        },
        errors: record::Range8 { first: 0, last: 0 },
        client_started: false,
        client_died: false,
    };

    ctrl_conn
        .record_create_context(ctx_id, 0, &[record::CS::ALL_CLIENTS.into()], &[range])
        .map_err(|e| format!("XRecord create_context failed: {}", e))?;
    let _ = ctrl_conn.flush();
    // Synchronous X11 round-trip barrier so `ctx_id` is guaranteed to exist on the X server
    // before the separate `data_conn` socket calls `record_enable_context(ctx_id)`.
    let _ = ctrl_conn.get_input_focus().ok().and_then(|c| c.reply().ok());

    let mut ignore_until_ms: u64 = 0;

    let stream = data_conn
        .record_enable_context(ctx_id)
        .map_err(|e| format!("XRecord enable_context failed: {}", e))?;

    for reply_res in stream {
        let reply = reply_res.map_err(|e| format!("XRecord stream ended: {}", e))?;
        if RELOAD_FLAG.swap(false, Ordering::Relaxed) {
            let new_cfg = Config::load_from_path(&Config::config_path());
            engine.reload_config(new_cfg);
            if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
                engine.rules.load_ignore_text(&ign);
            }
        }
        let ts = now_ms();
        if ts < ignore_until_ms || reply.category != 0 {
            continue;
        }
        // XRecord can pack multiple 32-byte core events into a single reply!
        for chunk in reply.data.chunks_exact(32) {
            let ev_type = chunk[0] & 0x7F;
            let detail = chunk[1]; // keycode or button
            let state_mask = u16::from_ne_bytes([chunk[28], chunk[29]]);

            if ev_type == xproto::BUTTON_PRESS_EVENT {
                engine.process_event(InputEvent::MouseClicked);
                continue;
            }
            if ev_type != xproto::KEY_PRESS_EVENT {
                continue;
            }

            // Never process bare modifier/lock key presses on X11
            if matches!(detail, 37 | 50 | 62 | 64 | 66 | 105 | 108 | 133 | 134) {
                continue;
            }

            let shift = (state_mask & 0x01) != 0;
            let caps = (state_mask & 0x02) != 0;
            let ctrl = (state_mask & 0x04) != 0;
            let alt = (state_mask & 0x08) != 0;
            let altgr = (state_mask & 0x80) != 0;

            // Ctrl+Z (evdev keycode 52) Undo
            if ctrl && !alt && !shift && detail == 52 && engine.has_pending_undo(ts) {
                if let EngineAction::UndoReplace {
                    target_layout,
                    backspace_count,
                    restore_text,
                    ..
                } = engine.process_event(InputEvent::UndoPressed { timestamp_ms: ts })
                {
                    if let Some(tmap) = engine.layouts.by_id(target_layout).cloned() {
                        ignore_until_ms = now_ms() + 120;
                        switch_x11_group(&ctrl_conn, target_layout);
                        xtest_send_backspaces_and_keys(
                            &ctrl_conn,
                            root,
                            backspace_count,
                            &tmap,
                            &restore_text,
                            None,
                        );
                        if engine.config.sound_enabled {
                            play_feedback(FeedbackKind::Undo);
                        }
                    }
                    continue;
                }
            }

            if ctrl || alt {
                engine.process_event(InputEvent::ResetContext);
                continue;
            }

            let cur_group = current_x11_group(&ctrl_conn);
            let action = match detail {
                22 => engine.process_event(InputEvent::Backspace),
                113 | 114 => engine.process_event(InputEvent::CursorNavigated),
                110 | 111 | 115 | 116 => engine.process_event(InputEvent::MouseClicked),
                65 | 36 | 23 => {
                    let ch = match detail {
                        36 => '\r',
                        23 => '\t',
                        _ => ' ',
                    };
                    let proc_name = active_x11_process(&ctrl_conn, root, active_atom, pid_atom);
                    engine.process_event(InputEvent::Delimiter {
                        ch,
                        current_layout: cur_group,
                        process_name: proc_name,
                        is_password: false,
                        is_fullscreen_game: false,
                        timestamp_ms: ts,
                    })
                }
                kc => {
                    let sc = x11_keycode_to_scancode(kc);
                    if (0x02..=0x35).contains(&sc) || sc == 0x56 {
                        let proc_name = active_x11_process(&ctrl_conn, root, active_atom, pid_atom);
                        engine.process_event(InputEvent::KeyDown {
                            key: KeyStroke {
                                scancode: sc,
                                shift,
                                caps_lock: caps,
                                altgr,
                                produced_len: 0,
                            },
                            current_layout: cur_group,
                            process_name: proc_name,
                            is_password: false,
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
                    if let Some(tmap) = engine.layouts.by_id(target_layout).cloned() {
                        let extra = if delimiter.is_some() { 1 } else { 0 };
                        ignore_until_ms = now_ms() + 140;
                        switch_x11_group(&ctrl_conn, target_layout);
                        let final_text = if needs_clipboard_placeholder(&replacement) {
                            let clip = read_linux_clipboard();
                            expand_clipboard_placeholder(&replacement, clip.as_deref())
                        } else {
                            replacement
                        };
                        xtest_send_backspaces_and_keys(
                            &ctrl_conn,
                            root,
                            backspace_count + extra,
                            &tmap,
                            &final_text,
                            delimiter,
                        );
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
                    if let Some(tmap) = engine.layouts.by_id(cur_group).cloned() {
                        let extra = if delimiter.is_some() { 1 } else { 0 };
                        ignore_until_ms = now_ms() + 140;
                        xtest_send_backspaces_and_keys(
                            &ctrl_conn,
                            root,
                            backspace_count + extra,
                            &tmap,
                            &replacement,
                            delimiter,
                        );
                        if engine.config.sound_enabled {
                            play_feedback(FeedbackKind::Fix);
                        }
                    }
                }
                EngineAction::SwitchOnly { target_layout, .. } => {
                    switch_x11_group(&ctrl_conn, target_layout);
                    if engine.config.sound_enabled {
                        play_feedback(FeedbackKind::LayoutSwitch);
                    }
                }
                EngineAction::SwallowKey => {
                    ignore_until_ms = now_ms() + 80;
                    let _ = ctrl_conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, 22, 0, root, 0, 0, 0);
                    let _ = ctrl_conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, 22, 0, root, 0, 0, 0);
                    let _ = ctrl_conn.flush();
                }
                _ => {}
            }
        }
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
    let desktop_path = PathBuf::from(home)
        .join(".config")
        .join("autostart")
        .join("layo.desktop");

    if !enabled {
        let _ = std::fs::remove_file(desktop_path);
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Layo\n\
         Comment=Ultra-lightweight automatic keyboard layout switcher\n\
         Exec={exe}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    );

    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(desktop_path, content).map_err(|e| e.to_string())
}

fn pid_file_path() -> PathBuf {
    Config::config_dir().join("layo.pid")
}
