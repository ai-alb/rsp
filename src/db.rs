//! SQLite library cache: songs, music folders, small key/value settings.
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Song {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: String, // release year from the tag ("" = none)
    pub track: u32,
    pub dur: f32,
    pub size: u64,
    pub mtime: i64,
    pub lrc: bool,   // a .lrc file with the same name sits next to the song (the HTML's " · lyrics")
    pub piclen: i64, // length of the embedded picture as the HTML records it (0 = none, -1 = unknown), part of the art key
}

/// `%APPDATA%\\rsmus` (AppData\\Roaming\\rsmus). An existing `rsplayer` folder from older builds is moved there once, so the library,
/// favourites, playlists and settings are kept.
pub fn data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let new = base.join("rsmus");
    // the move of an old folder runs once per process, not at every call (`open` runs on many threads)
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| {
        let old = base.join("rsplayer");
        if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
            let _ = std::fs::create_dir_all(&new);
            if let Ok(rd) = std::fs::read_dir(&old) {
                for e in rd.flatten() {
                    if e.path().is_file() {
                        let _ = std::fs::copy(e.path(), new.join(e.file_name()));
                    }
                }
            }
        }
    });
    let _ = std::fs::create_dir_all(&new);
    new
}

pub fn db_path() -> PathBuf {
    data_dir().join("library.db")
}

pub fn open() -> rusqlite::Result<Connection> {
    use std::sync::atomic::{AtomicBool, Ordering};
    // tables and column upgrades run once per process: later opens (cover workers, scan, other threads) skip them. The flag is set only after a clean run.
    static SCHEMA_DONE: AtomicBool = AtomicBool::new(false);
    let c = Connection::open(db_path())?;
    // WAL is stored in the database file (sqlite.org/wal.html, 3.3); `synchronous` belongs to the connection
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    if !SCHEMA_DONE.load(Ordering::Acquire) {
        schema(&c)?;
        SCHEMA_DONE.store(true, Ordering::Release);
    }
    Ok(c)
}

fn schema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS songs(
            path TEXT PRIMARY KEY, title TEXT, artist TEXT, album TEXT, genre TEXT,
            track INTEGER, dur REAL, size INTEGER, mtime INTEGER, year TEXT NOT NULL DEFAULT '', piclen INTEGER NOT NULL DEFAULT -1, lrc INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS folders(path TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
         CREATE TABLE IF NOT EXISTS art(key TEXT PRIMARY KEY, data BLOB);
         CREATE TABLE IF NOT EXISTS pins(k TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS favs(path TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS stats(path TEXT PRIMARY KEY, n INTEGER, last INTEGER);
         CREATE TABLE IF NOT EXISTS added(path TEXT PRIMARY KEY, t INTEGER);
         CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS pl_items(pl INTEGER NOT NULL, pos INTEGER NOT NULL, path TEXT NOT NULL, PRIMARY KEY(pl, pos));
         CREATE TABLE IF NOT EXISTS quality(path TEXT PRIMARY KEY, size INTEGER, mtime INTEGER, headline TEXT, detail TEXT, flag INTEGER);
         CREATE TABLE IF NOT EXISTS roman(src TEXT PRIMARY KEY, out TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS trans(src TEXT PRIMARY KEY, out TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS offsrc(src TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS names_miss(src TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS official(src TEXT PRIMARY KEY, out TEXT NOT NULL, mbid TEXT NOT NULL DEFAULT '');",
    )?;
    // older databases have no year column: add it and mark every song as changed so the next scan reads the year tags
    if c.execute("ALTER TABLE songs ADD COLUMN year TEXT NOT NULL DEFAULT ''", []).is_ok() {
        let _ = c.execute("UPDATE songs SET mtime=-1", []);
    }
    // older databases have no piclen column (art key = folder + album + picture length, like the HTML): add it, re-read the tags
    // and drop the thumbnails, which were stored under the old keys
    if c.execute("ALTER TABLE songs ADD COLUMN piclen INTEGER NOT NULL DEFAULT -1", []).is_ok() {
        let _ = c.execute("UPDATE songs SET mtime=-1", []);
        let _ = c.execute("DELETE FROM art", []);
    }
    // older databases have no lrc column: add it and re-read once so every song gets its flag
    if c.execute("ALTER TABLE songs ADD COLUMN lrc INTEGER NOT NULL DEFAULT 0", []).is_ok() {
        let _ = c.execute("UPDATE songs SET mtime=-1", []);
    }
    // older databases have no answer date on official names: add it, stamp the old answers with today (an empty answer is asked again after 90 days)
    if c.execute("ALTER TABLE official ADD COLUMN asked INTEGER NOT NULL DEFAULT 0", []).is_ok() {
        let _ = c.execute("UPDATE official SET asked=CAST(strftime('%s','now') AS INTEGER)", []);
    }
    Ok(())
}

pub fn folders(c: &Connection) -> Vec<String> {
    let Ok(mut st) = c.prepare("SELECT path FROM folders ORDER BY path") else { return vec![] };
    st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn add_folder(c: &Connection, p: &str) {
    let _ = c.execute("INSERT OR IGNORE INTO folders(path) VALUES(?1)", params![p]);
}

/// Removes the folder and every song stored under it.
pub fn remove_folder(c: &Connection, p: &str) {
    let _ = c.execute("DELETE FROM folders WHERE path=?1", params![p]);
    let like = format!("{}%", escape_like(&with_sep(p)));
    let _ = c.execute("DELETE FROM songs WHERE path LIKE ?1 ESCAPE '\\'", params![like]);
}

pub fn with_sep(p: &str) -> String {
    if p.ends_with('/') || p.ends_with('\\') { p.to_string() } else { format!("{p}{}", std::path::MAIN_SEPARATOR) }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub fn all_songs(c: &Connection) -> Vec<Song> {
    let Ok(mut st) = c.prepare("SELECT path,title,artist,album,genre,track,dur,size,mtime,year,piclen,lrc FROM songs") else { return vec![] };
    st.query_map([], |r| {
        Ok(Song {
            path: r.get(0)?,
            // a NULL in one column must not drop the song from the list (the row would fail and `flatten` skips it)
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            artist: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            album: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            genre: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            track: r.get::<_, Option<i64>>(5)?.unwrap_or(0) as u32,
            dur: r.get::<_, Option<f64>>(6)?.unwrap_or(0.0) as f32,
            size: r.get::<_, Option<i64>>(7)?.unwrap_or(0) as u64,
            mtime: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
            year: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            piclen: r.get::<_, Option<i64>>(10)?.unwrap_or(-1),
            lrc: r.get::<_, Option<i64>>(11)?.unwrap_or(0) != 0,
        })
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

/// path -> (size, mtime) of everything already stored.
pub fn known(c: &Connection) -> HashMap<String, (u64, i64)> {
    let Ok(mut st) = c.prepare("SELECT path,size,mtime FROM songs") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)?))))
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
}

/// path -> `.lrc` flag of everything already stored.
pub fn lrc_flags(c: &Connection) -> HashMap<String, bool> {
    let Ok(mut st) = c.prepare("SELECT path,lrc FROM songs") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0) != 0)))
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
}

/// Sets the `.lrc` flag of stored songs (the rest of the row stays).
pub fn set_lrc_flags(c: &mut Connection, items: &[(String, bool)]) -> rusqlite::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare("UPDATE songs SET lrc=?2 WHERE path=?1")?;
        for (p, v) in items {
            st.execute(params![p, *v as i64])?;
        }
    }
    tx.commit()
}

pub fn upsert(c: &mut Connection, songs: &[Song]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare(
            "INSERT OR REPLACE INTO songs(path,title,artist,album,genre,track,dur,size,mtime,year,piclen,lrc) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        )?;
        for s in songs {
            st.execute(params![s.path, s.title, s.artist, s.album, s.genre, s.track as i64, s.dur as f64, s.size as i64, s.mtime, s.year, s.piclen, s.lrc as i64])?;
        }
    }
    tx.commit()
}

pub fn delete_paths(c: &mut Connection, paths: &[String]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare("DELETE FROM songs WHERE path=?1")?;
        for p in paths {
            st.execute(params![p])?;
        }
    }
    tx.commit()
}

/// Cached cover thumbnail (JPEG bytes); an empty blob means the album has no cover.
pub fn art_get(c: &Connection, key: &str) -> Option<Vec<u8>> {
    c.query_row("SELECT data FROM art WHERE key=?1", params![key], |r| r.get(0)).ok()
}

/// Stores several thumbnails in one transaction.
pub fn art_put_many(c: &mut Connection, items: &[(String, Vec<u8>)]) {
    let Ok(tx) = c.transaction() else { return };
    {
        let Ok(mut st) = tx.prepare_cached("INSERT OR REPLACE INTO art(key,data) VALUES(?1,?2)") else { return };
        for (k, v) in items {
            let _ = st.execute(params![k, v]);
        }
    }
    let _ = tx.commit();
}

/// Keys of every album that already has a stored thumbnail (or a stored "no cover").
pub fn art_keys(c: &Connection) -> std::collections::HashSet<String> {
    let Ok(mut st) = c.prepare("SELECT key FROM art") else { return Default::default() };
    st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.flatten().collect()).unwrap_or_default()
}

/// Drops one stored thumbnail (its cover was replaced).
pub fn art_del(c: &Connection, key: &str) {
    let _ = c.execute("DELETE FROM art WHERE key=?1", params![key]);
}

pub fn art_clear(c: &Connection) {
    let _ = c.execute("DELETE FROM art", []);
}

pub fn get_setting(c: &Connection, k: &str) -> Option<String> {
    c.query_row("SELECT v FROM settings WHERE k=?1", params![k], |r| r.get(0)).ok()
}

pub fn set_setting(c: &Connection, k: &str, v: &str) {
    let _ = c.execute("INSERT OR REPLACE INTO settings(k,v) VALUES(?1,?2)", params![k, v]);
}

/// Cached romanized names: original text -> Latin text.
pub fn roman_load(c: &Connection) -> HashMap<String, String> {
    let Ok(mut st) = c.prepare("SELECT src,out FROM roman") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn roman_del_many(c: &Connection, keys: &[String]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for k in keys {
        let _ = tx.execute("DELETE FROM roman WHERE src=?1", params![k]);
    }
    let _ = tx.commit();
}

pub fn roman_clear(c: &Connection) {
    let _ = c.execute("DELETE FROM roman", []);
    let _ = c.execute("DELETE FROM names_miss", []);
}

/// Official English artist names from MusicBrainz: artist tag text -> name (empty = MusicBrainz has none).
pub fn official_load(c: &Connection) -> HashMap<String, String> {
    let Ok(mut st) = c.prepare("SELECT src,out FROM official WHERE out<>'' OR asked > CAST(strftime('%s','now') AS INTEGER) - 7776000") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|it| it.flatten().collect()).unwrap_or_default()
}

/// Items are (artist tag text, official name or empty, MusicBrainz id).
pub fn official_put_many(c: &Connection, items: &[(String, String, String)]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for (src, out, id) in items {
        let _ = tx.execute("INSERT OR REPLACE INTO official(src,out,mbid,asked) VALUES(?1,?2,?3,CAST(strftime('%s','now') AS INTEGER))", params![src, out, id]);
    }
    let _ = tx.commit();
}

pub fn official_clear(c: &Connection) {
    let _ = c.execute("DELETE FROM official", []);
}

/// Cached English translations of titles and album names: original text -> English.
pub fn trans_load(c: &Connection) -> HashMap<String, String> {
    let Ok(mut st) = c.prepare("SELECT src,out FROM trans") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn trans_put_many(c: &Connection, items: &[(String, String)]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for (src, out) in items {
        let _ = tx.execute("INSERT OR REPLACE INTO trans(src,out) VALUES(?1,?2)", params![src, out]);
    }
    let _ = tx.commit();
}

pub fn trans_del_many(c: &Connection, srcs: &[String]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for s in srcs {
        let _ = tx.execute("DELETE FROM trans WHERE src=?1", params![s]);
    }
    let _ = tx.commit();
}

pub fn trans_clear(c: &Connection) {
    let _ = c.execute("DELETE FROM trans", []);
    let _ = c.execute("DELETE FROM offsrc", []);
}

/// Texts whose English answer in `trans` is an official one from the web (iTunes, MusicBrainz, ...). Any other answer is machine translation.
pub fn off_load(c: &Connection) -> std::collections::HashSet<String> {
    let Ok(mut st) = c.prepare("SELECT src FROM offsrc") else { return Default::default() };
    st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn off_put_many(c: &Connection, items: &[String]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for s in items {
        let _ = tx.execute("INSERT OR IGNORE INTO offsrc(src) VALUES(?1)", params![s]);
    }
    let _ = tx.commit();
}

/// Pins ("t:<song path>", "d:<folder path>") and favourites (song paths).
pub fn load_pins(c: &Connection) -> std::collections::HashSet<String> {
    let Ok(mut st) = c.prepare("SELECT k FROM pins") else { return Default::default() };
    st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn set_pin(c: &Connection, k: &str, on: bool) {
    let _ = if on { c.execute("INSERT OR IGNORE INTO pins(k) VALUES(?1)", params![k]) } else { c.execute("DELETE FROM pins WHERE k=?1", params![k]) };
}

pub fn load_favs(c: &Connection) -> std::collections::HashSet<String> {
    let Ok(mut st) = c.prepare("SELECT path FROM favs") else { return Default::default() };
    st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn set_fav(c: &Connection, path: &str, on: bool) {
    let _ = if on { c.execute("INSERT OR IGNORE INTO favs(path) VALUES(?1)", params![path]) } else { c.execute("DELETE FROM favs WHERE path=?1", params![path]) };
}

/// path -> (play count, last played in ms since 1970).
/// HTML "Date added": the time (ms) a song was first seen by the library.
pub fn load_added(c: &Connection) -> HashMap<String, i64> {
    let Ok(mut st) = c.prepare("SELECT path,t FROM added") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map(|it| it.flatten().collect()).unwrap_or_default()
}

pub fn put_added_many(c: &Connection, items: &[(String, i64)]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    for (p, t) in items {
        let _ = tx.execute("INSERT OR IGNORE INTO added(path,t) VALUES(?1,?2)", params![p, t]);
    }
    let _ = tx.commit();
}

pub fn load_stats(c: &Connection) -> HashMap<String, (u32, i64)> {
    let Ok(mut st) = c.prepare("SELECT path,n,last FROM stats") else { return HashMap::new() };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as u32, r.get::<_, i64>(2)?))))
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
}

pub fn put_stat(c: &Connection, path: &str, n: u32, last: i64) {
    let _ = c.execute("INSERT OR REPLACE INTO stats(path,n,last) VALUES(?1,?2,?3)", params![path, n as i64, last]);
}

/// Playlists: (id, name, song paths in order). Songs that are not in the library right now stay in the list (HTML keeps them as "missing").
pub fn load_playlists(c: &Connection) -> Vec<(i64, String, Vec<String>)> {
    let Ok(mut st) = c.prepare("SELECT id,name FROM playlists ORDER BY id") else { return vec![] };
    let heads: Vec<(i64, String)> = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map(|it| it.flatten().collect()).unwrap_or_default();
    let Ok(mut it) = c.prepare("SELECT path FROM pl_items WHERE pl=?1 ORDER BY pos") else { return vec![] };
    heads
        .into_iter()
        .map(|(id, name)| {
            let keys: Vec<String> = it.query_map(params![id], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect()).unwrap_or_default();
            (id, name, keys)
        })
        .collect()
}

pub fn new_playlist(c: &Connection, name: &str) -> i64 {
    let _ = c.execute("INSERT INTO playlists(name) VALUES(?1)", params![name]);
    c.last_insert_rowid()
}

pub fn rename_playlist(c: &Connection, id: i64, name: &str) {
    let _ = c.execute("UPDATE playlists SET name=?2 WHERE id=?1", params![id, name]);
}

pub fn delete_playlist(c: &Connection, id: i64) {
    let _ = c.execute("DELETE FROM playlists WHERE id=?1", params![id]);
    let _ = c.execute("DELETE FROM pl_items WHERE pl=?1", params![id]);
}

/// Rewrites the song list of one playlist.
pub fn save_playlist_items(c: &Connection, id: i64, keys: &[String]) {
    let Ok(tx) = c.unchecked_transaction() else { return };
    let _ = tx.execute("DELETE FROM pl_items WHERE pl=?1", params![id]);
    for (i, k) in keys.iter().enumerate() {
        let _ = tx.execute("INSERT INTO pl_items(pl,pos,path) VALUES(?1,?2,?3)", params![id, i as i64, k]);
    }
    let _ = tx.commit();
}

/// Cached quality verdict of Song details (headline, detail, flag); valid only while size and mtime still match.
pub fn quality_get(c: &Connection, path: &str, size: u64, mtime: i64) -> Option<(String, String, bool)> {
    c.query_row(
        "SELECT headline, detail, flag FROM quality WHERE path=?1 AND size=?2 AND mtime=?3",
        params![path, size as i64, mtime],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0)),
    )
    .ok()
}

pub fn quality_put(c: &Connection, path: &str, size: u64, mtime: i64, headline: &str, detail: &str, flag: bool) {
    let _ = c.execute(
        "INSERT OR REPLACE INTO quality(path,size,mtime,headline,detail,flag) VALUES(?1,?2,?3,?4,?5,?6)",
        params![path, size as i64, mtime, headline, detail, flag as i64],
    );
}
