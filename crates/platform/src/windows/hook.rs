//! Low-level Windows keyboard & mouse hooks (`WH_KEYBOARD_LL` + `WH_MOUSE_LL`).
//! Features:
//! - ~5µs cached context lookup per HWND + 4-signal gaming detector
//! - 1–2px screen-edge ambient flash (Emerald Green / Coral Red / Luminous White) + optional Sonoma bubble
//! - Crisp in-RAM synthesized micro-chimes (`winmm.dll!PlaySoundW`, ~12 KB total)
//! - Wrong-layout URL fix, user snippets, auto-capitalize after `. ` / `! ` / `? `
//! - Convert whole last line (`Shift+Pause`), cycle selected case (`Ctrl+Shift+U`), opt-in Double-Shift
//! - Mid-word edit protection, hardware CapsLock fix, `Ctrl+Z` Undo, dynamic OS layout hot-reload

use crate::windows::context::{
    active_process_info, is_gaming_context, is_password_field, local_tz_offset_secs, trim_memory,
};
use crate::windows::inject::{
    convert_selected_case, convert_selected_text, read_clipboard_text_safe, replay_ascii_to_ime,
    replace_text, switch_layout, sync_scroll_lock_led, toggle_capslock, LAYO_MAGIC,
};
use crate::windows::ipc::{
    create_reload_event, handle_self_install_or_acquire, poll_reload_event, StartupOutcome,
};
use crate::windows::layout::{foreground_layout, query_installed_layouts};
use crate::windows::osd::OsdController;
use crate::windows::sound::{init_audio, play_feedback, wake_audio};
use crate::windows::tray::{
    set_autostart, spawn_settings_window, TrayIcon, TrayMenuState, CMD_MODE_AUTO, CMD_MODE_MANUAL,
    CMD_MODE_NOTIFY, CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_ENABLED,
};
use layo_core::buffer::KeyStroke;
use layo_core::config::{Config, IndicatorStyle, OsdStyle};
use layo_core::engine::{Engine, EngineAction, FeedbackKind, InputEvent};
use layo_core::keymap::{LayoutTable, ScriptFamily};
use layo_core::packs::registry_for_languages;
use layo_core::rules::SwitchMode;
use layo_core::snippets::{expand_clipboard_placeholder, needs_clipboard_placeholder};
use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_NUMLOCK, VK_PAUSE, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, EVENT_SYSTEM_FOREGROUND, HHOOK, KBDLLHOOKSTRUCT, MSG,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

struct VisualCfg {
    show_visual: bool,
    indicator_style: IndicatorStyle,
    osd_style: OsdStyle,
    theme: String,
    duration_ms: u32,
    sound_enabled: bool,
    scroll_lock_led: bool,
}

enum WorkerJob {
    Replace {
        target_layout: Option<u64>,
        backspace_count: usize,
        text: String,
        delimiter: Option<char>,
        turn_off_caps: bool,
        from_badge: String,
        to_badge: String,
        feedback: FeedbackKind,
        visual: VisualCfg,
        learned_ignore: Option<String>,
    },
    SwitchOnly {
        target_layout: u64,
        from_badge: String,
        to_badge: String,
        visual: VisualCfg,
    },
    ImeReplay {
        target_layout: u64,
        backspace_count: usize,
        latin_keys: String,
        from_badge: String,
        to_badge: String,
        visual: VisualCfg,
    },
    ConvertSelection {
        current_layout: u64,
        visual: VisualCfg,
    },
    ConvertSelectionCase {
        visual: VisualCfg,
    },
    SyncScrollLed(bool),
    RefreshContext(usize),
    RefreshLayouts,
    SaveConfig(Config),
}

#[derive(Default, Clone)]
struct SharedWindowCtx {
    hwnd: usize,
    process_name: String,
    is_password: bool,
    is_fullscreen_game: bool,
}

struct HookState {
    engine: Engine<'static>,
    worker_tx: Sender<WorkerJob>,
    reload_event: HANDLE,
    tray: Option<TrayIcon>,
    shared_ctx: Arc<Mutex<SharedWindowCtx>>,
    pending_layouts: Arc<Mutex<Option<LayoutTable>>>,
    last_hwnd: usize,
    last_ctx_req_ms: u64,
    last_unknown_hkl: u64,
    last_layout_refresh_ms: u64,
    last_led_layout: u64,
    shift_solo_armed: bool,
    last_shift_tap_ms: u64,
}

impl Drop for HookState {
    fn drop(&mut self) {
        if !self.reload_event.is_null() {
            unsafe {
                CloseHandle(self.reload_event);
            }
        }
    }
}

fn sync_config_from_disk(st: &mut HookState) {
    let new_cfg = Config::load_from_path(&Config::config_path());
    if let Some(ref t) = st.tray {
        t.update_status(new_cfg.enabled, st.engine.fixed_count);
    }
    st.engine.reload_config(new_cfg);
    if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
        st.engine.rules.load_ignore_text(&ign);
    }
}

fn snapshot_visual(cfg: &Config, show_visual: bool) -> VisualCfg {
    VisualCfg {
        show_visual,
        indicator_style: cfg.indicator_style,
        osd_style: cfg.osd_style,
        theme: cfg.theme.clone(),
        duration_ms: cfg.osd_duration_ms,
        sound_enabled: cfg.sound_enabled,
        scroll_lock_led: cfg.scroll_lock_led,
    }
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

fn matches_hotkey(spec: &str, vk: u16, ctrl: bool, alt: bool, shift: bool) -> bool {
    let mut need_ctrl = false;
    let mut need_alt = false;
    let mut need_shift = false;
    let mut target_vk: Option<u16> = None;

    for part in spec.split('+').map(|p| p.trim()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => need_ctrl = true,
            "alt" => need_alt = true,
            "shift" => need_shift = true,
            "pause" | "break" => target_vk = Some(VK_PAUSE),
            "esc" | "escape" => target_vk = Some(VK_ESCAPE),
            "space" => target_vk = Some(VK_SPACE),
            "tab" => target_vk = Some(VK_TAB),
            f if f.starts_with('f') && f.len() <= 3 => {
                if let Ok(num) = f[1..].parse::<u16>() {
                    if (1..=12).contains(&num) {
                        target_vk = Some(0x6F + num); // VK_F1 = 0x70
                    }
                }
            }
            single if single.len() == 1 => {
                let b = single.as_bytes()[0].to_ascii_uppercase();
                if b.is_ascii_alphanumeric() {
                    target_vk = Some(b as u16);
                }
            }
            _ => {}
        }
    }

    target_vk == Some(vk) && need_ctrl == ctrl && need_alt == alt && need_shift == shift
}

/// Start the Windows native Layo daemon (single-instance, tray icon, hooks, 1–2px edge flash + chimes).
pub fn run_daemon(headless: bool) -> Result<(), String> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let no_self_install = std::env::args().any(|a| a == "--no-self-install");
    let open_settings_arg = std::env::args().any(|a| a == "--open-settings");

    let (_guard, open_settings_after_upgrade) = match handle_self_install_or_acquire(
        headless,
        no_self_install,
        open_settings_arg,
        || spawn_settings_window(0),
    ) {
        StartupOutcome::RunDaemon {
            guard,
            open_settings,
        } => (guard, open_settings),
        StartupOutcome::ExitNow => return Ok(()),
    };

    let cfg_path = Config::config_path();
    let is_first_launch = !cfg_path.exists();
    let config = if is_first_launch {
        let def = Config::default();
        let _ = def.save_to_path(&cfg_path);
        def
    } else {
        let loaded = Config::load_from_path(&cfg_path);
        if loaded.migrated {
            let _ = loaded.save_to_path(&cfg_path);
        }
        loaded
    };
    // Always sync Windows Autostart registry key when `start_with_os == true` (covers first run, upgrades & moved exe)
    if config.start_with_os {
        let _ = set_autostart(true);
    }
    // Pre-open persistent low-latency `waveOut` audio device before first keystroke (< 5 ms chime latency!)
    if config.sound_enabled {
        init_audio();
    }

    let layouts = query_installed_layouts();
    let lang_codes: Vec<&str> = layouts.layouts.iter().map(|l| l.lang_code.as_str()).collect();
    let models = registry_for_languages(&lang_codes);

    let mut worker_layouts = Arc::new(layouts.clone());
    let mut engine = Engine::new(config, layouts, models);
    engine.set_tz_offset_secs(local_tz_offset_secs());
    if let Ok(ignore_txt) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ignore_txt);
    }

    let osd = OsdController::spawn();
    let shared_ctx = Arc::new(Mutex::new(SharedWindowCtx::default()));
    let pending_layouts: Arc<Mutex<Option<LayoutTable>>> = Arc::new(Mutex::new(None));
    let worker_ctx = shared_ctx.clone();
    let worker_pending_layouts = pending_layouts.clone();
    let (worker_tx, worker_rx) = mpsc::channel::<WorkerJob>();

    thread::Builder::new()
        .name("layo-worker".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            for job in worker_rx {
                match job {
                    WorkerJob::RefreshContext(req_hwnd) => {
                        let (proc_name, full_lower) = active_process_info();
                        let is_game = is_gaming_context(&proc_name, &full_lower);
                        let is_pw = is_password_field();
                        if let Ok(mut g) = worker_ctx.lock() {
                            g.hwnd = req_hwnd;
                            g.process_name = proc_name;
                            g.is_fullscreen_game = is_game;
                            g.is_password = is_pw;
                        }
                    }
                    WorkerJob::RefreshLayouts => {
                        let fresh = query_installed_layouts();
                        worker_layouts = Arc::new(fresh.clone());
                        if let Ok(mut g) = worker_pending_layouts.lock() {
                            *g = Some(fresh);
                        }
                    }
                    WorkerJob::SaveConfig(cfg) => {
                        let _ = cfg.save_to_path(&Config::config_path());
                    }
                    WorkerJob::SyncScrollLed(want_on) => {
                        sync_scroll_lock_led(want_on);
                    }
                    WorkerJob::Replace {
                        target_layout,
                        backspace_count,
                        text,
                        delimiter,
                        turn_off_caps,
                        from_badge,
                        to_badge,
                        feedback,
                        visual,
                        learned_ignore,
                    } => {
                        // 1. Fire instant audio & visual feedback immediately
                        if visual.sound_enabled {
                            play_feedback(feedback);
                        }
                        if visual.show_visual {
                            osd.show(
                                &from_badge,
                                &to_badge,
                                feedback,
                                visual.indicator_style,
                                visual.osd_style,
                                &visual.theme,
                                visual.duration_ms,
                            );
                        }
                        if turn_off_caps {
                            toggle_capslock();
                        }
                        // 2. Replace text via layout-independent Unicode SendInput FIRST (zero race with layout switch!)
                        let final_text = if needs_clipboard_placeholder(&text) {
                            let clip = read_clipboard_text_safe();
                            expand_clipboard_placeholder(&text, clip.as_deref())
                        } else {
                            text
                        };
                        replace_text(backspace_count, &final_text, delimiter);
                        // 3. Verified 3-stage layout switch (confirms foreground_layout() == target!)
                        if let Some(tl) = target_layout {
                            switch_layout(tl);
                            if visual.scroll_lock_led {
                                let non_latin = worker_layouts
                                    .by_id(tl)
                                    .map(|m| m.script != ScriptFamily::Latin)
                                    .unwrap_or(false);
                                sync_scroll_lock_led(non_latin);
                            }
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
                        visual,
                    } => {
                        switch_layout(target_layout);
                        if visual.sound_enabled {
                            play_feedback(FeedbackKind::LayoutSwitch);
                        }
                        if visual.show_visual {
                            osd.show(
                                &from_badge,
                                &to_badge,
                                FeedbackKind::LayoutSwitch,
                                visual.indicator_style,
                                visual.osd_style,
                                &visual.theme,
                                visual.duration_ms,
                            );
                        }
                    }
                    WorkerJob::ImeReplay {
                        target_layout,
                        backspace_count,
                        latin_keys,
                        from_badge,
                        to_badge,
                        visual,
                    } => {
                        switch_layout(target_layout);
                        replay_ascii_to_ime(backspace_count, &latin_keys);
                        if visual.sound_enabled {
                            play_feedback(FeedbackKind::LayoutSwitch);
                        }
                        if visual.show_visual {
                            osd.show(
                                &from_badge,
                                &to_badge,
                                FeedbackKind::LayoutSwitch,
                                visual.indicator_style,
                                visual.osd_style,
                                &visual.theme,
                                visual.duration_ms,
                            );
                        }
                    }
                    WorkerJob::ConvertSelection {
                        current_layout,
                        visual,
                    } => {
                        if let Some((from_b, to_b)) =
                            convert_selected_text(&worker_layouts, current_layout)
                        {
                            if visual.sound_enabled {
                                play_feedback(FeedbackKind::LayoutSwitch);
                            }
                            if visual.show_visual {
                                osd.show(
                                    &from_b,
                                    &to_b,
                                    FeedbackKind::LayoutSwitch,
                                    visual.indicator_style,
                                    visual.osd_style,
                                    &visual.theme,
                                    visual.duration_ms,
                                );
                            }
                        }
                    }
                    WorkerJob::ConvertSelectionCase { visual } => {
                        if convert_selected_case() {
                            if visual.sound_enabled {
                                play_feedback(FeedbackKind::Fix);
                            }
                            if visual.show_visual {
                                osd.show(
                                    "Aa",
                                    "Aa",
                                    FeedbackKind::Fix,
                                    visual.indicator_style,
                                    visual.osd_style,
                                    &visual.theme,
                                    visual.duration_ms,
                                );
                            }
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let reload_event = create_reload_event();

    let tray = if !headless {
        TrayIcon::create(
            |cmd| {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if poll_reload_event(st.reload_event) {
                            sync_config_from_disk(st);
                        }
                        let mut changed = true;
                        match cmd {
                            CMD_TOGGLE_ENABLED => {
                                st.engine.config.enabled = !st.engine.config.enabled;
                                if let Some(ref t) = st.tray {
                                    t.update_status(st.engine.config.enabled, st.engine.fixed_count);
                                }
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
                            _ => changed = false,
                        }
                        if changed {
                            let _ = st.engine.config.save_to_path(&Config::config_path());
                        }
                    }
                });
            },
            || {
                STATE.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .map(|st| TrayMenuState {
                            enabled: st.engine.config.enabled,
                            mode: st.engine.config.mode,
                            autostart: st.engine.config.start_with_os,
                            ui_lang: st.engine.config.ui_lang.clone(),
                            fixed_count: st.engine.fixed_count,
                        })
                        .unwrap_or(TrayMenuState {
                            enabled: true,
                            mode: SwitchMode::AutoFix,
                            autostart: true,
                            ui_lang: "ru".into(),
                            fixed_count: 0,
                        })
                })
            },
        )
    } else {
        None
    };

    STATE.with(|cell| {
        let fg = unsafe { GetForegroundWindow() as usize };
        let _ = worker_tx.send(WorkerJob::RefreshContext(fg));
        *cell.borrow_mut() = Some(HookState {
            engine,
            worker_tx,
            reload_event,
            tray,
            shared_ctx,
            pending_layouts,
            last_hwnd: fg,
            last_ctx_req_ms: now_ms(),
            last_unknown_hkl: 0,
            last_layout_refresh_ms: 0,
            last_led_layout: 0,
            shift_solo_armed: false,
            last_shift_tap_ms: 0,
        });
    });

    if (is_first_launch || open_settings_after_upgrade) && !headless {
        spawn_settings_window(0);
    }

    trim_memory();

    unsafe {
        let hinst = GetModuleHandleW(core::ptr::null());
        let kbd_hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0);
        if kbd_hook.is_null() {
            return Err("Failed to install WH_KEYBOARD_LL hook".into());
        }
        let mouse_hook: HHOOK = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);
        let win_event_hook: HWINEVENTHOOK = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            core::ptr::null_mut(),
            Some(foreground_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, core::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !win_event_hook.is_null() {
            UnhookWinEvent(win_event_hook);
        }
        UnhookWindowsHookEx(kbd_hook);
        if !mouse_hook.is_null() {
            UnhookWindowsHookEx(mouse_hook);
        }
    }

    STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });

    Ok(())
}

/// Event-driven foreground window watcher (0% idle CPU, runs OUTSIDE `WH_KEYBOARD_LL`).
unsafe extern "system" fn foreground_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut() {
            let h = hwnd as usize;
            if h != 0 && h != st.last_hwnd {
                st.last_hwnd = h;
                st.last_ctx_req_ms = now_ms();
                st.engine.process_event(InputEvent::ResetContext);
                let _ = st.worker_tx.send(WorkerJob::RefreshContext(h));
            }
        }
    });
}

/// Zero-blocking (~1 µs) foreground context lookup safe inside `WH_KEYBOARD_LL`.
/// Never calls `SHQueryUserNotificationState`, `OpenProcess`, or `QueryFullProcessImageNameW`
/// on the hook thread!
unsafe fn fast_context(st: &mut HookState, ts: u64) -> (String, bool, bool, bool) {
    let hwnd = GetForegroundWindow() as usize;
    let window_changed = st.last_hwnd != 0 && hwnd != 0 && hwnd != st.last_hwnd;
    if window_changed || ts.saturating_sub(st.last_ctx_req_ms) > 600 {
        st.last_hwnd = hwnd;
        st.last_ctx_req_ms = ts;
        let _ = st.worker_tx.send(WorkerJob::RefreshContext(hwnd));
    }
    if let Ok(g) = st.shared_ctx.try_lock() {
        if g.hwnd == hwnd {
            return (
                g.process_name.clone(),
                g.is_password,
                g.is_fullscreen_game,
                window_changed,
            );
        }
    }
    (String::new(), false, false, window_changed)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.last_ctx_req_ms = 0;
                    st.shift_solo_armed = false;
                    st.last_shift_tap_ms = 0;
                    st.engine.process_event(InputEvent::MouseClicked);
                }
            });
        }
    }
    CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
}

fn dispatch_engine_action(
    st: &mut HookState,
    action: EngineAction,
    cur_layout: u64,
) -> bool {
    let mut suppress_key = false;
    match action {
        EngineAction::None | EngineAction::UndoReplace { .. } => {}
        EngineAction::AutoReplace {
            target_layout,
            backspace_count,
            replacement,
            delimiter,
            from_badge,
            to_badge,
            feedback,
            show_osd,
        } => {
            suppress_key = true;
            if let Some(ref t) = st.tray {
                t.post_update_status(st.engine.config.enabled, st.engine.fixed_count);
            }
            let _ = st.worker_tx.send(WorkerJob::Replace {
                target_layout: Some(target_layout),
                backspace_count,
                text: replacement,
                delimiter,
                turn_off_caps: false,
                from_badge,
                to_badge,
                feedback,
                visual: snapshot_visual(&st.engine.config, show_osd),
                learned_ignore: None,
            });
        }
        EngineAction::FixCapsLock {
            backspace_count,
            replacement,
            delimiter,
            show_osd,
            ..
        } => {
            suppress_key = true;
            if let Some(ref t) = st.tray {
                t.post_update_status(st.engine.config.enabled, st.engine.fixed_count);
            }
            let _ = st.worker_tx.send(WorkerJob::Replace {
                target_layout: None,
                backspace_count,
                text: replacement,
                delimiter,
                turn_off_caps: true,
                from_badge: "Aa".into(),
                to_badge: "Aa".into(),
                feedback: FeedbackKind::Fix,
                visual: snapshot_visual(&st.engine.config, show_osd),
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
                visual: snapshot_visual(&st.engine.config, show_osd),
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
                visual: snapshot_visual(&st.engine.config, show_osd),
            });
        }
        EngineAction::ConvertSelection => {
            suppress_key = true;
            let show = st.engine.config.indicator_style != IndicatorStyle::None
                && st.engine.config.show_osd;
            let _ = st.worker_tx.send(WorkerJob::ConvertSelection {
                current_layout: cur_layout,
                visual: snapshot_visual(&st.engine.config, show),
            });
        }
        EngineAction::ConvertSelectionCase => {
            suppress_key = true;
            let show = st.engine.config.indicator_style != IndicatorStyle::None
                && st.engine.config.show_osd;
            let _ = st.worker_tx.send(WorkerJob::ConvertSelectionCase {
                visual: snapshot_visual(&st.engine.config, show),
            });
        }
        EngineAction::SwallowKey => {
            suppress_key = true;
        }
    }
    suppress_key
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let msg = wparam as u32;
    let kb = &*(lparam as *const KBDLLHOOKSTRUCT);

    if kb.dwExtraInfo == LAYO_MAGIC {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let vk = kb.vkCode as u16;
    let is_shift_vk = matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT);

    // Handle Double-Shift tap on WM_KEYUP (only when user opted into `double_shift_switch`)
    if msg == WM_KEYUP {
        if is_shift_vk {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.shift_solo_armed {
                        st.shift_solo_armed = false;
                        if st.engine.config.enabled && st.engine.config.double_shift_switch {
                            let ts = now_ms();
                            if ts.saturating_sub(st.last_shift_tap_ms) <= 320 {
                                st.last_shift_tap_ms = 0;
                                let (_, is_pw, is_game, _) = fast_context(st, ts);
                                if !(st.engine.config.pause_in_passwords && is_pw)
                                    && !(st.engine.config.pause_in_games && is_game)
                                {
                                    let cur_layout = foreground_layout();
                                    if cur_layout != 0 {
                                        let act = st.engine.process_event(
                                            InputEvent::ManualConvertPressed {
                                                current_layout: cur_layout,
                                                timestamp_ms: ts,
                                            },
                                        );
                                        dispatch_engine_action(st, act, cur_layout);
                                    }
                                }
                            } else {
                                st.last_shift_tap_ms = ts;
                            }
                        }
                    }
                }
            });
        }
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    if msg != WM_KEYDOWN && msg != WM_SYSKEYDOWN {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let sc = kb.scanCode as u16;
    let is_extended = (kb.flags & 0x01) != 0;

    let ctrl_down = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
    let alt_down = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
    let altgr_down = (GetAsyncKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0 && ctrl_down;
    let win_down = (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0;
    let shift_down = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
    let caps_on = (GetKeyState(VK_CAPITAL as i32) & 1) != 0;

    let eff_ctrl = ctrl_down && !altgr_down;
    let eff_alt = alt_down && !altgr_down;

    // Never process bare modifier/lock key presses (`LShift` sc=0x2A, `LCtrl` sc=0x1D live inside 0x02..=0x35!)
    if matches!(
        vk,
        VK_SHIFT
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_CONTROL
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_MENU
            | VK_LMENU
            | VK_RMENU
            | VK_LWIN
            | VK_RWIN
            | VK_CAPITAL
            | VK_NUMLOCK
            | VK_SCROLL
    ) {
        if is_shift_vk && !eff_ctrl && !eff_alt && !win_down {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.shift_solo_armed = true;
                }
            });
        } else {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.shift_solo_armed = false;
                }
            });
        }
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let mut suppress_key = false;

    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return;
        };

        // Any non-Shift key cancels a solo Shift tap
        st.shift_solo_armed = false;

        // Pre-warm audio stream on first keystroke after idle (1 ns atomic check when already hot)
        if st.engine.config.enabled && st.engine.config.sound_enabled {
            wake_audio();
        }

        if poll_reload_event(st.reload_event) {
            sync_config_from_disk(st);
        }

        let ts = now_ms();

        // 1. Global Pause/Resume hotkey
        if !win_down && matches_hotkey(&st.engine.config.hotkey_pause, vk, eff_ctrl, eff_alt, shift_down) {
            st.engine.config.enabled = !st.engine.config.enabled;
            if let Some(ref t) = st.tray {
                t.post_update_status(st.engine.config.enabled, st.engine.fixed_count);
            }
            let _ = st.worker_tx.send(WorkerJob::SaveConfig(st.engine.config.clone()));
            suppress_key = true;
            return;
        }

        // 2. Undo hotkey (`Ctrl+Z` / configured / `Esc`) — ONLY when Layo has a pending Undo!
        let is_undo_key = !win_down
            && (matches_hotkey(&st.engine.config.hotkey_undo, vk, eff_ctrl, eff_alt, shift_down)
                || (eff_ctrl && !eff_alt && !shift_down && vk == b'Z' as u16)
                || (!eff_ctrl && !eff_alt && !shift_down && vk == VK_ESCAPE));
        if is_undo_key && st.engine.has_pending_undo(ts) {
            let action = st.engine.process_event(InputEvent::UndoPressed { timestamp_ms: ts });
            if let EngineAction::UndoReplace {
                target_layout,
                backspace_count,
                restore_text,
                from_badge,
                to_badge,
                learned_ignore,
                show_osd,
            } = action
            {
                suppress_key = true;
                if let Some(ref t) = st.tray {
                    t.post_update_status(st.engine.config.enabled, st.engine.fixed_count);
                }
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout: Some(target_layout),
                    backspace_count,
                    text: restore_text,
                    delimiter: None,
                    turn_off_caps: false,
                    from_badge,
                    to_badge,
                    feedback: FeedbackKind::Undo,
                    visual: snapshot_visual(&st.engine.config, show_osd),
                    learned_ignore,
                });
                return;
            }
        }

        // 3. Convert Whole Last Line hotkey (default `Shift+Pause`)
        let is_convert_line_key = !win_down
            && matches_hotkey(
                &st.engine.config.hotkey_convert_line,
                vk,
                eff_ctrl,
                eff_alt,
                shift_down,
            );

        // 4. Convert Selected Case hotkey (default `Ctrl+Shift+U`)
        let is_convert_case_key = !win_down
            && matches_hotkey(
                &st.engine.config.hotkey_convert_case,
                vk,
                eff_ctrl,
                eff_alt,
                shift_down,
            );

        // 5. Manual Convert hotkey (configured, default `Ctrl+Shift+Space`, PLUS `Pause` for full keyboards!)
        let is_convert_key = !win_down
            && !is_convert_line_key
            && (matches_hotkey(&st.engine.config.hotkey_convert, vk, eff_ctrl, eff_alt, shift_down)
                || (!eff_ctrl && !eff_alt && !shift_down && vk == VK_PAUSE));

        if !is_convert_key && !is_convert_line_key && !is_convert_case_key && (eff_ctrl || eff_alt || win_down) {
            st.engine.process_event(InputEvent::ResetContext);
            return;
        }

        let cur_layout = foreground_layout();
        if cur_layout == 0 {
            return;
        }

        // Keep optional Scroll Lock LED synced with current keyboard layout (0% idle CPU)
        if st.engine.config.scroll_lock_led && cur_layout != st.last_led_layout {
            st.last_led_layout = cur_layout;
            if let Some(lmap) = st.engine.layouts.by_id(cur_layout) {
                let _ = st
                    .worker_tx
                    .send(WorkerJob::SyncScrollLed(lmap.script != ScriptFamily::Latin));
            }
        }

        // Apply any asynchronously refreshed OS layouts (zero `ToUnicodeEx` inside hook!)
        if let Ok(mut pending) = st.pending_layouts.try_lock() {
            if let Some(fresh_layouts) = pending.take() {
                let codes: Vec<&str> = fresh_layouts
                    .layouts
                    .iter()
                    .map(|l| l.lang_code.as_str())
                    .collect();
                let fresh_models = registry_for_languages(&codes);
                st.engine.update_layouts_and_models(fresh_layouts, fresh_models);
            }
        }

        // Dynamic OS layout hot-reload when user adds a new language in Windows Settings (off-thread!)
        if st.engine.layouts.by_id(cur_layout).is_none()
            && (cur_layout != st.last_unknown_hkl || ts.saturating_sub(st.last_layout_refresh_ms) > 3000)
        {
            st.last_unknown_hkl = cur_layout;
            st.last_layout_refresh_ms = ts;
            let _ = st.worker_tx.send(WorkerJob::RefreshLayouts);
        }

        let action = if is_convert_line_key {
            let (_, is_pw, _, _) = fast_context(st, ts);
            if !st.engine.config.enabled || (st.engine.config.pause_in_passwords && is_pw) {
                EngineAction::None
            } else {
                st.engine.process_event(InputEvent::ConvertLinePressed {
                    current_layout: cur_layout,
                    timestamp_ms: ts,
                })
            }
        } else if is_convert_case_key {
            let (_, is_pw, _, _) = fast_context(st, ts);
            if !st.engine.config.enabled || (st.engine.config.pause_in_passwords && is_pw) {
                EngineAction::None
            } else {
                st.engine.process_event(InputEvent::ConvertCasePressed)
            }
        } else if is_convert_key {
            let (_, is_pw, _, _) = fast_context(st, ts);
            if !st.engine.config.enabled || (st.engine.config.pause_in_passwords && is_pw) {
                EngineAction::None
            } else {
                st.engine.process_event(InputEvent::ManualConvertPressed {
                    current_layout: cur_layout,
                    timestamp_ms: ts,
                })
            }
        } else if vk == VK_BACK {
            st.engine.process_event(InputEvent::Backspace)
        } else if matches!(vk, VK_LEFT | VK_RIGHT) {
            st.engine.process_event(InputEvent::CursorNavigated)
        } else if matches!(vk, VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
            st.engine.process_event(InputEvent::MouseClicked)
        } else if vk == VK_DELETE {
            st.engine.process_event(InputEvent::ResetContext)
        } else if vk == VK_SPACE || vk == VK_RETURN || vk == VK_TAB {
            let delim = match vk {
                VK_RETURN => '\r',
                VK_TAB => '\t',
                _ => ' ',
            };
            let (proc_name, is_pw, is_game, win_changed) = fast_context(st, ts);
            if win_changed {
                st.engine.process_event(InputEvent::ResetContext);
            }
            if vk == VK_TAB || vk == VK_RETURN {
                st.last_ctx_req_ms = 0;
            }
            st.engine.process_event(InputEvent::Delimiter {
                ch: delim,
                current_layout: cur_layout,
                process_name: proc_name,
                is_password: is_pw,
                is_fullscreen_game: is_game,
                timestamp_ms: ts,
            })
        } else if !is_extended && (((0x02..=0x35).contains(&sc) && sc != 0x1D && sc != 0x2A) || sc == 0x56) {
            let (proc_name, is_pw, is_game, win_changed) = fast_context(st, ts);
            if win_changed {
                st.engine.process_event(InputEvent::ResetContext);
            }
            st.engine.process_event(InputEvent::KeyDown {
                key: KeyStroke {
                    scancode: sc,
                    shift: shift_down,
                    caps_lock: caps_on,
                    altgr: altgr_down,
                    produced_len: 0,
                },
                current_layout: cur_layout,
                process_name: proc_name,
                is_password: is_pw,
                is_fullscreen_game: is_game,
                timestamp_ms: ts,
            })
        } else {
            EngineAction::None
        };

        suppress_key = dispatch_engine_action(st, action, cur_layout);
    });

    if suppress_key {
        1
    } else {
        CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
    }
}
