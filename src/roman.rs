//! Romanized titles and artist names (no UI): which strings need it, the Azure Translator `transliterate` calls and the
//! in-memory table the drawing code reads. The table is cached in the library database (`roman`).
use crate::db::Song;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);

fn map() -> &'static RwLock<HashMap<String, String>> {
    static M: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn insert(items: impl IntoIterator<Item = (String, String)>) {
    if let Ok(mut m) = map().write() {
        m.extend(items);
    }
}

pub fn clear() {
    if let Ok(mut m) = map().write() {
        m.clear();
    }
}

fn get(s: &str) -> Option<String> {
    map().read().ok().and_then(|m| m.get(s).cloned())
}

/// The text to display for a title or a single artist name.
pub fn show(s: &str) -> Cow<'_, str> {
    match is_on().then(|| get(s)).flatten() {
        Some(r) => Cow::Owned(r),
        None => Cow::Borrowed(s),
    }
}

/// Artist names are separated by ";" or " / " (as everywhere else in the app).
fn parts(s: &str) -> impl Iterator<Item = &str> {
    s.split(';').flat_map(|x| x.split(" / ")).map(str::trim).filter(|x| !x.is_empty())
}

/// The text to display for a whole artist tag, which may hold several names.
pub fn artist(s: &str) -> Cow<'_, str> {
    if !is_on() || !parts(s).any(|p| get(p).is_some()) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(parts(s).map(|p| show(p).into_owned()).collect::<Vec<_>>().join(", "))
}

// ------------------------------------------------------------------ scripts
fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{309F}' | '\u{30A1}'..='\u{30FA}' | '\u{30FC}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9F}')
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FA1F}')
}

fn indic(c: char) -> Option<(&'static str, &'static str)> {
    Some(match c {
        '\u{0964}' | '\u{0965}' => return None, // danda: shared by several scripts
        '\u{0900}'..='\u{097F}' => ("hi", "Deva"),
        '\u{0980}'..='\u{09FF}' => ("bn", "Beng"),
        '\u{0A00}'..='\u{0A7F}' => ("pa", "Guru"),
        '\u{0A80}'..='\u{0AFF}' => ("gu", "Gujr"),
        '\u{0B00}'..='\u{0B7F}' => ("or", "Orya"),
        '\u{0B80}'..='\u{0BFF}' => ("ta", "Taml"),
        '\u{0C00}'..='\u{0C7F}' => ("te", "Telu"),
        '\u{0C80}'..='\u{0CFF}' => ("kn", "Knda"),
        '\u{0D00}'..='\u{0D7F}' => ("ml", "Mlym"),
        '\u{0D80}'..='\u{0DFF}' => ("si", "Sinh"),
        _ => return None,
    })
}

/// (Azure language, source script) of a string, None = nothing to romanize. Han characters alone are read as Japanese when
/// the song or its artist also uses kana, otherwise as Chinese.
fn lang_of(s: &str, japanese: bool) -> Option<(&'static str, &'static str)> {
    if s.chars().any(is_kana) {
        return Some(("ja", "Jpan"));
    }
    if s.chars().any(is_hangul) {
        return Some(("ko", "Kore"));
    }
    if let Some(l) = s.chars().find_map(indic) {
        return Some(l);
    }
    if s.chars().any(is_han) {
        return Some(if japanese { ("ja", "Jpan") } else { ("zh-Hans", "Hans") });
    }
    None
}

/// Every title and artist name of the library: the cache keeps only these.
pub fn used(songs: &[Arc<Song>]) -> HashSet<&str> {
    let mut out = HashSet::new();
    for s in songs {
        out.insert(s.title.as_str());
        out.extend(parts(&s.artist));
    }
    out
}

/// Artist names of the library that need Latin letters and are not in the table, not in `skip`.
pub fn artist_names(songs: &[Arc<Song>], skip: &HashSet<String>) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let Ok(m) = map().read() else { return out };
    for s in songs {
        for p in parts(&s.artist) {
            if m.contains_key(p) || skip.contains(p) || p.chars().count() > 200 || !seen.insert(p) {
                continue;
            }
            if lang_of(p, true).is_some() {
                out.push(p.to_string());
            }
        }
    }
    out
}

pub struct Item {
    src: String,
    lang: &'static str,
    script: &'static str,
}

/// The strings of the library that are not in the table yet.
pub fn pending(songs: &[Arc<Song>]) -> Vec<Item> {
    let kana = |s: &Song| [&s.title, &s.artist, &s.album].iter().any(|t| t.chars().any(is_kana));
    let japanese: HashSet<&str> = songs.iter().filter(|s| kana(s)).flat_map(|s| parts(&s.artist)).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let Ok(m) = map().read() else { return out };
    for s in songs {
        let ja = kana(s) || parts(&s.artist).any(|p| japanese.contains(p));
        for text in std::iter::once(s.title.as_str()).chain(parts(&s.artist)) {
            if m.contains_key(text) || text.chars().count() > 1000 || !seen.insert(text) {
                continue;
            }
            if let Some((lang, script)) = lang_of(text, ja) {
                out.push(Item { src: text.to_string(), lang, script });
            }
        }
    }
    out
}

// ------------------------------------------------------------------ Azure
pub enum Msg {
    Done(Vec<(String, String)>),
    Finished(Result<(), String>),
}

/// One request: at most 10 strings of one language.
fn request(chunk: &[String], lang: &str, script: &str, key: &str, region: &str) -> Result<Vec<(String, String)>, String> {
    let url = format!("https://api.cognitive.microsofttranslator.com/transliterate?api-version=3.0&language={lang}&fromScript={script}&toScript=Latn");
    let body = serde_json::Value::Array(chunk.iter().map(|t| serde_json::json!({ "Text": t })).collect()).to_string();
    let mut hdr = vec![("Ocp-Apim-Subscription-Key", key), ("Content-Type", "application/json; charset=UTF-8")];
    if !region.is_empty() {
        hdr.push(("Ocp-Apim-Subscription-Region", region));
    }
    let mut last = String::new();
    for _ in 0..8 {
        let (status, text) = crate::lysearch::http(&url, Some(&body), &hdr, "rsmus")?;
        match status {
            200..=299 => {
                let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("bad answer ({e})"))?;
                let list = v.as_array().filter(|a| a.len() == chunk.len()).ok_or("bad answer")?;
                return Ok(chunk.iter().zip(list).filter_map(|(src, r)| r["text"].as_str().map(|t| (src.clone(), t.trim().to_string()))).filter(|(_, t)| !t.is_empty()).collect());
            }
            401 | 403 => return Err(format!("key or region rejected, or free limit used up (HTTP {status})")),
            429 | 500..=599 => {
                last = format!("HTTP {status}");
                std::thread::sleep(Duration::from_secs(20));
            }
            _ => return Err(format!("HTTP {status}: {}", text.chars().take(160).collect::<String>())),
        }
    }
    Err(last)
}

/// Romanizes `items` on a background thread. Dropping the receiver stops it after the request in flight.
pub fn start(items: Vec<Item>, key: String, region: String, wake: impl Fn() + Send + 'static) -> Receiver<Msg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut by_lang: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
        for i in items {
            by_lang.entry((i.lang, i.script)).or_default().push(i.src);
        }
        let mut result = Ok(());
        'all: for ((lang, script), list) in by_lang {
            let mut from = 0;
            while from < list.len() {
                // Azure limits: 10 strings and 5000 characters per request
                let mut to = from;
                let mut chars = 0;
                while to < list.len() && to - from < 10 {
                    chars += list[to].chars().count();
                    if chars > 5000 {
                        break;
                    }
                    to += 1;
                }
                match request(&list[from..to], lang, script, &key, &region) {
                    Ok(done) => {
                        if tx.send(Msg::Done(done)).is_err() {
                            return;
                        }
                        wake();
                    }
                    Err(e) => {
                        result = Err(e);
                        break 'all;
                    }
                }
                from = to;
            }
        }
        let _ = tx.send(Msg::Finished(result));
        wake();
    });
    rx
}
