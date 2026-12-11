// Musixmatch through the Android app's API (anonymous session), on the shared `ureq` agent. Same requests as the crate
// `musixmatch-inofficial` 0.5 did (app id, url signature, endpoints), without its second HTTP stack and async runtime.
// The session token is kept in `<data_dir>/musixmatch_session.json` (`{"usertoken":"..."}`); the token endpoint allows only ~2 requests per minute.
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One track found by Musixmatch, with its lyrics (empty = none).
pub struct MxTrack {
    pub id: u64,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub length: u32,
    pub instr: bool,
    pub synced: String,
    pub plain: String,
}

const API_URL: &str = "https://apic.musixmatch.com/ws/1.1/";
const APP_ID: &str = "android-player-v1.0";
const SECRET: &[u8] = b"mNdca@6W7TeEcFn6*3.s97sJ*yPMd";
const UA: &str = "Dalvik/2.1.0 (Linux; U; Android 13; Pixel 6 Build/T3B2.230316.003)";
const MODEL: &str = "manufacturer/Google brand/Google model/Pixel 6";
/// Whole search (token, list, lyrics of every track): a stalled connection must not keep the picker waiting (R286).
const SEARCH_TIME: Duration = Duration::from_secs(25);

/// Session token in memory (`None` = not read yet or dropped after `renew`).
static TOKEN: Mutex<Option<String>> = Mutex::new(None);
/// Held while a new token is fetched, so parallel searches ask the rate-limited endpoint once.
static TOKEN_FETCH: Mutex<()> = Mutex::new(());

enum MxErr {
    Renew,
    Other(String),
}

fn session_path() -> std::path::PathBuf {
    crate::db::data_dir().join("musixmatch_session.json")
}

/// application/x-www-form-urlencoded, byte for byte like the `url` crate (the signature covers the exact url text).
fn form_enc(s: &str, out: &mut String) {
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

fn url_of(endpoint: &str, pairs: &[(&str, &str)]) -> String {
    let mut u = format!("{API_URL}{endpoint}?");
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            u.push('&');
        }
        form_enc(k, &mut u);
        u.push('=');
        form_enc(v, &mut u);
    }
    u
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// HMAC-SHA1 (RFC 2104); the key is shorter than one block.
fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    k[..key.len()].copy_from_slice(key);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&sha1(&inner));
    sha1(&outer)
}

/// UTC civil date and time of `secs` since 1970 (Howard Hinnant's days-to-civil).
fn utc(secs: u64) -> (i64, u32, u32, u64) {
    let days = (secs / 86400) as i64;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, secs % 86400)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Appends `signature` (base64 HMAC-SHA1 of the url + `yyyymmdd` of today in UTC, with a newline like the app) and `signature_protocol`.
fn sign(url: &mut String, secs: u64) {
    let (y, m, d, _) = utc(secs);
    let mut msg = url.as_bytes().to_vec();
    msg.extend_from_slice(format!("{y:04}{m:02}{d:02}").as_bytes());
    let sig = crate::direct_opus::b64_encode(&hmac_sha1(SECRET, &msg)) + "\n";
    url.push_str("&signature=");
    form_enc(&sig, url);
    url.push_str("&signature_protocol=sha1");
}

/// Random hex from the std hasher keys (no rand crate); `n` = number of hex digits, at most 16.
fn rand_hex(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    let s = format!("{:016x}", h.finish());
    s[..n.min(16)].to_string()
}

/// GET with what is left of the search time; HTTP errors and the API header status become errors (401 `renew` = token expired).
fn get(url: &str, deadline: Instant) -> Result<Value, MxErr> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(MxErr::Other("Musixmatch did not answer in time".to_string()));
    }
    let req = crate::lysearch::agent().get(url).header("User-Agent", UA).header("Cookie", "AWSELBCORS=0; AWSELB=0").config().timeout_global(Some(left)).build();
    let mut resp = req.call().map_err(|e| MxErr::Other(format!("unreachable ({e})")))?;
    let st = resp.status().as_u16();
    if !(200..300).contains(&st) {
        return Err(MxErr::Other(format!("HTTP {st}")));
    }
    let text = resp.body_mut().read_to_string().map_err(|e| MxErr::Other(format!("unreachable ({e})")))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| MxErr::Other("unreadable answer".to_string()))?;
    let head = &v["message"]["header"];
    let code = head["status_code"].as_u64().unwrap_or(0);
    let hint = head["hint"].as_str().unwrap_or("");
    match code {
        200..=399 => Ok(v["message"]["body"].clone()),
        404 => Err(MxErr::Other("The requested content could not be found".to_string())),
        401 if hint == "renew" => Err(MxErr::Renew),
        401 if hint == "captcha" => Err(MxErr::Other("You are sending requests too fast. Wait a minute and try again.".to_string())),
        _ => Err(MxErr::Other(format!("Error {code} returned by the Musixmatch API. Message: '{hint}'"))),
    }
}

/// Session token: memory, then the session file, then `token.get`. `stale` = the token the API just refused (dropped unless another thread already renewed it).
fn token(stale: Option<&str>, deadline: Instant) -> Result<String, String> {
    let read = |stale: Option<&str>| {
        let mut g = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_some() && g.as_deref() == stale {
            *g = None;
        }
        if g.is_none() && stale.is_none() {
            *g = std::fs::read_to_string(session_path()).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v["usertoken"].as_str().map(str::to_string)).filter(|t| !t.is_empty());
        }
        g.clone()
    };
    if let Some(t) = read(stale) {
        return Ok(t);
    }
    let _one = TOKEN_FETCH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = TOKEN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(t); // fetched by another search while this one waited
    }
    let secs = now_secs();
    let (y, m, d, s) = utc(secs);
    let stamp = format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60);
    let r = rand_hex(16);
    let adv = format!("{}-{}-{}-{}-{}", &r[..8], &r[8..12], &r[12..16], rand_hex(4), rand_hex(12));
    let guid = rand_hex(16);
    let pairs = [("adv_id", adv.as_str()), ("root", "0"), ("sideloaded", "0"), ("app_id", APP_ID), ("build_number", "2022090901"), ("guid", guid.as_str()), ("lang", "en_US"), ("model", MODEL), ("timestamp", stamp.as_str()), ("format", "json")];
    let mut url = url_of("token.get", &pairs);
    sign(&mut url, secs);
    let body = get(&url, deadline).map_err(|e| match e {
        MxErr::Renew => "The Musixmatch user token expired. Request a new one.".to_string(),
        MxErr::Other(s) => s,
    })?;
    let t = body["user_token"].as_str().filter(|t| !t.is_empty()).ok_or("Musixmatch sent no session token")?.to_string();
    *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(t.clone());
    // not saved (read-only folder): the token still works for this run, the next start asks for a new one
    let _ = std::fs::write(session_path(), serde_json::json!({ "usertoken": t }).to_string());
    Ok(t)
}

/// One API call with the session token; an expired token is renewed once.
fn call(endpoint: &str, params: &[(&str, &str)], deadline: Instant) -> Result<Value, String> {
    let mut stale: Option<String> = None;
    for _ in 0..2 {
        let tok = token(stale.as_deref(), deadline)?;
        let mut pairs: Vec<(&str, &str)> = vec![("app_id", APP_ID), ("format", "json")];
        pairs.extend_from_slice(params);
        pairs.push(("usertoken", tok.as_str()));
        let mut url = url_of(endpoint, &pairs);
        sign(&mut url, now_secs());
        match get(&url, deadline) {
            Ok(v) => return Ok(v),
            Err(MxErr::Renew) => stale = Some(tok),
            Err(MxErr::Other(e)) => return Err(e),
        }
    }
    Err("The Musixmatch user token expired. Request a new one.".to_string())
}

/// Musixmatch sends flags as 0 / 1 or as booleans.
fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_u64().is_some_and(|n| n != 0))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// track.search by title + artist (or free text), best 6 with lyrics, then the synced and plain lyrics of each (in parallel).
pub fn search(title: &str, artist: &str, free: &str) -> Result<Vec<MxTrack>, String> {
    let deadline = Instant::now() + SEARCH_TIME;
    let mut params: Vec<(&str, &str)> = vec![];
    if free.is_empty() {
        params.push(("q_track", title));
        if !artist.is_empty() {
            params.push(("q_artist", artist));
        }
    } else {
        params.push(("q", free));
    }
    params.extend_from_slice(&[("f_has_lyrics", "1"), ("s_track_rating", "desc"), ("page_size", "6"), ("page", "1")]);
    let body = call("track.search", &params, deadline)?;
    let list: Vec<Value> = body["track_list"].as_array().map(|a| a.iter().map(|t| t["track"].clone()).collect()).unwrap_or_default();
    // one scoped thread per track (at most 6): subtitle and lyrics of a track one after the other, tracks in parallel
    let found: Vec<(MxTrack, Option<String>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = list
            .iter()
            .map(|t| {
                s.spawn(move || {
                    let id = t["track_id"].as_u64().unwrap_or(0);
                    let ids = id.to_string();
                    let mut err: Option<String> = None;
                    let synced = if flag(&t["has_subtitles"]) {
                        match call("track.subtitle.get", &[("track_id", ids.as_str()), ("subtitle_format", "lrc")], deadline) {
                            Ok(b) => text(&b["subtitle"]["subtitle_body"]),
                            Err(e) => {
                                err = Some(e);
                                String::new()
                            }
                        }
                    } else {
                        String::new()
                    };
                    let plain = if flag(&t["has_lyrics"]) {
                        match call("track.lyrics.get", &[("track_id", ids.as_str())], deadline) {
                            Ok(b) => {
                                let body = text(&b["lyrics"]["lyrics_body"]);
                                if body.is_empty() && b["lyrics"]["lyrics_copyright"].as_str().is_some_and(|c| c.contains("not authorized")) {
                                    err.get_or_insert_with(|| "Unfortunately we're not authorized to show these lyrics".to_string());
                                }
                                body
                            }
                            Err(e) => {
                                err.get_or_insert(e);
                                String::new()
                            }
                        }
                    } else {
                        String::new()
                    };
                    let length = t["track_length"].as_u64().map_or(0, |n| n.min(u64::from(u32::MAX)) as u32);
                    (MxTrack { id, name: text(&t["track_name"]), artist: text(&t["artist_name"]), album: text(&t["album_name"]), length, instr: flag(&t["instrumental"]), synced, plain }, err)
                })
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    });
    let first_err = found.iter().find_map(|(_, e)| e.clone());
    let out: Vec<MxTrack> = found.into_iter().map(|(t, _)| t).collect();
    // a session or rate error must not look like "no lyrics": report it when no track brought any text
    if let Some(e) = first_err {
        if out.iter().all(|t| t.synced.is_empty() && t.plain.is_empty()) {
            return Err(e);
        }
    }
    Ok(out)
}
