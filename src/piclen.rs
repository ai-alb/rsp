//! (from thumbpack, trimmed to the picture length; no text decoding) Port of the player's `fastTags` / `loadArt` (v113). Only the album text and the picture
//! reference are kept, because only those go into the thumbnail key.
//! Keep the quirks: `Ref::len` must be the same number the player records.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

pub const GENRES: [&str; 126] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "AlternRock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychadelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
    "Folk",
    "Folk-Rock",
    "National Folk",
    "Swing",
    "Fast Fusion",
    "Bebob",
    "Latin",
    "Revival",
    "Celtic",
    "Bluegrass",
    "Avantgarde",
    "Gothic Rock",
    "Progressive Rock",
    "Psychedelic Rock",
    "Symphonic Rock",
    "Slow Rock",
    "Big Band",
    "Chorus",
    "Easy Listening",
    "Acoustic",
    "Humour",
    "Speech",
    "Chanson",
    "Opera",
    "Chamber Music",
    "Sonata",
    "Symphony",
    "Booty Bass",
    "Primus",
    "Porn Groove",
    "Satire",
    "Slow Jam",
    "Club",
    "Tango",
    "Samba",
    "Folklore",
    "Ballad",
    "Power Ballad",
    "Rhythmic Soul",
    "Freestyle",
    "Duet",
    "Punk Rock",
    "Drum Solo",
    "A capella",
    "Euro-House",
    "Dance Hall",
];


const HEAD: usize = 65536;

pub enum Kind {
    Raw,
    Pic2,
    Apic,
    Flac,
    #[allow(dead_code)]
    Ogg(Vec<Chunk>),
}

/// A piece of the Ogg comment packet: packet offset, file offset, length.
#[derive(Clone, Copy)]
pub struct Chunk {
    lo: u64,
    fo: u64,
    n: u64,
}

pub struct Ref {
    pub kind: Kind,
    pub off: u64,
    pub len: u64,
    /// only MP4 `covr` records one
    #[allow(dead_code)]
    pub mime: Option<&'static str>,
}

impl Ref {
    fn new(kind: Kind, off: u64, len: u64) -> Ref {
        Ref { kind, off, len, mime: None }
    }
}

#[derive(Default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub pic: Option<Ref>,
}

#[allow(dead_code)]
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// Port of the player's `normGenre`: "(13)", "(13)Pop", "13", "Pop;Rock" become readable names joined with "; ".
#[allow(dead_code)]
fn norm_genre(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in s.split(|c| c == '\0' || c == ';') {
        let p = js_trim(p);
        if p.is_empty() {
            continue;
        }
        let num = |d: &str| -> Option<usize> {
            if (1..=3).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()) { d.parse().ok() } else { None }
        };
        let name = |n: usize| GENRES.get(n).copied();
        if let Some(rest) = p.strip_prefix('(') {
            if let Some((d, after)) = rest.split_once(')') {
                if let Some(n) = num(d) {
                    let after = js_trim(after);
                    if !after.is_empty() && !after.starts_with('(') {
                        out.push(after.to_string());
                    } else {
                        out.push(name(n).map_or(after, |g| g).to_string());
                    }
                    continue;
                }
            }
        }
        if let Some(n) = num(p) {
            out.push(name(n).unwrap_or(p).to_string());
        } else {
            out.push(p.to_string());
        }
    }
    out.join("; ")
}

/// Why a file has no usable tags.
pub enum Fail {
    /// The player uses its slow reader here (unsynchronised or unknown ID3 version): no cover key.
    Slow,
    /// Unreadable or damaged.
    Bad,
}

impl From<io::Error> for Fail {
    fn from(_: io::Error) -> Fail {
        Fail::Bad
    }
}

fn read_at(f: &mut File, pos: u64, len: u64) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(pos))?;
    let mut v = Vec::new();
    f.by_ref().take(len).read_to_end(&mut v)?;
    Ok(v)
}

/// First 64 KB in memory, plus a 32 KB read-ahead window for what lies beyond.
struct Reader {
    f: File,
    size: u64,
    head: Vec<u8>,
    win: Option<(u64, Vec<u8>)>,
}

impl Reader {
    fn get(&mut self, pos: u64, len: u64, exact: bool) -> io::Result<Vec<u8>> {
        let end = pos.saturating_add(len);
        if end <= self.head.len() as u64 {
            return Ok(self.head[pos as usize..end as usize].to_vec());
        }
        if let Some((off, b)) = &self.win {
            let wend = off + b.len() as u64;
            if pos >= *off && (end <= wend || wend >= self.size) {
                let a = ((pos - off) as usize).min(b.len());
                let z = ((end - off) as usize).min(b.len());
                return Ok(b[a..z].to_vec());
            }
        }
        let mut b = read_at(&mut self.f, pos, if exact { len } else { len.max(32768) })?;
        if !exact {
            self.win = Some((pos, b.clone()));
        }
        b.truncate(len.min(usize::MAX as u64) as usize);
        Ok(b)
    }
}

fn be32(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(p..p.checked_add(4)?)?.try_into().ok()?))
}
fn le32(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p.checked_add(4)?)?.try_into().ok()?))
}
fn syncsafe(b: &[u8]) -> u64 {
    b.iter().fold(0, |a, &x| (a << 7) | (x & 127) as u64)
}
/// JavaScript's String.trim.
fn trim(s: &str) -> String {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}').to_string()
}
fn utf8(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}
fn latin(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}
fn first(slot: &mut String, v: impl FnOnce() -> io::Result<String>) -> io::Result<()> {
    if slot.is_empty() {
        *slot = v()?;
    }
    Ok(())
}

fn decode_text(d: &[u8]) -> String {
    // only the structure matters here (the picture length), so UTF-16 text is not decoded
    let Some((&e, b)) = d.split_first() else { return String::new() };
    let s = if e == 3 { utf8(b) } else { latin(b) };
    trim(s.split('\0').next().unwrap_or(""))
}

fn id3(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let h = r.get(0, 14, false)?;
    if h.len() < 14 {
        return Err(Fail::Bad);
    }
    let (ver, flags) = (h[3], h[5]);
    if !(2..=4).contains(&ver) || flags & 0x80 != 0 {
        return Err(Fail::Slow);
    }
    let mut pos = 10u64;
    let end = (10 + syncsafe(&h[6..10])).min(r.size);
    if flags & 0x40 != 0 {
        pos += if ver == 4 { syncsafe(&h[10..14]) } else { be32(&h, 10).ok_or(Fail::Bad)? as u64 + 4 };
    }
    let hl = if ver == 2 { 6 } else { 10 };
    for _ in 0..300 {
        if pos + hl > end {
            break;
        }
        let h = r.get(pos, hl, false)?;
        if (h.len() as u64) < hl || h[0] == 0 {
            break;
        }
        let idl = if ver == 2 { 3 } else { 4 };
        let id: Vec<u8> = h[..idl].iter().copied().filter(|&c| c != 0).collect();
        let fs = match ver {
            2 => (h[3] as u64) << 16 | (h[4] as u64) << 8 | h[5] as u64,
            3 => be32(&h, 4).ok_or(Fail::Bad)? as u64,
            _ => syncsafe(&h[4..8]),
        };
        let ds = pos + hl;
        let fl = if ver == 2 { 0 } else { h[9] };
        let odd = (ver == 3 && fl & 0xC0 != 0) || (ver == 4 && fl & 0x0F != 0);
        if fs == 0 || ds + fs > r.size {
            break;
        }
        let slot = match id.as_slice() {
            b"TIT2" | b"TT2" => Some(&mut res.title),
            b"TPE1" | b"TP1" => Some(&mut res.artist),
            b"TALB" | b"TAL" => Some(&mut res.album),
            b"TCON" | b"TCO" => Some(&mut res.genre),
            other => {
                if (other == b"APIC" || other == b"PIC") && !odd && res.pic.is_none() && fs > 16 {
                    res.pic = Some(Ref::new(if ver == 2 { Kind::Pic2 } else { Kind::Apic }, ds, fs));
                }
                None
            }
        };
        if let (Some(slot), false) = (slot, odd) {
            first(slot, || Ok(decode_text(&r.get(ds, fs.min(2048), false)?)))?;
        }
        pos = ds + fs;
    }
    Ok(())
}

fn flac(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut pos = 4u64;
    for _ in 0..64 {
        let h = r.get(pos, 4, false)?;
        if h.len() < 4 {
            break;
        }
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7f;
        let len = (h[1] as u64) << 16 | (h[2] as u64) << 8 | h[3] as u64;
        let ds = pos + 4;
        if kind == 4 && len < (1 << 20) {
            let d = r.get(ds, len, false)?;
            let mut p = 4 + le32(&d, 0).ok_or(Fail::Bad)? as usize;
            let cnt = le32(&d, p).ok_or(Fail::Bad)?;
            p += 4;
            for _ in 0..cnt {
                if p + 4 > d.len() {
                    break;
                }
                let l = le32(&d, p).ok_or(Fail::Bad)? as usize;
                p += 4;
                let kv = utf8(&d[p.min(d.len())..p.saturating_add(l).min(d.len())]);
                p = p.saturating_add(l);
                let Some((k, v)) = kv.split_once('=') else { continue };
                let slot = match k.to_uppercase().as_str() {
                    "TITLE" => &mut res.title,
                    "ARTIST" => &mut res.artist,
                    "ALBUM" => &mut res.album,
                    "GENRE" => &mut res.genre,
                    _ => continue,
                };
                first(slot, || Ok(trim(v)))?;
            }
        } else if kind == 6 && res.pic.is_none() {
            res.pic = Some(Ref::new(Kind::Flac, ds, len));
        }
        pos = ds + len;
        if last {
            break;
        }
    }
    Ok(())
}

struct Atom {
    kind: [u8; 4],
    sz: u64,
    hl: u64,
    pos: u64,
}

fn atom(r: &mut Reader, p: u64) -> io::Result<Option<Atom>> {
    let h = r.get(p, 16, false)?;
    if h.len() < 8 {
        return Ok(None);
    }
    let mut sz = be32(&h, 0).unwrap_or(0) as u64;
    let mut hl = 8;
    if sz == 1 && h.len() >= 16 {
        sz = u64::from_be_bytes(h[8..16].try_into().unwrap());
        hl = 16;
    } else if sz == 0 {
        sz = r.size.saturating_sub(p);
    }
    // an absurd size would overflow the position arithmetic
    sz = sz.min(1 << 50);
    Ok(Some(Atom { kind: [h[4], h[5], h[6], h[7]], sz, hl, pos: p }))
}

fn find(r: &mut Reader, par: &Atom, skip: u64, kind: &[u8; 4]) -> io::Result<Option<Atom>> {
    let mut p = par.pos + par.hl + skip;
    let end = par.pos + par.sz;
    for _ in 0..400 {
        if p + 8 > end {
            break;
        }
        let Some(c) = atom(r, p)? else { return Ok(None) };
        if c.sz < 8 {
            return Ok(None);
        }
        if &c.kind == kind {
            return Ok(Some(c));
        }
        p += c.sz;
    }
    Ok(None)
}

fn mp4(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut moov = None;
    let mut pos = 0u64;
    for _ in 0..64 {
        if pos + 8 > r.size {
            break;
        }
        let Some(c) = atom(r, pos)? else { break };
        if c.sz < 8 {
            break;
        }
        if &c.kind == b"moov" {
            moov = Some(c);
            break;
        }
        pos += c.sz;
    }
    let Some(moov) = moov else { return Ok(()) };
    let Some(udta) = find(r, &moov, 0, b"udta")? else { return Ok(()) };
    let Some(meta) = find(r, &udta, 0, b"meta")? else { return Ok(()) };
    let Some(ilst) = find(r, &meta, 4, b"ilst")? else { return Ok(()) };
    let mut p = ilst.pos + ilst.hl;
    let end = ilst.pos + ilst.sz;
    for _ in 0..200 {
        if p + 8 > end {
            break;
        }
        let Some(it) = atom(r, p)? else { break };
        if it.sz < 8 {
            break;
        }
        if matches!(&it.kind, b"\xa9nam" | b"\xa9ART" | b"\xa9alb" | b"\xa9gen" | b"gnre" | b"covr") {
            if let Some(d) = atom(r, it.pos + it.hl)? {
                if &d.kind == b"data" && d.sz > 16 {
                    let (off, len) = (d.pos + 16, d.sz - 16);
                    match &it.kind {
                        b"covr" => {
                            if res.pic.is_none() {
                                // the player reads the 24-bit flags at data+9..12: 14 = PNG
                                let h = r.get(d.pos, 16, false)?;
                                let flags = (*h.get(9).unwrap_or(&0) as u32) << 16
                                    | (*h.get(10).unwrap_or(&0) as u32) << 8
                                    | *h.get(11).unwrap_or(&0) as u32;
                                let mime = if flags == 14 { "image/png" } else { "image/jpeg" };
                                res.pic = Some(Ref { kind: Kind::Raw, off, len, mime: Some(mime) });
                            }
                        }
                        b"gnre" => {
                            if res.genre.is_empty() && len >= 2 {
                                let b = r.get(off, 2, false)?;
                                if b.len() >= 2 {
                                    let n = ((b[0] as i64) << 8 | b[1] as i64) - 1;
                                    if n >= 0 {
                                        res.genre = GENRES.get(n as usize).copied().unwrap_or("").to_string();
                                    }
                                }
                            }
                        }
                        _ => {
                            let slot = match &it.kind {
                                b"\xa9nam" => &mut res.title,
                                b"\xa9ART" => &mut res.artist,
                                b"\xa9gen" => &mut res.genre,
                                _ => &mut res.album,
                            };
                            first(slot, || Ok(trim(&utf8(&r.get(off, len.min(2048), false)?))))?;
                        }
                    }
                }
            }
        }
        p += it.sz;
    }
    Ok(())
}

/// Bytes `off..off+len` of the Ogg comment packet.
fn ogg_read(
    chunks: &[Chunk],
    off: u64,
    len: u64,
    mut get: impl FnMut(u64, u64) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    for c in chunks {
        if c.lo + c.n <= off {
            continue;
        }
        if c.lo >= off + len {
            break;
        }
        let a = c.fo + off.max(c.lo) - c.lo;
        let b = c.fo + (off + len).min(c.lo + c.n) - c.lo;
        out.extend(get(a, b - a)?);
    }
    Ok(out)
}

fn ogg(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut chunks: Vec<Chunk> = Vec::new();
    let (mut pos, mut pk, mut lo) = (0u64, 0u32, 0u64);
    for _ in 0..600 {
        if pk >= 2 || pos + 27 > r.size {
            break;
        }
        let h = r.get(pos, 27 + 255, true)?;
        if h.len() < 27 || &h[..4] != b"OggS" {
            return Ok(());
        }
        let ns = h[26] as usize;
        let mut fo = pos + 27 + ns as u64;
        for s in 0..ns {
            let l = *h.get(27 + s).ok_or(Fail::Bad)? as u64;
            if pk == 1 && l != 0 {
                match chunks.last_mut() {
                    Some(c) if c.fo + c.n == fo => c.n += l,
                    _ => chunks.push(Chunk { lo, fo, n: l }),
                }
                lo += l;
            }
            fo += l;
            if l < 255 {
                pk += 1;
            }
        }
        pos = fo;
    }
    if pk < 2 || lo == 0 {
        return Ok(());
    }
    let rd = |r: &mut Reader, o: u64, l: u64| ogg_read(&chunks, o, l, |a, n| r.get(a, n, false));
    let u32at = |r: &mut Reader, o: u64| -> Result<u64, Fail> { Ok(le32(&rd(r, o, 4)?, 0).ok_or(Fail::Bad)? as u64) };
    let hd = rd(r, 0, 8)?;
    let mut p = if hd == b"OpusTags" {
        8
    } else if hd.len() >= 7 && hd[0] == 3 && &hd[1..7] == b"vorbis" {
        7
    } else {
        return Ok(());
    };
    p += 4 + u32at(r, p)?;
    let cnt = u32at(r, p)?;
    p += 4;
    let mut pic = None;
    for _ in 0..cnt.min(200) {
        if p + 4 > lo {
            break;
        }
        let l = u32at(r, p)?;
        p += 4;
        if p + l > lo {
            break;
        }
        let raw = rd(r, p, l.min(64))?;
        // the `=` is looked up in the bytes: in the lossy text an invalid byte before it grows to 3 bytes and shifts the offset
        if let Some(q) = raw.iter().position(|&b| b == b'=').filter(|&q| q > 0) {
            let skip = q as u64 + 1;
            let key = utf8(&raw[..q]).to_uppercase();
            if key == "METADATA_BLOCK_PICTURE" {
                if pic.is_none() {
                    pic = Some((p + skip, l.saturating_sub(skip)));
                }
            } else {
                let slot = match key.as_str() {
                    "TITLE" => Some(&mut res.title),
                    "ARTIST" => Some(&mut res.artist),
                    "ALBUM" => Some(&mut res.album),
                    "GENRE" => Some(&mut res.genre),
                    _ => None,
                };
                if let Some(slot) = slot {
                    first(slot, || Ok(trim(&utf8(&rd(r, p + skip, l.saturating_sub(skip).min(2048))?))))?;
                }
            }
        }
        p += l;
    }
    res.pic = pic.map(|(off, len)| Ref::new(Kind::Ogg(chunks.clone()), off, len));
    Ok(())
}

pub fn read_tags(path: &Path) -> Result<Tags, Fail> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let head = read_at(&mut f, 0, HEAD as u64)?;
    let mut r = Reader { f, size, head, win: None };
    let mut res = Tags::default();
    let magic = r.get(0, 8, false)?;
    if magic.starts_with(b"ID3") {
        id3(&mut r, &mut res)?;
    } else if magic.starts_with(b"fLaC") {
        flac(&mut r, &mut res)?;
    } else if magic.get(4..8) == Some(b"ftyp".as_slice()) {
        mp4(&mut r, &mut res)?;
    } else if magic.starts_with(b"OggS") {
        ogg(&mut r, &mut res)?;
    }
    // ID3v1, in the last 128 bytes
    if res.title.is_empty() && res.artist.is_empty() && res.album.is_empty() && size >= 128 {
        let t = r.get(size - 128, 128, true)?;
        if t.len() == 128 && t.starts_with(b"TAG") {
            let f = |a: usize, b: usize| trim(latin(&t[a..b]).split('\0').next().unwrap_or(""));
            res.title = f(3, 33);
            res.artist = f(33, 63);
            res.album = f(63, 93);
            if res.genre.is_empty() && t[127] != 255 {
                res.genre = GENRES.get(t[127] as usize).copied().unwrap_or("").to_string();
            }
        }
    }
    Ok(res)
}

/// Length of the embedded picture as the HTML player records it (`artRef.len`): 0 = the file has no embedded
/// picture, -1 = unknown (unsynchronised / unknown ID3 version, damaged file).
#[allow(dead_code)]
pub fn pic_len(path: &str) -> i64 {
    match read_tags(Path::new(path)) {
        Ok(t) => t.pic.map_or(0, |r| r.len as i64),
        Err(_) => -1,
    }
}
