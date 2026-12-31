//! Per-application rules, user ignore list (auto-learned from Undo), and Undo history.

use crate::buffer::KeyStroke;
use crate::keymap::LayoutId;
use std::collections::HashSet;

/// Operating mode for Layo globally or per-application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchMode {
    /// Automatically switch layout and replace the mistyped word (default).
    AutoFix,
    /// Switch layout for the next word and show OSD capsule without deleting typed text.
    SwitchNotify,
    /// Automatic switching disabled; manual hotkey still works anytime.
    ManualOnly,
    /// Completely paused/disabled for this app.
    Disabled,
}

impl SwitchMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SwitchMode::AutoFix => "auto_fix",
            SwitchMode::SwitchNotify => "switch_notify",
            SwitchMode::ManualOnly => "manual_only",
            SwitchMode::Disabled => "disabled",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto_fix" | "autofix" | "auto" => SwitchMode::AutoFix,
            "switch_notify" | "notify" => SwitchMode::SwitchNotify,
            "manual_only" | "manual" => SwitchMode::ManualOnly,
            "disabled" | "off" => SwitchMode::Disabled,
            _ => SwitchMode::AutoFix,
        }
    }
}

/// Snapshot of the most recent automatic replacement so a single Undo key reverts it cleanly.
#[derive(Clone, Debug)]
pub struct UndoRecord {
    pub original_keys: Vec<KeyStroke>,
    pub original_text: String,
    pub replaced_text: String,
    pub delimiter: Option<char>,
    pub from_layout: LayoutId,
    pub from_badge: String,
    pub to_layout: LayoutId,
    pub to_badge: String,
    /// True when this replacement came from a user snippet/auto-capitalize so Undo
    /// restores the text without permanently adding the word to `ignore.txt`.
    pub skip_learn_ignore: bool,
    pub timestamp_ms: u64,
}

/// Per-app mode override rule (matched case-insensitively against process executable name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRule {
    pub process_name: String,
    pub mode: SwitchMode,
}

/// Manages local exceptions (ignore list) and per-application rules.
#[derive(Clone, Debug, Default)]
pub struct RuleStore {
    pub ignore_words: HashSet<String>,
    pub app_rules: Vec<AppRule>,
}

impl RuleStore {
    pub fn new() -> Self {
        let mut store = Self::default();
        // Sensible built-in developer defaults: IDEs & terminals default to ManualOnly
        for proc_name in &[
            "WindowsTerminal.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "Code.exe",
            "idea64.exe",
            "clion64.exe",
            "pycharm64.exe",
            "wezterm-gui.exe",
            "alacritty.exe",
            "kitty",
            "Terminal",
            "iTerm2",
        ] {
            store.app_rules.push(AppRule {
                process_name: (*proc_name).to_string(),
                mode: SwitchMode::ManualOnly,
            });
        }
        store
    }

    /// Resolve effective operating mode for the given foreground process name.
    pub fn effective_mode(&self, process_name: &str, default_mode: SwitchMode) -> SwitchMode {
        let proc_lower = process_name.to_ascii_lowercase();
        for rule in &self.app_rules {
            if rule.process_name.to_ascii_lowercase() == proc_lower {
                return rule.mode;
            }
        }
        default_mode
    }

    /// Returns true if the user previously undid or manually excluded this word.
    pub fn is_ignored(&self, word: &str) -> bool {
        self.ignore_words.contains(&word.to_lowercase())
    }

    /// Add a word to the ignore list (returns true if newly inserted).
    pub fn add_ignore(&mut self, word: &str) -> bool {
        let clean = word.trim().to_lowercase();
        if clean.is_empty() {
            return false;
        }
        self.ignore_words.insert(clean)
    }

    /// Load ignore words from newline-separated text (`ignore.txt`).
    pub fn load_ignore_text(&mut self, text: &str) {
        self.ignore_words.clear();
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                self.ignore_words.insert(trimmed.to_lowercase());
            }
        }
    }

    /// Serialize ignore words back to sorted newline-separated text.
    pub fn save_ignore_text(&self) -> String {
        let mut list: Vec<&str> = self.ignore_words.iter().map(|s| s.as_str()).collect();
        list.sort_unstable();
        let mut out = String::from("# Layo personal exceptions (auto-learned from Undo)\n");
        for w in list {
            out.push_str(w);
            out.push('\n');
        }
        out
    }
}
