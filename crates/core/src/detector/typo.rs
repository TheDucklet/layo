//! Opt-in ultra-lightweight typo correction (Damerau-Levenshtein distance = 1).
//! OFF by default (0 bytes RAM / 0 CPU when disabled).
//! Zero heap allocations inside the vocabulary scan (< 0.15 ms over 25,000 words).
//!
//! Anti-false-positive guarantees (specifically protecting Russian declensions on `-у`/`-ю`/`-а`/`-е`
//! and unknown acronyms/abbreviations like `мирэа`, `вшэ`, `фгбоу`):
//! 1. O(log N) check against the full 50,000-word read-only `.rdata` dictionary hash set first.
//! 2. NEVER deletes a non-duplicate character (`NonDupExtra` disabled: prevents `мирэа -> мира`
//!    and prevents stripping `-у` off inflected nouns like `браузеру -> браузер`, `чату -> чат`!).
//! 3. Inflection-ending shield: NEVER alters the last 2 characters via `MissingChar`, `DuplicateExtra`,
//!    or `Substitution` (even when trigrams are unseen!), only allowing adjacent `Transposition`
//!    like `начаьт -> начать`.
//! 4. Physical keyboard-adjacency requirement for `Substitution`: a 1-char substitution only fires
//!    inside the word interior when the wrong key is physically adjacent on QWERTY / ЙЦУКЕН!

use crate::detector::ngram::LangModel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Transposition,
    DuplicateExtra,
    MissingChar,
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

    // Never touch ALL-CAPS acronyms (`МИРЭА`, `ФГБОУ`, `МФТИ`, `HTTPS`)!
    if word.chars().all(|c| c.is_uppercase()) {
        return None;
    }

    let lower = word.to_lowercase();

    // Instant O(log N) exact check against the full 50,000-word dictionary!
    if model.has_dict_word(&lower) {
        return None;
    }

    let eval = model.evaluate_word(&lower);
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
        if cand.len() == lower_bytes && cand == lower {
            return None;
        }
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

        let Some((kind, edit_pos)) = classify_safe_typo(lower_slice, &cand_chars[..m]) else {
            continue;
        };

        // Strict inflection-ending shield (applies ALWAYS, even when trigrams are unseen!):
        // Protects ALL Russian grammatical endings (`-у`, `-ю`, `-а`, `-я`, `-е`, `-и`, `-ы`, `-о`)
        // while still allowing end-of-word transpositions like `начаьт -> начать`!
        let max_len = n.max(m);
        if kind != EditKind::Transposition && edit_pos + 2 >= max_len {
            continue;
        }
        // Never substitute the very first letter (protects proper names & distinct root words)
        if kind == EditKind::Substitution && edit_pos == 0 {
            continue;
        }

        // Biomechanical human-typing prior:
        let bias: i16 = match kind {
            EditKind::Transposition => 30,
            EditKind::DuplicateExtra => 24,
            EditKind::MissingChar => 16,
            EditKind::Substitution => -6,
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

    let (winner, winner_score, kind, _) = best?;

    if eval.unseen_trigrams > 0 {
        // Word contains impossible/unseen trigrams (`начаьт`, `првиет`, `спсаибо`)
        let min_score = match kind {
            EditKind::Transposition | EditKind::DuplicateExtra => 48,
            EditKind::MissingChar => 58,
            EditKind::Substitution => 85,
        };
        if winner_score < min_score {
            return None;
        }
        if second_best_score > i16::MIN && (winner_score - second_best_score) < 16 {
            return None;
        }
    } else {
        // All trigrams exist in the language (`поробовал`, `приввет`, or valid slang):
        // Never substitute when all trigrams are plausible!
        if kind == EditKind::Substitution {
            return None;
        }
        let min_len = match kind {
            EditKind::MissingChar => 6,
            _ => 5,
        };
        if n < min_len {
            return None;
        }
        if winner_score < 54 {
            return None;
        }
        if second_best_score > i16::MIN && (winner_score - second_best_score) < 20 {
            return None;
        }
    }

    Some(match_casing(word, winner))
}

/// Classify a safe biomechanical 1-edit typo between `a` (typed) and `b` (dictionary).
/// Intentionally REJECTS `NonDupExtra` (random extra character like `мирэа` vs `мира` or `чату` vs `чат`),
/// and requires physical keyboard-neighbor adjacency for `Substitution`!
fn classify_safe_typo(a: &[char], b: &[char]) -> Option<(EditKind, usize)> {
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
            1 => {
                let p = diffs[0];
                if are_keyboard_neighbors(a[p], b[p]) {
                    Some((EditKind::Substitution, p))
                } else {
                    None
                }
            }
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
        // 1 skipped char in typed `a` (`поробовал` -> `попробовал`)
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
        // ONLY allow accidental DOUBLED key (`приввет` -> `привет`); NEVER strip a distinct letter!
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
        if is_dup {
            Some((EditKind::DuplicateExtra, pos))
        } else {
            None
        }
    } else {
        None
    }
}

/// Returns true if two lowercase letters sit physically adjacent (<= 1 key apart)
/// on standard QWERTY or Russian ЙЦУКЕН keyboards.
fn are_keyboard_neighbors(c1: char, c2: char) -> bool {
    let Some((r1, k1)) = key_grid_pos(c1) else {
        return false;
    };
    let Some((r2, k2)) = key_grid_pos(c2) else {
        return false;
    };
    (r1 - r2).abs() <= 1 && (k1 - k2).abs() <= 1
}

fn key_grid_pos(c: char) -> Option<(i8, i8)> {
    const ROWS_EN: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
    const ROWS_RU: [&str; 3] = ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"];
    for (r, row) in ROWS_EN.iter().enumerate() {
        if let Some(col) = row.chars().position(|ch| ch == c) {
            return Some((r as i8, col as i8));
        }
    }
    for (r, row) in ROWS_RU.iter().enumerate() {
        if let Some(col) = row.chars().position(|ch| ch == c) {
            return Some((r as i8, col as i8));
        }
    }
    None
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
