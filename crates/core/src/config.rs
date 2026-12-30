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
    /// Compact Sonoma-style bubble showing `EN→RU` (~48×18 px).
    Compact,
    /// Ultra-minimal bubble showing only target language `RU` (~28×18 px).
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

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    pub mode: SwitchMode,
    pub sensitivity: f32,
    /// UI language: `"auto"` (detect from OS) or `"en"`, `"ru"`, `"uk"`, `"de"`, `"es"`, `"fr"`, `"zh"`, `"ar"`.
    pub ui_lang: String,
    /// UI & Bubble theme: `"system"` (auto-detects OS & app background), `"light"`, or `"dark"`.
    pub theme: String,
    pub show_osd: bool,
    pub osd_position: OsdPosition,
    pub osd_style: OsdStyle,
    pub osd_duration_ms: u32,
    pub pause_in_games: bool,
    pub pause_in_passwords: bool,
    pub auto_learn_on_undo: bool,
    pub undo_window_ms: u64,
    /// Hardware-verified accidental CapsLock fix (`пРИВЕТ -> Привет`, immune to `iPHONE`).
    pub caps_lock_fix: bool,
    /// Opt-in: fix obvious 1-edit fast-typing typos (`првиет -> привет`). OFF by default.
    pub typo_fix: bool,
    /// Opt-in: join mandatory closed-class hyphen particles (`где то -> где-то`). OFF by default.
    pub auto_hyphen: bool,
    pub hotkey_convert: String,
    pub hotkey_undo: String,
    pub hotkey_pause: String,
    pub start_with_os: bool,
    pub app_rules: Vec<AppRule>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: SwitchMode::AutoFix,
            sensitivity: 1.0,
            ui_lang: "auto".to_string(),
            theme: "system".to_string(),
            show_osd: true,
            osd_position: OsdPosition::Caret,
            osd_style: OsdStyle::Compact,
            osd_duration_ms: 750,
            pause_in_games: true,
            pause_in_passwords: true,
            auto_learn_on_undo: true,
            undo_window_ms: 5000,
            caps_lock_fix: true,
            typo_fix: false,
            auto_hyphen: false,
            hotkey_convert: "Ctrl+Shift+Space".to_string(),
            hotkey_undo: "Ctrl+Z".to_string(),
            hotkey_pause: "Ctrl+Alt+P".to_string(),
            start_with_os: false,
            app_rules: vec![
                AppRule { process_name: "WindowsTerminal.exe".into(), mode: SwitchMode::ManualOnly },
                AppRule { process_name: "cmd.exe".into(), mode: SwitchMode::ManualOnly },
                AppRule { process_name: "powershell.exe".into(), mode: SwitchMode::ManualOnly },
                AppRule { process_name: "Code.exe".into(), mode: SwitchMode::ManualOnly },
                AppRule { process_name: "idea64.exe".into(), mode: SwitchMode::ManualOnly },
            ],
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

    pub fn parse_toml(input: &str) -> Self {
        let mut cfg = Self::default();
        let mut in_app_rules = false;
        let mut parsed_rules: Vec<AppRule> = Vec::new();
        let mut saw_app_rules_section = false;

        for raw_line in input.lines() {
            // Strip `#` comments ONLY outside double-quoted strings (preserves app names like `C#.exe`!)
            let mut in_quotes = false;
            let mut comment_pos = raw_line.len();
            for (idx, ch) in raw_line.char_indices() {
                if ch == '"' {
                    in_quotes = !in_quotes;
                } else if ch == '#' && !in_quotes {
                    comment_pos = idx;
                    break;
                }
            }
            let line = raw_line[..comment_pos].trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let sec = &line[1..line.len() - 1].trim();
                in_app_rules = *sec == "app_rules";
                if in_app_rules {
                    saw_app_rules_section = true;
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().trim_matches('"');
            let val = v.trim().trim_matches('"');

            if in_app_rules {
                parsed_rules.push(AppRule {
                    process_name: key.to_string(),
                    mode: SwitchMode::from_str(val),
                });
                continue;
            }

            match key {
                "enabled" => cfg.enabled = val == "true",
                "mode" => cfg.mode = SwitchMode::from_str(val),
                "ui_lang" => cfg.ui_lang = val.to_string(),
                "theme" => cfg.theme = val.to_string(),
                "sensitivity" => {
                    if let Ok(f) = val.parse::<f32>() {
                        cfg.sensitivity = f.clamp(0.5, 1.5);
                    }
                }
                "show_osd" => cfg.show_osd = val == "true",
                "osd_position" => cfg.osd_position = OsdPosition::from_str(val),
                "osd_style" => cfg.osd_style = OsdStyle::from_str(val),
                "osd_duration_ms" => {
                    if let Ok(ms) = val.parse::<u32>() {
                        cfg.osd_duration_ms = ms.clamp(200, 3000);
                    }
                }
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
                "hotkey_convert" => cfg.hotkey_convert = val.to_string(),
                "hotkey_undo" => cfg.hotkey_undo = val.to_string(),
                "hotkey_pause" => cfg.hotkey_pause = val.to_string(),
                "start_with_os" => cfg.start_with_os = val == "true",
                _ => {}
            }
        }

        if saw_app_rules_section {
            cfg.app_rules = parsed_rules;
        }
        cfg
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::with_capacity(720);
        s.push_str("# Layo Configuration - https://github.com/TheDucklet/layo\n\n");
        s.push_str("[general]\n");
        s.push_str(&format!("enabled = {}\n", self.enabled));
        s.push_str(&format!("mode = \"{}\"\n", self.mode.as_str()));
        s.push_str(&format!("ui_lang = \"{}\"\n", self.ui_lang));
        s.push_str(&format!("theme = \"{}\"\n", self.theme));
        s.push_str(&format!("sensitivity = {:.2}\n", self.sensitivity));
        s.push_str(&format!("show_osd = {}\n", self.show_osd));
        s.push_str(&format!("osd_position = \"{}\"\n", self.osd_position.as_str()));
        s.push_str(&format!("osd_style = \"{}\"\n", self.osd_style.as_str()));
        s.push_str(&format!("osd_duration_ms = {}\n", self.osd_duration_ms));
        s.push_str(&format!("pause_in_games = {}\n", self.pause_in_games));
        s.push_str(&format!("pause_in_passwords = {}\n", self.pause_in_passwords));
        s.push_str(&format!("auto_learn_on_undo = {}\n", self.auto_learn_on_undo));
        s.push_str(&format!("undo_window_ms = {}\n", self.undo_window_ms));
        s.push_str(&format!("caps_lock_fix = {}\n", self.caps_lock_fix));
        s.push_str(&format!("typo_fix = {}\n", self.typo_fix));
        s.push_str(&format!("auto_hyphen = {}\n", self.auto_hyphen));
        s.push_str(&format!("start_with_os = {}\n\n", self.start_with_os));

        s.push_str("[hotkeys]\n");
        s.push_str(&format!("hotkey_convert = \"{}\"\n", self.hotkey_convert));
        s.push_str(&format!("hotkey_undo = \"{}\"\n", self.hotkey_undo));
        s.push_str(&format!("hotkey_pause = \"{}\"\n\n", self.hotkey_pause));

        s.push_str("[app_rules]\n");
        for rule in &self.app_rules {
            s.push_str(&format!(
                "\"{}\" = \"{}\"\n",
                rule.process_name,
                rule.mode.as_str()
            ));
        }
        s
    }
}
