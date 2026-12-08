//! Romanized names of titles, artists and albums (no UI): the in-memory table the drawing code reads. Offline only:
//! Korean (Hangul, `hangul.rs`) and Chinese (Han characters, `chinese.rs`) are romanized the first time a text is drawn,
//! then kept in the table.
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
    if let Some(r) = map().read().ok().and_then(|m| m.get(s).cloned()) {
        return Some(r);
    }
    if !crate::hangul::has(s) && !crate::chinese::has(s) {
        return None;
    }
    let r = crate::chinese::romanize(&crate::hangul::romanize(s));
    if let Ok(mut m) = map().write() {
        m.insert(s.to_string(), r.clone());
    }
    Some(r)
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
