//! English translation of song titles and album names (online, no key, no card). Two unofficial web endpoints, tried in
//! this order: Microsoft Edge (`edge.microsoft.com/translate/translatetext`, no token, a list of texts in and a list back, so
//! one request translates a whole batch) and Google (`translate.googleapis.com`, client gtx, one text per request, fallback
//! only). Both may break or block at any time; then translation pauses for a while and says so. The text of the titles goes to Google / Microsoft. Only Korean, Chinese and Japanese text is sent.
//! The drawing code asks `get`; a text that is not known yet is queued for one background thread and shows up when done.
//! Results are kept in memory and in the database (table `trans`, written by the app from `take_fresh`).
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0";
const MAX_CHARS: usize = 300;
const GAP: Duration = Duration::from_millis(300); // between two requests
const COLLECT: Duration = Duration::from_millis(150); // after the first queued text: wait a moment so more can join the batch
const BATCH_MAX: usize = 40; // texts per Edge request
const BATCH_CHARS: usize = 4000; // characters per Edge request
const PAUSE: Duration = Duration::from_secs(120); // after both endpoints failed
const BAD: Duration = Duration::from_secs(600); // an endpoint that failed is left alone this long

static ON: AtomicBool = AtomicBool::new(false);
/// Set once `ask` was used: the worker then translates even while the display switch (`ON`) is off.
static FORCE: AtomicBool = AtomicBool::new(false);
/// Lyrics are translated as one text (the translator sees the whole song) instead of line by line. Menu, default on.
static CONTEXT: AtomicBool = AtomicBool::new(true);
/// Under the lyric lines the NetEase human translation is used when the song has one (else the online translator). Menu, default on.
static NETEASE: AtomicBool = AtomicBool::new(true);
/// English line under each lyric line (Korean / Chinese / Japanese lines). Menu, default on. Independent of O and G.
static LYRICS: AtomicBool = AtomicBool::new(true);
/// Titles and albums: the official English text from the web (iTunes first, then MusicBrainz, NetEase, Deezer) before the machine translation. Menu, default on.
static OFFICIAL_TAGS: AtomicBool = AtomicBool::new(true);

struct Shared {
    done: RwLock<HashMap<String, String>>,
    pending: Mutex<HashSet<String>>,
    fresh: Mutex<Vec<(String, String)>>,
    msg: Mutex<Option<String>>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    tx: Mutex<Option<mpsc::Sender<String>>>,
    paused_until: Mutex<Option<Instant>>,
    google_bad: Mutex<Option<Instant>>,
    edge_bad: Mutex<Option<Instant>>,
    ctx: RwLock<HashMap<String, Lib>>, // library title / album text -> its song's tags: what the official lookup searches for and checks an answer against
    off: RwLock<HashSet<String>>,   // texts whose answer is official (web), not machine translation
    off_fresh: Mutex<Vec<String>>,  // official answers not yet written to the database
    otx: Mutex<Option<mpsc::Sender<String>>>,     // queue of the official-name thread
    songs: Mutex<HashMap<u64, u8>>, // whole-song jobs by text hash: 0 working, 1 done, 2 failed (lines are then asked one by one)
}

fn sh() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| Shared {
        done: Default::default(),
        pending: Default::default(),
        fresh: Default::default(),
        msg: Default::default(),
        repaint: Default::default(),
        tx: Default::default(),
        paused_until: Default::default(),
        google_bad: Default::default(),
        edge_bad: Default::default(),
        ctx: Default::default(),
        off: Default::default(),
        off_fresh: Default::default(),
        otx: Default::default(),
        songs: Default::default(),
    })
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}


/// Called once with a closure that wakes the UI (a finished translation needs a redraw).
pub fn set_repaint(f: Box<dyn Fn() + Send + Sync>) {
    if let Ok(mut r) = sh().repaint.lock() {
        *r = Some(f);
    }
}

/// Fills the table with what the database kept.
pub fn seed(items: HashMap<String, String>) {
    // An answer equal to its text (older versions kept these when the translator took an English-heavy song for English) is
    // dropped, so the text is asked again.
    if let Ok(mut d) = sh().done.write() {
        d.extend(items.into_iter().filter(|(src, out)| out.is_empty() || !needs(src) || !out.trim().eq_ignore_ascii_case(src.trim())));
    }
}

/// Forgets everything held in memory (the app clears the database table).
pub fn clear() {
    if let Ok(mut d) = sh().done.write() {
        d.clear();
    }
    if let Ok(mut o) = sh().off.write() {
        o.clear();
    }
    if let Ok(mut f) = sh().fresh.lock() {
        f.clear();
    }
}

/// Forgets the answers kept in memory for these lyric lines and the whole-song job of that text, so the song is translated again.
pub fn forget(lines: &[&str]) {
    let ls: Vec<String> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty() && *l != "\u{266a}").map(str::to_string).collect();
    if let Ok(mut d) = sh().done.write() {
        for l in lines {
            d.remove(*l);
        }
        for l in &ls {
            d.remove(l.as_str());
        }
    }
    if let Ok(mut f) = sh().fresh.lock() {
        f.retain(|(k, _)| !ls.contains(k) && !lines.contains(&k.as_str()));
    }
    if let Ok(mut p) = sh().pending.lock() {
        for l in &ls {
            p.remove(l.as_str());
        }
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ls.hash(&mut h);
    if let Ok(mut m) = sh().songs.lock() {
        m.remove(&h.finish());
    }
}

/// New translations since the last call (for the database).
pub fn take_fresh() -> Vec<(String, String)> {
    sh().fresh.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}

/// A short status text (translation paused / works again), once.
pub fn take_msg() -> Option<String> {
    sh().msg.lock().ok().and_then(|mut m| m.take())
}

fn say(s: String) {
    if let Ok(mut m) = sh().msg.lock() {
        *m = Some(s);
    }
}

/// Text that is worth translating: it holds Hangul, Han characters or kana.
fn needs(s: &str) -> bool {
    s.chars().count() <= MAX_CHARS && (crate::hangul::has(s) || crate::chinese::has(s) || crate::japanese::has(s))
}

/// The English text for `s`, when translation is on and it is known. Otherwise `None`; an unknown text is queued.
pub fn get(s: &str) -> Option<String> {
    if !is_on() || !needs(s) || crate::roman::is_artist(s) {
        return None;
    }
    if let Some(t) = sh().done.read().ok().and_then(|d| d.get(s).cloned()) {
        return (!t.is_empty() && !t.eq_ignore_ascii_case(s)).then(|| marked(s, t));
    }
    request(s);
    None
}

pub fn context_on() -> bool {
    CONTEXT.load(Ordering::Relaxed)
}

pub fn set_context(on: bool) {
    CONTEXT.store(on, Ordering::Relaxed);
}

/// Fills the set of texts with an official answer (from the database).
pub fn seed_official(items: HashSet<String>) {
    if let Ok(mut o) = sh().off.write() {
        o.extend(items);
    }
}

/// Texts that got an official answer since the last call (the app writes them to the database).
pub fn take_fresh_official() -> Vec<String> {
    sh().off_fresh.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}

/// True when the answer for this text came from the web (official), false for a machine translation.
pub fn is_official(src: &str) -> bool {
    sh().off.read().is_ok_and(|o| o.contains(src))
}

/// A machine answer gets a small raised `ML` behind it, an official one none.
fn marked(src: &str, en: String) -> String {
    if sh().off.read().is_ok_and(|o| o.contains(src)) {
        en
    } else {
        format!("{en} \u{1d39}\u{1d38}")
    }
}

pub fn official_tags_on() -> bool {
    OFFICIAL_TAGS.load(Ordering::Relaxed)
}

pub fn set_official_tags(on: bool) {
    OFFICIAL_TAGS.store(on, Ordering::Relaxed);
}

/// The tags of the library song a title / album text comes from. The official lookup searches with the artist and checks the
/// web answer against all of them (`confidence`).
#[derive(Clone, Default)]
pub struct Lib {
    pub artist: String,
    pub album: bool, // the text is an album name, not a title
    pub album_tag: String,
    pub year: String,
    pub track: u32,
    pub secs: u32, // 0 = unknown
}

/// The library's Korean / Chinese / Japanese titles and albums with their song's tags: `(text, tags)`. A text that is a title
/// somewhere counts as a title. The official lookup searches with it.
pub fn set_artists(items: &[(String, Lib)]) {
    let mut m: HashMap<String, Lib> = HashMap::new();
    for (t, l) in items.iter().filter(|i| !i.1.album).chain(items.iter().filter(|i| i.1.album)) {
        if wants(t) && !l.artist.trim().is_empty() {
            m.entry(t.clone()).or_insert_with(|| l.clone());
        }
    }
    if let Ok(mut c) = sh().ctx.write() {
        *c = m;
    }
}

pub fn lyrics_on() -> bool {
    LYRICS.load(Ordering::Relaxed)
}

pub fn set_lyrics(on: bool) {
    LYRICS.store(on, Ordering::Relaxed);
}

pub fn netease_on() -> bool {
    NETEASE.load(Ordering::Relaxed)
}

pub fn set_netease(on: bool) {
    NETEASE.store(on, Ordering::Relaxed);
}

/// Lyrics with context: all lines of a song go to the translator as ONE text (blank lines left out), the answer is split back
/// into lines (the line count must match) and every line with Korean / Chinese / Japanese text is kept like a `get` answer.
/// Returns true while the job runs: the caller must not ask the lines one by one meanwhile. When the job failed (or context is
/// off) it returns false and the caller asks line by line as before.
pub fn song(lines: &[&str]) -> bool {
    if !context_on() || paused() {
        return false;
    }
    let ls: Vec<String> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty() && *l != "\u{266a}").map(str::to_string).collect();
    if !ls.iter().any(|l| wants(l)) {
        return false;
    }
    {
        let Ok(d) = sh().done.read() else { return false };
        if ls.iter().filter(|l| wants(l)).all(|l| d.contains_key(l.as_str())) {
            return false; // known already (database)
        }
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ls.hash(&mut h);
    let key = h.finish();
    {
        let Ok(mut m) = sh().songs.lock() else { return false };
        match m.get(&key) {
            Some(0) => return true,
            Some(_) => return false,
            None => {
                m.insert(key, 0);
            }
        }
    }
    FORCE.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        let r = song_job(&ls);
        if let Ok(mut m) = sh().songs.lock() {
            m.insert(key, if r.is_ok() { 1 } else { 2 });
        }
        if let Err(e) = r {
            say(format!("Lyrics: whole-song translation failed ({e}), translating line by line"));
        }
        wake();
    });
    true
}

fn song_job(ls: &[String]) -> Result<(), String> {
    let block = ls.join("\n");
    if block.chars().count() > 4500 {
        return Err("song too long".to_string());
    }
    // Edge only: Google takes the text in a GET url (a 4500 char CJK block is tens of KB) and would be marked bad for ten
    // minutes, which would also block the line-by-line fallback below.
    if !usable(&sh().edge_bad) {
        return Err("Edge failed a short while ago".to_string());
    }
    let out = match edge(&[block]) {
        Ok(mut v) if !v.is_empty() => v.remove(0),
        Ok(_) => return Err("no answer".to_string()),
        Err(e) => {
            mark_bad(&sh().edge_bad);
            return Err(format!("Edge: {e}"));
        }
    };
    let out = out.replace("\r\n", "\n");
    let got: Vec<String> = out.trim_matches('\n').split('\n').map(|s| s.trim().to_string()).collect();
    if got.len() != ls.len() {
        return Err(format!("{} lines came back for {}", got.len(), ls.len()));
    }
    // A line that came back unchanged was not translated (the translator took an English-heavy song for English): it is not
    // kept, so it is asked again on its own and the translator sees only its Korean / Chinese / Japanese text.
    let pairs: Vec<(String, String)> =
        ls.iter().zip(got).filter(|(l, g)| wants(l) && !g.is_empty() && !g.eq_ignore_ascii_case(l) && !too_short(l, g)).map(|(l, g)| (l.clone(), g)).collect();
    if let Ok(mut d) = sh().done.write() {
        for (k, v) in &pairs {
            d.insert(k.clone(), v.clone());
        }
    }
    if let Ok(mut f) = sh().fresh.lock() {
        f.extend(pairs);
    }
    Ok(())
}

/// True for text that can be translated (Korean, Chinese or Japanese, not an artist name).
pub fn wants(s: &str) -> bool {
    needs(s) && !crate::roman::is_artist(s)
}

/// Like `get`, but also while the display switch is off (tag editor, "English tags" list). Unknown text is queued.
pub fn ask(s: &str) -> Option<String> {
    if !wants(s) {
        return None;
    }
    FORCE.store(true, Ordering::Relaxed);
    if let Some(t) = sh().done.read().ok().and_then(|d| d.get(s).cloned()) {
        return (!t.is_empty() && !t.eq_ignore_ascii_case(s)).then_some(t);
    }
    request(s);
    None
}

/// The English text of a title or album when it is already known, never queued (like `ask`, without the request and the mark).
pub fn peek(s: &str) -> Option<String> {
    if !wants(s) {
        return None;
    }
    let t = sh().done.read().ok().and_then(|d| d.get(s).cloned())?;
    (!t.is_empty() && !t.eq_ignore_ascii_case(s)).then_some(t)
}

/// What to draw for a title or album: with O on (romanized names) the English text when it is known, else the original.
/// Works while the G switch is off; an unknown text is queued.
pub fn shown(s: &str) -> Cow<'_, str> {
    if crate::roman::is_on() {
        if let Some(en) = ask(s) {
            return Cow::Owned(marked(s, en));
        }
    }
    Cow::Borrowed(s)
}

fn paused() -> bool {
    sh().paused_until.lock().ok().and_then(|p| *p).is_some_and(|t| Instant::now() < t)
}

fn request(s: &str) {
    if paused() {
        return;
    }
    let first = sh().pending.lock().map(|mut p| p.insert(s.to_string())).unwrap_or(false);
    if !first {
        return;
    }
    if official_tags_on() && sh().ctx.read().is_ok_and(|c| c.contains_key(s)) {
        official_request(s);
        return;
    }
    let Ok(mut tx) = sh().tx.lock() else { return };
    if tx.is_none() {
        let (t, rx) = mpsc::channel::<String>();
        *tx = Some(t);
        std::thread::spawn(move || worker(rx));
    }
    if let Some(t) = tx.as_ref() {
        let _ = t.send(s.to_string());
    }
}

/// Text with letters and none of Korean / Chinese / Japanese: an English (Latin) text.
fn latin(s: &str) -> bool {
    let s = s.trim();
    s.chars().any(|c| c.is_ascii_alphabetic()) && !crate::hangul::has(s) && !crate::chinese::has(s) && !crate::japanese::has(s)
}

/// Letters and digits of every script, lower case.
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Least confidence an answer needs: the artist (3) and at least two more points from the other tags.
const MIN_CONF: u32 = 5;

/// How sure we are that a web answer is the library song. The artist must match (else 0, a start of 3). More tags that agree =
/// more points; a tag that clearly disagrees takes points off. Tags the library or the answer lacks give nothing. Album names
/// only count when both are in the same script (a Korean album tag cannot equal an English answer).
///   album equal +2 · year equal +2, one year off +1, more off -3 · track equal +1, different -1
///   length within 3 s +3, within 10 s +1, more than 30 s off -3
fn confidence(lib: &Lib, c: &crate::tagsearch::TagCand) -> u32 {
    if !same_artist(&lib.artist, &c.artist) {
        return 0;
    }
    let mut pts: i32 = 3;
    let (la, ca) = (norm(&lib.album_tag), norm(&c.album));
    if !la.is_empty() && la == ca {
        pts += 2;
    }
    if let (Ok(a), Ok(b)) = (lib.year.trim().parse::<i32>(), c.year.trim().parse::<i32>()) {
        pts += match (a - b).abs() {
            0 => 2,
            1 => 1,
            _ => -3,
        };
    }
    if !lib.album {
        if let (true, Ok(t)) = (lib.track > 0, c.track.trim().parse::<u32>()) {
            pts += if t == lib.track { 1 } else { -1 };
        }
        if lib.secs > 0 && c.secs > 0 {
            pts += match lib.secs.abs_diff(c.secs) {
                0..=3 => 3,
                4..=10 => 1,
                31.. => -3,
                _ => 0,
            };
        }
    }
    pts.max(0) as u32
}

/// The artist of a web answer is the library artist: equal letters / digits (case ignored) of the tagged name, or of its English
/// text (your name, official name, romanization), for any name of a credit on either side. Short names (under 3 characters) must be equal.
fn same_artist(lib: &str, cand: &str) -> bool {
    let split = |s: &str| -> Vec<String> { s.split([';', '/', ',', '&']).map(norm).filter(|n| !n.is_empty()).collect() };
    let cands = split(cand);
    if cands.is_empty() {
        return false;
    }
    let mut names = split(lib);
    if let Some(e) = crate::roman::english_artist(lib).0 {
        names.extend(split(&e));
    }
    let long = |s: &str| s.chars().count() >= 3;
    names.iter().any(|n| cands.iter().any(|c| n == c || (long(n) && c.contains(n.as_str())) || (long(c) && n.contains(c.as_str()))))
}

/// The official English text of a library title / album: the sources of the tag finder in this order, the first answer of a
/// source counts when its text is English, not the original, and its artist is the library artist (`same_artist`). Gaps (`pace`) keep the sources' rate limits (iTunes about 20 / minute,
/// MusicBrainz 1 / second). `None` = nothing found (or the switch went off).
fn official_lookup(text: &str) -> Option<String> {
    let lib = sh().ctx.read().ok()?.get(text).cloned()?;
    let (artist, album) = (lib.artist.clone(), lib.album);
    // MusicBrainz keeps its own 1.1 s spacing inside `artsearch::mb_get`, so it gets no gap here
    for (i, (src, gap)) in [("iTunes", Duration::from_millis(3000)), ("MusicBrainz", Duration::ZERO), ("NetEase", GAP), ("Deezer", GAP)].into_iter().enumerate() {
        if !official_tags_on() {
            return None;
        }
        pace(i, gap);
        let found = crate::tagsearch::search(src, &artist, text);
        if let Ok(c) = found {
            // strict (user decision 2026-12-09): best answer by `confidence` (more tags equal = more sure), at least `MIN_CONF`
            let mut best: Option<(u32, &str)> = None;
            for f in &c {
                let t = if album { &f.album } else { &f.title };
                if !latin(t) || t.trim().eq_ignore_ascii_case(text.trim()) {
                    continue;
                }
                let s = confidence(&lib, f);
                if s >= MIN_CONF && best.is_none_or(|b| s > b.0) {
                    best = Some((s, t.trim()));
                }
            }
            if let Some((_, t)) = best {
                return Some(t.to_string());
            }
        }
    }
    None
}

/// Waits until `gap` has passed since the last request to source number `src` of `official_lookup`, then marks the request. The
/// pause comes only before a request that follows another one too soon: no sleep after the last request, none after an answer (R52).
fn pace(src: usize, gap: Duration) {
    static LAST: [Mutex<Option<Instant>>; 4] = [Mutex::new(None), Mutex::new(None), Mutex::new(None), Mutex::new(None)];
    let mut last = LAST[src % 4].lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        if t.elapsed() < gap {
            std::thread::sleep(gap - t.elapsed());
        }
    }
    *last = Some(Instant::now());
}

fn store(done: Vec<(String, String)>) {
    if done.is_empty() {
        return;
    }
    if let Ok(mut d) = sh().done.write() {
        for (k, v) in &done {
            d.insert(k.clone(), v.clone());
        }
    }
    if let Ok(mut f) = sh().fresh.lock() {
        f.extend(done);
    }
}

/// Queues a library title / album for the official-name thread (own thread: the slow web sources must not hold up the batches).
fn official_request(s: &str) {
    let Ok(mut tx) = sh().otx.lock() else { return };
    if tx.is_none() {
        let (t, rx) = mpsc::channel::<String>();
        *tx = Some(t);
        std::thread::spawn(move || official_worker(rx));
    }
    if let Some(t) = tx.as_ref() {
        let _ = t.send(s.to_string());
    }
}

fn official_worker(rx: mpsc::Receiver<String>) {
    while let Ok(text) = rx.recv() {
        if (!is_on() && !FORCE.load(Ordering::Relaxed)) || paused() {
            if let Ok(mut p) = sh().pending.lock() {
                p.remove(&text);
            }
            continue;
        }
        match official_lookup(&text) {
            Some(en) => {
                if let Ok(mut o) = sh().off.write() {
                    o.insert(text.clone());
                }
                if let Ok(mut f) = sh().off_fresh.lock() {
                    f.push(text.clone());
                }
                store(vec![(text.clone(), en)]);
            }
            None => {
                // nothing official: the machine translation, as before
                let (done, err) = translate_batch(std::slice::from_ref(&text));
                store(done);
                if let Some(e) = err {
                    if let Ok(mut p) = sh().paused_until.lock() {
                        *p = Some(Instant::now() + PAUSE);
                    }
                    say(format!("Translation paused for 2 minutes: {e}"));
                }
            }
        }
        if let Ok(mut p) = sh().pending.lock() {
            p.remove(&text);
        }
        wake();
    }
}

/// Counts finished translation jobs (every `wake`): a cache of answers is stale when it changes.
static REV: AtomicU32 = AtomicU32::new(0);

pub fn rev() -> u32 {
    REV.load(Ordering::Relaxed)
}

fn wake() {
    REV.fetch_add(1, Ordering::Relaxed);
    if let Ok(r) = sh().repaint.lock() {
        if let Some(f) = r.as_ref() {
            f();
        }
    }
}

fn worker(rx: mpsc::Receiver<String>) {
    let mut failing = false;
    while let Ok(first) = rx.recv() {
        std::thread::sleep(COLLECT);
        let mut batch = vec![first];
        let mut chars = batch[0].chars().count();
        while batch.len() < BATCH_MAX {
            match rx.try_recv() {
                Ok(t) => {
                    chars += t.chars().count();
                    batch.push(t);
                    if chars >= BATCH_CHARS {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let drop_all = |texts: &[String]| {
            if let Ok(mut p) = sh().pending.lock() {
                for t in texts {
                    p.remove(t);
                }
            }
        };
        if (!is_on() && !FORCE.load(Ordering::Relaxed)) || paused() {
            drop_all(&batch);
            continue;
        }
        let (done, err) = translate_batch(&batch);
        if !done.is_empty() {
            if let Ok(mut d) = sh().done.write() {
                for (k, v) in &done {
                    d.insert(k.clone(), v.clone());
                }
            }
            if let Ok(mut f) = sh().fresh.lock() {
                f.extend(done);
            }
        }
        match err {
            None => {
                if failing {
                    failing = false;
                    say("Translation works again".to_string());
                }
            }
            Some(e) => {
                failing = true;
                if let Ok(mut p) = sh().paused_until.lock() {
                    *p = Some(Instant::now() + PAUSE);
                }
                say(format!("Translation paused for 2 minutes: {e}"));
            }
        }
        // texts without an answer are asked for again by the drawing code once the pause is over
        drop_all(&batch);
        wake();
        std::thread::sleep(GAP);
    }
}

fn usable(slot: &Mutex<Option<Instant>>) -> bool {
    !slot.lock().ok().and_then(|b| *b).is_some_and(|t| Instant::now() < t)
}

fn mark_bad(slot: &Mutex<Option<Instant>>) {
    if let Ok(mut b) = slot.lock() {
        *b = Some(Instant::now() + BAD);
    }
}

/// Edge first (the whole batch in one request), then Google (one request per text). An endpoint that failed is skipped for
/// ten minutes. Returns what was translated and, when something failed, the reason.
fn translate_batch(texts: &[String]) -> (Vec<(String, String)>, Option<String>) {
    let (mut done, err) = translate_auto(texts);
    fix_unchanged(&mut done);
    (done, err)
}

/// A single-line text that came back unchanged was not translated: the translator took the mixed line (English + Korean /
/// Japanese / Chinese) for English. Ask Google again with the source language known from the script. A whole-song block has
/// many lines and is left alone: `song_job` asks the unchanged lines again one by one.
fn fix_unchanged(done: &mut [(String, String)]) {
    for (k, v) in done.iter_mut() {
        if k.contains('\n') || !(v.is_empty() || v.eq_ignore_ascii_case(k) || too_short(k, v)) {
            continue;
        }
        let Some(sl) = src_lang(k) else { continue };
        if !usable(&sh().google_bad) {
            break;
        }
        match google_from(k, sl) {
            Ok(o) if !o.eq_ignore_ascii_case(k) && (v.is_empty() || v.eq_ignore_ascii_case(k) || words(&o) > words(v)) => *v = o,
            Ok(_) => {}
            Err(_) => mark_bad(&sh().google_bad),
        }
        std::thread::sleep(GAP);
    }
}

fn translate_auto(texts: &[String]) -> (Vec<(String, String)>, Option<String>) {
    let mut errs: Vec<String> = vec![];
    if usable(&sh().edge_bad) {
        match edge(texts) {
            Ok(v) => return (texts.iter().cloned().zip(v).collect(), None),
            Err(e) => {
                mark_bad(&sh().edge_bad);
                errs.push(format!("Edge: {e}"));
            }
        }
    }
    if usable(&sh().google_bad) {
        let mut out: Vec<(String, String)> = vec![];
        let mut g_err: Option<String> = None;
        for t in texts {
            match google(t) {
                Ok(o) => out.push((t.clone(), o)),
                Err(e) => {
                    mark_bad(&sh().google_bad);
                    g_err = Some(format!("Google: {e}"));
                    break;
                }
            }
            std::thread::sleep(GAP);
        }
        match g_err {
            None => return (out, None), // Google worked, whatever Edge did
            Some(e) if !out.is_empty() => return (out, Some(e)),
            Some(e) => errs.push(e),
        }
    }
    if errs.is_empty() {
        // both were left alone because they failed lately: try Edge again rather than give up for good
        if let Ok(mut b) = sh().edge_bad.lock() {
            *b = None;
        }
        errs.push("both endpoints failed a short while ago".to_string());
    }
    (vec![], Some(errs.join("; ")))
}

/// Source language from the script of `s`: Hangul = Korean, kana = Japanese, Han only = Chinese. `None` when `s` has none of them.
/// Words of an answer: parts with a letter or a digit.
fn words(s: &str) -> usize {
    s.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// The answer has fewer words than the source has Korean / Japanese / Chinese words: the translator dropped something
/// (`옜다, 눈물` came back as `Tears`). Such an answer is asked again on its own.
fn too_short(src: &str, out: &str) -> bool {
    let n = src.split_whitespace().filter(|w| needs(w)).count();
    n >= 2 && words(out) < n
}

fn src_lang(s: &str) -> Option<&'static str> {
    if crate::hangul::has(s) {
        Some("ko")
    } else if crate::japanese::has(s) {
        Some("ja")
    } else if crate::chinese::has(s) {
        Some("zh-CN")
    } else {
        None
    }
}

fn google(text: &str) -> Result<String, String> {
    google_from(text, "auto")
}

/// Google with a fixed source language (`sl`). With `auto` an English-heavy mixed line is taken for English and comes back unchanged.
fn google_from(text: &str, sl: &str) -> Result<String, String> {
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl={}&tl=en&dt=t&q={}", sl, crate::lysearch::uenc(text));
    let (st, body) = crate::lysearch::http(&url, None, &[], UA)?;
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    parse_google(&body)
}

/// `[[["Hello","안녕",null,null,10],...],null,"ko",...]`: the first parts of the first list, joined.
fn parse_google(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("bad answer ({e})"))?;
    let parts = v.get(0).and_then(Value::as_array).ok_or("empty answer")?;
    let out: String = parts.iter().filter_map(|p| p.get(0).and_then(Value::as_str)).collect();
    let out = out.trim().to_string();
    if out.is_empty() {
        Err("empty answer".to_string())
    } else {
        Ok(out)
    }
}

/// One request for the whole batch: `["텍스트", ...]` in, one answer per text out, same order.
fn edge(texts: &[String]) -> Result<Vec<String>, String> {
    let body = Value::Array(texts.iter().map(|t| Value::String(t.clone())).collect()).to_string();
    let hdr = [("Content-Type", "application/json"), ("Accept", "application/json")];
    let (st, answer) = crate::lysearch::http("https://edge.microsoft.com/translate/translatetext?to=en", Some(&body), &hdr, UA)?;
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    let out = parse_edge(&answer)?;
    if out.len() != texts.len() {
        return Err(format!("answer has {} items for {} texts", out.len(), texts.len()));
    }
    Ok(out)
}

/// A list with one item per text. An item is a plain string, or an object holding the text: `{"translations":[{"text":..}]}`,
/// `{"text":..}` or `{"translation":..}`. Anything else (an error object, an HTML page) is an error. An empty text is kept
/// as empty, so the app does not ask for it again.
fn parse_edge(body: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("bad answer ({e})"))?;
    let list = v.as_array().ok_or("answer is not a list")?;
    if list.is_empty() {
        return Err("empty answer".to_string());
    }
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let t = item
            .as_str()
            .or_else(|| item.get("translations").and_then(|t| t.get(0)).and_then(|t| t.get("text")).and_then(Value::as_str))
            .or_else(|| item.get("text").and_then(Value::as_str))
            .or_else(|| item.get("translation").and_then(Value::as_str))
            .ok_or("unknown answer item")?;
        out.push(t.trim().to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{parse_edge, parse_google};

    #[test]
    fn google_answer() {
        let a = r#"[[["Spring day","봄날",null,null,10]],null,"ko",null,null,null,1,[],[["ko"],null,[1],["ko"]]]"#;
        assert_eq!(parse_google(a).unwrap(), "Spring day");
        let two = r#"[[["Hello ","안녕 ",null,null,3],["world","세계",null,null,3]],null,"ko"]"#;
        assert_eq!(parse_google(two).unwrap(), "Hello world");
        assert!(parse_google("[]").is_err());
        assert!(parse_google("<html>").is_err());
    }

    #[test]
    fn short_answer() {
        use super::too_short;
        assert!(too_short("옜다, 눈물", "Tears"));
        assert!(!too_short("옜다, 눈물", "Here, tears"));
        assert!(!too_short("눈물", "Tears"));
        assert!(!too_short("사랑해 너무", "I love you so much"));
    }

    #[test]
    fn edge_answer() {
        assert_eq!(parse_edge(r#"["Spring day","Hello"]"#).unwrap(), vec!["Spring day", "Hello"]);
        let a = r#"[{"detectedLanguage":{"language":"ko","score":1.0},"translations":[{"text":"Spring day","to":"en"}]},{"translations":[{"text":" Hello ","to":"en"}]}]"#;
        assert_eq!(parse_edge(a).unwrap(), vec!["Spring day", "Hello"]);
        assert_eq!(parse_edge(r#"[{"text":"A"},{"translation":"B"}]"#).unwrap(), vec!["A", "B"]);
        assert_eq!(parse_edge(r#"["",""]"#).unwrap(), vec!["", ""]);
        assert!(parse_edge("[]").is_err());
        assert!(parse_edge(r#"{"error":{"code":401000}}"#).is_err());
        assert!(parse_edge(r#"[1,2]"#).is_err());
        assert!(parse_edge("<html>captcha</html>").is_err());
    }
}
