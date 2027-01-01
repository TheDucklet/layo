//! `layo-settings-ui` — On-demand localized native Settings UI process for Layo v0.5.
//! Features:
//! - Crisp embedded 32×32 window & taskbar icon (`tao::window::Icon`)
//! - Native Windows 11 Dark Titlebar sync (`DWMWA_USE_IMMERSIVE_DARK_MODE`)
//! - Russian primary default language + live switcher (RU / EN / Auto / UK / DE / ES / FR / ZH / AR)
//! - Green ON / Grey OFF toggles, Autostart at top of General, per-tab Reset + Global Reset
//! - Snippets / Abbreviations with dynamic `{дата}` / `{время}` / `{iso}` / `{буфер}` placeholders
//! - Searchable running-apps picker (zero Windows system utilities)
//! - Live visual indicator preview + sound preview + native Export/Import backup `.toml`
//! - Live full-engine Phrase Test Lab

use layo_core::config::{Config, IndicatorStyle, OsdStyle, Snippet, SnippetMode};
use layo_core::engine::{Engine, EngineAction, FeedbackKind, InputEvent};
use layo_core::keymap::LayoutTable;
use layo_core::packs::{registry_all, ALL_PACKS};
use layo_core::rules::{AppRule, RuleStore, SwitchMode};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

const HTML_UI: &str = include_str!("../ui/index.html");
const WINDOW_ICON_RGBA: &[u8] = include_bytes!("../../../assets/layo_32.rgba");

pub struct SettingsCallbacks {
    pub tz_offset_secs: i32,
    pub on_saved: Box<dyn Fn(bool) + Send + Sync>,
    pub on_test_sound: Box<dyn Fn() + Send + Sync>,
    pub on_preview_indicator: Box<dyn Fn(IndicatorStyle, OsdStyle, String, u32) + Send + Sync>,
    pub on_pick_save: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    pub on_pick_open: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    pub on_open_url: Box<dyn Fn(String) + Send + Sync>,
}

enum UserEvent {
    EvalScript(String),
    ApplyTheme(String),
}

pub fn run_settings_window(
    config: Config,
    layouts: LayoutTable,
    running_apps: Vec<(String, String)>,
    system_ui_lang: &str,
    fixed_count: u32,
    callbacks: SettingsCallbacks,
) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let win_icon = Icon::from_rgba(WINDOW_ICON_RGBA.to_vec(), 32, 32).ok();

    let window = WindowBuilder::new()
        .with_title("Layo")
        .with_window_icon(win_icon)
        .with_inner_size(LogicalSize::new(800.0, 590.0))
        .with_min_inner_size(LogicalSize::new(640.0, 460.0))
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    apply_native_titlebar_theme(&window, &config.theme);

    let live_cfg = Arc::new(Mutex::new(config.clone()));
    let sys_lang_owned = system_ui_lang.to_string();
    let layouts_for_ipc = layouts.clone();
    let apps_for_ipc = running_apps;
    let cfg_for_ipc = live_cfg.clone();
    let cb = Arc::new(callbacks);

    let web_data_dir = webview_data_dir();
    let _ = std::fs::create_dir_all(&web_data_dir);
    let mut web_ctx = WebContext::new(Some(web_data_dir));

    let builder = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_html(HTML_UI)
        .with_ipc_handler(move |req| {
            let body = req.body();
            if body == "INIT" {
                let cfg_snap = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                let init_json = build_init_json(
                    &cfg_snap,
                    &layouts_for_ipc,
                    &apps_for_ipc,
                    &sys_lang_owned,
                    fixed_count,
                );
                let script = format!("window.__hydrate({});", init_json);
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            } else if body == "TEST_SOUND" {
                (cb.on_test_sound)();
            } else if let Some(url) = body.strip_prefix("OPEN_URL:") {
                if url.starts_with("https://") {
                    (cb.on_open_url)(url.to_string());
                }
            } else if body == "TEST_INDICATOR" {
                let cfg_snap = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                let preview_style = if cfg_snap.indicator_style == IndicatorStyle::None {
                    IndicatorStyle::EdgeGlow
                } else {
                    cfg_snap.indicator_style
                };
                (cb.on_preview_indicator)(
                    preview_style,
                    cfg_snap.osd_style,
                    cfg_snap.theme,
                    cfg_snap.osd_duration_ms,
                );
            } else if body == "EXPORT_BACKUP" {
                let cfg_snap = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                let cb_clone = cb.clone();
                let proxy_clone = proxy.clone();
                std::thread::spawn(move || {
                    if let Some(path) = (cb_clone.on_pick_save)() {
                        let mut rs = RuleStore::default();
                        if let Ok(txt) = std::fs::read_to_string(Config::ignore_path()) {
                            rs.load_ignore_text(&txt);
                        }
                        let mut ignores: Vec<String> = rs.ignore_words.into_iter().collect();
                        ignores.sort_unstable();
                        let content = cfg_snap.export_backup_toml(&ignores);
                        let status = if std::fs::write(&path, content).is_ok() {
                            "exported"
                        } else {
                            "error"
                        };
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let script = format!(
                            "window.__onBackupResult({}, {});",
                            json_escape(status),
                            json_escape(&name)
                        );
                        let _ = proxy_clone.send_event(UserEvent::EvalScript(script));
                    }
                });
            } else if body == "IMPORT_BACKUP" {
                let cb_clone = cb.clone();
                let proxy_clone = proxy.clone();
                let cfg_mutex = cfg_for_ipc.clone();
                let layouts_c = layouts_for_ipc.clone();
                let apps_c = apps_for_ipc.clone();
                let sys_lang_c = sys_lang_owned.clone();
                std::thread::spawn(move || {
                    if let Some(path) = (cb_clone.on_pick_open)() {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            let (imported_cfg, imported_ignores) = Config::import_backup_toml(&text);
                            let theme_str = imported_cfg.theme.clone();
                            let autostart = imported_cfg.start_with_os;
                            if let Ok(mut guard) = cfg_mutex.lock() {
                                *guard = imported_cfg.clone();
                            }
                            let _ = imported_cfg.save_to_path(&Config::config_path());
                            if let Some(words) = imported_ignores {
                                let mut rs = RuleStore::default();
                                for w in words {
                                    rs.add_ignore(&w);
                                }
                                let ign_path = Config::ignore_path();
                                if let Some(p) = ign_path.parent() {
                                    let _ = std::fs::create_dir_all(p);
                                }
                                let _ = std::fs::write(&ign_path, rs.save_ignore_text());
                            }
                            let _ = proxy_clone.send_event(UserEvent::ApplyTheme(theme_str));
                            (cb_clone.on_saved)(autostart);
                            let init_json = build_init_json(
                                &imported_cfg,
                                &layouts_c,
                                &apps_c,
                                &sys_lang_c,
                                fixed_count,
                            );
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let script = format!(
                                "window.__hydrate({}); window.__onBackupResult(\"imported\", {});",
                                init_json,
                                json_escape(&name)
                            );
                            let _ = proxy_clone.send_event(UserEvent::EvalScript(script));
                        } else {
                            let _ = proxy_clone.send_event(UserEvent::EvalScript(
                                "window.__onBackupResult(\"error\", \"\");".into(),
                            ));
                        }
                    }
                });
            } else if let Some(phrase) = body.strip_prefix("TEST:") {
                let cfg_snap = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                let result = run_test_phrase(phrase, &layouts_for_ipc, cfg_snap, cb.tz_offset_secs);
                let script = format!("window.__onTestResult({});", json_escape(&result));
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            } else if let Some(payload) = body.strip_prefix("SAVE:") {
                let base_cfg = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                if let Some((new_cfg, ignores)) = parse_save_payload(base_cfg, payload) {
                    let theme_str = new_cfg.theme.clone();
                    let autostart = new_cfg.start_with_os;
                    if let Ok(mut guard) = cfg_for_ipc.lock() {
                        *guard = new_cfg.clone();
                    }
                    let _ = new_cfg.save_to_path(&Config::config_path());
                    let mut rs = RuleStore::default();
                    for w in ignores {
                        rs.add_ignore(&w);
                    }
                    let ign_path = Config::ignore_path();
                    if let Some(p) = ign_path.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    let _ = std::fs::write(&ign_path, rs.save_ignore_text());
                    let _ = proxy.send_event(UserEvent::ApplyTheme(theme_str));
                    (cb.on_saved)(autostart);
                }
            } else if let Some(tab) = body.strip_prefix("RESET_TAB:") {
                let mut cfg_snap = cfg_for_ipc.lock().map(|g| g.clone()).unwrap_or_default();
                if tab == "exceptions" {
                    let rs = RuleStore::default();
                    let ign_path = Config::ignore_path();
                    if let Some(p) = ign_path.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    let _ = std::fs::write(&ign_path, rs.save_ignore_text());
                } else {
                    cfg_snap.reset_section(tab);
                    let _ = cfg_snap.save_to_path(&Config::config_path());
                }
                let theme_str = cfg_snap.theme.clone();
                let autostart = cfg_snap.start_with_os;
                if let Ok(mut guard) = cfg_for_ipc.lock() {
                    *guard = cfg_snap.clone();
                }
                let _ = proxy.send_event(UserEvent::ApplyTheme(theme_str));
                (cb.on_saved)(autostart);
                let init_json = build_init_json(
                    &cfg_snap,
                    &layouts_for_ipc,
                    &apps_for_ipc,
                    &sys_lang_owned,
                    fixed_count,
                );
                let script = format!("window.__hydrate({});", init_json);
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            } else if body == "RESET_ALL" || body == "RESET" {
                let def = Config::default();
                let theme_str = def.theme.clone();
                let autostart = def.start_with_os;
                if let Ok(mut guard) = cfg_for_ipc.lock() {
                    *guard = def.clone();
                }
                let _ = def.save_to_path(&Config::config_path());
                let rs = RuleStore::default();
                let ign_path = Config::ignore_path();
                if let Some(p) = ign_path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::write(&ign_path, rs.save_ignore_text());
                let _ = proxy.send_event(UserEvent::ApplyTheme(theme_str));
                (cb.on_saved)(autostart);
                let init_json = build_init_json(
                    &def,
                    &layouts_for_ipc,
                    &apps_for_ipc,
                    &sys_lang_owned,
                    fixed_count,
                );
                let script = format!("window.__hydrate({});", init_json);
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            }
        });

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .ok_or_else(|| "Failed to obtain GTK vbox for Settings window".to_string())?;
        builder.build_gtk(vbox).map_err(|e| e.to_string())?
    };

    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window).map_err(|e| e.to_string())?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::EvalScript(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(UserEvent::ApplyTheme(theme)) => {
                apply_native_titlebar_theme(&window, &theme);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

#[cfg(windows)]
fn apply_native_titlebar_theme(window: &tao::window::Window, theme: &str) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
    };

    let dark: i32 = match theme {
        "dark" => 1,
        "light" => 0,
        _ => unsafe {
            let subkey: Vec<u16> =
                "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                    .encode_utf16()
                    .collect();
            let valname: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
            let mut hkey = core::ptr::null_mut();
            let mut is_dark = 1i32;
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
                let mut data: u32 = 1;
                let mut size = core::mem::size_of::<u32>() as u32;
                if RegQueryValueExW(
                    hkey,
                    valname.as_ptr(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    &mut data as *mut u32 as *mut u8,
                    &mut size,
                ) == 0
                {
                    is_dark = if data == 0 { 1 } else { 0 };
                }
                RegCloseKey(hkey);
            }
            is_dark
        },
    };

    unsafe {
        let hwnd = window.hwnd() as *mut core::ffi::c_void;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const i32 as *const core::ffi::c_void,
            core::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_native_titlebar_theme(_window: &tao::window::Window, _theme: &str) {}

/// Full-engine Phrase Test Lab: simulates typing the entire phrase through the real `Engine`
/// with the user's live config (URLs, snippets + live date/time, auto-cap, auto-yo, typos & hyphens!).
fn run_test_phrase(phrase: &str, table: &LayoutTable, mut cfg: Config, tz_offset_secs: i32) -> String {
    cfg.enabled = true;
    cfg.mode = SwitchMode::AutoFix;

    let models = registry_all();
    let Some(src) = table
        .layouts
        .iter()
        .max_by(|a, b| {
            let ca = a.text_to_keys(phrase).iter().flatten().count();
            let cb = b.text_to_keys(phrase).iter().flatten().count();
            ca.cmp(&cb).then_with(|| {
                let sa: f32 = models
                    .get(&a.lang_code)
                    .map(|m| phrase.split_whitespace().map(|w| m.score_word(w)).sum())
                    .unwrap_or(-100.0);
                let sb: f32 = models
                    .get(&b.lang_code)
                    .map(|m| phrase.split_whitespace().map(|w| m.score_word(w)).sum())
                    .unwrap_or(-100.0);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })
        })
        .cloned()
    else {
        return "No OS keyboard layouts detected.".into();
    };

    let mut engine = Engine::new(cfg, table.clone(), models);
    engine.set_tz_offset_secs(tz_offset_secs);
    if let Ok(ign) = std::fs::read_to_string(Config::ignore_path()) {
        engine.rules.load_ignore_text(&ign);
    }
    let mut cur_layout = src.id;
    let mut output = String::new();
    let mut events_log: Vec<String> = Vec::new();
    let mut ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1_700_000_000_000);

    let mut chars_with_space: Vec<char> = phrase.chars().collect();
    if !matches!(
        chars_with_space.last(),
        Some(' ' | '!' | '?' | ')' | '&' | '/' | '^' | '$')
    ) {
        chars_with_space.push(' ');
    }

    for ch in chars_with_space {
        ts += 25;
        if ch == ' ' {
            let act = engine.process_event(InputEvent::Delimiter {
                ch: ' ',
                current_layout: cur_layout,
                process_name: "TestLab".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: ts,
            });
            apply_test_action(&mut output, &mut cur_layout, &mut events_log, act, Some(' '));
        } else {
            let cur_map = table.by_id(cur_layout).unwrap_or(&src);
            let key_opt = src
                .text_to_keys(&ch.to_string())
                .into_iter()
                .next()
                .flatten()
                .or_else(|| {
                    cur_map
                        .text_to_keys(&ch.to_string())
                        .into_iter()
                        .next()
                        .flatten()
                });
            if let Some(ks) = key_opt {
                let act = engine.process_event(InputEvent::KeyDown {
                    key: ks,
                    current_layout: cur_layout,
                    process_name: "TestLab".into(),
                    is_password: false,
                    is_fullscreen_game: false,
                    timestamp_ms: ts,
                });
                if act == EngineAction::None {
                    let mapped = cur_map.map_key(ks);
                    if !mapped.is_empty() {
                        output.push_str(mapped);
                    } else {
                        output.push(ch);
                    }
                } else {
                    apply_test_action(&mut output, &mut cur_layout, &mut events_log, act, None);
                }
            } else {
                output.push(ch);
            }
        }
    }

    let final_txt = output.trim_end();
    if events_log.is_empty() {
        format!("\"{}\"  →  unchanged [{}]", final_txt, src.badge)
    } else {
        format!("\"{}\"  ({})", final_txt, events_log.join(", "))
    }
}

fn pop_utf16_units(s: &mut String, mut units: usize) {
    while units > 0 {
        let Some(ch) = s.pop() else { break };
        units = units.saturating_sub(ch.len_utf16());
    }
}

fn apply_test_action(
    output: &mut String,
    cur_layout: &mut u64,
    log: &mut Vec<String>,
    act: EngineAction,
    fallback_delim: Option<char>,
) {
    match act {
        EngineAction::None => {
            if let Some(d) = fallback_delim {
                output.push(d);
            }
        }
        EngineAction::AutoReplace {
            target_layout,
            backspace_count,
            replacement,
            delimiter,
            from_badge,
            to_badge,
            feedback,
            ..
        } => {
            pop_utf16_units(output, backspace_count);
            output.push_str(&replacement);
            if let Some(d) = delimiter {
                output.push(d);
            }
            *cur_layout = target_layout;
            if from_badge != to_badge {
                log.push(format!("{}→{}", from_badge, to_badge));
            } else if feedback == FeedbackKind::Fix {
                log.push("fixed".into());
            }
        }
        EngineAction::FixCapsLock {
            backspace_count,
            replacement,
            delimiter,
            ..
        } => {
            pop_utf16_units(output, backspace_count);
            output.push_str(&replacement);
            if let Some(d) = delimiter {
                output.push(d);
            }
            log.push("CapsLock→Aa".into());
        }
        EngineAction::ImeReplay {
            target_layout,
            backspace_count,
            to_badge,
            latin_keys,
            from_badge,
            ..
        } => {
            pop_utf16_units(output, backspace_count);
            output.push_str(&latin_keys);
            *cur_layout = target_layout;
            log.push(format!("IME {}→{}: {}", from_badge, to_badge, latin_keys));
        }
        EngineAction::SwallowKey => {}
        _ => {}
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn build_init_json(
    cfg: &Config,
    layouts: &LayoutTable,
    running_apps: &[(String, String)],
    sys_lang: &str,
    fixed_count: u32,
) -> String {
    let mut rules_json = String::from("[");
    for (i, r) in cfg.app_rules.iter().enumerate() {
        if i > 0 {
            rules_json.push(',');
        }
        rules_json.push_str(&format!(
            "{{\"process_name\":{},\"mode\":{}}}",
            json_escape(&r.process_name),
            json_escape(r.mode.as_str())
        ));
    }
    rules_json.push(']');

    let mut snippets_json = String::from("[");
    for (i, s) in cfg.snippets.iter().enumerate() {
        if i > 0 {
            snippets_json.push(',');
        }
        snippets_json.push_str(&format!(
            "{{\"trigger\":{},\"expansion\":{}}}",
            json_escape(&s.trigger),
            json_escape(&s.expansion)
        ));
    }
    snippets_json.push(']');

    let mut running_json = String::from("[");
    for (i, (label, exe)) in running_apps.iter().enumerate() {
        if i > 0 {
            running_json.push(',');
        }
        running_json.push_str(&format!(
            "{{\"label\":{},\"exe\":{}}}",
            json_escape(label),
            json_escape(exe)
        ));
    }
    running_json.push(']');

    let mut layouts_json = String::from("[");
    for (i, l) in layouts.layouts.iter().enumerate() {
        if i > 0 {
            layouts_json.push(',');
        }
        let has_pack = ALL_PACKS.iter().any(|(c, _)| *c == l.lang_code);
        layouts_json.push_str(&format!(
            "{{\"badge\":{},\"lang\":{},\"script\":{},\"rtl\":{},\"has_pack\":{}}}",
            json_escape(&l.badge),
            json_escape(&l.lang_code),
            json_escape(&format!("{:?}", l.script)),
            l.is_rtl,
            has_pack
        ));
    }
    layouts_json.push(']');

    let mut ign_store = RuleStore::default();
    if let Ok(txt) = std::fs::read_to_string(Config::ignore_path()) {
        ign_store.load_ignore_text(&txt);
    }
    let mut ign_list: Vec<&str> = ign_store.ignore_words.iter().map(|s| s.as_str()).collect();
    ign_list.sort_unstable();
    let mut ign_json = String::from("[");
    for (i, w) in ign_list.iter().enumerate() {
        if i > 0 {
            ign_json.push(',');
        }
        ign_json.push_str(&json_escape(w));
    }
    ign_json.push(']');

    format!(
        "{{\"system_lang\":{},\"fixed_count\":{},\"config\":{{\"enabled\":{},\"mode\":{},\"ui_lang\":{},\"theme\":{},\"sensitivity\":{:.2},\"indicator_style\":{},\"show_osd\":{},\"osd_style\":{},\"osd_duration_ms\":{},\"sound_enabled\":{},\"auto_capitalize\":{},\"collapse_double_spaces\":{},\"caps_lock_fix\":{},\"typo_fix\":{},\"auto_hyphen\":{},\"auto_yo\":{},\"scroll_lock_led\":{},\"double_shift_switch\":{},\"snippet_mode\":{},\"pause_in_games\":{},\"pause_in_passwords\":{},\"auto_learn_on_undo\":{},\"start_with_os\":{},\"hotkey_convert\":{},\"hotkey_convert_line\":{},\"hotkey_convert_case\":{},\"hotkey_undo\":{},\"hotkey_pause\":{},\"app_rules\":{},\"snippets\":{}}},\"layouts\":{},\"running_apps\":{},\"ignore_words\":{}}}",
        json_escape(sys_lang),
        fixed_count,
        cfg.enabled,
        json_escape(cfg.mode.as_str()),
        json_escape(&cfg.ui_lang),
        json_escape(&cfg.theme),
        cfg.sensitivity,
        json_escape(cfg.indicator_style.as_str()),
        cfg.show_osd,
        json_escape(cfg.osd_style.as_str()),
        cfg.osd_duration_ms,
        cfg.sound_enabled,
        cfg.auto_capitalize,
        cfg.collapse_double_spaces,
        cfg.caps_lock_fix,
        cfg.typo_fix,
        cfg.auto_hyphen,
        cfg.auto_yo,
        cfg.scroll_lock_led,
        cfg.double_shift_switch,
        json_escape(cfg.snippet_mode.as_str()),
        cfg.pause_in_games,
        cfg.pause_in_passwords,
        cfg.auto_learn_on_undo,
        cfg.start_with_os,
        json_escape(&cfg.hotkey_convert),
        json_escape(&cfg.hotkey_convert_line),
        json_escape(&cfg.hotkey_convert_case),
        json_escape(&cfg.hotkey_undo),
        json_escape(&cfg.hotkey_pause),
        rules_json,
        snippets_json,
        layouts_json,
        running_json,
        ign_json
    )
}

fn webview_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("Layo").join("WebView2");
        }
    }
    Config::config_dir().join("webview")
}

fn parse_save_payload(base_cfg: Config, json: &str) -> Option<(Config, Vec<String>)> {
    let mut cfg = base_cfg;

    if let Some(b) = extract_bool(json, "\"enabled\"") { cfg.enabled = b; }
    if let Some(s) = extract_str(json, "\"mode\"") { cfg.mode = SwitchMode::from_str(&s); }
    if let Some(s) = extract_str(json, "\"ui_lang\"") { cfg.ui_lang = s; }
    if let Some(s) = extract_str(json, "\"theme\"") { cfg.theme = s; }
    if let Some(f) = extract_num(json, "\"sensitivity\"") { cfg.sensitivity = (f as f32).clamp(0.5, 1.5); }
    if let Some(s) = extract_str(json, "\"indicator_style\"") {
        cfg.indicator_style = IndicatorStyle::from_str(&s);
        cfg.show_osd = cfg.indicator_style != IndicatorStyle::None;
    } else if let Some(b) = extract_bool(json, "\"show_osd\"") {
        cfg.show_osd = b;
    }
    if let Some(s) = extract_str(json, "\"osd_style\"") { cfg.osd_style = OsdStyle::from_str(&s); }
    if let Some(n) = extract_num(json, "\"osd_duration_ms\"") { cfg.osd_duration_ms = (n as u32).clamp(200, 3000); }
    if let Some(b) = extract_bool(json, "\"sound_enabled\"") { cfg.sound_enabled = b; }
    if let Some(b) = extract_bool(json, "\"auto_capitalize\"") { cfg.auto_capitalize = b; }
    if let Some(b) = extract_bool(json, "\"collapse_double_spaces\"") { cfg.collapse_double_spaces = b; }
    if let Some(s) = extract_str(json, "\"snippet_mode\"") { cfg.snippet_mode = SnippetMode::from_str(&s); }
    if let Some(b) = extract_bool(json, "\"caps_lock_fix\"") { cfg.caps_lock_fix = b; }
    if let Some(b) = extract_bool(json, "\"typo_fix\"") { cfg.typo_fix = b; }
    if let Some(b) = extract_bool(json, "\"auto_hyphen\"") { cfg.auto_hyphen = b; }
    if let Some(b) = extract_bool(json, "\"auto_yo\"") { cfg.auto_yo = b; }
    if let Some(b) = extract_bool(json, "\"scroll_lock_led\"") { cfg.scroll_lock_led = b; }
    if let Some(b) = extract_bool(json, "\"double_shift_switch\"") { cfg.double_shift_switch = b; }
    if let Some(b) = extract_bool(json, "\"pause_in_games\"") { cfg.pause_in_games = b; }
    if let Some(b) = extract_bool(json, "\"pause_in_passwords\"") { cfg.pause_in_passwords = b; }
    if let Some(b) = extract_bool(json, "\"auto_learn_on_undo\"") { cfg.auto_learn_on_undo = b; }
    if let Some(b) = extract_bool(json, "\"start_with_os\"") { cfg.start_with_os = b; }
    if let Some(s) = extract_str(json, "\"hotkey_convert\"") { cfg.hotkey_convert = s; }
    if let Some(s) = extract_str(json, "\"hotkey_convert_line\"") { cfg.hotkey_convert_line = s; }
    if let Some(s) = extract_str(json, "\"hotkey_convert_case\"") { cfg.hotkey_convert_case = s; }
    if let Some(s) = extract_str(json, "\"hotkey_undo\"") { cfg.hotkey_undo = s; }
    if let Some(s) = extract_str(json, "\"hotkey_pause\"") { cfg.hotkey_pause = s; }

    if let Some(arr) = extract_bracket_slice(json, "\"app_rules\"") {
        let mut rules = Vec::new();
        for obj in split_json_objects(arr) {
            if let (Some(p), Some(m)) = (
                extract_str(obj, "\"process_name\""),
                extract_str(obj, "\"mode\""),
            ) {
                rules.push(AppRule {
                    process_name: p,
                    mode: SwitchMode::from_str(&m),
                });
            }
        }
        cfg.app_rules = rules;
    }

    if let Some(arr) = extract_bracket_slice(json, "\"snippets\"") {
        let mut snippets = Vec::new();
        for obj in split_json_objects(arr) {
            if let (Some(tr), Some(ex)) = (
                extract_str(obj, "\"trigger\""),
                extract_str(obj, "\"expansion\""),
            ) {
                if !tr.trim().is_empty() && !ex.is_empty() {
                    snippets.push(Snippet {
                        trigger: tr.trim().to_string(),
                        expansion: ex,
                    });
                }
            }
        }
        cfg.snippets = snippets;
    }

    let mut ignores = Vec::new();
    if let Some(arr) = extract_bracket_slice(json, "\"ignore_words\"") {
        let mut in_str = false;
        let mut escaped = false;
        let mut cur = String::new();
        for ch in arr.chars() {
            if !in_str {
                if ch == '"' {
                    in_str = true;
                    cur.clear();
                }
            } else if escaped {
                cur.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
                if !cur.trim().is_empty() {
                    ignores.push(cur.clone());
                }
            } else {
                cur.push(ch);
            }
        }
    }

    Some((cfg, ignores))
}

fn split_json_objects(arr: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    let mut start = None;

    for (i, ch) in arr.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start.take() {
                        out.push(&arr[s..=i]);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn extract_after<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let idx = json.find(key)?;
    let rest = &json[idx + key.len()..];
    let colon = rest.find(':')?;
    Some(rest[colon + 1..].trim_start())
}

fn extract_bool(json: &str, key: &str) -> Option<bool> {
    let v = extract_after(json, key)?;
    if v.starts_with("true") { Some(true) } else if v.starts_with("false") { Some(false) } else { None }
}

fn extract_num(json: &str, key: &str) -> Option<f64> {
    let v = extract_after(json, key)?;
    let end = v.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-').unwrap_or(v.len());
    v[..end].parse::<f64>().ok()
}

fn extract_str(json: &str, key: &str) -> Option<String> {
    let v = extract_after(json, key)?;
    if !v.starts_with('"') { return None; }
    let mut out = String::new();
    let mut escaped = false;
    for ch in v[1..].chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_bracket_slice<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let v = extract_after(json, key)?;
    if !v.starts_with('[') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for (i, ch) in v.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&v[1..i]);
                }
            }
            _ => {}
        }
    }
    None
}
