//! Opt-in ultra-lightweight typo correction (Damerau-Levenshtein distance = 1).
//! OFF by default (0 bytes RAM / 0 CPU when disabled).
//! Fixes obvious fast-typing slips like `првиет -> привет`, `спсаибо -> спасибо`,
//! `приввет -> привет`, `helo -> hello`, `teh -> the` ONLY when there is a single
//! unambiguous high-frequency winner.

use crate::detector::ngram::LangModel;

/// Attempt to correct a single-edit typo (`Damerau-Levenshtein == 1`) in `word`
/// using `model`'s compact zero-copy vocab section.
/// Preserves initial capitalization (`Првиет -> Привет`).
pub fn suggest_typo_fix(word: &str, model: &LangModel<'_>) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < 4 || chars.len() > 16 {
        return None;
    }
    if !chars.iter().all(|c| c.is_alphabetic()) {
        return None;
    }

    let lower = word.to_lowercase();

    // Never touch a word that is already a known short word or high-scoring valid word
    let eval = model.evaluate_word(&lower);
    if eval.is_short_word_hit || (eval.unseen_trigrams == 0 && eval.score > 16.0) {
        return None;
    }

    let lower_chars: Vec<char> = lower.chars().collect();
    let n = lower_chars.len();

    let mut best: Option<(&str, u8, bool)> = None; // (candidate, rank, is_transposition)
    let mut second_best_rank: u8 = 0;

    for (cand, rank) in model.iter_vocab() {
        // Exact match in vocab -> word is completely valid, abort immediately!
        if cand == lower {
            return None;
        }
        let cand_chars: Vec<char> = cand.chars().collect();
        let m = cand_chars.len();
        if n.abs_diff(m) > 1 {
            continue;
        }

        let Some(is_transp) = is_damerau_dist_1(&lower_chars, &cand_chars) else {
            continue;
        };

        // Boost adjacent transposition slightly (e.g. `првиет -> привет` is the #1 most certain slip)
        let eff_rank = if is_transp {
            rank.saturating_add(18)
        } else {
            rank
        };

        match best {
            None => best = Some((cand, eff_rank, is_transp)),
            Some((_, best_r, _)) if eff_rank > best_r => {
                second_best_rank = best_r;
                best = Some((cand, eff_rank, is_transp));
            }
            Some(_) => {
                if eff_rank > second_best_rank {
                    second_best_rank = eff_rank;
                }
            }
        }
    }

    let (winner, winner_rank, is_transp) = best?;

    // Strict anti-false-positive gate:
    // Must be high-frequency AND clearly beat any competing distance-1 candidate!
    let min_rank = if is_transp { 110 } else { 150 };
    if winner_rank < min_rank {
        return None;
    }
    if second_best_rank > 0 && winner_rank.saturating_sub(second_best_rank) < 28 {
        return None;
    }

    Some(match_casing(word, winner))
}

/// Returns `Some(true)` if `a` and `b` differ by a single adjacent transposition,
/// `Some(false)` if they differ by 1 insertion/deletion/substitution,
/// or `None` if edit distance > 1.
fn is_damerau_dist_1(a: &[char], b: &[char]) -> Option<bool> {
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
            1 => Some(false), // single substitution
            2 => {
                let (i, j) = (diffs[0], diffs[1]);
                if j == i + 1 && a[i] == b[j] && a[j] == b[i] {
                    Some(true) // adjacent transposition (`првиет` <-> `привет`)
                } else {
                    None
                }
            }
            _ => None,
        }
    } else if n + 1 == m {
        // 1 missing char in `a` (`првет` -> `привет`)
        let (mut i, mut j, mut skipped) = (0, 0, false);
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if !skipped {
                skipped = true;
                j += 1;
            } else {
                return None;
            }
        }
        Some(false)
    } else if n == m + 1 {
        // 1 extra char in `a` (`приввет` -> `привет`)
        let (mut i, mut j, mut skipped) = (0, 0, false);
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if !skipped {
                skipped = true;
                i += 1;
            } else {
                return None;
            }
        }
        Some(false)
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
