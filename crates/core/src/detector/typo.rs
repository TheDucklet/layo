//! Opt-in ultra-lightweight typo correction (Damerau-Levenshtein distance = 1).
//! OFF by default (0 bytes RAM / 0 CPU when disabled).
//! Zero heap allocations inside the vocabulary scan (< 0.15 ms over 15,000 words).
//! Weighted by real human typing biomechanics:
//!   Transposition (`начаьт->начать`) > Doubled key (`приввет->привет`) >
//!   Skipped key (`поробовал->попробовал`) >> Non-duplicate extra / substitution,
//! while protecting valid declensions (`программиста`) and slang (`дупер`).

use crate::detector::ngram::LangModel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Transposition,
    DuplicateExtra,
    MissingChar,
    NonDupExtra,
    Substitution,
}

/// Attempt to correct a single-edit typo (`Damerau-Levenshtein == 1`) in `word`
/// using `model`'s compact zero-copy vocab section.
/// Preserves initial capitalization (`Поробовал -> Попробовал`, `Начаьт -> Начать`).
pub fn suggest_typo_fix(word: &str, model: &LangModel<'_>) -> Option<String> {
    let mut orig_len = 0usize;
    for ch in word.chars() {
        if !ch.is_alphabetic() || orig_len >= 20 {
            return None;
        }
        orig_len += 1;
    }
    if !(4..=16).contains(&orig_len) {
        return None;
    }

    let lower = word.to_lowercase();
    let eval = model.evaluate_word(&lower);

    // Never touch a word that is already a verified short word (2..=6 chars)
    if eval.is_short_word_hit {
        return None;
    }

    let mut lower_chars = ['\0'; 20];
    let mut n = 0usize;
    for ch in lower.chars() {
        if n >= 20 {
            return None;
        }
        lower_chars[n] = ch;
        n += 1;
    }
    let lower_slice = &lower_chars[..n];
    let lower_bytes = lower.len();

    let mut best: Option<(&str, i16, EditKind, usize)> = None;
    let mut second_best_score: i16 = i16::MIN;

    let mut cand_chars = ['\0'; 20];
    for (cand, rank) in model.iter_vocab() {
        // Exact match in 15k vocab -> word is 100% valid, abort immediately!
        if cand.len() == lower_bytes && cand == lower {
            return None;
        }
        // Fast UTF-8 byte-length pre-filter (single Cyrillic/Latin edit changes bytes by at most 2)
        if cand.len().abs_diff(lower_bytes) > 2 {
            continue;
        }

        let mut m = 0usize;
        let mut overflow = false;
        for ch in cand.chars() {
            if m >= 20 {
                overflow = true;
                break;
            }
            cand_chars[m] = ch;
            m += 1;
        }
        if overflow || n.abs_diff(m) > 1 {
            continue;
        }

        let Some((kind, edit_pos)) = classify_damerau_dist_1(lower_slice, &cand_chars[..m]) else {
            continue;
        };

        // Biomechanical human-typing prior:
        let bias: i16 = match kind {
            EditKind::Transposition => 28,
            EditKind::DuplicateExtra => 22,
            EditKind::MissingChar => 16,
            EditKind::Substitution => 0,
            EditKind::NonDupExtra => -25,
        };
        let eff_score = (rank as i16) + bias;

        match best {
            None => best = Some((cand, eff_score, kind, edit_pos)),
            Some((_, best_s, _, _)) if eff_score > best_s => {
                second_best_score = best_s;
                best = Some((cand, eff_score, kind, edit_pos));
            }
            Some(_) => {
                if eff_score > second_best_score {
                    second_best_score = eff_score;
                }
            }
        }
    }

    let (winner, winner_score, kind, edit_pos) = best?;
    let max_len = n.max(winner.chars().count());

    if eval.unseen_trigrams > 0 {
        // Word contains impossible/unseen trigrams (`начаьт`, `првиет`, `спсаибо`)
        let min_score = match kind {
            EditKind::Transposition | EditKind::DuplicateExtra => 45,
            EditKind::MissingChar => 50,
            EditKind::Substitution | EditKind::NonDupExtra => 60,
        };
        if winner_score < min_score {
            return None;
        }
        if second_best_score > i16::MIN && (winner_score - second_best_score) < 14 {
            return None;
        }
    } else {
        // All trigrams happen to exist in the language (`поробовал`, `приввет`, or valid slang `дупер`):
        // 1. NEVER apply 1-char Substitution or NonDupExtra when all trigrams are plausible (protects `дупер`!).
        if matches!(kind, EditKind::Substitution | EditKind::NonDupExtra) {
            return None;
        }
        // 2. Require length >= 5 for transpositions/doubled keys, >= 6 for skipped keys
        let min_len = match kind {
            EditKind::MissingChar => 6,
            _ => 5,
        };
        if n < min_len {
            return None;
        }
        // 3. Inflection-ending guard: NEVER alter the last 2 chars via MissingChar/DuplicateExtra
        //    when trigrams are valid (protects valid case/gender declensions like `программиста`!).
        if kind != EditKind::Transposition && edit_pos + 2 >= max_len {
            return None;
        }
        if winner_score < 50 {
            return None;
        }
        if second_best_score > i16::MIN && (winner_score - second_best_score) < 18 {
            return None;
        }
    }

    Some(match_casing(word, winner))
}

/// Returns `Some((EditKind, edit_pos))` if `a` (typed) and `b` (dictionary) are at
/// Damerau-Levenshtein distance 1, or `None` otherwise.
fn classify_damerau_dist_1(a: &[char], b: &[char]) -> Option<(EditKind, usize)> {
    let n = a.len();
    let m = b.len();

    if n == m {
        let mut diffs = [0usize; 3];
        let mut d = 0usize;
        for i in 0..n {
            if a[i] != b[i] {
                if d == 2 {
                    return None;
                }
                diffs[d] = i;
                d += 1;
            }
        }
        match d {
            1 => Some((EditKind::Substitution, diffs[0])),
            2 => {
                let (i, j) = (diffs[0], diffs[1]);
                if j == i + 1 && a[i] == b[j] && a[j] == b[i] {
                    Some((EditKind::Transposition, i))
                } else {
                    None
                }
            }
            _ => None,
        }
    } else if n + 1 == m {
        // 1 missing char in typed `a` (`поробовал` -> `попробовал`)
        let (mut i, mut j, mut edit_pos) = (0, 0, None);
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if edit_pos.is_none() {
                edit_pos = Some(j);
                j += 1;
            } else {
                return None;
            }
        }
        Some((EditKind::MissingChar, edit_pos.unwrap_or(n)))
    } else if n == m + 1 {
        // 1 extra char in typed `a` (`приввет` -> `привет` vs `поробовал` -> `пробовал`)
        let (mut i, mut j, mut edit_pos) = (0, 0, None);
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if edit_pos.is_none() {
                edit_pos = Some(i);
                i += 1;
            } else {
                return None;
            }
        }
        let pos = edit_pos.unwrap_or(m);
        let is_dup = (pos > 0 && a[pos] == a[pos - 1]) || (pos + 1 < n && a[pos] == a[pos + 1]);
        let kind = if is_dup {
            EditKind::DuplicateExtra
        } else {
            EditKind::NonDupExtra
        };
        Some((kind, pos))
    } else {
        None
    }
}

/// Preserve original capitalization style (`AllCaps`, `TitleCase`, or `lowercase`).
pub fn match_casing(original: &str, replacement: &str) -> String {
    let mut orig_chars = original.chars();
    let Some(first) = orig_chars.next() else {
        return replacement.to_string();
    };
    if original.chars().all(|c| !c.is_alphabetic() || c.is_uppercase()) {
        return replacement.to_uppercase();
    }
    if first.is_uppercase() {
        let mut r = replacement.chars();
        if let Some(rf) = r.next() {
            let mut out = String::with_capacity(replacement.len());
            for up in rf.to_uppercase() {
                out.push(up);
            }
            out.push_str(r.as_str());
            return out;
        }
    }
    replacement.to_string()
}
