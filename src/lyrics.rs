//! Lyrics: the .lrc file of a song, the "Aa" settings and the little animation helper (HTML parseLrc / loadRaw / ly).
//! The drawing is in `lyview.rs` (included in app.rs).
use std::path::Path;

/// What a song's .lrc file holds: timed lines, else plain lines, else nothing.
#[derive(Default)]
pub struct Doc {
    pub synced: Vec<(f64, String)>,
    pub plain: Vec<String>,
    /// Translation of each synced line (same index, empty = none). Filled by `attach` from `<song>.tl.lrc`.
    pub trans: Vec<String>,
    /// Word list of each synced line (same index, empty = none), shown as `word = meaning  ·  word = meaning`. Filled by `attach_gl` from `<song>.gl.lrc`.
    pub gloss: Vec<String>,
}

impl Doc {
    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.is_empty()
    }

    pub fn len(&self) -> usize {
        if self.synced.is_empty() {
            self.plain.len()
        } else {
            self.synced.len()
        }
    }

    /// The last synced line whose time has come (HTML: t <= position + .15).
    pub fn current(&self, pos: f64) -> Option<usize> {
        let t = pos + 0.15;
        self.synced.partition_point(|l| l.0 <= t).checked_sub(1)
    }
}

/// `m:ss`, `m:ss.x`, `m:ss:xx` (old LRC tools) -> seconds.
fn stamp(s: &str) -> Option<f64> {
    let (m, sec) = s.split_once(':')?;
    if m.is_empty() || !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (whole, frac) = match sec.split_once(['.', ':']) {
        Some((w, f)) => (w, Some(f)),
        None => (sec, None),
    };
    // after a second colon only two digits count (hundredths)
    if sec.as_bytes().get(whole.len()) == Some(&b':') && frac.is_some_and(|f| f.len() != 2) {
        return None;
    }
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || frac.is_some_and(|f| !digits(f)) {
        return None;
    }
    let secs = match frac {
        Some(f) => format!("{whole}.{f}").parse::<f64>().ok()?,
        None => whole.parse::<f64>().ok()?,
    };
    Some(m.parse::<f64>().ok()? * 60.0 + secs)
}

/// `<m:ss.xx>` word stamps inside a line.
fn is_word_stamp(s: &str) -> bool {
    stamp(s).is_some() || s.rsplit_once(':').is_some_and(|(a, b)| stamp(a).is_some() && !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))
}

pub fn parse(text: &str) -> Doc {
    let text = text.trim_start_matches('\u{feff}');
    // [offset:ms] > 0 shows the lines earlier
    let off = text
        .lines()
        .find_map(|l| {
            let l = l.trim().to_ascii_lowercase();
            let v = l.strip_prefix("[offset:")?.split(']').next()?.trim().parse::<f64>().ok()?;
            Some(v / 1000.0)
        })
        .unwrap_or(0.0);
    let mut synced: Vec<(f64, String)> = vec![];
    for line in text.lines() {
        let mut times = vec![];
        let mut words = String::new();
        let mut rest = line;
        while let Some(c) = rest.chars().next() {
            let close = match c {
                '[' => Some(']'),
                '<' => Some('>'),
                _ => None,
            };
            if let Some(close) = close {
                // tags are short: a bounded look keeps a line of unclosed brackets linear
                if let Some(end) = rest.bytes().take(256).position(|b| b == close as u8) {
                    let inner = &rest[1..end];
                    if c == '[' {
                        if let Some(t) = stamp(inner) {
                            times.push(t);
                            rest = &rest[end + 1..];
                            continue;
                        }
                        // metadata tag (`ar:`, `ti:`, `offset:` ...) is dropped; other brackets (`[Chorus]`, `[yeah]`) are lyric text
                        if is_meta_tag(inner) {
                            rest = &rest[end + 1..];
                            continue;
                        }
                    } else if is_word_stamp(inner) {
                        rest = &rest[end + 1..];
                        continue;
                    }
                }
            }
            words.push(c);
            rest = &rest[c.len_utf8()..];
        }
        let words = words.trim();
        for t in times {
            synced.push(((t - off).max(0.0), words.to_string()));
        }
    }
    synced.sort_by(|a, b| a.0.total_cmp(&b.0));
    // R324: header lines (`[ti:..]`, `[ar:..]`, `[offset:..]`) are not lyrics in a file without times either
    let plain = if synced.is_empty() && !text.trim().is_empty() { text.lines().filter(|l| !is_meta_line(l)).map(str::to_string).collect() } else { vec![] };
    Doc { synced, plain, trans: vec![], gloss: vec![] }
}

/// A whole line that is one LRC metadata tag, like `[ti:Song]`.
fn is_meta_line(l: &str) -> bool {
    l.trim().strip_prefix('[').and_then(|r| r.strip_suffix(']')).is_some_and(is_meta_tag)
}

/// `ar:`, `ti:`, `offset:` ... : a bracket that holds LRC metadata (known keys only), not lyric text (`[Chorus: x2]` stays).
fn is_meta_tag(inner: &str) -> bool {
    const KEYS: [&str; 14] = ["ar", "ti", "al", "au", "by", "re", "ve", "la", "id", "offset", "length", "tool", "hash", "total"];
    match inner.split_once(':') {
        Some((k, _)) => KEYS.contains(&k.trim().to_ascii_lowercase().as_str()),
        None => false,
    }
}

/// Lines of a side file (translation, word list; `parse` format) matched to the synced lines of `doc` by time (nearest within 0.6 s).
/// `None` when no line matches.
fn match_lines(doc: &Doc, tl: &str) -> Option<Vec<String>> {
    let t = parse(tl);
    if doc.synced.is_empty() || t.synced.is_empty() {
        return None;
    }
    let mut out = vec![String::new(); doc.synced.len()];
    let mut any = false;
    for (i, l) in doc.synced.iter().enumerate() {
        // first translation line inside the window and the one after it: take the nearer one (two close lines must not swap)
        let k = t.synced.partition_point(|x| x.0 < l.0 - 0.6);
        let best = t.synced.iter().skip(k).take(2).filter(|x| (x.0 - l.0).abs() <= 0.6).min_by(|a, b| (a.0 - l.0).abs().total_cmp(&(b.0 - l.0).abs()));
        if let Some(x) = best {
            if !x.1.trim().is_empty() {
                out[i] = x.1.trim().to_string();
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// The translation lines of `tl` (`<song>.tl.lrc`) matched to the synced lines of `doc`.
pub fn attach(doc: &mut Doc, tl: &str) {
    if let Some(out) = match_lines(doc, tl) {
        doc.trans = out;
    }
}

/// The word lists of `gl` (`<song>.gl.lrc`) matched to the synced lines of `doc`. `word = meaning ; word = meaning` is kept shown as
/// `word = meaning  ·  word = meaning` (made here once, not in every frame).
pub fn attach_gl(doc: &mut Doc, gl: &str) {
    if let Some(mut out) = match_lines(doc, gl) {
        for s in &mut out {
            *s = s.split(';').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("  \u{b7}  ");
        }
        doc.gloss = out;
    }
}

/// The song's lyrics text: the copy kept in the app database (`db`, when the folder was read-only) wins over the .lrc file next to the song
/// (UTF-8, or UTF-16 with a byte order mark).
pub fn read_text(song: &str, db: Option<String>) -> String {
    if let Some(t) = db.filter(|t| !t.is_empty()) {
        return t;
    }
    read_file(&Path::new(song).with_extension("lrc"))
}

/// The translation kept next to the song (`<song>.tl.lrc`), or the copy in the app database.
pub fn read_tl(song: &str, db: Option<String>) -> String {
    if let Some(t) = db.filter(|t| !t.is_empty()) {
        return t;
    }
    read_file(&Path::new(song).with_extension("tl.lrc"))
}

/// The word list kept next to the song (`<song>.gl.lrc`), or the copy in the app database.
pub fn read_gl(song: &str, db: Option<String>) -> String {
    if let Some(t) = db.filter(|t| !t.is_empty()) {
        return t;
    }
    read_file(&Path::new(song).with_extension("gl.lrc"))
}

/// Most bytes read from one .lrc file (a real lyrics file is a few KB; a wrong file must not fill memory).
const LRC_MAX: u64 = 4 << 20;

/// Text of a file that is neither UTF-8 nor UTF-16: old CJK .lrc files are often GBK / Big5 / Shift-JIS / EUC-KR. `chardetng` judges the
/// whole file; only a CJK multi-byte answer is used, otherwise Windows-1252. `None` when the bytes do not decode cleanly.
fn legacy_text(b: &[u8]) -> Option<String> {
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(b, true);
    let enc = det.guess(None, chardetng::Utf8Detection::Deny);
    let cjk = [encoding_rs::GBK, encoding_rs::GB18030, encoding_rs::BIG5, encoding_rs::SHIFT_JIS, encoding_rs::EUC_JP, encoding_rs::EUC_KR];
    let enc = if cjk.contains(&enc) { enc } else { encoding_rs::WINDOWS_1252 };
    let (t, bad) = enc.decode_without_bom_handling(b);
    if bad {
        None
    } else {
        Some(t.into_owned())
    }
}

fn read_file(p: &Path) -> String {
    use std::io::Read;
    let Ok(f) = std::fs::File::open(p) else { return String::new() };
    if f.metadata().is_ok_and(|m| m.len() > LRC_MAX) {
        return String::new(); // a wrong file, not lyrics: ignored whole instead of cut in the middle (R181)
    }
    let mut b = Vec::new();
    if f.take(LRC_MAX).read_to_end(&mut b).is_err() {
        return String::new();
    }
    let utf16 = |le: bool| {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u)
    };
    if b.starts_with(&[0xff, 0xfe]) {
        utf16(true)
    } else if b.starts_with(&[0xfe, 0xff]) {
        utf16(false)
    } else {
        let b = b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b);
        match std::str::from_utf8(b) {
            Ok(t) => t.to_string(),
            Err(_) => legacy_text(b).unwrap_or_else(|| String::from_utf8_lossy(b).into_owned()),
        }
    }
}

/// (setting value, name in the list)
pub const FONTS: [(&str, &str); 6] = [("sans", "Default"), ("serif", "Serif"), ("rounded", "Rounded"), ("mono", "Monospace"), ("cond", "Condensed"), ("hand", "Handwriting")];
pub const WEIGHTS: [(u16, &str); 4] = [(400, "Regular"), (500, "Medium"), (700, "Bold"), (900, "Black")];

/// The "Aa" panel (HTML `ly`, defaults LDEF).
#[derive(Clone, PartialEq)]
pub struct Style {
    pub font: usize,
    pub size: i32,    // percent
    pub spacing: i32, // line height, percent
    pub weight: usize,
    pub align: u8, // 0 left, 1 centre, 2 right
    pub auto_hide: bool,
    pub orig_tl: i32, // size of the lyric lines when the song shows a translation or word list, percent of `size`
    pub tl_size: i32, // size of the translation lines, percent of `size` (the word list is 80 % of it)
}

impl Default for Style {
    fn default() -> Self {
        Style { font: 1, size: 100, spacing: 130, weight: 0, align: 1, auto_hide: false, orig_tl: 80, tl_size: 100 }
    }
}

impl Style {
    pub fn to_setting(&self) -> String {
        format!("{},{},{},{},{},{},{},{}", FONTS[self.font].0, self.size, self.spacing, WEIGHTS[self.weight].0, self.align, self.auto_hide as u8, self.orig_tl, self.tl_size)
    }

    pub fn parse(s: &str) -> Style {
        let mut st = Style::default();
        let p: Vec<&str> = s.split(',').collect();
        // 6 values = setting from before v5.82 (no translation sizes)
        if p.len() == 6 || p.len() == 8 {
            st.font = FONTS.iter().position(|f| f.0 == p[0]).unwrap_or(st.font);
            st.size = p[1].parse().unwrap_or(st.size).clamp(70, 180);
            st.spacing = p[2].parse().unwrap_or(st.spacing).clamp(100, 200);
            st.weight = WEIGHTS.iter().position(|w| p[3].parse() == Ok(w.0)).unwrap_or(st.weight);
            st.align = p[4].parse().unwrap_or(st.align).min(2);
            st.auto_hide = p[5] == "1";
        }
        if p.len() == 8 {
            st.orig_tl = p[6].parse().unwrap_or(st.orig_tl).clamp(50, 100);
            st.tl_size = p[7].parse().unwrap_or(st.tl_size).clamp(50, 150);
        }
        st
    }

    /// Name of the egui font family for the chosen face and weight (registered by `setup_fonts`).
    pub fn family(&self) -> &'static str {
        let w = WEIGHTS[self.weight].0;
        let heavy = w >= 700;
        match FONTS[self.font].0 {
            "serif" => if heavy { "ly-serif-b" } else { "ly-serif" },
            "mono" => if heavy { "ly-mono-b" } else { "ly-mono" },
            "cond" => if heavy { "ly-cond-b" } else { "ly-cond" },
            "hand" => if heavy { "ly-hand-b" } else { "ly-hand" },
            // Default and Rounded both end up as Segoe UI on Windows
            _ => if w >= 900 { "ly-black" } else if heavy { "bold" } else { "ly-sans" },
        }
    }
}

/// (family name, Windows font files to try in order)
pub const FACES: [(&str, &[&str]); 10] = [
    ("ly-sans", &[]),
    ("ly-black", &["seguibl.ttf", "segoeuib.ttf"]),
    ("ly-serif", &["georgia.ttf", "times.ttf"]),
    ("ly-serif-b", &["georgiab.ttf", "timesbd.ttf"]),
    ("ly-mono", &["consola.ttf"]),
    ("ly-mono-b", &["consolab.ttf"]),
    ("ly-cond", &["ARIALN.TTF", "impact.ttf"]),
    ("ly-cond-b", &["ARIALNB.TTF", "impact.ttf"]),
    ("ly-hand", &["segoepr.ttf", "comic.ttf"]),
    ("ly-hand-b", &["segoeprb.ttf", "comicbd.ttf"]),
];

/// A value that moves to its target like a CSS transition (same curve from wherever it is now).
#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    t0: f64,
}

impl Tween {
    pub fn at(v: f32) -> Tween {
        Tween { from: v, to: v, t0: -100.0 }
    }

    /// Heads for `to` (jumps there when `jump`), returns the value now and whether it is still moving.
    pub fn to(&mut self, to: f32, now: f64, dur: f64, curve: [f32; 4], jump: bool) -> (f32, bool) {
        if jump {
            *self = Tween::at(to);
        } else if to != self.to {
            self.from = self.value(now, dur, curve);
            self.to = to;
            self.t0 = now;
        }
        (self.value(now, dur, curve), now - self.t0 < dur)
    }

    fn value(&self, now: f64, dur: f64, curve: [f32; 4]) -> f32 {
        let x = ((now - self.t0) / dur).clamp(0.0, 1.0) as f32;
        if x >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * crate::fx::bez(curve, x)
        }
    }
}

/// Everything the lyrics pane remembers between frames.
pub struct State {
    pub pane_lyrics: bool,            // the saved choice (HTML ly.pane)
    pub over: Option<bool>,           // auto-hide mode: the choice made for this song only (HTML paneOv)
    pub shown: bool,                  // the right pane shows lyrics (HTML shownPane)
    pub style: Style,
    pub path: Option<String>,         // song `doc` belongs to
    pub doc: Doc,
    pub act: Option<usize>,           // current line
    pub fade: Vec<Tween>,             // opacity of every line
    pub user_t: f64,                  // last wheel / press in the pane (no auto-scroll for 3 s after it)
    pub wheeled: bool,                // the scroll engine took a wheel event for the pane
    pub off: f32,                     // scroll offset of the last frame
    pub glide: Option<(f32, f32, f64)>, // smooth scroll: from, to, start
    pub center: bool,                 // jump to the current line (pane just shown, size or style changed)
    pub req: Option<f32>,             // offset to set (scrollbar drag)
    pub view: (f32, f32),             // pane size of the last frame
    pub set_open: bool,               // Aa panel
    pub aa_btn: eframe::egui::Rect,
    pub pact: eframe::egui::Rect,      // the white pane pill (the wheel there switches panes)
    pub full: Tween,                  // 0 = queue beside the player, 1 = lyrics over the whole width
    pub np_alpha: Tween,
    pub wheel_acc: f32,               // wheel over the switch pills
    pub wheel_dir: f32,
    pub wheel_lock: f64,
    pub tl_on: bool,                  // English line under each lyric line that has one in `doc.trans` (menu, setting `lytr`)
    pub tl_wait: Option<std::time::Instant>, // `LLM paste` asked the clipboard, the answer arrives as a paste event
    pub tl_src: Option<(String, u64)>, // song path + hash of its lines at the last `LLM copy`: a paste for other lyrics is refused (R278)
    pub gl_on: bool,                  // word list under each lyric line that has one in `doc.gloss` (menu, setting `lygl`)
}

impl State {
    pub fn new(pane_lyrics: bool, style: Style) -> State {
        State {
            pane_lyrics,
            over: None,
            shown: pane_lyrics,
            style,
            path: None,
            doc: Doc::default(),
            act: None,
            fade: vec![],
            user_t: -10.0,
            wheeled: false,
            off: 0.0,
            glide: None,
            center: true,
            req: None,
            view: (0.0, 0.0),
            set_open: false,
            aa_btn: eframe::egui::Rect::NOTHING,
            pact: eframe::egui::Rect::NOTHING,
            full: Tween::at(0.0),
            np_alpha: Tween::at(1.0),
            wheel_acc: 0.0,
            wheel_dir: 0.0,
            wheel_lock: 0.0,
            tl_on: true,
            tl_wait: None,
            tl_src: None,
            gl_on: true,
        }
    }
}
