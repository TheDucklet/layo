//! Comprehensive unit tests for `layo-core`:
//! - EN <-> RU, DE, AR (RTL), HE (RTL), KO (Hangul 2-bulsik), CJK Pinyin & Romaji IME
//! - Embedded layout punctuation (`l.,k.` -> `люблю`, `d[jl` -> `вход`, `f;r` -> `für`)
//! - Anti-false-positive protection (URLs, paths, code, acronyms, valid short words)
//! - Undo & automatic local exception learning
//! - Volatile keystroke buffer wiping

use layo_core::buffer::{KeyBuffer, KeyStroke};
use layo_core::config::Config;
use layo_core::detector::hangul::qwerty_to_hangul;
use layo_core::detector::ime::{segment_pinyin, segment_romaji};
use layo_core::detector::ModelRegistry;
use layo_core::engine::{Engine, EngineAction, InputEvent};
use layo_core::keymap::{LayoutMap, LayoutTable, ScriptFamily};

fn build_en_layout() -> LayoutMap {
    let mut m = LayoutMap::new(1, "en", ScriptFamily::Latin, false);
    let pairs = [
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
    // QWERTZ + umlauts
    m.set_key(0x15, "z", "Z", "");
    m.set_key(0x2C, "y", "Y", "");
    m.set_key(0x1A, "ü", "Ü", "");
    m.set_key(0x27, "ö", "Ö", "");
    m.set_key(0x28, "ä", "Ä", "");
    m
}

fn build_ar_layout() -> LayoutMap {
    let mut m = LayoutMap::new(4, "ar", ScriptFamily::Arabic, true);
    // Standard Arabic 101 subset (s=س, g=ل, h=ا, l=م, etc.)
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
    // Standard Hebrew SI-1452 subset (a=ש, k=ל, u=ו, o=ם -> akuo = שלום)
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

fn load_models() -> Vec<Vec<u8>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("assets")
        .join("lang");
    let mut blobs = Vec::new();
    for lang in &["en", "ru", "de", "ar", "he", "ko"] {
        let p = root.join(format!("{lang}.lang"));
        blobs.push(std::fs::read(&p).unwrap_or_else(|e| panic!("missing {:?}: {}", p, e)));
    }
    blobs
}

fn type_word(engine: &mut Engine<'_>, text_in_cur: &str, cur_layout: u64) -> EngineAction {
    let cur_map = engine.layouts.by_id(cur_layout).unwrap().clone();
    let keys = cur_map.text_to_keys(text_in_cur);
    for opt_k in keys {
        let k = opt_k.unwrap_or_else(|| panic!("unmapped char in {:?}", text_in_cur));
        engine.process_event(InputEvent::KeyDown {
            key: k,
            current_layout: cur_layout,
            process_name: "Telegram.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 1000,
        });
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
fn test_en_ru_bidirectional_and_embedded_punctuation() {
    let blobs = load_models();
    let mut reg = ModelRegistry::new();
    for b in &blobs {
        assert!(reg.register_bytes(b));
    }
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // EN -> RU: `ghbdtn` -> `привет`
    match type_word(&mut engine, "ghbdtn", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "привет");
            assert_eq!(to_badge, "RU");
        }
        other => panic!("expected AutoReplace for ghbdtn, got {:?}", other),
    }

    // Embedded punctuation as letters: `k.,k.` -> `люблю`, `d[jl` -> `вход`
    match type_word(&mut engine, "k.,k.", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "люблю"),
        other => panic!("expected люблю for k.,k., got {:?}", other),
    }
    match type_word(&mut engine, "d[jl", 1) {
        EngineAction::AutoReplace { replacement, .. } => assert_eq!(replacement, "вход"),
        other => panic!("expected вход for d[jl, got {:?}", other),
    }

    // RU -> EN: `руддщ` -> `hello`
    match type_word(&mut engine, "руддщ", 2) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "hello");
            assert_eq!(to_badge, "EN");
        }
        other => panic!("expected hello for руддщ, got {:?}", other),
    }

    // Valid words must NOT be switched!
    assert_eq!(type_word(&mut engine, "hello", 1), EngineAction::None);
    assert_eq!(type_word(&mut engine, "world", 1), EngineAction::None);
    assert_eq!(type_word(&mut engine, "привет", 2), EngineAction::None);
    assert_eq!(type_word(&mut engine, "спасибо", 2), EngineAction::None);
}

#[test]
fn test_arabic_hebrew_german_korean_and_cjk() {
    let blobs = load_models();
    let mut reg = ModelRegistry::new();
    for b in &blobs {
        assert!(reg.register_bytes(b));
    }

    // Arabic RTL: `sghl` -> `سلام`
    let table_ar = LayoutTable::new(vec![build_en_layout(), build_ar_layout()]);
    let mut eng_ar = Engine::new(Config::default(), table_ar, reg);
    match type_word(&mut eng_ar, "sghl", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "سلام");
            assert_eq!(to_badge, "AR");
        }
        other => panic!("expected سلام for sghl, got {:?}", other),
    }

    // Hebrew RTL: `akuo` -> `שלום`
    let mut reg2 = ModelRegistry::new();
    for b in &blobs {
        reg2.register_bytes(b);
    }
    let table_he = LayoutTable::new(vec![build_en_layout(), build_he_layout()]);
    let mut eng_he = Engine::new(Config::default(), table_he, reg2);
    match type_word(&mut eng_he, "akuo", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "שלום");
            assert_eq!(to_badge, "HE");
        }
        other => panic!("expected שלום for akuo, got {:?}", other),
    }

    // German umlaut via embedded punct: `f[r` (`ü` on `[`) -> `für`
    let mut reg3 = ModelRegistry::new();
    for b in &blobs {
        reg3.register_bytes(b);
    }
    let table_de = LayoutTable::new(vec![build_en_layout(), build_de_layout()]);
    let mut eng_de = Engine::new(Config::default(), table_de, reg3);
    match type_word(&mut eng_de, "f[r", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "für");
            assert_eq!(to_badge, "DE");
        }
        other => panic!("expected für for f[r, got {:?}", other),
    }

    // Korean Hangul composition: `dkssud` -> `안녕`
    assert_eq!(qwerty_to_hangul("dkssud"), "안녕");
    let mut reg4 = ModelRegistry::new();
    for b in &blobs {
        reg4.register_bytes(b);
    }
    let table_ko = LayoutTable::new(vec![build_en_layout(), build_ko_layout()]);
    let mut eng_ko = Engine::new(Config::default(), table_ko, reg4);
    match type_word(&mut eng_ko, "dkssud", 1) {
        EngineAction::AutoReplace { replacement, to_badge, .. } => {
            assert_eq!(replacement, "안녕");
            assert_eq!(to_badge, "KO");
        }
        other => panic!("expected 안녕 for dkssud, got {:?}", other),
    }

    // CJK Pinyin & Romaji syllable FSMs
    assert_eq!(segment_pinyin("nihao"), Some(2));
    assert_eq!(segment_pinyin("woaini"), Some(3));
    assert_eq!(segment_romaji("konnichiwa"), Some(5));
    assert_eq!(segment_romaji("arigatou"), Some(5));
}

#[test]
fn test_undo_and_auto_learning_and_safety() {
    let blobs = load_models();
    let mut reg = ModelRegistry::new();
    for b in &blobs {
        reg.register_bytes(b);
    }
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // First time `ghbdtn` triggers auto-replace
    assert!(matches!(type_word(&mut engine, "ghbdtn", 1), EngineAction::AutoReplace { .. }));

    // Immediate Undo reverts and learns `ghbdtn` into ignore list
    match engine.process_event(InputEvent::UndoPressed { timestamp_ms: 1500 }) {
        EngineAction::UndoReplace { restore_text, learned_ignore, .. } => {
            assert_eq!(restore_text, "ghbdtn ");
            assert_eq!(learned_ignore.as_deref(), Some("ghbdtn"));
        }
        other => panic!("expected UndoReplace, got {:?}", other),
    }

    // Second time `ghbdtn` is ignored because user undid it!
    assert_eq!(type_word(&mut engine, "ghbdtn", 1), EngineAction::None);

    // Buffer volatile wipe check
    let mut buf = KeyBuffer::new();
    buf.push(KeyStroke { scancode: 0x22, shift: false, altgr: false, produced_len: 1 });
    assert_eq!(buf.len(), 1);
    buf.clear();
    assert!(buf.is_empty());
}

#[test]
fn test_anti_false_positives_and_context_guards() {
    let reg = layo_core::packs::registry_for_languages(&["en", "ru"]);
    let table = LayoutTable::new(vec![build_en_layout(), build_ru_layout()]);
    let mut engine = Engine::new(Config::default(), table, reg);

    // URLs, acronyms, camelCase, valid short words must NOT switch
    for safe_token in &["http", "www.test", "API", "SQL", "RAM", "myVar", "ok", "no", "to", "in"] {
        assert_eq!(
            type_word(&mut engine, safe_token, 1),
            EngineAction::None,
            "false positive on {:?}",
            safe_token
        );
    }

    // Password field guard: typing `ghbdtn` in a password field must do NOTHING
    let cur_map = engine.layouts.by_id(1).unwrap().clone();
    for opt_k in cur_map.text_to_keys("ghbdtn") {
        engine.process_event(InputEvent::KeyDown {
            key: opt_k.unwrap(),
            current_layout: 1,
            process_name: "chrome.exe".into(),
            is_password: true,
            is_fullscreen_game: false,
            timestamp_ms: 2000,
        });
    }
    let act = engine.process_event(InputEvent::Delimiter {
        ch: ' ',
        current_layout: 1,
        process_name: "chrome.exe".into(),
        is_password: true,
        is_fullscreen_game: false,
        timestamp_ms: 2050,
    });
    assert_eq!(act, EngineAction::None);

    // IDE per-app ManualOnly rule (`Code.exe` must NOT auto-switch)
    for opt_k in cur_map.text_to_keys("ghbdtn") {
        engine.process_event(InputEvent::KeyDown {
            key: opt_k.unwrap(),
            current_layout: 1,
            process_name: "Code.exe".into(),
            is_password: false,
            is_fullscreen_game: false,
            timestamp_ms: 3000,
        });
    }
    let ide_act = engine.process_event(InputEvent::Delimiter {
        ch: ' ',
        current_layout: 1,
        process_name: "Code.exe".into(),
        is_password: false,
        is_fullscreen_game: false,
        timestamp_ms: 3050,
    });
    assert_eq!(ide_act, EngineAction::None);

    // All 25 embedded packs load cleanly
    let all = layo_core::packs::registry_all();
    assert_eq!(all.loaded_langs().len(), 25);
}
