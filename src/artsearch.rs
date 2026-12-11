// Album art editor, slice 2 (no UI): find candidate covers on the web. Sources: MusicBrainz / Cover Art Archive, iTunes Search API,
// Deezer API, NetEase Cloud Music. Every source runs in its own thread and reports on its own, so one slow or broken source
// never holds the others. Everything else here blocks: call it from a thread.
use crate::lysearch::{agent, http, http_json, uenc, UA_WEB};
use regex::Regex;
use serde_json::Value;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};

// MusicBrainz asks for a User-Agent in the form `AppName/version ( contact URL or e-mail )`. Plain documented form since v1.4g.
const UA_MB: &str = "rsmus/5.62 ( https://github.com/ai-alb/rsp )";
const NE: &str = "https://music.163.com/";
const PER_SOURCE: usize = 8;
/// A download larger than this is refused.
const MAX_DOWNLOAD: u64 = crate::artedit::MAX_SOURCE as u64;
pub const SOURCES: [&str; 4] = ["MusicBrainz", "iTunes", "Deezer", "NetEase"];

/// One cover found on the web.
#[derive(Clone, Debug, Default)]
pub struct ArtCand {
    pub src: &'static str,
    pub album: String,
    pub artist: String,
    pub info: String,       // year or similar, may be empty
    pub thumb: String,      // small picture for the grid
    pub full: Vec<String>,  // big picture, best first; the next one is tried when a download fails
}

/// What a source reports back (exactly one message per source).
pub enum Msg {
    Found(Vec<ArtCand>),
    Failed(&'static str, String),
}

/// Starts all sources. `wake` is called after every message (the UI repaints).
pub fn search(artist: &str, album: &str, on: &[&'static str], tx: Sender<Msg>, wake: Arc<dyn Fn() + Send + Sync>) {
    let artist = if artist.trim().eq_ignore_ascii_case("various artists") { String::new() } else { artist.trim().to_string() };
    let album = album.trim().to_string();
    type Src = fn(&str, &str) -> Result<Vec<ArtCand>, String>;
    let list: [(&'static str, Src); SOURCES.len()] = [("MusicBrainz", musicbrainz as Src), ("iTunes", itunes as Src), ("Deezer", deezer as Src), ("NetEase", netease as Src)];
    for (name, f) in list.into_iter().filter(|(n, _)| on.contains(n)) {
        let (a, b, tx, wake) = (artist.clone(), album.clone(), tx.clone(), wake.clone());
        std::thread::spawn(move || {
            let mut r = f(&a, &b);
            // nothing found: try again without "(Deluxe Edition)" / "[Remastered]" / "- Single" and the like
            if nothing(&r) {
                let c = clean_album(&b);
                if c != b && !c.is_empty() {
                    r = f(&a, &c);
                }
            }
            let _ = tx.send(match r {
                Ok(v) => Msg::Found(v),
                Err(e) => Msg::Failed(name, e),
            });
            wake();
        });
    }
}

/// Start of MusicBrainz's two "found nothing" errors: `nothing` tells them from real failures by it.
const NO_RELEASE: &str = "no release";
const NO_COVER: &str = "no cover";

/// True when a source found no cover: an empty list, or MusicBrainz's reason for it (`NO_COVER` / `NO_RELEASE`).
fn nothing(r: &Result<Vec<ArtCand>, String>) -> bool {
    match r {
        Ok(v) => v.is_empty(),
        Err(e) => e.starts_with(NO_COVER) || e.starts_with(NO_RELEASE),
    }
}

fn clean_album(a: &str) -> String {
    static R1: OnceLock<Regex> = OnceLock::new();
    static R2: OnceLock<Regex> = OnceLock::new();
    let r1 = R1.get_or_init(|| Regex::new(r"\s*[\(\[].*?[\)\]]\s*").unwrap());
    let r2 = R2.get_or_init(|| Regex::new(r"(?i)\s+-\s+(?:single|ep|deluxe|remaster|bonus|special|expanded).*$").unwrap());
    let c = r1.replace_all(a, " ");
    r2.replace(c.trim(), "").trim().to_string()
}

fn terms(artist: &str, album: &str) -> String {
    format!("{artist} {album}").trim().to_string()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

// ------------------------------------------------------------------ MusicBrainz + Cover Art Archive
/// One MusicBrainz request. MusicBrainz allows 1 request per second for the whole app: all calls queue here, 1.1 s apart.
/// It also sheds load: a share of the requests gets 503 / 429 with `Retry-After: 1` (seen 2026-12, about 2 of 3 failed). Its advice
/// is to retry, at least 1 s apart, until one gets through. So up to 8 tries, 1.5 to 3 s apart. A timeout or network error is retried once; two in a row stop (site down or offline).
pub(crate) fn mb_get(url: &str) -> Result<(u16, String), String> {
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    const WAIT_MS: [u64; 7] = [1500, 1500, 2000, 2000, 2500, 2500, 3000];
    let mut out = (0u16, String::new());
    let mut err = String::new();
    let mut net_fails = 0;
    for attempt in 0..=WAIT_MS.len() {
        {
            // the lock is held while waiting, so concurrent callers line up behind each other
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = *last {
                let gap = Duration::from_millis(1100);
                // one `elapsed()` call: a second call after the check can be longer than `gap`, and `gap - elapsed` then panics
                std::thread::sleep(gap.saturating_sub(t.elapsed()));
            }
            *last = Some(Instant::now());
        }
        match http(url, None, &[], UA_MB) {
            Ok(o) => {
                err.clear();
                net_fails = 0;
                out = o;
                if out.0 != 503 && out.0 != 429 {
                    return Ok(out);
                }
            }
            Err(e) => {
                err = e;
                net_fails += 1;
                if net_fails > 1 {
                    break;
                }
            }
        }
        if attempt < WAIT_MS.len() {
            std::thread::sleep(Duration::from_millis(WAIT_MS[attempt]));
        }
    }
    if err.is_empty() {
        Ok(out)
    } else {
        Err(err)
    }
}

/// Answers of this run: the same search is not asked twice (MusicBrainz is overloaded, every request counts). Only non-empty lists.
fn mb_cache() -> &'static Mutex<std::collections::HashMap<String, Vec<ArtCand>>> {
    static C: OnceLock<Mutex<std::collections::HashMap<String, Vec<ArtCand>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn musicbrainz(artist: &str, album: &str) -> Result<Vec<ArtCand>, String> {
    if album.is_empty() {
        return Ok(vec![]);
    }
    let lucene = |s: &str| s.replace(['"', '\\'], " ");
    let mut q = format!("release:\"{}\"", lucene(album));
    if !artist.is_empty() {
        q.push_str(&format!(" AND artist:\"{}\"", lucene(artist)));
    }
    let url = format!("https://musicbrainz.org/ws/2/release/?query={}&fmt=json&limit=25", uenc(&q));
    if let Some(v) = mb_cache().lock().unwrap_or_else(|e| e.into_inner()).get(&url) {
        return Ok(v.clone());
    }
    let (st, body) = mb_get(&url)?;
    if st == 503 || st == 429 {
        return Err(format!("busy: HTTP {st}, try again in a minute"));
    }
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("unreadable answer ({e})"))?;
    // the search answer does not say which releases have a cover, so candidates (one per release group, best score first) are
    // checked against the Cover Art Archive: the small picture must download
    let mut cands: Vec<ArtCand> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    if v["releases"].as_array().map_or(true, |a| a.is_empty()) {
        return Err(format!("{NO_RELEASE} matches this artist and album"));
    }
    for r in v["releases"].as_array().cloned().unwrap_or_default() {
        let id = text(&r["id"]);
        let g = text(&r["release-group"]["id"]);
        if id.is_empty() {
            continue;
        }
        // several releases of one album (other countries, formats) carry the same cover: one per release group
        let base = if g.is_empty() {
            format!("https://coverartarchive.org/release/{id}")
        } else {
            if groups.contains(&g) {
                continue;
            }
            groups.push(g.clone());
            format!("https://coverartarchive.org/release-group/{g}")
        };
        let mut who = String::new();
        for c in r["artist-credit"].as_array().cloned().unwrap_or_default() {
            who.push_str(&text(&c["name"]));
            who.push_str(c["joinphrase"].as_str().unwrap_or(""));
        }
        let date = text(&r["date"]);
        cands.push(ArtCand {
            src: "MusicBrainz",
            album: text(&r["title"]),
            artist: who,
            info: date.chars().take(4).collect(),
            thumb: format!("{base}/front-250"),
            full: vec![format!("{base}/front-1200"), format!("{base}/front")],
        });
        if cands.len() >= 16 {
            break;
        }
    }
    // the small picture of the Cover Art Archive is made on demand and sometimes fails: then the next size is tried.
    // Four at a time (16 at once got refused), stops when enough covers are in.
    let mut checks: Vec<Result<String, String>> = Vec::new();
    for chunk in cands.chunks(4) {
        let part: Vec<Result<String, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = chunk
                .iter()
                .map(|c| {
                    sc.spawn(move || {
                        let alt = c.thumb.replace("/front-250", "/front-500");
                        match check_image(&c.thumb) {
                            Ok(()) => Ok(c.thumb.clone()),
                            Err(_) => match check_image(&alt) {
                                Ok(()) => Ok(alt),
                                Err(e) => Err(e),
                            },
                        }
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("check stopped".to_string()))).collect()
        });
        checks.extend(part);
        if checks.iter().filter(|r| r.is_ok()).count() >= PER_SOURCE {
            break;
        }
    }
    let mut why: Vec<(String, usize)> = Vec::new();
    for r in &checks {
        if let Err(e) = r {
            match why.iter_mut().find(|x| &x.0 == e) {
                Some(x) => x.1 += 1,
                None => why.push((e.clone(), 1)),
            }
        }
    }
    let checked = checks.len();
    let out: Vec<ArtCand> = cands
        .into_iter()
        .zip(checks)
        .filter_map(|(mut c, t)| {
            t.ok().map(|t| {
                c.thumb = t;
                c
            })
        })
        .take(PER_SOURCE)
        .collect();
    if out.is_empty() {
        let list: Vec<String> = why.iter().map(|(w, n)| format!("{n}x {w}")).collect();
        return Err(format!("{NO_COVER}: {checked} releases checked, {}", list.join(", ")));
    }
    {
        // R323: the map is dropped when it grows past 200 searches
        let mut cache = mb_cache().lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 200 {
            cache.clear();
        }
        cache.insert(url, out.clone());
    }
    Ok(out)
}

// ------------------------------------------------------------------ iTunes
fn itunes(artist: &str, album: &str) -> Result<Vec<ArtCand>, String> {
    let t = terms(artist, album);
    if t.is_empty() {
        return Ok(vec![]);
    }
    let url = format!("https://itunes.apple.com/search?term={}&entity=album&limit={PER_SOURCE}", uenc(&t));
    let v = http_json(&url, None, &[])?;
    let mut out = Vec::new();
    for r in v["results"].as_array().cloned().unwrap_or_default() {
        let small = text(&r["artworkUrl100"]);
        if small.is_empty() {
            continue;
        }
        let big = |n: u32| small.replace("100x100bb", &format!("{n}x{n}bb"));
        out.push(ArtCand {
            src: "iTunes",
            album: text(&r["collectionName"]),
            artist: text(&r["artistName"]),
            info: text(&r["releaseDate"]).chars().take(4).collect(),
            thumb: big(200),
            full: vec![big(1200), big(600), small.clone()],
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ Deezer
/// Rows of a Deezer search answer. Deezer reports an error (quota: 50 requests / 5 s per IP) as HTTP 200 and `{"error":{"code":4,"message":..}}`
/// with no `data` key: that is an `Err` with Deezer's message, not an empty result (R228).
pub(crate) fn deezer_rows(v: &Value) -> Result<Vec<Value>, String> {
    if v["error"].is_object() {
        let m = text(&v["error"]["message"]);
        return Err(if m.is_empty() { "error answer".to_string() } else { m });
    }
    Ok(v["data"].as_array().cloned().unwrap_or_default())
}

fn deezer(artist: &str, album: &str) -> Result<Vec<ArtCand>, String> {
    if terms(artist, album).is_empty() {
        return Ok(vec![]);
    }
    let get = |q: &str| -> Result<Vec<Value>, String> {
        let v = http_json(&format!("https://api.deezer.com/search/album?q={}&limit={PER_SOURCE}", uenc(q)), None, &[])?;
        deezer_rows(&v)
    };
    // exact fields first, then plain words
    let strict = {
        let mut q = String::new();
        if !artist.is_empty() {
            q.push_str(&format!("artist:\"{}\" ", artist.replace('"', " ")));
        }
        q.push_str(&format!("album:\"{}\"", album.replace('"', " ")));
        q
    };
    let mut rows = if album.is_empty() { vec![] } else { get(&strict).unwrap_or_default() };
    if rows.is_empty() {
        rows = get(&terms(artist, album))?;
    }
    let mut out = Vec::new();
    for r in rows {
        let mut full: Vec<String> = ["cover_xl", "cover_big"].iter().map(|k| text(&r[*k])).filter(|u| !u.is_empty()).collect();
        let thumb = {
            let m = text(&r["cover_medium"]);
            if m.is_empty() { full.first().cloned().unwrap_or_default() } else { m }
        };
        if full.is_empty() && thumb.is_empty() {
            continue;
        }
        if full.is_empty() {
            full.push(thumb.clone());
        }
        out.push(ArtCand { src: "Deezer", album: text(&r["title"]), artist: text(&r["artist"]["name"]), info: String::new(), thumb, full });
    }
    Ok(out)
}

// ------------------------------------------------------------------ NetEase Cloud Music
fn netease(artist: &str, album: &str) -> Result<Vec<ArtCand>, String> {
    let q = terms(artist, album);
    if q.is_empty() {
        return Ok(vec![]);
    }
    let hdr = [("Referer", NE), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", "appver=2.0.2; os=pc")];
    let ask = |kind: u8| -> Result<Value, String> {
        let body = format!("s={}&type={kind}&limit={PER_SOURCE}&offset=0&total=true&csrf_token=", uenc(&q));
        let mut last = String::new();
        for _ in 0..2 {
            match http_json(&format!("{NE}api/cloudsearch/pc"), Some(&body), &hdr) {
                Ok(v) => return Ok(v),
                Err(e) => last = e,
            }
        }
        Err(last)
    };
    let https = |u: &str| u.replacen("http://", "https://", 1);
    let make = |pic: &str, album: String, artist: String, info: String| -> Option<ArtCand> {
        let pic = https(pic.split('?').next().unwrap_or(""));
        if pic.is_empty() {
            return None;
        }
        Some(ArtCand {
            src: "NetEase",
            album,
            artist,
            info,
            thumb: format!("{pic}?param=200y200"),
            full: vec![format!("{pic}?param=1200y1200"), pic.clone()],
        })
    };
    let mut out: Vec<ArtCand> = Vec::new();
    // albums first
    let v = ask(10)?;
    for a in v["result"]["albums"].as_array().cloned().unwrap_or_default() {
        if let Some(c) = make(&text(&a["picUrl"]), text(&a["name"]), text(&a["artist"]["name"]), String::new()) {
            out.push(c);
        }
    }
    // none: the pictures of matching songs (the song search is what the lyrics search already uses)
    if out.is_empty() {
        let v = ask(1)?;
        for s in v["result"]["songs"].as_array().cloned().unwrap_or_default() {
            let al = if s["al"].is_object() { &s["al"] } else { &s["album"] };
            let ar = s["ar"][0]["name"].as_str().or_else(|| s["artists"][0]["name"].as_str()).unwrap_or("").to_string();
            let pic = al["picUrl"].as_str().map(|x| x.to_string()).unwrap_or_default();
            if let Some(c) = make(&pic, text(&al["name"]), ar, String::new()) {
                if !out.iter().any(|o| o.full[1] == c.full[1]) {
                    out.push(c);
                }
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ download
/// Hosts a cover picture may come from: the search services and the CDNs they hand out (a search answer is not trusted to
/// point at any other host, e.g. an address inside the local network).
const ART_HOSTS: [&str; 8] = ["coverartarchive.org", "archive.org", "mzstatic.com", "apple.com", "dzcdn.net", "deezer.com", "126.net", "163.com"];

/// Ok when `url` is https and its host is one of `ART_HOSTS` (or below one).
fn art_host_ok(url: &str) -> Result<(), String> {
    let rest = url.strip_prefix("https://").ok_or("address is not https")?;
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.contains('@') {
        return Err("address has user info".into());
    }
    let host = auth.rsplit_once(':').map_or(auth, |x| x.0).to_ascii_lowercase();
    if ART_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
        Ok(())
    } else {
        Err(format!("host {host} is not a cover source"))
    }
}

/// Absolute address a `Location` header points to (relative to `base`).
fn redirect_target(base: &str, loc: &str) -> Result<String, String> {
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Ok(loc.to_string());
    }
    if let Some(r) = loc.strip_prefix("//") {
        return Ok(format!("https://{r}"));
    }
    if loc.starts_with('/') {
        let rest = base.strip_prefix("https://").ok_or("address is not https")?;
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        return Ok(format!("https://{auth}{loc}"));
    }
    Err("relative redirect".into())
}

/// GET that follows redirects itself (at most 6) and checks the host of every address before it is requested.
fn get_checked(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut cur = url.to_string();
    for _ in 0..6 {
        art_host_ok(&cur)?;
        let resp = agent().get(&cur).config().max_redirects(0).build().header("User-Agent", UA_WEB).call().map_err(|e| format!("unreachable ({e})"))?;
        if !matches!(resp.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Ok(resp);
        }
        let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirect without address")?.to_string();
        cur = redirect_target(&cur, &loc)?;
    }
    Err("too many redirects".into())
}

fn looks_like_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(&[0x89, b'P', b'N', b'G']) || (b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

/// Downloads one picture (at most 40 MB).
pub fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let mut resp = get_checked(url)?;
    let st = resp.status().as_u16();
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    let b = resp.body_mut().with_config().limit(MAX_DOWNLOAD).read_to_vec().map_err(|e| format!("download failed ({e})"))?;
    if !looks_like_image(&b) {
        return Err("the answer is not a picture".into());
    }
    Ok(b)
}

/// Checks that the address answers with a picture: reads only the first bytes and drops the rest (the card thread downloads
/// the picture itself).
fn check_image(url: &str) -> Result<(), String> {
    use std::io::Read;
    let mut resp = get_checked(url)?;
    let st = resp.status().as_u16();
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    let mut head: Vec<u8> = Vec::new();
    resp.body_mut().as_reader().take(16).read_to_end(&mut head).map_err(|e| format!("download failed ({e})"))?;
    if !looks_like_image(&head) {
        return Err("the answer is not a picture".into());
    }
    Ok(())
}

/// Tries the urls in order, returns the first picture that downloads.
pub fn fetch_first(urls: &[String]) -> Result<Vec<u8>, String> {
    let mut last = "no address".to_string();
    for u in urls {
        match fetch(u) {
            Ok(b) => return Ok(b),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Pixel size of the picture that `fetch_first(urls)` would download: reads the first 32 KB of the first working address
/// (the size is in the header), then up to 256 KB when the header is longer (EXIF / ICC segments); when it is still not in
/// there, the whole picture is downloaded and decoded.
pub fn probe_size(urls: &[String]) -> Option<(u32, u32)> {
    use std::io::Read;
    let dims = |b: &[u8]| image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
    for u in urls {
        let Ok(mut resp) = get_checked(u) else { continue };
        if !(200..300).contains(&resp.status().as_u16()) {
            continue;
        }
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut rd = resp.body_mut().as_reader();
            let _ = (&mut rd).take(32_768).read_to_end(&mut buf);
            if !looks_like_image(&buf) {
                continue;
            }
            if let Some(d) = dims(&buf) {
                return Some(d);
            }
            let _ = (&mut rd).take(262_144 - 32_768).read_to_end(&mut buf);
        }
        drop(resp);
        if let Some(d) = dims(&buf) {
            return Some(d);
        }
        if let Ok(full) = fetch(u) {
            if let Some(d) = dims(&full) {
                return Some(d);
            }
        }
    }
    None
}
