//! Offline romanization of Japanese into Hepburn romaji without macrons (long vowel marks dropped).
//! With the IPADIC dictionary (only one already installed is loaded, `jadict.rs`) the text is split into words and kanji get their
//! readings; without it only kana is converted and kanji stay as they are.
//! Text counts as Japanese when it holds kana. Han-only text is left to `chinese.rs`.
use lindera::dictionary::load_dictionary;
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;
use std::borrow::Cow;
use std::path::Path;
use std::sync::OnceLock;

static SEG: OnceLock<Segmenter> = OnceLock::new();

/// Loads the dictionary from its folder (once). False when it cannot be read.
pub fn load(dir: &Path) -> bool {
    if SEG.get().is_some() {
        return true;
    }
    match load_dictionary(&dir.to_string_lossy()) {
        Ok(d) => {
            let _ = SEG.set(Segmenter::new(Mode::Normal, d, None));
            true
        }
        Err(_) => false,
    }
}

pub fn has_dictionary() -> bool {
    SEG.get().is_some()
}

/// True when the text holds kana.
pub fn has(s: &str) -> bool {
    s.chars().any(crate::chinese::is_kana)
}

fn is_kanji(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// Hiragana to katakana (the dictionary readings are katakana, so the table below is katakana only).
fn to_kata(c: char) -> char {
    match c as u32 {
        0x3041..=0x3096 | 0x309D..=0x309E => char::from_u32(c as u32 + 0x60).unwrap_or(c),
        _ => c,
    }
}

/// Katakana syllables with a small ya / yu / yo / vowel after them.
fn pair(a: char, b: char) -> Option<&'static str> {
    Some(match (a, b) {
        ('キ', 'ャ') => "kya", ('キ', 'ュ') => "kyu", ('キ', 'ョ') => "kyo",
        ('ギ', 'ャ') => "gya", ('ギ', 'ュ') => "gyu", ('ギ', 'ョ') => "gyo",
        ('シ', 'ャ') => "sha", ('シ', 'ュ') => "shu", ('シ', 'ョ') => "sho", ('シ', 'ェ') => "she",
        ('ジ', 'ャ') => "ja", ('ジ', 'ュ') => "ju", ('ジ', 'ョ') => "jo", ('ジ', 'ェ') => "je",
        ('チ', 'ャ') => "cha", ('チ', 'ュ') => "chu", ('チ', 'ョ') => "cho", ('チ', 'ェ') => "che",
        ('ヂ', 'ャ') => "ja", ('ヂ', 'ュ') => "ju", ('ヂ', 'ョ') => "jo",
        ('ニ', 'ャ') => "nya", ('ニ', 'ュ') => "nyu", ('ニ', 'ョ') => "nyo",
        ('ヒ', 'ャ') => "hya", ('ヒ', 'ュ') => "hyu", ('ヒ', 'ョ') => "hyo",
        ('ビ', 'ャ') => "bya", ('ビ', 'ュ') => "byu", ('ビ', 'ョ') => "byo",
        ('ピ', 'ャ') => "pya", ('ピ', 'ュ') => "pyu", ('ピ', 'ョ') => "pyo",
        ('ミ', 'ャ') => "mya", ('ミ', 'ュ') => "myu", ('ミ', 'ョ') => "myo",
        ('リ', 'ャ') => "rya", ('リ', 'ュ') => "ryu", ('リ', 'ョ') => "ryo",
        ('フ', 'ァ') => "fa", ('フ', 'ィ') => "fi", ('フ', 'ェ') => "fe", ('フ', 'ォ') => "fo", ('フ', 'ュ') => "fyu",
        ('ヴ', 'ァ') => "va", ('ヴ', 'ィ') => "vi", ('ヴ', 'ェ') => "ve", ('ヴ', 'ォ') => "vo",
        ('テ', 'ィ') => "ti", ('テ', 'ュ') => "tyu", ('デ', 'ィ') => "di", ('デ', 'ュ') => "dyu",
        ('ト', 'ゥ') => "tu", ('ド', 'ゥ') => "du",
        ('ウ', 'ィ') => "wi", ('ウ', 'ェ') => "we", ('ウ', 'ォ') => "wo",
        ('ツ', 'ァ') => "tsa", ('ツ', 'ィ') => "tsi", ('ツ', 'ェ') => "tse", ('ツ', 'ォ') => "tso",
        ('イ', 'ェ') => "ye", ('ク', 'ァ') => "kwa", ('グ', 'ァ') => "gwa",
        ('ス', 'ィ') => "si", ('ズ', 'ィ') => "zi", ('ヴ', 'ュ') => "vyu", ('ク', 'ォ') => "kwo", ('グ', 'ォ') => "gwo",
        _ => return None,
    })
}

fn single(c: char) -> Option<&'static str> {
    Some(match c {
        'ア' | 'ァ' => "a", 'イ' | 'ィ' => "i", 'ウ' | 'ゥ' => "u", 'エ' | 'ェ' => "e", 'オ' | 'ォ' => "o",
        'カ' | 'ヵ' => "ka", 'キ' => "ki", 'ク' => "ku", 'ケ' | 'ヶ' => "ke", 'コ' => "ko",
        'ガ' => "ga", 'ギ' => "gi", 'グ' => "gu", 'ゲ' => "ge", 'ゴ' => "go",
        'サ' => "sa", 'シ' => "shi", 'ス' => "su", 'セ' => "se", 'ソ' => "so",
        'ザ' => "za", 'ジ' => "ji", 'ズ' => "zu", 'ゼ' => "ze", 'ゾ' => "zo",
        'タ' => "ta", 'チ' => "chi", 'ツ' => "tsu", 'テ' => "te", 'ト' => "to",
        'ダ' => "da", 'ヂ' => "ji", 'ヅ' => "zu", 'デ' => "de", 'ド' => "do",
        'ナ' => "na", 'ニ' => "ni", 'ヌ' => "nu", 'ネ' => "ne", 'ノ' => "no",
        'ハ' => "ha", 'ヒ' => "hi", 'フ' => "fu", 'ヘ' => "he", 'ホ' => "ho",
        'バ' => "ba", 'ビ' => "bi", 'ブ' => "bu", 'ベ' => "be", 'ボ' => "bo",
        'パ' => "pa", 'ピ' => "pi", 'プ' => "pu", 'ペ' => "pe", 'ポ' => "po",
        'マ' => "ma", 'ミ' => "mi", 'ム' => "mu", 'メ' => "me", 'モ' => "mo",
        'ヤ' | 'ャ' => "ya", 'ユ' | 'ュ' => "yu", 'ヨ' | 'ョ' => "yo",
        'ラ' => "ra", 'リ' => "ri", 'ル' => "ru", 'レ' => "re", 'ロ' => "ro",
        'ワ' | 'ヮ' => "wa", 'ヰ' => "i", 'ヱ' => "e", 'ヲ' => "o", 'ン' => "n", 'ヴ' => "vu",
        _ => return None,
    })
}

/// Kana to romaji. Small tsu doubles the next consonant (ch -> tch), the long vowel mark is dropped,
/// anything that is not kana is copied as it is.
pub fn kana(s: &str) -> String {
    let cs: Vec<char> = s.chars().map(to_kata).collect();
    let mut out = String::with_capacity(s.len());
    let mut double = false;
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == 'ッ' {
            double = true;
            i += 1;
            continue;
        }
        if c == 'ー' {
            i += 1;
            continue;
        }
        let (syl, used) = match cs.get(i + 1).and_then(|&n| pair(c, n)) {
            Some(p) => (Some(p), 2),
            None => (single(c), 1),
        };
        match syl {
            Some(r) => {
                if c == 'ン' && cs.get(i + 1).and_then(|&n| pair(n, *cs.get(i + 2).unwrap_or(&' ')).or_else(|| single(n))).is_some_and(|nx| nx.starts_with(['a', 'i', 'u', 'e', 'o', 'y'])) {
                    out.push_str("n'"); // しんいち = shin'ichi, ほんや = hon'ya (not shinichi / honya)
                    double = false;
                    i += used;
                    continue;
                }
                if double {
                    if r.starts_with("ch") {
                        out.push('t');
                    } else if let Some(f) = r.chars().next().filter(|f| !"aeiou".contains(*f)) {
                        out.push(f);
                    }
                }
                out.push_str(r);
            }
            None => {
                if double {
                    out.push('\''); // small tsu before a non-kana: keep a trace of the stop
                }
                out.push(c);
            }
        }
        double = false;
        i += used;
    }
    if double {
        out.push('\'');
    }
    out
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// True when a word is written straight after the previous one (verb endings, auxiliary verbs, "te" particles).
fn glued(pos: &[&str]) -> bool {
    let p0 = pos.first().copied().unwrap_or("");
    let p1 = pos.get(1).copied().unwrap_or("");
    p0 == "助動詞" || (p0 == "動詞" && matches!(p1, "接尾" | "非自立")) || (p0 == "助詞" && p1 == "接続助詞") || (p0 == "名詞" && p1 == "接尾")
}

/// Particles and auxiliaries stay lower case; every other word starts with a capital.
fn small(pos: &[&str]) -> bool {
    matches!(pos.first().copied().unwrap_or(""), "助詞" | "助動詞")
}

fn has_letters(s: &str) -> bool {
    s.chars().any(|c| c.is_alphanumeric())
}

/// Romanizes Japanese text. Text without kana is returned unchanged unless `force` (the song is known to be Japanese,
/// so kanji-only text is Japanese too).
pub fn romanize(s: &str, force: bool) -> String {
    if !has(s) && !(force && SEG.get().is_some() && s.chars().any(is_kanji)) {
        return s.to_string();
    }
    let Some(seg) = SEG.get() else {
        return cap(&kana(s));
    };
    let Ok(mut tokens) = seg.segment(Cow::Borrowed(s)) else {
        return cap(&kana(s));
    };
    let mut out = String::with_capacity(s.len() * 2);
    let mut first = true;
    let mut last_end = 0usize; // byte end of the previous token in `s`, to keep the spaces of the original
    for t in tokens.iter_mut() {
        let surface = t.surface.to_string();
        let start = t.byte_start;
        let det: Vec<String> = t.details().iter().map(|d| d.to_string()).collect();
        let pos: Vec<&str> = det.iter().map(String::as_str).collect();
        let gap = s.get(last_end..start).unwrap_or("");
        last_end = t.byte_end;
        let japanese = surface.chars().any(|c| crate::chinese::is_kana(c) || is_kanji(c));
        let text = if japanese {
            // field 8 = pronunciation (particles は / へ / を read as wa / e / o), field 7 = reading
            let read = pos.get(8).or(pos.get(7)).copied().filter(|r| *r != "*" && !r.is_empty());
            kana(read.unwrap_or(&surface))
        } else {
            surface.clone()
        };
        if text.is_empty() {
            continue;
        }
        let word_start = !(japanese && glued(&pos)) || first;
        if !gap.is_empty() {
            out.push_str(gap);
        } else if word_start && !first && (japanese || has_letters(&text)) && out.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '\'') {
            out.push(' ');
        }
        let text = if japanese && word_start && (first || !small(&pos)) { cap(&text) } else { text };
        out.push_str(&text);
        first = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_only() {
        assert_eq!(kana("さくら"), "sakura");
        assert_eq!(kana("きっと"), "kitto");
        assert_eq!(kana("マッチ"), "matchi");
        assert_eq!(kana("しょうねん"), "shounen");
        assert_eq!(kana("トーキョー"), "tokyo");
        assert_eq!(kana("ファンタジー"), "fantaji");
        assert_eq!(kana("ティーン"), "tin");
    }
}
