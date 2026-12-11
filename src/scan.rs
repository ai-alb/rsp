//! Folder scanner: walks the music folders, reads tags + duration with the own reader `tagread` (in parallel) for new or changed files only.
//! v0.14c: for MP3 files the cover thumbnail is made in the same pass (the picture sits right behind the tag we just read).
use crate::db::{self, Song};
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::UNIX_EPOCH;

pub const AUDIO: [&str; 9] = ["mp3", "m4a", "aac", "wav", "ogg", "oga", "opus", "flac", "weba"];

pub enum Msg {
    Status(String),
    /// `note`: short numbers of this scan for the status line (files listed, files read, errors).
    Done { added: usize, removed: usize, note: String },
}

struct Found {
    path: String,
    size: u64,
    mtime: i64,
}

/// Suffix of the temporary copies the art, tag and lyrics writers make next to a song (`<song>.rsmus-tmp`, `<song>.lrc.rsmus-tmp`).
const STALE_TMP: &str = ".rsmus-tmp";

/// Windows drive-root folders that deny listing and hold no music: they would count as errors in every scan.
fn is_system_dir(name: &str) -> bool {
    name.eq_ignore_ascii_case("$RECYCLE.BIN") || name.eq_ignore_ascii_case("System Volume Information")
}

/// A temporary copy left behind by a crash: removed once it is over an hour old (a younger one may belong to a save in progress).
fn drop_stale_tmp(p: &Path) {
    let old = std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 3600);
    if old {
        let _ = std::fs::remove_file(p);
    }
}

/// `fail` collects folders that could not be listed completely (with trailing separator): songs under them must not be treated as deleted.
/// `chain` holds the real (canonical) path of the music folder being walked and of every symlink / junction target followed
/// to get here: a link that leads back into one of them (or to a folder that contains one) is skipped, so a loop cannot run away
/// and no song is listed twice. Empty = the folder's real path is unknown: links are not followed.
fn walk(dir: &Path, out: &mut Vec<Found>, bad: &mut Vec<String>, fail: &mut Vec<String>, chain: &mut Vec<std::path::PathBuf>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            bad.push(format!("cannot read folder {}: {e}", dir.display()));
            fail.push(db::with_sep(&dir.to_string_lossy()));
            return;
        }
    };
    for e in rd {
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                bad.push(format!("skipped entry in {}: {err}", dir.display()));
                fail.push(db::with_sep(&dir.to_string_lossy()));
                continue;
            }
        };
        let ft = match e.file_type() {
            Ok(ft) => ft,
            Err(err) => {
                bad.push(format!("skipped {} (file type): {err}", e.path().display()));
                fail.push(db::with_sep(&dir.to_string_lossy()));
                continue;
            }
        };
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        // `file_type` does not follow links (symlinks, and junctions on Windows): resolve the target to learn what it is
        let linked = ft.is_symlink();
        let (is_dir, is_file) = if linked {
            match std::fs::metadata(&path) {
                Ok(m) => (m.is_dir(), m.is_file()),
                Err(err) => {
                    // dangling link or target not reachable (drive unplugged): its songs stay in the library
                    if !name.starts_with('.') && !is_system_dir(&name) {
                        bad.push(format!("skipped link {}: {err}", path.display()));
                        fail.push(db::with_sep(&path.to_string_lossy()));
                    }
                    continue;
                }
            }
        } else {
            (ft.is_dir(), ft.is_file())
        };
        if is_dir {
            if name.starts_with('.') || is_system_dir(&name) {
                continue;
            }
            if !linked {
                walk(&path, out, bad, fail, chain);
                continue;
            }
            let real = match std::fs::canonicalize(&path) {
                Ok(r) if !chain.is_empty() => r,
                Ok(_) => {
                    bad.push(format!("skipped link {}: real path of the music folder unknown", path.display()));
                    fail.push(db::with_sep(&path.to_string_lossy()));
                    continue;
                }
                Err(err) => {
                    bad.push(format!("skipped link {}: {err}", path.display()));
                    fail.push(db::with_sep(&path.to_string_lossy()));
                    continue;
                }
            };
            if chain.iter().any(|c| real.starts_with(c) || c.starts_with(&real)) {
                continue; // loops back into the library or repeats a folder already walked: those songs are listed once, by their own path
            }
            chain.push(real);
            walk(&path, out, bad, fail, chain);
            chain.pop();
        } else if is_file {
            if name.ends_with(STALE_TMP) {
                drop_stale_tmp(&path);
                continue;
            }
            if name.starts_with("._") {
                continue; // macOS AppleDouble sidecar (`._Song.mp3`): not audio, would become a junk row (R308)
            }
            let ext = name.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
            if AUDIO.contains(&ext.as_str()) {
                let md = if linked { std::fs::metadata(&path) } else { e.metadata() };
                let md = match md {
                    Ok(md) => md,
                    Err(err) => {
                        bad.push(format!("skipped {} (metadata): {err}", path.display()));
                        fail.push(db::with_sep(&dir.to_string_lossy()));
                        continue;
                    }
                };
                let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
                out.push(Found { path: path.to_string_lossy().into_owned(), size: md.len(), mtime });
            }
        }
    }
}

/// Raw bytes of an ID3 picture frame (`off`, `len` from `piclen`), read from the already open file.
fn read_frame(f: &mut std::fs::File, off: u64, len: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut v = Vec::with_capacity(len as usize);
    f.by_ref().take(len).read_to_end(&mut v).ok()?;
    (v.len() as u64 == len).then_some(v)
}

/// The file opened once for the scan (R3): handle, length, first 64 KB (or the whole file if smaller).
/// `piclen`, `tagread` and the thumbnail read share it; each read seeks first, so the shared cursor is harmless.
fn open_head(path: &str) -> Option<(std::fs::File, u64, Vec<u8>)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut head = Vec::with_capacity(size.min(65536) as usize);
    f.by_ref().take(65536).read_to_end(&mut head).ok()?;
    Some((f, size, head))
}

/// Fallback for files the own reader cannot parse (wav, aac, weba, unsynchronised ID3, damage): lofty, relaxed, no cover bytes.
fn lofty_read(path: &str) -> Option<crate::tagread::Info> {
    use lofty::config::{ParseOptions, ParsingMode};
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::Accessor;
    let opts = ParseOptions::new().read_cover_art(false).parsing_mode(ParsingMode::Relaxed);
    let tf = lofty::probe::Probe::open(path).ok()?.options(opts).read().ok()?;
    let mut o = crate::tagread::Info { title: String::new(), artist: String::new(), album: String::new(), genre: String::new(), track: 0, year: String::new(), dur: 0.0, fixes: Vec::new() };
    o.dur = tf.properties().duration().as_secs_f32();
    if let Some(t) = tf.primary_tag().or_else(|| tf.first_tag()) {
        fn g(v: Option<std::borrow::Cow<'_, str>>) -> String {
            v.map(|x| x.trim().to_string()).unwrap_or_default()
        }
        o.title = g(t.title());
        o.artist = g(t.artist());
        o.album = g(t.album());
        o.genre = g(t.genre());
        o.track = t.track().unwrap_or(0);
        o.year = t.date().map(|d| d.year).filter(|y| *y > 0).map(|y| y.to_string()).unwrap_or_default();
    }
    Some(o)
}

/// Row for a file whose read panicked: file name as title, no tags.
fn fallback_song(f: &Found) -> Song {
    let stem = Path::new(&f.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    Song { path: f.path.clone(), title: stem, size: f.size, mtime: f.mtime, piclen: -1, ..Default::default() }
}

/// Reads one file. The second result is a cover thumbnail (album key, JPEG) when this file is the first of its album key
/// that has an embedded ID3 picture and the key is not stored yet; `claimed` holds the keys taken (stored or in work).
/// Anything not made here (folder covers, flac / m4a / ogg pictures, failures) is left to the warm-up, which skips stored keys.
fn read_song(f: &Found, claimed: &std::sync::Mutex<HashSet<String>>) -> (Song, Option<(String, Vec<u8>)>) {
    let stem = Path::new(&f.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // the HTML player's picture length (-1 unknown, 0 none, else the picture length), keeping the picture's position
    let mut opened = open_head(&f.path);
    let ptags = match &opened {
        Some((fh, size, head)) => match fh.try_clone() {
            Ok(c) => crate::piclen::read_tags_from(c, *size, head.clone()),
            Err(_) => Err(crate::piclen::Fail::Bad),
        },
        None => Err(crate::piclen::Fail::Bad),
    };
    let piclen = match &ptags {
        Ok(t) => t.pic.as_ref().map_or(0, |r| r.len as i64),
        Err(_) => -1,
    };
    // where the first ID3 picture frame lies (MP3 only), kept for the thumbnail below
    let frame: Option<(u64, u64)> = match &ptags {
        Ok(t) => t.pic.as_ref().filter(|r| matches!(r.kind, crate::piclen::Kind::Apic | crate::piclen::Kind::Pic2) && r.len <= 16 << 20).map(|r| (r.off, r.len)),
        Err(_) => None,
    };
    let mut s = Song { path: f.path.clone(), title: stem, size: f.size, mtime: f.mtime, piclen, lrc: Path::new(&f.path).with_extension("lrc").is_file(), ..Default::default() };
    // own reader (never reads the picture bytes); a file it cannot read keeps the file name as title
    let own = opened.as_ref().and_then(|(fh, size, head)| crate::tagread::read_from(&f.path, fh.try_clone().ok()?, *size, head.clone()));
    match own.or_else(|| lofty_read(&f.path)) {
        Some(o) => {
            if !o.title.is_empty() {
                s.title = o.title;
            }
            s.artist = o.artist;
            s.album = o.album;
            s.genre = o.genre;
            s.track = o.track;
            s.year = o.year;
            s.dur = o.dur;
        }
        // R307: neither reader could read the file (locked, offline cloud file, antivirus hold): -1 never equals a real date,
        // so the next scan reads it again instead of keeping a row without tags for good
        None => s.mtime = -1,
    }
    // thumbnail in the same pass: same key as the warm-up (`art::base_key` with the folder as `sdir` in app.rs)
    let mut thumb = None;
    if let (Some((off, len)), true) = (frame, s.piclen > 0) {
        let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let key = crate::art::base_key(&s.path, &dir, &s.album, s.piclen);
        if claimed.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone()) {
            let jpg = opened.as_mut().and_then(|(fh, _, _)| read_frame(fh, off, len)).and_then(|b| crate::art::thumb_from_id3_frame(&b));
            if let Some(j) = jpg {
                thumb = Some((key, j));
            }
        }
    }
    (s, thumb)
}

/// Scans `folders`; sends progress on `tx`. Runs on its own thread with its own DB connection.
/// `force` re-reads every file (and replaces its row) even when size and date are unchanged.
pub fn run(folders: Vec<String>, force: bool, tx: Sender<Msg>) {
    let mut c = match db::open() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Msg::Status(format!("database error: {e}")));
            let _ = tx.send(Msg::Done { added: 0, removed: 0, note: String::new() });
            return;
        }
    };
    if force {
        db::art_clear(&c);
    }
    // album keys that already have a stored thumbnail (none after a forced scan): the scan makes no thumbnail for them
    let claimed = std::sync::Mutex::new(db::art_keys(&c));
    let _ = tx.send(Msg::Status("Listing files...".into()));
    let mut found = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for f in &folders {
        let mut chain: Vec<std::path::PathBuf> = std::fs::canonicalize(f).into_iter().collect();
        walk(Path::new(f), &mut found, &mut bad, &mut failed, &mut chain);
    }
    // nested music folders list the same file twice: read it once
    found.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    found.dedup_by(|a, b| a.path == b.path);
    let known = db::known(&c);
    let present: HashSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
    let roots: Vec<String> = folders.iter().map(|f| db::with_sep(f)).collect();
    // a folder that exists but lists no song at all while the library knows songs under it (drive letter reassigned, share mounted empty): keep them
    for r in &roots {
        if !failed.contains(r) && !found.iter().any(|f| f.path.starts_with(r.as_str())) && known.keys().any(|p| p.starts_with(r.as_str())) {
            bad.push(format!("folder {r} lists no songs: its known songs are kept (remove the folder in the menu to drop them)"));
            failed.push(r.clone());
        }
    }
    // songs in the DB under a scanned folder that are no longer on disk; a folder that could not be listed (drive unplugged, no access) keeps its songs
    let gone: Vec<String> = known
        .keys()
        .filter(|p| roots.iter().any(|r| p.starts_with(r.as_str())) && !present.contains(p.as_str()) && !failed.iter().any(|d| p.starts_with(d.as_str())))
        .cloned()
        .collect();
    let todo: Vec<&Found> = found.iter().filter(|f| force || known.get(&f.path) != Some(&(f.size, f.mtime))).collect();
    let total = todo.len();
    let _ = tx.send(Msg::Status(format!("Reading tags of {total} new or changed files...")));
    // Reading tags waits on the disk, so use more threads than cores. Results stream to this
    // thread, which writes them to SQLite in batches while the workers keep reading.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = (cores * 2).clamp(8, 32);
    let mut added = 0;
    let mut seen = 0;
    let mut buf: Vec<Song> = Vec::with_capacity(1000);
    let mut abuf: Vec<(String, Vec<u8>)> = Vec::new(); // thumbnails made in this pass, written in batches
    let mut errs: Vec<String> = Vec::new(); // database errors of this scan (counted in the note)
    let flush = |c: &mut rusqlite::Connection, buf: &mut Vec<Song>, added: &mut usize, errs: &mut Vec<String>| {
        match db::upsert(c, buf) {
            Ok(()) => *added += buf.len(),
            Err(e) => errs.push(format!("could not store {} songs: {e}", buf.len())),
        }
        buf.clear();
    };
    std::thread::scope(|sc| {
        let (stx, srx) = std::sync::mpsc::channel::<(Song, Option<(String, Vec<u8>)>)>();
        let todo = &todo;
        let claimed = &claimed;
        std::thread::Builder::new()
            .name("scan-read".into())
            .spawn_scoped(sc, move || {
                // the workers take the files strictly in directory order (one shared counter), so at any moment
                // all of them read neighbouring files and the disk heads stay in one area
                let next = std::sync::atomic::AtomicUsize::new(0);
                let next = &next;
                std::thread::scope(|inner| {
                    for n in 0..threads {
                        let stx = stx.clone();
                        let _ = std::thread::Builder::new().name(format!("scan-w{n}")).spawn_scoped(inner, move || loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(f) = todo.get(i) else { break };
                            // a parser panic on one damaged file must not end the scan: that file keeps its file name as title
                            let (s, th) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_song(f, claimed))).unwrap_or_else(|_| (fallback_song(f), None));
                            if stx.send((s, th)).is_err() {
                                break;
                            }
                        });
                    }
                });
                drop(stx); // the workers are done (scope joined): closes the channel
            })
            .ok();
        for (song, th) in srx {
            if let Some(t) = th {
                abuf.push(t);
                if abuf.len() >= 100 {
                    if let Err(e) = db::art_put_many(&mut c, &abuf) {
                        errs.push(format!("could not store {} thumbnails: {e}", abuf.len()));
                    }
                    abuf.clear();
                }
            }
            buf.push(song);
            seen += 1;
            if buf.len() >= 1000 {
                flush(&mut c, &mut buf, &mut added, &mut errs);
            }
            if seen % 200 == 0 {
                let _ = tx.send(Msg::Status(format!("Read {seen} of {total}")));
            }
        }
        if !buf.is_empty() {
            flush(&mut c, &mut buf, &mut added, &mut errs);
        }
        if !abuf.is_empty() {
            if let Err(e) = db::art_put_many(&mut c, &abuf) {
                errs.push(format!("could not store {} thumbnails: {e}", abuf.len()));
            }
            abuf.clear();
        }
    });
    // a reader thread that could not start leaves files unread: say so instead of "read N"
    if seen < total {
        errs.push(format!("{} files were not read (reader threads did not start or stopped early)", total - seen));
    }
    let _ = tx.send(Msg::Status(format!("Read {seen} of {total}")));
    // a `.lrc` added or removed outside the app does not change the song's date: refresh the flag of every song that was not re-read
    let reread: HashSet<&str> = todo.iter().map(|f| f.path.as_str()).collect();
    let flags = db::lrc_flags(&c);
    let stale: Vec<(String, bool)> = found
        .iter()
        .filter(|f| !reread.contains(f.path.as_str()))
        .filter_map(|f| {
            let now = Path::new(&f.path).with_extension("lrc").is_file();
            (flags.get(&f.path) != Some(&now)).then(|| (f.path.clone(), now))
        })
        .collect();
    if let Err(e) = db::set_lrc_flags(&mut c, &stale) {
        errs.push(format!("could not update the lyrics flag of {} songs: {e}", stale.len()));
    }
    let removed = gone.len();
    if let Err(e) = db::delete_paths(&mut c, &gone) {
        errs.push(format!("could not remove {} songs: {e}", gone.len()));
    }
    let nerr = bad.len() + errs.len();
    let note = format!("listed {}, read {seen}{}", found.len(), if nerr > 0 { format!(", {nerr} errors") } else { String::new() });
    let _ = tx.send(Msg::Done { added, removed, note });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scans a temp folder holding copies of the test media (set RSP_TEST_MEDIA), twice: second run must add nothing.
    #[test]
    fn scan_reads_durations_and_is_incremental() {
        let Ok(src) = std::env::var("RSP_TEST_MEDIA") else { return };
        let tmp = std::env::temp_dir().join(format!("rsp_test_{}", std::process::id()));
        let music = tmp.join("music");
        std::fs::create_dir_all(music.join("sub")).unwrap();
        for f in ["t.opus", "t.mp3", "t.flac", "t.m4a"] {
            std::fs::copy(format!("{src}/{f}"), music.join("sub").join(f)).unwrap();
        }
        std::env::set_var("XDG_DATA_HOME", &tmp);
        let folder = music.to_string_lossy().into_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        run(vec![folder.clone()], false, tx);
        let last = rx.iter().last().unwrap();
        assert!(matches!(last, Msg::Done { added: 4, removed: 0, .. }));
        let c = db::open().unwrap();
        let songs = db::all_songs(&c);
        assert_eq!(songs.len(), 4);
        for s in &songs {
            assert!((s.dur - 5.0).abs() < 0.1, "{} dur {}", s.path, s.dur);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        run(vec![folder.clone()], false, tx);
        assert!(matches!(rx.iter().last().unwrap(), Msg::Done { added: 0, removed: 0, .. }));
        std::fs::remove_file(music.join("sub/t.mp3")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        run(vec![folder], false, tx);
        assert!(matches!(rx.iter().last().unwrap(), Msg::Done { added: 0, removed: 1, .. }));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
