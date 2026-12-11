// Tag editor, slice 1 (no UI): read every item of a song's primary tag and write edits back.
// Same safety as the album art editor: the original is never opened for writing. Edits go into a temporary copy next to it, the copy is
// read back and checked (edited items, other items, pictures, audio properties), and only then it replaces the original.
// Items lofty cannot map to a generic key (format specific frames) are not listed and stay untouched in the file.
// Everything here blocks: call it from a thread.
use crate::artedit::{chain, open, open_like, temp_path};
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem};
use std::path::{Path, PathBuf};

/// The fields of the basic part of the editor, in display order.
pub const BASIC: &[ItemKey] = &[
    ItemKey::TrackTitle,
    ItemKey::TrackArtist,
    ItemKey::AlbumTitle,
    ItemKey::AlbumArtist,
    ItemKey::TrackNumber,
    ItemKey::TrackTotal,
    ItemKey::DiscNumber,
    ItemKey::DiscTotal,
    ItemKey::RecordingDate,
    ItemKey::Genre,
];

pub fn label(key: ItemKey) -> String {
    format!("{key:?}")
}

/// All values of one key (a key can appear several times, for example several artists).
#[derive(Clone, Debug)]
pub struct Item {
    pub key: ItemKey,
    pub label: String,
    pub values: Vec<String>,
    /// Many-songs read (`read_union`): in how many of the songs the item is present (values stay empty). 1 for a single song.
    pub songs: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub tag_type: String,
    pub items: Vec<Item>,
    /// Binary items (shown read only): label and size.
    pub binary: Vec<String>,
}

fn info_of(tag: &Tag, rep: &[(String, String)]) -> Info {
    let mut info = Info { tag_type: format!("{:?}", tag.tag_type()), ..Default::default() };
    for it in tag.items() {
        match it.value() {
            ItemValue::Text(t) | ItemValue::Locator(t) => {
                // legacy-charset text (GBK, Shift-JIS ...) repaired as the library does (R179); only the four fields it handles
                let t = &if matches!(it.key(), ItemKey::TrackTitle | ItemKey::TrackArtist | ItemKey::AlbumTitle | ItemKey::Genre) {
                    crate::tagread::fixed(rep, t)
                } else {
                    t.clone()
                };
                match info.items.iter_mut().find(|x| x.key == it.key()) {
                    Some(x) => x.values.push(t.clone()),
                    None => info.items.push(Item { key: it.key(), label: label(it.key()), values: vec![t.clone()], songs: 1 }),
                }
            }
            ItemValue::Binary(b) => info.binary.push(format!("{} ({} bytes)", label(it.key()), b.len())),
        }
    }
    info
}

/// Reads the items of the song's tag. A file without a tag gives an empty `Info`.
pub fn read(path: &Path) -> Result<Info, String> {
    let tf = open(path)?;
    let rep = crate::tagread::repairs(&path.to_string_lossy());
    Ok(match tf.primary_tag().or_else(|| tf.first_tag()) {
        Some(tag) => info_of(tag, &rep),
        None => Info::default(),
    })
}

/// Like `open`, but the pictures are not read (a list of tag items is all that is needed, and covers are big).
fn open_no_art(path: &Path) -> Result<TaggedFile, String> {
    Probe::open(path)
        .map_err(|e| format!("cannot open the file ({e})"))?
        .options(ParseOptions::new().read_cover_art(false).parsing_mode(ParsingMode::Relaxed))
        .read()
        .map_err(|e| format!("cannot read the tags ({})", chain(&e)))
}

/// Items found in the tags of many songs, the basic fields and binary items left out: one entry per key with the number of songs
/// that have it. Songs that cannot be read are skipped (they fail later, with a reason, when saving). `stop` ends the reading early.
pub fn read_union(paths: &[PathBuf], stop: &std::sync::atomic::AtomicBool) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for p in paths {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break; // the editor was closed
        }
        let Ok(tf) = open_no_art(p) else { continue };
        let Some(tag) = tf.primary_tag().or_else(|| tf.first_tag()) else { continue };
        let mut seen: Vec<ItemKey> = Vec::new();
        for it in tag.items() {
            let k = it.key();
            if BASIC.contains(&k) || matches!(it.value(), ItemValue::Binary(_)) || seen.contains(&k) {
                continue;
            }
            seen.push(k);
            match out.iter_mut().find(|x| x.key == k) {
                Some(x) => x.songs += 1,
                None => out.push(Item { key: k, label: label(k), values: Vec::new(), songs: 1 }),
            }
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// Keys the tag type of this file can hold (for an "add item" list).
pub fn addable(path: &Path) -> Result<Vec<(ItemKey, String)>, String> {
    let tf = open(path)?;
    Ok(ItemKey::supported_keys(tf.primary_tag_type()).iter().map(|k| (*k, label(*k))).collect())
}

/// What to change. Only the listed keys are touched. A key with a list of values gets exactly those values (the old ones go),
/// a key with an empty list is removed. Values are trimmed, blank ones dropped.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub set: Vec<(ItemKey, Vec<String>)>,
}

impl Edit {
    fn cleaned(&self) -> Vec<(ItemKey, Vec<String>)> {
        self.set
            .iter()
            .map(|(k, v)| (*k, v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()))
            .collect()
    }
}

#[derive(PartialEq, Debug)]
struct Fp {
    ms: u128,
    rate: Option<u32>,
    ch: Option<u8>,
}

fn fingerprint(tf: &TaggedFile) -> Fp {
    let p = tf.properties();
    Fp { ms: p.duration().as_millis(), rate: p.sample_rate(), ch: p.channels() }
}

fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// (length, checksum) of every picture of the primary tag, in order.
fn pictures_of(tf: &TaggedFile) -> Vec<(usize, u64)> {
    match tf.primary_tag().or_else(|| tf.first_tag()) {
        Some(t) => t.pictures().iter().map(|p| (p.data().len(), fnv(p.data()))).collect(),
        None => vec![],
    }
}

/// Number of items with a value whose key is not in `set` (these must not change). Empty items are not counted: lofty does not write them.
fn others(tf: &TaggedFile, set: &[(ItemKey, Vec<String>)]) -> usize {
    match tf.primary_tag().or_else(|| tf.first_tag()) {
        Some(t) => t.items().filter(|i| crate::artedit::has_value(i) && !set.iter().any(|(k, _)| *k == i.key())).count(),
        None => 0,
    }
}

/// R187: an MP3 whose title / artist / album / genre sit in a legacy charset (GBK, Shift-JIS ... in ID3 encoding 0) is read repaired
/// by `tagread::repairs`, but lofty hands the Latin-1 reading to the writer, which would store that mojibake as UTF-8 and make it
/// permanent. Before a save the repaired text goes into every such item, so a file written by an edit of one field keeps its other
/// names. Items that do not match a repair (already UTF-8 or UTF-16 text) stay as they are.
pub(crate) fn apply_repairs(tag: &mut Tag, rep: &[(String, String)]) -> Result<(), String> {
    if rep.is_empty() {
        return Ok(());
    }
    for key in [ItemKey::TrackTitle, ItemKey::TrackArtist, ItemKey::AlbumTitle, ItemKey::Genre] {
        if tag.get_items(key).any(|i| !matches!(i.value(), ItemValue::Text(_))) {
            continue;
        }
        let old: Vec<String> = tag.get_items(key).filter_map(|i| i.value().text().map(|s| s.to_string())).collect();
        let new: Vec<String> = old.iter().map(|t| crate::tagread::fixed(rep, t)).collect();
        if new == old {
            continue;
        }
        tag.remove_key(key);
        for v in new {
            if !tag.push(TagItem::new(key, ItemValue::Text(v))) {
                return Err(format!("this file type cannot hold {}", label(key)));
            }
        }
    }
    Ok(())
}

fn apply(tag: &mut Tag, set: &[(ItemKey, Vec<String>)]) -> Result<(), String> {
    for (key, vals) in set {
        if tag.get_items(*key).any(|i| matches!(i.value(), ItemValue::Binary(_))) {
            return Err(format!("{} is binary data and cannot be edited here", label(*key)));
        }
        let locator = tag.get_items(*key).any(|i| matches!(i.value(), ItemValue::Locator(_)));
        tag.remove_key(*key);
        for v in vals {
            let val = if locator { ItemValue::Locator(v.clone()) } else { ItemValue::Text(v.clone()) };
            if !tag.push(TagItem::new(*key, val)) {
                return Err(format!("this file type cannot hold {}", label(*key)));
            }
        }
    }
    Ok(())
}

/// Applies `edit` to the tags of the song at `path`. Returns Err with a readable reason; the file is then unchanged.
pub fn write(path: &Path, edit: &Edit) -> Result<(), String> {
    let set = edit.cleaned();
    if set.is_empty() {
        return Ok(());
    }
    let _lock = crate::artedit::lock_path(path)?; // R28
    let mut tf = open(path)?;
    let rep = crate::tagread::repairs(&path.to_string_lossy());
    if let Some(tag) = tf.primary_tag_mut() {
        crate::artedit::merge_duplicates(tag)?;
        apply_repairs(tag, &rep)?; // R187
    }
    let before = fingerprint(&tf);
    let pics = pictures_of(&tf);
    let other = others(&tf, &set);
    let tag_type = tf.primary_tag_type();
    if tf.primary_tag().is_none() {
        // R188: an mp3 with ID3v1 only has no primary (ID3v2) tag. The new ID3v2 tag starts with the ID3v1 items, else the
        // read-back check sees the other items gone and the song cannot be edited. Legacy-charset text is repaired as in R187.
        let mut seed = Tag::new(tag_type);
        if let Some(old) = tf.first_tag() {
            for it in old.items() {
                seed.push(it.clone());
            }
        }
        apply_repairs(&mut seed, &rep)?;
        tf.insert_tag(seed);
    }
    {
        let tag = tf.primary_tag_mut().ok_or("this file type has no tag that can be written")?;
        apply(tag, &set)?;
        crate::artedit::fix_languages(tag);
        crate::artedit::locators_to_text(tag);
    }
    let tmp = temp_path(path);
    let _ = std::fs::remove_file(&tmp);
    let result = write_and_swap(&tf, path, &tmp, &before, &pics, other, &set);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Read-back comparison of one key. Track and disc numbers are compared as numbers (the first part before a `/`): lofty may split
/// `3/12` into number and total, and drop leading zeros (`03` reads back as `3`). Every other key must match exactly.
fn same_values(key: ItemKey, got: &[String], want: &[String]) -> bool {
    if got == want {
        return true;
    }
    if !matches!(key, ItemKey::TrackNumber | ItemKey::TrackTotal | ItemKey::DiscNumber | ItemKey::DiscTotal) {
        return false;
    }
    let norm = |s: &String| -> String {
        let first = s.split('/').next().unwrap_or("").trim();
        first.parse::<u32>().map(|n| n.to_string()).unwrap_or_else(|_| s.trim().to_string())
    };
    got.len() == want.len() && got.iter().map(norm).eq(want.iter().map(norm))
}

fn write_and_swap(tf: &TaggedFile, path: &Path, tmp: &Path, before: &Fp, pics: &[(usize, u64)], other: usize, set: &[(ItemKey, Vec<String>)]) -> Result<(), String> {
    crate::artedit::copy_for_edit(path, tmp)?; // R186
    tf.save_to_path(tmp, WriteOptions::default()).map_err(|e| format!("cannot write the tags ({})", chain(&e)))?;
    let back = open_like(tmp, path).map_err(|e| format!("check failed: {e}"))?;
    let tag = back.primary_tag().or_else(|| back.first_tag()).ok_or("check failed: the written file has no tag")?;
    for (key, vals) in set {
        let got: Vec<String> = tag
            .items()
            .filter(|i| i.key() == *key)
            .filter_map(|i| i.value().text().or_else(|| i.value().locator()).map(|s| s.to_string()))
            .collect();
        if !same_values(*key, &got, vals) {
            return Err(format!("check failed: {} reads back as {:?}, not {:?}; the song was not changed", label(*key), got, vals));
        }
    }
    if pictures_of(&back) != pics {
        return Err("check failed: the pictures in the written file differ; the song was not changed".into());
    }
    if others(&back, set) != other {
        return Err("check failed: other tag items changed; the song was not changed".into());
    }
    crate::artedit::id3_check(path, tmp)?; // R27
    let after = fingerprint(&back);
    if before.ms.abs_diff(after.ms) > 50 || before.rate != after.rate || before.ch != after.ch {
        return Err(format!("check failed: the written file differs from the original ({before:?} vs {after:?}); the song was not changed"));
    }
    crate::artedit::flush_tmp(tmp)?; // R189
    std::fs::rename(tmp, path).map_err(|e| format!("cannot replace the song ({e}); is the file read-only?"))?;
    Ok(())
}

/// Same edit on many songs, one after the other. One result per song; a failed song is unchanged, the others are still done.
pub fn write_many(paths: &[PathBuf], edit: &Edit) -> Vec<(PathBuf, Result<(), String>)> {
    paths.iter().map(|p| (p.clone(), write(p, edit))).collect()
}
