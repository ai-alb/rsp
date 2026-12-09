//! English translation of song titles and album names (online, no key, no card). Two unofficial web endpoints, tried in
//! this order: Google (`translate.googleapis.com`, client gtx) and Microsoft Edge (`api-edge.cognitive.microsofttranslator.com`
//! with the token of `edge.microsoft.com/translate/auth`). Both may break or block at any time; then translation pauses for a
//! while and says so. The text of the titles goes to Google / Microsoft. Only Korean, Chinese and Japanese text is sent.
//! The drawing code asks `get`; a text that is not known yet is queued for one background thread and shows up when done.
//! Results are kept in memory and in the database (table `trans`, written by the app from `take_fresh`).
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0";
const MAX_CHARS: usize = 300;
const GAP: Duration = Duration::from_millis(300); // between two requests
const PAUSE: Duration = Duration::from_secs(120); // after both endpoints failed
const BAD: Duration = Duration::from_secs(600); // an endpoint that failed is left alone this long
const TOKEN_LIFE: Duration = Duration::from_secs(480);

static ON: AtomicBool = AtomicBool::new(false);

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
    token: Mutex<Option<(String, Instant)>>,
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
        token: Default::default(),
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
        return (!t.is_empty() && !t.eq_ignore_ascii_case(s)).then_some(t);
    }
    request(s);
    None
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

fn wake() {
    if let Ok(r) = sh().repaint.lock() {
        if let Some(f) = r.as_ref() {
            f();
        }
    }
}

fn worker(rx: mpsc::Receiver<String>) {
    let mut failing = false;
    while let Ok(text) = rx.recv() {
        let drop_it = |text: &str| {
            if let Ok(mut p) = sh().pending.lock() {
                p.remove(text);
            }
        };
        if !is_on() || paused() {
            drop_it(&text);
            continue;
        }
        match translate(&text) {
            Ok(t) => {
                if failing {
                    failing = false;
                    say("Translation works again".to_string());
                }
                if let Ok(mut d) = sh().done.write() {
                    d.insert(text.clone(), t.clone());
                }
                if let Ok(mut f) = sh().fresh.lock() {
                    f.push((text.clone(), t));
                }
                drop_it(&text);
                wake();
            }
            Err(e) => {
                failing = true;
                if let Ok(mut p) = sh().paused_until.lock() {
                    *p = Some(Instant::now() + PAUSE);
                }
                say(format!("Translation paused for 2 minutes: {e}"));
                drop_it(&text);
            }
        }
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

/// Google first, then Edge. An endpoint that failed is skipped for ten minutes.
fn translate(text: &str) -> Result<String, String> {
    let mut errs: Vec<String> = vec![];
    if usable(&sh().google_bad) {
        match google(text) {
            Ok(t) => return Ok(t),
            Err(e) => {
                mark_bad(&sh().google_bad);
                errs.push(format!("Google: {e}"));
            }
        }
    }
    if usable(&sh().edge_bad) {
        match edge(text) {
            Ok(t) => return Ok(t),
            Err(e) => {
                mark_bad(&sh().edge_bad);
                errs.push(format!("Edge: {e}"));
            }
        }
    }
    if errs.is_empty() {
        // both were left alone because they failed lately: try Google again rather than give up for good
        if let Ok(mut b) = sh().google_bad.lock() {
            *b = None;
        }
        errs.push("both endpoints failed a short while ago".to_string());
    }
    Err(errs.join("; "))
}

fn google(text: &str) -> Result<String, String> {
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=en&dt=t&q={}", crate::lysearch::uenc(text));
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

fn edge_token() -> Result<String, String> {
    if let Some((t, at)) = sh().token.lock().ok().and_then(|t| t.clone()) {
        if at.elapsed() < TOKEN_LIFE {
            return Ok(t);
        }
    }
    let (st, body) = crate::lysearch::http("https://edge.microsoft.com/translate/auth", None, &[], UA)?;
    let t = body.trim().to_string();
    if !(200..300).contains(&st) || t.len() < 40 {
        return Err(format!("no token (HTTP {st})"));
    }
    if let Ok(mut s) = sh().token.lock() {
        *s = Some((t.clone(), Instant::now()));
    }
    Ok(t)
}

fn edge(text: &str) -> Result<String, String> {
    let token = edge_token()?;
    let auth = format!("Bearer {token}");
    let body = Value::Array(vec![serde_json::json!({ "Text": text })]).to_string();
    let hdr = [("Authorization", auth.as_str()), ("Content-Type", "application/json"), ("Accept", "application/json")];
    let (st, answer) = crate::lysearch::http("https://api-edge.cognitive.microsofttranslator.com/translate?api-version=3.0&to=en", Some(&body), &hdr, UA)?;
    if !(200..300).contains(&st) {
        if st == 401 || st == 403 {
            if let Ok(mut s) = sh().token.lock() {
                *s = None;
            }
        }
        return Err(format!("HTTP {st}"));
    }
    parse_edge(&answer)
}

/// `[{"detectedLanguage":{...},"translations":[{"text":"Hello","to":"en"}]}]`
fn parse_edge(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("bad answer ({e})"))?;
    let out = v.get(0).and_then(|x| x.get("translations")).and_then(|t| t.get(0)).and_then(|t| t.get("text")).and_then(Value::as_str).ok_or("empty answer")?;
    let out = out.trim().to_string();
    if out.is_empty() {
        Err("empty answer".to_string())
    } else {
        Ok(out)
    }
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
    fn edge_answer() {
        let a = r#"[{"detectedLanguage":{"language":"ko","score":1.0},"translations":[{"text":"Spring day","to":"en"}]}]"#;
        assert_eq!(parse_edge(a).unwrap(), "Spring day");
        assert!(parse_edge("[]").is_err());
        assert!(parse_edge(r#"{"error":{"code":401000}}"#).is_err());
    }
}
