//! Own tag + duration reader for the library scan (replaces lofty there). std only; picture bytes are never read.
//! `read` returns None for anything it does not handle exactly (unknown format, unsynchronised ID3, odd frame flags,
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

pub fn read(path: &str) -> Option<Info> {
    let ext = path.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
    let mut r = Rd::open(path)?;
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
    fn open(path: &str) -> Option<Rd> {
        let mut f = File::open(path).ok()?;
        let size = f.metadata().ok()?.len();
        let n = (size.min(65536)) as usize;
        let head = read_at(&mut f, 0, n)?;
        Some(Rd { f, size, head, win: (0, Vec::new()) })
    }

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

fn id3_text(d: &[u8]) -> String {
    id3_values(d).into_iter().next().unwrap_or_default()
}

/// All strings of an ID3v2 text frame. ID3v2.4 stores several strings in one frame, each ended by the encoding's terminator.
fn id3_values(d: &[u8]) -> Vec<String> {
    let Some((&e, b)) = d.split_first() else { return Vec::new() };
    let s = match e {
        1 | 2 => utf16(b, e == 2),
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => b.iter().map(|&c| c as char).collect(),
    };
    s.split('\0').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Artist frame: every name, joined with "; " (the app splits artists on ";").
fn id3_artist(d: &[u8]) -> String {
    id3_values(d).join("; ")
}

/// Raw bytes of an ID3v2 text frame in encoding 0 when they are not plain ASCII (candidates for `fix_legacy`).
fn enc0_raw(d: &[u8], multi: bool) -> Option<Vec<u8>> {
    if d.first() != Some(&0) {
        return None;
    }
    let mut b: Vec<u8> = Vec::new();
    for v in d[1..].split(|&c| c == 0).filter(|v| !v.is_empty()) {
        if !b.is_empty() {
            b.extend_from_slice(b"; ");
        }
        b.extend_from_slice(v);
        if !multi {
            break;
        }
    }
    if b.is_ascii() {
        None
    } else {
        Some(b)
    }
}

/// ID3 encoding 0 means ISO-8859-1, but CJK libraries often hold GBK / Big5 / Shift-JIS / EUC-KR bytes there (and some taggers
/// write UTF-8). `legacy` holds the raw bytes of the title / artist / album / genre (1..=4) that are not plain ASCII. Valid UTF-8
/// is taken as UTF-8. The rest of the file is judged as one text (a short name alone is too ambiguous) by `chardetng`; only a
/// CJK multi-byte answer is used, anything else keeps the Latin-1 text. A field that does not decode cleanly keeps Latin-1 too.
fn fix_legacy(info: &mut Info, legacy: &[(u8, Vec<u8>)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if legacy.is_empty() {
        return out;
    }
    let mut rest: Vec<&(u8, Vec<u8>)> = Vec::new();
    for l in legacy {
        match std::str::from_utf8(&l.1) {
            Ok(t) => {
                let t = t.trim().to_string();
                note_fix(&mut out, &l.1, &t);
                set_field(info, l.0, t);
            }
            Err(_) => rest.push(l),
        }
    }
    if rest.is_empty() {
        return out;
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    for (i, l) in rest.iter().enumerate() {
        det.feed(&l.1, i + 1 == rest.len());
    }
    let enc = det.guess(None, chardetng::Utf8Detection::Deny);
    let cjk = [encoding_rs::GBK, encoding_rs::GB18030, encoding_rs::BIG5, encoding_rs::SHIFT_JIS, encoding_rs::EUC_JP, encoding_rs::EUC_KR];
    if !cjk.contains(&enc) {
        return out;
    }
    for l in rest {
        let (t, _) = enc.decode_without_bom_handling(&l.1);
        // an ID3v1 field cut at 30 bytes can end inside a character
        let t = t.trim_end_matches('\u{FFFD}').trim();
        if !t.contains('\u{FFFD}') {
            note_fix(&mut out, &l.1, t);
            set_field(info, l.0, t.to_string());
        }
    }
    out
}

/// Remembers that the raw bytes `raw` (which lofty reads as Latin-1) were repaired to `fixed`: the whole text, and each
/// "; "-separated name when both sides split the same way (lofty keeps several artists as separate items).
fn note_fix(out: &mut Vec<(String, String)>, raw: &[u8], fixed: &str) {
    let from: String = raw.iter().map(|&c| c as char).collect::<String>().trim().to_string();
    if from.is_empty() || from == fixed {
        return;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (from.split("; ").collect(), fixed.split("; ").collect());
    if a.len() == b.len() && a.len() > 1 {
        for (x, y) in a.iter().zip(b.iter()) {
            if !x.is_empty() && x != y {
                out.push((x.to_string(), y.to_string()));
            }
        }
    }
    out.push((from, fixed.to_string()));
}

/// Repairs `tagread` made to the legacy-charset text of an MP3 (ID3 encoding 0 / ID3v1 holding GBK, Shift-JIS, UTF-8 ...). Other
/// tag readers (lofty: song details, tag editor) show the same text through `fixed`, so a song has one spelling everywhere (R179).
pub fn repairs(path: &str) -> Vec<(String, String)> {
    if !path.to_lowercase().ends_with(".mp3") {
        return Vec::new();
    }
    read(path).map(|i| i.fixes).unwrap_or_default()
}

/// `text` as read by lofty, repaired when `repairs` holds a repair for exactly that text.
pub fn fixed(rep: &[(String, String)], text: &str) -> String {
    let t = text.trim();
    match rep.iter().find(|(from, _)| from == t) {
        Some((_, to)) => to.clone(),
        None => text.to_string(),
    }
}

fn set_field(info: &mut Info, which: u8, v: String) {
    match which {
        1 => info.title = v,
        2 => info.artist = v,
        3 => info.album = v,
        _ => info.genre = v,
    }
}

/// Decoded UTF-16 text with terminators kept (`\0`), for frames that hold several strings.
fn utf16(b: &[u8], be_default: bool) -> String {
    let mut be = be_default;
    let mut b = b;
    if b.len() >= 2 {
        if b[0] == 0xFF && b[1] == 0xFE {
            be = false;
            b = &b[2..];
        } else if b[0] == 0xFE && b[1] == 0xFF {
            be = true;
            b = &b[2..];
        }
    }
    let it = b.chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) });
    char::decode_utf16(it).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

fn mp3(r: &mut Rd) -> Option<Info> {
    let mut info = Info::default();
    let mut audio = 0u64;
    let has_v2 = r.head.starts_with(b"ID3");
    let mut legacy: Vec<(u8, Vec<u8>)> = Vec::new();
    if has_v2 {
        let h = r.get(0, 10)?;
        let (ver, flags) = (h[3], h[5]);
        if !(2..=4).contains(&ver) || flags & 0x80 != 0 {
            return None; // unsynchronised or unknown version: lofty
        }
        let tsize = syncsafe(&h[6..10]);
        let end = 10 + tsize;
        if end > r.size {
            return None;
        }
        audio = end + if flags & 0x10 != 0 { 10 } else { 0 };
        id3v2(r, ver, flags, end, &mut info, &mut legacy)?;
    } else if r.size >= 128 {
        // ID3v1 only when there is no ID3v2 (lofty's primary tag is the ID3v2 one)
        let t = r.get(r.size - 128, 128)?;
        if t.starts_with(b"TAG") {
            let f = |a: usize, b: usize| -> String {
                t[a..b].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect::<String>().trim().to_string()
            };
            info.title = f(3, 33);
            info.artist = f(33, 63);
            info.album = f(63, 93);
            for (w, a, b) in [(1u8, 3usize, 33usize), (2, 33, 63), (3, 63, 93)] {
                let raw: Vec<u8> = t[a..b].iter().copied().take_while(|&c| c != 0).collect();
                if !raw.is_ascii() {
                    legacy.push((w, raw));
                }
            }
            info.year = year_of(&f(93, 97));
            if t[125] == 0 && t[126] != 0 {
                info.track = t[126] as u32;
            }
            if t[127] != 255 {
                info.genre = genre_name(t[127] as usize);
            }
        }
    }
    info.fixes = fix_legacy(&mut info, &legacy);
    info.dur = mp3_dur(r, audio)?;
    Some(info)
}

fn id3v2(r: &mut Rd, ver: u8, flags: u8, end: u64, info: &mut Info, legacy: &mut Vec<(u8, Vec<u8>)>) -> Option<()> {
    let mut pos = 10u64;
    if flags & 0x40 != 0 {
        let h = r.get(10, 4)?;
        pos += if ver == 4 { syncsafe(&h) } else { be32(&h, 0)? as u64 + 4 };
    }
    let hl: u64 = if ver == 2 { 6 } else { 10 };
    let (mut tdrc, mut tyer) = (String::new(), String::new());
    for _ in 0..400 {
        if pos + hl > end {
            break;
        }
        let h = r.get(pos, hl as usize)?;
        if h[0] == 0 {
            break;
        }
        let idl = if ver == 2 { 3 } else { 4 };
        let id = &h[..idl];
        let fs = match ver {
            2 => (h[3] as u64) << 16 | (h[4] as u64) << 8 | h[5] as u64,
            3 => be32(&h, 4)? as u64,
            _ => syncsafe(&h[4..8]),
        };
        let ds = pos + hl;
        if fs == 0 || ds + fs > r.size {
            break;
        }
        let fl = if ver == 2 { 0 } else { h[9] };
        let odd = (ver == 3 && fl & 0xC0 != 0) || (ver == 4 && fl & 0x0F != 0);
        let which = match id {
            b"TIT2" | b"TT2" => 1,
            b"TPE1" | b"TP1" => 2,
            b"TALB" | b"TAL" => 3,
            b"TCON" | b"TCO" => 4,
            b"TRCK" | b"TRK" => 5,
            b"TDRC" => 6,
            b"TYER" | b"TYE" => 7,
            _ => 0,
        };
        if which != 0 {
            if odd {
                return None;
            }
            let d = r.get(ds, (fs as usize).min(2048))?;
            let txt = if which == 2 { id3_artist(&d) } else { id3_text(&d) };
            let unset = match which {
                1 => info.title.is_empty(),
                2 => info.artist.is_empty(),
                3 => info.album.is_empty(),
                4 => info.genre.is_empty(),
                _ => false,
            };
            if unset {
                if let Some(raw) = enc0_raw(&d, which == 2) {
                    legacy.push((which, raw));
                }
            }
            match which {
                1 => {
                    if info.title.is_empty() {
                        info.title = txt;
                    }
                }
                2 => {
                    if info.artist.is_empty() {
                        info.artist = txt;
                    }
                }
                3 => {
                    if info.album.is_empty() {
                        info.album = txt;
                    }
                }
                4 => {
                    if info.genre.is_empty() {
                        info.genre = txt;
                    }
                }
                5 => {
                    if info.track == 0 {
                        info.track = leading_num(&txt);
                    }
                }
                6 => {
                    if tdrc.is_empty() {
                        tdrc = year_of(&txt);
                    }
                }
                _ => {
                    if tyer.is_empty() {
                        tyer = year_of(&txt);
                    }
                }
            }
        }
        pos = ds + fs;
    }
    info.year = if tdrc.is_empty() { tyer } else { tdrc };
    Some(())
}

struct Hdr {
    ver: u8, // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
    layer: u8,
    br: u32, // kbit/s
    sr: u32,
    mono: bool,
    len: u64,
    spf: u32,
}

fn parse_hdr(b: &[u8]) -> Option<Hdr> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let v = (b[1] >> 3) & 3;
    let l = (b[1] >> 1) & 3;
    if v == 1 || l == 0 {
        return None;
    }
    let bi = (b[2] >> 4) as usize;
    let si = ((b[2] >> 2) & 3) as usize;
    if bi == 0 || bi == 15 || si == 3 {
        return None;
    }
    let pad = ((b[2] >> 1) & 1) as u64;
    let layer = 4 - l;
    const M1L1: [u32; 14] = [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448];
    const M1L2: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const M1L3: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const M2L1: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256];
    const M2L23: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let br = match (v == 3, layer) {
        (true, 1) => M1L1[bi - 1],
        (true, 2) => M1L2[bi - 1],
        (true, _) => M1L3[bi - 1],
        (false, 1) => M2L1[bi - 1],
        (false, _) => M2L23[bi - 1],
    };
    const SR1: [u32; 3] = [44100, 48000, 32000];
    let sr = SR1[si] / if v == 3 { 1 } else if v == 2 { 2 } else { 4 };
    let brb = br as u64 * 1000;
    let len = match layer {
        1 => (12 * brb / sr as u64 + pad) * 4,
        2 => 144 * brb / sr as u64 + pad,
        _ => (if v == 3 { 144 } else { 72 }) * brb / sr as u64 + pad,
    };
    let spf = match layer {
        1 => 384,
        2 => 1152,
        _ => {
            if v == 3 {
                1152
            } else {
                576
            }
        }
    };
    Some(Hdr { ver: v, layer, br, sr, mono: (b[3] >> 6) == 3, len, spf })
}

/// Duration in seconds, the way lofty computes it.
fn mp3_dur(r: &mut Rd, audio: u64) -> Option<f32> {
    if audio + 4 > r.size {
        return None;
    }
    let n = (16384u64.min(r.size - audio)) as usize;
    let buf = r.get(audio, n)?;
    // first frame: a valid header whose successor is also a valid header (or the end of the file)
    let mut found: Option<(u64, Hdr)> = None;
    let mut i = 0usize;
    while i + 4 <= buf.len() {
        if buf[i] == 0xFF {
            if let Some(h) = parse_hdr(&buf[i..i + 4]) {
                let at = audio + i as u64;
                let next = at + h.len;
                let ok = if next + 4 <= r.size {
                    let nb = r.get(next, 4)?;
                    parse_hdr(&nb).is_some_and(|n2| n2.ver == h.ver && n2.layer == h.layer && n2.sr == h.sr)
                } else {
                    true
                };
                if ok {
                    found = Some((at, h));
                    break;
                }
            }
        }
        i += 1;
    }
    let (first, h) = found?;
    let side: u64 = if h.ver == 3 {
        if h.mono {
            17
        } else {
            32
        }
    } else if h.mono {
        9
    } else {
        17
    };
    // Xing / Info (frames and bytes both present) or VBRI
    let mut vbr: Option<(bool, u32, u32)> = None; // (is Info = CBR, frames, bytes)
    let xp = first + 4 + side;
    if xp + 16 <= r.size {
        let x = r.get(xp, 16)?;
        if &x[..4] == b"Xing" || &x[..4] == b"Info" {
            if x[7] & 3 == 3 {
                vbr = Some((&x[..4] == b"Info", be32(&x, 8)?, be32(&x, 12)?));
            }
        }
    }
    let vp = first + 4 + 32;
    if vbr.is_none() && vp + 18 <= r.size {
        let x = r.get(vp, 18)?;
        if &x[..4] == b"VBRI" {
            vbr = Some((false, be32(&x, 14)?, be32(&x, 10)?));
        }
    }
    if let Some((_, frames, bytes)) = vbr {
        if frames > 0 && bytes > 0 && h.sr > 0 {
            let ms = (h.spf as u64 * 1000 * frames as u64 + h.sr as u64 / 2) / h.sr as u64;
            return Some(ms as f32 / 1000.0);
        }
    }
    // no usable VBR header: stream length / bitrate of the first frame (stream ends before a trailing ID3v1)
    let mut end = r.size;
    if end >= 128 && r.get(end - 128, 3)? == b"TAG" {
        end -= 128;
    }
    if end <= first || h.br == 0 {
        return None;
    }
    let bits = (end - first) * 8;
    let ms = (bits + h.br as u64 / 2) / h.br as u64;
    Some(ms as f32 / 1000.0)
}

// ---------------------------------------------------------------- Vorbis comments (flac, ogg)

/// Repeated artist entries (Vorbis `ARTIST`, M4A `\xa9ART`) are several artists: join with "; " (the app splits on ";"), no repeats.
fn add_artist(info: &mut Info, v: &str) {
    if v.is_empty() {
        return;
    }
    if info.artist.is_empty() {
        info.artist = v.to_string();
    } else if !info.artist.split("; ").any(|a| a == v) {
        info.artist.push_str("; ");
        info.artist.push_str(v);
    }
}

fn vorbis_field(k: &str, v: &str, info: &mut Info, date: &mut String, year: &mut String) {
    let v = v.trim();
    match k.to_ascii_uppercase().as_str() {
        "TITLE" => {
            if info.title.is_empty() {
                info.title = v.to_string();
            }
        }
        "ARTIST" => add_artist(info, v),
        "ALBUM" => {
            if info.album.is_empty() {
                info.album = v.to_string();
            }
        }
        "GENRE" => {
            if info.genre.is_empty() {
                info.genre = v.to_string();
            }
        }
        "TRACKNUMBER" => {
            if info.track == 0 {
                info.track = leading_num(v);
            }
        }
        "DATE" => {
            if date.is_empty() {
                *date = year_of(v);
            }
        }
        "YEAR" => {
            if year.is_empty() {
                *year = year_of(v);
            }
        }
        _ => {}
    }
}

fn finish_year(info: &mut Info, date: String, year: String) {
    info.year = if date.is_empty() { year } else { date };
}

// ---------------------------------------------------------------- FLAC

fn flac(r: &mut Rd) -> Option<Info> {
    if !r.head.starts_with(b"fLaC") {
        return None;
    }
    let mut info = Info::default();
    let (mut date, mut year) = (String::new(), String::new());
    let mut pos = 4u64;
    let mut got_si = false;
    for _ in 0..64 {
        let h = r.get(pos, 4)?;
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let len = (h[1] as u64) << 16 | (h[2] as u64) << 8 | h[3] as u64;
        let ds = pos + 4;
        if ds + len > r.size {
            return None;
        }
        if ty == 0 {
            if len < 18 {
                return None;
            }
            let d = r.get(ds, 18)?;
            let sr = ((d[10] as u64) << 12) | ((d[11] as u64) << 4) | ((d[12] as u64) >> 4);
            let total = (((d[13] & 0x0F) as u64) << 32) | be32(&d, 14)? as u64;
            if sr > 0 && total > 0 {
                info.dur = (total as f64 / sr as f64) as f32;
            }
            got_si = true;
        } else if ty == 4 {
            if len > 4 << 20 {
                return None;
            }
            let d = r.get(ds, len as usize)?;
            let mut p = 0usize;
            let vl = le32(&d, p)? as usize;
            p = p.checked_add(4)?.checked_add(vl)?;
            let n = le32(&d, p)?;
            p += 4;
            for _ in 0..n.min(2000) {
                let l = le32(&d, p)? as usize;
                p += 4;
                let e = p.checked_add(l)?;
                let c = d.get(p..e)?;
                p = e;
                let s = String::from_utf8_lossy(c);
                if let Some((k, v)) = s.split_once('=') {
                    vorbis_field(k, v, &mut info, &mut date, &mut year);
                }
            }
        }
        if last {
            break;
        }
        pos = ds + len;
    }
    if !got_si {
        return None;
    }
    finish_year(&mut info, date, year);
    Some(info)
}

// ---------------------------------------------------------------- MP4 / M4A

/// (total size, type, header length) of the atom at `pos`.
fn atom_hdr(r: &mut Rd, pos: u64) -> Option<(u64, [u8; 4], u64)> {
    let h = r.get(pos, 8)?;
    let s32 = be32(&h, 0)? as u64;
    let ty: [u8; 4] = h[4..8].try_into().ok()?;
    let (size, hl) = if s32 == 1 {
        let e = r.get(pos + 8, 8)?;
        (be64(&e, 0)?, 16u64)
    } else if s32 == 0 {
        (r.size.checked_sub(pos)?, 8u64)
    } else {
        (s32, 8u64)
    };
    // (a 64-bit atom size near u64::MAX must not wrap the sum)
    if size < hl || pos.checked_add(size).is_none_or(|e| e > r.size) {
        return None;
    }
    Some((size, ty, hl))
}

/// First child atom `name` between `start` and `end`: (data start, atom end).
fn find_child(r: &mut Rd, start: u64, end: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = start;
    for _ in 0..200 {
        if pos + 8 > end {
            return None;
        }
        let (size, ty, hl) = atom_hdr(r, pos)?;
        if &ty == name {
            return Some((pos + hl, pos + size));
        }
        pos += size;
    }
    None
}

fn mp4(r: &mut Rd) -> Option<Info> {
    if r.head.len() < 8 || &r.head[4..8] != b"ftyp" {
        return None;
    }
    let mut pos = 0u64;
    for _ in 0..64 {
        if pos + 8 > r.size {
            return None;
        }
        let (size, ty, hl) = atom_hdr(r, pos)?;
        if &ty == b"moov" {
            return moov(r, pos + hl, pos + size);
        }
        pos += size;
    }
    None
}

fn moov(r: &mut Rd, start: u64, end: u64) -> Option<Info> {
    let mut info = Info::default();
    let (mds, _) = find_child(r, start, end, b"mvhd")?;
    let d = r.get(mds, 32usize.min((end - mds) as usize))?;
    let (ts, dur) = if d.first() == Some(&1) { (be32(&d, 20)? as u64, be64(&d, 24)?) } else { (be32(&d, 12)? as u64, be32(&d, 16)? as u64) };
    if ts == 0 {
        return None;
    }
    info.dur = (dur as f64 / ts as f64) as f32;
    // tags: moov / udta / meta / ilst (all optional)
    if let Some((us, ue)) = find_child(r, start, end, b"udta") {
        if let Some((ms, me)) = find_child(r, us, ue, b"meta") {
            if let Some((is, ie)) = find_child(r, ms + 4, me, b"ilst") {
                ilst(r, is, ie, &mut info);
            }
        }
    }
    Some(info)
}

fn ilst(r: &mut Rd, start: u64, end: u64, info: &mut Info) {
    let mut pos = start;
    for _ in 0..200 {
        if pos + 8 > end {
            break;
        }
        let Some((size, ty, hl)) = atom_hdr(r, pos) else { break };
        let item = pos;
        pos += size;
        let want = matches!(&ty, b"\xa9nam" | b"\xa9ART" | b"\xa9alb" | b"\xa9gen" | b"\xa9day" | b"gnre" | b"trkn");
        if !want {
            continue;
        }
        let ds = item + hl;
        let Some((dsize, dty, dhl)) = atom_hdr(r, ds) else { continue };
        if &dty != b"data" || dsize < dhl + 8 {
            continue;
        }
        let plen = ((dsize - dhl - 8) as usize).min(2048);
        let Some(p) = r.get(ds + dhl + 8, plen) else { continue };
        let text = || String::from_utf8_lossy(&p).trim().to_string();
        match &ty {
            b"\xa9nam" => {
                if info.title.is_empty() {
                    info.title = text();
                }
            }
            b"\xa9ART" => add_artist(info, &text()),
            b"\xa9alb" => {
                if info.album.is_empty() {
                    info.album = text();
                }
            }
            b"\xa9gen" => {
                if info.genre.is_empty() {
                    info.genre = text();
                }
            }
            b"\xa9day" => {
                if info.year.is_empty() {
                    info.year = year_of(&text());
                }
            }
            b"gnre" => {
                if info.genre.is_empty() && p.len() >= 2 {
                    let n = u16::from_be_bytes([p[0], p[1]]) as usize;
                    if n >= 1 {
                        info.genre = genre_name(n - 1);
                    }
                }
            }
            _ => {
                // trkn: 2 bytes padding, track (2), total (2)
                if info.track == 0 && p.len() >= 4 {
                    info.track = u16::from_be_bytes([p[2], p[3]]) as u32;
                }
            }
        }
    }
}

// ---------------------------------------------------------------- Ogg (Vorbis / Opus)

/// Reads the packet data of the pages after `next` as one byte stream (picture comments can be skipped without reading).
struct Pg<'a> {
    r: &'a mut Rd,
    next: u64,
    dpos: u64,
    rem: u64,
}

impl Pg<'_> {
    fn page(&mut self) -> Option<()> {
        let h = self.r.get(self.next, 27)?;
        if &h[..4] != b"OggS" {
            return None;
        }
        let ns = h[26] as usize;
        let tbl = self.r.get(self.next + 27, ns)?;
        let dl: u64 = tbl.iter().map(|&x| x as u64).sum();
        self.dpos = self.next + 27 + ns as u64;
        self.rem = dl;
        self.next = self.dpos + dl;
        if self.next > self.r.size {
            return None;
        }
        Some(())
    }
    fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(n.min(65536));
        while out.len() < n {
            if self.rem == 0 {
                self.page()?;
                continue;
            }
            let k = ((n - out.len()) as u64).min(self.rem) as usize;
            let b = self.r.get(self.dpos, k)?;
            out.extend_from_slice(&b);
            self.dpos += k as u64;
            self.rem -= k as u64;
        }
        Some(out)
    }
    fn skip(&mut self, mut n: u64) -> Option<()> {
        while n > 0 {
            if self.rem == 0 {
                self.page()?;
                continue;
            }
            let k = n.min(self.rem);
            self.dpos += k;
            self.rem -= k;
            n -= k;
        }
        Some(())
    }
}

fn ogg(r: &mut Rd) -> Option<Info> {
    let h = r.get(0, 27)?;
    if &h[..4] != b"OggS" {
        return None;
    }
    let ns = h[26] as usize;
    let tbl = r.get(27, ns)?;
    let dl: u64 = tbl.iter().map(|&x| x as u64).sum();
    let ds = 27 + ns as u64;
    let idp = r.get(ds, dl.min(64) as usize)?;
    let (sr, pre, opus, mlen) = if idp.starts_with(b"OpusHead") && idp.len() >= 12 {
        (48000u64, u16::from_le_bytes([idp[10], idp[11]]) as u64, true, 8usize)
    } else if idp.starts_with(b"\x01vorbis") && idp.len() >= 16 {
        (le32(&idp, 12)? as u64, 0u64, false, 7usize)
    } else {
        return None;
    };
    if sr == 0 {
        return None;
    }
    let mut info = Info::default();
    let (mut date, mut year) = (String::new(), String::new());
    {
        let mut pg = Pg { r: &mut *r, next: ds + dl, dpos: 0, rem: 0 };
        let magic = pg.take(mlen)?;
        let ok = if opus { magic == b"OpusTags" } else { magic == b"\x03vorbis" };
        if !ok {
            return None;
        }
        let vl = le32(&pg.take(4)?, 0)? as u64;
        pg.skip(vl)?;
        let n = le32(&pg.take(4)?, 0)?;
        for _ in 0..n.min(2000) {
            let l = le32(&pg.take(4)?, 0)? as u64;
            // read only the start of a comment; a picture (METADATA_BLOCK_PICTURE / COVERART) or anything huge is skipped unread
            let mut c = pg.take(l.min(32) as usize)?;
            let up = c.to_ascii_uppercase();
            if l > 1 << 20 || up.starts_with(b"METADATA_BLOCK_PICTURE=") || up.starts_with(b"COVERART=") {
                pg.skip(l - c.len() as u64)?;
                continue;
            }
            let rest = pg.take((l - c.len() as u64) as usize)?;
            c.extend_from_slice(&rest);
            let s = String::from_utf8_lossy(&c);
            if let Some((k, v)) = s.split_once('=') {
                vorbis_field(k, v, &mut info, &mut date, &mut year);
            }
        }
    }
    finish_year(&mut info, date, year);
    // duration: granule position of the last page
    let n = (65536u64.min(r.size)) as usize;
    let tail = r.get(r.size - n as u64, n)?;
    if tail.len() < 27 {
        return None;
    }
    let mut gran: Option<u64> = None;
    for i in (0..=tail.len() - 27).rev() {
        if &tail[i..i + 4] == b"OggS" {
            let g = u64::from_le_bytes(tail[i + 6..i + 14].try_into().ok()?);
            if g != u64::MAX {
                gran = Some(g);
                break;
            }
        }
    }
    let g = gran?;
    let secs = if opus { g.saturating_sub(pre) as f64 / 48000.0 } else { g as f64 / sr as f64 };
    info.dur = secs as f32;
    Some(info)
}
