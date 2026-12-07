//! Queue sorting (HTML SORTS.songs / SKEY / songCmp) and queue search ranking (HTML rankQ).
//! The HTML has no sort for the queue; it is the user's own addition using the song sort fields.

use crate::db::Song;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum QSort {
    Title,
    Artist,
    Album,
    Genre,
    Name,
    Folder,
    Modified,
    Added,
    Size,
    Plays,
    LastPlayed,
    // folder lists only
    Count,
    Path,
}

impl QSort {
    pub fn key(self) -> &'static str {
        match self {
            QSort::Title => "title",
            QSort::Artist => "artist",
            QSort::Album => "album",
            QSort::Genre => "genre",
            QSort::Name => "name",
            QSort::Folder => "folder",
            QSort::Modified => "modified",
            QSort::Added => "added",
            QSort::Size => "size",
            QSort::Plays => "plays",
            QSort::LastPlayed => "lastplayed",
            QSort::Count => "count",
            QSort::Path => "path",
        }
    }
    pub fn from_key(k: &str) -> Option<QSort> {
        [QSort::Title, QSort::Artist, QSort::Album, QSort::Genre, QSort::Name, QSort::Folder, QSort::Modified, QSort::Added, QSort::Size, QSort::Plays, QSort::LastPlayed, QSort::Count, QSort::Path]
            .into_iter()
            .find(|q| q.key() == k)
    }
}

/// HTML SORTS.songs (Songs tab and queue).
pub const SORTS: [(QSort, &str); 11] = [
    (QSort::Title, "Title"),
    (QSort::Artist, "Artist"),
    (QSort::Album, "Album"),
    (QSort::Genre, "Genre"),
    (QSort::Name, "File name"),
    (QSort::Folder, "Folder"),
    (QSort::Modified, "Date modified"),
    (QSort::Added, "Date added"),
    (QSort::Size, "File size"),
    (QSort::Plays, "Play count"),
    (QSort::LastPlayed, "Last played"),
];

/// HTML SORTS.infolder (songs inside a folder, and the tree view).
pub const INFOLDER: [(QSort, &str); 10] = [
    (QSort::Name, "File name"),
    (QSort::Title, "Title"),
    (QSort::Artist, "Artist"),
    (QSort::Album, "Album"),
    (QSort::Genre, "Genre"),
    (QSort::Modified, "Date modified"),
    (QSort::Added, "Date added"),
    (QSort::Size, "File size"),
    (QSort::Plays, "Play count"),
    (QSort::LastPlayed, "Last played"),
];

/// HTML SORTS.folders (Directory tab, linear root).
pub const FOLDERS: [(QSort, &str); 8] = [
    (QSort::Name, "Name"),
    (QSort::Count, "Number of songs"),
    (QSort::Path, "Path"),
    (QSort::Modified, "Date modified"),
    (QSort::Added, "Date added"),
    (QSort::Size, "Total size"),
    (QSort::Plays, "Play count"),
    (QSort::LastPlayed, "Last played"),
];

/// HTML `skey`: lower case, digit runs padded to 12 so "2" sorts before "10". (Accents are not stripped.)
pub fn skey(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 12);
    let mut digits = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push_str(&format!("{digits:0>12}"));
                digits.clear();
            }
            out.push(c);
        }
    }
    if !digits.is_empty() {
        out.push_str(&format!("{digits:0>12}"));
    }
    out
}

fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn dir(path: &str) -> String {
    Path::new(path).parent().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The order of `queue` for a sort: indices into the old queue. `stats` = path -> (plays, last played).
pub fn order(queue: &[Arc<Song>], by: QSort, desc: bool, stats: &HashMap<String, (u32, i64)>, added: &HashMap<String, i64>) -> Vec<usize> {
    // (text key, number key, title key for ties)
    let keys: Vec<(String, i64, String)> = queue
        .iter()
        .map(|s| {
            let tk = format!("{}\0{}", skey(&s.title), skey(&dir(&s.path)));
            let tagged = |x: &str| format!("{}\0{tk}", skey(if x.is_empty() { "\u{ffff}" } else { x }));
            let stat = || stats.get(&s.path).copied().unwrap_or((0, 0));
            let (text, num) = match by {
                QSort::Title => (tk.clone(), 0),
                QSort::Artist => (tagged(&s.artist), 0),
                QSort::Album => (tagged(&s.album), 0),
                QSort::Genre => (tagged(&s.genre), 0),
                QSort::Name => (format!("{}\0{}", skey(&stem(&s.path)), skey(&dir(&s.path))), 0),
                QSort::Folder | QSort::Path => (format!("{}\0{}", skey(&dir(&s.path)), skey(&stem(&s.path))), 0),
                QSort::Added => (String::new(), added.get(&s.path).copied().unwrap_or(0)),
                QSort::Count => (String::new(), 0),
                QSort::Modified => (String::new(), s.mtime),
                QSort::Size => (String::new(), s.size as i64),
                QSort::Plays => (String::new(), stat().0 as i64),
                QSort::LastPlayed => (String::new(), stat().1),
            };
            (text, num, tk)
        })
        .collect();
    let numeric = matches!(by, QSort::Modified | QSort::Added | QSort::Size | QSort::Plays | QSort::LastPlayed | QSort::Count);
    let flip = |o: Ordering| if desc { o.reverse() } else { o };
    let mut v: Vec<usize> = (0..queue.len()).collect();
    v.sort_by(|&a, &b| {
        let (x, y) = (&keys[a], &keys[b]);
        if numeric {
            flip(x.1.cmp(&y.1)).then_with(|| x.2.cmp(&y.2))
        } else {
            flip(x.0.cmp(&y.0))
        }
    });
    v
}

/// HTML `rankQ`: every word must match; ranked by field (title, file name, artist, album, genre, folder),
/// then exact / start / start of a word / anywhere. Returns queue indices, queue order within a rank.
pub fn search(queue: &[Arc<Song>], query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let Some(&w0) = terms.first() else { return (0..queue.len()).collect() };
    let whole = terms.join(" ");
    let mut hits: Vec<(usize, usize)> = vec![];
    for (i, s) in queue.iter().enumerate() {
        let f = [s.title.to_lowercase(), stem(&s.path).to_lowercase(), s.artist.to_lowercase(), s.album.to_lowercase(), s.genre.to_lowercase(), dir(&s.path).to_lowercase()];
        if !terms.iter().all(|w| f.iter().any(|x| x.contains(w))) {
            continue;
        }
        let mut rank = 24;
        for (n, x) in f.iter().enumerate() {
            if terms.iter().all(|w| x.contains(w)) {
                let sub = if *x == whole {
                    0
                } else {
                    match x.find(w0) {
                        Some(0) => 1,
                        Some(at) if x[..at].chars().next_back().is_some_and(|c| !c.is_alphanumeric()) => 2,
                        _ => 3,
                    }
                };
                rank = n * 4 + sub;
                break;
            }
        }
        hits.push((rank, i));
    }
    hits.sort();
    hits.into_iter().map(|h| h.1).collect()
}
