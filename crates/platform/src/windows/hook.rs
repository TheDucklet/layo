//! Low-level Windows keyboard & mouse hooks (`WH_KEYBOARD_LL` + `WH_MOUSE_LL`).
//! Runs a <50µs hook callback, filters our own `LAYO_MAGIC` synthetic events, and dispatches
//! replacements, OSD notifications, and config hot-reloads without freezing input.

use crate::windows::context::{active_process_name, is_fullscreen_game, is_password_field};
use crate::windows::inject::{
    convert_selected_text, replay_ascii_to_ime, replace_text, switch_layout, LAYO_MAGIC,
};
use crate::windows::ipc::{create_reload_event, poll_reload_event, SingleInstanceGuard};
use crate::windows::layout::{foreground_layout, query_installed_layouts};
use crate::windows::osd::OsdController;
use crate::windows::tray::{
    set_autostart, TrayIcon, CMD_MODE_AUTO, CMD_MODE_MANUAL, CMD_MODE_NOTIFY,
    CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_ENABLED,
};
use layo_core::buffer::KeyStroke;
use layo_core::config::Config;
use layo_core::engine::{Engine, EngineAction, InputEvent};
use layo_core::packs::registry_for_languages;
use layo_core::rules::SwitchMode;
use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{HANDLE, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PAUSE, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

enum WorkerJob {
    Replace {
        target_layout: u64,
        backspace_count: usize,
        text: String,
        delimiter: Option<char>,
        from_badge: String,
        to_badge: String,
        is_undo: bool,
        show_osd: bool,
        osd_duration_ms: u32,
        learned_ignore: Option<String>,
    },
    SwitchOnly {
        target_layout: u64,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
        osd_duration_ms: u32,
    },
    ImeReplay {
        target_layout: u64,
        backspace_count: usize,
        latin_keys: String,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
        osd_duration_ms: u32,
    },
    ConvertSelection {
        current_layout: u64,
        show_osd: bool,
        osd_duration_ms: u32,
    },
}

struct HookState {
    engine: Engine<'static>,
    worker_tx: Sender<WorkerJob>,
    reload_event: HANDLE,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Start the Windows native Layo daemon (single-instance, tray icon, hooks, OSD).
pub fn run_daemon(headless: bool) -> Result<(), String> {
    let _guard = SingleInstanceGuard::try_acquire()
        .ok_or_else(|| "Another instance of Layo is already running.".to_string())?;

    let cfg_path = Config::config_path();
    if !cfg_path.exists() {
        let _ = Config::default().save_to_path(&cfg_path);
    }
    let config = Config::load_from_path(&cfg_path);

    let layouts = query_installed_layouts();
    let lang_codes: Vec<&str> = layouts.layouts.iter().map(|l| l.lang_code.as_str()).collect();
    let models = registry_for_languages(&lang_codes);

    let mut engine = Engine::new(config, layouts.clone(), models);
    if let Ok(ignore_txt) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ignore_txt);
    }

    let osd = OsdController::spawn();
    let (worker_tx, worker_rx) = mpsc::channel::<WorkerJob>();
    let worker_layouts = layouts;

    // Dedicated lightweight worker thread executes SendInput & OSD so WH_KEYBOARD_LL never stalls
    thread::Builder::new()
        .name("layo-worker".into())
        .spawn(move || {
            for job in worker_rx {
                match job {
                    WorkerJob::Replace {
                        target_layout,
                        backspace_count,
                        text,
                        delimiter,
                        from_badge,
                        to_badge,
                        is_undo,
                        show_osd,
                        osd_duration_ms,
                        learned_ignore,
                    } => {
                        switch_layout(target_layout);
                        replace_text(backspace_count, &text, delimiter);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, is_undo, osd_duration_ms);
                        }
                        if let Some(word) = learned_ignore {
                            let path = Config::ignore_path();
                            if let Some(parent) = path.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
                            if !existing.ends_with('\n') && !existing.is_empty() {
                                existing.push('\n');
                            }
                            existing.push_str(&word);
                            existing.push('\n');
                            let _ = std::fs::write(&path, existing);
                        }
                    }
                    WorkerJob::SwitchOnly {
                        target_layout,
                        from_badge,
                        to_badge,
                        show_osd,
                        osd_duration_ms,
                    } => {
                        switch_layout(target_layout);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, false, osd_duration_ms);
                        }
                    }
                    WorkerJob::ImeReplay {
                        target_layout,
                        backspace_count,
                        latin_keys,
                        from_badge,
                        to_badge,
                        show_osd,
                        osd_duration_ms,
                    } => {
                        switch_layout(target_layout);
                        replay_ascii_to_ime(backspace_count, &latin_keys);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, false, osd_duration_ms);
                        }
                    }
                    WorkerJob::ConvertSelection {
                        current_layout,
                        show_osd,
                        osd_duration_ms,
                    } => {
                        if let Some((from_b, to_b)) =
                            convert_selected_text(&worker_layouts, current_layout)
                        {
                            if show_osd {
                                osd.show(&from_b, &to_b, false, osd_duration_ms);
                            }
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let reload_event = create_reload_event();

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(HookState {
            engine,
            worker_tx,
            reload_event,
        });
    });

    let _tray = if !headless {
        TrayIcon::create(
            |cmd| {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        match cmd {
                            CMD_TOGGLE_ENABLED => {
                                st.engine.config.enabled = !st.engine.config.enabled;
                            }
                            CMD_MODE_AUTO => st.engine.config.mode = SwitchMode::AutoFix,
                            CMD_MODE_NOTIFY => st.engine.config.mode = SwitchMode::SwitchNotify,
                            CMD_MODE_MANUAL => st.engine.config.mode = SwitchMode::ManualOnly,
                            CMD_TOGGLE_AUTOSTART => {
                                let next = !st.engine.config.start_with_os;
                                if set_autostart(next).is_ok() {
                                    st.engine.config.start_with_os = next;
                                }
                            }
                            _ => {}
                        }
                        let _ = st.engine.config.save_to_path(&Config::config_path());
                    }
                });
            },
            || {
                STATE.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .map(|st| {
                            (
                                st.engine.config.enabled,
                                st.engine.config.mode,
                                st.engine.config.start_with_os,
                            )
                        })
                        .unwrap_or((true, SwitchMode::AutoFix, false))
                })
            },
        )
    } else {
        None
    };

    unsafe {
        let hinst = GetModuleHandleW(core::ptr::null());
        let kbd_hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0);
        if kbd_hook.is_null() {
            return Err("Failed to install WH_KEYBOARD_LL hook".into());
        }
        let mouse_hook: HHOOK = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, core::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        UnhookWindowsHookEx(kbd_hook);
        if !mouse_hook.is_null() {
            UnhookWindowsHookEx(mouse_hook);
        }
    }

    Ok(())
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.engine.process_event(InputEvent::ResetContext);
                }
            });
        }
    }
    CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 || (wparam as u32 != WM_KEYDOWN && wparam as u32 != WM_SYSKEYDOWN) {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let kb = &*(lparam as *const KBDLLHOOKSTRUCT);

    // Ignore our own synthetic SendInput events immediately!
    if kb.dwExtraInfo == LAYO_MAGIC {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let vk = kb.vkCode as u16;
    let sc = kb.scanCode as u16;

    let ctrl_down = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
    let alt_down = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
    let altgr_down = (GetAsyncKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0 && ctrl_down;
    let win_down = (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0;
    let shift_down = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
    let caps_on = (GetKeyState(VK_CAPITAL as i32) & 1) != 0;

    // Hotkey: Ctrl+Alt+P -> Toggle Pause/Active
    if ctrl_down && alt_down && !altgr_down && vk == b'P' as u16 {
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.engine.config.enabled = !st.engine.config.enabled;
            }
        });
        return 1;
    }

    // Any other Ctrl / Alt / Win shortcut resets buffer and passes through
    if (ctrl_down && !altgr_down) || (alt_down && !altgr_down) || win_down {
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.engine.process_event(InputEvent::ResetContext);
            }
        });
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let mut suppress_key = false;

    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return;
        };

        // Check if Settings UI signaled a config hot-reload
        if poll_reload_event(st.reload_event) {
            let new_cfg = Config::load_from_path(&Config::config_path());
            st.engine.reload_config(new_cfg);
            if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
                st.engine.rules.load_ignore_text(&ign);
            }
        }

        let cur_layout = foreground_layout();
        let ts = now_ms();

        let action = if vk == VK_PAUSE {
            st.engine.process_event(InputEvent::ManualConvertPressed {
                current_layout: cur_layout,
                timestamp_ms: ts,
            })
        } else if vk == VK_ESCAPE {
            st.engine.process_event(InputEvent::UndoPressed { timestamp_ms: ts })
        } else if vk == VK_BACK {
            st.engine.process_event(InputEvent::Backspace)
        } else if matches!(
            vk,
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_DELETE
        ) {
            st.engine.process_event(InputEvent::ResetContext)
        } else if vk == VK_SPACE || vk == VK_RETURN || vk == VK_TAB {
            let delim = match vk {
                VK_RETURN => '\r',
                VK_TAB => '\t',
                _ => ' ',
            };
            st.engine.process_event(InputEvent::Delimiter {
                ch: delim,
                current_layout: cur_layout,
                process_name: active_process_name(),
                is_password: is_password_field(),
                is_fullscreen_game: is_fullscreen_game(),
                timestamp_ms: ts,
            })
        } else if (0x02..=0x35).contains(&sc) {
            let effective_shift = shift_down ^ caps_on;
            st.engine.process_event(InputEvent::KeyDown {
                key: KeyStroke {
                    scancode: sc,
                    shift: effective_shift,
                    altgr: altgr_down,
                    produced_len: 0,
                },
                current_layout: cur_layout,
                process_name: active_process_name(),
                is_password: is_password_field(),
                is_fullscreen_game: is_fullscreen_game(),
                timestamp_ms: ts,
            })
        } else {
            EngineAction::None
        };

        let dur = st.engine.config.osd_duration_ms;

        match action {
            EngineAction::None => {}
            EngineAction::AutoReplace {
                target_layout,
                backspace_count,
                replacement,
                delimiter,
                from_badge,
                to_badge,
                show_osd,
            } => {
                // Suppress the triggering delimiter/hotkey so the worker emits word + delimiter atomically!
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout,
                    backspace_count,
                    text: replacement,
                    delimiter,
                    from_badge,
                    to_badge,
                    is_undo: false,
                    show_osd,
                    osd_duration_ms: dur,
                    learned_ignore: None,
                });
            }
            EngineAction::SwitchOnly {
                target_layout,
                from_badge,
                to_badge,
                show_osd,
            } => {
                let _ = st.worker_tx.send(WorkerJob::SwitchOnly {
                    target_layout,
                    from_badge,
                    to_badge,
                    show_osd,
                    osd_duration_ms: dur,
                });
            }
            EngineAction::ImeReplay {
                target_layout,
                backspace_count,
                latin_keys,
                from_badge,
                to_badge,
                show_osd,
            } => {
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::ImeReplay {
                    target_layout,
                    backspace_count,
                    latin_keys,
                    from_badge,
                    to_badge,
                    show_osd,
                    osd_duration_ms: dur,
                });
            }
            EngineAction::UndoReplace {
                target_layout,
                backspace_count,
                restore_text,
                from_badge,
                to_badge,
                learned_ignore,
                show_osd,
            } => {
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout,
                    backspace_count,
                    text: restore_text,
                    delimiter: None,
                    from_badge,
                    to_badge,
                    is_undo: true,
                    show_osd,
                    osd_duration_ms: dur,
                    learned_ignore,
                });
            }
            EngineAction::ConvertSelection => {
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::ConvertSelection {
                    current_layout: cur_layout,
                    show_osd: st.engine.config.show_osd,
                    osd_duration_ms: dur,
                });
            }
        }
    });

    if suppress_key {
        1
    } else {
        CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
    }
}
