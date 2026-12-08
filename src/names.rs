//! Artist names in Latin letters from MusicBrainz, then NetEase (no key needed). One lookup per artist name, on a background thread.
//! Every answer is written to `names.log` next to the library, so a wrong or missing name can be traced.
use crate::lysearch::{http_json, uenc};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver};

pub enum Msg {
    /// (original name, Latin name)
    Done(Vec<(String, String)>),
    /// Names both services answered for without a match: not asked again.
    Miss(Vec<String>),
    Finished,
}

enum Look {
    Found(String, String), // (name, log note)
    No(String),            // service answered, no match
    Err(String),           // service not reachable or answer unreadable
}

fn latin(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii() || matches!(c, '\u{00C0}'..='\u{024F}'))
}

fn mb_lookup(name: &str) -> Look {
    let q = format!("artist:\"{}\"", name.replace(['"', '\\'], " "));
    let url = format!("https://musicbrainz.org/ws/2/artist/?query={}&fmt=json&limit=5", uenc(&q));
    let (st, body) = match crate::artsearch::mb_fetch(&url) {
        Ok(x) => x,
        Err(e) => return Look::Err(format!("MusicBrainz: {e}")),
    };
    if !(200..300).contains(&st) {
        return Look::Err(format!("MusicBrainz: HTTP {st}"));
    }
    let v: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("MusicBrainz: unreadable answer ({e})")),
    };
    let arts = v["artists"].as_array().cloned().unwrap_or_default();
    let want = name.trim().to_lowercase();
    let same = |s: &Value| s.as_str().map_or(false, |x| x.trim().to_lowercase() == want);
    for a in &arts {
        if a["score"].as_i64().unwrap_or(0) < 90 {
            continue;
        }
        let aliases = a["aliases"].as_array().cloned().unwrap_or_default();
        if !(same(&a["name"]) || aliases.iter().any(|x| same(&x["name"]))) {
            continue;
        }
        let en = |primary: bool| -> Option<String> {
            aliases
                .iter()
                .filter(|x| x["locale"].as_str().map_or(false, |l| l == "en" || l.starts_with("en_")))
                .filter(|x| !primary || x["primary"].as_bool() == Some(true))
                .filter_map(|x| x["name"].as_str())
                .map(|s| s.trim().to_string())
                .find(|s| latin(s))
        };
        if let Some(r) = en(true) {
            return Look::Found(r, "MusicBrainz: English primary alias".into());
        }
        if let Some(r) = en(false) {
            return Look::Found(r, "MusicBrainz: English alias".into());
        }
        let sort = a["sort-name"].as_str().unwrap_or("").trim();
        if latin(sort) {
            let r = match (a["type"].as_str(), sort.split_once(", ")) {
                (Some("Person"), Some((last, first))) if !first.contains(", ") => format!("{first} {last}"),
                _ => sort.to_string(),
            };
            return Look::Found(r, "MusicBrainz: sort name".into());
        }
        return Look::No(format!("MusicBrainz: artist found ({} aliases), no Latin name", aliases.len()));
    }
    Look::No(format!("MusicBrainz: no artist with this name ({} results)", arts.len()))
}

fn ne_lookup(name: &str) -> Look {
    const NE: &str = "https://music.163.com/";
    let hdr = [("Referer", NE), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", "appver=2.0.2; os=pc")];
    let body = format!("s={}&type=100&limit=5&offset=0&total=true&csrf_token=", uenc(name));
    let v = match http_json(&format!("{NE}api/cloudsearch/pc"), Some(&body), &hdr) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("NetEase: {e}")),
    };
    let arts = v["result"]["artists"].as_array().cloned().unwrap_or_default();
    let want = name.trim().to_lowercase();
    for a in &arts {
        if a["name"].as_str().map_or(true, |x| x.trim().to_lowercase() != want) {
            continue;
        }
        let mut cands: Vec<String> = a["alias"].as_array().map(|l| l.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).collect()).unwrap_or_default();
        if let Some(t) = a["trans"].as_str() {
            cands.push(t.trim().to_string());
        }
        if let Some(r) = cands.iter().find(|s| latin(s)) {
            return Look::Found(r.clone(), format!("NetEase: alias / translation {cands:?}"));
        }
        return Look::No(format!("NetEase: artist found, no Latin alias {cands:?}"));
    }
    let seen: Vec<&str> = arts.iter().filter_map(|a| a["name"].as_str()).take(3).collect();
    Look::No(format!("NetEase: no artist with this name (got {seen:?})"))
}

fn write_log(text: &str) {
    use std::io::Write;
    let p = crate::db::data_dir().join("names.log");
    if std::fs::metadata(&p).map_or(false, |m| m.len() > 200_000) {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(text.as_bytes());
    }
}

/// Looks up `names` one by one: MusicBrainz first, NetEase when MusicBrainz has nothing. Dropping the receiver stops it.
pub fn start(names: Vec<String>, wake: impl Fn() + Send + 'static) -> Receiver<Msg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        write_log(&format!("[utc {:02}:{:02}:{:02}] names: {} to look up\n", secs / 3600 % 24, secs / 60 % 60, secs % 60, names.len()));
        for n in names {
            let mut notes: Vec<String> = Vec::new();
            let mut errored = false;
            let mut found: Option<String> = None;
            for f in [mb_lookup as fn(&str) -> Look, ne_lookup] {
                match f(&n) {
                    Look::Found(r, l) => {
                        notes.push(l);
                        found = Some(r);
                        break;
                    }
                    Look::No(l) => notes.push(l),
                    Look::Err(l) => {
                        notes.push(l);
                        errored = true;
                    }
                }
            }
            write_log(&format!("{n} -> {}\n    {}\n", found.as_deref().unwrap_or("-"), notes.join("\n    ")));
            let sent = match found {
                Some(r) => tx.send(Msg::Done(vec![(n, r)])),
                None if !errored => tx.send(Msg::Miss(vec![n])),
                None => Ok(()),
            };
            if sent.is_err() {
                return;
            }
            wake();
        }
        let _ = tx.send(Msg::Finished);
        wake();
    });
    rx
}

// ------------------------------------------------------------------ titles
/// Where English titles come from. `Auto` tries them in this order: iTunes, NetEase, MusicBrainz, Deezer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Prov {
    Auto,
    ITunes,
    NetEase,
    MusicBrainz,
    Deezer,
}

impl Prov {
    pub fn id(self) -> &'static str {
        match self {
            Prov::Auto => "auto",
            Prov::ITunes => "itunes",
            Prov::NetEase => "netease",
            Prov::MusicBrainz => "musicbrainz",
            Prov::Deezer => "deezer",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Prov::Auto => "Auto (iTunes, NetEase, MusicBrainz, Deezer)",
            Prov::ITunes => "iTunes",
            Prov::NetEase => "NetEase",
            Prov::MusicBrainz => "MusicBrainz",
            Prov::Deezer => "Deezer",
        }
    }

    pub fn load(s: &str) -> Prov {
        [Prov::Auto, Prov::ITunes, Prov::NetEase, Prov::MusicBrainz, Prov::Deezer].into_iter().find(|p| p.id() == s).unwrap_or(Prov::Auto)
    }

    pub fn next(self) -> Prov {
        match self {
            Prov::Auto => Prov::ITunes,
            Prov::ITunes => Prov::NetEase,
            Prov::NetEase => Prov::MusicBrainz,
            Prov::MusicBrainz => Prov::Deezer,
            Prov::Deezer => Prov::Auto,
        }
    }
}

/// Minimum gap between two calls of one service.
fn pace(slot: &std::sync::Mutex<Option<std::time::Instant>>, ms: u64) {
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let gap = std::time::Duration::from_millis(ms);
        if t.elapsed() < gap {
            std::thread::sleep(gap - t.elapsed());
        }
    }
    *last = Some(std::time::Instant::now());
}

/// Does the artist a service returned belong to this song's artist tag (the original or its English name)?
fn art_ok(tag: &str, cand: &str) -> bool {
    let c = cand.trim().to_lowercase();
    if c.is_empty() {
        return false;
    }
    crate::roman::artist_parts(tag).into_iter().any(|p| {
        let p = p.to_lowercase();
        p == c || crate::roman::lookup(&p).map_or(false, |e| e.trim().to_lowercase() == c) || crate::roman::lookup(p.as_str()).is_none() && c.contains(p.as_str())
    })
}

/// A usable English title: Latin letters, not the original.
fn good(orig: &str, cand: &str) -> Option<String> {
    let c = cand.trim();
    (latin(c) && c.to_lowercase() != orig.trim().to_lowercase()).then(|| c.to_string())
}

fn it_title(title: &str, artist: &str) -> Look {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    pace(&LAST, 3100);
    let url = format!("https://itunes.apple.com/search?term={}&country=us&media=music&entity=song&limit=8", uenc(&format!("{title} {artist}")));
    let v = match http_json(&url, None, &[]) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("iTunes: {e}")),
    };
    let list = v["results"].as_array().cloned().unwrap_or_default();
    for r in &list {
        if !art_ok(artist, r["artistName"].as_str().unwrap_or("")) {
            continue;
        }
        // the first result of this artist is the best text match for the title
        let name = r["trackName"].as_str().unwrap_or("");
        return match good(title, name) {
            Some(g) => Look::Found(g, format!("iTunes: {name}")),
            None => Look::No(format!("iTunes: best match of the artist is not Latin ({name})")),
        };
    }
    Look::No(format!("iTunes: no result of this artist ({} results)", list.len()))
}

fn ne_title(title: &str, artist: &str) -> Look {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    pace(&LAST, 400);
    const NE: &str = "https://music.163.com/";
    let hdr = [("Referer", NE), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", "appver=2.0.2; os=pc")];
    let body = format!("s={}&type=1&limit=8&offset=0&total=true&csrf_token=", uenc(&format!("{title} {artist}")));
    let v = match http_json(&format!("{NE}api/cloudsearch/pc"), Some(&body), &hdr) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("NetEase: {e}")),
    };
    let songs = v["result"]["songs"].as_array().cloned().unwrap_or_default();
    for s in &songs {
        let by = s["ar"].as_array().map_or(false, |l| l.iter().any(|a| art_ok(artist, a["name"].as_str().unwrap_or(""))));
        if !by {
            continue;
        }
        let name = s["name"].as_str().unwrap_or("");
        if let Some(g) = good(title, name) {
            return Look::Found(g, format!("NetEase: song name {name}"));
        }
        let mut cands: Vec<String> = vec![];
        for key in ["tns", "alia"] {
            cands.extend(s[key].as_array().map(|l| l.iter().filter_map(|x| x.as_str()).map(|x| x.trim().to_string()).collect::<Vec<_>>()).unwrap_or_default());
        }
        return match cands.iter().find_map(|c| good(title, c)) {
            Some(g) => Look::Found(g, format!("NetEase: translated name / alias {cands:?}")),
            None => Look::No(format!("NetEase: song found ({name}), no Latin name {cands:?}")),
        };
    }
    Look::No(format!("NetEase: no song of this artist ({} results)", songs.len()))
}

fn mb_title(title: &str, artist: &str) -> Look {
    let clean = |s: &str| s.replace(['"', '\\'], " ");
    let first = crate::roman::artist_parts(artist).first().map_or(String::new(), |s| s.to_string());
    let q = format!("recording:\"{}\" AND artist:\"{}\"", clean(title), clean(&first));
    let url = format!("https://musicbrainz.org/ws/2/recording/?query={}&fmt=json&limit=5", uenc(&q));
    let (st, body) = match crate::artsearch::mb_fetch(&url) {
        Ok(x) => x,
        Err(e) => return Look::Err(format!("MusicBrainz: {e}")),
    };
    if !(200..300).contains(&st) {
        return Look::Err(format!("MusicBrainz: HTTP {st}"));
    }
    let v: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("MusicBrainz: unreadable answer ({e})")),
    };
    let recs = v["recordings"].as_array().cloned().unwrap_or_default();
    for r in &recs {
        if r["score"].as_i64().unwrap_or(0) < 90 {
            continue;
        }
        let by = r["artist-credit"].as_array().map_or(false, |l| l.iter().any(|a| art_ok(artist, a["name"].as_str().unwrap_or("")) || art_ok(artist, a["artist"]["name"].as_str().unwrap_or(""))));
        if !by {
            continue;
        }
        let name = r["title"].as_str().unwrap_or("");
        if let Some(g) = good(title, name) {
            return Look::Found(g, format!("MusicBrainz: recording title {name}"));
        }
        let en = r["aliases"].as_array().cloned().unwrap_or_default();
        let alias = en
            .iter()
            .filter(|x| x["locale"].as_str().map_or(false, |l| l == "en" || l.starts_with("en_")))
            .filter_map(|x| x["name"].as_str())
            .find_map(|c| good(title, c));
        return match alias {
            Some(g) => Look::Found(g, "MusicBrainz: English alias".into()),
            None => Look::No(format!("MusicBrainz: recording found ({name}), no Latin title")),
        };
    }
    Look::No(format!("MusicBrainz: no recording of this artist ({} results)", recs.len()))
}

fn dz_title(title: &str, artist: &str) -> Look {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    pace(&LAST, 300);
    let q = format!("track:\"{}\" artist:\"{}\"", title.replace('"', " "), crate::roman::artist_parts(artist).first().copied().unwrap_or("").replace('"', " "));
    let v = match http_json(&format!("https://api.deezer.com/search?q={}&limit=8", uenc(&q)), None, &[]) {
        Ok(v) => v,
        Err(e) => return Look::Err(format!("Deezer: {e}")),
    };
    let list = v["data"].as_array().cloned().unwrap_or_default();
    for r in &list {
        if !art_ok(artist, r["artist"]["name"].as_str().unwrap_or("")) {
            continue;
        }
        let name = r["title"].as_str().unwrap_or("");
        return match good(title, name) {
            Some(g) => Look::Found(g, format!("Deezer: {name}")),
            None => Look::No(format!("Deezer: best match of the artist is not Latin ({name})")),
        };
    }
    Look::No(format!("Deezer: no result of this artist ({} results)", list.len()))
}

/// English titles for `items` (title, artist tag) from `prov`, one by one. Songs without an artist are skipped (too vague).
pub fn start_titles(items: Vec<(String, String)>, prov: Prov, wake: impl Fn() + Send + 'static) -> Receiver<Msg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        write_log(&format!("[utc {:02}:{:02}:{:02}] titles via {}: {} to look up\n", secs / 3600 % 24, secs / 60 % 60, secs % 60, prov.label(), items.len()));
        let chain: Vec<fn(&str, &str) -> Look> = match prov {
            Prov::Auto => vec![it_title as fn(&str, &str) -> Look, ne_title, mb_title, dz_title],
            Prov::ITunes => vec![it_title],
            Prov::NetEase => vec![ne_title],
            Prov::MusicBrainz => vec![mb_title],
            Prov::Deezer => vec![dz_title],
        };
        for (title, artist) in items {
            let mut notes: Vec<String> = Vec::new();
            let mut errored = false;
            let mut found: Option<String> = None;
            if artist.trim().is_empty() {
                notes.push("no artist tag, skipped".into());
            } else {
                for f in &chain {
                    match f(&title, &artist) {
                        Look::Found(r, l) => {
                            notes.push(l);
                            found = Some(r);
                            break;
                        }
                        Look::No(l) => notes.push(l),
                        Look::Err(l) => {
                            notes.push(l);
                            errored = true;
                        }
                    }
                }
            }
            write_log(&format!("title {title} / {artist} -> {}\n    {}\n", found.as_deref().unwrap_or("-"), notes.join("\n    ")));
            let sent = match found {
                Some(r) => tx.send(Msg::Done(vec![(title, r)])),
                None if !errored => tx.send(Msg::Miss(vec![title])),
                None => Ok(()),
            };
            if sent.is_err() {
                return;
            }
            wake();
        }
        let _ = tx.send(Msg::Finished);
        wake();
    });
    rx
}
