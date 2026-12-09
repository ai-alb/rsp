//! Romanized artist names (no UI): the in-memory table the drawing code reads. Titles and albums stay as tagged. Offline only:
//! Korean (Hangul, `hangul.rs`), Chinese (Han characters, `chinese.rs`) and Japanese (`japanese.rs`) are romanized the
//! first time a text is drawn, then kept in the table. Han-only text counts as Japanese when its song (or another song of
//! the same artist) has kana somewhere, else as Chinese.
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

pub fn clear() {
    if let Ok(mut m) = map().write() {
        m.clear();
    }
}

fn get(s: &str) -> Option<String> {
    // the official English name (MusicBrainz) comes before the rules; it is never kept in the table below
    if let Some(o) = crate::official::get(s) {
        return Some(o);
    }
    if let Some(r) = map().read().ok().and_then(|m| m.get(s).cloned()) {
        return Some(r);
    }
    let r = if crate::japanese::has(s) || japanese_ctx(s) {
        crate::japanese::romanize(s, true)
    } else if crate::hangul::has(s) || crate::chinese::has(s) {
        crate::chinese::romanize(&crate::hangul::romanize(s))
    } else {
        return None;
    };
    if let Ok(mut m) = map().write() {
        m.insert(s.to_string(), r.clone());
    }
    Some(r)
}

fn ja_set() -> &'static RwLock<HashSet<String>> {
    static J: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// Every artist name of the library (translation leaves these alone).
fn art_set() -> &'static RwLock<HashSet<String>> {
    static A: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// Is this text the name of an artist of the library?
pub fn is_artist(s: &str) -> bool {
    art_set().read().is_ok_and(|a| a.contains(s))
}

fn japanese_ctx(s: &str) -> bool {
    ja_set().read().is_ok_and(|j| j.contains(s))
}

/// Marks the artist names of Japanese songs: a song with kana in its title, album or artist, and
/// every song of an artist who has such a song. Clears the table so names are worked out again.
pub fn set_japanese(songs: &[Arc<Song>]) {
    let ja = crate::japanese::has;
    let kana_song = |s: &Song| ja(&s.title) || ja(&s.album) || ja(&s.artist);
    // names inside a credit like "DAOKO \u{d7} Kenshi Yonezu" or "A & B, C" count on their own here
    let names = |a: &str| {
        a.split(|c| matches!(c, ';' | '/' | ',' | '&' | '\u{d7}' | '\u{3001}' | '\u{ff06}')).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect::<Vec<_>>()
    };
    let artists: HashSet<String> = songs.iter().filter(|s| kana_song(s)).flat_map(|s| names(&s.artist)).collect();
    let mut set = HashSet::new();
    for s in songs {
        if kana_song(s) || names(&s.artist).iter().any(|a| artists.contains(a)) {
            set.extend(parts(&s.artist).map(str::to_string));
        }
    }
    if let Ok(mut j) = ja_set().write() {
        *j = set;
    }
    if let Ok(mut a) = art_set().write() {
        *a = songs.iter().flat_map(|s| parts(&s.artist).map(str::to_string)).collect();
    }
    clear();
}

/// The text to display for a single artist name.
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

/// Every artist name of the library: the cache keeps only these.
pub fn used(songs: &[Arc<Song>]) -> HashSet<&str> {
    let mut out = HashSet::new();
    for s in songs {
        out.extend(parts(&s.artist));
    }
    out
}
