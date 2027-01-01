//! Fast zero-allocation pre-filters to eliminate false positives on URLs,
//! code identifiers, paths, emails, hex literals, contractions, quotes, and numbers.

/// Returns true if the token looks like a technical/non-prose string that must NOT be auto-switched.
pub fn should_ignore_token(s: &str) -> bool {
    let char_count = s.chars().count();
    if char_count < 2 || char_count > 48 {
        return true;
    }

    // Pure numbers or contains digits (e.g., `v2`, `0xFF`, `1234`, `mp3`, `sha256`)
    if s.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }

    // URLs, emails, filesystem paths, flags
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http")
        || lower.starts_with("www.")
        || lower.starts_with("ftp")
        || lower.contains("://")
        || lower.contains('@')
        || lower.contains('\\')
        || lower.contains('/')
        || lower.starts_with("--")
        || lower.starts_with("./")
        || lower.starts_with("../")
    {
        return true;
    }

    // Common TLDs & file extensions when attached to a Latin token (e.g. `github.com`, `node.js`, `layo.exe`)
    for tld in &[
        ".com", ".org", ".net", ".io", ".dev", ".ru", ".app", ".exe", ".rs", ".py", ".js", ".ts",
        ".md", ".toml", ".json", ".html", ".css", ".svg", ".png", ".jpg", ".zip", ".pdf", ".txt",
    ] {
        if lower.ends_with(tld) && lower.len() > tld.len() + 1 {
            return true;
        }
    }

    // snake_case or scope/arrow code identifiers
    if s.contains('_') || s.contains("::") || s.contains("->") {
        return true;
    }

    // camelCase (lowercase followed by uppercase inside the word, e.g. `myVar`, `getElementById`, `iPhone`, `xD`)
    let mut prev_lower = false;
    for ch in s.chars() {
        if prev_lower && ch.is_uppercase() {
            return true;
        }
        prev_lower = ch.is_lowercase();
    }

    // Short ALL-CAPS ASCII acronyms (`API`, `URL`, `SQL`, `CPU`, `RAM`, `IDE`, `SSH`)
    // Allow longer ALL-CAPS (>= 5 chars) so shouting `GHBDTN` -> `ПРИВЕТ` still works!
    if char_count <= 4 && s.chars().all(|c| c.is_ascii_uppercase()) {
        return true;
    }

    false
}

/// Returns true if `s` looks like a standard Latin/Cyrillic apostrophe contraction
/// (e.g. EN `don't`, `can't`, `it's`, `I'm`, `you're`, `we'll`; FR `c'est`, `l'homme`, `d'accord`;
/// UK `ім'я`, `п'ять`).
pub fn is_valid_apostrophe_contraction(s: &str) -> bool {
    let Some(pos) = s.find('\'') else {
        return false;
    };
    // Only single internal apostrophe surrounded by alphabetic characters
    if pos == 0 || pos + 1 >= s.len() || s[pos + 1..].contains('\'') {
        return false;
    }
    let left = &s[..pos];
    let right = &s[pos + 1..];
    if !left.chars().all(|c| c.is_alphabetic()) || !right.chars().all(|c| c.is_alphabetic()) {
        return false;
    }
    let l_low = left.to_ascii_lowercase();
    let r_low = right.to_ascii_lowercase();

    // English contractions (`don't`, `it's`, `I'm`, `you're`, `we'll`, `they've`, `he'd`, `o'clock`)
    if left.is_ascii() && right.is_ascii() {
        if matches!(r_low.as_str(), "s" | "t" | "m" | "re" | "ve" | "ll" | "d" | "clock") {
            return true;
        }
        // French/Italian elisions (`c'est`, `l'homme`, `d'accord`, `j'aime`, `n'est`, `qu'est`, `s'il`)
        if matches!(
            l_low.as_str(),
            "c" | "d" | "j" | "l" | "m" | "n" | "s" | "t" | "qu" | "un" | "dell" | "all"
        ) && right.len() >= 2
        {
            return true;
        }
    }
    // Ukrainian / Belarusian apostrophe inside Cyrillic words (`ім'я`, `п'ять`, `м'ясо`)
    if left.chars().all(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
        && right.chars().all(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
    {
        return true;
    }

    false
}

/// Strip MATCHED surrounding quote/bracket pairs (`"..."`, `'...'`, `«...»`, `(...)`).
/// Never strips an unmatched lone leading `'` because in Russian `'` is letter `э` (`'nj`->`это`, `'ne`->`эту`)!
pub fn strip_surrounding_quotes(s: &str) -> (&str, &str, &str) {
    let bytes = s.as_bytes();
    if bytes.len() >= 3 {
        let first = s.chars().next();
        let last = s.chars().next_back();
        let matched = matches!(
            (first, last),
            (Some('"'), Some('"'))
                | (Some('\''), Some('\''))
                | (Some('«'), Some('»'))
                | (Some('('), Some(')'))
        );
        if matched {
            let f_len = first.unwrap().len_utf8();
            let l_len = last.unwrap().len_utf8();
            if f_len + l_len < s.len() {
                return (
                    &s[..f_len],
                    &s[f_len..s.len() - l_len],
                    &s[s.len() - l_len..],
                );
            }
        }
    }
    ("", s, "")
}

/// Strip normal trailing prose punctuation (single `,` `:` `;`, closing quotes/parens `)` `"` `»`,
/// or runs of `.` `!` `?` like `...`, `..`, `!!`, `?!`, `...)"`), while preserving mixed
/// layout-letter punctuation combos like `k.,` (`люб`) or `k.,k.` (`люблю`).
pub fn strip_trailing_prose_punctuation(s: &str) -> (&str, &str) {
    let bytes = s.as_bytes();
    let mut end = bytes.len();

    // 1. Strip trailing closing brackets / quotes (`)` `"` `»` `”`)
    while end > 0 {
        let Some(ch) = s[..end].chars().next_back() else {
            break;
        };
        if matches!(ch, ')' | '"' | '»' | '”') {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }

    // 2. Strip either a run of sentence terminators (`.`, `!`, `?` — e.g. `...`, `..`, `!!`, `?!`)
    //    OR a single trailing `,`, `:`, `;` (NOT mixed combos like `.,` which can be RU `юб` in `люб`!).
    if end > 0 {
        let last = s[..end].chars().next_back().unwrap();
        if matches!(last, '.' | '!' | '?') {
            while end > 0 {
                let ch = s[..end].chars().next_back().unwrap();
                if matches!(ch, '.' | '!' | '?') {
                    end -= ch.len_utf8();
                } else {
                    break;
                }
            }
        } else if matches!(last, ',' | ':' | ';') {
            // Only treat as single trailing prose punctuation if NOT preceded by another layout-punct key (`.,`, `;,`)
            let prev_end = end - last.len_utf8();
            let prev_is_layout_punct = prev_end > 0
                && matches!(
                    s[..prev_end].chars().next_back().unwrap(),
                    ',' | '.' | ';' | ':' | '[' | ']' | '\'' | '`'
                );
            if !prev_is_layout_punct {
                end = prev_end;
            }
        }
    }

    // 3. Strip closing brackets / quotes that sit right before `,`/`.` (e.g. `привет),`, `слово."`, `привет).`)
    while end > 0 {
        let Some(ch) = s[..end].chars().next_back() else {
            break;
        };
        if matches!(ch, ')' | '"' | '»' | '”') {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }

    (&s[..end], &s[end..])
}

/// Returns true if `s` contains ASCII punctuation (like `; , . [ ] ` ~`) *glued inside* alphabetic
/// characters (e.g., `k.,k.`, `d[jl`, `f[r`, `dc\``, `nj;t`, `'nj`, `k.,`), which is a strong signal
/// of wrong layout. Excludes valid contractions (`don't`, `c'est`), surrounding quotes (`"hello"`),
/// and trailing prose punctuation (`пишешь...`, `ок...`, `привет!!`, `что?!`, `world"`, `привет),`).
pub fn has_embedded_layout_punctuation(s: &str) -> bool {
    let (_, inner, _) = strip_surrounding_quotes(s);
    let (core, _) = strip_trailing_prose_punctuation(inner);
    if core.chars().count() < 2 || is_valid_apostrophe_contraction(core) {
        return false;
    }
    let is_layout_punct = |c: char| {
        matches!(
            c,
            ';' | '\'' | ',' | '.' | '[' | ']' | '`' | '~' | '{' | '}' | '<' | '>' | ':' | '"'
        )
    };

    let mut has_alpha = false;
    let mut has_punct = false;
    for c in core.chars() {
        if c.is_alphabetic() {
            has_alpha = true;
        } else if is_layout_punct(c) {
            has_punct = true;
        }
    }
    has_alpha && has_punct
}

/// Split off trailing standard sentence punctuation (`!`, `?`, `.`, `,`, `:`, `;`, `)`, `"`, `»`) if present.
pub fn strip_trailing_punctuation(s: &str) -> (&str, &str) {
    let trimmed = s.trim_end_matches(|c: char| {
        matches!(c, '!' | '?' | '.' | ',' | ':' | ';' | ')' | '"' | '\'' | '»' | '”')
    });
    let suffix = &s[trimmed.len()..];
    (trimmed, suffix)
}
