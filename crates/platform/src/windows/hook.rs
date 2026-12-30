//! Low-level Windows keyboard & mouse hooks (`WH_KEYBOARD_LL` + `WH_MOUSE_LL`).
//! Features:
//! - ~5µs cached context lookup per HWND + 4-signal gaming detector
//! - Mid-word edit protection (`CursorNavigated` / `MouseClicked` / `Backspace` on empty buffer)
//! - Hardware-verified accidental CapsLock fix (`пРИВЕТ -> Привет`, immune to `iPHONE`)
//! - `Ctrl+Z` Undo + dynamic hotkey matching (`Ctrl+Shift+Space` + `Pause` for laptops & desktops)
//! - Dynamic OS layout hot-reload + `Arc<LayoutTable>` zero-duplicate sharing + working-set trim

use crate::windows::context::{
    active_process_info, is_gaming_context, is_password_field, trim_memory,
};
use crate::windows::inject::{
    convert_selected_text, replay_ascii_to_ime, replace_text, switch_layout, toggle_capslock,
    LAYO_MAGIC,
};
use crate::windows::ipc::{create_reload_event, poll_reload_event, SingleInstanceGuard};
use crate::windows::layout::{foreground_layout, query_installed_layouts};
use crate::windows::osd::OsdController;
use crate::windows::tray::{
    set_autostart, spawn_settings_window, TrayIcon, TrayMenuState, CMD_MODE_AUTO, CMD_MODE_MANUAL,
    CMD_MODE_NOTIFY, CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_ENABLED,
};
use layo_core::buffer::KeyStroke;
use layo_core::config::{Config, OsdStyle};
use layo_core::engine::{Engine, EngineAction, InputEvent};
use layo_core::keymap::LayoutTable;
use layo_core::packs::registry_for_languages;
use layo_core::rules::SwitchMode;
use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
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
    TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

enum WorkerJob {
    Replace {
        target_layout: Option<u64>,
        backspace_count: usize,
        text: String,
        delimiter: Option<char>,
        turn_off_caps: bool,
        from_badge: String,
        to_badge: String,
        is_undo: bool,
        show_osd: bool,
        osd_style: OsdStyle,
        theme: String,
        osd_duration_ms: u32,
        learned_ignore: Option<String>,
    },
    SwitchOnly {
        target_layout: u64,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
        osd_style: OsdStyle,
        theme: String,
        osd_duration_ms: u32,
    },
    ImeReplay {
        target_layout: u64,
        backspace_count: usize,
        latin_keys: String,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
        osd_style: OsdStyle,
        theme: String,
        osd_duration_ms: u32,
    },
    ConvertSelection {
        current_layout: u64,
        show_osd: bool,
        osd_style: OsdStyle,
        theme: String,
        osd_duration_ms: u32,
    },
    UpdateLayouts(Arc<LayoutTable>),
}

struct CachedContext {
    hwnd: HWND,
    checked_at_ms: u64,
    process_name: String,
    is_password: bool,
    is_fullscreen_game: bool,
}

impl Default for CachedContext {
    fn default() -> Self {
        Self {
            hwnd: core::ptr::null_mut(),
            checked_at_ms: 0,
            process_name: String::new(),
            is_password: false,
            is_fullscreen_game: false,
        }
    }
}

struct HookState {
    engine: Engine<'static>,
    worker_tx: Sender<WorkerJob>,
    reload_event: HANDLE,
    tray: Option<TrayIcon>,
    ctx_cache: CachedContext,
    last_unknown_hkl: u64,
    last_layout_refresh_ms: u64,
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
        t.set_paused(!new_cfg.enabled);
    }
    st.engine.reload_config(new_cfg);
    if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
        st.engine.rules.load_ignore_text(&ign);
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

/// Start the Windows native Layo daemon (single-instance, tray icon, hooks, Sonoma bubble OSD).
pub fn run_daemon(headless: bool) -> Result<(), String> {
    // Enable Per-Monitor V2 DPI awareness BEFORE any window/caret/tray/monitor calls so coordinates
    // and tray icons are razor-sharp and never mispositioned on 125% / 150% / 200% displays!
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let Some(_guard) = SingleInstanceGuard::try_acquire() else {
        if !headless {
            spawn_settings_window(0);
        }
        return Ok(());
    };

    let cfg_path = Config::config_path();
    let is_first_launch = !cfg_path.exists();
    if is_first_launch {
        let _ = Config::default().save_to_path(&cfg_path);
    }
    let config = Config::load_from_path(&cfg_path);

    let layouts = query_installed_layouts();
    let lang_codes: Vec<&str> = layouts.layouts.iter().map(|l| l.lang_code.as_str()).collect();
    let models = registry_for_languages(&lang_codes);

    let mut worker_layouts = Arc::new(layouts.clone());
    let mut engine = Engine::new(config, layouts, models);
    if let Ok(ignore_txt) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ignore_txt);
    }

    let osd = OsdController::spawn();
    let (worker_tx, worker_rx) = mpsc::channel::<WorkerJob>();

    thread::Builder::new()
        .name("layo-worker".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            for job in worker_rx {
                match job {
                    WorkerJob::UpdateLayouts(new_tbl) => {
                        worker_layouts = new_tbl;
                    }
                    WorkerJob::Replace {
                        target_layout,
                        backspace_count,
                        text,
                        delimiter,
                        turn_off_caps,
                        from_badge,
                        to_badge,
                        is_undo,
                        show_osd,
                        osd_style,
                        theme,
                        osd_duration_ms,
                        learned_ignore,
                    } => {
                        if let Some(tl) = target_layout {
                            switch_layout(tl);
                        }
                        if turn_off_caps {
                            toggle_capslock();
                        }
                        replace_text(backspace_count, &text, delimiter);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, is_undo, osd_style, &theme, osd_duration_ms);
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
                        osd_style,
                        theme,
                        osd_duration_ms,
                    } => {
                        switch_layout(target_layout);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, false, osd_style, &theme, osd_duration_ms);
                        }
                    }
                    WorkerJob::ImeReplay {
                        target_layout,
                        backspace_count,
                        latin_keys,
                        from_badge,
                        to_badge,
                        show_osd,
                        osd_style,
                        theme,
                        osd_duration_ms,
                    } => {
                        switch_layout(target_layout);
                        replay_ascii_to_ime(backspace_count, &latin_keys);
                        if show_osd {
                            osd.show(&from_badge, &to_badge, false, osd_style, &theme, osd_duration_ms);
                        }
                    }
                    WorkerJob::ConvertSelection {
                        current_layout,
                        show_osd,
                        osd_style,
                        theme,
                        osd_duration_ms,
                    } => {
                        if let Some((from_b, to_b)) =
                            convert_selected_text(&worker_layouts, current_layout)
                        {
                            if show_osd {
                                osd.show(&from_b, &to_b, false, osd_style, &theme, osd_duration_ms);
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
                        // Sync any recent Settings UI changes first so tray clicks NEVER overwrite fresh config!
                        if poll_reload_event(st.reload_event) {
                            sync_config_from_disk(st);
                        }
                        let mut changed = true;
                        match cmd {
                            CMD_TOGGLE_ENABLED => {
                                st.engine.config.enabled = !st.engine.config.enabled;
                                if let Some(ref t) = st.tray {
                                    t.set_paused(!st.engine.config.enabled);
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
                            autostart: false,
                            ui_lang: "auto".into(),
                            fixed_count: 0,
                        })
                })
            },
        )
    } else {
        None
    };

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(HookState {
            engine,
            worker_tx,
            reload_event,
            tray,
            ctx_cache: CachedContext::default(),
            last_unknown_hkl: 0,
            last_layout_refresh_ms: 0,
        });
    });

    if is_first_launch && !headless {
        spawn_settings_window(0);
    }

    // Trim startup working-set pages so background daemon sits lean under 2 MB RAM!
    trim_memory();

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

    // Explicitly drop HookState (removes tray icon cleanly + closes reload_event handle!)
    STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });

    Ok(())
}

unsafe fn cached_context(cache: &mut CachedContext, ts: u64) -> (String, bool, bool, bool) {
    let hwnd = GetForegroundWindow();
    let window_changed = !cache.hwnd.is_null() && hwnd != cache.hwnd;
    if hwnd != cache.hwnd || ts.saturating_sub(cache.checked_at_ms) > 350 {
        cache.hwnd = hwnd;
        cache.checked_at_ms = ts;
        let (proc_name, full_lower) = active_process_info();
        cache.is_fullscreen_game = is_gaming_context(&proc_name, &full_lower);
        cache.process_name = proc_name;
        cache.is_password = is_password_field();
    }
    (
        cache.process_name.clone(),
        cache.is_password,
        cache.is_fullscreen_game,
        window_changed,
    )
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.ctx_cache.checked_at_ms = 0;
                    st.engine.process_event(InputEvent::MouseClicked);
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

    if kb.dwExtraInfo == LAYO_MAGIC {
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let vk = kb.vkCode as u16;
    let sc = kb.scanCode as u16;
    let is_extended = (kb.flags & 0x01) != 0;

    // Never process bare modifier/lock key presses (`LShift` sc=0x2A, `LCtrl` sc=0x1D live inside 0x02..=0x35!):
    // letting them enter `Engine::KeyDown` pushes phantom keys into the buffer and inflates `backspace_count`!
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
        return CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam);
    }

    let ctrl_down = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
    let alt_down = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
    let altgr_down = (GetAsyncKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0 && ctrl_down;
    let win_down = (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0;
    let shift_down = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
    let caps_on = (GetKeyState(VK_CAPITAL as i32) & 1) != 0;

    let eff_ctrl = ctrl_down && !altgr_down;
    let eff_alt = alt_down && !altgr_down;

    let mut suppress_key = false;

    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return;
        };

        if poll_reload_event(st.reload_event) {
            sync_config_from_disk(st);
        }

        let ts = now_ms();

        // 1. Global Pause/Resume hotkey
        if !win_down && matches_hotkey(&st.engine.config.hotkey_pause, vk, eff_ctrl, eff_alt, shift_down) {
            st.engine.config.enabled = !st.engine.config.enabled;
            if let Some(ref t) = st.tray {
                t.set_paused(!st.engine.config.enabled);
            }
            let _ = st.engine.config.save_to_path(&Config::config_path());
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
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout: Some(target_layout),
                    backspace_count,
                    text: restore_text,
                    delimiter: None,
                    turn_off_caps: false,
                    from_badge,
                    to_badge,
                    is_undo: true,
                    show_osd,
                    osd_style: st.engine.config.osd_style,
                    theme: st.engine.config.theme.clone(),
                    osd_duration_ms: st.engine.config.osd_duration_ms,
                    learned_ignore,
                });
                return;
            }
        }

        // 3. Manual Convert hotkey (configured, default `Ctrl+Shift+Space`, PLUS `Pause` for full keyboards!)
        let is_convert_key = !win_down
            && (matches_hotkey(&st.engine.config.hotkey_convert, vk, eff_ctrl, eff_alt, shift_down)
                || (!eff_ctrl && !eff_alt && !shift_down && vk == VK_PAUSE));

        if !is_convert_key && (eff_ctrl || eff_alt || win_down) {
            st.engine.process_event(InputEvent::ResetContext);
            return;
        }

        let cur_layout = foreground_layout();
        if cur_layout == 0 {
            return;
        }

        // Dynamic OS layout hot-reload when user adds a new language in Windows Settings
        // Rate-limited & deduplicated so an unlisted HKL never triggers a per-keystroke reload storm!
        if st.engine.layouts.by_id(cur_layout).is_none()
            && (cur_layout != st.last_unknown_hkl || ts.saturating_sub(st.last_layout_refresh_ms) > 3000)
        {
            st.last_unknown_hkl = cur_layout;
            st.last_layout_refresh_ms = ts;
            let fresh_layouts = query_installed_layouts();
            let codes: Vec<&str> = fresh_layouts
                .layouts
                .iter()
                .map(|l| l.lang_code.as_str())
                .collect();
            let fresh_models = registry_for_languages(&codes);
            let arc_tbl = Arc::new(fresh_layouts.clone());
            st.engine.update_layouts_and_models(fresh_layouts, fresh_models);
            let _ = st.worker_tx.send(WorkerJob::UpdateLayouts(arc_tbl));
        }

        let action = if is_convert_key {
            let (_, is_pw, _, _) = cached_context(&mut st.ctx_cache, ts);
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
        } else if matches!(
            vk,
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT
        ) {
            st.engine.process_event(InputEvent::CursorNavigated)
        } else if vk == VK_DELETE {
            st.engine.process_event(InputEvent::ResetContext)
        } else if vk == VK_SPACE || vk == VK_RETURN || vk == VK_TAB {
            let delim = match vk {
                VK_RETURN => '\r',
                VK_TAB => '\t',
                _ => ' ',
            };
            let (proc_name, is_pw, is_game, win_changed) = cached_context(&mut st.ctx_cache, ts);
            if win_changed {
                st.engine.process_event(InputEvent::ResetContext);
            }
            // Invalidate password cache on Tab/Enter so tabbing from username -> password field
            // immediately re-checks `ES_PASSWORD` on the very first keystroke!
            if vk == VK_TAB || vk == VK_RETURN {
                st.ctx_cache.checked_at_ms = 0;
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
            let (proc_name, is_pw, is_game, win_changed) = cached_context(&mut st.ctx_cache, ts);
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

        let dur = st.engine.config.osd_duration_ms;
        let style = st.engine.config.osd_style;
        let theme = st.engine.config.theme.clone();

        match action {
            EngineAction::None | EngineAction::UndoReplace { .. } => {}
            EngineAction::AutoReplace {
                target_layout,
                backspace_count,
                replacement,
                delimiter,
                from_badge,
                to_badge,
                show_osd,
            } => {
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout: Some(target_layout),
                    backspace_count,
                    text: replacement,
                    delimiter,
                    turn_off_caps: false,
                    from_badge,
                    to_badge,
                    is_undo: false,
                    show_osd,
                    osd_style: style,
                    theme,
                    osd_duration_ms: dur,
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
                let _ = st.worker_tx.send(WorkerJob::Replace {
                    target_layout: None,
                    backspace_count,
                    text: replacement,
                    delimiter,
                    turn_off_caps: true,
                    from_badge: "Aa".into(),
                    to_badge: "Aa".into(),
                    is_undo: false,
                    show_osd,
                    osd_style: style,
                    theme,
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
                    osd_style: style,
                    theme,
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
                    osd_style: style,
                    theme,
                    osd_duration_ms: dur,
                });
            }
            EngineAction::ConvertSelection => {
                suppress_key = true;
                let _ = st.worker_tx.send(WorkerJob::ConvertSelection {
                    current_layout: cur_layout,
                    show_osd: st.engine.config.show_osd,
                    osd_style: style,
                    theme,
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
