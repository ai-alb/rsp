// Lyrics search (no UI): LRCLIB like the HTML (lyQuery / lyGet / lyCandidates / lyScore) plus Musixmatch and NetEase,
// a port of reference/lyrics_helper.py, so the exe needs no Python helper. Everything here blocks: call it from a thread.
use regex::Regex;
use serde_json::Value;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

macro_rules! re {
    ($p:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($p).unwrap())
    }};
}

pub(crate) const UA_WEB: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";
const UA_APP: &str = "rsmus (private music player; lrclib.net lookups)";
const LRC_API: &str = "https://lrclib.net/api/";
const NE: &str = "https://music.163.com/";

/// One match from any source (the HTML's candidate object).
#[derive(Clone, Default, Debug)]
pub struct Cand {
    pub id: String,
    pub track: String,
    pub artist: String,
    pub album: String,
    pub dur: f64,
    pub instr: bool,
    pub synced: String,
    pub plain: String,
    pub src: &'static str,
}

impl Cand {
    /// HTML lyType.
    pub fn kind(&self) -> &'static str {
        if self.instr {
            "Instrumental"
        } else if !self.synced.trim().is_empty() {
            "Synced"
        } else if !self.plain.trim().is_empty() {
            "Plain"
        } else {
            "No lyrics"
        }
    }
}

/// HTML lyQuery: artist + title cleaned of track numbers, brackets and "feat.".
#[derive(Clone, Default, Debug)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub clean: String,
}

pub fn query_of(title: &str, artist: &str) -> Query {
    // track number prefix: "01 - ", "02.", "7. "; not "2-Step" or "7-Eleven" (one digit, no space after the separator)
    let mut title = re!(r"^\s*(?:\d{2,3}\s*[-._)]\s*|\d{1,3}\s*[-._)]\s+)").replace(title.trim(), "").into_owned();
    let mut artist = artist.trim().to_string();
    if artist.is_empty() {
        let m = re!(r"^(.+?)\s+-\s+(.+)$").captures(&title).map(|c| (c[1].trim().to_string(), c[2].trim().to_string()));
        if let Some((a, t)) = m {
            artist = a;
            title = t;
        }
    }
    let artist = re!(r"(?i)\s*(?:;|\s+feat\.?\s|\s+ft\.?\s|\s+featuring\s)\s*").split(&artist).next().unwrap_or("").trim().to_string();
    let c = re!(r"\s*[\(\[（［【].*?[\)\]）］】]\s*").replace_all(&title, " ").into_owned();
    let c = re!(r"(?i)\s+-\s+(?:remaster|live|mono|stereo|single|radio|version|edit).*$").replace(&c, "").into_owned();
    let clean = re!(r"\s+").replace_all(&c, " ").trim().to_string();
    Query { title, artist, clean }
}

/// The text the search box starts with (HTML: artist + clean title).
pub fn default_text(q: &Query) -> String {
    let t = if q.clean.is_empty() { &q.title } else { &q.clean };
    format!("{}{}", if q.artist.is_empty() { String::new() } else { format!("{} ", q.artist) }, t).trim().to_string()
}

// ------------------------------------------------------------------ http
pub(crate) fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build(); // Windows: the system's TLS (Schannel), no extra C build
        let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(12))).http_status_as_error(false).tls_config(tls).build();
        ureq::Agent::new_with_config(cfg)
    })
}

/// (status, body). `post` = form body. Errors read like the helper's SourceError.
pub(crate) fn http(url: &str, post: Option<&str>, headers: &[(&str, &str)], ua: &str) -> Result<(u16, String), String> {
    let unreach = |e: ureq::Error| format!("unreachable ({e})");
    let mut resp = match post {
        Some(body) => {
            let mut r = agent().post(url).header("User-Agent", ua);
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            r.send(body).map_err(unreach)?
        }
        None => {
            let mut r = agent().get(url).header("User-Agent", ua);
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            r.call().map_err(unreach)?
        }
    };
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(unreach)?;
    Ok((status, text))
}

pub(crate) fn http_json(url: &str, post: Option<&str>, headers: &[(&str, &str)]) -> Result<Value, String> {
    let (st, text) = http(url, post, headers, UA_WEB)?;
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    serde_json::from_str(&text).map_err(|e| format!("unreachable ({e})"))
}

/// JS encodeURIComponent.
pub(crate) fn uenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn idstr(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn sv(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

// ---------------------------------------------------------------------- LRCLIB
/// HTML lyGet: 404 = no match, anything else but 2xx is an error.
fn lrclib_get(path: &str) -> Result<Vec<Value>, String> {
    let (st, text) = http(&format!("{LRC_API}{path}"), None, &[], UA_APP)?;
    if st == 404 {
        return Ok(vec![]);
    }
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Array(a)) => Ok(a),
        Ok(v @ Value::Object(_)) => Ok(vec![v]),
        Ok(_) => Ok(vec![]),
        Err(e) => Err(format!("unreadable answer ({e})")),
    }
}

fn lrclib_cand(x: &Value) -> Option<Cand> {
    let id = idstr(&x["id"]);
    if id.is_empty() {
        return None;
    }
    Some(Cand {
        id,
        track: sv(&x["trackName"]),
        artist: sv(&x["artistName"]),
        album: sv(&x["albumName"]),
        dur: x["duration"].as_f64().unwrap_or(0.0),
        instr: x["instrumental"].as_bool().unwrap_or(false),
        synced: sv(&x["syncedLyrics"]),
        plain: sv(&x["plainLyrics"]),
        src: "LRCLIB",
    })
}

fn ly_norm(s: &str) -> String {
    let l = s.to_lowercase();
    let d: String = l.nfkd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect();
    // NFKD above already turned full-width ( ) [ ] into ASCII; a title that is one bracket keeps its text
    let cut = re!(r"\(.*?\)|\[.*?\]|【.*?】").replace_all(&d, " ");
    let d = if cut.chars().any(char::is_alphanumeric) { cut.into_owned() } else { d };
    let d = re!(r"\b(?:feat|ft|featuring)\b.*$").replace(&d, " ").into_owned();
    // letters and digits of every script (CJK titles must not normalise to an empty string)
    re!(r"[^\p{L}\p{M}\p{N}]+").replace_all(&d, " ").trim().to_string()
}

/// HTML lyScore: ranking only, nothing is dropped.
fn ly_score(x: &Cand, q: &Query, dur: f64) -> i32 {
    let nt = ly_norm(if q.clean.is_empty() { &q.title } else { &q.clean });
    let nt0 = ly_norm(&q.title);
    let na = ly_norm(&q.artist);
    let xt = ly_norm(&x.track);
    let xa = ly_norm(&x.artist);
    let mut sc = 0;
    if !xt.is_empty() && (xt == nt || xt == nt0) {
        sc += 4;
    } else if !xt.is_empty() && !nt.is_empty() && (xt.contains(&nt) || nt.contains(&xt)) {
        sc += 1;
    }
    if !na.is_empty() {
        if xa == na {
            sc += 3;
        } else if !xa.is_empty() && (xa.contains(&na) || na.contains(&xa)) {
            sc += 2;
        }
    }
    if dur > 0.0 && x.dur > 0.0 {
        let d = (x.dur - dur).abs();
        sc += if d <= 3.0 {
            6
        } else if d <= 6.0 {
            3
        } else if d <= 10.0 {
            0
        } else if d <= 30.0 {
            -4
        } else {
            -8
        };
    }
    sc += match x.kind() {
        "Synced" => 3,
        "Plain" => 1,
        _ => -2,
    };
    sc
}

/// Bulk lookup: an entry whose length differs from the song by more than this many seconds is another version (R272).
const SYNC_MAX_DIFF: f64 = 10.0;

/// HTML lyPick with duration 0 and needSync: the best entry that has synced lyrics (title must match, artist too when known).
/// `dur` = song length in seconds (0 = unknown): entries more than `SYNC_MAX_DIFF` away are skipped, the nearest length wins a tie (R272).
fn ly_pick_synced(arr: &[Value], q: &Query, dur: f64) -> Option<String> {
    let nt = ly_norm(if q.clean.is_empty() { &q.title } else { &q.clean });
    let nt0 = ly_norm(&q.title);
    let na = ly_norm(&q.artist);
    let mut best: Option<String> = None;
    let mut bs = -1;
    let mut bd = f64::MAX; // length difference of `best`, MAX = unknown
    for x in arr {
        if x["instrumental"].as_bool().unwrap_or(false) {
            continue;
        }
        let syn = sv(&x["syncedLyrics"]).trim().to_string();
        if syn.is_empty() {
            continue;
        }
        let cd = x["duration"].as_f64().unwrap_or(0.0);
        let diff = if dur > 0.0 && cd > 0.0 { (dur - cd).abs() } else { f64::MAX };
        if diff != f64::MAX && diff > SYNC_MAX_DIFF {
            continue;
        }
        let xt = ly_norm(&sv(&x["trackName"]));
        let xa = ly_norm(&sv(&x["artistName"]));
        let mut sc = 0;
        if !xt.is_empty() && (xt == nt || xt == nt0) {
            sc += 4;
        } else if !xt.is_empty() && !nt.is_empty() && (xt.contains(&nt) || nt.contains(&xt)) {
            sc += 1;
        } else {
            continue;
        }
        if !na.is_empty() {
            if xa == na {
                sc += 3;
            } else if !xa.is_empty() && (xa.contains(&na) || na.contains(&xa)) {
                sc += 2;
            } else {
                continue;
            }
        }
        sc += 5;
        if sc > bs || (sc == bs && diff < bd) {
            bs = sc;
            bd = diff;
            best = Some(syn);
        }
    }
    best
}

/// HTML lyFind(t, 0, true) for the bulk lookup: synced lyrics from LRCLIB or None. Err = LRCLIB could not be reached.
/// `dur` = song length in seconds, 0 = unknown (no length check).
pub fn find_synced(title: &str, artist: &str, dur: f32) -> Result<Option<String>, String> {
    let q = query_of(title, artist);
    if q.title.is_empty() {
        return Ok(None);
    }
    let mut tries: Vec<String> = vec![];
    if !q.artist.is_empty() {
        tries.push(format!("search?track_name={}&artist_name={}", uenc(&q.title), uenc(&q.artist)));
    }
    if !q.artist.is_empty() && !q.clean.is_empty() && q.clean != q.title {
        tries.push(format!("search?track_name={}&artist_name={}", uenc(&q.clean), uenc(&q.artist)));
    }
    let free = format!("{}{}", if q.artist.is_empty() { String::new() } else { format!("{} ", q.artist) }, if q.clean.is_empty() { &q.title } else { &q.clean });
    tries.push(format!("search?q={}", uenc(&free)));
    for t in tries {
        if let Some(x) = ly_pick_synced(&lrclib_get(&t)?, &q, dur as f64) {
            return Ok(Some(x));
        }
    }
    Ok(None)
}

/// HTML lyErr. An answer from the site (bad status, unreadable body) is not a connection problem and says so.
pub fn lyerr(e: &str) -> String {
    if e.starts_with("HTTP ") {
        return format!("lrclib.net answered {e}");
    }
    if e.starts_with("unreadable") {
        return "lrclib.net sent an unreadable answer".to_string();
    }
    let l = e.to_lowercase();
    format!("Could not reach lrclib.net ({})", if l.contains("timeout") || l.contains("timed out") { "timed out" } else { "check your connection" })
}

// ------------------------------------------------------------- Musixmatch (crate musixmatch-inofficial, see mxm2.rs)
static MXM_SRC: Mutex<&'static str> = Mutex::new("automatic session");
fn mxm_src() -> &'static str {
    *MXM_SRC.lock().unwrap_or_else(|e| e.into_inner())
}

fn strip_stars(s: &str) -> String {
    // R275: only a block of stars that starts a line and runs to the end of the text (the disclaimer), not a censored word (`f***`) mid-lyric
    re!(r"(?:\n|\A)\*{3,}[^\n]*(?:\n\(\d+\))?\s*$").replace(s, "").trim().to_string()
}

fn mxm_search(title: &str, artist: &str, _album: &str, _duration: u32, free: &str) -> Result<Vec<Cand>, String> {
    let list = crate::mxm2::search(title, artist, free)?;
    Ok(list
        .into_iter()
        .filter(|t| !t.synced.trim().is_empty() || !t.plain.trim().is_empty() || t.instr)
        .map(|t| Cand {
            id: format!("mxm-{}", t.id),
            track: t.name,
            artist: t.artist,
            album: t.album,
            dur: f64::from(t.length),
            instr: t.instr,
            synced: t.synced.trim().to_string(),
            plain: strip_stars(&t.plain),
            src: "Musixmatch",
        })
        .collect())
}

// --------------------------------------------------------------------- NetEase
fn ne_search(title: &str, artist: &str, free: &str) -> Result<Vec<Cand>, String> {
    let q = if free.is_empty() { format!("{artist} {title}").trim().to_string() } else { free.to_string() };
    if q.is_empty() {
        return Ok(vec![]);
    }
    let hdr = [("Referer", NE), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", "appver=2.0.2; os=pc")];
    let mut queries = vec![q.clone()];
    if !title.is_empty() && free.is_empty() && title != q {
        queries.push(title.to_string());
    }
    // R274: no further NetEase request after this (one already running ends by its own timeout): the picker waits for every source
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut songs: Vec<Value> = vec![];
    let mut last_err: Option<String> = None;
    'outer: for query in &queries {
        for path in ["api/cloudsearch/pc", "api/search/get/web"] {
            let mut d: Option<Value> = None;
            for _ in 0..2 {
                if Instant::now() >= deadline {
                    last_err.get_or_insert_with(|| "timed out".to_string());
                    break 'outer;
                }
                let body = format!("s={}&type=1&limit=6&offset=0&total=true&csrf_token=", uenc(query));
                match http_json(&format!("{NE}{path}"), Some(&body), &hdr) {
                    Ok(v) => {
                        d = Some(v);
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            let Some(d) = d else { continue };
            songs = d.pointer("/result/songs").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if !songs.is_empty() {
                break 'outer;
            }
        }
    }
    if songs.is_empty() {
        return match last_err {
            Some(e) => Err(e),
            None => Ok(vec![]),
        };
    }
    let one = |s: &Value| -> Option<Cand> {
        let id = idstr(&s["id"]);
        let mut txt = String::new();
        for url in ["api/song/lyric?lv=-1&kv=-1&tv=-1&id=", "api/song/lyric?lv=1&kv=1&tv=-1&id=", "api/song/lyric/v1?lv=-1&kv=-1&tv=-1&rv=-1&yv=-1&id="] {
            let ly = http_json(&format!("{NE}{url}{id}"), None, &[("Referer", NE), ("Cookie", "appver=2.0.2; os=pc")]).ok();
            txt = ly.as_ref().and_then(|v| v.pointer("/lrc/lyric")).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !txt.is_empty() || Instant::now() >= deadline {
                break;
            }
        }
        if txt.is_empty() {
            return None;
        }
        let timed = re!(r"\[\d+:\d+(?:\.\d+|:\d{2})?\]").is_match(&txt);
        let artists = s.get("artists").or_else(|| s.get("ar")).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let album = s.pointer("/album/name").or_else(|| s.pointer("/al/name")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let dur = s.get("duration").and_then(|v| v.as_f64()).or_else(|| s.get("dt").and_then(|v| v.as_f64())).unwrap_or(0.0) / 1000.0;
        Some(Cand {
            id: format!("ne-{id}"),
            track: sv(&s["name"]),
            artist: artists.iter().map(|a| sv(&a["name"])).collect::<Vec<_>>().join(", "),
            album,
            dur,
            instr: false,
            synced: if timed { txt.clone() } else { String::new() },
            plain: if timed { String::new() } else { txt },
            src: "NetEase",
        })
    };
    let out: Vec<Option<Cand>> = std::thread::scope(|sc| {
        let hs: Vec<_> = songs.iter().map(|s| sc.spawn(|| one(s))).collect();
        hs.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    let out: Vec<Cand> = out.into_iter().flatten().collect();
    if out.is_empty() && Instant::now() >= deadline {
        return Err("timed out".to_string());
    }
    Ok(out)
}

// ----------------------------------------------------- helper-style match filter
fn norm(s: &str) -> String {
    let l = s.to_lowercase();
    let d = re!(r"[\(\[].*?[\)\]]").replace_all(&l, "").into_owned();
    re!(r"\W+").replace_all(&d, "").into_owned()
}

fn matching(a: &[char], b: &[char]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut best = (0usize, 0usize, 0usize);
    let mut prev = vec![0usize; b.len() + 1];
    for i in 0..a.len() {
        let mut cur = vec![0usize; b.len() + 1];
        for j in 0..b.len() {
            if a[i] == b[j] {
                cur[j + 1] = prev[j] + 1;
                if cur[j + 1] > best.2 {
                    best = (i + 1 - cur[j + 1], j + 1 - cur[j + 1], cur[j + 1]);
                }
            }
        }
        prev = cur;
    }
    if best.2 == 0 {
        return 0;
    }
    best.2 + matching(&a[..best.0], &b[..best.1]) + matching(&a[best.0 + best.2..], &b[best.1 + best.2..])
}

/// Python difflib.SequenceMatcher(None, a, b).ratio().
fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    2.0 * matching(&a, &b) as f64 / (a.len() + b.len()) as f64
}

fn sim(a: &str, b: &str) -> f64 {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        1.0
    } else {
        ratio(&a, &b)
    }
}

/// Helper `score`: 0..1 for a Musixmatch / NetEase candidate, None = drop it.
fn score(c: &Cand, title: &str, artist: &str, duration: f64, free: &str) -> Option<f64> {
    let (tn, an) = (c.track.as_str(), c.artist.as_str());
    if !free.is_empty() {
        let f = norm(free);
        let mut s = sim(free, tn).max(sim(free, &format!("{an}{tn}"))).max(sim(free, &format!("{tn}{an}")));
        if !f.is_empty() && (norm(&format!("{tn}{an}")).contains(&f) || norm(&format!("{an}{tn}")).contains(&f)) {
            s = s.max(0.9);
        } else if !norm(tn).is_empty() && f.contains(&norm(tn)) {
            s = s.max(0.85);
        }
        if duration > 0.0 && c.dur > 0.0 && (duration - c.dur).abs() > 6.0 {
            s -= 0.15;
        }
        if c.dur == 0.0 && s < 0.5 {
            return None;
        }
        return Some(s);
    }
    let s_t = if title.is_empty() { 1.0 } else { sim(title, tn) };
    if re!(r"(?i)inst(?:rumental|\.)?\b").is_match(tn) && !re!(r"(?i)inst").is_match(title) {
        return None;
    }
    if !title.is_empty() && s_t >= 0.9 && duration > 0.0 && c.dur > 0.0 && (duration - c.dur).abs() <= 3.0 {
        return Some(0.8 + 0.2 * s_t);
    }
    let s_a = if artist.is_empty() {
        1.0
    } else {
        let (na, nan) = (norm(artist), norm(an));
        if !na.is_empty() && !nan.is_empty() && (nan.contains(&na) || na.contains(&nan)) {
            1.0
        } else {
            sim(artist, an)
        }
    };
    if (!title.is_empty() && s_t < 0.75) || (!artist.is_empty() && s_a < 0.6) {
        return None;
    }
    if duration > 0.0 && c.dur > 0.0 && (duration - c.dur).abs() > 6.0 {
        return None;
    }
    let s = (s_t + s_a) / 2.0;
    if s >= 0.6 {
        Some(s)
    } else {
        None
    }
}

/// Helper `search`: Musixmatch + NetEase in parallel, filtered and sorted by `score`; errors by source.
fn helper_search(q: &Query, album: &str, dur: u32, free: &str) -> (Vec<Cand>, Vec<String>) {
    let title = if q.clean.is_empty() { q.title.clone() } else { q.clean.clone() };
    let (mx, ne) = std::thread::scope(|s| {
        let a = s.spawn(|| mxm_search(&title, &q.artist, album, dur, free));
        let b = s.spawn(|| ne_search(&title, &q.artist, free));
        (a.join().unwrap_or_else(|_| Err("error".into())), b.join().unwrap_or_else(|_| Err("error".into())))
    });
    let (mut all, mut errors) = (vec![], vec![]);
    let mut mx_raw: Option<usize> = None;
    match mx {
        Ok(v) => {
            mx_raw = Some(v.len());
            all.extend(v);
        }
        Err(e) => errors.push(format!("Musixmatch: {e}")),
    }
    match ne {
        Ok(v) => all.extend(v),
        Err(e) => errors.push(format!("NetEase: {e}")),
    }
    let mut kept: Vec<(f64, Cand)> = all.into_iter().filter_map(|c| score(&c, &title, &q.artist, f64::from(dur), free).map(|s| (s, c))).collect();
    kept.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(raw) = mx_raw {
        let mk = kept.iter().filter(|(_, c)| c.src == "Musixmatch").count();
        if raw == 0 {
            errors.push(format!("Musixmatch: no results ({})", mxm_src()));
        } else if mk == 0 {
            errors.push(format!("Musixmatch: {raw} found, none close enough to the title / artist"));
        }
    }
    (kept.into_iter().map(|(_, c)| c).collect(), errors)
}

// ----------------------------------------------------------------------- search
pub struct Found {
    pub cands: Vec<Cand>,
    pub note: String,
}

/// HTML lyCandidates: the LRCLIB queries plus the other sources, merged, ranked, top 30.
/// `free` = text typed in the search box (empty = search by the song's tags).
pub fn search(q: &Query, album: &str, dur: u32, free: &str) -> Result<Found, String> {
    let free = free.trim();
    let mut tries: Vec<String> = vec![];
    if !free.is_empty() {
        tries.push(format!("search?q={}", uenc(free)));
    } else {
        if dur > 0 && !q.artist.is_empty() && !album.is_empty() {
            tries.push(format!("get?track_name={}&artist_name={}&album_name={}&duration={dur}", uenc(&q.title), uenc(&q.artist), uenc(album)));
        }
        if !q.artist.is_empty() {
            tries.push(format!("search?track_name={}&artist_name={}", uenc(&q.title), uenc(&q.artist)));
        }
        if !q.artist.is_empty() && !q.clean.is_empty() && q.clean != q.title {
            tries.push(format!("search?track_name={}&artist_name={}", uenc(&q.clean), uenc(&q.artist)));
        }
        let t = if q.clean.is_empty() { &q.title } else { &q.clean };
        tries.push(format!("search?q={}", uenc(&format!("{}{t}", if q.artist.is_empty() { String::new() } else { format!("{} ", q.artist) }))));
    }
    let (lr, (hres, herr)) = std::thread::scope(|s| {
        let hs: Vec<_> = tries.iter().map(|p| s.spawn(move || lrclib_get(p))).collect();
        let h = s.spawn(|| helper_search(q, album, dur, free));
        let lr: Vec<Result<Vec<Value>, String>> = hs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("error".into()))).collect();
        (lr, h.join().unwrap_or_default())
    });
    let ok = lr.iter().any(|r| r.is_ok());
    let mut seen: Vec<String> = vec![];
    let mut out: Vec<Cand> = vec![];
    let mut add = |c: Cand| {
        let k = format!("{}:{}", c.src, c.id);
        if !seen.contains(&k) {
            seen.push(k);
            out.push(c);
        }
    };
    for r in lr.iter().flatten() {
        for x in r {
            if let Some(c) = lrclib_cand(x) {
                add(c);
            }
        }
    }
    for c in hres {
        add(c);
    }
    if !ok && out.is_empty() {
        let first = lr.iter().find_map(|r| r.as_ref().err()).map_or("", String::as_str);
        return Err(lyerr(first));
    }
    let mut note = String::new();
    if !ok {
        note.push_str("lrclib.net could not be reached. ");
    }
    note.push_str(&herr.join(" \u{b7} "));
    let qq = if free.is_empty() { q.clone() } else { Query { title: free.to_string(), clean: free.to_string(), artist: String::new() } };
    let mut ranked: Vec<(i32, usize, Cand)> = out.into_iter().enumerate().map(|(i, c)| (ly_score(&c, &qq, f64::from(dur)), i, c)).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(Found { cands: ranked.into_iter().take(30).map(|(_, _, c)| c).collect(), note: note.trim().to_string() })
}
