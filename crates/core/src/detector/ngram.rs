//! Zero-copy reader for Layo's compact `LYO1` binary language models (~20-32 KB/language).
//! Performs O(log N) binary search directly on `&[u8]` with zero heap allocations.

const MAGIC: &[u8; 4] = b"LYO1";
const HEADER_LEN: usize = 16;

/// FNV-1a 32-bit hash (must match `tools/build_lang_packs.py` byte-for-byte).
#[inline]
pub fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Folded 24-bit FNV-1a hash for compact trigram entries.
#[inline]
pub fn fnv1a_24(bytes: &[u8]) -> u32 {
    let h = fnv1a_32(bytes);
    (h ^ (h >> 24)) & 0x00FF_FFFF
}

/// Zero-copy view over a `LYO1` binary language pack.
#[derive(Clone, Copy, Debug)]
pub struct LangModel<'a> {
    data: &'a [u8],
    pub script_kind: u8,
    pub is_rtl: bool,
    pub lang_code: [u8; 4],
    trigram_count: usize,
    short_word_count: usize,
}

impl<'a> LangModel<'a> {
    /// Parse and validate a `LYO1` binary slice without allocating.
    pub fn from_bytes(data: &'a [u8]) -> Option<Self> {
        if data.len() < HEADER_LEN || &data[0..4] != MAGIC || data[4] != 1 {
            return None;
        }
        let script_kind = data[5];
        let is_rtl = (data[6] & 1) != 0;
        let mut lang_code = [0u8; 4];
        lang_code.copy_from_slice(&data[8..12]);
        let trigram_count = u16::from_le_bytes([data[12], data[13]]) as usize;
        let short_word_count = u16::from_le_bytes([data[14], data[15]]) as usize;

        let expected_len = HEADER_LEN + trigram_count * 4 + short_word_count * 4;
        if data.len() < expected_len {
            return None;
        }

        Some(Self {
            data,
            script_kind,
            is_rtl,
            lang_code,
            trigram_count,
            short_word_count,
        })
    }

    pub fn lang_str(&self) -> &str {
        let end = self.lang_code.iter().position(|&b| b == 0).unwrap_or(4);
        core::str::from_utf8(&self.lang_code[..end]).unwrap_or("")
    }

    /// Look up a quantized trigram score `[1..=255]`, or `None` if absent.
    pub fn trigram_score(&self, tri_utf8: &[u8]) -> Option<u8> {
        if self.trigram_count == 0 {
            return None;
        }
        let target_hash = fnv1a_24(tri_utf8);
        let base = HEADER_LEN;
        let mut lo = 0usize;
        let mut hi = self.trigram_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = base + mid * 4;
            let entry = u32::from_le_bytes([
                self.data[off],
                self.data[off + 1],
                self.data[off + 2],
                self.data[off + 3],
            ]);
            let h = entry >> 8;
            if h == target_hash {
                return Some((entry & 0xFF) as u8);
            } else if h < target_hash {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// Returns true if `word_lower` is in the model's high-frequency short-word table.
    pub fn has_short_word(&self, word_lower: &str) -> bool {
        if self.short_word_count == 0 {
            return false;
        }
        let target = fnv1a_32(word_lower.as_bytes());
        let base = HEADER_LEN + self.trigram_count * 4;
        let mut lo = 0usize;
        let mut hi = self.short_word_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = base + mid * 4;
            let val = u32::from_le_bytes([
                self.data[off],
                self.data[off + 1],
                self.data[off + 2],
                self.data[off + 3],
            ]);
            if val == target {
                return true;
            } else if val < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        false
    }

    /// Compute normalized trigram likelihood score for a word (range roughly `-20.0 .. +40.0`).
    /// Uses `^` and `$` word-boundary sentinels, matching `build_lang_packs.py`.
    pub fn score_word(&self, word: &str) -> f32 {
        let lower = word.to_lowercase();
        let mut chars = ['\0'; 52];
        let mut n = 0usize;
        chars[n] = '^';
        n += 1;
        for ch in lower.chars() {
            if n >= 50 {
                break;
            }
            chars[n] = ch;
            n += 1;
        }
        chars[n] = '$';
        n += 1;

        if n < 3 {
            return -20.0;
        }

        let mut total = 0.0f32;
        let mut count = 0usize;
        let mut tri_buf = [0u8; 16];

        for i in 0..=(n - 3) {
            let mut pos = 0usize;
            for j in 0..3 {
                let s = chars[i + j].encode_utf8(&mut tri_buf[pos..]);
                pos += s.len();
            }
            match self.trigram_score(&tri_buf[..pos]) {
                Some(q) => {
                    // Map quantized [1..255] -> [+2.0 .. +28.0]
                    total += 2.0 + (q as f32 / 255.0) * 26.0;
                }
                None => {
                    // Unseen trigram penalty
                    total -= 12.0;
                }
            }
            count += 1;
        }

        let mut mean = total / (count as f32);

        // Short-word dictionary boost (crucial for 2-5 char words like `to`, `in`, `ok`, `да`, `не`)
        let char_len = n - 2;
        if (2..=6).contains(&char_len) && self.has_short_word(&lower) {
            mean += 32.0;
        }

        mean
    }
}
