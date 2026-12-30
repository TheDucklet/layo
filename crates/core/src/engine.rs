//! Core platform-independent state machine for Layo.
//! Receives abstract keyboard/context events and emits atomic `EngineAction` instructions
//! for the OS backend to execute.

use crate::buffer::{KeyBuffer, KeyStroke};
use crate::config::Config;
use crate::detector::{detect_wrong_layout, DetectionResult, ModelRegistry};
use crate::keymap::{LayoutId, LayoutTable};
use crate::rules::{RuleStore, SwitchMode, UndoRecord};

/// High-level input event fed into `Engine` by the OS hook layer.
#[derive(Clone, Debug)]
pub enum InputEvent {
    /// A printable/character physical key was pressed.
    KeyDown {
        key: KeyStroke,
        current_layout: LayoutId,
        process_name: String,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    },
    /// Word boundary delimiter pressed (`Space`, `Enter`, `Tab`).
    Delimiter {
        ch: char,
        current_layout: LayoutId,
        process_name: String,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    },
    /// Backspace pressed by the user.
    Backspace,
    /// Immediate Undo key pressed (e.g., `Esc` right after auto-replace or dedicated Undo hotkey).
    UndoPressed { timestamp_ms: u64 },
    /// Manual Convert hotkey pressed (convert last word if buffer non-empty, else ask OS to convert selection).
    ManualConvertPressed {
        current_layout: LayoutId,
        timestamp_ms: u64,
    },
    /// Context break (mouse click, arrow keys, Alt+Tab, Ctrl+C/V) -> wipe buffer immediately.
    ResetContext,
}

/// Action returned by `Engine` for the OS backend to perform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineAction {
    /// Pass keystroke through untouched.
    None,
    /// Suppress the triggering delimiter, switch OS layout, erase `backspace_count` chars,
    /// inject `replacement` + optional `delimiter`, and show OSD pill (`from_badge -> to_badge`).
    AutoReplace {
        target_layout: LayoutId,
        backspace_count: usize,
        replacement: String,
        delimiter: Option<char>,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
    },
    /// Switch OS layout for subsequent typing and show OSD pill without altering typed text.
    SwitchOnly {
        target_layout: LayoutId,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
    },
    /// Switch to native CJK IME, erase `backspace_count` chars, and replay `latin_keys` into the OS IME.
    ImeReplay {
        target_layout: LayoutId,
        backspace_count: usize,
        latin_keys: String,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
    },
    /// Revert the previous auto-replacement, switch back to `target_layout`, and optionally persist `learned_ignore`.
    UndoReplace {
        target_layout: LayoutId,
        backspace_count: usize,
        restore_text: String,
        from_badge: String,
        to_badge: String,
        learned_ignore: Option<String>,
        show_osd: bool,
    },
    /// Buffer was empty on ManualConvert hotkey — OS backend should convert currently selected text via clipboard.
    ConvertSelection,
}

pub struct Engine<'a> {
    pub config: Config,
    pub layouts: LayoutTable,
    pub models: ModelRegistry<'a>,
    pub rules: RuleStore,
    buffer: KeyBuffer,
    last_word_keys: Vec<KeyStroke>,
    last_word_layout: Option<LayoutId>,
    last_undo: Option<UndoRecord>,
}

impl<'a> Engine<'a> {
    pub fn new(config: Config, layouts: LayoutTable, models: ModelRegistry<'a>) -> Self {
        let mut rules = RuleStore::new();
        rules.app_rules = config.app_rules.clone();
        Self {
            config,
            layouts,
            models,
            rules,
            buffer: KeyBuffer::new(),
            last_word_keys: Vec::new(),
            last_word_layout: None,
            last_undo: None,
        }
    }

    pub fn reload_config(&mut self, config: Config) {
        self.rules.app_rules = config.app_rules.clone();
        self.config = config;
    }

    pub fn update_layouts(&mut self, layouts: LayoutTable) {
        self.layouts = layouts;
        self.buffer.clear();
    }

    pub fn process_event(&mut self, event: InputEvent) -> EngineAction {
        match event {
            InputEvent::ResetContext => {
                self.buffer.clear();
                EngineAction::None
            }

            InputEvent::Backspace => {
                self.buffer.pop();
                EngineAction::None
            }

            InputEvent::UndoPressed { timestamp_ms } => self.handle_undo(timestamp_ms),

            InputEvent::ManualConvertPressed {
                current_layout,
                timestamp_ms,
            } => self.handle_manual_convert(current_layout, timestamp_ms),

            InputEvent::KeyDown {
                key,
                current_layout,
                process_name,
                is_password,
                is_fullscreen_game,
                ..
            } => {
                if !self.config.enabled
                    || (self.config.pause_in_passwords && is_password)
                    || (self.config.pause_in_games && is_fullscreen_game)
                {
                    self.buffer.clear();
                    return EngineAction::None;
                }

                let mode = self.rules.effective_mode(&process_name, self.config.mode);
                if mode == SwitchMode::Disabled {
                    self.buffer.clear();
                    return EngineAction::None;
                }

                // Clear stale undo record once the user starts typing a new word
                if self.buffer.is_empty() {
                    self.last_word_layout = Some(current_layout);
                }

                // Compute actual produced UTF-16 length from current layout if not provided
                let mut k = key;
                if k.produced_len == 0 {
                    if let Some(lm) = self.layouts.by_id(current_layout) {
                        k.produced_len = lm.map_key(k).encode_utf16().count().max(1) as u8;
                    } else {
                        k.produced_len = 1;
                    }
                }

                // Check if key is a punctuation key that is NOT a letter in ANY installed layout
                // (e.g. `(` `)` `=` `+` `!` `?`). Keep `; ' , . [ ]` in the buffer if ANY layout maps them to letters!
                let is_letter_anywhere = self.layouts.is_letter_in_any_layout(k);
                let cur_out = self
                    .layouts
                    .by_id(current_layout)
                    .map(|l| l.map_key(k))
                    .unwrap_or("");
                let is_alnum = cur_out.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');

                if is_letter_anywhere || is_alnum || matches!(cur_out, "." | "," | ";" | "'" | "[" | "]" | "/" | ":") {
                    self.buffer.push(k);
                } else {
                    // Non-word symbol (e.g., `=`, `+`, `(`) resets current word
                    self.buffer.clear();
                }

                EngineAction::None
            }

            InputEvent::Delimiter {
                ch,
                current_layout,
                process_name,
                is_password,
                is_fullscreen_game,
                timestamp_ms,
            } => {
                if self.buffer.is_empty() || self.buffer.is_overflowed() {
                    self.buffer.clear();
                    return EngineAction::None;
                }

                let keys: Vec<KeyStroke> = self.buffer.as_slice().to_vec();
                let bs_count = self.buffer.total_backspace_count();
                self.buffer.clear();

                // Save for manual hotkey even if auto-switch doesn't fire
                self.last_word_keys = keys.clone();
                self.last_word_layout = Some(current_layout);

                if !self.config.enabled
                    || (self.config.pause_in_passwords && is_password)
                    || (self.config.pause_in_games && is_fullscreen_game)
                {
                    return EngineAction::None;
                }

                let mode = self.rules.effective_mode(&process_name, self.config.mode);
                if matches!(mode, SwitchMode::Disabled | SwitchMode::ManualOnly) {
                    return EngineAction::None;
                }

                let cur_map = match self.layouts.by_id(current_layout) {
                    Some(m) => m,
                    None => return EngineAction::None,
                };
                let orig_text = cur_map.map_sequence(&keys);
                if self.rules.is_ignored(&orig_text) {
                    return EngineAction::None;
                }
                let from_badge = cur_map.badge.clone();

                let detection = detect_wrong_layout(
                    &keys,
                    current_layout,
                    &self.layouts,
                    &self.models,
                    self.config.sensitivity,
                );

                match detection {
                    DetectionResult::KeepCurrent => EngineAction::None,

                    DetectionResult::SwitchLayout {
                        target_layout,
                        target_badge,
                        replacement,
                        trailing_suffix,
                        ..
                    } => {
                        if mode == SwitchMode::SwitchNotify {
                            return EngineAction::SwitchOnly {
                                target_layout,
                                from_badge,
                                to_badge: target_badge,
                                show_osd: self.config.show_osd,
                            };
                        }

                        let full_replacement = format!("{}{}", replacement, trailing_suffix);
                        self.last_undo = Some(UndoRecord {
                            original_keys: keys,
                            original_text: orig_text,
                            replaced_text: full_replacement.clone(),
                            delimiter: Some(ch),
                            from_layout: current_layout,
                            from_badge: from_badge.clone(),
                            to_layout: target_layout,
                            to_badge: target_badge.clone(),
                            timestamp_ms,
                        });

                        EngineAction::AutoReplace {
                            target_layout,
                            backspace_count: bs_count,
                            replacement: full_replacement,
                            delimiter: Some(ch),
                            from_badge,
                            to_badge: target_badge,
                            show_osd: self.config.show_osd,
                        }
                    }

                    DetectionResult::ImeHandoff {
                        target_layout,
                        target_badge,
                        latin_keys,
                        ..
                    } => {
                        if mode == SwitchMode::SwitchNotify {
                            return EngineAction::SwitchOnly {
                                target_layout,
                                from_badge,
                                to_badge: target_badge,
                                show_osd: self.config.show_osd,
                            };
                        }
                        EngineAction::ImeReplay {
                            target_layout,
                            backspace_count: bs_count,
                            latin_keys,
                            from_badge,
                            to_badge: target_badge,
                            show_osd: self.config.show_osd,
                        }
                    }
                }
            }
        }
    }

    fn handle_undo(&mut self, timestamp_ms: u64) -> EngineAction {
        let Some(rec) = self.last_undo.take() else {
            return EngineAction::None;
        };
        if timestamp_ms.saturating_sub(rec.timestamp_ms) > self.config.undo_window_ms {
            return EngineAction::None;
        }
        // Only undo if the user hasn't typed a new word yet
        if !self.buffer.is_empty() {
            return EngineAction::None;
        }

        let extra_delim = if rec.delimiter.is_some() { 1 } else { 0 };
        let bs_count = rec.replaced_text.encode_utf16().count() + extra_delim;
        let mut restore = rec.original_text.clone();
        if let Some(d) = rec.delimiter {
            restore.push(d);
        }

        let learned = if self.config.auto_learn_on_undo {
            if self.rules.add_ignore(&rec.original_text) {
                Some(rec.original_text)
            } else {
                None
            }
        } else {
            None
        };

        EngineAction::UndoReplace {
            target_layout: rec.from_layout,
            backspace_count: bs_count,
            restore_text: restore,
            from_badge: rec.to_badge,
            to_badge: rec.from_badge,
            learned_ignore: learned,
            show_osd: self.config.show_osd,
        }
    }

    fn handle_manual_convert(&mut self, current_layout: LayoutId, timestamp_ms: u64) -> EngineAction {
        let (keys, bs_count, had_delim) = if !self.buffer.is_empty() {
            let k = self.buffer.as_slice().to_vec();
            let bs = self.buffer.total_backspace_count();
            self.buffer.clear();
            (k, bs, false)
        } else if !self.last_word_keys.is_empty() {
            let k = self.last_word_keys.clone();
            let bs: usize = k.iter().map(|x| x.produced_len.max(1) as usize).sum::<usize>() + 1;
            self.last_word_keys.clear();
            (k, bs, true)
        } else {
            return EngineAction::ConvertSelection;
        };

        if self.layouts.layouts.len() < 2 {
            return EngineAction::None;
        }

        let cur_idx = self
            .layouts
            .layouts
            .iter()
            .position(|l| l.id == current_layout)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.layouts.layouts.len();
        let cur_map = &self.layouts.layouts[cur_idx];
        let target_map = &self.layouts.layouts[next_idx];

        let raw = target_map.map_sequence(&keys);
        let replacement = if target_map.script == crate::keymap::ScriptFamily::Hangul {
            crate::detector::hangul::compose_jamo(&raw)
        } else {
            raw
        };

        let orig_text = cur_map.map_sequence(&keys);
        self.last_undo = Some(UndoRecord {
            original_keys: keys,
            original_text: orig_text,
            replaced_text: replacement.clone(),
            delimiter: if had_delim { Some(' ') } else { None },
            from_layout: cur_map.id,
            from_badge: cur_map.badge.clone(),
            to_layout: target_map.id,
            to_badge: target_map.badge.clone(),
            timestamp_ms,
        });

        EngineAction::AutoReplace {
            target_layout: target_map.id,
            backspace_count: bs_count,
            replacement,
            delimiter: if had_delim { Some(' ') } else { None },
            from_badge: cur_map.badge.clone(),
            to_badge: target_map.badge.clone(),
            show_osd: self.config.show_osd,
        }
    }
}
