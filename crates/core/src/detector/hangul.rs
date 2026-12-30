//! Compact Unicode Hangul 2-bulsik (두벌식) Jamo -> Syllable composer.
//! Converts compatibility Jamo sequences (e.g. `ㅇㅏㄴㄴㅕㅇ` from typing `dkssud`)
//! into composed Hangul syllables (`안녕`) with zero dictionary overhead.

const HANGUL_BASE: u32 = 0xAC00;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;

// Leading consonants (Choseong, 19)
const CHOSEONG: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ',
    'ㅌ', 'ㅍ', 'ㅎ',
];

// Vowels (Jungseong, 21)
const JUNGSEONG: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ',
    'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];

// Trailing consonants (Jongseong, 28, index 0 = none)
const JONGSEONG: [char; 28] = [
    '\0', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ',
    'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

fn choseong_idx(c: char) -> Option<u32> {
    CHOSEONG.iter().position(|&x| x == c).map(|i| i as u32)
}

fn jungseong_idx(c: char) -> Option<u32> {
    JUNGSEONG.iter().position(|&x| x == c).map(|i| i as u32)
}

fn jongseong_idx(c: char) -> Option<u32> {
    JONGSEONG
        .iter()
        .skip(1)
        .position(|&x| x == c)
        .map(|i| (i + 1) as u32)
}

fn combine_vowel(v1: u32, v2: u32) -> Option<u32> {
    match (JUNGSEONG[v1 as usize], JUNGSEONG[v2 as usize]) {
        ('ㅗ', 'ㅏ') => jungseong_idx('ㅘ'),
        ('ㅗ', 'ㅐ') => jungseong_idx('ㅙ'),
        ('ㅗ', 'ㅣ') => jungseong_idx('ㅚ'),
        ('ㅜ', 'ㅓ') => jungseong_idx('ㅝ'),
        ('ㅜ', 'ㅔ') => jungseong_idx('ㅞ'),
        ('ㅜ', 'ㅣ') => jungseong_idx('ㅟ'),
        ('ㅡ', 'ㅣ') => jungseong_idx('ㅢ'),
        _ => None,
    }
}

fn combine_jongseong(t1: u32, t2_char: char) -> Option<u32> {
    match (JONGSEONG[t1 as usize], t2_char) {
        ('ㄱ', 'ㅅ') => jongseong_idx('ㄳ'),
        ('ㄴ', 'ㅈ') => jongseong_idx('ㄵ'),
        ('ㄴ', 'ㅎ') => jongseong_idx('ㄶ'),
        ('ㄹ', 'ㄱ') => jongseong_idx('ㄺ'),
        ('ㄹ', 'ㅁ') => jongseong_idx('ㄻ'),
        ('ㄹ', 'ㅂ') => jongseong_idx('ㄼ'),
        ('ㄹ', 'ㅅ') => jongseong_idx('ㄽ'),
        ('ㄹ', 'ㅌ') => jongseong_idx('ㄾ'),
        ('ㄹ', 'ㅍ') => jongseong_idx('ㄿ'),
        ('ㄹ', 'ㅎ') => jongseong_idx('ㅀ'),
        ('ㅂ', 'ㅅ') => jongseong_idx('ㅄ'),
        _ => None,
    }
}

fn split_jongseong(t: u32) -> Option<(u32, char)> {
    match JONGSEONG[t as usize] {
        'ㄳ' => Some((jongseong_idx('ㄱ')?, 'ㅅ')),
        'ㄵ' => Some((jongseong_idx('ㄴ')?, 'ㅈ')),
        'ㄶ' => Some((jongseong_idx('ㄴ')?, 'ㅎ')),
        'ㄺ' => Some((jongseong_idx('ㄹ')?, 'ㄱ')),
        'ㄻ' => Some((jongseong_idx('ㄹ')?, 'ㅁ')),
        'ㄼ' => Some((jongseong_idx('ㄹ')?, 'ㅂ')),
        'ㄽ' => Some((jongseong_idx('ㄹ')?, 'ㅅ')),
        'ㄾ' => Some((jongseong_idx('ㄹ')?, 'ㅌ')),
        'ㄿ' => Some((jongseong_idx('ㄹ')?, 'ㅍ')),
        'ㅀ' => Some((jongseong_idx('ㄹ')?, 'ㅎ')),
        'ㅄ' => Some((jongseong_idx('ㅂ')?, 'ㅅ')),
        _ => None,
    }
}

fn emit_syllable(l: u32, v: u32, t: u32) -> char {
    char::from_u32(HANGUL_BASE + (l * V_COUNT + v) * T_COUNT + t).unwrap_or('\u{FFFD}')
}

/// Compose a sequence of Korean compatibility Jamo characters into Hangul syllables.
pub fn compose_jamo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cur_l: Option<u32> = None;
    let mut cur_v: Option<u32> = None;
    let mut cur_t: Option<u32> = None;

    let flush = |out: &mut String, l: &mut Option<u32>, v: &mut Option<u32>, t: &mut Option<u32>| {
        match (*l, *v, *t) {
            (Some(li), Some(vi), Some(ti)) => out.push(emit_syllable(li, vi, ti)),
            (Some(li), Some(vi), None) => out.push(emit_syllable(li, vi, 0)),
            (Some(li), None, None) => out.push(CHOSEONG[li as usize]),
            _ => {}
        }
        *l = None;
        *v = None;
        *t = None;
    };

    for ch in input.chars() {
        if let Some(v_idx) = jungseong_idx(ch) {
            match (cur_l, cur_v, cur_t) {
                (Some(_), None, None) => {
                    cur_v = Some(v_idx);
                }
                (Some(_), Some(v1), None) => {
                    if let Some(combined) = combine_vowel(v1, v_idx) {
                        cur_v = Some(combined);
                    } else {
                        flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                        out.push(ch);
                    }
                }
                (Some(l1), Some(v1), Some(t1)) => {
                    // Move trailing consonant (or second half of compound jongseong) to next syllable's initial!
                    if let Some((t_remain, next_l_char)) = split_jongseong(t1) {
                        out.push(emit_syllable(l1, v1, t_remain));
                        cur_l = choseong_idx(next_l_char);
                        cur_v = Some(v_idx);
                        cur_t = None;
                    } else if let Some(next_l) = choseong_idx(JONGSEONG[t1 as usize]) {
                        out.push(emit_syllable(l1, v1, 0));
                        cur_l = Some(next_l);
                        cur_v = Some(v_idx);
                        cur_t = None;
                    } else {
                        flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                        out.push(ch);
                    }
                }
                _ => {
                    flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                    out.push(ch);
                }
            }
        } else if let Some(l_idx) = choseong_idx(ch) {
            match (cur_l, cur_v, cur_t) {
                (None, None, None) => {
                    cur_l = Some(l_idx);
                }
                (Some(_), Some(_), None) => {
                    if let Some(t_idx) = jongseong_idx(ch) {
                        cur_t = Some(t_idx);
                    } else {
                        flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                        cur_l = Some(l_idx);
                    }
                }
                (Some(_), Some(_), Some(t1)) => {
                    if let Some(combined) = combine_jongseong(t1, ch) {
                        cur_t = Some(combined);
                    } else {
                        flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                        cur_l = Some(l_idx);
                    }
                }
                _ => {
                    flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
                    cur_l = Some(l_idx);
                }
            }
        } else {
            flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
            out.push(ch);
        }
    }

    flush(&mut out, &mut cur_l, &mut cur_v, &mut cur_t);
    out
}

/// Convert standard English QWERTY letters directly to Korean 2-bulsik Jamo and compose syllables.
/// Useful for fallback & testing when an OS doesn't expose Jamo via `ToUnicodeEx`.
pub fn qwerty_to_hangul(ascii: &str) -> String {
    let mut jamo = String::with_capacity(ascii.len() * 3);
    for ch in ascii.chars() {
        let mapped = match ch {
            'q' => 'ㅂ', 'Q' => 'ㅃ',
            'w' => 'ㅈ', 'W' => 'ㅉ',
            'e' => 'ㄷ', 'E' => 'ㄸ',
            'r' => 'ㄱ', 'R' => 'ㄲ',
            't' => 'ㅅ', 'T' => 'ㅆ',
            'y' | 'Y' => 'ㅛ',
            'u' | 'U' => 'ㅕ',
            'i' | 'I' => 'ㅑ',
            'o' => 'ㅐ', 'O' => 'ㅒ',
            'p' => 'ㅔ', 'P' => 'ㅖ',
            'a' | 'A' => 'ㅁ',
            's' | 'S' => 'ㄴ',
            'd' | 'D' => 'ㅇ',
            'f' | 'F' => 'ㄹ',
            'g' | 'G' => 'ㅎ',
            'h' | 'H' => 'ㅗ',
            'j' | 'J' => 'ㅓ',
            'k' | 'K' => 'ㅏ',
            'l' | 'L' => 'ㅣ',
            'z' | 'Z' => 'ㅋ',
            'x' | 'X' => 'ㅌ',
            'c' | 'C' => 'ㅊ',
            'v' | 'V' => 'ㅍ',
            'b' | 'B' => 'ㅠ',
            'n' | 'N' => 'ㅜ',
            'm' | 'M' => 'ㅡ',
            other => other,
        };
        jamo.push(mapped);
    }
    compose_jamo(&jamo)
}
