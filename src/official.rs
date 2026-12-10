//! Official English names of artists, from MusicBrainz aliases (online, no key; the data is CC0). Only Korean, Chinese and
//! Japanese artist names of the library are asked for, one per second in the background (the rate limit and retries of
//! `artsearch::mb_fetch`). An answer is kept in memory and in the database (table `official`; an empty name means MusicBrainz
//! has none, so it is not asked again). `roman::get` reads this table before the offline rules, so a name without an official
//! English name still gets its Revised Romanization / pinyin / romaji.
//! A match counts only when the MusicBrainz artist (or one of its aliases) has exactly the text of the tag and the search score
//! is high; two equally good artists mean the name is ambiguous and nothing is used.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_secs(120); // after a failed request
const MIN_SCORE: i64 = 90;

static ON: AtomicBool = AtomicBool::new(false);

struct Shared {
    done: RwLock<HashMap<String, String>>,
    pending: Mutex<HashSet<String>>,
    fresh: Mutex<Vec<(String, String, String)>>, // (name, official name or empty, MusicBrainz id)
    msg: Mutex<Option<String>>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    tx: Mutex<Option<mpsc::Sender<String>>>,
    paused_until: Mutex<Option<Instant>>,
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
    })
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Called once with a closure that wakes the UI (a finished lookup needs a redraw).
pub fn set_repaint(f: Box<dyn Fn() + Send + Sync>) {
    if let Ok(mut r) = sh().repaint.lock() {
        *r = Some(f);
    }
}

/// Fills the table with what the database kept.
pub fn seed(items: HashMap<String, String>) {
    if let Ok(mut d) = sh().done.write() {
        d.extend(items);
    }
}

/// Forgets everything held in memory (the app clears the database table).
pub fn clear() {
    if let Ok(mut d) = sh().done.write() {
        d.clear();
    }
    if let Ok(mut f) = sh().fresh.lock() {
        f.clear();
    }
}

/// New answers since the last call (for the database): (name, official name or empty, MusicBrainz id).
pub fn take_fresh() -> Vec<(String, String, String)> {
    sh().fresh.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}

/// A short status text (lookup paused), once.
pub fn take_msg() -> Option<String> {
    sh().msg.lock().ok().and_then(|mut m| m.take())
}

fn say(s: String) {
    if let Ok(mut m) = sh().msg.lock() {
        *m = Some(s);
    }
}

fn wake() {
    if let Ok(r) = sh().repaint.lock() {
        if let Some(f) = r.as_ref() {
            f();
        }
    }
}

fn cjk(s: &str) -> bool {
    crate::hangul::has(s) || crate::chinese::has(s) || crate::japanese::has(s)
}

/// The official English name of an artist of the library, when lookup is on and it is known. Otherwise `None`; an unknown
/// name is queued for the background thread.
pub fn get(s: &str) -> Option<String> {
    if !is_on() {
        return None;
    }
    if let Some(o) = sh().done.read().ok().and_then(|d| d.get(s).cloned()) {
        return (!o.is_empty()).then_some(o);
    }
    if cjk(s) && crate::roman::is_artist(s) {
        request(s);
    }
    None
}

/// Like `get`, but never starts a lookup: only an answer that is already known (the A-Z strip asks about every row, R116).
pub fn peek(s: &str) -> Option<String> {
    if !is_on() {
        return None;
    }
    sh().done.read().ok().and_then(|d| d.get(s).cloned()).filter(|o| !o.is_empty())
}

/// True while the lookup of this name is still open: lookup on, a CJK artist name of the library, no answer yet, not paused.
pub fn pending(s: &str) -> bool {
    is_on() && !paused() && cjk(s) && crate::roman::is_artist(s) && sh().done.read().is_ok_and(|d| !d.contains_key(s))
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

fn worker(rx: mpsc::Receiver<String>) {
    let mut failing = false;
    while let Ok(name) = rx.recv() {
        let drop_it = |name: &str| {
            if let Ok(mut p) = sh().pending.lock() {
                p.remove(name);
            }
        };
        if !is_on() || paused() {
            drop_it(&name);
            continue;
        }
        match lookup(&name) {
            Ok(found) => {
                failing = false;
                let (out, id) = found.unwrap_or_default();
                if let Ok(mut d) = sh().done.write() {
                    d.insert(name.clone(), out.clone());
                }
                if let Ok(mut f) = sh().fresh.lock() {
                    f.push((name.clone(), out, id));
                }
                drop_it(&name);
                wake();
            }
            Err(e) => {
                if !failing {
                    say(format!("Official artist names paused for 2 minutes: {e}"));
                }
                failing = true;
                if let Ok(mut p) = sh().paused_until.lock() {
                    *p = Some(Instant::now() + PAUSE);
                }
                drop_it(&name); // asked for again by the drawing code after the pause
            }
        }
    }
}

/// One MusicBrainz search. `Ok(None)` = answered, no usable official name. `Err` = no answer (network, overload): not cached.
fn lookup(name: &str) -> Result<Option<(String, String)>, String> {
    let lucene = |s: &str| s.replace(['"', '\\'], " ");
    let q = format!("artist:\"{0}\" OR alias:\"{0}\"", lucene(name));
    let url = format!("https://musicbrainz.org/ws/2/artist/?query={}&fmt=json&limit=10", crate::lysearch::uenc(&q));
    let (st, body) = crate::artsearch::mb_fetch(&url)?;
    if st == 503 || st == 429 {
        return Err(format!("MusicBrainz busy (HTTP {st})"));
    }
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    pick(name, &body)
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The official English name for `name` out of a MusicBrainz artist search answer, with the artist id.
fn pick(name: &str, body: &str) -> Result<Option<(String, String)>, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("unreadable answer ({e})"))?;
    let list = v.get("artists").and_then(Value::as_array).ok_or("unexpected answer")?;
    // artists whose name or alias is exactly the tag text, with a high score
    let mut hits: Vec<(i64, &Value)> = list
        .iter()
        .filter_map(|a| {
            let score = a.get("score").and_then(Value::as_i64).unwrap_or(0);
            let exact = a.get("name").and_then(Value::as_str).is_some_and(|n| same(n, name))
                || a.get("aliases").and_then(Value::as_array).is_some_and(|al| al.iter().any(|x| x.get("name").and_then(Value::as_str).is_some_and(|n| same(n, name))));
            (exact && score >= MIN_SCORE).then_some((score, a))
        })
        .collect();
    hits.sort_by(|x, y| y.0.cmp(&x.0));
    let Some(&(top, best)) = hits.first() else { return Ok(None) };
    if hits.get(1).is_some_and(|(s, _)| *s == top) {
        return Ok(None); // two equally good artists: the name is ambiguous
    }
    let id = best.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(english(best, name).map(|o| (o, id)))
}

/// An English alias that is not a search hint.
fn is_en(x: &Value) -> bool {
    x.get("locale").and_then(Value::as_str).is_some_and(|l| l == "en" || l.starts_with("en_") || l.starts_with("en-")) && x.get("type").and_then(Value::as_str) != Some("Search hint")
}

fn alias_text(x: &Value) -> String {
    x.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// The English alias marked primary, else any English alias, else the artist name itself when it is Latin text.
fn english(a: &Value, name: &str) -> Option<String> {
    let empty = Vec::new();
    let aliases = a.get("aliases").and_then(Value::as_array).unwrap_or(&empty);
    let en: Vec<&Value> = aliases.iter().filter(|x| is_en(x)).collect();
    let primary = en.iter().find(|x| x.get("primary").and_then(Value::as_bool) == Some(true)).map(|x| alias_text(x)).filter(|t| !t.is_empty());
    let any = en.iter().map(|x| alias_text(x)).find(|t| !t.is_empty());
    let own = a.get("name").and_then(Value::as_str).map(|n| n.trim().to_string());
    let out = primary.or(any).or(own)?;
    (!out.is_empty() && !cjk(&out) && !same(&out, name)).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::pick;

    fn id_out(r: Result<Option<(String, String)>, String>) -> Option<(String, String)> {
        r.unwrap()
    }

    #[test]
    fn primary_english_alias() {
        let a = r#"{"artists":[{"id":"abc","score":100,"name":"周杰倫","sort-name":"Chou, Jay","aliases":[{"name":"Jay Chou","locale":"en","primary":true,"type":"Artist name"},{"name":"周杰伦","locale":"zh","primary":null,"type":null}]}]}"#;
        assert_eq!(id_out(pick("周杰倫", a)), Some(("Jay Chou".into(), "abc".into())));
        assert_eq!(id_out(pick("周杰伦", a)), Some(("Jay Chou".into(), "abc".into()))); // matched through the alias
    }

    #[test]
    fn english_alias_choice() {
        let a = r#"{"artists":[{"id":"i","score":100,"name":"아이유","aliases":[{"name":"IU hint","locale":"en","primary":true,"type":"Search hint"},{"name":"Lee Ji-eun","locale":"en","primary":false,"type":"Artist name"},{"name":"IU","locale":"en","primary":true,"type":"Artist name"}]}]}"#;
        assert_eq!(id_out(pick("아이유", a)).unwrap().0, "IU");
        let b = r#"{"artists":[{"id":"i","score":100,"name":"아이유","aliases":[{"name":"Lee Ji-eun","locale":"en","primary":false,"type":"Artist name"}]}]}"#;
        assert_eq!(id_out(pick("아이유", b)).unwrap().0, "Lee Ji-eun");
    }

    #[test]
    fn latin_artist_name_when_matched_by_alias() {
        let a = r#"{"artists":[{"id":"b","score":100,"name":"BTS","aliases":[{"name":"방탄소년단","locale":"ko","primary":true,"type":"Artist name"}]}]}"#;
        assert_eq!(id_out(pick("방탄소년단", a)), Some(("BTS".into(), "b".into())));
    }

    #[test]
    fn no_usable_name() {
        // not Latin, no English alias
        let a = r#"{"artists":[{"id":"x","score":100,"name":"周杰倫","aliases":[{"name":"周杰伦","locale":"zh"}]}]}"#;
        assert_eq!(id_out(pick("周杰倫", a)), None);
        // low score
        let b = r#"{"artists":[{"id":"x","score":60,"name":"周杰倫","aliases":[{"name":"Jay Chou","locale":"en","primary":true}]}]}"#;
        assert_eq!(id_out(pick("周杰倫", b)), None);
        // the text is not the name or an alias of any hit
        let c = r#"{"artists":[{"id":"x","score":100,"name":"周杰倫專輯","aliases":[{"name":"Other","locale":"en","primary":true}]}]}"#;
        assert_eq!(id_out(pick("周杰倫", c)), None);
        // nothing found
        assert_eq!(id_out(pick("周杰倫", r#"{"artists":[]}"#)), None);
    }

    #[test]
    fn ambiguous_name_is_not_used() {
        let a = r#"{"artists":[{"id":"1","score":100,"name":"김민","aliases":[{"name":"Kim Min","locale":"en","primary":true}]},{"id":"2","score":100,"name":"김민","aliases":[{"name":"Kim Min-a","locale":"en","primary":true}]}]}"#;
        assert_eq!(id_out(pick("김민", a)), None);
        // a clearly better score wins
        let b = r#"{"artists":[{"id":"1","score":100,"name":"김민","aliases":[{"name":"Kim Min","locale":"en","primary":true}]},{"id":"2","score":92,"name":"김민","aliases":[{"name":"Kim Min-a","locale":"en","primary":true}]}]}"#;
        assert_eq!(id_out(pick("김민", b)), Some(("Kim Min".into(), "1".into())));
    }

    #[test]
    fn bad_answers_are_errors() {
        assert!(pick("x", "<html>").is_err());
        assert!(pick("x", r#"{"error":"Your requests are exceeding the allowable rate limit."}"#).is_err());
    }
}
