// Musixmatch through the crate `musixmatch-inofficial` (the Android app's API, anonymous session). Blocking wrapper for the
// lyrics search threads: one shared tokio runtime and one client; the session token is kept in
// `<data_dir>/rsmus/musixmatch_session.json` (the token endpoint allows only ~2 requests per minute).
use musixmatch_inofficial::models::{SortOrder, SubtitleFormat, TrackId};
use musixmatch_inofficial::Musixmatch;
use std::sync::{Mutex, OnceLock};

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

static CLIENT: Mutex<Option<Musixmatch>> = Mutex::new(None);

fn rt() -> Result<&'static tokio::runtime::Runtime, String> {
    static R: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    R.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| format!("Musixmatch: cannot start its runtime ({e})")))
        .as_ref()
        .map_err(|e| e.clone())
}

fn session_path() -> std::path::PathBuf {
    crate::db::data_dir().join("musixmatch_session.json")
}

fn client() -> Result<Musixmatch, String> {
    let mut g = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = g.as_ref() {
        return Ok(c.clone());
    }
    let _guard = rt()?.enter();
    let c = Musixmatch::builder().storage_file(session_path()).build().map_err(|e| e.to_string())?;
    *g = Some(c.clone());
    Ok(c)
}

/// track.search by title + artist (or free text), best 6 with lyrics, then the synced and plain lyrics of each (in parallel).
pub fn search(title: &str, artist: &str, free: &str) -> Result<Vec<MxTrack>, String> {
    let mx = client()?;
    let (title, artist, free) = (title.to_string(), artist.to_string(), free.to_string());
    let work = async move {
        let mut q = mx.track_search().f_has_lyrics().s_track_rating(SortOrder::Desc);
        if free.is_empty() {
            q = q.q_track(&title);
            if !artist.is_empty() {
                q = q.q_artist(&artist);
            }
        } else {
            q = q.q(&free);
        }
        let tracks = q.send(6, 1).await.map_err(|e| e.to_string())?;
        let mut set = tokio::task::JoinSet::new();
        for (i, t) in tracks.into_iter().enumerate() {
            let mx = mx.clone();
            set.spawn(async move {
                let id = TrackId::TrackId(t.track_id);
                let mut err: Option<String> = None;
                let synced = if t.has_subtitles {
                    match mx.track_subtitle(id.clone(), SubtitleFormat::Lrc, None, None).await {
                        Ok(s) => s.subtitle_body,
                        Err(e) => {
                            err = Some(e.to_string());
                            String::new()
                        }
                    }
                } else {
                    String::new()
                };
                let plain = if t.has_lyrics {
                    match mx.track_lyrics(id).await {
                        Ok(l) => l.lyrics_body,
                        Err(e) => {
                            err.get_or_insert(e.to_string());
                            String::new()
                        }
                    }
                } else {
                    String::new()
                };
                (i, MxTrack { id: t.track_id, name: t.track_name, artist: t.artist_name, album: t.album_name, length: t.track_length, instr: t.instrumental, synced, plain }, err)
            });
        }
        let mut out: Vec<(usize, MxTrack)> = vec![];
        let mut first_err: Option<String> = None;
        while let Some(r) = set.join_next().await {
            if let Ok((i, t, e)) = r {
                if first_err.is_none() {
                    first_err = e;
                }
                out.push((i, t));
            }
        }
        out.sort_by_key(|x| x.0);
        let list: Vec<MxTrack> = out.into_iter().map(|x| x.1).collect();
        // a session or rate error must not look like "no lyrics": report it when no track brought any text
        if let Some(e) = first_err {
            if list.iter().all(|t| t.synced.is_empty() && t.plain.is_empty()) {
                return Err(e);
            }
        }
        Ok::<Vec<MxTrack>, String>(list)
    };
    // R286: the client has no timeout of its own: a stalled connection would keep the search (and the picker) waiting for good
    match rt()?.block_on(tokio::time::timeout(std::time::Duration::from_secs(25), work)) {
        Ok(r) => r,
        Err(_) => Err("Musixmatch did not answer in time".to_string()),
    }
}
