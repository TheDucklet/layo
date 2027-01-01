//! Core platform-independent state machine for Layo v0.4.
//! Handles:
//! - Wrong-layout detection across installed OS layouts (including URLs/domains like `ццц.нфтвуч.кг` -> `www.yandex.ru`)
//! - User-defined text abbreviations / snippets (`мирэа` -> `ФГБОУ ВО «РТУ МИРЭА»`) with Ctrl+Z Undo
//! - Auto-capitalize first letter after sentence-ending `. ` / `! ` / `? ` (skipping abbreviations & URLs)
//! - Convert entire mistyped last line (`Shift+Pause`) and cycle selected text case (`Ctrl+Shift+U`)
//! - Mid-word / suffix edit protection (arrows, Backspace into prev word, mouse click into word)
//! - Retroactive 1-letter / short-word merge (`z ghbdtn` -> `я привет`, `f rfr` -> `а как`)
//! - Punctuation-as-delimiter (`ghbdtn!` -> `привет!`, `(ghbdtn)` -> `(привет)`, `cjukfcty&` -> `согласен?`)
//! - Hardware-verified accidental CapsLock fix (`пРИВЕТ` -> `Привет`, 100% immune to `iPHONE`)
//! - WASD / key-hold repeat guard (3+ identical consecutive keys clears buffer)
//! - Opt-in typo correction (`првиет` -> `привет`) and mandatory auto-hyphen (`где то` / `чтото` -> `где-то` / `что-то`)
//! - Atomic Undo (`Ctrl+Z` / `Cmd+Z` / `Esc`) with local auto-learning & zero-disk session stats

use crate::buffer::{KeyBuffer, KeyStroke};
use crate::config::{Config, IndicatorStyle, SnippetMode};
use crate::detector::{detect_wrong_layout, filter, hyphen, typo, yo, DetectionResult, ModelRegistry};
use crate::keymap::{LayoutId, LayoutTable, ScriptFamily};
use crate::rules::{RuleStore, SwitchMode, UndoRecord};
use crate::snippets::expand_datetime_placeholders;

/// Semantic feedback category for 1–2px screen-edge glow color & synthesized sound chime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackKind {
    /// Keyboard layout was switched (`EN→RU`, URL switch, manual convert) — Green edge flash + rising chime.
    LayoutSwitch,
    /// Last action was undone (`Ctrl+Z` / `Esc`) — Red edge flash + falling chime.
    Undo,
    /// Snippet expansion, auto-capitalize, typo fix, auto-hyphen, or CapsLock fix — Crisp white edge flash + subtle tick.
    Fix,
}

/// High-level input event fed into `Engine` by the OS hook layer.
#[derive(Clone, Debug)]
pub enum InputEvent {
    KeyDown {
        key: KeyStroke,
        current_layout: LayoutId,
        process_name: String,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    },
    Delimiter {
        ch: char,
        current_layout: LayoutId,
        process_name: String,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    },
    Backspace,
    /// Horizontal/vertical caret navigation (`Left`, `Right`, `Home`, `End`, `Up`, `Down`)
    /// -> suppresses auto-switch on the edited fragment until the next Space/Enter!
    CursorNavigated,
    /// Mouse click inside a window -> marks `cursor_may_be_mid_word` so short suffixes (`ин`, `ая`)
    /// typed at the end of an existing word are never switched, while full mistyped words (`ghbdtn`) still work!
    MouseClicked,
    UndoPressed { timestamp_ms: u64 },
    ManualConvertPressed {
        current_layout: LayoutId,
        timestamp_ms: u64,
    },
    /// Convert the entire mistyped last line (up to 8 recent space-separated words) without selecting!
    ConvertLinePressed {
        current_layout: LayoutId,
        timestamp_ms: u64,
    },
    /// Cycle case of selected text (`привет` -> `ПРИВЕТ` -> `Привет`).
    ConvertCasePressed,
    /// Full context reset (window switch, Ctrl+C/V, etc.).
    ResetContext,
}

/// Action returned by `Engine` for the OS backend to perform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineAction {
    None,
    AutoReplace {
        target_layout: LayoutId,
        backspace_count: usize,
        replacement: String,
        delimiter: Option<char>,
        from_badge: String,
        to_badge: String,
        feedback: FeedbackKind,
        show_osd: bool,
    },
    /// Hardware-verified accidental CapsLock fix (`пРИВЕТ` -> `Привет`) + turn CapsLock OFF.
    FixCapsLock {
        backspace_count: usize,
        replacement: String,
        delimiter: Option<char>,
        badge: String,
        show_osd: bool,
    },
    SwitchOnly {
        target_layout: LayoutId,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
    },
    ImeReplay {
        target_layout: LayoutId,
        backspace_count: usize,
        latin_keys: String,
        from_badge: String,
        to_badge: String,
        show_osd: bool,
    },
    UndoReplace {
        target_layout: LayoutId,
        backspace_count: usize,
        restore_text: String,
        from_badge: String,
        to_badge: String,
        learned_ignore: Option<String>,
        show_osd: bool,
    },
    ConvertSelection,
    ConvertSelectionCase,
    /// Suppress the triggering keystroke cleanly without typing anything (e.g. accidental double space).
    SwallowKey,
}

#[derive(Clone, Debug)]
struct PrevWord {
    keys: Vec<KeyStroke>,
    text_in_cur: String,
    bs_len: usize,
    layout_id: LayoutId,
}

pub struct Engine<'a> {
    pub config: Config,
    pub layouts: LayoutTable,
    pub models: ModelRegistry<'a>,
    pub rules: RuleStore,
    /// Number of words saved in the current session (in RAM only, 0 disk writes).
    pub fixed_count: u32,
    /// Local timezone offset from UTC in seconds (for `{date}` / `{time}` snippet placeholders).
    pub local_tz_offset_secs: i32,
    buffer: KeyBuffer,
    pending_prev_word: Option<PrevWord>,
    /// Recent space-separated words on the current line (max 8) for Convert-Last-Line (`Shift+Pause`).
    line_words: Vec<PrevWord>,
    /// Armed immediately after sentence-ending punctuation (`!`, `?`, `.`) awaiting a trailing Space.
    armed_punct_awaiting_space: bool,
    /// Armed after `. ` / `! ` / `? ` so the next word's first letter is auto-capitalized.
    expect_sentence_cap: bool,
    /// True at start of a line (after Reset / Enter / Tab) so code indentation spaces are NEVER collapsed.
    at_line_start: bool,
    /// True immediately after a completed word followed by `' '` so an accidental 2nd Space is swallowed.
    last_was_word_space: bool,
    /// True after arrows or backspacing into a prior word -> never auto-switch this fragment until Space/Enter.
    suppress_until_delimiter: bool,
    /// True after a mouse click -> guard against switching word suffixes (`ин`, `ая`, `ость`, `ing`).
    cursor_may_be_mid_word: bool,
    /// WASD / key-hold repeat guard (3+ identical consecutive scancodes).
    last_scancode: u16,
    repeat_streak: u8,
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
            fixed_count: 0,
            local_tz_offset_secs: 0,
            buffer: KeyBuffer::new(),
            pending_prev_word: None,
            line_words: Vec::with_capacity(8),
            armed_punct_awaiting_space: false,
            expect_sentence_cap: false,
            at_line_start: true,
            last_was_word_space: false,
            suppress_until_delimiter: false,
            cursor_may_be_mid_word: false,
            last_scancode: 0,
            repeat_streak: 0,
            last_word_keys: Vec::new(),
            last_word_layout: None,
            last_undo: None,
        }
    }

    pub fn set_tz_offset_secs(&mut self, offset_secs: i32) {
        self.local_tz_offset_secs = offset_secs;
    }

    pub fn reload_config(&mut self, config: Config) {
        self.rules.app_rules = config.app_rules.clone();
        self.config = config;
    }

    pub fn update_layouts_and_models(&mut self, layouts: LayoutTable, models: ModelRegistry<'a>) {
        self.layouts = layouts;
        self.models = models;
        self.buffer.clear();
        self.pending_prev_word = None;
        self.line_words.clear();
    }

    pub fn has_pending_undo(&self, timestamp_ms: u64) -> bool {
        if !self.buffer.is_empty() {
            return false;
        }
        match &self.last_undo {
            Some(rec) => timestamp_ms.saturating_sub(rec.timestamp_ms) <= self.config.undo_window_ms,
            None => false,
        }
    }

    #[inline]
    fn visual_enabled(&self) -> bool {
        self.config.indicator_style != IndicatorStyle::None && self.config.show_osd
    }

    fn push_line_word(&mut self, word: PrevWord) {
        if self.line_words.len() >= 8 {
            self.line_words.remove(0);
        }
        self.line_words.push(word);
    }

    fn update_sentence_cap_after_token(&mut self, final_token: &str, delim: char) {
        if delim == ' ' {
            self.armed_punct_awaiting_space = false;
            self.expect_sentence_cap = should_capitalize_after_sentence_end(final_token);
        } else if matches!(delim, '!' | '?' | '.') {
            self.armed_punct_awaiting_space =
                delim != '.' || should_capitalize_after_sentence_end(&format!("{}.", final_token));
            self.expect_sentence_cap = false;
        } else {
            self.armed_punct_awaiting_space = false;
            self.expect_sentence_cap = false;
        }
    }

    pub fn process_event(&mut self, event: InputEvent) -> EngineAction {
        match event {
            InputEvent::ResetContext => {
                self.buffer.clear();
                self.pending_prev_word = None;
                self.line_words.clear();
                self.armed_punct_awaiting_space = false;
                self.expect_sentence_cap = false;
                self.at_line_start = true;
                self.last_was_word_space = false;
                self.suppress_until_delimiter = false;
                self.cursor_may_be_mid_word = false;
                self.last_scancode = 0;
                self.repeat_streak = 0;
                EngineAction::None
            }

            InputEvent::CursorNavigated => {
                // User moved caret with Left/Right/Home/End -> likely editing middle/end of a word!
                self.buffer.clear();
                self.pending_prev_word = None;
                self.line_words.clear();
                self.armed_punct_awaiting_space = false;
                self.expect_sentence_cap = false;
                self.at_line_start = true;
                self.last_was_word_space = false;
                self.suppress_until_delimiter = true;
                self.cursor_may_be_mid_word = true;
                self.repeat_streak = 0;
                EngineAction::None
            }

            InputEvent::MouseClicked => {
                // User clicked somewhere -> could be an empty chat box OR the end of an existing word!
                self.buffer.clear();
                self.pending_prev_word = None;
                self.line_words.clear();
                self.armed_punct_awaiting_space = false;
                self.expect_sentence_cap = false;
                self.at_line_start = true;
                self.last_was_word_space = false;
                self.suppress_until_delimiter = false;
                self.cursor_may_be_mid_word = true;
                self.repeat_streak = 0;
                EngineAction::None
            }

            InputEvent::Backspace => {
                self.repeat_streak = 0;
                self.last_was_word_space = false;
                if self.buffer.pop().is_none() {
                    self.pending_prev_word = None;
                    self.line_words.clear();
                    self.armed_punct_awaiting_space = false;
                    self.expect_sentence_cap = false;
                    // Protect real word-ending edits (`ин`, `ше`, `ру`, `цу`, `мма`, `ость`, `ing`, `ed`)
                    // via smart suffix guard, WITHOUT hard-blocking full wrong-layout words (`ghbdtn`, `руддщ`)
                    // when the user erased text with Backspace to type a fresh word!
                    self.cursor_may_be_mid_word = true;
                }
                EngineAction::None
            }

            InputEvent::UndoPressed { timestamp_ms } => self.handle_undo(timestamp_ms),

            InputEvent::ManualConvertPressed {
                current_layout,
                timestamp_ms,
            } => self.handle_manual_convert(current_layout, timestamp_ms),

            InputEvent::ConvertLinePressed {
                current_layout,
                timestamp_ms,
            } => self.handle_convert_line(current_layout, timestamp_ms),

            InputEvent::ConvertCasePressed => {
                if self.config.enabled {
                    EngineAction::ConvertSelectionCase
                } else {
                    EngineAction::None
                }
            }

            InputEvent::KeyDown {
                key,
                current_layout,
                process_name,
                is_password,
                is_fullscreen_game,
                timestamp_ms,
            } => {
                if !self.config.enabled
                    || (self.config.pause_in_passwords && is_password)
                    || (self.config.pause_in_games && is_fullscreen_game)
                {
                    self.buffer.clear();
                    self.pending_prev_word = None;
                    self.line_words.clear();
                    self.armed_punct_awaiting_space = false;
                    self.expect_sentence_cap = false;
                    return EngineAction::None;
                }

                let mode = self.rules.effective_mode(&process_name, self.config.mode);
                if mode == SwitchMode::Disabled {
                    self.buffer.clear();
                    self.pending_prev_word = None;
                    self.line_words.clear();
                    self.armed_punct_awaiting_space = false;
                    self.expect_sentence_cap = false;
                    return EngineAction::None;
                }

                // WASD / held-key repeat protection: 3+ identical WASD/letter repeats -> game hold, ignore!
                // Never wipe on ellipsis `...` (scancode 0x34/0x35) or `www` (`0x11` up to 3 chars, wipe at 4+ `wwww`)!
                let is_dot_key = matches!(key.scancode, 0x34 | 0x35) && !key.shift;
                let max_repeat = if key.scancode == 0x11 { 4 } else { 3 };
                if !is_dot_key && key.scancode == self.last_scancode {
                    self.repeat_streak = self.repeat_streak.saturating_add(1);
                    if self.repeat_streak >= max_repeat {
                        self.buffer.clear();
                        self.pending_prev_word = None;
                        self.suppress_until_delimiter = true;
                        return EngineAction::None;
                    }
                } else {
                    self.last_scancode = key.scancode;
                    self.repeat_streak = 1;
                }

                // If OS layout changed mid-word (e.g. manual Alt+Shift mid-buffer or async layout switch),
                // reset the active word buffer cleanly so keys from two layouts never mix!
                if !self.buffer.is_empty() && self.last_word_layout != Some(current_layout) {
                    self.buffer.clear();
                    self.pending_prev_word = None;
                    self.repeat_streak = 0;
                }

                if self.buffer.is_empty() {
                    self.last_word_layout = Some(current_layout);
                }

                let mut k = key;
                let cur_map = self.layouts.by_id(current_layout);
                let is_dead = cur_map.map(|m| m.is_dead_key(k)).unwrap_or(false);
                if is_dead {
                    k.produced_len = 0;
                    self.buffer.push(k);
                    return EngineAction::None;
                }

                let cur_out = cur_map.map(|l| l.map_key(k)).unwrap_or("");
                let is_letter_anywhere = self.layouts.is_letter_in_any_layout(k);

                // Ignore unmapped/modifier scancodes that produce no output in any layout
                if cur_out.is_empty() && !is_letter_anywhere {
                    return EngineAction::None;
                }

                // Any non-space printable character after `!` / `?` means no space followed immediately
                self.armed_punct_awaiting_space = false;
                self.at_line_start = false;
                self.last_was_word_space = false;

                if k.produced_len == 0 {
                    k.produced_len = cur_out.encode_utf16().count().max(1) as u8;
                }

                // Sentence-ending & layout-shifted trailing punctuation that is NOT a letter in ANY layout.
                // Handles BOTH `cjukfcty&` (RU Shift+7 -> `?`) AND `cjukfcty?` (EN Shift+/ -> `?`),
                // plus `ghbdtn/` (RU `/` -> `.`), `ghbdtn^` (`:`), `ghbdtn$` (`;`), `ghbdtn!`, `(ghbdtn)`.
                // Do NOT split on `/` when buffer already looks like a URL (`:` / `/` / `.`) so `ццц.нфтвуч.кг/maps` stays intact!
                let is_trailing_slash = cur_out == "/" && !self.buffer.is_empty() && {
                    let cur_buf = cur_map
                        .map(|l| l.map_sequence(self.buffer.as_slice()))
                        .unwrap_or_default();
                    !cur_buf.contains(':') && !cur_buf.contains('/') && !cur_buf.contains('.')
                };
                if !is_letter_anywhere
                    && (matches!(cur_out, "!" | "?" | ")" | "&" | "^" | "$") || is_trailing_slash)
                    && !self.buffer.is_empty()
                {
                    let delim_ch = cur_out.chars().next().unwrap_or(' ');
                    return self.evaluate_delimiter_with_key(
                        delim_ch,
                        Some(k),
                        current_layout,
                        &process_name,
                        is_password,
                        is_fullscreen_game,
                        timestamp_ms,
                    );
                }

                let is_alnum = !cur_out.is_empty()
                    && cur_out
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '-' || c == '_');

                if is_letter_anywhere
                    || is_alnum
                    || matches!(cur_out, "." | "," | ";" | "'" | "[" | "]" | "/" | ":")
                {
                    self.buffer.push(k);
                } else {
                    self.buffer.clear();
                    self.pending_prev_word = None;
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
            } => self.evaluate_delimiter(
                ch,
                current_layout,
                &process_name,
                is_password,
                is_fullscreen_game,
                timestamp_ms,
            ),
        }
    }

    fn evaluate_delimiter(
        &mut self,
        ch: char,
        current_layout: LayoutId,
        process_name: &str,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    ) -> EngineAction {
        self.evaluate_delimiter_with_key(
            ch,
            None,
            current_layout,
            process_name,
            is_password,
            is_fullscreen_game,
            timestamp_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_delimiter_with_key(
        &mut self,
        ch: char,
        delim_key: Option<KeyStroke>,
        current_layout: LayoutId,
        process_name: &str,
        is_password: bool,
        is_fullscreen_game: bool,
        timestamp_ms: u64,
    ) -> EngineAction {
        let was_suppressed = self.suppress_until_delimiter;
        let may_be_mid_word = self.cursor_may_be_mid_word;
        // Delimiter starts a clean fresh word next!
        self.suppress_until_delimiter = false;
        self.cursor_may_be_mid_word = false;
        self.last_scancode = 0;
        self.repeat_streak = 0;

        if self.buffer.is_empty() || self.buffer.is_overflowed() {
            self.buffer.clear();
            self.pending_prev_word = None;
            if ch == ' ' {
                let mut swallow = false;
                if self.armed_punct_awaiting_space {
                    self.armed_punct_awaiting_space = false;
                    self.expect_sentence_cap = true;
                    self.last_was_word_space = true;
                } else if self.config.enabled
                    && self.config.collapse_double_spaces
                    && self.last_was_word_space
                    && !self.at_line_start
                    && !(self.config.pause_in_passwords && is_password)
                    && !(self.config.pause_in_games && is_fullscreen_game)
                    && self.rules.effective_mode(process_name, self.config.mode) != SwitchMode::Disabled
                {
                    swallow = true;
                }
                return if swallow {
                    EngineAction::SwallowKey
                } else {
                    EngineAction::None
                };
            } else {
                self.armed_punct_awaiting_space = false;
                self.expect_sentence_cap = false;
                self.last_was_word_space = false;
                if ch == '\r' || ch == '\n' || ch == '\t' {
                    self.at_line_start = true;
                }
                self.line_words.clear();
            }
            return EngineAction::None;
        }

        let need_sentence_cap = self.expect_sentence_cap;
        self.expect_sentence_cap = false;
        self.armed_punct_awaiting_space = false;
        if ch == ' ' {
            self.last_was_word_space = true;
            self.at_line_start = false;
        } else {
            self.last_was_word_space = false;
            if ch == '\r' || ch == '\n' || ch == '\t' {
                self.at_line_start = true;
            }
        }

        let keys: Vec<KeyStroke> = self.buffer.as_slice().to_vec();
        let bs_count = self.buffer.total_backspace_count();
        self.buffer.clear();

        self.last_word_keys = keys.clone();
        self.last_word_layout = Some(current_layout);

        if ch == '\r' || ch == '\n' || ch == '\t' {
            self.line_words.clear();
        }

        if was_suppressed
            || !self.config.enabled
            || (self.config.pause_in_passwords && is_password)
            || (self.config.pause_in_games && is_fullscreen_game)
        {
            self.pending_prev_word = None;
            return EngineAction::None;
        }

        let mode = self.rules.effective_mode(process_name, self.config.mode);
        if matches!(mode, SwitchMode::Disabled | SwitchMode::ManualOnly) {
            self.pending_prev_word = None;
            if ch == ' ' {
                if let Some(cm) = self.layouts.by_id(current_layout) {
                    let orig = cm.map_sequence(&keys);
                    self.push_line_word(PrevWord {
                        keys,
                        text_in_cur: orig,
                        bs_len: bs_count,
                        layout_id: current_layout,
                    });
                }
            }
            return EngineAction::None;
        }

        let Some(cur_map) = self.layouts.by_id(current_layout).cloned() else {
            self.pending_prev_word = None;
            return EngineAction::None;
        };
        let orig_text = cur_map.map_sequence(&keys);
        let from_badge = cur_map.badge.clone();
        let prev_word = self.pending_prev_word.take();

        // 0. User-defined Snippets / Abbreviations (Dual Mode):
        //    - `SnippetMode::Prefix` (default): typing the start of the phrase (`фгб`, `фгбо`, `фгбоу` -> `ФГБОУ ВО ...`,
        //      or `вект`, `векто`, `вектор` -> `ООО «Вектор Технологий»`) completes the full phrase!
        //    - `SnippetMode::Exact`: expands only on exact short trigger match (`адр` -> `г. Москва, ул. Тверская, д. 1`).
        //    Supports dynamic `{дата}`/`{date}`, `{iso}`, `{время}`/`{time}`, `{датавремя}`, `{буфер}`/`{clip}`.
        if !self.config.snippets.is_empty() {
            let orig_low = orig_text.to_lowercase();
            let orig_chars = orig_low.chars().count();
            let snippet_mode = self.config.snippet_mode;
            if let Some(sn) = self
                .config
                .snippets
                .iter()
                .find(|s| {
                    let tr_low = s.trigger.trim().to_lowercase();
                    let exp_low = s.expansion.trim().to_lowercase();
                    if exp_low.is_empty() || orig_low == exp_low {
                        return false;
                    }
                    match snippet_mode {
                        SnippetMode::Exact => {
                            !tr_low.is_empty()
                                && (!may_be_mid_word || tr_low.chars().count() >= 2)
                                && orig_low == tr_low
                        }
                        SnippetMode::Prefix => {
                            // Derive effective prefix (trigger if non-empty, else first 3 chars of expansion)
                            let prefix: String = if !tr_low.is_empty() {
                                tr_low
                            } else {
                                exp_low.chars().take(3).collect()
                            };
                            let pref_chars = prefix.chars().count();
                            if pref_chars < 2 || orig_chars < pref_chars {
                                return false;
                            }
                            if orig_low == prefix {
                                return true;
                            }
                            if !orig_low.starts_with(&prefix) {
                                return false;
                            }
                            // Match longer prefix of the full expansion OR any word inside the expansion
                            // (e.g. `фгб`/`фгбо`/`фгбоу` for `ФГБОУ ...`, `вект`/`векто`/`вектор` for `ООО «Вектор...»`)!
                            exp_low.starts_with(&orig_low)
                                || exp_low
                                    .split(|c: char| !c.is_alphanumeric())
                                    .any(|w| !w.is_empty() && w.starts_with(&orig_low))
                        }
                    }
                })
                .cloned()
            {
                let expanded = expand_datetime_placeholders(
                    &sn.expansion,
                    timestamp_ms,
                    self.local_tz_offset_secs,
                );
                self.update_sentence_cap_after_token(&expanded, ch);
                self.fixed_count = self.fixed_count.saturating_add(1);
                self.last_undo = Some(UndoRecord {
                    original_keys: keys,
                    original_text: orig_text,
                    replaced_text: expanded.clone(),
                    delimiter: Some(ch),
                    from_layout: current_layout,
                    from_badge: from_badge.clone(),
                    to_layout: current_layout,
                    to_badge: from_badge.clone(),
                    skip_learn_ignore: true,
                    timestamp_ms,
                });
                return EngineAction::AutoReplace {
                    target_layout: current_layout,
                    backspace_count: bs_count,
                    replacement: expanded,
                    delimiter: Some(ch),
                    from_badge: from_badge.clone(),
                    to_badge: from_badge,
                    feedback: FeedbackKind::Fix,
                    show_osd: self.visual_enabled(),
                };
            }
        }

        if self.rules.is_ignored(&orig_text) {
            self.update_sentence_cap_after_token(&orig_text, ch);
            if ch == ' ' {
                let pw = PrevWord {
                    keys,
                    text_in_cur: orig_text,
                    bs_len: bs_count,
                    layout_id: current_layout,
                };
                self.push_line_word(pw.clone());
                self.pending_prev_word = Some(pw);
            }
            return EngineAction::None;
        }

        // Mid-word click suffix guard: if user clicked with the mouse (could be an empty chat box
        // OR the end of an existing word), protect ONLY tokens that actually look like a valid
        // suffix in the current language (0 unseen internal/ending trigrams, no embedded layout punct),
        // so first words typed in the wrong layout (`rfr`, `xnj`, `yflj`, `nj;t`, `gbitim`, `руддщ`,
        // `еуые`, `црфе`, `ghbdtn`) ALWAYS switch immediately!
        let looks_like_url_or_layout_punct = orig_text.contains('.')
            || orig_text.contains(',')
            || orig_text.contains(';')
            || orig_text.contains(':')
            || orig_text.contains('/')
            || filter::has_embedded_layout_punctuation(&orig_text);
        let skip_layout_switch_for_suffix = if may_be_mid_word && !looks_like_url_or_layout_punct {
            let (suffix_core, _) = filter::strip_trailing_prose_punctuation(&orig_text);
            self.models
                .get(&cur_map.lang_code)
                .map(|m| m.looks_like_valid_suffix(suffix_core))
                .unwrap_or(false)
        } else {
            false
        };

        // 1. Primary check: Wrong keyboard layout (includes wrong-layout URLs like `ццц.нфтвуч.кг` -> `www.yandex.ru`!)
        if !skip_layout_switch_for_suffix {
            let detection = detect_wrong_layout(
                &keys,
                current_layout,
                &self.layouts,
                &self.models,
                self.config.sensitivity,
            );

            match detection {
                DetectionResult::SwitchLayout {
                    target_layout,
                    target_lang,
                    target_badge,
                    replacement,
                    trailing_suffix,
                    ..
                } => {
                    if mode == SwitchMode::SwitchNotify {
                        self.update_sentence_cap_after_token(&orig_text, ch);
                        return EngineAction::SwitchOnly {
                            target_layout,
                            from_badge,
                            to_badge: target_badge,
                            show_osd: self.visual_enabled(),
                        };
                    }

                    let mut total_bs = bs_count;
                    let mut full_orig = orig_text.clone();
                    let mut full_replacement = format!("{}{}", replacement, trailing_suffix);

                    // Remap layout-shifted trailing punctuation (`&`->`?`, `/`->`.`, `^`->`:`, `$`->`;`)
                    // using the target layout, while preserving explicit `?`, `!`, `)`.
                    let final_delim = if matches!(ch, '&' | '^' | '$' | '/') {
                        delim_key
                            .and_then(|dk| self.layouts.by_id(target_layout).map(|m| m.map_key(dk)))
                            .and_then(|s| {
                                let mut chars = s.chars();
                                match (chars.next(), chars.next()) {
                                    (Some(c), None) if !c.is_alphanumeric() => Some(c),
                                    _ => None,
                                }
                            })
                            .unwrap_or(ch)
                    } else {
                        ch
                    };

                    // Retroactive 1-3 char first-word merge (`z ghbdtn` -> `я привет`, `lf ghbdtn` -> `да привет`,
                    // `ns rfr` -> `ты как`, `ult ns` -> `где ты`), NEVER touching real standalone cur-lang words (`ok`, `hi`)!
                    let mut merged_prev = false;
                    if let Some(pw) = prev_word {
                        if pw.layout_id == current_layout && pw.keys.len() <= 3 {
                            let pw_cur_lower = pw.text_in_cur.to_lowercase();
                            let prev_is_real_cur_word = pw.keys.len() >= 2
                                && self
                                    .models
                                    .get(&cur_map.lang_code)
                                    .map(|m| m.has_short_word(&pw_cur_lower))
                                    .unwrap_or(false);
                            if !prev_is_real_cur_word {
                                if let Some(alt_map) = self.layouts.by_id(target_layout) {
                                    let prev_alt = alt_map.map_sequence(&pw.keys);
                                    let prev_alt_lower = prev_alt.to_lowercase();
                                    let prev_is_valid_in_alt = self
                                        .models
                                        .get(&target_lang)
                                        .map(|m| {
                                            let cc = prev_alt_lower.chars().count();
                                            if cc == 1 {
                                                prev_alt_lower
                                                    .chars()
                                                    .next()
                                                    .map(|c| m.has_single_char_word(c))
                                                    .unwrap_or(false)
                                            } else if cc <= 3 {
                                                m.has_short_word(&prev_alt_lower)
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(false);

                                    if prev_is_valid_in_alt {
                                        total_bs = pw.bs_len + 1 + bs_count;
                                        full_orig = format!("{} {}", pw.text_in_cur, orig_text);
                                        full_replacement = format!("{} {}", prev_alt, full_replacement);
                                        merged_prev = true;
                                    }
                                }
                            }
                        }
                    }

                    // Apply sentence-start capitalization if armed after `. ` / `! ` / `? ` (unless URL!)
                    if !merged_prev
                        && need_sentence_cap
                        && self.config.auto_capitalize
                        && !filter::should_ignore_token(&full_replacement)
                    {
                        full_replacement = capitalize_first_letter(&full_replacement);
                    }

                    self.update_sentence_cap_after_token(&full_replacement, final_delim);
                    self.line_words.clear();
                    self.fixed_count = self.fixed_count.saturating_add(1);
                    self.last_undo = Some(UndoRecord {
                        original_keys: keys,
                        original_text: full_orig,
                        replaced_text: full_replacement.clone(),
                        delimiter: Some(final_delim),
                        from_layout: current_layout,
                        from_badge: from_badge.clone(),
                        to_layout: target_layout,
                        to_badge: target_badge.clone(),
                        skip_learn_ignore: false,
                        timestamp_ms,
                    });

                    return EngineAction::AutoReplace {
                        target_layout,
                        backspace_count: total_bs,
                        replacement: full_replacement,
                        delimiter: Some(final_delim),
                        from_badge,
                        to_badge: target_badge,
                        feedback: FeedbackKind::LayoutSwitch,
                        show_osd: self.visual_enabled(),
                    };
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
                            show_osd: self.visual_enabled(),
                        };
                    }
                    self.fixed_count = self.fixed_count.saturating_add(1);
                    self.line_words.clear();
                    return EngineAction::ImeReplay {
                        target_layout,
                        backspace_count: bs_count,
                        latin_keys,
                        from_badge,
                        to_badge: target_badge,
                        show_osd: self.visual_enabled(),
                    };
                }

                DetectionResult::KeepCurrent => {}
            }
        }

        // 2. Hardware-verified accidental CapsLock fix (`пРИВЕТ` -> `Привет`, `hELLO` -> `Hello`).
        // ONLY fires when hardware `caps_lock == true`, first key held `shift == true`, and remaining keys had `shift == false`!
        // 100% immune to `iPHONE`, `iOS`, `eBay`, `macOS` (where CapsLock is OFF)!
        if self.config.caps_lock_fix
            && mode == SwitchMode::AutoFix
            && !may_be_mid_word
            && keys.len() >= 3
            && keys[0].caps_lock
            && keys[0].shift
            && keys[1..].iter().all(|k| k.caps_lock && !k.shift)
            && orig_text.chars().all(|c| c.is_alphabetic())
        {
            let lower = orig_text.to_lowercase();
            let valid_in_cur = self
                .models
                .get(&cur_map.lang_code)
                .map(|m| {
                    let ev = m.evaluate_word(&lower);
                    ev.is_short_word_hit || (ev.unseen_trigrams == 0 && ev.score > 10.0)
                })
                .unwrap_or(false);

            if valid_in_cur {
                let fixed = capitalize_first_letter(&lower);
                self.update_sentence_cap_after_token(&fixed, ch);
                self.fixed_count = self.fixed_count.saturating_add(1);
                self.last_undo = Some(UndoRecord {
                    original_keys: keys,
                    original_text: orig_text,
                    replaced_text: fixed.clone(),
                    delimiter: Some(ch),
                    from_layout: current_layout,
                    from_badge: from_badge.clone(),
                    to_layout: current_layout,
                    to_badge: from_badge.clone(),
                    skip_learn_ignore: true,
                    timestamp_ms,
                });

                return EngineAction::FixCapsLock {
                    backspace_count: bs_count,
                    replacement: fixed,
                    delimiter: Some(ch),
                    badge: from_badge,
                    show_osd: self.visual_enabled(),
                };
            }
        }

        // 2.5. Two-Initial-Capitals fix (`ПРивет` -> `Привет`, `СПасибо` -> `Спасибо`, `THanks` -> `Thanks`)
        //      Triggered when Shift is released 1 key too late; 100% immune to ALLCAPS (`МИРЭА`, `ФГБОУ`, `NASA`)
        //      and camelCase (`iPhone`, `macOS`).
        if self.config.caps_lock_fix
            && mode == SwitchMode::AutoFix
            && !may_be_mid_word
            && orig_text.chars().all(|c| c.is_alphabetic())
        {
            let mut ch_it = orig_text.chars();
            if let (Some(c0), Some(c1), Some(c2)) = (ch_it.next(), ch_it.next(), ch_it.next()) {
                if c0.is_uppercase()
                    && c1.is_uppercase()
                    && c2.is_lowercase()
                    && ch_it.all(|c| c.is_lowercase())
                    && orig_text.chars().count() >= 4
                {
                    let lower = orig_text.to_lowercase();
                    let valid_in_cur = self
                        .models
                        .get(&cur_map.lang_code)
                        .map(|m| {
                            m.has_dict_word(&lower)
                                || {
                                    let ev = m.evaluate_word(&lower);
                                    ev.unseen_trigrams == 0 && ev.score > 12.0
                                }
                        })
                        .unwrap_or(false);
                    if valid_in_cur {
                        let fixed = capitalize_first_letter(&lower);
                        self.update_sentence_cap_after_token(&fixed, ch);
                        self.fixed_count = self.fixed_count.saturating_add(1);
                        self.last_undo = Some(UndoRecord {
                            original_keys: keys,
                            original_text: orig_text,
                            replaced_text: fixed.clone(),
                            delimiter: Some(ch),
                            from_layout: current_layout,
                            from_badge: from_badge.clone(),
                            to_layout: current_layout,
                            to_badge: from_badge.clone(),
                            skip_learn_ignore: true,
                            timestamp_ms,
                        });
                        return EngineAction::AutoReplace {
                            target_layout: current_layout,
                            backspace_count: bs_count,
                            replacement: fixed,
                            delimiter: Some(ch),
                            from_badge: from_badge.clone(),
                            to_badge: from_badge,
                            feedback: FeedbackKind::Fix,
                            show_osd: self.visual_enabled(),
                        };
                    }
                }
            }
        }

        // 3. Opt-in Smart Mandatory Auto-Hyphen:
        //    3a. Single merged missing-hyphen words (`чтото` -> `что-то`, `всетаки` -> `все-таки`, `помоему` -> `по-моему`)
        //    3b. Two-word mandatory hyphen pairs (`что то` -> `что-то`, `где то` -> `где-то`, `из за` -> `из-за`)
        if self.config.auto_hyphen && mode == SwitchMode::AutoFix {
            if let Some(mut joined) =
                hyphen::check_single_word_missing_hyphen(&cur_map.lang_code, &orig_text)
            {
                if need_sentence_cap && self.config.auto_capitalize {
                    joined = capitalize_first_letter(&joined);
                }
                self.update_sentence_cap_after_token(&joined, ch);
                self.fixed_count = self.fixed_count.saturating_add(1);
                self.last_undo = Some(UndoRecord {
                    original_keys: keys.clone(),
                    original_text: orig_text.clone(),
                    replaced_text: joined.clone(),
                    delimiter: Some(ch),
                    from_layout: current_layout,
                    from_badge: from_badge.clone(),
                    to_layout: current_layout,
                    to_badge: from_badge.clone(),
                    skip_learn_ignore: false,
                    timestamp_ms,
                });
                if ch == ' ' {
                    let pw = PrevWord {
                        keys,
                        text_in_cur: joined.clone(),
                        bs_len: joined.encode_utf16().count(),
                        layout_id: current_layout,
                    };
                    self.push_line_word(pw.clone());
                    self.pending_prev_word = Some(pw);
                }
                return EngineAction::AutoReplace {
                    target_layout: current_layout,
                    backspace_count: bs_count,
                    replacement: joined,
                    delimiter: Some(ch),
                    from_badge: from_badge.clone(),
                    to_badge: from_badge,
                    feedback: FeedbackKind::Fix,
                    show_osd: self.visual_enabled(),
                };
            }

            if let Some(ref pw) = prev_word {
                if pw.layout_id == current_layout {
                    if let Some(joined) =
                        hyphen::check_mandatory_hyphen(&cur_map.lang_code, &pw.text_in_cur, &orig_text)
                    {
                        let full_orig = format!("{} {}", pw.text_in_cur, orig_text);
                        if !self.rules.is_ignored(&full_orig) {
                            let total_bs = pw.bs_len + 1 + bs_count;
                            self.update_sentence_cap_after_token(&joined, ch);
                            self.fixed_count = self.fixed_count.saturating_add(1);
                            self.last_undo = Some(UndoRecord {
                                original_keys: keys,
                                original_text: full_orig,
                                replaced_text: joined.clone(),
                                delimiter: Some(ch),
                                from_layout: current_layout,
                                from_badge: from_badge.clone(),
                                to_layout: current_layout,
                                to_badge: from_badge.clone(),
                                skip_learn_ignore: false,
                                timestamp_ms,
                            });
                            return EngineAction::AutoReplace {
                                target_layout: current_layout,
                                backspace_count: total_bs,
                                replacement: joined,
                                delimiter: Some(ch),
                                from_badge: from_badge.clone(),
                                to_badge: from_badge,
                                feedback: FeedbackKind::Fix,
                                show_osd: self.visual_enabled(),
                            };
                        }
                    }
                }
            }
        }

        // 4. Opt-in Typo Auto-Fix (`поробовал` -> `попробовал`, `начаьт` -> `начать`, `првиет` -> `привет`)
        let allow_typo_after_click = !may_be_mid_word || orig_text.chars().count() >= 5;
        if self.config.typo_fix && mode == SwitchMode::AutoFix && allow_typo_after_click {
            if let Some(model) = self.models.get(&cur_map.lang_code) {
                if let Some(mut fixed) = typo::suggest_typo_fix(&orig_text, model) {
                    if need_sentence_cap && self.config.auto_capitalize {
                        fixed = capitalize_first_letter(&fixed);
                    }
                    if fixed != orig_text {
                        self.update_sentence_cap_after_token(&fixed, ch);
                        self.fixed_count = self.fixed_count.saturating_add(1);
                        self.last_undo = Some(UndoRecord {
                            original_keys: keys.clone(),
                            original_text: orig_text.clone(),
                            replaced_text: fixed.clone(),
                            delimiter: Some(ch),
                            from_layout: current_layout,
                            from_badge: from_badge.clone(),
                            to_layout: current_layout,
                            to_badge: from_badge.clone(),
                            skip_learn_ignore: false,
                            timestamp_ms,
                        });
                        if ch == ' ' {
                            let pw = PrevWord {
                                keys,
                                text_in_cur: fixed.clone(),
                                bs_len: fixed.encode_utf16().count(),
                                layout_id: current_layout,
                            };
                            self.push_line_word(pw.clone());
                            self.pending_prev_word = Some(pw);
                        }
                        return EngineAction::AutoReplace {
                            target_layout: current_layout,
                            backspace_count: bs_count,
                            replacement: fixed,
                            delimiter: Some(ch),
                            from_badge: from_badge.clone(),
                            to_badge: from_badge,
                            feedback: FeedbackKind::Fix,
                            show_osd: self.visual_enabled(),
                        };
                    }
                }
            }
        }

        // 4.5. Opt-in Unambiguous Russian Auto-`ё` (`еще` -> `ещё`, `идет` -> `идёт`, `самолет` -> `самолёт`)
        if self.config.auto_yo && mode == SwitchMode::AutoFix {
            if let Some(mut with_yo) = yo::restore_yo(&cur_map.lang_code, &orig_text) {
                if need_sentence_cap && self.config.auto_capitalize {
                    with_yo = capitalize_first_letter(&with_yo);
                }
                if with_yo != orig_text {
                    self.update_sentence_cap_after_token(&with_yo, ch);
                    self.fixed_count = self.fixed_count.saturating_add(1);
                    self.last_undo = Some(UndoRecord {
                        original_keys: keys.clone(),
                        original_text: orig_text.clone(),
                        replaced_text: with_yo.clone(),
                        delimiter: Some(ch),
                        from_layout: current_layout,
                        from_badge: from_badge.clone(),
                        to_layout: current_layout,
                        to_badge: from_badge.clone(),
                        skip_learn_ignore: false,
                        timestamp_ms,
                    });
                    if ch == ' ' {
                        let pw = PrevWord {
                            keys,
                            text_in_cur: with_yo.clone(),
                            bs_len: with_yo.encode_utf16().count(),
                            layout_id: current_layout,
                        };
                        self.push_line_word(pw.clone());
                        self.pending_prev_word = Some(pw);
                    }
                    return EngineAction::AutoReplace {
                        target_layout: current_layout,
                        backspace_count: bs_count,
                        replacement: with_yo,
                        delimiter: Some(ch),
                        from_badge: from_badge.clone(),
                        to_badge: from_badge,
                        feedback: FeedbackKind::Fix,
                        show_osd: self.visual_enabled(),
                    };
                }
            }
        }

        // 5. Auto-Capitalize after sentence-ending `. ` / `! ` / `? ` (enabled by default!)
        if need_sentence_cap
            && self.config.auto_capitalize
            && mode == SwitchMode::AutoFix
            && !may_be_mid_word
            && !filter::should_ignore_token(&orig_text)
        {
            if let Some(first_ch) = orig_text.chars().next() {
                if first_ch.is_lowercase() {
                    let cap = capitalize_first_letter(&orig_text);
                    if cap != orig_text {
                        self.update_sentence_cap_after_token(&cap, ch);
                        self.fixed_count = self.fixed_count.saturating_add(1);
                        let mut cap_keys = keys.clone();
                        if let Some(k0) = cap_keys.first_mut() {
                            k0.shift = true;
                        }
                        self.last_undo = Some(UndoRecord {
                            original_keys: keys,
                            original_text: orig_text,
                            replaced_text: cap.clone(),
                            delimiter: Some(ch),
                            from_layout: current_layout,
                            from_badge: from_badge.clone(),
                            to_layout: current_layout,
                            to_badge: from_badge.clone(),
                            skip_learn_ignore: true,
                            timestamp_ms,
                        });
                        if ch == ' ' {
                            let pw = PrevWord {
                                keys: cap_keys,
                                text_in_cur: cap.clone(),
                                bs_len: cap.encode_utf16().count(),
                                layout_id: current_layout,
                            };
                            self.push_line_word(pw.clone());
                            self.pending_prev_word = Some(pw);
                        }
                        return EngineAction::AutoReplace {
                            target_layout: current_layout,
                            backspace_count: bs_count,
                            replacement: cap,
                            delimiter: Some(ch),
                            from_badge: from_badge.clone(),
                            to_badge: from_badge,
                            feedback: FeedbackKind::Fix,
                            show_osd: self.visual_enabled(),
                        };
                    }
                }
            }
        }

        // Update sentence-cap arming state for the next word
        self.update_sentence_cap_after_token(&orig_text, ch);

        // Always record completed word before Space so `что то` -> `что-то`, `z ghbdtn` -> `я привет`,
        // and Convert Last Line (`Shift+Pause`) work seamlessly!
        if ch == ' ' {
            let pw = PrevWord {
                keys,
                text_in_cur: orig_text,
                bs_len: bs_count,
                layout_id: current_layout,
            };
            self.push_line_word(pw.clone());
            self.pending_prev_word = Some(pw);
        }

        EngineAction::None
    }

    fn handle_undo(&mut self, timestamp_ms: u64) -> EngineAction {
        let Some(rec) = self.last_undo.take() else {
            return EngineAction::None;
        };
        if timestamp_ms.saturating_sub(rec.timestamp_ms) > self.config.undo_window_ms {
            return EngineAction::None;
        }
        if !self.buffer.is_empty() {
            return EngineAction::None;
        }

        self.pending_prev_word = None;
        self.line_words.clear();
        self.expect_sentence_cap = false;
        self.armed_punct_awaiting_space = false;
        self.fixed_count = self.fixed_count.saturating_sub(1);

        let extra_delim = if rec.delimiter.is_some() { 1 } else { 0 };
        let bs_count = rec.replaced_text.encode_utf16().count() + extra_delim;
        let mut restore = rec.original_text.clone();
        if let Some(d) = rec.delimiter {
            restore.push(d);
        }

        let learned = if self.config.auto_learn_on_undo && !rec.skip_learn_ignore {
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
            show_osd: self.visual_enabled(),
        }
    }

    fn handle_manual_convert(&mut self, current_layout: LayoutId, timestamp_ms: u64) -> EngineAction {
        if !self.config.enabled {
            return EngineAction::None;
        }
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
        let replacement = if target_map.script == ScriptFamily::Hangul {
            crate::detector::hangul::compose_jamo(&raw)
        } else {
            raw
        };

        let orig_text = cur_map.map_sequence(&keys);
        self.fixed_count = self.fixed_count.saturating_add(1);
        self.last_undo = Some(UndoRecord {
            original_keys: keys,
            original_text: orig_text,
            replaced_text: replacement.clone(),
            delimiter: if had_delim { Some(' ') } else { None },
            from_layout: cur_map.id,
            from_badge: cur_map.badge.clone(),
            to_layout: target_map.id,
            to_badge: target_map.badge.clone(),
            skip_learn_ignore: true,
            timestamp_ms,
        });

        EngineAction::AutoReplace {
            target_layout: target_map.id,
            backspace_count: bs_count,
            replacement,
            delimiter: if had_delim { Some(' ') } else { None },
            from_badge: cur_map.badge.clone(),
            to_badge: target_map.badge.clone(),
            feedback: FeedbackKind::LayoutSwitch,
            show_osd: self.visual_enabled(),
        }
    }

    /// Convert the entire mistyped last line (up to 8 recent space-separated words + active buffer)
    /// in one shot without highlighting — inspired by Mahou (`Shift+Pause`) and Punto Switcher.
    fn handle_convert_line(&mut self, current_layout: LayoutId, timestamp_ms: u64) -> EngineAction {
        if !self.config.enabled {
            return EngineAction::None;
        }
        if self.layouts.layouts.len() < 2 {
            return EngineAction::None;
        }

        let mut words: Vec<PrevWord> = core::mem::take(&mut self.line_words);
        let had_trailing_space = self.buffer.is_empty();
        if !self.buffer.is_empty() {
            let keys = self.buffer.as_slice().to_vec();
            let bs = self.buffer.total_backspace_count();
            self.buffer.clear();
            let text_in_cur = self
                .layouts
                .by_id(current_layout)
                .map(|m| m.map_sequence(&keys))
                .unwrap_or_default();
            words.push(PrevWord {
                keys,
                text_in_cur,
                bs_len: bs,
                layout_id: current_layout,
            });
        }
        self.pending_prev_word = None;
        self.last_word_keys.clear();

        if words.is_empty() {
            return EngineAction::ConvertSelection;
        }

        let src_layout = words.last().map(|w| w.layout_id).unwrap_or(current_layout);
        // Keep only the contiguous trailing suffix of words typed on `src_layout`
        let start_idx = words
            .iter()
            .rposition(|w| w.layout_id != src_layout)
            .map(|i| i + 1)
            .unwrap_or(0);
        let slice = &words[start_idx..];
        if slice.is_empty() {
            return EngineAction::ConvertSelection;
        }

        let cur_idx = self
            .layouts
            .layouts
            .iter()
            .position(|l| l.id == src_layout)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.layouts.layouts.len();
        let cur_map = &self.layouts.layouts[cur_idx];
        let target_map = &self.layouts.layouts[next_idx];

        let mut orig_parts = Vec::with_capacity(slice.len());
        let mut repl_parts = Vec::with_capacity(slice.len());
        let mut total_bs = 0usize;
        for (i, w) in slice.iter().enumerate() {
            if i > 0 {
                total_bs += 1; // space between words
            }
            total_bs += w.bs_len;
            orig_parts.push(w.text_in_cur.clone());
            let raw = target_map.map_sequence(&w.keys);
            let mapped = if target_map.script == ScriptFamily::Hangul {
                crate::detector::hangul::compose_jamo(&raw)
            } else {
                raw
            };
            repl_parts.push(mapped);
        }
        if had_trailing_space {
            total_bs += 1;
        }

        let full_orig = orig_parts.join(" ");
        let full_repl = repl_parts.join(" ");

        self.fixed_count = self.fixed_count.saturating_add(1);
        self.last_undo = Some(UndoRecord {
            original_keys: slice.last().map(|w| w.keys.clone()).unwrap_or_default(),
            original_text: full_orig,
            replaced_text: full_repl.clone(),
            delimiter: if had_trailing_space { Some(' ') } else { None },
            from_layout: cur_map.id,
            from_badge: cur_map.badge.clone(),
            to_layout: target_map.id,
            to_badge: target_map.badge.clone(),
            skip_learn_ignore: true,
            timestamp_ms,
        });

        EngineAction::AutoReplace {
            target_layout: target_map.id,
            backspace_count: total_bs,
            replacement: full_repl,
            delimiter: if had_trailing_space { Some(' ') } else { None },
            from_badge: cur_map.badge.clone(),
            to_badge: target_map.badge.clone(),
            feedback: FeedbackKind::LayoutSwitch,
            show_osd: self.visual_enabled(),
        }
    }
}

fn capitalize_first_letter(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len() + 2);
    for up in first.to_uppercase() {
        out.push(up);
    }
    out.push_str(chars.as_str());
    out
}

/// Returns true if `token` ends a sentence (`.`, `!`, `?`), while skipping
/// abbreviations (`т.д.`, `т.п.`, `г.`, `др.`, `e.g.`, `dr.`), numbers (`1.`), ellipsis (`...`), and URLs!
fn should_capitalize_after_sentence_end(token: &str) -> bool {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.ends_with("..") {
        return false;
    }
    let Some(last) = trimmed.chars().next_back() else {
        return false;
    };
    if matches!(last, '!' | '?') {
        return trimmed.chars().any(|c| c.is_alphabetic());
    }
    if last != '.' {
        return false;
    }

    let stem = &trimmed[..trimmed.len() - 1];
    // Skip empty, multi-dot tokens (`т.д.`, `e.g.`, `github.com`, `www.ya.ru`), URLs, or digits (`1.`, `v2.`)
    if stem.is_empty()
        || stem.contains('.')
        || stem.contains('/')
        || stem.contains(':')
        || stem.chars().any(|c| c.is_ascii_digit())
    {
        return false;
    }

    // Must contain at least 2 letters (skips 1-letter initials/abbreviations like `т.`, `г.`, `д.`, `п.`, `с.`, `А.`)
    let alpha_len = stem.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_len < 2 {
        return false;
    }

    let low = stem.to_lowercase();
    !matches!(
        low.as_str(),
        "др" | "пр"
            | "ул"
            | "кв"
            | "обл"
            | "руб"
            | "тыс"
            | "млн"
            | "млрд"
            | "см"
            | "мм"
            | "км"
            | "кг"
            | "мин"
            | "сек"
            | "стр"
            | "рис"
            | "табл"
            | "им"
            | "тел"
            | "корп"
            | "гл"
            | "ст"
            | "mr"
            | "ms"
            | "mrs"
            | "dr"
            | "vs"
            | "jr"
            | "sr"
            | "no"
            | "fig"
            | "eq"
            | "etc"
            | "inc"
            | "ltd"
            | "prof"
            | "approx"
    )
}
