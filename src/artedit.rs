// Album art editor, slice 1 (no UI): prepare a picture (cap 1200 px) and embed it as the front cover in the tags of a song.
// Everything here blocks: call it from a thread.
// Safety: the original is never opened for writing. The tags are written into a temporary copy next to it, the copy is read back and
// checked (cover bytes, audio properties, other tag items), and only then does it replace the original. A failed write leaves the original
// untouched and no temp file behind. No backup is kept (user decision).
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use std::path::{Path, PathBuf};

/// Longest side of a saved cover (like the image viewer).
pub const MAX_SIDE: u32 = 1200;
/// Larger source files are refused (a web server sending something huge).
pub const MAX_SOURCE: usize = 40 * 1024 * 1024;
const JPEG_Q: u8 = 90;

/// A cover ready to embed.
pub struct Prepared {
    pub bytes: Vec<u8>,
    pub mime: MimeType,
}

/// Decodes `src` (jpeg / png / webp), caps the longest side at `MAX_SIDE` and returns JPEG bytes. A JPEG that is already small enough is
/// kept byte for byte (no second compression). Transparent pixels are flattened onto white.
pub fn prepare(src: &[u8]) -> Result<Prepared, String> {
    if src.len() > MAX_SOURCE {
        return Err("the picture is too large (over 40 MB)".into());
    }
    let mut img = crate::art::decode_limited(src).map_err(|e| format!("not a picture the player can read ({e})"))?;
    // phone photos carry the turn in EXIF; the re-encoded copy has no EXIF, so turn the pixels now (R185)
    let turn = crate::art::orientation_of(src);
    let turned = turn != image::metadata::Orientation::NoTransforms;
    if turned {
        img.apply_orientation(turn);
    }
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("the picture is empty".into());
    }
    if !turned && src.starts_with(&[0xFF, 0xD8, 0xFF]) && w.max(h) <= MAX_SIDE {
        return Ok(Prepared { bytes: src.to_vec(), mime: MimeType::Jpeg });
    }
    let img = if w.max(h) > MAX_SIDE {
        let s = MAX_SIDE as f32 / w.max(h) as f32;
        let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
        img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in rgba.pixels() {
        let a = p.0[3] as u32;
        for c in 0..3 {
            rgb.push(((p.0[c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, JPEG_Q)
        .encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("could not encode the picture ({e})"))?;
    Ok(Prepared { bytes: out, mime: MimeType::Jpeg })
}

/// Error text with every nested cause (lofty keeps the real reason in `source()`, its own text only names the format).
pub(crate) fn chain<E: std::error::Error + 'static>(e: &E) -> String {
    let mut s = e.to_string();
    let mut cur = std::error::Error::source(e);
    while let Some(c) = cur {
        s.push_str(": ");
        s.push_str(&c.to_string());
        cur = c.source();
    }
    s
}

fn parse_opts() -> ParseOptions {
    ParseOptions::new().read_cover_art(true).parsing_mode(ParsingMode::Relaxed)
}

/// Some files carry a comment (or lyrics) frame whose language is not 3 letters, for example three zero bytes. lofty refuses to write such a
/// frame back (`invalid frame language found`). The language of a bad item becomes `XXX` (unknown); good ones are not touched.
pub(crate) fn fix_languages(tag: &mut Tag) {
    let bad = |l: &[u8; 3]| l.iter().any(|c| !c.is_ascii_alphabetic());
    if !tag.items().any(|i| bad(i.lang())) {
        return;
    }
    let items: Vec<TagItem> = tag.items().cloned().collect();
    tag.retain(|_| false);
    for mut it in items {
        if bad(it.lang()) {
            it.set_lang(*b"XXX");
        }
        tag.push_unchecked(it);
    }
}

/// lofty 0.25 drops URL items (`Locator` values such as `AudioSourceUrl`, frame WOAS) when it saves a generic `Tag`: its save path only accepts
/// text values. Reading them back gives the same items again, so the value is turned into a text item before the write.
pub(crate) fn locators_to_text(tag: &mut Tag) {
    if !tag.items().any(|i| matches!(i.value(), ItemValue::Locator(_))) {
        return;
    }
    let items: Vec<TagItem> = tag.items().cloned().collect();
    tag.retain(|_| false);
    for it in items {
        if let ItemValue::Locator(url) = it.value() {
            let mut t = TagItem::new(it.key(), ItemValue::Text(url.clone()));
            t.set_lang(*it.lang());
            t.set_description(it.description().to_string());
            tag.push_unchecked(t);
        } else {
            tag.push_unchecked(it);
        }
    }
}

/// An ID3v2 tag keeps one frame per text key (TSRC, TKEY, TBPM ...). lofty writes one item per key and drops the others, so a file with two
/// items of the same key (two ISRC frames, say) lost one on every save and the check refused it (`lost: ["Isrc"]`). Equal duplicates are
/// merged into one here. Different values cannot be kept, so the save stops with a clear error and the song stays as it is.
pub(crate) fn merge_duplicates(tag: &mut Tag) -> Result<(), String> {
    if tag.tag_type() != TagType::Id3v2 {
        return Ok(());
    }
    // keys lofty already joins into one multi-value frame, and the ones that carry a description / language
    let skip = |k: &ItemKey| {
        matches!(
            k,
            ItemKey::TrackArtist | ItemKey::AlbumArtist | ItemKey::TrackTitle | ItemKey::AlbumTitle | ItemKey::SetSubtitle | ItemKey::TrackSubtitle
                | ItemKey::OriginalAlbumTitle | ItemKey::OriginalArtist | ItemKey::OriginalLyricist | ItemKey::ContentGroup
                | ItemKey::AppleId3v2ContentGroup | ItemKey::Genre | ItemKey::Mood | ItemKey::Composer | ItemKey::Conductor | ItemKey::Writer
                | ItemKey::Lyricist | ItemKey::InternetRadioStationName | ItemKey::InternetRadioStationOwner | ItemKey::Remixer
                | ItemKey::Movement | ItemKey::MovementNumber | ItemKey::MovementTotal | ItemKey::FileOwner | ItemKey::CopyrightMessage
                | ItemKey::Language | ItemKey::Publisher | ItemKey::TrackArtists | ItemKey::AlbumArtists | ItemKey::Director
                | ItemKey::AcoustId | ItemKey::AcoustIdFingerprint | ItemKey::CatalogNumber | ItemKey::MusicBrainzArtistId
                | ItemKey::MusicBrainzReleaseArtistId | ItemKey::MusicBrainzWorkId | ItemKey::MusicBrainzReleaseType
                | ItemKey::MusicBrainzTrackId | ItemKey::MusicBrainzReleaseId | ItemKey::MusicBrainzReleaseGroupId | ItemKey::ReleaseCountry
                | ItemKey::Barcode | ItemKey::Color | ItemKey::Work | ItemKey::Comment | ItemKey::UnsyncLyrics | ItemKey::TrackNumber
                | ItemKey::TrackTotal | ItemKey::DiscNumber | ItemKey::DiscTotal | ItemKey::Popularimeter
        )
    };
    let is_text_frame = |k: &ItemKey| k.map_key(TagType::Id3v2).is_some_and(|m| m.len() == 4 && (m.starts_with('T') || m.starts_with('W')));
    let items: Vec<TagItem> = tag.items().cloned().collect();
    let mut keep: Vec<TagItem> = Vec::with_capacity(items.len());
    let mut changed = false;
    for it in items {
        let k = it.key();
        if skip(&k) || !is_text_frame(&k) || !matches!(it.value(), ItemValue::Text(_) | ItemValue::Locator(_)) {
            keep.push(it);
            continue;
        }
        match keep.iter().find(|x| x.key() == k && !skip(&x.key())) {
            Some(first) if first.value() == it.value() => changed = true,
            Some(first) => {
                let text = |v: &ItemValue| match v {
                    ItemValue::Text(t) | ItemValue::Locator(t) => t.clone(),
                    ItemValue::Binary(_) => String::new(),
                };
                return Err(format!(
                    "the file has two different values for {k:?} ({:?} and {:?}) and the tag can keep only one; fix it in the tag editor first. The song was not changed",
                    text(first.value()),
                    text(it.value())
                ));
            }
            None => keep.push(it),
        }
    }
    if changed {
        tag.retain(|_| false);
        for it in keep {
            tag.push_unchecked(it);
        }
    }
    Ok(())
}

pub(crate) fn open(path: &Path) -> Result<lofty::file::TaggedFile, String> {
    Probe::open(path)
        .map_err(|e| format!("cannot open the file ({e})"))?
        .options(parse_opts())
        .read()
        .map_err(|e| format!("cannot read the tags ({})", chain(&e)))
}

/// Reads the temporary copy (`<song>.rsmus-tmp`) as the same format as the song. lofty picks the format from the file extension, and
/// `.rsmus-tmp` is unknown to it (`no format could be determined`), so the format of the original path is set by hand.
pub(crate) fn open_like(tmp: &Path, original: &Path) -> Result<lofty::file::TaggedFile, String> {
    let f = std::fs::File::open(tmp).map_err(|e| format!("cannot open the file ({e})"))?;
    let mut probe = Probe::new(std::io::BufReader::new(f)).options(parse_opts());
    if let Some(ft) = FileType::from_path(original) {
        probe = probe.set_file_type(ft);
    } else {
        probe = probe.guess_file_type().map_err(|e| format!("cannot read the tags ({e})"))?;
    }
    probe.read().map_err(|e| format!("cannot read the tags ({})", chain(&e)))
}

pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".rsmus-tmp");
    path.with_file_name(name)
}

/// What the check compares before and after.
#[derive(PartialEq, Debug)]
struct Fingerprint {
    ms: u128,
    rate: Option<u32>,
    ch: Option<u8>,
    items: usize,
    keys: Vec<String>, // keys of the counted items, sorted: only to name what changed in the error text
}

/// An item that holds something. Empty text items count for nothing: lofty does not write them, so they would vanish on every save.
pub(crate) fn has_value(i: &TagItem) -> bool {
    match i.value() {
        ItemValue::Text(t) | ItemValue::Locator(t) => !t.trim().is_empty(),
        ItemValue::Binary(b) => !b.is_empty(),
    }
}

/// Items in `before` that are not in `after` (lost or merged) and the other way round, as key names.
fn key_diff(before: &[String], after: &[String]) -> (Vec<String>, Vec<String>) {
    let mut rest = after.to_vec();
    let mut lost = Vec::new();
    for k in before {
        match rest.iter().position(|x| x == k) {
            Some(i) => {
                rest.remove(i);
            }
            None => lost.push(k.clone()),
        }
    }
    (lost, rest)
}

fn fingerprint(tf: &lofty::file::TaggedFile) -> Fingerprint {
    let p = tf.properties();
    let mut keys: Vec<String> = tf.primary_tag().map(|t| t.items().filter(|i| has_value(i)).map(|i| format!("{:?}", i.key())).collect()).unwrap_or_default();
    keys.sort();
    Fingerprint { ms: p.duration().as_millis(), rate: p.sample_rate(), ch: p.channels(), items: keys.len(), keys }
}

/// Paths with a write running (R28): art save, tag editor, `English tags` and Find all share one temp name per song, so two
/// writers on one song would break each other. The second one gets an error and the song stays as it is.
static BUSY: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

pub struct PathLock(std::path::PathBuf);

impl Drop for PathLock {
    fn drop(&mut self) {
        let mut g = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|p| p != &self.0);
    }
}

pub fn lock_path(path: &Path) -> Result<PathLock, String> {
    let mut g = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if g.iter().any(|p| p == path) {
        return Err("another write on this song is still running; try again in a moment".into());
    }
    g.push(path.to_path_buf());
    Ok(PathLock(path.to_path_buf()))
}

/// ID3v2 frame ids of a file (R27). None when the file has no ID3v2.3 / 2.4 tag or the tag is unusual (unsynchronised v2.3, extended header).
fn id3_frames(path: &Path) -> Option<Vec<[u8; 4]>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = [0u8; 10];
    f.read_exact(&mut h).ok()?;
    if &h[..3] != b"ID3" || !(h[3] == 3 || h[3] == 4) || h[5] & 0x40 != 0 || (h[3] == 3 && h[5] & 0x80 != 0) {
        return None;
    }
    if h[6..10].iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let size = h[6..10].iter().fold(0usize, |a, b| (a << 7) | *b as usize);
    if size > 64 * 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; size];
    f.read_exact(&mut body).ok()?;
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 10 <= body.len() && body[i] != 0 {
        let id = [body[i], body[i + 1], body[i + 2], body[i + 3]];
        let s = &body[i + 4..i + 8];
        let n = if h[3] == 4 { s.iter().fold(0usize, |a, b| (a << 7) | (*b as usize & 0x7f)) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize };
        out.push(id);
        i = i.checked_add(10)?.checked_add(n)?;
    }
    Some(out)
}

/// Refuses a lofty write that would lose ID3v2 frames the generic tag does not carry (PRIV, GEOB, CHAP, UFID, POPM ...).
/// Frames lofty rewrites on purpose (v2.3 date frames become TDRC, size / equalisation frames are dropped) do not count.
pub fn id3_check(path: &Path, tmp: &Path) -> Result<(), String> {
    let (Some(a), Some(b)) = (id3_frames(path), id3_frames(tmp)) else { return Ok(()) };
    const OK_GONE: [&[u8; 4]; 9] = [b"TYER", b"TDAT", b"TIME", b"TRDA", b"TORY", b"IPLS", b"RVAD", b"EQUA", b"TSIZ"];
    let mut lost: Vec<String> = a.iter().filter(|id| !b.contains(id) && !OK_GONE.contains(id)).map(|id| String::from_utf8_lossy(id).into_owned()).collect();
    lost.sort();
    lost.dedup();
    // frames that come in several copies and are never merged by lofty: a cut count is a loss too (R184)
    const COUNTED: [&[u8; 4]; 6] = [b"PRIV", b"GEOB", b"CHAP", b"CTOC", b"UFID", b"POPM"];
    for id in COUNTED {
        let (na, nb) = (a.iter().filter(|x| *x == id).count(), b.iter().filter(|x| *x == id).count());
        if nb > 0 && nb < na {
            lost.push(format!("{} ({na} -> {nb})", String::from_utf8_lossy(id)));
        }
    }
    if lost.is_empty() {
        Ok(())
    } else {
        Err(format!("check failed: the write would drop these ID3 frames: {}; the song was not changed", lost.join(", ")))
    }
}

/// The front cover bytes the player would show (front cover first, else the first picture), the same rule as `art::cover_bytes`.
fn front_bytes(tf: &lofty::file::TaggedFile) -> Option<Vec<u8>> {
    let tag = tf.primary_tag().or_else(|| tf.first_tag())?;
    let pics = tag.pictures();
    let p = pics.iter().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pics.first())?;
    Some(p.data().to_vec())
}

/// Writes `cover` as the front cover into the tags of `path`, replacing the old front cover (and pictures typed "Other", which some taggers
/// use for the cover). Other pictures (back cover, artist photo) stay. Returns Err with a readable reason; the file is then unchanged.
pub fn embed(path: &Path, cover: &Prepared) -> Result<(), String> {
    let _lock = lock_path(path)?;
    let direct = match embed_direct(path, cover) {
        Ok(true) => return Ok(()),
        Ok(false) => None,
        Err(e) => Some(e),
    };
    embed_lofty(path, cover).map_err(|e| match direct {
        Some(d) => format!("direct write failed ({d}); tag library write failed ({e})"),
        None => e,
    })
}

/// MP3 (`direct.rs`), Opus (`direct_opus.rs`), FLAC (`direct_flac.rs`) and M4A (`direct_m4a.rs`) only: replaces just the cover and copies everything else byte for byte. Ok(false) = another
/// format, nothing tried. Err = tried or skipped (unusual tag), the song is unchanged and the caller falls back to the lofty write.
fn embed_direct(path: &Path, cover: &Prepared) -> Result<bool, String> {
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    let kind = match ext.as_str() {
        "mp3" => 0,
        "opus" => 1,
        "flac" => 2,
        "m4a" => 3,
        _ => return Ok(false),
    };
    let before = fingerprint(&open(path)?);
    let tmp = temp_path(path);
    let _ = std::fs::remove_file(&tmp);
    let written = match kind {
        1 => crate::direct_opus::write_opus(path, &tmp, cover),
        2 => crate::direct_flac::write_flac(path, &tmp, cover),
        3 => crate::direct_m4a::write_m4a(path, &tmp, cover),
        _ => crate::direct::write_mp3(path, &tmp, cover),
    };
    let result = written.and_then(|()| check_and_swap(path, &tmp, &before, &cover.bytes));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map(|()| true)
}

fn embed_lofty(path: &Path, cover: &Prepared) -> Result<(), String> {
    let mut tf = open(path)?;
    let rep = crate::tagread::repairs(&path.to_string_lossy());
    if let Some(tag) = tf.primary_tag_mut() {
        merge_duplicates(tag)?;
        crate::tagedit::apply_repairs(tag, &rep)?; // R187
    }
    let before = fingerprint(&tf);
    let tag_type = tf.primary_tag_type();
    if tf.primary_tag().is_none() {
        tf.insert_tag(Tag::new(tag_type));
    }
    {
        let tag = tf.primary_tag_mut().ok_or("this file type has no tag the cover can be written to")?;
        fix_languages(tag);
        locators_to_text(tag);
        tag.remove_picture_type(PictureType::CoverFront);
        tag.remove_picture_type(PictureType::Other);
        let pic = Picture::unchecked(cover.bytes.clone()).pic_type(PictureType::CoverFront).mime_type(cover.mime.clone()).build();
        tag.push_picture(pic);
    }
    let tmp = temp_path(path);
    let _ = std::fs::remove_file(&tmp);
    let result = write_and_swap(&tf, path, &tmp, &before, &cover.bytes);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Makes the temporary copy `tmp` of the song for a lofty write. A read-only song is refused first (R186): `fs::copy` copies the read-only
/// flag, so the copy could not be written, and on older Rust a read-only file could not be deleted on Windows (rust-lang/rust PR 134679).
pub(crate) fn copy_for_edit(path: &Path, tmp: &Path) -> Result<(), String> {
    let ro = std::fs::metadata(path).map_err(|e| format!("cannot read the song ({e})"))?.permissions().readonly();
    if ro {
        return Err("the song is read-only; the song was not changed".into());
    }
    std::fs::copy(path, tmp).map_err(|e| format!("cannot make the temporary copy ({e})"))?;
    Ok(())
}

fn write_and_swap(tf: &lofty::file::TaggedFile, path: &Path, tmp: &Path, before: &Fingerprint, cover: &[u8]) -> Result<(), String> {
    copy_for_edit(path, tmp)?;
    tf.save_to_path(tmp, WriteOptions::default()).map_err(|e| format!("cannot write the tags ({})", chain(&e)))?;
    check_and_swap(path, tmp, before, cover)
}

/// The new bytes must be on disk before they replace the song (power loss between rename and flush would leave a cut file).
/// Open or flush error (full disk, share, drive error: the write may not have reached the disk): the song is not replaced (R183, R189).
/// Windows `sync_all` = `FlushFileBuffers`, needs a write handle (std `File::sync_all` docs, same in `libfreemkv` `file_durable`).
pub(crate) fn flush_tmp(tmp: &Path) -> Result<(), String> {
    let f = std::fs::OpenOptions::new().write(true).open(tmp).map_err(|e| format!("cannot flush the copy to disk ({e}); the song was not changed"))?;
    f.sync_all().map_err(|e| format!("cannot flush the copy to disk ({e}); the song was not changed"))
}

/// Reads the finished copy back, compares it with the original (cover bytes, duration, rate, channels, item count) and swaps it in.
fn check_and_swap(path: &Path, tmp: &Path, before: &Fingerprint, cover: &[u8]) -> Result<(), String> {
    // read the copy back and compare
    let back = open_like(tmp, path).map_err(|e| format!("check failed: {e}"))?;
    match front_bytes(&back) {
        Some(b) if b == cover => {}
        _ => return Err("check failed: the cover in the written file is not the chosen one; the song was not changed".into()),
    }
    let after = fingerprint(&back);
    let near = |a: u128, b: u128| a.abs_diff(b) <= 50;
    // the cover is replaced, so the item count (pictures are not items) must be the same
    if !near(before.ms, after.ms) || before.rate != after.rate || before.ch != after.ch || before.items != after.items {
        let (lost, new) = key_diff(&before.keys, &after.keys);
        return Err(format!(
            "check failed: the written file differs from the original (ms {} vs {}, rate {:?} vs {:?}, channels {:?} vs {:?}, items {} vs {}; lost: {:?}; new: {:?}); the song was not changed",
            before.ms, after.ms, before.rate, after.rate, before.ch, after.ch, before.items, after.items, lost, new
        ));
    }
    id3_check(path, tmp)?; // R27
    flush_tmp(tmp)?; // R183
    // swap in (rename replaces the original; the file may be open in the player, std opens files with full sharing)
    std::fs::rename(tmp, path).map_err(|e| format!("cannot replace the song ({e}); is the file read-only?"))?;
    Ok(())
}
