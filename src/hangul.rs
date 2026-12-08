//! Offline romanization of Korean (Hangul) text: Revised Romanization of Korean, rule based, no data file.
//! Covers the sound changes across syllable borders that matter most for names and titles (linking, nasal
//! assimilation, liquid ㄹ, aspiration with ㅎ). Text outside the Hangul syllable block is kept as it is.

const BASE: u32 = 0xAC00;
const LAST: u32 = 0xD7A3;

// Initial consonants in Unicode order: ㄱ ㄲ ㄴ ㄷ ㄸ ㄹ ㅁ ㅂ ㅃ ㅅ ㅆ ㅇ ㅈ ㅉ ㅊ ㅋ ㅌ ㅍ ㅎ
const INI: [&str; 19] = ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
const I_G: u8 = 0;
const I_N: u8 = 2;
const I_D: u8 = 3;
const I_R: u8 = 5;
const I_M: u8 = 6;
const I_S: u8 = 9;
const I_NONE: u8 = 11;
const I_J: u8 = 12;
const I_H: u8 = 18;

// Vowels in Unicode order.
const VOW: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu", "ui", "i",
];

// Final consonants in Unicode order (0 = none):
// - ㄱ ㄲ ㄳ ㄴ ㄵ ㄶ ㄷ ㄹ ㄺ ㄻ ㄼ ㄽ ㄾ ㄿ ㅀ ㅁ ㅂ ㅄ ㅅ ㅆ ㅇ ㅈ ㅊ ㅋ ㅌ ㅍ ㅎ
/// How a final consonant sounds at the end of a word or before another consonant.
const FIN: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t",
];

/// A final consonant followed by a silent ㅇ: (what stays in this syllable, what moves on to start the next one).
const LINK: [(&str, &str); 28] = [
    ("", ""),
    ("", "g"),
    ("", "kk"),
    ("k", "s"),
    ("", "n"),
    ("n", "j"),
    ("", "n"),
    ("", "d"),
    ("", "r"),
    ("l", "g"),
    ("l", "m"),
    ("l", "b"),
    ("l", "s"),
    ("l", "t"),
    ("l", "p"),
    ("", "r"),
    ("", "m"),
    ("", "b"),
    ("p", "s"),
    ("", "s"),
    ("", "ss"),
    ("ng", ""),
    ("", "j"),
    ("", "ch"),
    ("", "k"),
    ("", "t"),
    ("", "p"),
    ("", ""),
];

const F_NONE: u8 = 0;
const F_NH: u8 = 6;
const F_LH: u8 = 15;
const F_H: u8 = 27;

#[derive(Clone, Copy)]
struct Syl {
    i: u8,
    v: u8,
    f: u8,
}

fn split(c: char) -> Option<Syl> {
    let n = c as u32;
    if !(BASE..=LAST).contains(&n) {
        return None;
    }
    let x = n - BASE;
    Some(Syl { i: (x / 588) as u8, v: ((x % 588) / 28) as u8, f: (x % 28) as u8 })
}

/// True when the text holds at least one Hangul syllable.
pub fn has(s: &str) -> bool {
    s.chars().any(|c| split(c).is_some())
}

/// How the final of `a` and the initial of `b` sound when `b` follows `a` in one word.
/// Returns (end of `a`, start of `b`).
fn join(a: Syl, b: Syl) -> (String, String) {
    let fin = FIN[a.f as usize];
    let ini = INI[b.i as usize];
    if a.f == F_NONE {
        return (String::new(), ini.to_string());
    }
    // linking: the final moves over to a syllable that starts with a silent ㅇ
    if b.i == I_NONE {
        let (stay, go) = LINK[a.f as usize];
        return (stay.to_string(), go.to_string());
    }
    // ㅎ final (also ㄶ, ㅀ) makes a following ㄱ ㄷ ㅈ aspirated, and is silent before ㄴ / ㅅ
    if matches!(a.f, F_H | F_NH | F_LH) {
        let keep = match a.f {
            F_NH => "n",
            F_LH => "l",
            _ => "",
        };
        let start = match b.i {
            I_G => "k",
            I_D => "t",
            I_J => "ch",
            I_S => "ss",
            I_N if a.f == F_H => "n",
            I_N if a.f == F_LH => "l",
            _ => ini,
        };
        return (keep.to_string(), start.to_string());
    }
    // a final k / t / p sound followed by ㅎ becomes aspirated: 축하 = chuka
    if b.i == I_H && matches!(fin, "k" | "t" | "p") {
        let start = match fin {
            "k" => "k",
            "t" => "t",
            _ => "p",
        };
        return (String::new(), start.to_string());
    }
    match (fin, b.i) {
        // liquid: ㄴ + ㄹ and ㄹ + ㄴ / ㄹ are read as ll
        ("n", I_R) | ("l", I_N) | ("l", I_R) => ("l".into(), "l".into()),
        // ㄹ after ㅁ / ㅇ is read as ㄴ
        ("m", I_R) | ("ng", I_R) => (fin.into(), "n".into()),
        // k / p before ㄹ: ㄹ turns into ㄴ, then nasal assimilation
        ("k", I_R) => ("ng".into(), "n".into()),
        ("p", I_R) => ("m".into(), "n".into()),
        // nasal assimilation before ㄴ / ㅁ
        ("k", I_N | I_M) => ("ng".into(), ini.into()),
        ("t", I_N | I_M) => ("n".into(), ini.into()),
        ("p", I_N | I_M) => ("m".into(), ini.into()),
        _ => (fin.into(), ini.into()),
    }
}

/// Romanizes one run of Hangul syllables (one word); the first letter is a capital.
fn word(syls: &[Syl]) -> String {
    let mut out = String::new();
    for (n, s) in syls.iter().enumerate() {
        let start = if n == 0 {
            INI[s.i as usize].to_string()
        } else {
            join(syls[n - 1], *s).1
        };
        out.push_str(&start);
        out.push_str(VOW[s.v as usize]);
        let end = match syls.get(n + 1) {
            Some(next) => join(*s, *next).0,
            None => FIN[s.f as usize].to_string(),
        };
        out.push_str(&end);
    }
    let mut c = out.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => out,
    }
}

/// Romanizes every run of Hangul syllables in the text; everything else stays as it is.
/// A Hangul word that touches Latin letters or digits gets a space so the two do not run together.
pub fn romanize(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    let mut run: Vec<Syl> = Vec::new();
    let flush = |run: &mut Vec<Syl>, out: &mut String| {
        if run.is_empty() {
            return;
        }
        if out.chars().last().is_some_and(|c| c.is_alphanumeric()) {
            out.push(' ');
        }
        out.push_str(&word(run));
        run.clear();
    };
    for c in s.chars() {
        match split(c) {
            Some(syl) => run.push(syl),
            None => {
                let had = !run.is_empty();
                flush(&mut run, &mut out);
                if had && c.is_alphanumeric() {
                    out.push(' ');
                }
                out.push(c);
            }
        }
    }
    flush(&mut run, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::romanize;

    #[test]
    fn words() {
        assert_eq!(romanize("사랑해"), "Saranghae");
        assert_eq!(romanize("한국어"), "Hangugeo");
        assert_eq!(romanize("신라"), "Silla");
        assert_eq!(romanize("종로"), "Jongno");
        assert_eq!(romanize("백마"), "Baengma");
        assert_eq!(romanize("좋고"), "Joko");
        assert_eq!(romanize("축하"), "Chuka");
        assert_eq!(romanize("닭"), "Dak");
        assert_eq!(romanize("밤편지"), "Bampyeonji");
        assert_eq!(romanize("아이유"), "Aiyu");
        assert_eq!(romanize("너의 의미"), "Neoui Uimi");
        assert_eq!(romanize("봄날 (Spring Day)"), "Bomnal (Spring Day)");
    }
}
