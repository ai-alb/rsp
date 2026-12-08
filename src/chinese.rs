//! Offline romanization of Chinese (Han characters) into toneless Hanyu Pinyin, one syllable per character, using the
//! character table of the `pinyin` crate. A character with several readings gets its most common one (no word context).
//! Text that also holds Japanese kana is left alone: that is Japanese, not Chinese.
use pinyin::ToPinyin;

/// Han characters: CJK Unified Ideographs, extension A, compatibility ideographs and the supplementary planes.
fn is_han(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F | 0x30000..=0x323AF)
}

/// Hiragana, katakana and their half-width / phonetic extension forms.
pub fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3041..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

/// True when the text has Han characters and no kana.
pub fn has(s: &str) -> bool {
    s.chars().any(is_han) && !s.chars().any(is_kana)
}

fn syllable(c: char) -> Option<String> {
    let p = c.to_pinyin()?.plain();
    let mut it = p.chars();
    let first = it.next()?;
    Some(first.to_uppercase().chain(it).collect())
}

/// Romanizes the Han characters of the text, one capitalised syllable per character, separated by spaces.
/// Everything else stays as it is. Text with kana is returned unchanged.
pub fn romanize(s: &str) -> String {
    if !has(s) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() * 2);
    let mut prev_alnum = false; // the last thing written was a letter or digit (needs a space before a syllable)
    let mut prev_syl = false; // the last thing written was a pinyin syllable
    for c in s.chars() {
        match is_han(c).then(|| syllable(c)).flatten() {
            Some(syl) => {
                if prev_alnum {
                    out.push(' ');
                }
                out.push_str(&syl);
                prev_alnum = true;
                prev_syl = true;
            }
            None => {
                if prev_syl && c.is_alphanumeric() {
                    out.push(' ');
                }
                out.push(c);
                prev_alnum = c.is_alphanumeric();
                prev_syl = false;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::romanize;

    #[test]
    fn words() {
        assert_eq!(romanize("周杰伦"), "Zhou Jie Lun");
        assert_eq!(romanize("青花瓷"), "Qing Hua Ci");
        assert_eq!(romanize("Jay 周杰伦"), "Jay Zhou Jie Lun");
        assert_eq!(romanize("稻香(Live)"), "Dao Xiang(Live)");
        assert_eq!(romanize("千本桜 です"), "千本桜 です");
    }
}
