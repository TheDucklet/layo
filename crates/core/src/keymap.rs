//! Dynamic physical scancode -> character mapping table populated directly from the OS.
//! Zero hardcoded keyboard layouts required: supports QWERTY, ЙЦУКЕН, Ukrainian, Arabic,
//! Hebrew, Greek, German QWERTZ, French AZERTY, Korean 2-bulsik, Dvorak, Colemak, etc.

use crate::buffer::KeyStroke;

/// Platform-opaque identifier for an OS keyboard layout (e.g., HKL on Windows, TIS hash on macOS, XKB group on Linux).
pub type LayoutId = u64;

/// High-level script family used to tune detection margins and special composition rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptFamily {
    Latin,
    Cyrillic,
    Arabic,
    Hebrew,
    Greek,
    Armenian,
    Georgian,
    Thai,
    Hangul,
    CjkPinyin,
    CjkRomaji,
    Other,
}

/// Output produced by a single physical key in a specific layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyOutput {
    /// Normal (unshifted) output string (usually 1 char, or 2 chars for Arabic `لا`).
    pub normal: String,
    /// Shifted output string.
    pub shifted: String,
    /// AltGr output string (if any).
    pub altgr: String,
    /// True if this physical key is a dead key in this layout (e.g. `^`, `´` in FR/DE/ES).
    pub is_dead_key: bool,
}

/// Complete physical-key mapping for a single installed OS keyboard layout.
#[derive(Clone, Debug)]
pub struct LayoutMap {
    pub id: LayoutId,
    /// ISO 639-1 two-letter language code (lowercase, e.g. `"en"`, `"ru"`, `"ar"`, `"ko"`).
    pub lang_code: String,
    /// Short display badge shown in OSD capsule (e.g. `"EN"`, `"RU"`, `"AR"`).
    pub badge: String,
    pub script: ScriptFamily,
    pub is_rtl: bool,
    /// Indexed by normalized scancode (0..128, including ISO `0x56`). Direct O(1) lookup.
    pub keys: Vec<KeyOutput>,
}

impl LayoutMap {
    pub fn new(id: LayoutId, lang_code: &str, script: ScriptFamily, is_rtl: bool) -> Self {
        let code = lang_code.to_ascii_lowercase();
        let badge = code.to_ascii_uppercase();
        Self {
            id,
            lang_code: code,
            badge,
            script,
            is_rtl,
            keys: vec![KeyOutput::default(); 128],
        }
    }

    pub fn set_key(&mut self, scancode: u16, normal: &str, shifted: &str, altgr: &str) {
        self.set_key_ext(scancode, normal, shifted, altgr, false);
    }

    pub fn set_key_ext(
        &mut self,
        scancode: u16,
        normal: &str,
        shifted: &str,
        altgr: &str,
        is_dead_key: bool,
    ) {
        let idx = scancode as usize;
        if idx < self.keys.len() {
            self.keys[idx] = KeyOutput {
                normal: normal.to_string(),
                shifted: shifted.to_string(),
                altgr: altgr.to_string(),
                is_dead_key,
            };
        }
    }

    /// Returns true if the given physical key is a dead key in this layout.
    #[inline]
    pub fn is_dead_key(&self, key: KeyStroke) -> bool {
        let idx = key.scancode as usize;
        idx < self.keys.len() && self.keys[idx].is_dead_key && !key.altgr
    }

    /// Map a single physical `KeyStroke` into its output string in this layout.
    /// Applies `caps_lock` ONLY when the key's base output in this layout is alphabetic
    /// (matching real Windows/macOS/Linux behavior on punctuation & number keys!).
    #[inline]
    pub fn map_key(&self, key: KeyStroke) -> &str {
        let idx = key.scancode as usize;
        if idx >= self.keys.len() {
            return "";
        }
        let out = &self.keys[idx];
        if key.altgr && !out.altgr.is_empty() {
            return &out.altgr;
        }
        let base_is_alpha = !out.normal.is_empty() && out.normal.chars().all(|c| c.is_alphabetic());
        let effective_shift = if base_is_alpha {
            key.shift ^ key.caps_lock
        } else {
            key.shift
        };
        if effective_shift && !out.shifted.is_empty() {
            &out.shifted
        } else {
            &out.normal
        }
    }

    /// Reconstruct the full string produced by a sequence of physical keystrokes in this layout.
    pub fn map_sequence(&self, keys: &[KeyStroke]) -> String {
        let mut out = String::with_capacity(keys.len() * 2);
        for &k in keys {
            out.push_str(self.map_key(k));
        }
        out
    }

    /// Returns true if this physical key maps to an alphabetic character in this layout.
    pub fn is_letter_key(&self, key: KeyStroke) -> bool {
        let s = self.map_key(key);
        !s.is_empty() && s.chars().all(|c| c.is_alphabetic())
    }

    /// Reverse-lookup: convert a string typed in `self` to its physical keystrokes.
    pub fn text_to_keys(&self, text: &str) -> Vec<Option<KeyStroke>> {
        let mut result = Vec::with_capacity(text.chars().count());
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let mut matched = None;
            if i + 1 < chars.len() {
                let pair: String = chars[i..i + 2].iter().collect();
                if let Some(ks) = self.find_key_for_str(&pair) {
                    matched = Some((ks, 2));
                }
            }
            if matched.is_none() {
                let single = chars[i].to_string();
                if let Some(ks) = self.find_key_for_str(&single) {
                    matched = Some((ks, 1));
                }
            }
            if let Some((ks, step)) = matched {
                result.push(Some(ks));
                i += step;
            } else {
                result.push(None);
                i += 1;
            }
        }
        result
    }

    fn find_key_for_str(&self, target: &str) -> Option<KeyStroke> {
        for (sc, out) in self.keys.iter().enumerate() {
            if out.normal == target {
                return Some(KeyStroke {
                    scancode: sc as u16,
                    shift: false,
                    caps_lock: false,
                    altgr: false,
                    produced_len: target.encode_utf16().count() as u8,
                });
            }
            if out.shifted == target {
                return Some(KeyStroke {
                    scancode: sc as u16,
                    shift: true,
                    caps_lock: false,
                    altgr: false,
                    produced_len: target.encode_utf16().count() as u8,
                });
            }
            if out.altgr == target {
                return Some(KeyStroke {
                    scancode: sc as u16,
                    shift: false,
                    caps_lock: false,
                    altgr: true,
                    produced_len: target.encode_utf16().count() as u8,
                });
            }
        }
        None
    }
}

/// Collection of all currently installed OS keyboard layouts.
#[derive(Clone, Debug, Default)]
pub struct LayoutTable {
    pub layouts: Vec<LayoutMap>,
}

impl LayoutTable {
    pub fn new(layouts: Vec<LayoutMap>) -> Self {
        Self { layouts }
    }

    pub fn by_id(&self, id: LayoutId) -> Option<&LayoutMap> {
        self.layouts.iter().find(|l| l.id == id)
    }

    pub fn by_lang(&self, lang_code: &str) -> Option<&LayoutMap> {
        self.layouts
            .iter()
            .find(|l| l.lang_code.eq_ignore_ascii_case(lang_code))
    }

    pub fn is_letter_in_any_layout(&self, key: KeyStroke) -> bool {
        self.layouts.iter().any(|l| l.is_letter_key(key))
    }

    pub fn convert_text(&self, text: &str, from_id: LayoutId, to_id: LayoutId) -> Option<String> {
        let from = self.by_id(from_id)?;
        let to = self.by_id(to_id)?;

        let mut out = String::with_capacity(text.len());
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if i + 1 < chars.len() {
                let pair: String = chars[i..i + 2].iter().collect();
                if let Some(ks) = from.find_key_for_str(&pair) {
                    let mapped = to.map_key(ks);
                    if !mapped.is_empty() {
                        out.push_str(mapped);
                        i += 2;
                        continue;
                    }
                }
            }
            let single = chars[i].to_string();
            if let Some(ks) = from.find_key_for_str(&single) {
                let mapped = to.map_key(ks);
                if !mapped.is_empty() {
                    out.push_str(mapped);
                } else {
                    out.push(chars[i]);
                }
            } else {
                out.push(chars[i]);
            }
            i += 1;
        }

        if to.script == ScriptFamily::Hangul {
            Some(crate::detector::hangul::compose_jamo(&out))
        } else {
            Some(out)
        }
    }
}

/// Infer script family from ISO 639-1 language code.
pub fn script_for_lang(lang_code: &str) -> (ScriptFamily, bool) {
    match lang_code.to_ascii_lowercase().as_str() {
        "ru" | "uk" | "be" | "bg" | "sr" | "kk" | "mk" | "mn" => (ScriptFamily::Cyrillic, false),
        "ar" | "fa" | "ur" => (ScriptFamily::Arabic, true),
        "he" | "iw" | "yi" => (ScriptFamily::Hebrew, true),
        "el" => (ScriptFamily::Greek, false),
        "hy" => (ScriptFamily::Armenian, false),
        "ka" => (ScriptFamily::Georgian, false),
        "th" => (ScriptFamily::Thai, false),
        "ko" => (ScriptFamily::Hangul, false),
        "zh" => (ScriptFamily::CjkPinyin, false),
        "ja" => (ScriptFamily::CjkRomaji, false),
        "en" | "de" | "fr" | "es" | "pt" | "it" | "pl" | "cs" | "sk" | "tr" | "nl" | "sv"
        | "no" | "da" | "fi" | "hu" | "ro" | "vi" | "id" | "hr" | "sl" | "lt" | "lv" | "et" => {
            (ScriptFamily::Latin, false)
        }
        _ => (ScriptFamily::Other, false),
    }
}
