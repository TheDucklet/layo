//! Zero-dependency lightweight TOML configuration parser & serializer for Layo.

use crate::rules::{AppRule, SwitchMode};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdPosition {
    Caret,
    WindowCorner,
    Tray,
}

impl OsdPosition {
    pub fn as_str(&self) -> &'static str {
        match self {
            OsdPosition::Caret => "caret",
            OsdPosition::WindowCorner => "window_corner",
            OsdPosition::Tray => "tray",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "window_corner" | "corner" => OsdPosition::WindowCorner,
            "tray" => OsdPosition::Tray,
            _ => OsdPosition::Caret,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdStyle {
    /// Compact Sonoma-style bubble showing `EN→RU` (~46×17 px).
    Compact,
    /// Ultra-minimal bubble showing only target language `RU` (~28×17 px).
    Micro,
}

impl OsdStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            OsdStyle::Compact => "compact",
            OsdStyle::Micro => "micro",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "micro" => OsdStyle::Micro,
            _ => OsdStyle::Compact,
        }
    }
}

/// Visual indicator style triggered on layout switch / fix / undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorStyle {
    /// Crisp 1–2px ambient flash along the edges of the active monitor (default in v0.4).
    EdgeGlow,
    /// Compact floating Sonoma-style bubble above the cursor.
    Bubble,
    /// Both edge flash and floating bubble.
    Both,
    /// No visual indicator.
    None,
}

impl IndicatorStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            IndicatorStyle::EdgeGlow => "edge_glow",
            IndicatorStyle::Bubble => "bubble",
            IndicatorStyle::Both => "both",
            IndicatorStyle::None => "none",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "bubble" => IndicatorStyle::Bubble,
            "both" => IndicatorStyle::Both,
            "none" | "off" => IndicatorStyle::None,
            _ => IndicatorStyle::EdgeGlow,
        }
    }

    pub fn uses_edge_glow(self) -> bool {
        matches!(self, IndicatorStyle::EdgeGlow | IndicatorStyle::Both)
    }

    pub fn uses_bubble(self) -> bool {
        matches!(self, IndicatorStyle::Bubble | IndicatorStyle::Both)
    }
}

/// Current config schema version. Older files (`< 2`) migrate autostart & default AutoFix app rules.
pub const CURRENT_CONFIG_VERSION: u32 = 2;

/// Matching mode for user snippets / abbreviations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetMode {
    /// Auto-complete by word start / prefix (`вект` / `векто` / `вектор` -> `ООО «Вектор Технологий»`). Default!
    Prefix,
    /// Expand only on exact short trigger match (`адр` -> `г. Москва, ул. Тверская, д. 1`).
    Exact,
}

impl SnippetMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SnippetMode::Prefix => "prefix",
            SnippetMode::Exact => "exact",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "exact" => SnippetMode::Exact,
            _ => SnippetMode::Prefix,
        }
    }
}

/// User-defined text abbreviation / snippet (`вект` -> `ООО «Вектор Технологий»`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub trigger: String,
    pub expansion: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub config_version: u32,
    /// Transient flag set when migrating a legacy config (`config_version < 2`) so caller saves it immediately.
    pub migrated: bool,
    pub enabled: bool,
    pub mode: SwitchMode,
    pub sensitivity: f32,
    /// UI language: `"ru"` (default), `"en"`, `"auto"`, `"uk"`, `"de"`, `"es"`, `"fr"`, `"zh"`, `"ar"`.
    pub ui_lang: String,
    /// UI & Bubble theme: `"system"`, `"light"`, or `"dark"`.
    pub theme: String,
    /// Visual feedback mode: `EdgeGlow` (1–2px screen-edge flash), `Bubble`, `Both`, or `None`.
    pub indicator_style: IndicatorStyle,
    /// Backward-compatible mirror of `indicator_style != IndicatorStyle::None`.
    pub show_osd: bool,
    pub osd_position: OsdPosition,
    pub osd_style: OsdStyle,
    pub osd_duration_ms: u32,
    /// Short pleasant synthesized chime on switch / fix / undo (ON by default).
    pub sound_enabled: bool,
    /// Capitalize the first letter of a new word after `. `, `! `, `? ` (ON by default).
    pub auto_capitalize: bool,
    /// Collapse accidental duplicate spaces between words (never touches line-start indentation). ON by default.
    pub collapse_double_spaces: bool,
    pub pause_in_games: bool,
    pub pause_in_passwords: bool,
    pub auto_learn_on_undo: bool,
    pub undo_window_ms: u64,
    /// Hardware-verified accidental CapsLock (`пРИВЕТ -> Привет`) & two-initial-capitals (`ПРивет -> Привет`).
    pub caps_lock_fix: bool,
    /// Opt-in: fix obvious 1-edit fast-typing typos (`првиет -> привет`). OFF by default.
    pub typo_fix: bool,
    /// Opt-in: join mandatory closed-class hyphen particles (`где то -> где-то`). OFF by default.
    pub auto_hyphen: bool,
    /// Opt-in: restore unambiguous Russian `ё` (`еще` -> `ещё`, `самолет` -> `самолёт`). OFF by default.
    pub auto_yo: bool,
    /// Opt-in: mirror active non-Latin layout onto keyboard Scroll Lock LED (0 extra RAM). OFF by default.
    pub scroll_lock_led: bool,
    /// Opt-in: double-tap Shift within 320 ms to convert last word / selection.
    pub double_shift_switch: bool,
    pub snippet_mode: SnippetMode,
    pub hotkey_convert: String,
    pub hotkey_convert_line: String,
    pub hotkey_convert_case: String,
    pub hotkey_undo: String,
    pub hotkey_pause: String,
    pub start_with_os: bool,
    pub app_rules: Vec<AppRule>,
    pub snippets: Vec<Snippet>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: CURRENT_CONFIG_VERSION,
            migrated: false,
            enabled: true,
            mode: SwitchMode::AutoFix,
            sensitivity: 1.0,
            ui_lang: "ru".to_string(),
            theme: "system".to_string(),
            indicator_style: IndicatorStyle::EdgeGlow,
            show_osd: true,
            osd_position: OsdPosition::Caret,
            osd_style: OsdStyle::Compact,
            osd_duration_ms: 750,
            sound_enabled: true,
            auto_capitalize: true,
            collapse_double_spaces: true,
            pause_in_games: true,
            pause_in_passwords: true,
            auto_learn_on_undo: true,
            undo_window_ms: 5000,
            caps_lock_fix: true,
            typo_fix: false,
            auto_hyphen: false,
            auto_yo: false,
            scroll_lock_led: false,
            double_shift_switch: false,
            snippet_mode: SnippetMode::Prefix,
            hotkey_convert: "Ctrl+Shift+Space".to_string(),
            hotkey_convert_line: "Shift+Pause".to_string(),
            hotkey_convert_case: "Ctrl+Shift+U".to_string(),
            hotkey_undo: "Ctrl+Z".to_string(),
            hotkey_pause: "Ctrl+Alt+P".to_string(),
            start_with_os: true,
            app_rules: vec![
                AppRule { process_name: "WindowsTerminal.exe".into(), mode: SwitchMode::AutoFix },
                AppRule { process_name: "cmd.exe".into(), mode: SwitchMode::AutoFix },
                AppRule { process_name: "powershell.exe".into(), mode: SwitchMode::AutoFix },
                AppRule { process_name: "Code.exe".into(), mode: SwitchMode::AutoFix },
                AppRule { process_name: "idea64.exe".into(), mode: SwitchMode::AutoFix },
            ],
            snippets: Vec::new(),
        }
    }
}

impl Config {
    pub fn config_dir() -> PathBuf {
        #[cfg(windows)]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                return PathBuf::from(appdata).join("Layo");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".config").join("layo");
        }
        PathBuf::from(".")
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    pub fn ignore_path() -> PathBuf {
        Self::config_dir().join("ignore.txt")
    }

    pub fn load_from_path(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse_toml(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, self.to_toml())
    }

    /// Reset ONLY the specified Settings UI tab (`"general"`, `"languages"`, `"hotkeys"`,
    /// `"apps"`, `"snippets"`, or `"all"`).
    pub fn reset_section(&mut self, section: &str) {
        let def = Self::default();
        match section.trim().to_ascii_lowercase().as_str() {
            "general" => {
                self.enabled = def.enabled;
                self.mode = def.mode;
                self.ui_lang = def.ui_lang;
                self.theme = def.theme;
                self.indicator_style = def.indicator_style;
                self.show_osd = def.show_osd;
                self.osd_position = def.osd_position;
                self.osd_style = def.osd_style;
                self.osd_duration_ms = def.osd_duration_ms;
                self.sound_enabled = def.sound_enabled;
                self.auto_capitalize = def.auto_capitalize;
                self.collapse_double_spaces = def.collapse_double_spaces;
                self.pause_in_games = def.pause_in_games;
                self.pause_in_passwords = def.pause_in_passwords;
                self.auto_learn_on_undo = def.auto_learn_on_undo;
                self.undo_window_ms = def.undo_window_ms;
                self.caps_lock_fix = def.caps_lock_fix;
                self.typo_fix = def.typo_fix;
                self.auto_hyphen = def.auto_hyphen;
                self.auto_yo = def.auto_yo;
                self.scroll_lock_led = def.scroll_lock_led;
                self.start_with_os = def.start_with_os;
            }
            "languages" => {
                self.sensitivity = def.sensitivity;
            }
            "hotkeys" => {
                self.double_shift_switch = def.double_shift_switch;
                self.hotkey_convert = def.hotkey_convert;
                self.hotkey_convert_line = def.hotkey_convert_line;
                self.hotkey_convert_case = def.hotkey_convert_case;
                self.hotkey_undo = def.hotkey_undo;
                self.hotkey_pause = def.hotkey_pause;
            }
            "apps" => {
                self.app_rules = def.app_rules;
            }
            "snippets" => {
                self.snippet_mode = def.snippet_mode;
                self.snippets = def.snippets;
            }
            "all" => {
                *self = def;
            }
            _ => {}
        }
    }

    pub fn parse_toml(input: &str) -> Self {
        let mut cfg = Self::default();
        cfg.config_version = 1; // legacy unless file specifies config_version >= 2
        let mut section = String::new();
        let mut parsed_rules: Vec<AppRule> = Vec::new();
        let mut saw_app_rules_section = false;
        let mut parsed_snippets: Vec<Snippet> = Vec::new();
        let mut saw_snippets_section = false;
        let mut saw_indicator_style = false;
        let mut legacy_show_osd: Option<bool> = None;

        for raw_line in input.lines() {
            // Strip `#` comments ONLY outside double-quoted strings (preserves `C#.exe` and `#` in snippets!)
            let mut in_quotes = false;
            let mut escaped = false;
            let mut comment_pos = raw_line.len();
            for (idx, ch) in raw_line.char_indices() {
                if in_quotes {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        in_quotes = false;
                    }
                } else if ch == '"' {
                    in_quotes = true;
                } else if ch == '#' {
                    comment_pos = idx;
                    break;
                }
            }
            let line = raw_line[..comment_pos].trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_string();
                if section == "app_rules" {
                    saw_app_rules_section = true;
                } else if section == "snippets" {
                    saw_snippets_section = true;
                }
                continue;
            }
            let Some((k, v)) = split_kv(line) else {
                continue;
            };
            let key = unquote_toml(k.trim());
            let val = unquote_toml(v.trim());

            if section == "app_rules" {
                parsed_rules.push(AppRule {
                    process_name: key,
                    mode: SwitchMode::from_str(&val),
                });
                continue;
            }

            if section == "snippets" {
                if !key.trim().is_empty() && !val.is_empty() {
                    parsed_snippets.push(Snippet {
                        trigger: key.trim().to_string(),
                        expansion: val,
                    });
                }
                continue;
            }

            match key.as_str() {
                "config_version" => {
                    if let Ok(v) = val.parse::<u32>() {
                        cfg.config_version = v;
                    }
                }
                "enabled" => cfg.enabled = val == "true",
                "mode" => cfg.mode = SwitchMode::from_str(&val),
                "ui_lang" => cfg.ui_lang = val,
                "theme" => cfg.theme = val,
                "sensitivity" => {
                    if let Ok(f) = val.parse::<f32>() {
                        cfg.sensitivity = f.clamp(0.5, 1.5);
                    }
                }
                "indicator_style" => {
                    cfg.indicator_style = IndicatorStyle::from_str(&val);
                    cfg.show_osd = cfg.indicator_style != IndicatorStyle::None;
                    saw_indicator_style = true;
                }
                "show_osd" => {
                    let b = val == "true";
                    cfg.show_osd = b;
                    legacy_show_osd = Some(b);
                }
                "osd_position" => cfg.osd_position = OsdPosition::from_str(&val),
                "osd_style" => cfg.osd_style = OsdStyle::from_str(&val),
                "osd_duration_ms" => {
                    if let Ok(ms) = val.parse::<u32>() {
                        cfg.osd_duration_ms = ms.clamp(200, 3000);
                    }
                }
                "sound_enabled" => cfg.sound_enabled = val == "true",
                "auto_capitalize" => cfg.auto_capitalize = val == "true",
                "collapse_double_spaces" => cfg.collapse_double_spaces = val == "true",
                "snippet_mode" => cfg.snippet_mode = SnippetMode::from_str(&val),
                "pause_in_games" => cfg.pause_in_games = val == "true",
                "pause_in_passwords" => cfg.pause_in_passwords = val == "true",
                "auto_learn_on_undo" => cfg.auto_learn_on_undo = val == "true",
                "undo_window_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        cfg.undo_window_ms = ms.clamp(500, 15000);
                    }
                }
                "caps_lock_fix" => cfg.caps_lock_fix = val == "true",
                "typo_fix" => cfg.typo_fix = val == "true",
                "auto_hyphen" => cfg.auto_hyphen = val == "true",
                "auto_yo" => cfg.auto_yo = val == "true",
                "scroll_lock_led" => cfg.scroll_lock_led = val == "true",
                "double_shift_switch" => cfg.double_shift_switch = val == "true",
                "hotkey_convert" => cfg.hotkey_convert = val,
                "hotkey_convert_line" => cfg.hotkey_convert_line = val,
                "hotkey_convert_case" => cfg.hotkey_convert_case = val,
                "hotkey_undo" => cfg.hotkey_undo = val,
                "hotkey_pause" => cfg.hotkey_pause = val,
                "start_with_os" => cfg.start_with_os = val == "true",
                _ => {}
            }
        }

        if !saw_indicator_style {
            if let Some(false) = legacy_show_osd {
                cfg.indicator_style = IndicatorStyle::None;
                cfg.show_osd = false;
            }
        }

        if saw_app_rules_section {
            cfg.app_rules = parsed_rules;
        }
        if saw_snippets_section {
            cfg.snippets = parsed_snippets;
        }

        // One-time seamless migration for legacy v0.1..v0.5 configs (`config_version < 2`):
        // - Ensure Autostart is enabled out of the box
        // - Default built-in app rules switch from ManualOnly -> AutoFix
        // - Switch legacy `auto` UI language to `ru`
        if cfg.config_version < CURRENT_CONFIG_VERSION {
            cfg.start_with_os = true;
            if cfg.ui_lang.eq_ignore_ascii_case("auto") {
                cfg.ui_lang = "ru".to_string();
            }
            for r in &mut cfg.app_rules {
                if matches!(
                    r.process_name.to_ascii_lowercase().as_str(),
                    "windowsterminal.exe" | "cmd.exe" | "powershell.exe" | "code.exe" | "idea64.exe"
                ) && r.mode == SwitchMode::ManualOnly
                {
                    r.mode = SwitchMode::AutoFix;
                }
            }
            cfg.config_version = CURRENT_CONFIG_VERSION;
            cfg.migrated = true;
        }

        cfg
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::with_capacity(1150);
        s.push_str("# Layo Configuration - https://github.com/TheDucklet/layo\n\n");
        s.push_str("[general]\n");
        s.push_str(&format!("config_version = {}\n", CURRENT_CONFIG_VERSION));
        s.push_str(&format!("enabled = {}\n", self.enabled));
        s.push_str(&format!("start_with_os = {}\n", self.start_with_os));
        s.push_str(&format!("mode = \"{}\"\n", self.mode.as_str()));
        s.push_str(&format!("ui_lang = \"{}\"\n", escape_toml(&self.ui_lang)));
        s.push_str(&format!("theme = \"{}\"\n", escape_toml(&self.theme)));
        s.push_str(&format!("sensitivity = {:.2}\n", self.sensitivity));
        s.push_str(&format!(
            "indicator_style = \"{}\"\n",
            self.indicator_style.as_str()
        ));
        s.push_str(&format!(
            "show_osd = {}\n",
            self.indicator_style != IndicatorStyle::None
        ));
        s.push_str(&format!("osd_position = \"{}\"\n", self.osd_position.as_str()));
        s.push_str(&format!("osd_style = \"{}\"\n", self.osd_style.as_str()));
        s.push_str(&format!("osd_duration_ms = {}\n", self.osd_duration_ms));
        s.push_str(&format!("sound_enabled = {}\n", self.sound_enabled));
        s.push_str(&format!("auto_capitalize = {}\n", self.auto_capitalize));
        s.push_str(&format!("collapse_double_spaces = {}\n", self.collapse_double_spaces));
        s.push_str(&format!("snippet_mode = \"{}\"\n", self.snippet_mode.as_str()));
        s.push_str(&format!("pause_in_games = {}\n", self.pause_in_games));
        s.push_str(&format!("pause_in_passwords = {}\n", self.pause_in_passwords));
        s.push_str(&format!("auto_learn_on_undo = {}\n", self.auto_learn_on_undo));
        s.push_str(&format!("undo_window_ms = {}\n", self.undo_window_ms));
        s.push_str(&format!("caps_lock_fix = {}\n", self.caps_lock_fix));
        s.push_str(&format!("typo_fix = {}\n", self.typo_fix));
        s.push_str(&format!("auto_hyphen = {}\n", self.auto_hyphen));
        s.push_str(&format!("auto_yo = {}\n", self.auto_yo));
        s.push_str(&format!("scroll_lock_led = {}\n\n", self.scroll_lock_led));

        s.push_str("[hotkeys]\n");
        s.push_str(&format!("double_shift_switch = {}\n", self.double_shift_switch));
        s.push_str(&format!(
            "hotkey_convert = \"{}\"\n",
            escape_toml(&self.hotkey_convert)
        ));
        s.push_str(&format!(
            "hotkey_convert_line = \"{}\"\n",
            escape_toml(&self.hotkey_convert_line)
        ));
        s.push_str(&format!(
            "hotkey_convert_case = \"{}\"\n",
            escape_toml(&self.hotkey_convert_case)
        ));
        s.push_str(&format!(
            "hotkey_undo = \"{}\"\n",
            escape_toml(&self.hotkey_undo)
        ));
        s.push_str(&format!(
            "hotkey_pause = \"{}\"\n\n",
            escape_toml(&self.hotkey_pause)
        ));

        s.push_str("[app_rules]\n");
        for rule in &self.app_rules {
            s.push_str(&format!(
                "\"{}\" = \"{}\"\n",
                escape_toml(&rule.process_name),
                rule.mode.as_str()
            ));
        }

        s.push_str("\n[snippets]\n");
        for sn in &self.snippets {
            if !sn.trigger.trim().is_empty() && !sn.expansion.is_empty() {
                s.push_str(&format!(
                    "\"{}\" = \"{}\"\n",
                    escape_toml(sn.trigger.trim()),
                    escape_toml(&sn.expansion)
                ));
            }
        }
        s
    }

    /// Export full single-file backup (config + snippets + app rules + ignore list).
    pub fn export_backup_toml(&self, ignore_words: &[String]) -> String {
        let mut out = self.to_toml();
        out.push_str("\n[ignore_words]\n");
        for w in ignore_words {
            let clean = w.trim();
            if !clean.is_empty() {
                out.push_str(&format!("\"{}\" = true\n", escape_toml(clean)));
            }
        }
        out
    }

    /// Import full single-file backup (`Config` + optional `[ignore_words]` list).
    pub fn import_backup_toml(input: &str) -> (Self, Option<Vec<String>>) {
        let cfg = Self::parse_toml(input);
        let mut in_ignore = false;
        let mut saw_ignore = false;
        let mut words = Vec::new();
        for raw_line in input.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let sec = line[1..line.len() - 1].trim();
                in_ignore = sec == "ignore_words";
                if in_ignore {
                    saw_ignore = true;
                }
                continue;
            }
            if in_ignore {
                if let Some((k, _)) = split_kv(line) {
                    let w = unquote_toml(k.trim());
                    if !w.trim().is_empty() {
                        words.push(w.trim().to_lowercase());
                    }
                }
            }
        }
        (cfg, if saw_ignore { Some(words) } else { None })
    }
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == '=' {
            return Some((&line[..idx], &line[idx + 1..]));
        }
    }
    None
}

fn escape_toml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn unquote_toml(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let mut out = String::with_capacity(s.len() - 2);
        let mut escaped = false;
        for ch in s[1..s.len() - 1].chars() {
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
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        s.to_string()
    }
}
