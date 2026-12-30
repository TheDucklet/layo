//! Fast zero-allocation pre-filters to eliminate false positives on URLs,
//! code identifiers, paths, emails, hex literals, and numbers.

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

    // Common TLDs when attached to a Latin domain (e.g. `github.com`, `google.ru`, `layo.dev`)
    for tld in &[".com", ".org", ".net", ".io", ".dev", ".ru", ".app", ".exe", ".rs", ".py", ".js", ".ts", ".md", ".toml", ".json"] {
        if lower.ends_with(tld) && lower.len() > tld.len() + 1 {
            return true;
        }
    }

    // snake_case or kebab-case code identifiers
    if s.contains('_') || s.contains("::") || s.contains("->") {
        return true;
    }

    // camelCase (lowercase followed by uppercase inside the word, e.g. `myVar`, `getElementById`)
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

/// Returns true if `s` contains ASCII punctuation (like `; ' , . [ ]`) *inside* alphabetic characters
/// (e.g., `l.,k.`, `d[jl`, `f;r`, `ghbdt,`), which is a very strong signal of wrong layout.
pub fn has_embedded_layout_punctuation(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 2 {
        return false;
    }
    let is_layout_punct = |c: char| matches!(c, ';' | '\'' | ',' | '.' | '[' | ']' | '`' | '~' | '{' | '}' | '<' | '>' | ':' | '"');

    let mut has_alpha = false;
    let mut has_punct = false;
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphabetic() {
            has_alpha = true;
        } else if is_layout_punct(c) {
            // Punctuation at start, middle, or doubled at end (e.g., `l.,k.`, `,sk`, `f;r`, `ghbdtn,`)
            // Only ignore a single trailing `,` `.` `;` `:` when preceded by plain letters
            let is_single_trailing_sentence_punct =
                i == chars.len() - 1 && matches!(c, ',' | '.' | ';' | ':' | '!' | '?');
            if !is_single_trailing_sentence_punct {
                has_punct = true;
            }
        }
    }
    has_alpha && has_punct
}

/// Split off trailing standard sentence punctuation (`!`, `?`, `.`, `,`, `:`, `;`) if present.
pub fn strip_trailing_punctuation(s: &str) -> (&str, &str) {
    let trimmed = s.trim_end_matches(|c: char| matches!(c, '!' | '?' | '.' | ',' | ':' | ';' | ')' | '"'));
    let suffix = &s[trimmed.len()..];
    (trimmed, suffix)
}
