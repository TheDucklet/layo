//! Comprehensive fresh-user QA test suite for `layo-core` v0.2:
//! - EN <-> RU, UK, DE, FR, AR (RTL), HE (RTL), KO (Hangul 2-bulsik), CJK Pinyin/Romaji
//! - Real-world regression: `тут` MUST NEVER become `nen` (plus 30+ short RU/EN words)
//! - Hyphenated wrong layout (`ult-nj` -> `где-то`, `gj-vjtve` -> `по-моему`)
//! - Retroactive 1-letter merge (`z ghbdtn` -> `я привет`, `Z ctujlyz` -> `Я сегодня`, `ш ерштл` -> `i think`)
//! - Punctuation delimiters (`ghbdtn!` -> `привет!`, `(ghbdtn)` -> `(привет)`)
//! - CapsLock separation on punctuation vs letters
//! - Opt-in Smart Auto-Hyphen (`где то` -> `где-то`, `из за` -> `из-за`, `супер дупер` untouched!)
//! - Opt-in Typo Fix (`првиет` -> `привет`, `спсаибо` -> `спасибо`, `приввет` -> `привет`)
//! - Undo + auto-learning + URL/code/password/IDE guards

use layo_core::buffer::{KeyBuffer, KeyStroke};
use layo_core::config::Config;
use layo_core::detector::hangul::qwerty_to_hangul;
use layo_core::detector::ime::{segment_pinyin, segment_romaji};
use layo_core::engine::{Engine, EngineAction, InputEvent};
use layo_core::keymap::{LayoutMap, LayoutTable, ScriptFamily};
use layo_core::packs::{registry_all, registry_for_languages};

fn build_en_layout() -> LayoutMap {
    let mut m = LayoutMap::new(1, "en", ScriptFamily::Latin, false);
    let pairs = [
        (0x02, "1", "!"), (0x03, "2", "@"), (0x04, "3", "#"), (0x05, "4", "$"),
        (0x07, "6", "^"), (0x08, "7", "&"), (0x0A, "9", "("), (0x0B, "0", ")"),
        (0x0C, "-", "_"), (0x0D, "=", "+"),
        (0x10, "q", "Q"), (0x11, "w", "W"), (0x12, "e", "E"), (0x13, "r", "R"),
        (0x14, "t", "T"), (0x15, "y", "Y"), (0x16, "u", "U"), (0x17, "i", "I"),
        (0x18, "o", "O"), (0x19, "p", "P"), (0x1A, "[", "{"), (0x1B, "]", "}"),
        (0x1E, "a", "A"), (0x1F, "s", "S"), (0x20, "d", "D"), (0x21, "f", "F"),
        (0x22, "g", "G"), (0x23, "h", "H"), (0x24, "j", "J"), (0x25, "k", "K"),
        (0x26, "l", "L"), (0x27, ";", ":"), (0x28, "'", "\""), (0x29, "`", "~"),
        (0x2C, "z", "Z"), (0x2D, "x", "X"), (0x2E, "c", "C"), (0x2F, "v", "V"),
        (0x30, "b", "B"), (0x31, "n", "N"), (0x32, "m", "M"), (0x33, ",", "<"),
        (0x34, ".", ">"), (0x35, "/", "?"),
    ];
    for (sc, n, s) in pairs {
        m.set_key(sc, n, s, "");
    }
    m
}

fn build_ru_layout() -> LayoutMap {
    let mut m = LayoutMap::new(2, "ru", ScriptFamily::Cyrillic, false);
    let pairs = [
        (0x02, "1", "!"), (0x05, "4", ";"), (0x07, "6", ":"), (0x08, "7", "?"),
        (0x0A, "9", "("), (0x0B, "0", ")"), (0x0C, "-", "_"), (0x2B, "\\", "/"),
        (0x10, "й", "Й"), (0x11, "ц", "Ц"), (0x12, "у", "У"), (0x13, "к", "К"),
        (0x14, "е", "Е"), (0x15, "н", "Н"), (0x16, "г", "Г"), (0x17, "ш", "Ш"),
        (0x18, "щ", "Щ"), (0x19, "з", "З"), (0x1A, "х", "Х"), (0x1B, "ъ", "Ъ"),
        (0x1E, "ф", "Ф"), (0x1F, "ы", "Ы"), (0x20, "в", "В"), (0x21, "а", "А"),
        (0x22, "п", "П"), (0x23, "р", "Р"), (0x24, "о", "О"), (0x25, "л", "Л"),
        (0x26, "д", "Д"), (0x27, "ж", "Ж"), (0x28, "э", "Э"), (0x29, "ё", "Ё"),
        (0x2C, "я", "Я"), (0x2D, "ч", "Ч"), (0x2E, "с", "С"), (0x2F, "м", "М"),
        (0x30, "и", "И"), (0x31, "т", "Т"), (0x32, "ь", "Ь"), (0x33, "б", "Б"),
        (0x34, "ю", "Ю"), (0x35, ".", ","),
    ];
    for (sc, n, s) in pairs {
        m.set_key(sc, n, s, "");
    }
    m
}

fn build_de_layout() -> LayoutMap {
    let mut m = build_en_layout();
    m.id = 3;
    m.lang_code = "de".into();
    m.badge = "DE".into();
    m.set_key(0x15, "z", "Z", "");
    m.set_key(0x2C, "y", "Y", "");
    m.set_key(0x1A, "ü", "Ü", "");
    m.set_key(0x27, "ö", "Ö", "");
    m.set_key(0x28, "ä", "Ä", "");
    m
}

fn build_ar_layout() -> LayoutMap {
    let mut m = LayoutMap::new(4, "ar", ScriptFamily::Arabic, true);
    let pairs = [
        (0x1F, "س", "س"), (0x22, "ل", "ل"), (0x23, "ا", "أ"), (0x26, "م", "م"),
        (0x20, "ي", "ي"), (0x21, "ب", "ب"), (0x1E, "ش", "ش"), (0x25, "ن", "ن"),
        (0x24, "ت", "ت"), (0x12, "ث", "ث"), (0x13, "ق", "ق"), (0x14, "ف", "ف"),
        (0x15, "غ", "غ"), (0x16, "ع", "ع"), (0x17, "ه", "ه"), (0x18, "خ", "خ"),
        (0x19, "ح", "ح"), (0x30, "لا", "لآ"),
    ];
    for (sc, n, s) in pairs {
        m.set_key(sc, n, s, "");
    }
    m
}

fn build_he_layout() -> LayoutMap {
    let mut m = LayoutMap::new(5, "he", ScriptFamily::Hebrew, true);
    let pairs = [
        (0x1E, "ש", "ש"), (0x25, "ל", "ל"), (0x16, "ו", "ו"), (0x18, "ם", "ם"),
        (0x20, "ג", "ג"), (0x1F, "ד", "ד"), (0x21, "כ", "כ"), (0x22, "ע", "ע"),
        (0x23, "י", "י"), (0x24, "ח", "ח"), (0x26, "ך", "ך"),
    ];
    for (sc, n, s) in pairs {
        m.set_key(sc, n, s, "");
    }
    m
}

fn build_ko_layout() -> LayoutMap {
    let mut m = LayoutMap::new(6, "ko", ScriptFamily::Hangul, false);
    let pairs = [
        (0x10, "ㅂ", "ㅃ"), (0x11, "ㅈ", "ㅉ"), (0x12, "ㄷ", "ㄸ"), (0x13, "ㄱ", "ㄲ"),
        (0x14, "ㅅ", "ㅆ"), (0x15, "ㅛ", "ㅛ"), (0x16, "ㅕ", "ㅕ"), (0x17, "ㅑ", "ㅑ"),
        (0x18, "ㅐ", "ㅒ"), (0x19, "ㅔ", "ㅖ"), (0x1E, "ㅁ", "ㅁ"), (0x1F, "ㄴ", "ㄴ"),
        (0x20, "ㅇ", "ㅇ"), (0x21, "ㄹ", "ㄹ"), (0x22, "ㅎ", "ㅎ"), (0x23, "ㅗ", "ㅗ"),
        (0x24, "ㅓ", "ㅓ"), (0x25, "ㅏ", "ㅏ"), (0x26, "ㅣ", "ㅣ"), (0x2C, "ㅋ", "ㅋ"),
        (0x2D, "ㅌ", "ㅌ"), (0x2E, "ㅊ", "ㅊ"), (0x2F, "ㅍ", "ㅍ"), (0x30, "ㅠ", "ㅠ"),
        (0x31, "ㅜ", "ㅜ"), (0x32, "ㅡ", "ㅡ"),
    ];
    for (sc, n, s) in pairs {
        m.set_key(sc, n, s, "");
    }
    m
}

fn type_word(engine: &mut Engine<'_>, text_in_cur: &str, cur_layout: u64) -> EngineAction {
    let cur_map = engine.layouts.by_id(cur_layout).unwrap().clone();
    let keys = cur_map.text_to_keys(text_in_cur);
    for opt_k in keys {
        let k = opt_k.unwrap_or_else(|| panic!("unmapped char in {:?}", text_in_cur));
        let act = engine.process_event(InputEvent::KeyDown {
            key: k,
            current_layout: cur_layout,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 1000,
        });
        if act != EngineAction::None {
            return act;
        }
    }
    engine.process_event(InputEvent::Delimiter {
        ch: ' ',
        current_layout: cur_layout,
        process_name: "Telegram.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: 1050,
    })
}

#[test]
fn test_tut_regression_and_short_words_never_corrupted() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // Real user bug report: `тут` MUST NEVER convert to `nen`!
    for ru_word in &[
        "тут", "там", "кто", "что", "как", "где", "вот", "уже", "еще", "ещё", "нет", "да",
        "ну", "дом", "год", "мир", "час", "лес", "сын", "раз", "два", "три", "про", "при",
        "без", "над", "под", "для", "он", "мы", "вы", "ты", "привет", "спасибо", "где-то",
        "по-моему", "что-нибудь",
    ] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, ru_word, 2),
            EngineAction::None,
            "False positive on valid Russian word {:?}",
            ru_word
        );
    }

    for en_word in &[
        "the", "and", "not", "you", "for", "are", "but", "all", "can", "had", "her", "was",
        "one", "our", "out", "day", "get", "has", "him", "his", "how", "man", "new", "now",
        "old", "see", "two", "way", "who", "boy", "did", "its", "let", "put", "say", "she",
        "too", "use", "hello", "world", "well-known",
    ] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, en_word, 1),
            EngineAction::None,
            "False positive on valid English word {:?}",
            en_word
        );
    }
}

#[test]
fn test_en_ru_bidirectional_hyphens_and_punctuation_delimiters() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // Standard EN -> RU
    match type_word(&mut engine, "ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "привет");
            assert_eq!(to_badge, "RU");
        }
        other => panic!("expected привет, got {:?}", other),
    }

    // Embedded punctuation letters
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "k.,k.", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "люблю"),
        other => panic!("expected люблю, got {:?}", other),
    }
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "d[jl", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "вход"),
        other => panic!("expected вход, got {:?}", other),
    }

    // Hyphenated wrong layout (`ult-nj` -> `где-то`, `gj-vjtve` -> `по-моему`)
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "ult-nj", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "где-то"),
        other => panic!("expected где-то for ult-nj, got {:?}", other),
    }
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "gj-vjtve", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "по-моему"),
        other => panic!("expected по-моему for gj-vjtve, got {:?}", other),
    }

    // Punctuation-as-delimiter (`ghbdtn!` -> `привет` + `!`, `(ghbdtn)` -> `привет` + `)`)
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "ghbdtn!", 1) {
        EngineAction::AutoReplace { replacement, delimiter, .. } => {
            assert_eq!(replacement, "привет");
            assert_eq!(delimiter, Some('!'));
        }
        other => panic!("expected привет! for ghbdtn!, got {:?}", other),
    }
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "(ghbdtn)", 1) {
        EngineAction::AutoReplace { replacement, delimiter, .. } => {
            assert_eq!(replacement, "привет");
            assert_eq!(delimiter, Some(')'));
        }
        other => panic!("expected привет) for (ghbdtn), got {:?}", other),
    }

    // RU -> EN
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "руддщ", 2) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "hello");
            assert_eq!(to_badge, "EN");
        }
        other => panic!("expected hello for руддщ, got {:?}", other),
    }
}

#[test]
fn test_retroactive_single_letter_merge_and_undo() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // Type `z` + Space (1-letter word stays pending)
    assert_eq!(type_word(&mut engine, "z", 1), EngineAction::None);
    // Next word `ghbdtn` + Space -> merges BOTH into `я привет`!
    match type_word(&mut engine, "ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, backspace_count, .. } => {
            assert_eq!(replacement, "я привет");
            assert_eq!(backspace_count, 8); // `z` (1) + ` ` (1) + `ghbdtn` (6)
        }
        other => panic!("expected `я привет` merge, got {:?}", other),
    }

    // Ctrl+Z Undo reverts BOTH words back to `z ghbdtn `!
    assert!(engine.has_pending_undo(1500));
    match engine.process_event(InputEvent::UndoPressed { timestamp_ms: 1500 }) {
        EngineAction::UndoReplace { restore_text, .. } => {
            assert_eq!(restore_text, "z ghbdtn ");
        }
        other => panic!("expected UndoReplace restoring both words, got {:?}", other),
    }

    // Capitalized 1-letter merge: `Z ctujlyz` -> `Я сегодня`
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "Z", 1), EngineAction::None);
    match type_word(&mut engine, "ctujlyz", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "Я сегодня"),
        other => panic!("expected `Я сегодня`, got {:?}", other),
    }

    // RU -> EN 1-letter merge: `ш ерштл` -> `i think`
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "ш", 2), EngineAction::None);
    match type_word(&mut engine, "ерштл", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "i think"),
        other => panic!("expected `i think`, got {:?}", other),
    }
}

#[test]
fn test_opt_in_auto_hyphen_and_typo_fix() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);

    // Default config: BOTH off -> must NOT touch `где то` or `првиет`
    let mut eng_off = Engine::new(Config::default(), table.clone(), reg);
    assert_eq!(type_word(&mut eng_off, "где", 2), EngineAction::None);
    assert_eq!(type_word(&mut eng_off, "то", 2), EngineAction::None);
    eng_off.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut eng_off, "првиет", 2), EngineAction::None);

    // Opt-in enabled!
    let mut cfg = Config::default();
    cfg.auto_hyphen = true;
    cfg.typo_fix = true;
    let reg2 = registry_for_languages(&["en", "ru"]);
    let mut eng_on = Engine::new(cfg, table, reg2);

    // Mandatory hyphen: `где то` -> `где-то`, `из за` -> `из-за`
    assert_eq!(type_word(&mut eng_on, "где", 2), EngineAction::None);
    match type_word(&mut eng_on, "то", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "где-то"),
        other => panic!("expected где-то, got {:?}", other),
    }
    eng_on.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut eng_on, "из", 2), EngineAction::None);
    match type_word(&mut eng_on, "за", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "из-за"),
        other => panic!("expected из-за, got {:?}", other),
    }

    // Loose slang pair `супер дупер` MUST NEVER be auto-hyphenated!
    eng_on.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut eng_on, "супер", 2), EngineAction::None);
    assert_eq!(type_word(&mut eng_on, "дупер", 2), EngineAction::None);

    // Typo auto-fix: `првиет` -> `привет`, `спсаибо` -> `спасибо`, `приввет` -> `привет`
    eng_on.process_event(InputEvent::ResetContext);
    match type_word(&mut eng_on, "првиет", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "привет"),
        other => panic!("expected привет for првиет, got {:?}", other),
    }
    eng_on.process_event(InputEvent::ResetContext);
    match type_word(&mut eng_on, "спсаибо", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "спасибо"),
        other => panic!("expected спасибо for спсаибо, got {:?}", other),
    }
    eng_on.process_event(InputEvent::ResetContext);
    match type_word(&mut eng_on, "приввет", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "привет"),
        other => panic!("expected привет for приввет, got {:?}", other),
    }
}

#[test]
fn test_capslock_punctuation_and_multilang_scripts() {
    let en = build_en_layout();
    let ru = build_ru_layout();

    // CapsLock ON + Shift OFF on comma key (0x33):
    // EN -> `,` (punctuation unaffected by CapsLock!), RU -> `Б` (letter affected by CapsLock!)
    let comma_caps = KeyStroke {
        scancode: 0x33,
        shift: false,
        caps_lock: true,
        altgr: false,
        produced_len: 1,
    };
    assert_eq!(en.map_key(comma_caps), ",");
    assert_eq!(ru.map_key(comma_caps), "Б");

    // Arabic RTL: `sghl` -> `سلام`
    let mut eng_ar = Engine::new(
        Config::default(),
        LayoutTable::new(vec![build_en_layout(), build_ar_layout()]),
        registry_for_languages(&["en", "ar"]),
    );
    match type_word(&mut eng_ar, "sghl", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "سلام");
            assert_eq!(to_badge, "AR");
        }
        other => panic!("expected سلام, got {:?}", other),
    }

    // Hebrew RTL: `akuo` -> `שלום`
    let mut eng_he = Engine::new(
        Config::default(),
        LayoutTable::new(vec![build_en_layout(), build_he_layout()]),
        registry_for_languages(&["en", "he"]),
    );
    match type_word(&mut eng_he, "akuo", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "שלום");
            assert_eq!(to_badge, "HE");
        }
        other => panic!("expected שלום, got {:?}", other),
    }

    // German umlaut: `f[r` -> `für`
    let mut eng_de = Engine::new(
        Config::default(),
        LayoutTable::new(vec![build_en_layout(), build_de_layout()]),
        registry_for_languages(&["en", "de"]),
    );
    match type_word(&mut eng_de, "f[r", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "für");
            assert_eq!(to_badge, "DE");
        }
        other => panic!("expected für, got {:?}", other),
    }

    // Korean Hangul: `dkssud` -> `안녕`
    assert_eq!(qwerty_to_hangul("dkssud"), "안녕");
    let mut eng_ko = Engine::new(
        Config::default(),
        LayoutTable::new(vec![build_en_layout(), build_ko_layout()]),
        registry_for_languages(&["en", "ko"]),
    );
    match type_word(&mut eng_ko, "dkssud", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "안녕");
            assert_eq!(to_badge, "KO");
        }
        other => panic!("expected 안녕, got {:?}", other),
    }

    // CJK Pinyin & Romaji
    assert_eq!(segment_pinyin("nihao"), Some(2));
    assert_eq!(segment_romaji("konnichiwa"), Some(5));

    // All 25 LYO2 packs load cleanly
    assert_eq!(registry_all().loaded_langs().len(), 25);

    // Volatile wipe check
    let mut buf = KeyBuffer::new();
    buf.push(comma_caps);
    buf.clear();
    assert!(buf.is_empty());
}

#[test]
fn test_v03_suffix_edit_guard_capslock_iphone_and_wasd_repeats() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // 1. User clicks at the end of `адм` and types suffix `ин` + Space -> MUST NOT turn into `by`!
    engine.process_event(InputEvent::MouseClicked);
    assert_eq!(type_word(&mut engine, "ин", 2), EngineAction::None);

    // Clicking into `програ` and finishing `мма` or `ость` -> MUST NOT switch!
    engine.process_event(InputEvent::MouseClicked);
    assert_eq!(type_word(&mut engine, "мма", 2), EngineAction::None);
    engine.process_event(InputEvent::MouseClicked);
    assert_eq!(type_word(&mut engine, "ость", 2), EngineAction::None);

    // YET clicking into an EMPTY chat box and typing full mistyped word `ghbdtn` STILL works!
    engine.process_event(InputEvent::MouseClicked);
    match type_word(&mut engine, "ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "привет"),
        other => panic!("expected привет after clicking empty box, got {:?}", other),
    }

    // 2. Pressing Backspace into a finished word (empty buffer) or Left/Right arrows -> suffix NEVER switches!
    engine.process_event(InputEvent::ResetContext);
    engine.process_event(InputEvent::Backspace); // backspaced into previous word
    assert_eq!(type_word(&mut engine, "ин", 2), EngineAction::None);
    engine.process_event(InputEvent::CursorNavigated);
    assert_eq!(type_word(&mut engine, "ghbdtn", 1), EngineAction::None);

    // 3. Hardware-verified CapsLock fix (`пРИВЕТ` -> `Привет`), while `iPHONE` (CapsLock OFF) is 100% immune!
    engine.process_event(InputEvent::ResetContext);
    let ru_map = engine.layouts.by_id(2).unwrap().clone();
    for (idx, opt_k) in ru_map.text_to_keys("привет").into_iter().enumerate() {
        let mut k = opt_k.unwrap();
        k.caps_lock = true;
        k.shift = idx == 0; // accidental Shift+first-letter with CapsLock ON -> produces `пРИВЕТ`!
        engine.process_event(InputEvent::KeyDown {
            key: k,
            current_layout: 2,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 4000,
        });
    }
    match engine.process_event(InputEvent::Delimiter {
        ch: ' ',
        current_layout: 2,
        process_name: "Telegram.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: 4050,
    }) {
        EngineAction::FixCapsLock { replacement, .. } => assert_eq!(replacement, "Привет"),
        other => panic!("expected FixCapsLock -> Привет, got {:?}", other),
    }

    // Intentional `iPHONE` with CapsLock OFF -> NEVER touched!
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "iPHONE", 1), EngineAction::None);

    // 4. WASD held key repeat (`wwww` + Space) -> ignored safely!
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "wwww", 1), EngineAction::None);
}

#[test]
fn test_v031_slang_and_trailing_shift_punctuation() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table.clone(), reg);

    // 1. Modern RU chat slang typed in EN layout
    for (typed, expected) in [
        ("xt", "че"),
        ("[p", "хз"),
        ("cgc", "спс"),
        ("dyfneht", "внатуре"),
        ("dfot", "ваще"),
    ] {
        engine.process_event(InputEvent::ResetContext);
        match type_word(&mut engine, typed, 1) {
            EngineAction::AutoReplace { replacement, .. } => assert_eq!(
                replacement, expected,
                "expected {} -> {}",
                typed, expected
            ),
            other => panic!("expected {} -> {}, got {:?}", typed, expected, other),
        }
    }

    // 2. Modern EN chat slang MUST NOT be corrupted into RU!
    for valid_en in ["lol", "kek", "gg", "bro", "wtf", "idk", "pls", "btw", "api", "git"] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, valid_en, 1),
            EngineAction::None,
            "EN slang `{}` was falsely switched!",
            valid_en
        );
    }

    // 3. Full real-user phrase simulation: `ns xt dyfneht rfr ns ;bdtim` -> `ты че внатуре как ты живешь`
    engine.process_event(InputEvent::ResetContext);
    let src = table.by_id(1).unwrap().clone();
    let mut cur_layout = 1u64;
    let mut out = String::new();
    let mut ts = 5000u64;
    for ch in "ns xt dyfneht rfr ns ;bdtim ".chars() {
        ts += 25;
        if ch == ' ' {
            match engine.process_event(InputEvent::Delimiter {
                ch: ' ',
                current_layout: cur_layout,
                process_name: "Telegram.exe".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: ts,
            }) {
                EngineAction::AutoReplace {
                    target_layout,
                    backspace_count,
                    replacement,
                    delimiter,
                    ..
                } => {
                    for _ in 0..backspace_count {
                        out.pop();
                    }
                    out.push_str(&replacement);
                    if let Some(d) = delimiter {
                        out.push(d);
                    }
                    cur_layout = target_layout;
                }
                _ => out.push(' '),
            }
        } else {
            let ks = src.text_to_keys(&ch.to_string())[0].unwrap();
            let cur_map = table.by_id(cur_layout).unwrap();
            let act = engine.process_event(InputEvent::KeyDown {
                key: ks,
                current_layout: cur_layout,
                process_name: "Telegram.exe".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: ts,
            });
            assert_eq!(act, EngineAction::None);
            out.push_str(cur_map.map_key(ks));
        }
    }
    assert_eq!(out.trim_end(), "ты че внатуре как ты живешь");

    // 4. Trailing shift-punctuation BOTH ways: `cjukfcty&` AND `cjukfcty?` -> `согласен?`,
    //    `ghbdtn/` -> `привет.`, `ghbdtn^` -> `привет:`, `ghbdtn$` -> `привет;`
    for (typed, expected_word, expected_delim) in [
        ("cjukfcty&", "согласен", '?'),
        ("cjukfcty?", "согласен", '?'),
        ("ghbdtn/", "привет", '.'),
        ("ghbdtn^", "привет", ':'),
        ("ghbdtn$", "привет", ';'),
    ] {
        engine.process_event(InputEvent::ResetContext);
        let mut last_act = EngineAction::None;
        for opt_k in src.text_to_keys(typed) {
            let k = opt_k.unwrap();
            last_act = engine.process_event(InputEvent::KeyDown {
                key: k,
                current_layout: 1,
                process_name: "Telegram.exe".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: 6000,
            });
        }
        match last_act {
            EngineAction::AutoReplace {
                replacement,
                delimiter,
                ..
            } => {
                assert_eq!(replacement, expected_word, "word mismatch for {}", typed);
                assert_eq!(
                    delimiter,
                    Some(expected_delim),
                    "delimiter mismatch for {}",
                    typed
                );
            }
            other => panic!("expected AutoReplace for {}, got {:?}", typed, other),
        }
    }

    // 5. Safety immunity for `AT&T`, `http://`, `src/main`, `100$`
    for safe in ["AT&T", "http://", "src/main", "100$"] {
        engine.process_event(InputEvent::ResetContext);
        for opt_k in src.text_to_keys(safe) {
            if let Some(k) = opt_k {
                let act = engine.process_event(InputEvent::KeyDown {
                    key: k,
                    current_layout: 1,
                    process_name: "Telegram.exe".into(),
                    is_password: false,
                    is_fullscreen_game: false,
                    timestamp_ms: 7000,
                });
                assert_eq!(act, EngineAction::None, "`{}` falsely triggered!", safe);
            }
        }
    }
}

#[test]
fn test_v032_typo_poroboval_nachat_and_hyphen_chtoto_after_click() {
    let mut cfg = Config::default();
    cfg.typo_fix = true;
    cfg.auto_hyphen = true;
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(cfg, table, reg);

    // 1. User clicks into a chat box (`MouseClicked`) and immediately types typos!
    for (typed, expected) in [
        ("поробовал", "попробовал"),
        ("Поробовал", "Попробовал"),
        ("начаьт", "начать"),
        ("Начаьт", "Начать"),
        ("првиет", "привет"),
        ("спсаибо", "спасибо"),
        ("приввет", "привет"),
    ] {
        engine.process_event(InputEvent::MouseClicked);
        match type_word(&mut engine, typed, 2) {
            EngineAction::AutoReplace { replacement, .. } => {
                assert_eq!(replacement, expected, "typo `{}` -> expected `{}`", typed, expected);
            }
            other => panic!("expected typo fix `{}` -> `{}`, got {:?}", typed, expected, other),
        }
    }

    // 2. Merged 1-word missing hyphens (`чтото`, `Чтото`, `гдето`, `всетаки`, `помоему`, `изза`, `чтонибудь`)
    for (typed, expected) in [
        ("чтото", "что-то"),
        ("Чтото", "Что-то"),
        ("гдето", "где-то"),
        ("ктото", "кто-то"),
        ("всетаки", "все-таки"),
        ("помоему", "по-моему"),
        ("изза", "из-за"),
        ("чтонибудь", "что-нибудь"),
    ] {
        engine.process_event(InputEvent::MouseClicked);
        match type_word(&mut engine, typed, 2) {
            EngineAction::AutoReplace { replacement, .. } => {
                assert_eq!(replacement, expected, "merged hyphen `{}`", typed);
            }
            other => panic!("expected merged hyphen `{}` -> `{}`, got {:?}", typed, expected, other),
        }
    }

    // 3. Two-word mandatory hyphen (`что то` -> `что-то`, `где то` -> `где-то`) RIGHT AFTER MouseClicked!
    engine.process_event(InputEvent::MouseClicked);
    assert_eq!(type_word(&mut engine, "что", 2), EngineAction::None);
    match type_word(&mut engine, "то", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "что-то"),
        other => panic!("expected `что то` -> `что-то` after click, got {:?}", other),
    }

    // 4. Retroactive 1-letter merge (`z ghbdtn` -> `я привет`) RIGHT AFTER MouseClicked!
    engine.process_event(InputEvent::MouseClicked);
    assert_eq!(type_word(&mut engine, "z", 1), EngineAction::None);
    match type_word(&mut engine, "ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "я привет"),
        other => panic!("expected `z ghbdtn` -> `я привет` after click, got {:?}", other),
    }

    // 5. Anti-false-positive safety: valid words, declensions & loose slang NEVER corrupted!
    for safe_ru in [
        "попробовал",
        "начать",
        "программиста",
        "программистом",
        "компьютере",
        "тут",
        "классно",
        "супердупер",
        "внатуре",
    ] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, safe_ru, 2),
            EngineAction::None,
            "Valid Russian word `{}` was falsely altered!",
            safe_ru
        );
    }
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "супер", 2), EngineAction::None);
    assert_eq!(type_word(&mut engine, "дупер", 2), EngineAction::None);
}

#[test]
fn test_v033_contractions_quotes_trailing_punct_modifiers_and_toml() {
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table.clone(), reg);

    // 1. English & French contractions + quoted valid words MUST NEVER switch!
    for safe_en in [
        "don't", "can't", "it's", "I'm", "you're", "we'll", "won't", "that's", "what's",
        "c'est", "l'homme", "d'accord", "j'aime", "n'est", "\"hello\"", "'hello'",
        "hello.", "hello,", ":)", ";)", "xD", "node.js", "C#", "C++",
    ] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, safe_en, 1),
            EngineAction::None,
            "Valid EN/FR/quoted token `{}` was falsely switched!",
            safe_en
        );
    }

    // 2. Trailing `.` `,` `...` disambiguation: real Russian words vs sentence punctuation!
    for (typed, expected) in [
        ("ghbdtn.", "привет."),
        ("ghbdtn,", "привет,"),
        ("ghbdtn...", "привет..."),
        ("cjukfcty.", "согласен."),
        ("cjukfcty,", "согласен,"),
        ("vty.", "меню"),
        ("rke,", "клуб"),
        ("kj,", "лоб"),
        ("pe,", "зуб"),
        ("le,", "дуб"),
        ("gjvjom.", "помощью"),
        (",jkmie.", "большую"),
        ("dc`", "всё"),
        ("t`", "её"),
        ("vj`", "моё"),
        ("ndj`", "твоё"),
        ("lf", "да"),
        ("'ne", "эту"),
        ("j,", "об"),
        ("e;", "уж"),
        ("ve;", "муж"),
        ("htitybt", "решение"),
        ("ctreyle", "секунду"),
    ] {
        engine.process_event(InputEvent::ResetContext);
        match type_word(&mut engine, typed, 1) {
            EngineAction::AutoReplace { replacement, .. } => {
                assert_eq!(replacement, expected, "expected `{}` -> `{}`", typed, expected);
            }
            other => panic!("expected `{}` -> `{}`, got {:?}", typed, expected, other),
        }
    }

    // 3. Phantom modifier scancodes (`0x2A` LShift, `0x1D` LCtrl) MUST NOT inflate backspace_count or block Ctrl+Z Undo!
    engine.process_event(InputEvent::ResetContext);
    let phantom_shift = KeyStroke { scancode: 0x2A, shift: true, caps_lock: false, altgr: false, produced_len: 0 };
    let phantom_ctrl = KeyStroke { scancode: 0x1D, shift: false, caps_lock: false, altgr: false, produced_len: 0 };
    engine.process_event(InputEvent::KeyDown {
        key: phantom_shift,
        current_layout: 1,
        process_name: "Telegram.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: 8000,
    });
    match type_word(&mut engine, "Ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, backspace_count, .. } => {
            assert_eq!(replacement, "Привет");
            assert_eq!(backspace_count, 6, "LShift inflated backspace_count!");
        }
        other => panic!("expected Привет with bs=6, got {:?}", other),
    }
    // Pressing LCtrl before Z must NOT fill buffer or block Undo!
    engine.process_event(InputEvent::KeyDown {
        key: phantom_ctrl,
        current_layout: 2,
        process_name: "Telegram.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: 1500,
    });
    assert!(engine.has_pending_undo(1600), "LCtrl blocked Ctrl+Z Undo!");

    // 4. Config TOML `#` inside quotes (e.g. `C#.exe`) must NOT be truncated!
    let toml_sample = "[app_rules]\n\"C#.exe\" = \"manual_only\" # inline comment\n";
    let parsed = Config::parse_toml(toml_sample);
    assert_eq!(parsed.app_rules.len(), 1);
    assert_eq!(parsed.app_rules[0].process_name, "C#.exe");
}

#[test]
fn test_v040_urls_autocap_snippets_line_convert_and_section_reset() {
    use layo_core::config::{IndicatorStyle, Snippet};
    use layo_core::engine::FeedbackKind;

    let mut cfg = Config::default();
    assert_eq!(cfg.ui_lang, "ru");
    assert!(cfg.start_with_os);
    assert_eq!(cfg.indicator_style, IndicatorStyle::EdgeGlow);
    assert!(cfg.sound_enabled);
    assert!(cfg.auto_capitalize);

    cfg.snippets.push(Snippet {
        trigger: "мирэа".into(),
        expansion: "ФГБОУ ВО «РТУ МИРЭА»".into(),
    });

    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(cfg, table.clone(), reg);

    // 1. Wrong-layout URLs & domains (both RU `.` key and EN `.`/`ю` key, on Enter and Space!)
    for (typed, expected) in [
        ("ццц.нфтвуч.кг", "www.yandex.ru"),
        ("цццюнфтвучюкг", "www.yandex.ru"),
        ("нфтвуч.кг", "yandex.ru"),
        ("нфтвучюкг", "yandex.ru"),
        ("пщщпду.сщь", "google.com"),
        ("пшерги.сщь", "github.com"),
        ("реез://нфтвуч.кг", "http://yandex.ru"),
        ("реезы://пшерги.сщь", "https://github.com"),
        ("реезыЖ..пшергиюсщь", "https://github.com"),
    ] {
        engine.process_event(InputEvent::ResetContext);
        let ru_map = engine.layouts.by_id(2).unwrap().clone();
        for opt_k in ru_map.text_to_keys(typed) {
            let k = opt_k.unwrap_or_else(|| panic!("unmapped char in {:?}", typed));
            assert_eq!(
                engine.process_event(InputEvent::KeyDown {
                    key: k,
                    current_layout: 2,
                    process_name: "chrome.exe".into(),
                    is_password: false,
                    is_fullscreen_game: false,
                    timestamp_ms: 1000,
                }),
                EngineAction::None
            );
        }
        match engine.process_event(InputEvent::Delimiter {
            ch: '\r',
            current_layout: 2,
            process_name: "chrome.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 1050,
        }) {
            EngineAction::AutoReplace {
                replacement,
                to_badge,
                delimiter,
                feedback,
                ..
            } => {
                assert_eq!(replacement, expected, "URL `{}`", typed);
                assert_eq!(to_badge, "EN");
                assert_eq!(delimiter, Some('\r'));
                assert_eq!(feedback, FeedbackKind::LayoutSwitch);
            }
            other => panic!("expected URL fix `{}` -> `{}`, got {:?}", typed, expected, other),
        }
    }

    // Valid Latin URLs & normal Russian words with `ю` MUST stay untouched!
    for safe_en in ["www.yandex.ru", "https://github.com", "google.com"] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(type_word(&mut engine, safe_en, 1), EngineAction::None);
    }
    for safe_ru in ["люблю", "меню", "компьютер", "союз", "ключ", "блюдо", "каюта", "приюте"] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, safe_ru, 2),
            EngineAction::None,
            "RU word `{}` falsely matched as URL!",
            safe_ru
        );
    }

    // 2. Snippets expansion + Ctrl+Z Undo (must NOT add trigger to ignore list!)
    engine.process_event(InputEvent::ResetContext);
    match type_word(&mut engine, "мирэа", 2) {
        EngineAction::AutoReplace {
            replacement,
            feedback,
            ..
        } => {
            assert_eq!(replacement, "ФГБОУ ВО «РТУ МИРЭА»");
            assert_eq!(feedback, FeedbackKind::Fix);
        }
        other => panic!("expected snippet expansion, got {:?}", other),
    }
    match engine.process_event(InputEvent::UndoPressed { timestamp_ms: 1500 }) {
        EngineAction::UndoReplace {
            restore_text,
            learned_ignore,
            ..
        } => {
            assert_eq!(restore_text, "мирэа ");
            assert_eq!(learned_ignore, None, "Snippet undo must not blacklist trigger!");
        }
        other => panic!("expected UndoReplace for snippet, got {:?}", other),
    }

    // 3. Auto-Capitalize after `. ` / `! ` / `? `, skipping abbreviations & numbers!
    engine.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut engine, "привет.", 2), EngineAction::None);
    match type_word(&mut engine, "как", 2) {
        EngineAction::AutoReplace {
            replacement,
            feedback,
            ..
        } => {
            assert_eq!(replacement, "Как");
            assert_eq!(feedback, FeedbackKind::Fix);
        }
        other => panic!("expected `привет. как` -> `Как`, got {:?}", other),
    }

    // After `!` + Space -> capitalizes next word too!
    engine.process_event(InputEvent::ResetContext);
    let ru_map = engine.layouts.by_id(2).unwrap().clone();
    for opt_k in ru_map.text_to_keys("привет!") {
        engine.process_event(InputEvent::KeyDown {
            key: opt_k.unwrap(),
            current_layout: 2,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 2000,
        });
    }
    // Space after `!` arms capitalization
    assert_eq!(
        engine.process_event(InputEvent::Delimiter {
            ch: ' ',
            current_layout: 2,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 2020,
        }),
        EngineAction::None
    );
    match type_word(&mut engine, "супер", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "Супер"),
        other => panic!("expected `привет! супер` -> `Супер`, got {:?}", other),
    }

    // Abbreviations (`т.`, `др.`, `1.`) and URLs must NOT trigger capitalization!
    for abbr in ["т.", "др.", "1.", "e.g."] {
        engine.process_event(InputEvent::ResetContext);
        let lid = if abbr.is_ascii() { 1 } else { 2 };
        let _ = type_word(&mut engine, abbr, lid);
        assert_eq!(
            type_word(&mut engine, if lid == 1 { "test" } else { "тест" }, lid),
            EngineAction::None,
            "Abbreviation `{}` falsely triggered auto-capitalize!",
            abbr
        );
    }

    // 4. Convert Whole Last Line (`Shift+Pause`) converts multiple words at once!
    engine.process_event(InputEvent::ResetContext);
    // Simulate ManualOnly mode where user typed 3 EN-layout words then pressed Shift+Pause
    engine.config.mode = layo_core::rules::SwitchMode::ManualOnly;
    for word in ["ghbdtn", "rfr", "ltkf"] {
        let en_map = engine.layouts.by_id(1).unwrap().clone();
        for opt_k in en_map.text_to_keys(word) {
            engine.process_event(InputEvent::KeyDown {
                key: opt_k.unwrap(),
                current_layout: 1,
                process_name: "Notepad.exe".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: 3000,
            });
        }
        engine.process_event(InputEvent::Delimiter {
            ch: ' ',
            current_layout: 1,
            process_name: "Notepad.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 3050,
        });
    }
    engine.config.mode = layo_core::rules::SwitchMode::AutoFix;
    match engine.process_event(InputEvent::ConvertLinePressed {
        current_layout: 1,
        timestamp_ms: 3100,
    }) {
        EngineAction::AutoReplace {
            replacement,
            backspace_count,
            ..
        } => {
            assert_eq!(replacement, "привет как дела");
            assert_eq!(backspace_count, "ghbdtn rfr ltkf ".len());
        }
        other => panic!("expected whole line convert `привет как дела`, got {:?}", other),
    }

    // 5. TOML round-trip with snippets & per-tab `reset_section`
    let mut c2 = Config::default();
    c2.snippets.push(Snippet {
        trigger: "мирэа".into(),
        expansion: "ФГБОУ ВО «РТУ МИРЭА»".into(),
    });
    c2.sound_enabled = false;
    c2.hotkey_pause = "Ctrl+Alt+X".into();
    let roundtrip = Config::parse_toml(&c2.to_toml());
    assert_eq!(roundtrip.snippets.len(), 1);
    assert_eq!(roundtrip.snippets[0].trigger, "мирэа");
    assert_eq!(roundtrip.snippets[0].expansion, "ФГБОУ ВО «РТУ МИРЭА»");
    assert!(!roundtrip.sound_enabled);
    assert_eq!(roundtrip.hotkey_pause, "Ctrl+Alt+X");

    // Resetting ONLY `"general"` preserves snippets & hotkeys!
    let mut c3 = roundtrip;
    c3.reset_section("general");
    assert!(c3.sound_enabled);
    assert_eq!(c3.snippets.len(), 1, "General tab reset wiped snippets!");
    assert_eq!(c3.hotkey_pause, "Ctrl+Alt+X", "General tab reset wiped hotkeys!");
}

#[test]
fn test_v050_auto_yo_dynamic_placeholders_click_url_snippet_and_backup() {
    use layo_core::config::Snippet;
    use layo_core::engine::FeedbackKind;

    let mut cfg = Config::default();
    cfg.auto_yo = true;
    cfg.scroll_lock_led = true;
    cfg.snippets.push(Snippet {
        trigger: "отчет".into(),
        expansion: "Отчёт от {дата} ({iso}) в {время}".into(),
    });
    cfg.snippets.push(Snippet {
        trigger: "мирэа".into(),
        expansion: "ФГБОУ ВО «РТУ МИРЭА»".into(),
    });

    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(cfg.clone(), table, reg);
    // UTC+3 (Moscow)
    engine.set_tz_offset_secs(3 * 3600);

    // 1. Snippets MUST work immediately after clicking into an input box (`MouseClicked`)!
    engine.process_event(InputEvent::MouseClicked);
    match type_word(&mut engine, "мирэа", 2) {
        EngineAction::AutoReplace { replacement, feedback, .. } => {
            assert_eq!(replacement, "ФГБОУ ВО «РТУ МИРЭА»");
            assert_eq!(feedback, FeedbackKind::Fix);
        }
        other => panic!("expected snippet after MouseClicked, got {:?}", other),
    }

    // 2. Dynamic `{дата}` / `{iso}` / `{время}` placeholder expansion!
    engine.process_event(InputEvent::MouseClicked);
    let ru_map = engine.layouts.by_id(2).unwrap().clone();
    let ts_ms: u64 = 1_798_715_100_000; // 2026-12-31 11:05:00 UTC -> 14:05 UTC+3
    for opt_k in ru_map.text_to_keys("отчет") {
        engine.process_event(InputEvent::KeyDown {
            key: opt_k.unwrap(),
            current_layout: 2,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: ts_ms,
        });
    }
    match engine.process_event(InputEvent::Delimiter {
        ch: ' ',
        current_layout: 2,
        process_name: "Telegram.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: ts_ms,
    }) {
        EngineAction::AutoReplace { replacement, .. } => {
            assert_eq!(replacement, "Отчёт от 31.12.2026 (2026-12-31) в 14:05");
        }
        other => panic!("expected dynamic date/time snippet, got {:?}", other),
    }

    // 3. Short wrong-layout URL (`е.ьу` -> `t.me`) MUST work right after clicking the browser address bar!
    engine.process_event(InputEvent::MouseClicked);
    match type_word(&mut engine, "е.ьу", 2) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "t.me");
            assert_eq!(to_badge, "EN");
        }
        other => panic!("expected `е.ьу` -> `t.me` right after MouseClicked, got {:?}", other),
    }

    // 4. Smart Russian Auto-`ё`: unambiguous words restored with exact casing, homographs 100% untouched!
    for (typed, expected) in [
        ("еще", "ещё"),
        ("Еще", "Ещё"),
        ("ЕЩЕ", "ЕЩЁ"),
        ("идет", "идёт"),
        ("самолет", "самолёт"),
        ("серьезно", "серьёзно"),
        ("пришел", "пришёл"),
    ] {
        engine.process_event(InputEvent::ResetContext);
        match type_word(&mut engine, typed, 2) {
            EngineAction::AutoReplace { replacement, feedback, .. } => {
                assert_eq!(replacement, expected, "auto-yo `{}`", typed);
                assert_eq!(feedback, FeedbackKind::Fix);
            }
            other => panic!("expected auto-yo `{}` -> `{}`, got {:?}", typed, expected, other),
        }
    }
    for homograph in ["все", "небо", "ведро", "съем", "поешь", "мел", "села", "осел", "узнаем"] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, homograph, 2),
            EngineAction::None,
            "Homograph `{}` was falsely altered by auto-yo!",
            homograph
        );
    }

    // 5. Full single-file backup export/import round-trip (Config + Snippets + Ignore list)
    let ignores = vec!["kek".to_string(), "git".to_string()];
    let backup = cfg.export_backup_toml(&ignores);
    let (restored_cfg, restored_ign) = Config::import_backup_toml(&backup);
    assert!(restored_cfg.auto_yo);
    assert!(restored_cfg.scroll_lock_led);
    assert_eq!(restored_cfg.snippets.len(), 2);
    assert_eq!(restored_ign, Some(ignores));
}

#[test]
fn test_v060_acronyms_u_endings_prefix_snippets_double_space_two_caps_and_migration() {
    use layo_core::config::{Snippet, SnippetMode};
    use layo_core::rules::SwitchMode;

    // 1. Acronym (`мирэа`, `фгбоу`, `мтуси`, `вшэ`, `итмо`) & Russian `-у` ending declensions
    //    MUST NEVER be corrupted even with `typo_fix = true`!
    let mut cfg = Config::default();
    cfg.typo_fix = true;
    let reg = registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(cfg, table.clone(), reg);

    for safe_word in [
        "мирэа", "МИРЭА", "фгбоу", "мтуси", "вшэ", "итмо", "мисис", "ранхигс", "абвгд",
        "браузеру", "телеграму", "дискорду", "гитхабу", "вайбкодингу", "чату", "коду",
        "сайту", "файлу", "тексту", "серверу", "клиенту", "компьютеру", "ноутбуку",
        "клавиатуру", "раскладку", "программу", "машину", "работу", "футболу", "паролю",
    ] {
        engine.process_event(InputEvent::ResetContext);
        assert_eq!(
            type_word(&mut engine, safe_word, 2),
            EngineAction::None,
            "Valid acronym or `-у` inflected word `{}` was falsely altered!",
            safe_word
        );
    }

    // Real typos STILL work cleanly!
    for (typo_w, expected) in [
        ("поробовал", "попробовал"),
        ("начаьт", "начать"),
        ("првиет", "привет"),
        ("приввет", "привет"),
    ] {
        engine.process_event(InputEvent::ResetContext);
        match type_word(&mut engine, typo_w, 2) {
            EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, expected),
            other => panic!("expected typo `{}` -> `{}`, got {:?}", typo_w, expected, other),
        }
    }

    // 2. Dual-mode Snippets: Prefix mode (default!) vs Exact mode
    let mut cfg_pref = Config::default();
    assert_eq!(cfg_pref.snippet_mode, SnippetMode::Prefix);
    cfg_pref.snippets.push(Snippet {
        trigger: "фгб".into(),
        expansion: "ФГБОУ ВО «РТУ МИРЭА»".into(),
    });
    cfg_pref.snippets.push(Snippet {
        trigger: "вект".into(),
        expansion: "ООО «Вектор Технологий»".into(),
    });
    let mut eng_pref = Engine::new(cfg_pref, table.clone(), registry_for_languages(&["en", "ru"]));
    for typed_prefix in ["фгб", "фгбо", "фгбоу"] {
        eng_pref.process_event(InputEvent::ResetContext);
        match type_word(&mut eng_pref, typed_prefix, 2) {
            EngineAction::AutoReplace { replacement, .. } => {
                assert_eq!(replacement, "ФГБОУ ВО «РТУ МИРЭА»", "prefix `{}`", typed_prefix);
            }
            other => panic!("expected prefix match for `{}`, got {:?}", typed_prefix, other),
        }
    }
    for typed_prefix in ["вект", "векто", "вектор"] {
        eng_pref.process_event(InputEvent::ResetContext);
        match type_word(&mut eng_pref, typed_prefix, 2) {
            EngineAction::AutoReplace { replacement, .. } => {
                assert_eq!(replacement, "ООО «Вектор Технологий»", "prefix `{}`", typed_prefix);
            }
            other => panic!("expected prefix match for `{}`, got {:?}", typed_prefix, other),
        }
    }

    // Exact mode only expands on exact trigger, NOT longer words!
    let mut cfg_ex = Config::default();
    cfg_ex.snippet_mode = SnippetMode::Exact;
    cfg_ex.snippets.push(Snippet {
        trigger: "адр".into(),
        expansion: "г. Москва, ул. Тверская, д. 1".into(),
    });
    let mut eng_ex = Engine::new(cfg_ex, table.clone(), registry_for_languages(&["en", "ru"]));
    match type_word(&mut eng_ex, "адр", 2) {
        EngineAction::AutoReplace { replacement, .. } => {
            assert_eq!(replacement, "г. Москва, ул. Тверская, д. 1");
        }
        other => panic!("expected exact match for `адр`, got {:?}", other),
    }
    eng_ex.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut eng_ex, "адрес", 2), EngineAction::None);

    // 3. Collapse accidental double spaces between words, NEVER swallow line-start indentation!
    let mut eng_sp = Engine::new(Config::default(), table.clone(), registry_for_languages(&["en", "ru"]));
    // At start of line (indentation): multiple spaces are NEVER swallowed!
    for _ in 0..4 {
        assert_eq!(
            eng_sp.process_event(InputEvent::Delimiter {
                ch: ' ',
                current_layout: 1,
                process_name: "Code.exe".into(),
                is_password: false,
                is_fullscreen_game: false,
                timestamp_ms: 1000,
            }),
            EngineAction::None
        );
    }
    // After typing a word + Space, an accidental 2nd Space IS swallowed!
    assert_eq!(type_word(&mut eng_sp, "привет", 2), EngineAction::None);
    assert_eq!(
        eng_sp.process_event(InputEvent::Delimiter {
            ch: ' ',
            current_layout: 2,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 1100,
        }),
        EngineAction::SwallowKey
    );

    // 4. Two-Initial-Capitals fix (`ПРивет` -> `Привет`, `THanks` -> `Thanks`), immune to `МИРЭА` & `NASA`!
    eng_sp.process_event(InputEvent::ResetContext);
    match type_word(&mut eng_sp, "ПРивет", 2) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "Привет"),
        other => panic!("expected `ПРивет` -> `Привет`, got {:?}", other),
    }
    eng_sp.process_event(InputEvent::ResetContext);
    match type_word(&mut eng_sp, "THanks", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "Thanks"),
        other => panic!("expected `THanks` -> `Thanks`, got {:?}", other),
    }
    eng_sp.process_event(InputEvent::ResetContext);
    assert_eq!(type_word(&mut eng_sp, "NASA", 1), EngineAction::None);

    // 5. Legacy config migration (`config_version < 2`): flips Autostart ON, UI lang `ru`, and built-in apps to AutoFix!
    let legacy_toml = "[general]\nstart_with_os = false\nui_lang = \"auto\"\n\n[app_rules]\n\"Code.exe\" = \"manual_only\"\n\"WindowsTerminal.exe\" = \"manual_only\"\n";
    let migrated = Config::parse_toml(legacy_toml);
    assert!(migrated.migrated);
    assert!(migrated.start_with_os, "Legacy config must migrate Autostart to ON!");
    assert_eq!(migrated.ui_lang, "ru");
    assert!(
        migrated.app_rules.iter().all(|r| r.mode == SwitchMode::AutoFix),
        "Built-in apps must migrate to AutoFix!"
    );
}
