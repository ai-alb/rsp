//! Own tag + duration reader for the library scan (replaces lofty there). std only; picture bytes are never read.
//! `read` / `read_from` return None for anything it does not handle exactly (unknown format, unsynchronised ID3, odd frame flags,
//! damaged file); the caller then uses lofty. Handled: mp3 (ID3v2 / ID3v1), flac, m4a/mp4, ogg/oga/opus.
//! Semantics follow what scan.rs took from lofty: first value of a field, trimmed; year = first 4 digits of the date;
//! duration like lofty (Xing/Info/VBRI frame count, else stream length / first-frame bitrate).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Default, Debug, Clone)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub track: u32,
    pub year: String,
    pub dur: f32,
    /// Legacy-charset repairs made by `fix_legacy`: (text as lofty reads it, repaired text). See `repairs`.
    pub fixes: Vec<(String, String)>,
}

/// Opens and reads `path` (Song details / tag editor repairs). The scan uses `read_from` on its already open file.
pub fn read(path: &str) -> Option<Info> {
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let head = read_at(&mut f, 0, size.min(65536) as usize)?;
    read_from(path, f, size, head)
}

/// Reads a file the caller already opened (the scan opens each file once, R3): `head` = the first 64 KB
/// (or the whole file if smaller), `size` = file length. A short head (read error) gives None.
pub fn read_from(path: &str, f: File, size: u64, head: Vec<u8>) -> Option<Info> {
    if head.len() as u64 != size.min(65536) {
        return None;
    }
    read_rd(path, Rd { f, size, head, win: (0, Vec::new()) })
}

fn read_rd(path: &str, mut r: Rd) -> Option<Info> {
    let ext = path.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp3" => mp3(&mut r),
        "flac" => flac(&mut r),
        "m4a" => mp4(&mut r),
        "ogg" | "oga" | "opus" => ogg(&mut r),
        _ => None,
    }
}

// ---------------------------------------------------------------- reading helpers

fn read_at(f: &mut File, pos: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(pos)).ok()?;
    let mut v = Vec::with_capacity(len);
    f.by_ref().take(len as u64).read_to_end(&mut v).ok()?;
    if v.len() == len {
        Some(v)
    } else {
        None
    }
}

/// First 64 KB in memory, plus a 32 KB read-ahead window for small reads beyond it.
struct Rd {
    f: File,
    size: u64,
    head: Vec<u8>,
    win: (u64, Vec<u8>),
}

impl Rd {
    /// Exactly `len` bytes at `pos`; None if that lies outside the file.
    fn get(&mut self, pos: u64, len: usize) -> Option<Vec<u8>> {
        let end = pos.checked_add(len as u64)?;
        if end > self.size {
            return None;
        }
        if end <= self.head.len() as u64 {
            return Some(self.head[pos as usize..end as usize].to_vec());
        }
        let wend = self.win.0 + self.win.1.len() as u64;
        if !self.win.1.is_empty() && pos >= self.win.0 && end <= wend {
            let a = (pos - self.win.0) as usize;
            return Some(self.win.1[a..a + len].to_vec());
        }
        if len <= 8192 {
            let want = 32768u64.min(self.size - pos) as usize;
            let b = read_at(&mut self.f, pos, want)?;
            let out = b[..len].to_vec();
            self.win = (pos, b);
            Some(out)
        } else {
            read_at(&mut self.f, pos, len)
        }
    }
}

fn be32(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(p..p.checked_add(4)?)?.try_into().ok()?))
}
fn le32(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p.checked_add(4)?)?.try_into().ok()?))
}
fn be64(b: &[u8], p: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(p..p.checked_add(8)?)?.try_into().ok()?))
}
fn syncsafe(b: &[u8]) -> u64 {
    b.iter().fold(0, |a, &x| (a << 7) | (x & 127) as u64)
}

pub fn year_of(v: &str) -> String {
    let d: String = v.trim().chars().take(4).collect();
    if d.len() == 4 && d.chars().all(|c| c.is_ascii_digit()) && d != "0000" {
        d
    } else {
        String::new()
    }
}

fn leading_num(s: &str) -> u32 {
    let d: String = s.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    d.parse().unwrap_or(0)
}

fn genre_name(n: usize) -> String {
    crate::piclen::GENRES.get(n).map(|g| g.to_string()).unwrap_or_default()
}

// ---------------------------------------------------------------- MP3

include!("tagread_mp3.rs");
include!("tagread_flac.rs");
include!("tagread_mp4.rs");
include!("tagread_ogg.rs");
