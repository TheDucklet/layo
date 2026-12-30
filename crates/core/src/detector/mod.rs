//! Multi-language wrong-layout detection pipeline.

pub mod filter;
pub mod hangul;
pub mod ime;
pub mod ngram;

use crate::buffer::KeyStroke;
use crate::keymap::{LayoutId, LayoutMap, LayoutTable, ScriptFamily};
use ngram::LangModel;

/// Result of analyzing a typed keystroke sequence across all installed OS layouts.
#[derive(Clone, Debug, PartialEq)]
pub enum DetectionResult {
    /// Text looks valid in the current layout (or uncertain) — do nothing.
    KeepCurrent,
    /// High-confidence wrong layout: replace text and switch OS layout to `target_layout`.
    SwitchLayout {
        target_layout: LayoutId,
        target_lang: String,
        target_badge: String,
        replacement: String,
        trailing_suffix: String,
        confidence: f32,
    },
    /// User typed valid Pinyin or Romaji syllables while in a non-IME layout;
    /// switch to the OS CJK IME and replay raw Latin keystrokes so the native candidate popup opens.
    ImeHandoff {
        target_layout: LayoutId,
        target_lang: String,
        target_badge: String,
        latin_keys: String,
    },
}

/// Collection of loaded `.lang` models (only for languages active on the system).
pub struct ModelRegistry<'a> {
    models: Vec<LangModel<'a>>,
}

impl<'a> Default for ModelRegistry<'a> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> ModelRegistry<'a> {
    pub fn new() -> Self {
        Self { models: Vec::new() }
    }

    pub fn register_bytes(&mut self, data: &'a [u8]) -> bool {
        if let Some(m) = LangModel::from_bytes(data) {
            self.models.push(m);
            true
        } else {
            false
        }
    }

    pub fn get(&self, lang_code: &str) -> Option<&LangModel<'a>> {
        self.models
            .iter()
            .find(|m| m.lang_str().eq_ignore_ascii_case(lang_code))
    }

    pub fn loaded_langs(&self) -> Vec<&str> {
        self.models.iter().map(|m| m.lang_str()).collect()
    }
}

/// Main detection entry point.
/// Evaluates `keys` typed under `current_layout` against every other installed layout in `table`.
/// `sensitivity` is in `0.5..=1.5` (1.0 = balanced default; higher = easier to switch).
pub fn detect_wrong_layout(
    keys: &[KeyStroke],
    current_layout: LayoutId,
    table: &LayoutTable,
    models: &ModelRegistry<'_>,
    sensitivity: f32,
) -> DetectionResult {
    if keys.len() < 2 {
        return DetectionResult::KeepCurrent;
    }
    let Some(cur_map) = table.by_id(current_layout) else {
        return DetectionResult::KeepCurrent;
    };

    let cur_raw = cur_map.map_sequence(keys);
    if cur_raw.is_empty() {
        return DetectionResult::KeepCurrent;
    }

    // Fast pre-filter on URLs, code identifiers, numbers, short acronyms (never bypassed!)
    let (cur_stripped, cur_suffix) = filter::strip_trailing_punctuation(&cur_raw);
    if filter::should_ignore_token(&cur_raw) {
        return DetectionResult::KeepCurrent;
    }
    if cur_stripped.chars().count() < 2 && !filter::has_embedded_layout_punctuation(&cur_raw) {
        return DetectionResult::KeepCurrent;
    }

    let cur_has_embedded_punct = filter::has_embedded_layout_punctuation(&cur_raw);

    // Score current layout (best of raw vs trailing-punct stripped)
    let cur_score = score_in_layout(&cur_raw, cur_stripped, cur_map, models, cur_has_embedded_punct);

    let mut best: Option<(f32, DetectionResult)> = None;

    for alt_map in &table.layouts {
        if alt_map.id == current_layout {
            continue;
        }

        // Special Case: CJK Pinyin / Romaji IME handoff
        if matches!(alt_map.script, ScriptFamily::CjkPinyin | ScriptFamily::CjkRomaji) {
            if let Some(en_map) = table.by_lang("en") {
                let latin = en_map.map_sequence(keys).to_ascii_lowercase();
                let is_ime_match = match alt_map.script {
                    ScriptFamily::CjkPinyin => ime::segment_pinyin(&latin).is_some(),
                    ScriptFamily::CjkRomaji => ime::segment_romaji(&latin).is_some(),
                    _ => false,
                };
                if is_ime_match && cur_score < 6.0 {
                    // Make sure it isn't a valid English word when typing in EN
                    let en_valid = models
                        .get("en")
                        .map(|m| m.has_short_word(&latin) || m.score_word(&latin) > 12.0)
                        .unwrap_or(false);
                    if !en_valid {
                        let margin = 16.0;
                        if best.as_ref().map(|(s, _)| margin > *s).unwrap_or(true) {
                            best = Some((
                                margin,
                                DetectionResult::ImeHandoff {
                                    target_layout: alt_map.id,
                                    target_lang: alt_map.lang_code.clone(),
                                    target_badge: alt_map.badge.clone(),
                                    latin_keys: latin,
                                },
                            ));
                        }
                    }
                }
            }
            continue;
        }

        let alt_raw_uncomposed = alt_map.map_sequence(keys);
        if alt_raw_uncomposed.is_empty() || alt_raw_uncomposed == cur_raw {
            continue;
        }

        // Compose Hangul syllables for Korean 2-bulsik
        let alt_raw = if alt_map.script == ScriptFamily::Hangul {
            hangul::compose_jamo(&alt_raw_uncomposed)
        } else {
            alt_raw_uncomposed
        };

        // Evaluate both full raw mapping (handles `l.,k.` -> `люблю`, `d[jl` -> `вход`, `f;r` -> `für`)
        // AND prefix-without-trailing-punct (handles `ghbdtn!` -> `привет` + `!`)
        let alt_full_all_alpha = !alt_raw.is_empty() && alt_raw.chars().all(|c| c.is_alphabetic() || c == '-' || c == '\'');

        let (candidate_word, trailing_suffix) = if alt_full_all_alpha {
            (alt_raw.clone(), String::new())
        } else if !cur_suffix.is_empty() && keys.len() > cur_suffix.chars().count() {
            let prefix_len = keys.len() - cur_suffix.chars().count();
            let prefix_raw = alt_map.map_sequence(&keys[..prefix_len]);
            let prefix_composed = if alt_map.script == ScriptFamily::Hangul {
                hangul::compose_jamo(&prefix_raw)
            } else {
                prefix_raw
            };
            (prefix_composed, cur_suffix.to_string())
        } else {
            (alt_raw.clone(), String::new())
        };

        if candidate_word.chars().count() < 2 {
            continue;
        }

        // Score alternative layout
        let mut alt_score = score_candidate(&candidate_word, alt_map, models);

        // Huge signal: current text had ASCII punctuation glued inside letters, while alt layout
        // maps EVERY character cleanly to real alphabet letters!
        if cur_has_embedded_punct && candidate_word.chars().all(|c| c.is_alphabetic()) {
            alt_score += 36.0;
        }

        // Adaptive threshold: stricter for same-script pairs (e.g. EN <-> DE/FR) to avoid ping-pong
        let base_margin = if cur_map.script == alt_map.script {
            24.0
        } else {
            14.0
        };
        let threshold = base_margin / sensitivity.clamp(0.5, 1.5);
        let diff = alt_score - cur_score;

        // Alt candidate itself must look genuinely valid in target language
        let min_alt_floor = if alt_map.script == ScriptFamily::Hangul {
            10.0
        } else {
            4.0
        };

        if diff > threshold && alt_score >= min_alt_floor {
            if best.as_ref().map(|(s, _)| diff > *s).unwrap_or(true) {
                best = Some((
                    diff,
                    DetectionResult::SwitchLayout {
                        target_layout: alt_map.id,
                        target_lang: alt_map.lang_code.clone(),
                        target_badge: alt_map.badge.clone(),
                        replacement: candidate_word,
                        trailing_suffix,
                        confidence: diff,
                    },
                ));
            }
        }
    }

    best.map(|(_, r)| r).unwrap_or(DetectionResult::KeepCurrent)
}

fn score_in_layout(
    raw: &str,
    stripped: &str,
    layout: &LayoutMap,
    models: &ModelRegistry<'_>,
    has_embedded_punct: bool,
) -> f32 {
    if has_embedded_punct {
        // Embedded punctuation inside a word is almost never valid prose in the current layout
        return -18.0;
    }
    let word = if !stripped.is_empty() { stripped } else { raw };
    score_candidate(word, layout, models)
}

fn score_candidate(word: &str, layout: &LayoutMap, models: &ModelRegistry<'_>) -> f32 {
    // Special structural scoring for Korean Hangul:
    // If all characters cleanly composed into valid Hangul syllables (0xAC00..=0xD7A3),
    // that's already a very strong structural signal, boosted further if `.lang` model exists.
    if layout.script == ScriptFamily::Hangul {
        let total = word.chars().count();
        let hangul_syllables = word
            .chars()
            .filter(|&c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
            .count();
        if total >= 2 && hangul_syllables == total {
            let base: f32 = 22.0;
            if let Some(m) = models.get(&layout.lang_code) {
                return base.max(m.score_word(word));
            }
            return base;
        }
        return -15.0;
    }

    if let Some(model) = models.get(&layout.lang_code) {
        model.score_word(word)
    } else {
        // Fallback if no `.lang` pack is loaded for this installed layout
        -5.0
    }
}
