//! Core platform-independent state machine for Layo v0.3.
//! Handles:
//! - Wrong-layout detection across installed OS layouts
//! - Mid-word / suffix edit protection (arrows, Backspace into prev word, mouse click into word!)
//! - Retroactive 1-letter / short-word merge (`z ghbdtn` -> `я привет`, `f rfr` -> `а как`)
//! - Punctuation-as-delimiter (`ghbdtn!` -> `привет!`, `(ghbdtn)` -> `(привет)`)
//! - Hardware-verified accidental CapsLock fix (`пРИВЕТ` -> `Привет`, 100% immune to `iPHONE`!)
//! - WASD / key-hold repeat guard (3+ identical consecutive keys clears buffer)
//! - Opt-in typo correction (`првиет` -> `привет`) and mandatory auto-hyphen (`где то` -> `где-то`)
//! - Atomic Undo (`Ctrl+Z` / `Cmd+Z` / `Esc`) with local auto-learning & zero-disk session stats

use crate::buffer::{KeyBuffer, KeyStroke};
use crate::config::Config;
use crate::detector::{detect_wrong_layout, hyphen, typo, DetectionResult, ModelRegistry};
use crate::keymap::{LayoutId, LayoutTable};
use crate::rules::{RuleStore, SwitchMode, UndoRecord};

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
    buffer: KeyBuffer,
    pending_prev_word: Option<PrevWord>,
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
            buffer: KeyBuffer::new(),
            pending_prev_word: None,
            suppress_until_delimiter: false,
            cursor_may_be_mid_word: false,
            last_scancode: 0,
            repeat_streak: 0,
            last_word_keys: Vec::new(),
            last_word_layout: None,
            last_undo: None,
        }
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

    pub fn process_event(&mut self, event: InputEvent) -> EngineAction {
        match event {
            InputEvent::ResetContext => {
                self.buffer.clear();
                self.pending_prev_word = None;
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
                self.suppress_until_delimiter = true;
                self.cursor_may_be_mid_word = true;
                self.repeat_streak = 0;
                EngineAction::None
            }

            InputEvent::MouseClicked => {
                // User clicked somewhere -> could be an empty chat box OR the end of an existing word!
                self.buffer.clear();
                self.pending_prev_word = None;
                self.suppress_until_delimiter = false;
                self.cursor_may_be_mid_word = true;
                self.repeat_streak = 0;
                EngineAction::None
            }

            InputEvent::Backspace => {
                self.repeat_streak = 0;
                if self.buffer.pop().is_none() {
                    // User backspaced past the start of the current word (back into the previous word!)
                    // Never auto-switch whatever ending they type next until Space/Enter!
                    self.pending_prev_word = None;
                    self.suppress_until_delimiter = true;
                    self.cursor_may_be_mid_word = true;
                }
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
                timestamp_ms,
            } => {
                if !self.config.enabled
                    || (self.config.pause_in_passwords && is_password)
                    || (self.config.pause_in_games && is_fullscreen_game)
                {
                    self.buffer.clear();
                    self.pending_prev_word = None;
                    return EngineAction::None;
                }

                let mode = self.rules.effective_mode(&process_name, self.config.mode);
                if mode == SwitchMode::Disabled {
                    self.buffer.clear();
                    self.pending_prev_word = None;
                    return EngineAction::None;
                }

                // WASD / held-key repeat protection: 3+ identical WASD/letter repeats -> game hold, ignore!
                // Never wipe on ellipsis `...` (scancode 0x34/0x35) so `ghbdtn...` -> `привет...` works!
                let is_ellipsis_key = matches!(key.scancode, 0x34 | 0x35) && !key.shift;
                if !is_ellipsis_key && key.scancode == self.last_scancode {
                    self.repeat_streak = self.repeat_streak.saturating_add(1);
                    if self.repeat_streak >= 3 {
                        self.buffer.clear();
                        self.pending_prev_word = None;
                        self.suppress_until_delimiter = true;
                        return EngineAction::None;
                    }
                } else {
                    self.last_scancode = key.scancode;
                    self.repeat_streak = 1;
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

                if k.produced_len == 0 {
                    k.produced_len = cur_out.encode_utf16().count().max(1) as u8;
                }

                // Sentence-ending & layout-shifted trailing punctuation that is NOT a letter in ANY layout.
                // Handles BOTH `cjukfcty&` (RU Shift+7 -> `?`) AND `cjukfcty?` (EN Shift+/ -> `?`),
                // plus `ghbdtn/` (RU `/` -> `.`), `ghbdtn^` (`:`), `ghbdtn$` (`;`), `ghbdtn!`, `(ghbdtn)`.
                let is_trailing_slash = cur_out == "/" && !self.buffer.is_empty() && {
                    let cur_buf = cur_map
                        .map(|l| l.map_sequence(self.buffer.as_slice()))
                        .unwrap_or_default();
                    !cur_buf.contains(':') && !cur_buf.contains('/')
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
            return EngineAction::None;
        }

        let keys: Vec<KeyStroke> = self.buffer.as_slice().to_vec();
        let bs_count = self.buffer.total_backspace_count();
        self.buffer.clear();

        self.last_word_keys = keys.clone();
        self.last_word_layout = Some(current_layout);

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
            return EngineAction::None;
        }

        let Some(cur_map) = self.layouts.by_id(current_layout).cloned() else {
            self.pending_prev_word = None;
            return EngineAction::None;
        };
        let orig_text = cur_map.map_sequence(&keys);
        let from_badge = cur_map.badge.clone();
        let prev_word = self.pending_prev_word.take();

        if self.rules.is_ignored(&orig_text) {
            if ch == ' ' {
                self.pending_prev_word = Some(PrevWord {
                    keys,
                    text_in_cur: orig_text,
                    bs_len: bs_count,
                    layout_id: current_layout,
                });
            }
            return EngineAction::None;
        }

        // Mid-word click suffix guard: if user just clicked somewhere with the mouse,
        // NEVER switch short tails (<= 4 chars like `ин`, `ая`, `ов`, `ть`, `мма`, `ing`, `ed`)
        // or fragments whose inner/ending trigrams are valid in the current language (`ость`, `tion`)!
        let skip_layout_switch_for_suffix = if may_be_mid_word {
            let char_len = orig_text.chars().count();
            if char_len <= 4 {
                true
            } else {
                self.models
                    .get(&cur_map.lang_code)
                    .map(|m| m.looks_like_valid_suffix(&orig_text))
                    .unwrap_or(false)
            }
        } else {
            false
        };

        // 1. Primary check: Wrong keyboard layout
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
                        return EngineAction::SwitchOnly {
                            target_layout,
                            from_badge,
                            to_badge: target_badge,
                            show_osd: self.config.show_osd,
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

                    // Retroactive 1-letter / short-word merge (`z ghbdtn` -> `я привет`)
                    if let Some(pw) = prev_word {
                        if pw.layout_id == current_layout && pw.keys.len() <= 2 {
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
                                        } else if cc == 2 {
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
                                }
                            }
                        }
                    }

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
                        timestamp_ms,
                    });

                    return EngineAction::AutoReplace {
                        target_layout,
                        backspace_count: total_bs,
                        replacement: full_replacement,
                        delimiter: Some(final_delim),
                        from_badge,
                        to_badge: target_badge,
                        show_osd: self.config.show_osd,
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
                            show_osd: self.config.show_osd,
                        };
                    }
                    self.fixed_count = self.fixed_count.saturating_add(1);
                    return EngineAction::ImeReplay {
                        target_layout,
                        backspace_count: bs_count,
                        latin_keys,
                        from_badge,
                        to_badge: target_badge,
                        show_osd: self.config.show_osd,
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
                let mut chars = lower.chars();
                let fixed = if let Some(first) = chars.next() {
                    let mut s = String::with_capacity(lower.len());
                    for up in first.to_uppercase() {
                        s.push(up);
                    }
                    s.push_str(chars.as_str());
                    s
                } else {
                    lower
                };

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
                    timestamp_ms,
                });

                return EngineAction::FixCapsLock {
                    backspace_count: bs_count,
                    replacement: fixed,
                    delimiter: Some(ch),
                    badge: from_badge,
                    show_osd: self.config.show_osd,
                };
            }
        }

        // 3. Opt-in Smart Mandatory Auto-Hyphen:
        //    3a. Single merged missing-hyphen words (`чтото` -> `что-то`, `всетаки` -> `все-таки`, `помоему` -> `по-моему`)
        //    3b. Two-word mandatory hyphen pairs (`что то` -> `что-то`, `где то` -> `где-то`, `из за` -> `из-за`)
        if self.config.auto_hyphen && mode == SwitchMode::AutoFix {
            if let Some(joined) =
                hyphen::check_single_word_missing_hyphen(&cur_map.lang_code, &orig_text)
            {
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
                    timestamp_ms,
                });
                if ch == ' ' {
                    self.pending_prev_word = Some(PrevWord {
                        keys,
                        text_in_cur: joined.clone(),
                        bs_len: joined.encode_utf16().count(),
                        layout_id: current_layout,
                    });
                }
                return EngineAction::AutoReplace {
                    target_layout: current_layout,
                    backspace_count: bs_count,
                    replacement: joined,
                    delimiter: Some(ch),
                    from_badge: from_badge.clone(),
                    to_badge: from_badge,
                    show_osd: false,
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
                                timestamp_ms,
                            });
                            return EngineAction::AutoReplace {
                                target_layout: current_layout,
                                backspace_count: total_bs,
                                replacement: joined,
                                delimiter: Some(ch),
                                from_badge: from_badge.clone(),
                                to_badge: from_badge,
                                show_osd: false,
                            };
                        }
                    }
                }
            }
        }

        // 4. Opt-in Typo Auto-Fix (`поробовал` -> `попробовал`, `начаьт` -> `начать`, `првиет` -> `привет`)
        //    Works even on the first word after clicking into an empty input box (only guards <= 4 char clicked tails!).
        let allow_typo_after_click = !may_be_mid_word || orig_text.chars().count() >= 5;
        if self.config.typo_fix && mode == SwitchMode::AutoFix && allow_typo_after_click {
            if let Some(model) = self.models.get(&cur_map.lang_code) {
                if let Some(fixed) = typo::suggest_typo_fix(&orig_text, model) {
                    if fixed != orig_text {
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
                            timestamp_ms,
                        });
                        if ch == ' ' {
                            self.pending_prev_word = Some(PrevWord {
                                keys,
                                text_in_cur: fixed.clone(),
                                bs_len: fixed.encode_utf16().count(),
                                layout_id: current_layout,
                            });
                        }
                        return EngineAction::AutoReplace {
                            target_layout: current_layout,
                            backspace_count: bs_count,
                            replacement: fixed,
                            delimiter: Some(ch),
                            from_badge: from_badge.clone(),
                            to_badge: from_badge,
                            show_osd: false,
                        };
                    }
                }
            }
        }

        // Always record completed word before Space so `что то` -> `что-то` and `z ghbdtn` -> `я привет`
        // work seamlessly even on the very first phrase after clicking into a chat/editor box!
        if ch == ' ' {
            self.pending_prev_word = Some(PrevWord {
                keys,
                text_in_cur: orig_text,
                bs_len: bs_count,
                layout_id: current_layout,
            });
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
        self.fixed_count = self.fixed_count.saturating_sub(1);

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
        let replacement = if target_map.script == crate::keymap::ScriptFamily::Hangul {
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
