//! Compact (< 5 KB) Pinyin and Romaji syllable validators for CJK IME handoff.
//! Instead of embedding a 50 MB Chinese/Japanese dictionary, Layo detects valid
//! multi-syllable Pinyin / Romaji chains (that are not English words) and hands
//! them off cleanly to the OS's native Chinese/Japanese IME.

/// Standard Mandarin Pinyin syllables (sorted for binary search, ~405 valid syllables).
const PINYIN_SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao",
    "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi", "bian", "biao", "bie", "bin", "bing", "bo", "bu",
    "ca", "cai", "can", "cang", "cao", "ce", "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong", "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo",
    "da", "dai", "dan", "dang", "dao", "de", "dei", "den", "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui", "dun", "duo",
    "e", "ei", "en", "eng", "er",
    "fa", "fan", "fang", "fei", "fen", "feng", "fo", "fou", "fu",
    "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou", "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui", "hun", "huo",
    "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan", "jue", "jun",
    "ka", "kai", "kan", "kang", "kao", "ke", "ken", "keng", "kong", "kou", "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo",
    "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu", "long", "lou", "lu", "luan", "lue", "lun", "luo", "lv",
    "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou", "mu",
    "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang", "niao", "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nue", "nuo", "nv",
    "o", "ou",
    "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin", "ping", "po", "pou", "pu",
    "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu", "quan", "que", "qun",
    "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru", "rua", "ruan", "rui", "run", "ruo",
    "sa", "sai", "san", "sang", "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan", "sui", "sun", "suo",
    "ta", "tai", "tan", "tang", "tao", "te", "teng", "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun", "tuo",
    "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu",
    "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui", "zun", "zuo",
];

/// Standard Japanese Hepburn/Kunrei Romaji morae (sorted for binary search).
const ROMAJI_MORAE: &[&str] = &[
    "a", "ba", "be", "bi", "bo", "bu", "bya", "byo", "byu",
    "cha", "chi", "cho", "chu",
    "da", "de", "di", "do", "du",
    "e", "fu",
    "ga", "ge", "gi", "go", "gu", "gya", "gyo", "gyu",
    "ha", "he", "hi", "ho", "hu", "hya", "hyo", "hyu",
    "i", "ja", "ji", "jo", "ju",
    "ka", "ke", "ki", "ko", "ku", "kya", "kyo", "kyu",
    "ma", "me", "mi", "mo", "mu", "mya", "myo", "myu",
    "n", "na", "ne", "ni", "nn", "no", "nu", "nya", "nyo", "nyu",
    "o",
    "pa", "pe", "pi", "po", "pu", "pya", "pyo", "pyu",
    "ra", "re", "ri", "ro", "ru", "rya", "ryo", "ryu",
    "sa", "se", "sha", "shi", "sho", "shu", "si", "so", "su",
    "ta", "te", "ti", "to", "tsu", "tu",
    "u", "wa", "wo",
    "ya", "yo", "yu",
    "za", "ze", "zi", "zo", "zu",
];

/// Returns the number of valid Pinyin syllables if `s` can be completely segmented
/// into >= 2 Pinyin syllables (e.g. `nihao` -> Some(2), `woaini` -> Some(3)).
pub fn segment_pinyin(s: &str) -> Option<usize> {
    if s.len() < 4 || !s.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let n = s.len();
    // DP: dp[i] = min syllables to cover s[0..i] (0 = unreachable)
    let mut dp = [0u8; 65];
    if n > 64 {
        return None;
    }
    for i in 0..n {
        if i > 0 && dp[i] == 0 {
            continue;
        }
        let max_end = (i + 6).min(n);
        for end in (i + 1)..=max_end {
            if PINYIN_SYLLABLES.binary_search(&&s[i..end]).is_ok() {
                let next_count = dp[i].saturating_add(1);
                if dp[end] == 0 || next_count < dp[end] {
                    dp[end] = next_count;
                }
            }
        }
    }
    let count = dp[n] as usize;
    if count >= 2 {
        Some(count)
    } else {
        None
    }
}

/// Returns the number of valid Japanese Romaji morae if `s` completely segments
/// into >= 3 morae (handling sokuon geminate consonants like `kk`, `tt`, `pp`, `ss`).
pub fn segment_romaji(s: &str) -> Option<usize> {
    if s.len() < 5 || !s.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let n = s.len();
    if n > 64 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut dp = [0u8; 65];
    for i in 0..n {
        if i > 0 && dp[i] == 0 {
            continue;
        }
        // Sokuon (double consonant like `kk`, `tt`, `ss`, `pp`, `cc`)
        if i + 1 < n && bytes[i] == bytes[i + 1] && matches!(bytes[i], b'k' | b't' | b's' | b'p' | b'c') {
            let next_count = dp[i].saturating_add(1);
            if dp[i + 1] == 0 || next_count < dp[i + 1] {
                dp[i + 1] = next_count;
            }
        }
        let max_end = (i + 3).min(n);
        for end in (i + 1)..=max_end {
            if ROMAJI_MORAE.binary_search(&&s[i..end]).is_ok() {
                let next_count = dp[i].saturating_add(1);
                if dp[end] == 0 || next_count < dp[end] {
                    dp[end] = next_count;
                }
            }
        }
    }
    let count = dp[n] as usize;
    if count >= 3 {
        Some(count)
    } else {
        None
    }
}
