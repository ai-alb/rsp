//! Offline romanization of Chinese (Han characters) into toneless Hanyu Pinyin using the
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

/// Common single-character surnames (simplified and traditional).
const SURNAMES: &str = "王李张張刘劉陈陳杨楊黄黃赵趙吴吳周徐孙孫马馬朱胡郭何高林罗羅郑鄭梁谢謝宋唐许許韩韓冯馮邓鄧曹彭曾肖萧蕭田董袁潘于蒋蔣蔡余杜叶葉程苏蘇魏吕呂丁任沈姚卢盧姜崔钟鍾谭譚陆陸汪范金石廖贾賈夏韦韋付方白邹鄒孟熊秦邱江尹薛闫閆段雷侯龙龍史陶黎贺賀顾顧毛郝龚龔邵万萬钱錢严嚴覃武戴莫孔向汤湯";

/// Surnames that also start many common two-character words (`高原`, `金属`, `白色`, `石头`, `方法`). A two-character run that starts
/// with one of them is read as a word, not as `Surname Given`. Runs of three or more characters are not affected.
const WORDY_SURNAMES: &str = "高金白石方黄黃马馬田于於何万萬张張夏毛段雷龙龍黎范範任程付余许許周史江";

/// Compound surnames.
const SURNAMES2: &[&str] = &[
    "欧阳", "歐陽", "司马", "司馬", "上官", "诸葛", "諸葛", "东方", "東方", "慕容", "令狐", "皇甫", "尉迟", "尉遲", "公孙", "公孫", "长孙", "長孫",
    "宇文", "司徒", "夏侯", "轩辕", "軒轅", "独孤", "獨孤", "南宫", "南宮", "西门", "西門",
];

/// Pinyin of one character with no capital letter.
fn plain(c: char) -> Option<String> {
    c.to_pinyin().map(|p| p.plain().to_string())
}

/// Writes syllables as one word: capital first letter, apostrophe before a syllable that starts with a, e or o.
fn word(chars: &[char]) -> Option<String> {
    let mut out = String::new();
    for &c in chars {
        let syl = plain(c)?;
        if !out.is_empty() && syl.starts_with(['a', 'e', 'o']) {
            out.push('\'');
        }
        out.push_str(&syl);
    }
    let mut it = out.chars();
    let first = it.next()?;
    Some(first.to_uppercase().chain(it).collect())
}

/// One run of Han characters. A person's name (surname from the list, then a 1-2 character given name) becomes
/// `Surname Given` (`周杰伦` -> `Zhou Jielun`, `李白` -> `Li Bai`; not `白色`, see `WORDY_SURNAMES`). Anything else is joined into words of two
/// characters (`五月天` -> `Wuyuetian`).
fn run(chars: &[char]) -> Option<String> {
    let n = chars.len();
    let sur_len = if n >= 3 && n <= 4 && SURNAMES2.contains(&chars[..2].iter().collect::<String>().as_str()) {
        2
    } else if (2..=3).contains(&n) && SURNAMES.contains(chars[0]) && !(n == 2 && WORDY_SURNAMES.contains(chars[0])) {
        1
    } else {
        0
    };
    if sur_len > 0 {
        return Some(format!("{} {}", word(&chars[..sur_len])?, word(&chars[sur_len..])?));
    }
    let mut parts = Vec::new();
    let mut i = 0;
    while i < n {
        let end = if n - i == 3 { n } else { (i + 2).min(n) }; // never leave a single character alone
        parts.push(word(&chars[i..end])?);
        i = end;
    }
    Some(parts.join(" "))
}

/// Romanizes the Han characters of the text into pinyin without tones: names as `Surname Given`, other runs in words
/// of two characters. Everything else stays as it is. Text with kana is returned unchanged.
pub fn romanize(s: &str) -> String {
    if !has(s) {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() * 2);
    let mut i = 0;
    let mut prev_alnum = false; // the last thing written was a letter or digit (needs a space before a Han run)
    let mut prev_han = false; // the last thing written was romanized Han text
    while i < chars.len() {
        let c = chars[i];
        if is_han(c) {
            let mut j = i;
            while j < chars.len() && is_han(chars[j]) {
                j += 1;
            }
            match run(&chars[i..j]) {
                Some(t) => {
                    if prev_alnum {
                        out.push(' ');
                    }
                    out.push_str(&t);
                    prev_alnum = true;
                    prev_han = true;
                }
                None => {
                    out.extend(&chars[i..j]); // characters the table does not know stay
                    prev_alnum = true;
                    prev_han = false;
                }
            }
            i = j;
        } else {
            if prev_han && c.is_alphanumeric() {
                out.push(' ');
            }
            out.push(c);
            prev_alnum = c.is_alphanumeric();
            prev_han = false;
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::romanize;

    #[test]
    fn words() {
        assert_eq!(romanize("周杰伦"), "Zhou Jielun");
        assert_eq!(romanize("李白"), "Li Bai");
        assert_eq!(romanize("张学友"), "Zhang Xueyou");
        assert_eq!(romanize("欧阳娜娜"), "Ouyang Nana");
        assert_eq!(romanize("五月天"), "Wuyuetian");
        assert_eq!(romanize("西安"), "Xi'an");
        assert_eq!(romanize("Jay 周杰伦"), "Jay Zhou Jielun");
        assert_eq!(romanize("稻香(Live)"), "Daoxiang(Live)");
        assert_eq!(romanize("千本桜 です"), "千本桜 です");
    }
}
