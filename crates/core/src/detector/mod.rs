//! Multi-language wrong-layout detection pipeline.

pub mod filter;
pub mod hangul;
pub mod hyphen;
pub mod ime;
pub mod ngram;
pub mod typo;
pub mod yo;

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

    // 0. Wrong-layout URL / domain detector BEFORE `should_ignore_token`:
    //    Catches `ццц.нфтвуч.кг`, `цццюнфтвучюкг` -> `www.yandex.ru`, `нфтвуч.кг` -> `yandex.ru`,
    //    `пщщпду.сщь` -> `google.com`, `пшеруи.сщь` -> `github.com`, `реезы://пшеруи.сщь` -> `https://github.com`,
    //    while leaving valid Latin URLs (`www.yandex.ru`, `https://github.com`) 100% untouched!
    if let Some(url_hit) = detect_wrong_layout_url(keys, cur_map, &cur_raw, table, models) {
        return url_hit;
    }

    // Fast pre-filter on URLs, code identifiers, numbers, short acronyms (never bypassed!)
    if filter::should_ignore_token(&cur_raw) {
        return DetectionResult::KeepCurrent;
    }

    // Protect valid English/French/Ukrainian contractions (`don't`, `it's`, `I'm`, `c'est`, `l'homme`, `ім'я`)!
    let (lead_q, unquoted, trail_q) = filter::strip_surrounding_quotes(&cur_raw);
    if filter::is_valid_apostrophe_contraction(unquoted) {
        return DetectionResult::KeepCurrent;
    }

    // Protect quoted valid words (`"hello"`, `'hello'`, `"привет"`, AND unmatched opening `"hello`
    // at the start of a multi-word quote like `"hello world"`!).
    if !lead_q.is_empty() || !trail_q.is_empty() {
        let (unq_body, _) = filter::strip_trailing_punctuation(unquoted);
        if unq_body.chars().count() >= 2 {
            let unq_eval = eval_candidate(unq_body, cur_map, models);
            if unq_eval.is_short_word_hit || (unq_eval.unseen_trigrams == 0 && unq_eval.score > 10.0) {
                return DetectionResult::KeepCurrent;
            }
        }
    } else if let Some(after_quote) = cur_raw.strip_prefix('"') {
        let (q_body, _) = filter::strip_trailing_prose_punctuation(after_quote);
        if q_body.chars().count() >= 2 {
            let q_eval = eval_candidate(q_body, cur_map, models);
            if q_eval.is_short_word_hit || (q_eval.unseen_trigrams == 0 && q_eval.score > 10.0) {
                return DetectionResult::KeepCurrent;
            }
        }
    }

    let (cur_stripped, cur_suffix) = filter::strip_trailing_punctuation(&cur_raw);
    let cur_has_embedded_punct = filter::has_embedded_layout_punctuation(&cur_raw);
    let cur_eval = eval_in_layout(&cur_raw, cur_stripped, cur_map, models, cur_has_embedded_punct);

    // Multi-char prose suffix (e.g. `пишешь...`, `ок...`, `привет!!`, `что?!`, `сказал."`)
    // can NEVER be a single Russian letter key (`ю`/`б`/`ж`), so protect valid current-language words immediately!
    let cur_has_multi_prose_suffix = cur_suffix.chars().count() >= 2
        && !cur_has_embedded_punct
        && filter::strip_trailing_prose_punctuation(&cur_raw).1.chars().count() >= 2;
    if cur_has_multi_prose_suffix
        && (cur_eval.is_short_word_hit || (cur_eval.unseen_trigrams == 0 && cur_eval.score >= 8.0))
    {
        return DetectionResult::KeepCurrent;
    }

    // If the current word is already a confirmed short word in the current language (e.g. `тут`, `как`, `the`, `not`)
    // and has no embedded layout punctuation, NEVER switch it away — UNLESS a trailing punctuation mark
    // (like `ve;` -> `муж`, `lf.` -> `даю`, `le,` -> `дуб`) maps to a real letter in another layout!
    let cur_has_trailing_punct_key = !cur_suffix.is_empty();
    if cur_eval.is_short_word_hit && !cur_has_embedded_punct && !cur_has_trailing_punct_key {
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

        // Dual evaluation when trailing punctuation is present (e.g. `.` `,` `;` `:` `...`):
        // Compare Option A (full key sequence as a word: `vty.`->`меню`, `rke,`->`клуб`, `j,`->`об`, `e;`->`уж`)
        // against Option B (strip trailing punct and keep it: `ghbdtn.`->`привет.`, `cjukfcty.`->`согласен.`, `ghbdtn...`->`привет...`)!
        let full_eval = eval_candidate(&alt_raw, alt_map, models);
        let full_is_alpha = !alt_raw.is_empty()
            && alt_raw
                .chars()
                .all(|c| c.is_alphabetic() || c == '-' || c == '\'');

        let (candidate_word, trailing_suffix, alt_eval, used_full_with_trailing_punct) =
            if !cur_suffix.is_empty() && keys.len() > cur_suffix.chars().count() {
                let suffix_chars = cur_suffix.chars().count();
                let prefix_len = keys.len() - suffix_chars;
                let prefix_raw = alt_map.map_sequence(&keys[..prefix_len]);
                let prefix_composed = if alt_map.script == ScriptFamily::Hangul {
                    hangul::compose_jamo(&prefix_raw)
                } else {
                    prefix_raw
                };
                let stripped_eval = eval_candidate(&prefix_composed, alt_map, models);

                // Prefer Option A (full word like `понимаю`, `помощью`, `большую`, `ночью`, `чтоб`, `меню`, `клуб`, `об`, `уж`)
                // vs Option B (`привет.`, `согласен.`, `привет...`) using exact dictionary membership first!
                let alt_model = models.get(&alt_map.lang_code);
                let full_in_dict = full_is_alpha
                    && (full_eval.is_short_word_hit
                        || alt_model
                            .map(|m| m.has_vocab_word(&alt_raw.to_lowercase()))
                            .unwrap_or(false));
                let stripped_in_dict = prefix_composed.chars().count() >= 2
                    && (stripped_eval.is_short_word_hit
                        || alt_model
                            .map(|m| m.has_vocab_word(&prefix_composed.to_lowercase()))
                            .unwrap_or(false));

                let full_is_clean = full_is_alpha
                    && (full_in_dict
                        || (!stripped_in_dict
                            && full_eval.unseen_trigrams == 0
                            && full_eval.score >= 12.0));
                let stripped_is_valid_len = prefix_composed.chars().count() >= 2;
                let prefer_full = full_is_clean || !stripped_is_valid_len;

                if prefer_full {
                    (alt_raw.clone(), String::new(), full_eval, true)
                } else if stripped_is_valid_len {
                    (prefix_composed, cur_suffix.to_string(), stripped_eval, false)
                } else {
                    (alt_raw.clone(), String::new(), full_eval, full_is_alpha)
                }
            } else {
                (alt_raw.clone(), String::new(), full_eval, false)
            };

        let cand_len = candidate_word.chars().count();
        if cand_len < 2 {
            continue;
        }

        // If current word was a valid short word + trailing punct (like `hello.` or `cat,`),
        // ONLY allow switching if Option A turned the trailing punct into a confirmed short word
        // AND the current word with punct wasn't ordinary prose (e.g. `hello.` must stay `hello.`!)
        if cur_eval.is_short_word_hit && !cur_has_embedded_punct {
            if !used_full_with_trailing_punct || !alt_eval.is_short_word_hit {
                continue;
            }
            // Extra safety: if current word is a common >= 3 char word (`cat,`, `dog.`), never switch!
            if cur_stripped.chars().count() >= 3 {
                continue;
            }
        }

        // STRICT SHORT-WORD GATE (prevents false positives like `тут -> nen`!):
        // For short alphabetic words (2..=3 chars) without embedded layout punctuation:
        // NEVER switch unless the target candidate is an EXACT known short word in `L_alt`!
        if cand_len <= 3
            && !cur_has_embedded_punct
            && !used_full_with_trailing_punct
            && alt_map.script != ScriptFamily::Hangul
            && !alt_eval.is_short_word_hit
        {
            continue;
        }

        // Reject target gibberish with unseen trigrams!
        // Crucial anti-false-positive guard: NEVER let embedded-punctuation boosts turn unseen-trigram
        // gibberish (like `don't` -> `вщтэе` or `"hello"` -> `ЭруддщЭ`) into a switch,
        // while still allowing genuine rare-trigram umlaut/RTL words (`cur_has_embedded_punct` + score >= 4.0)!
        let cand_is_fluent = alt_eval.is_short_word_hit
            || alt_eval.unseen_trigrams == 0
            || (cur_has_embedded_punct
                && alt_eval.score >= 4.0
                && alt_eval.unseen_trigrams <= 1
                && alt_eval.total_trigrams >= 3)
            || (alt_eval.total_trigrams >= 6
                && alt_eval.unseen_trigrams * 4 <= alt_eval.total_trigrams
                && alt_eval.score >= 8.0);
        if alt_map.script != ScriptFamily::Hangul && !cand_is_fluent {
            continue;
        }

        let mut alt_score = alt_eval.score;

        // Strong signal: current text had ASCII punctuation glued inside letters, AND target candidate
        // is a REAL fluent word in `L_alt` (guaranteed by `cand_is_fluent` above!).
        if (cur_has_embedded_punct || used_full_with_trailing_punct)
            && candidate_word
                .chars()
                .all(|c| c.is_alphabetic() || c == '-')
        {
            alt_score += if cur_has_embedded_punct { 32.0 } else { 14.0 };
        }

        // Fluent-target boost for longer words (5+ chars) when current layout has >= 2 impossible trigrams
        // while target layout has 0 unseen trigrams (fixes `htitybt`->`решение`, `ctreyle`->`секунду`, etc.)
        if cur_eval.unseen_trigrams >= 2 && alt_eval.unseen_trigrams == 0 && cand_len >= 5 {
            alt_score += 7.0;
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
            unseen_trigrams: 2,
            total_trigrams: 2,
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

/// Known real-world top-level domains for detecting wrong-layout URLs/domains
/// (e.g. `ццц.нфтвуч.кг` / `цццюнфтвучюкг` -> `www.yandex.ru`, `пщщпду.сщь` -> `google.com`).
const KNOWN_URL_TLDS: &[&str] = &[
    "ru", "com", "org", "net", "io", "dev", "me", "su", "ua", "by", "kz", "gg", "tv", "ai",
    "app", "xyz", "co", "info", "edu", "gov", "pro", "biz", "uk", "de", "fr", "es", "it", "nl",
    "pl", "cz", "jp", "kr", "cn", "online", "site", "store", "tech", "cloud", "club", "top",
    "live", "space", "news", "shop", "work", "cc", "to", "ly", "be", "ch", "ca", "au", "in",
    "br", "eu", "fm", "am", "im", "sh", "rs", "so", "vc",
];

fn detect_wrong_layout_url(
    keys: &[KeyStroke],
    cur_map: &LayoutMap,
    cur_raw: &str,
    table: &LayoutTable,
    models: &ModelRegistry<'_>,
) -> Option<DetectionResult> {
    // Only trigger when typing in a non-Latin layout AND the buffer has at least one non-ASCII letter
    // (guarantees valid Latin URLs like `www.yandex.ru` or `127.0.0.1` are NEVER touched!).
    if cur_map.script == ScriptFamily::Latin
        || keys.len() < 4
        || !cur_raw.chars().any(|c| c.is_alphabetic() && !c.is_ascii())
    {
        return None;
    }

    let lat_map = table
        .by_lang("en")
        .or_else(|| {
            table
                .layouts
                .iter()
                .find(|l| l.script == ScriptFamily::Latin)
        })?;

    let mut latin = String::with_capacity(keys.len() + 2);
    for &k in keys {
        let cur_ch = cur_map.map_key(k);
        let lat_ch = lat_map.map_key(k);
        if cur_ch == "." {
            latin.push('.');
        } else if cur_ch == ":" {
            latin.push(':');
        } else if cur_ch == "/" {
            latin.push('/');
        } else if lat_ch == "." {
            latin.push('.');
        } else if !lat_ch.is_empty() {
            latin.push_str(lat_ch);
        } else if !cur_ch.is_empty() {
            latin.push_str(cur_ch);
        }
    }

    // Normalize wrong-layout protocol slashes typed via RU `.` (`0x35` -> `.` in RU, `/` in EN):
    // e.g. `реезыЖ..пшеруиюсщь` -> `https:..github.com` -> `https://github.com`!
    let lower_init = latin.to_ascii_lowercase();
    for proto in ["https", "http", "ftp"] {
        let bad = format!("{}:..", proto);
        if lower_init.starts_with(&bad) {
            latin = format!("{}://{}", &latin[..proto.len()], &latin[bad.len()..]);
            break;
        }
    }

    // Split optional trailing sentence punctuation (`,`, `;`, `!`, `?`, `)`)
    let trimmed_end = latin.trim_end_matches(|c: char| matches!(c, ',' | ';' | '!' | '?' | ')'));
    let trailing_suffix = latin[trimmed_end.len()..].to_string();
    let candidate = trimmed_end;
    let low = candidate.to_ascii_lowercase();

    if !is_valid_latin_url_or_domain(&low) {
        return None;
    }

    // Extra anti-false-positive guards:
    // 1. If raw input had NO literal `.`, `:`, or `/` (dots came from a letter key like RU `ю`), never break valid native words.
    // 2. If raw input had a single `.` between two valid native words (missing space after period, e.g. `привет.ем`), never turn it into a URL!
    let cur_has_url_punct = cur_raw.contains('.') || cur_raw.contains(':') || cur_raw.contains('/');
    if !cur_has_url_punct {
        let cur_eval = eval_candidate(cur_raw, cur_map, models);
        if cur_eval.is_short_word_hit || (cur_eval.unseen_trigrams == 0 && cur_eval.score > 8.0) {
            return None;
        }
    } else if !cur_raw.contains(':') && !cur_raw.contains('/') {
        let parts: Vec<&str> = cur_raw.split('.').collect();
        if parts.len() == 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            if let Some(m) = models.get(&cur_map.lang_code) {
                let p0 = parts[0].to_lowercase();
                let p1 = parts[1].to_lowercase();
                let p0_valid = m.has_dict_word(&p0) && p0.chars().count() >= 4;
                let p1_valid = m.has_short_word(&p1) || m.evaluate_word(&p1).unseen_trigrams == 0;
                if p0_valid && p1_valid {
                    return None;
                }
            }
        }
    }

    Some(DetectionResult::SwitchLayout {
        target_layout: lat_map.id,
        target_lang: lat_map.lang_code.clone(),
        target_badge: lat_map.badge.clone(),
        replacement: candidate.to_string(),
        trailing_suffix,
        confidence: 50.0,
    })
}

fn is_valid_latin_url_or_domain(low: &str) -> bool {
    // 1. Explicit protocol prefix (`http://...`, `https://...`, `ftp://...`)
    for prefix in ["https://", "http://", "ftp://"] {
        if let Some(rest) = low.strip_prefix(prefix) {
            let host = rest.split('/').next().unwrap_or("");
            return host.len() >= 3
                && host.contains('.')
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b':');
        }
    }

    // 2. `www.<host>` (e.g. `www.yandex.ru`, `www.ya.ru`, `www.google.com/search`)
    if let Some(rest) = low.strip_prefix("www.") {
        let host = rest.split('/').next().unwrap_or("");
        return host.len() >= 2
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..");
    }

    // 3. Bare domain (`yandex.ru`, `google.com`, `github.com/TheDucklet/layo`, `t.me/channel`)
    let (host, path) = match low.split_once('/') {
        Some((h, p)) => (h, Some(p)),
        None => (low, None),
    };
    if let Some(p) = path {
        if !p.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b'%' | b'+' | b'=')
        }) {
            return false;
        }
    }

    let Some((before_tld, tld)) = host.rsplit_once('.') else {
        return false;
    };
    if before_tld.is_empty() || before_tld.starts_with('.') || before_tld.ends_with('.') {
        return false;
    }
    if before_tld.contains("..") {
        return false;
    }
    // Check host labels are strictly valid ASCII hostname chars
    if !before_tld
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return false;
    }
    // Require at least 2 chars before TLD unless it's a famous 1-char domain like `t.me` / `x.com` / `g.co`
    let is_single_char_famous = before_tld.len() == 1
        && matches!((before_tld, tld), ("t", "me") | ("x", "com") | ("g", "co") | ("ya", "ru"));
    if before_tld.len() < 2 && !is_single_char_famous {
        return false;
    }
    if before_tld.starts_with('-') || before_tld.ends_with('-') {
        return false;
    }

    KNOWN_URL_TLDS.contains(&tld)
}
