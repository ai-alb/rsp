// Song tags from the web (tag editor, "Find online"). One source at a time, chosen by the user: MusicBrainz, NetEase, iTunes or
// Deezer. Everything here blocks: call it from a thread. The artist and the title of the song are sent to the chosen service.
use crate::lysearch::{http_json, uenc};
use serde_json::Value;

pub const SOURCES: [&str; 4] = ["MusicBrainz", "NetEase", "iTunes", "Deezer"];
const LIMIT: usize = 12;
const NE: &str = "https://music.163.com/";

/// One song found on the web. An empty text = the source does not tell.
#[derive(Clone, Debug, Default)]
pub struct TagCand {
    pub artist: String,
    pub album: String,
    pub title: String,
    pub year: String,
    pub track: String,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

fn num(v: &Value) -> String {
    v.as_u64().filter(|n| *n > 0).map(|n| n.to_string()).unwrap_or_default()
}

/// The first four characters when they are a year.
fn year4(s: &str) -> String {
    let y: String = s.chars().take(4).collect();
    if y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) {
        y
    } else {
        String::new()
    }
}

/// Searches `src` for songs by artist and title (one of them may be empty).
pub fn search(src: &str, artist: &str, title: &str) -> Result<Vec<TagCand>, String> {
    let (artist, title) = (artist.trim(), title.trim());
    if artist.is_empty() && title.is_empty() {
        return Ok(vec![]);
    }
    match src {
        "MusicBrainz" => musicbrainz(artist, title),
        "NetEase" => netease(artist, title),
        "iTunes" => itunes(artist, title),
        "Deezer" => deezer(artist, title),
        _ => Err(format!("unknown source {src}")),
    }
}

fn terms(artist: &str, title: &str) -> String {
    format!("{artist} {title}").trim().to_string()
}

// ------------------------------------------------------------------ MusicBrainz
fn musicbrainz(artist: &str, title: &str) -> Result<Vec<TagCand>, String> {
    let lucene = |s: &str| s.replace(['"', '\\'], " ");
    let mut parts: Vec<String> = Vec::new();
    if !title.is_empty() {
        parts.push(format!("recording:\"{}\"", lucene(title)));
    }
    if !artist.is_empty() {
        parts.push(format!("artist:\"{}\"", lucene(artist)));
    }
    let url = format!("https://musicbrainz.org/ws/2/recording/?query={}&fmt=json&limit=15", uenc(&parts.join(" AND ")));
    let (st, body) = crate::artsearch::mb_fetch(&url)?;
    if st == 503 || st == 429 {
        return Err(format!("busy: HTTP {st}, try again in a minute"));
    }
    if !(200..300).contains(&st) {
        return Err(format!("HTTP {st}"));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("unreadable answer ({e})"))?;
    let mut out: Vec<TagCand> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for r in v["recordings"].as_array().cloned().unwrap_or_default() {
        let title = text(&r["title"]);
        if title.is_empty() {
            continue;
        }
        let mut who = String::new();
        for c in r["artist-credit"].as_array().cloned().unwrap_or_default() {
            who.push_str(&text(&c["name"]));
            who.push_str(c["joinphrase"].as_str().unwrap_or(""));
        }
        let rels = r["releases"].as_array().cloned().unwrap_or_default();
        let mut add = |album: String, year: String, track: String| {
            let key = format!("{title}\u{1}{who}\u{1}{album}\u{1}{year}");
            if seen.insert(key) {
                out.push(TagCand { artist: who.clone(), album, title: title.clone(), year, track });
            }
        };
        if rels.is_empty() {
            add(String::new(), String::new(), String::new());
        }
        for rel in rels.iter().take(3) {
            let track = text(&rel["media"][0]["track"][0]["number"]);
            let track = if track.parse::<u32>().is_ok() { track } else { String::new() };
            add(text(&rel["title"]), year4(&text(&rel["date"])), track);
        }
        if out.len() >= LIMIT + 4 {
            break;
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ NetEase Cloud Music
fn netease(artist: &str, title: &str) -> Result<Vec<TagCand>, String> {
    let q = terms(artist, title);
    let hdr = [("Referer", NE), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", "appver=2.0.2; os=pc")];
    let body = format!("s={}&type=1&limit={LIMIT}&offset=0&total=true&csrf_token=", uenc(&q));
    let mut last = String::new();
    let mut v = Value::Null;
    for _ in 0..2 {
        match http_json(&format!("{NE}api/cloudsearch/pc"), Some(&body), &hdr) {
            Ok(x) => {
                v = x;
                last.clear();
                break;
            }
            Err(e) => last = e,
        }
    }
    if !last.is_empty() {
        return Err(last);
    }
    let mut out = Vec::new();
    for s in v["result"]["songs"].as_array().cloned().unwrap_or_default() {
        let title = text(&s["name"]);
        if title.is_empty() {
            continue;
        }
        let list = if s["ar"].is_array() { &s["ar"] } else { &s["artists"] };
        let who: Vec<String> = list.as_array().map(|a| a.iter().map(|x| text(&x["name"])).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
        let al = if s["al"].is_object() { &s["al"] } else { &s["album"] };
        let ms = s["publishTime"].as_i64().filter(|m| *m > 0).or_else(|| al["publishTime"].as_i64().filter(|m| *m > 0));
        let year = ms.map(|m| cn_year(m).to_string()).unwrap_or_default();
        out.push(TagCand { artist: who.join("; "), album: text(&al["name"]), title, year, track: num(&s["no"]) });
    }
    Ok(out)
}

/// Calendar year of a Unix time in ms, in China time (UTC+8), where NetEase puts its release dates.
fn cn_year(ms: i64) -> i64 {
    // days since 0000-03-01, then the civil-from-days steps for the year
    let z = (ms / 1000 + 8 * 3600).div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + i64::from(mp >= 10)
}

// ------------------------------------------------------------------ iTunes
fn itunes(artist: &str, title: &str) -> Result<Vec<TagCand>, String> {
    let url = format!("https://itunes.apple.com/search?term={}&media=music&entity=song&limit={LIMIT}", uenc(&terms(artist, title)));
    let v = http_json(&url, None, &[])?;
    let mut out = Vec::new();
    for r in v["results"].as_array().cloned().unwrap_or_default() {
        let title = text(&r["trackName"]);
        if title.is_empty() {
            continue;
        }
        out.push(TagCand {
            artist: text(&r["artistName"]),
            album: text(&r["collectionName"]),
            title,
            year: year4(&text(&r["releaseDate"])),
            track: num(&r["trackNumber"]),
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ Deezer
fn deezer(artist: &str, title: &str) -> Result<Vec<TagCand>, String> {
    let get = |q: &str| -> Result<Vec<Value>, String> {
        let v = http_json(&format!("https://api.deezer.com/search?q={}&limit={LIMIT}", uenc(q)), None, &[])?;
        crate::artsearch::deezer_rows(&v)
    };
    // exact fields first, then plain words
    let mut rows = Vec::new();
    if !artist.is_empty() && !title.is_empty() {
        rows = get(&format!("artist:\"{}\" track:\"{}\"", artist.replace('"', " "), title.replace('"', " "))).unwrap_or_default();
    }
    if rows.is_empty() {
        rows = get(&terms(artist, title))?;
    }
    let mut out = Vec::new();
    for r in rows {
        let title = text(&r["title"]);
        if title.is_empty() {
            continue;
        }
        out.push(TagCand { artist: text(&r["artist"]["name"]), album: text(&r["album"]["title"]), title, year: String::new(), track: String::new() });
    }
    Ok(out)
}
