//! Multi-language wrong-layout detection pipeline.

pub mod filter;
pub mod hangul;
pub mod hyphen;
pub mod ime;
pub mod ngram;
pub mod typo;

use crate::buffer::KeyStroke;
use crate::keymap::{LayoutId, LayoutMap, LayoutTable, ScriptFamily};
use ngram::{LangModel, WordScore};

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
    let cur_eval = eval_in_layout(&cur_raw, cur_stripped, cur_map, models, cur_has_embedded_punct);

    // If the current word is already a confirmed short word in the current language (e.g. `тут`, `как`, `the`, `not`)
    // and has no embedded layout punctuation, NEVER switch it away!
    if cur_eval.is_short_word_hit && !cur_has_embedded_punct {
        return DetectionResult::KeepCurrent;
    }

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
                if is_ime_match && cur_eval.score < 6.0 {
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

        let alt_raw = if alt_map.script == ScriptFamily::Hangul {
            hangul::compose_jamo(&alt_raw_uncomposed)
        } else {
            alt_raw_uncomposed
        };

        let alt_full_all_alpha = !alt_raw.is_empty()
            && alt_raw
                .chars()
                .all(|c| c.is_alphabetic() || c == '-' || c == '\'');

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

        let cand_len = candidate_word.chars().count();
        if cand_len < 2 {
            continue;
        }

        let alt_eval = eval_candidate(&candidate_word, alt_map, models);

        // STRICT SHORT-WORD GATE (prevents false positives like `тут -> nen`!):
        // For short alphabetic words (2..=3 chars) without embedded layout punctuation:
        // NEVER switch unless the target candidate is an EXACT known short word in `L_alt`!
        if cand_len <= 3
            && !cur_has_embedded_punct
            && alt_map.script != ScriptFamily::Hangul
            && !alt_eval.is_short_word_hit
        {
            continue;
        }

        // Reject short/medium target candidates containing unseen/impossible trigrams
        // (unless current text had embedded punctuation like `k.,k.` / `f[r`)
        if !cur_has_embedded_punct
            && alt_map.script != ScriptFamily::Hangul
            && cand_len <= 6
            && !alt_eval.is_short_word_hit
            && alt_eval.unseen_trigrams > 0
        {
            continue;
        }

        let mut alt_score = alt_eval.score;

        // Huge signal: current text had ASCII punctuation glued inside letters, while alt layout
        // maps EVERY character cleanly to real alphabet letters (or hyphenated letters)!
        if cur_has_embedded_punct
            && candidate_word
                .chars()
                .all(|c| c.is_alphabetic() || c == '-')
        {
            alt_score += 36.0;
        }

        // Adaptive threshold: stricter for same-script pairs (e.g. EN <-> DE/FR)
        let base_margin = if cur_map.script == alt_map.script {
            24.0
        } else {
            15.0
        };
        let threshold = base_margin / sensitivity.clamp(0.5, 1.5);
        let diff = alt_score - cur_eval.score;

        let min_alt_floor = if alt_map.script == ScriptFamily::Hangul {
            10.0
        } else {
            6.0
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

fn eval_in_layout(
    raw: &str,
    stripped: &str,
    layout: &LayoutMap,
    models: &ModelRegistry<'_>,
    has_embedded_punct: bool,
) -> WordScore {
    if has_embedded_punct {
        return WordScore {
            score: -18.0,
            unseen_trigrams: 1,
            total_trigrams: 1,
            is_short_word_hit: false,
            char_len: raw.chars().count(),
        };
    }
    let word = if !stripped.is_empty() { stripped } else { raw };
    eval_candidate(word, layout, models)
}

fn eval_candidate(word: &str, layout: &LayoutMap, models: &ModelRegistry<'_>) -> WordScore {
    if layout.script == ScriptFamily::Hangul {
        let total = word.chars().count();
        let hangul_syllables = word
            .chars()
            .filter(|&c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
            .count();
        if total >= 2 && hangul_syllables == total {
            let base: f32 = 22.0;
            if let Some(m) = models.get(&layout.lang_code) {
                let mut ev = m.evaluate_word(word);
                ev.score = ev.score.max(base);
                ev.unseen_trigrams = 0;
                return ev;
            }
            return WordScore {
                score: base,
                unseen_trigrams: 0,
                total_trigrams: total,
                is_short_word_hit: true,
                char_len: total,
            };
        }
        return WordScore {
            score: -15.0,
            unseen_trigrams: 1,
            total_trigrams: 1,
            is_short_word_hit: false,
            char_len: total,
        };
    }

    if let Some(model) = models.get(&layout.lang_code) {
        model.evaluate_word(word)
    } else {
        WordScore {
            score: -5.0,
            unseen_trigrams: 1,
            total_trigrams: 1,
            is_short_word_hit: false,
            char_len: word.chars().count(),
        }
    }
}
