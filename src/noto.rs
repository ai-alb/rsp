// Noto fonts for Indian scripts and CJK. Windows draws some of these scripts badly (Malayalam): the app offers to download Noto Sans once.
// The files are saved in a folder of the app; the user installs them in Windows (right-click, Install) and restarts. `appstyle.rs` loads
// every file found in the Windows font folders. Nothing is written into Windows by the app.
use std::path::PathBuf;
use std::time::Duration;

const UA: &str = "rsmus/5.79";

pub struct Face {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64, // exact length of the file at the pinned commit: a different length is a wrong download
}

// Indic: notofonts/notofonts.github.io at a pinned commit (never `main`: the files must not change under the size check).
macro_rules! indic {
    ($s:literal, $n:literal) => {
        Face {
            file: concat!("NotoSans", $s, "-Regular.ttf"),
            url: concat!(
                "https://raw.githubusercontent.com/notofonts/notofonts.github.io/848a0ea51c22070ebab421c9a5d4a7cf17ecca36/fonts/NotoSans",
                $s,
                "/unhinted/ttf/NotoSans",
                $s,
                "-Regular.ttf"
            ),
            size: $n,
        }
    };
}

// CJK: notofonts/noto-cjk subset `.otf` at a pinned commit (common characters of one language each).
macro_rules! cjk {
    ($l:literal, $n:literal) => {
        Face {
            file: concat!("NotoSans", $l, "-Regular.otf"),
            url: concat!(
                "https://raw.githubusercontent.com/notofonts/noto-cjk/f8d157532fbfaeda587e826d4cd5b21a49186f7c/Sans/SubsetOTF/",
                $l,
                "/NotoSans",
                $l,
                "-Regular.otf"
            ),
            size: $n,
        }
    };
}

/// Number of Indic faces at the start of `FACES`. Their order is the order of the Unicode blocks from U+0900 in steps of 0x80
/// (`needed` computes the index from the character).
pub const N_INDIC: usize = 10;

/// The first `N_INDIC` entries: Devanagari, Bengali, Gurmukhi, Gujarati, Oriya, Tamil, Telugu, Kannada, Malayalam, Sinhala. Then CJK:
/// SC first (Han shapes: the same order as the Windows fonts, Chinese first), JP, KR, TC.
pub static FACES: [Face; 14] = [
    indic!("Devanagari", 184228),
    indic!("Bengali", 103704),
    indic!("Gurmukhi", 35956),
    indic!("Gujarati", 142760),
    indic!("Oriya", 131216),
    indic!("Tamil", 46600),
    indic!("Telugu", 165212),
    indic!("Kannada", 135488),
    indic!("Malayalam", 77312),
    indic!("Sinhala", 90296),
    cjk!("SC", 8331336),
    cjk!("JP", 4533028),
    cjk!("KR", 4644748),
    cjk!("TC", 5683368),
];

/// Folders Windows keeps fonts in: per user first (Install without admin rights), then the system one.
fn sys_dirs() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(l).join("Microsoft").join("Windows").join("Fonts"));
    }
    let w = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    v.push(w.join("Fonts"));
    v
}

/// The bytes of `file` from the Windows font folders (`appstyle.rs`, at start).
pub fn read_installed(file: &str) -> Option<Vec<u8>> {
    sys_dirs().iter().find_map(|d| std::fs::read(d.join(file)).ok())
}

fn installed(file: &str) -> bool {
    sys_dirs().iter().any(|d| d.join(file).is_file())
}

/// True when some text has a character of an Indian script whose Noto font is not in the Windows font folders.
pub fn needed<'a>(texts: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = 0u16;
    for t in texts {
        for c in t.chars() {
            let u = c as u32;
            if (0x900..0xE00).contains(&u) {
                seen |= 1u16 << ((u - 0x900) / 0x80); // 0..=9
            }
        }
    }
    (0..N_INDIC).any(|i| seen & (1u16 << i) != 0 && !installed(FACES[i].file))
}

/// Indexes of all faces that are not in the Windows font folders: what one download fetches.
pub fn missing() -> Vec<usize> {
    (0..FACES.len()).filter(|&i| !installed(FACES[i].file)).collect()
}

/// Download size of the faces `idx`, in MB.
pub fn mb(idx: &[usize]) -> f64 {
    idx.iter().filter_map(|&i| FACES.get(i)).map(|f| f.size).sum::<u64>() as f64 / 1e6
}

/// The folder the files are saved in (`%APPDATA%\rsmus\fonts`).
pub fn dir() -> PathBuf {
    crate::db::data_dir().join("fonts")
}

/// One file. Only the pinned `raw.githubusercontent.com` address, no redirect followed; the answer must have the exact length and
/// start like a TrueType / OpenType file.
fn fetch(f: &Face) -> Result<Vec<u8>, String> {
    let mut resp = crate::lysearch::agent()
        .get(f.url)
        .config()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(300))) // the shared agent allows 12 s: too short for 8 MB on a slow line
        .build()
        .header("User-Agent", UA)
        .call()
        .map_err(|e| format!("{} unreachable ({e})", f.file))?;
    let st = resp.status().as_u16();
    if st != 200 {
        return Err(format!("{}: HTTP {st}", f.file));
    }
    let b = resp.body_mut().with_config().limit(f.size + 1).read_to_vec().map_err(|e| format!("{} download failed ({e})", f.file))?;
    if b.len() as u64 != f.size || !(b.starts_with(&[0, 1, 0, 0]) || b.starts_with(b"OTTO")) {
        return Err(format!("{}: wrong file", f.file));
    }
    Ok(b)
}

/// Saves the faces `idx` in `dir()` (a file of the right length that is already there is kept). Returns the folder.
/// Slow: runs on a worker thread.
pub fn download(idx: &[usize]) -> Result<PathBuf, String> {
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make the folder ({e})"))?;
    for f in idx.iter().filter_map(|&i| FACES.get(i)) {
        let path = dir.join(f.file);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() == f.size) {
            continue;
        }
        let bytes = fetch(f)?;
        let part = dir.join(format!("{}.part", f.file));
        std::fs::write(&part, &bytes).map_err(|e| format!("cannot write {} ({e})", f.file))?;
        std::fs::rename(&part, &path).map_err(|e| format!("cannot save {} ({e})", f.file))?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indic_order_matches_unicode_blocks() {
        // first character of each block from U+0900, same order as FACES[0..N_INDIC]
        let names = ["Devanagari", "Bengali", "Gurmukhi", "Gujarati", "Oriya", "Tamil", "Telugu", "Kannada", "Malayalam", "Sinhala"];
        for (i, n) in names.iter().enumerate() {
            assert_eq!(FACES[i].file, format!("NotoSans{n}-Regular.ttf"));
            let u = 0x900 + 0x80 * i as u32;
            assert_eq!((u - 0x900) / 0x80, i as u32);
        }
        assert_eq!(FACES[N_INDIC].file, "NotoSansSC-Regular.otf");
        assert_eq!(FACES.len(), 14);
    }

    #[test]
    fn needed_only_for_indic_text() {
        assert!(!needed(["Hello", "\u{4e2d}\u{6587}", "\u{3053}\u{3093}", "\u{e01}"])); // Latin, Han, kana, Thai
        assert!(needed(["\u{d2e}\u{d32}\u{d2f}\u{d3e}\u{d33}\u{d02}"])); // Malayalam (font not installed in the test box)
        assert!(needed(["a", "\u{0dff}"])); // last code point of the range (Sinhala block)
        assert!(!needed(["\u{0e00}"])); // first of Thai
    }

    #[test]
    fn urls_are_pinned_https() {
        for f in &FACES {
            assert!(f.url.starts_with("https://raw.githubusercontent.com/notofonts/"));
            assert!(f.url.ends_with(f.file));
            assert!(!f.url.contains("/main/"));
        }
        assert!((mb(&(0..14).collect::<Vec<_>>()) - 24.2).abs() < 0.5);
    }
}
