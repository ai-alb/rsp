// Album art editor, slice 1 (no UI): prepare a picture (cap 1200 px) and embed it as the front cover in the tags of a song.
// Everything here blocks: call it from a thread.
// Safety: the original is never opened for writing. The tags are written into a temporary copy next to it, the copy is read back and
// checked (cover bytes, audio properties, other tag items), and only then does it replace the original. A failed write leaves the original
// untouched and no temp file behind. No backup is kept (user decision).
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemValue, Tag, TagItem};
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
    let img = image::load_from_memory(src).map_err(|e| format!("not a picture the player can read ({e})"))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("the picture is empty".into());
    }
    if src.starts_with(&[0xFF, 0xD8, 0xFF]) && w.max(h) <= MAX_SIDE {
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
    let mut tf = open(path)?;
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

fn write_and_swap(tf: &lofty::file::TaggedFile, path: &Path, tmp: &Path, before: &Fingerprint, cover: &[u8]) -> Result<(), String> {
    std::fs::copy(path, tmp).map_err(|e| format!("cannot make the temporary copy ({e})"))?;
    tf.save_to_path(tmp, WriteOptions::default()).map_err(|e| format!("cannot write the tags ({})", chain(&e)))?;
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
    // swap in (rename replaces the original; the file may be open in the player, std opens files with full sharing)
    std::fs::rename(tmp, path).map_err(|e| format!("cannot replace the song ({e}); is the file read-only?"))?;
    Ok(())
}
