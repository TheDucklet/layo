//! `layo-settings-ui` — On-demand native Settings UI process for Layo.
//! Spawned ONLY when the user opens Settings (`layo --settings`) and exits completely
//! when closed so the background daemon keeps 0 bytes of WebView overhead.

use layo_core::config::{Config, OsdStyle};
use layo_core::detector::{detect_wrong_layout, DetectionResult};
use layo_core::keymap::LayoutTable;
use layo_core::packs::{registry_all, ALL_PACKS};
use layo_core::rules::{AppRule, RuleStore, SwitchMode};
use std::path::PathBuf;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{WebContext, WebViewBuilder};

const HTML_UI: &str = include_str!("../ui/index.html");

enum UserEvent {
    EvalScript(String),
}

/// Launch the Settings window, persist edits to `config.toml`/`ignore.txt`,
/// call `on_saved()` to hot-reload the running daemon, and exit cleanly on close.
pub fn run_settings_window<F>(
    config: Config,
    layouts: LayoutTable,
    on_saved: F,
) -> Result<(), String>
where
    F: Fn() + Send + 'static,
{
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Layo Settings")
        .with_inner_size(LogicalSize::new(760.0, 520.0))
        .with_min_inner_size(LogicalSize::new(620.0, 440.0))
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    let init_json = build_init_json(&config, &layouts);
    let layouts_for_test = layouts.clone();

    // Always store WebView2 user data in a writable per-user directory (never next to layo.exe!)
    let web_data_dir = webview_data_dir();
    let _ = std::fs::create_dir_all(&web_data_dir);
    let mut web_ctx = WebContext::new(Some(web_data_dir));

    let webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_html(HTML_UI)
        .with_ipc_handler(move |req| {
            let body = req.body();
            if body == "INIT" {
                let script = format!("window.__hydrate({});", init_json);
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            } else if let Some(word) = body.strip_prefix("TEST:") {
                let result = run_test_word(word, &layouts_for_test);
                let script = format!(
                    "window.__onTestResult({});",
                    json_escape(&result)
                );
                let _ = proxy.send_event(UserEvent::EvalScript(script));
            } else if let Some(payload) = body.strip_prefix("SAVE:") {
                if let Some((new_cfg, ignores)) = parse_save_payload(payload) {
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
                    on_saved();
                }
            }
        })
        .build(&window)
        .map_err(|e| e.to_string())?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::EvalScript(js)) => {
                let _ = webview.evaluate_script(&js);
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

fn run_test_word(word: &str, table: &LayoutTable) -> String {
    let models = registry_all();
    let Some(src) = table
        .layouts
        .iter()
        .max_by_key(|l| l.text_to_keys(word).iter().flatten().count())
    else {
        return "No OS keyboard layouts detected.".into();
    };
    let keys: Vec<_> = src.text_to_keys(word).into_iter().flatten().collect();
    if keys.is_empty() {
        return format!("Could not map \"{}\" on installed OS layouts.", word);
    }
    match detect_wrong_layout(&keys, src.id, table, &models, 1.0) {
        DetectionResult::KeepCurrent => {
            format!("\"{}\"  ->  Keep current [{}]", word, src.badge)
        }
        DetectionResult::SwitchLayout {
            target_badge,
            replacement,
            trailing_suffix,
            confidence,
            ..
        } => {
            format!(
                "\"{}\"  ->  \"{}\"  [{} -> {}, margin: +{:.1}]",
                word,
                format!("{}{}", replacement, trailing_suffix),
                src.badge,
                target_badge,
                confidence
            )
        }
        DetectionResult::ImeHandoff {
            target_badge,
            latin_keys,
            ..
        } => {
            format!(
                "\"{}\"  ->  IME handoff \"{}\"  [{} -> {}]",
                word, latin_keys, src.badge, target_badge
            )
        }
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
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn build_init_json(cfg: &Config, layouts: &LayoutTable) -> String {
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
        "{{\"config\":{{\"enabled\":{},\"mode\":{},\"sensitivity\":{:.2},\"show_osd\":{},\"osd_style\":{},\"osd_duration_ms\":{},\"typo_fix\":{},\"auto_hyphen\":{},\"pause_in_games\":{},\"pause_in_passwords\":{},\"auto_learn_on_undo\":{},\"start_with_os\":{},\"hotkey_convert\":{},\"hotkey_undo\":{},\"hotkey_pause\":{},\"app_rules\":{}}},\"layouts\":{},\"ignore_words\":{}}}",
        cfg.enabled,
        json_escape(cfg.mode.as_str()),
        cfg.sensitivity,
        cfg.show_osd,
        json_escape(cfg.osd_style.as_str()),
        cfg.osd_duration_ms,
        cfg.typo_fix,
        cfg.auto_hyphen,
        cfg.pause_in_games,
        cfg.pause_in_passwords,
        cfg.auto_learn_on_undo,
        cfg.start_with_os,
        json_escape(&cfg.hotkey_convert),
        json_escape(&cfg.hotkey_undo),
        json_escape(&cfg.hotkey_pause),
        rules_json,
        layouts_json,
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

/// Minimal zero-dependency parser for the controlled JSON payload emitted by `index.html`.
fn parse_save_payload(json: &str) -> Option<(Config, Vec<String>)> {
    let mut cfg = Config::default();

    if let Some(b) = extract_bool(json, "\"enabled\"") { cfg.enabled = b; }
    if let Some(s) = extract_str(json, "\"mode\"") { cfg.mode = SwitchMode::from_str(&s); }
    if let Some(f) = extract_num(json, "\"sensitivity\"") { cfg.sensitivity = (f as f32).clamp(0.5, 1.5); }
    if let Some(b) = extract_bool(json, "\"show_osd\"") { cfg.show_osd = b; }
    if let Some(s) = extract_str(json, "\"osd_style\"") { cfg.osd_style = OsdStyle::from_str(&s); }
    if let Some(n) = extract_num(json, "\"osd_duration_ms\"") { cfg.osd_duration_ms = (n as u32).clamp(200, 3000); }
    if let Some(b) = extract_bool(json, "\"typo_fix\"") { cfg.typo_fix = b; }
    if let Some(b) = extract_bool(json, "\"auto_hyphen\"") { cfg.auto_hyphen = b; }
    if let Some(b) = extract_bool(json, "\"pause_in_games\"") { cfg.pause_in_games = b; }
    if let Some(b) = extract_bool(json, "\"pause_in_passwords\"") { cfg.pause_in_passwords = b; }
    if let Some(b) = extract_bool(json, "\"auto_learn_on_undo\"") { cfg.auto_learn_on_undo = b; }
    if let Some(b) = extract_bool(json, "\"start_with_os\"") { cfg.start_with_os = b; }
    if let Some(s) = extract_str(json, "\"hotkey_convert\"") { cfg.hotkey_convert = s; }
    if let Some(s) = extract_str(json, "\"hotkey_undo\"") { cfg.hotkey_undo = s; }
    if let Some(s) = extract_str(json, "\"hotkey_pause\"") { cfg.hotkey_pause = s; }

    // Parse app_rules array
    if let Some(arr) = extract_bracket_slice(json, "\"app_rules\"") {
        let mut rules = Vec::new();
        let mut cursor = arr;
        while let Some(obj_start) = cursor.find('{') {
            let rest = &cursor[obj_start..];
            let Some(obj_end) = rest.find('}') else { break; };
            let obj = &rest[..=obj_end];
            if let (Some(p), Some(m)) = (
                extract_str(obj, "\"process_name\""),
                extract_str(obj, "\"mode\""),
            ) {
                rules.push(AppRule {
                    process_name: p,
                    mode: SwitchMode::from_str(&m),
                });
            }
            cursor = &rest[obj_end + 1..];
        }
        cfg.app_rules = rules;
    }

    // Parse ignore_words array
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

fn extract_after<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let idx = json.find(key)?;
    let rest = &json[idx + key.len()..];
    let colon = rest.find(':')?;
    Some(rest[colon + 1..].trim_start())
}

fn extract_bool(json: &str, key: &str) -> Option<bool> {
    let v = extract_after(json, key)?;
    if v.starts_with("true") {
        Some(true)
    } else if v.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn extract_num(json: &str, key: &str) -> Option<f64> {
    let v = extract_after(json, key)?;
    let end = v
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .unwrap_or(v.len());
    v[..end].parse::<f64>().ok()
}

fn extract_str(json: &str, key: &str) -> Option<String> {
    let v = extract_after(json, key)?;
    if !v.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in v[1..].chars() {
        if escaped {
            out.push(ch);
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
    for (i, ch) in v.char_indices() {
        match ch {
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
