//! Opt-in conservative mandatory auto-hyphenation for closed-class grammar rules.
//! OFF by default (`auto_hyphen = false`).
//! Supports BOTH:
//!   1. Two-word separated forms: `что то` -> `что-то`, `где то` -> `где-то`, `из за` -> `из-за`
//!   2. One-word merged forms:    `чтото` -> `что-то`, `гдето` -> `где-то`, `всетаки` -> `все-таки`
//! Intentionally avoids loose compound/slang pairs (like `супер дупер`), touching ONLY
//! unambiguous grammatical particles and fixed hyphenated forms across languages.

use crate::detector::typo::match_casing;

/// Check if a single merged word (`чтото`, `гдето`, `всетаки`, `помоему`, `изза`, `чтонибудь`)
/// is missing an unambiguous mandatory hyphen. Preserves capitalization (`Чтото` -> `Что-то`).
pub fn check_single_word_missing_hyphen(lang_code: &str, word: &str) -> Option<String> {
    if word.contains('-') || word.chars().count() < 4 {
        return None;
    }
    let lower = word.to_lowercase();
    let fixed: Option<&'static str> = match lang_code {
        "ru" => ru_single_word_hyphen(&lower),
        "uk" => uk_single_word_hyphen(&lower),
        "fr" => fr_single_word_hyphen(&lower),
        _ => None,
    };
    fixed.map(|rep| match_casing(word, rep))
}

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

fn ru_single_word_hyphen(w: &str) -> Option<&'static str> {
    match w {
        // `-то` indefinites
        "чтото" => Some("что-то"),
        "ктото" => Some("кто-то"),
        "гдето" => Some("где-то"),
        "както" => Some("как-то"),
        "кудато" => Some("куда-то"),
        "откудато" => Some("откуда-то"),
        "когдато" => Some("когда-то"),
        "почемуто" => Some("почему-то"),
        "зачемто" => Some("зачем-то"),
        "какойто" => Some("какой-то"),
        "какаято" => Some("какая-то"),
        "какоето" => Some("какое-то"),
        "какието" => Some("какие-то"),
        "какогото" => Some("какого-то"),
        "какомуто" => Some("какому-то"),
        "какимто" => Some("каким-то"),
        "когото" => Some("кого-то"),
        "комуто" => Some("кому-то"),
        "кемто" => Some("кем-то"),
        "чегото" => Some("чего-то"),
        "чемуто" => Some("чему-то"),
        "чемто" => Some("чем-то"),
        "чейто" => Some("чей-то"),
        "чьято" => Some("чья-то"),
        "чьёто" => Some("чьё-то"),
        "чьето" => Some("чье-то"),
        "чьито" => Some("чьи-то"),
        "сколькото" => Some("сколько-то"),

        // `-нибудь` indefinites
        "чтонибудь" => Some("что-нибудь"),
        "ктонибудь" => Some("кто-нибудь"),
        "гденибудь" => Some("где-нибудь"),
        "какнибудь" => Some("как-нибудь"),
        "куданибудь" => Some("куда-нибудь"),
        "откуданибудь" => Some("откуда-нибудь"),
        "когданибудь" => Some("когда-нибудь"),
        "какойнибудь" => Some("какой-нибудь"),
        "какаянибудь" => Some("какая-нибудь"),
        "какоенибудь" => Some("какое-нибудь"),
        "какиенибудь" => Some("какие-нибудь"),
        "какогонибудь" => Some("какого-нибудь"),
        "когонибудь" => Some("кого-нибудь"),
        "комунибудь" => Some("кому-нибудь"),
        "чегонибудь" => Some("чего-нибудь"),
        "чемнибудь" => Some("чем-нибудь"),

        // `-либо` indefinites
        "чтолибо" => Some("что-либо"),
        "ктолибо" => Some("кто-либо"),
        "гделибо" => Some("где-либо"),
        "каклибо" => Some("как-либо"),
        "кудалибо" => Some("куда-либо"),
        "когдалибо" => Some("когда-либо"),
        "какойлибо" => Some("какой-либо"),
        "какаялибо" => Some("какая-либо"),
        "какоелибо" => Some("какое-либо"),
        "какиелибо" => Some("какие-либо"),

        // `кое-` & `-таки`
        "коечто" => Some("кое-что"),
        "коекто" => Some("кое-кто"),
        "коегде" => Some("кое-где"),
        "коекак" => Some("кое-как"),
        "коекуда" => Some("кое-куда"),
        "коекогда" => Some("кое-когда"),
        "коекакой" => Some("кое-какой"),
        "коекакие" => Some("кое-какие"),
        "всетаки" => Some("все-таки"),
        "всётаки" => Some("всё-таки"),
        "тактаки" => Some("так-таки"),

        // Fixed mandatory Russian hyphenated prepositions & adverbs
        "изза" => Some("из-за"),
        "изпод" => Some("из-под"),
        "помоему" => Some("по-моему"),
        "потвоему" => Some("по-твоему"),
        "понашему" => Some("по-нашему"),
        "посвоему" => Some("по-своему"),
        "порусски" => Some("по-русски"),
        "поанглийски" => Some("по-английски"),
        "понемецки" => Some("по-немецки"),
        "пофранцузски" => Some("по-французски"),
        "поукраински" => Some("по-украински"),
        "подругому" => Some("по-другому"),
        "поновому" => Some("по-новому"),
        "постарому" => Some("по-старому"),
        "похорошему" => Some("по-хорошему"),
        "поплохому" => Some("по-плохому"),
        "попрежнему" => Some("по-прежнему"),
        "вопервых" => Some("во-первых"),
        "вовторых" => Some("во-вторых"),
        "втретьих" => Some("в-третьих"),
        "чутьчуть" => Some("чуть-чуть"),
        "елееле" => Some("еле-еле"),
        "давнымдавно" => Some("давным-давно"),
        "малопомалу" => Some("мало-помалу"),
        "крестнакрест" => Some("крест-накрест"),
        _ => None,
    }
}

fn uk_single_word_hyphen(w: &str) -> Option<&'static str> {
    match w {
        "будьякий" => Some("будь-який"),
        "будьяка" => Some("будь-яка"),
        "будьяке" => Some("будь-яке"),
        "будьякі" => Some("будь-які"),
        "будьщо" => Some("будь-що"),
        "будьхто" => Some("будь-хто"),
        "будьде" => Some("будь-де"),
        "будьколи" => Some("будь-коли"),
        "будьяк" => Some("будь-як"),
        "будькуди" => Some("будь-куди"),
        "хтонебудь" => Some("хто-небудь"),
        "щонебудь" => Some("що-небудь"),
        "денебудь" => Some("де-небудь"),
        "колинебудь" => Some("коли-небудь"),
        "якнебудь" => Some("як-небудь"),
        "всетаки" => Some("все-таки"),
        "помоєму" => Some("по-моєму"),
        "потвоєму" => Some("по-твоєму"),
        "поукраїнськи" => Some("по-українськи"),
        "поперше" => Some("по-перше"),
        "подруге" => Some("по-друге"),
        "ледьледь" => Some("ледь-ледь"),
        _ => None,
    }
}

fn fr_single_word_hyphen(w: &str) -> Option<&'static str> {
    match w {
        "peutêtre" => Some("peut-être"),
        _ => None,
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
                | "сколько"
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
