//! Opt-in conservative mandatory auto-hyphenation for closed-class grammar rules.
//! OFF by default (`auto_hyphen = false`).
//! Intentionally avoids loose compound/slang pairs (like `супер дупер`), touching ONLY
//! unambiguous grammatical particles and fixed hyphenated forms across languages.

/// Check if `(prev_word, cur_word)` in `lang_code` form an unambiguous mandatory hyphenated word.
/// Returns `Some(joined)` (preserving capitalization of `prev_word`) if matched.
pub fn check_mandatory_hyphen(lang_code: &str, prev_word: &str, cur_word: &str) -> Option<String> {
    let p = prev_word.to_lowercase();
    let c = cur_word.to_lowercase();

    let should_join = match lang_code {
        "ru" => is_ru_mandatory_hyphen(&p, &c),
        "uk" => is_uk_mandatory_hyphen(&p, &c),
        "fr" => is_fr_mandatory_hyphen(&p, &c),
        _ => false,
    };

    if should_join {
        Some(format!("{}-{}", prev_word, cur_word))
    } else {
        None
    }
}

fn is_ru_mandatory_hyphen(p: &str, c: &str) -> bool {
    // Unambiguous Russian hyphen particles: `-нибудь`, `-либо`, `-таки`, `кое-`
    if matches!(c, "нибудь" | "либо")
        && matches!(
            p,
            "кто" | "что" | "где" | "как" | "куда" | "откуда" | "когда" | "почему" | "зачем"
                | "какой" | "какая" | "какое" | "какие" | "какого" | "какому" | "каким"
                | "чей" | "чья" | "чьё" | "чье" | "чьи" | "кого" | "кому" | "кем" | "чего"
                | "чему" | "чем" | "сколько"
        )
    {
        return true;
    }

    if c == "таки" && matches!(p, "всё" | "все" | "так" | "опять" | "прямо" | "довольно" | "весьма") {
        return true;
    }

    if p == "кое"
        && matches!(
            c,
            "кто" | "что" | "где" | "как" | "куда" | "откуда" | "когда" | "какой" | "какая"
                | "какое" | "какие" | "кого" | "кому" | "кем" | "чего" | "чему" | "чем"
        )
    {
        return true;
    }

    // Common `-то` indefinites
    if c == "то"
        && matches!(
            p,
            "где" | "что" | "кто" | "как" | "куда" | "откуда" | "когда" | "почему" | "зачем"
                | "какой" | "какая" | "какое" | "какие" | "какого" | "какому" | "каким"
                | "кого" | "кому" | "кем" | "чего" | "чему" | "чем" | "чей" | "чья" | "чьи"
        )
    {
        return true;
    }

    // Fixed mandatory Russian hyphenated prepositions & adverbs
    matches!(
        (p, c),
        ("из", "за")
            | ("из", "под")
            | ("по", "моему")
            | ("по", "твоему")
            | ("по", "нашему")
            | ("по", "вашему")
            | ("по", "своему")
            | ("по", "русски")
            | ("по", "английски")
            | ("по", "немецки")
            | ("по", "французски")
            | ("по", "украински")
            | ("по", "другому")
            | ("по", "новому")
            | ("по", "старому")
            | ("по", "хорошему")
            | ("по", "плохому")
            | ("по", "прежнему")
            | ("во", "первых")
            | ("во", "вторых")
            | ("в", "третьих")
            | ("чуть", "чуть")
            | ("еле", "еле")
            | ("давным", "давно")
            | ("мало", "помалу")
            | ("крест", "накрест")
    )
}

fn is_uk_mandatory_hyphen(p: &str, c: &str) -> bool {
    if p == "будь"
        && matches!(c, "який" | "яка" | "яке" | "які" | "що" | "хто" | "де" | "коли" | "як" | "куди")
    {
        return true;
    }
    if c == "небудь"
        && matches!(p, "хто" | "що" | "де" | "коли" | "як" | "куди" | "який" | "яка" | "яке" | "які")
    {
        return true;
    }
    matches!(
        (p, c),
        ("все", "таки")
            | ("по", "моєму")
            | ("по", "твоєму")
            | ("по", "українськи")
            | ("по", "перше")
            | ("по", "друге")
            | ("ледь", "ледь")
    )
}

fn is_fr_mandatory_hyphen(p: &str, c: &str) -> bool {
    matches!(
        (p, c),
        ("peut", "être")
            | ("rendez", "vous")
            | ("week", "end")
            | ("vis", "à")
            | ("est", "ce")
            | ("s'il", "vous")
    )
}
