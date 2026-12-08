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
