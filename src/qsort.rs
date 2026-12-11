//! Queue sorting (HTML SORTS.songs / SKEY / songCmp) and queue search ranking (HTML rankQ).
//! The HTML has no sort for the queue; it is the user's own addition using the song sort fields.

use crate::db::Song;
use std::borrow::Cow;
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

/// Sort form of one lower-case char: accented Latin letter -> base letter, full-width digit -> ASCII digit. Same fold the A-Z strip
/// uses, so the list order and the strip letters agree (R233).
pub fn fold_char(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    match c {
        'à'..='å' | 'æ' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' | 'ß' => 's',
        'ť' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        '\u{ff10}'..='\u{ff19}' => (b'0' + (c as u32 - 0xff10) as u8) as char,
        c => c,
    }
}

/// Lower case + `fold_char`, no digit padding (group names of the Albums / Artists / Genres tabs).
pub fn lower_fold(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(fold_char).collect()
}

/// HTML `skey`: lower case, accents folded (`é` -> `e`), full-width digits as ASCII, digit runs padded to 12 so "2" sorts before "10".
pub fn skey(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 12);
    skey_into(&mut out, s);
    out
}

/// `skey` appended to `out` (one buffer for a whole sort key, no temporary strings).
fn skey_into(out: &mut String, s: &str) {
    let mut digits = String::new();
    for c in s.chars().flat_map(char::to_lowercase).map(fold_char) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                pad_digits(out, &digits);
                digits.clear();
            }
            out.push(c);
        }
    }
    if !digits.is_empty() {
        pad_digits(out, &digits);
    }
}

fn pad_digits(out: &mut String, d: &str) {
    for _ in d.len()..12 {
        out.push('0');
    }
    out.push_str(d);
}

fn stem(path: &str) -> Cow<'_, str> {
    Path::new(path).file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()
}

fn dir(path: &str) -> Cow<'_, str> {
    Path::new(path).parent().map(|s| s.to_string_lossy()).unwrap_or_default()
}

/// The order of `queue` for a sort: indices into the old queue. `stats` = path -> (plays, last played).
pub fn order(queue: &[Arc<Song>], by: QSort, desc: bool, stats: &HashMap<String, (u32, i64)>, added: &HashMap<String, i64>) -> Vec<usize> {
    let numeric = matches!(by, QSort::Modified | QSort::Added | QSort::Size | QSort::Plays | QSort::LastPlayed | QSort::Count);
    // (text key, number key, title key for ties of a number sort); a key a sort does not use stays empty (no allocation)
    let keys: Vec<(String, i64, String)> = queue
        .iter()
        .map(|s| {
            let d = dir(&s.path);
            let title_key = |t: &mut String| {
                skey_into(t, &s.title);
                t.push('\0');
                skey_into(t, &d);
            };
            // R299: the number marks an empty tag, which stays at the end in both directions
            let tagged = |x: &str| {
                let mut t = String::new();
                skey_into(&mut t, x);
                t.push('\0');
                title_key(&mut t);
                (t, i64::from(x.is_empty()))
            };
            let stat = || stats.get(&s.path).copied().unwrap_or((0, 0));
            let mut tie = String::new();
            if numeric {
                title_key(&mut tie);
            }
            let (text, num) = match by {
                QSort::Title => {
                    let mut t = String::new();
                    title_key(&mut t);
                    (t, 0)
                }
                QSort::Artist => tagged(&s.artist),
                QSort::Album => tagged(&s.album),
                QSort::Genre => tagged(&s.genre),
                QSort::Name => {
                    let mut t = String::new();
                    skey_into(&mut t, &stem(&s.path));
                    t.push('\0');
                    skey_into(&mut t, &d);
                    (t, 0)
                }
                QSort::Folder | QSort::Path => {
                    let mut t = String::new();
                    skey_into(&mut t, &d);
                    t.push('\0');
                    skey_into(&mut t, &stem(&s.path));
                    (t, 0)
                }
                QSort::Added => (String::new(), added.get(&s.path).copied().unwrap_or(0)),
                QSort::Count => (String::new(), 0),
                QSort::Modified => (String::new(), s.mtime),
                QSort::Size => (String::new(), s.size as i64),
                QSort::Plays => (String::new(), stat().0 as i64),
                QSort::LastPlayed => (String::new(), stat().1),
            };
            (text, num, tie)
        })
        .collect();
    let flip = |o: Ordering| if desc { o.reverse() } else { o };
    let mut v: Vec<usize> = (0..queue.len()).collect();
    v.sort_by(|&a, &b| {
        let (x, y) = (&keys[a], &keys[b]);
        if numeric {
            flip(x.1.cmp(&y.1)).then_with(|| x.2.cmp(&y.2))
        } else {
            // x.1 is 0 for every text sort but an empty artist / album / genre: those go last, not flipped
            x.1.cmp(&y.1).then_with(|| flip(x.0.cmp(&y.0)))
        }
    });
    v
}

/// `to_lowercase` of `s` written into `buf` (reused between songs: no allocation for ASCII or for text that has no
/// upper case, such as CJK). Same result as `str::to_lowercase`.
fn lc_into(buf: &mut String, s: &str) {
    buf.clear();
    if s.is_ascii() {
        buf.extend(s.chars().map(|c| c.to_ascii_lowercase()));
    } else if s.chars().all(|c| c.to_lowercase().eq(std::iter::once(c))) {
        buf.push_str(s);
    } else {
        buf.push_str(&s.to_lowercase());
    }
}

/// HTML `rankQ`: every word must match; ranked by field (title, file name, artist, album, genre, folder),
/// then exact / start / start of a word / anywhere. Returns queue indices, queue order within a rank.
pub fn search(queue: &[Arc<Song>], query: &str) -> Vec<usize> {
    rank_search(queue, None, query)
}

/// `search` over `songs` taken in the order `ord` (indices into `songs`); returns indices into `songs`, `ord` order
/// within a rank. No copy of the song list.
pub fn search_ord(songs: &[Arc<Song>], ord: &[usize], query: &str) -> Vec<usize> {
    rank_search(songs, Some(ord), query)
}

fn rank_search(songs: &[Arc<Song>], ord: Option<&[usize]>, query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let n = ord.map_or(songs.len(), |o| o.len());
    let Some(&w0) = terms.first() else {
        return match ord {
            Some(o) => o.to_vec(),
            None => (0..n).collect(),
        };
    };
    let whole = terms.join(" ");
    let mut f: [String; 6] = Default::default();
    let mut hits: Vec<(usize, usize)> = vec![];
    for j in 0..n {
        let s = &songs[ord.map_or(j, |o| o[j])];
        lc_into(&mut f[0], &s.title);
        lc_into(&mut f[1], &stem(&s.path));
        lc_into(&mut f[2], &s.artist);
        lc_into(&mut f[3], &s.album);
        lc_into(&mut f[4], &s.genre);
        lc_into(&mut f[5], &dir(&s.path));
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
        hits.push((rank, j));
    }
    hits.sort();
    hits.into_iter().map(|h| ord.map_or(h.1, |o| o[h.1])).collect()
}
