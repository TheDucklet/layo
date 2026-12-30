//! Embedded compact `LYO1` binary language packs (25 languages, ~65 KB total read-only).
//! At runtime, only models matching the user's currently installed OS keyboard layouts are registered.

use crate::detector::ModelRegistry;

pub const ALL_PACKS: &[(&str, &[u8])] = &[
    ("ar", include_bytes!("../../../assets/lang/ar.lang")),
    ("be", include_bytes!("../../../assets/lang/be.lang")),
    ("bg", include_bytes!("../../../assets/lang/bg.lang")),
    ("cs", include_bytes!("../../../assets/lang/cs.lang")),
    ("de", include_bytes!("../../../assets/lang/de.lang")),
    ("el", include_bytes!("../../../assets/lang/el.lang")),
    ("en", include_bytes!("../../../assets/lang/en.lang")),
    ("es", include_bytes!("../../../assets/lang/es.lang")),
    ("fa", include_bytes!("../../../assets/lang/fa.lang")),
    ("fr", include_bytes!("../../../assets/lang/fr.lang")),
    ("he", include_bytes!("../../../assets/lang/he.lang")),
    ("hy", include_bytes!("../../../assets/lang/hy.lang")),
    ("it", include_bytes!("../../../assets/lang/it.lang")),
    ("ka", include_bytes!("../../../assets/lang/ka.lang")),
    ("kk", include_bytes!("../../../assets/lang/kk.lang")),
    ("ko", include_bytes!("../../../assets/lang/ko.lang")),
    ("nl", include_bytes!("../../../assets/lang/nl.lang")),
    ("pl", include_bytes!("../../../assets/lang/pl.lang")),
    ("pt", include_bytes!("../../../assets/lang/pt.lang")),
    ("ru", include_bytes!("../../../assets/lang/ru.lang")),
    ("sr", include_bytes!("../../../assets/lang/sr.lang")),
    ("sv", include_bytes!("../../../assets/lang/sv.lang")),
    ("th", include_bytes!("../../../assets/lang/th.lang")),
    ("tr", include_bytes!("../../../assets/lang/tr.lang")),
    ("uk", include_bytes!("../../../assets/lang/uk.lang")),
];

/// Register only the embedded `.lang` models needed for the given ISO 639-1 language codes.
pub fn registry_for_languages<S: AsRef<str>>(lang_codes: &[S]) -> ModelRegistry<'static> {
    let mut reg = ModelRegistry::new();
    for code in lang_codes {
        let lower = code.as_ref().to_ascii_lowercase();
        if let Some((_, bytes)) = ALL_PACKS.iter().find(|(c, _)| *c == lower) {
            reg.register_bytes(bytes);
        }
    }
    reg
}

/// Register all 25 embedded language packs (used for CLI diagnostics / Test Lab).
pub fn registry_all() -> ModelRegistry<'static> {
    let mut reg = ModelRegistry::new();
    for (_, bytes) in ALL_PACKS {
        reg.register_bytes(bytes);
    }
    reg
}
