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
    Ogg,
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
}

impl Ref {
    fn new(kind: Kind, off: u64, len: u64) -> Ref {
        Ref { kind, off, len }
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

include!("piclen_id3.rs");
include!("piclen_flac.rs");
include!("piclen_mp4.rs");
include!("piclen_ogg.rs");
