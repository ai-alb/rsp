//! Human-made English names of titles and artists (no UI): which strings need a lookup and the in-memory table the drawing
//! code reads. No own romanization: the names come from iTunes, NetEase, MusicBrainz, Deezer (`names.rs`). Cached in the
//! library database (`roman`).
use crate::db::Song;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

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

/// The cached English text of `s`, whether names are shown or not.
pub fn lookup(s: &str) -> Option<String> {
    get(s)
}

/// The names of one artist tag.
pub fn artist_parts(s: &str) -> Vec<&str> {
    parts(s).collect()
}

/// Titles that are not in Latin letters, not in the table, not in `skip`: (title, artist tag of the first song with it).
pub fn titles(songs: &[Arc<Song>], skip: &HashSet<String>) -> Vec<(String, String)> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let Ok(m) = map().read() else { return out };
    for s in songs {
        let t = s.title.as_str();
        if m.contains_key(t) || skip.contains(t) || t.chars().count() > 200 || !non_latin(t) || !seen.insert(t) {
            continue;
        }
        out.push((t.to_string(), s.artist.clone()));
    }
    out
}

/// True when the text has letters outside the Latin alphabet: only those are looked up.
pub fn non_latin(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic() && !(c.is_ascii() || matches!(c, '\u{00C0}'..='\u{024F}')))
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

/// Artist names of the library that are not in Latin letters and are not in the table, not in `skip`.
pub fn artist_names(songs: &[Arc<Song>], skip: &HashSet<String>) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let Ok(m) = map().read() else { return out };
    for s in songs {
        for p in parts(&s.artist) {
            if m.contains_key(p) || skip.contains(p) || p.chars().count() > 200 || !seen.insert(p) {
                continue;
            }
            if non_latin(p) {
                out.push(p.to_string());
            }
        }
    }
    out
}
