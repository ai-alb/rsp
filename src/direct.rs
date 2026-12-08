// Surgical cover write for MP3 (ID3v2.3 / 2.4). Builds a temporary copy of the song in which only the front cover frame (APIC, type 3 and
// type 0) is replaced. Every other frame is copied byte for byte and the audio is copied unchanged, so odd tags (duplicate ISRC items,
// unusual frames) survive the save. The caller (`artedit`) reads the copy back, checks it and swaps it in.
// Anything this code does not understand returns Err and the caller falls back to the lofty write. Blocking: call from a thread.
use crate::artedit::Prepared;
use lofty::picture::MimeType;
use std::io::{BufWriter, Read, Write};
use std::path::Path;

/// Zero padding added when the new tag does not fit the old size.
const PAD: usize = 2048;
/// Largest tag a syncsafe size field can describe.
const MAX_TAG: usize = 0x0FFF_FFFF;

fn syncsafe(b: &[u8]) -> Option<usize> {
    if b.len() < 4 || b[..4].iter().any(|x| x & 0x80 != 0) {
        return None;
    }
    Some(((b[0] as usize) << 21) | ((b[1] as usize) << 14) | ((b[2] as usize) << 7) | b[3] as usize)
}

fn put_syncsafe(n: usize) -> [u8; 4] {
    [((n >> 21) & 0x7F) as u8, ((n >> 14) & 0x7F) as u8, ((n >> 7) & 0x7F) as u8, (n & 0x7F) as u8]
}

/// Picture type byte of an APIC body: encoding byte, MIME (Latin-1, zero terminated), picture type.
fn apic_type(body: &[u8]) -> Option<u8> {
    let rest = body.get(1..)?;
    let z = rest.iter().position(|&b| b == 0)?;
    rest.get(z + 1).copied()
}

/// Walks the frames of `tag` (the bytes after the 10 byte header). Returns every frame except APIC type 3 and 0, bytes untouched.
/// Err when the layout is not plain: odd frame id, size past the tag, APIC with frame flags, SEEK frame, non-zero bytes in the padding.
fn rebuild(tag: &[u8], ver: u8) -> Result<Vec<u8>, String> {
    let mut kept: Vec<u8> = Vec::with_capacity(tag.len());
    let mut pos = 0usize;
    while pos < tag.len() {
        if tag[pos] == 0 {
            break;
        }
        if pos + 10 > tag.len() {
            return Err(format!("a frame header runs past the tag (byte {pos})"));
        }
        let id = &tag[pos..pos + 4];
        if !id.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            return Err(format!("odd frame id at byte {pos}"));
        }
        let size = if ver == 4 {
            syncsafe(&tag[pos + 4..pos + 8]).ok_or(format!("bad frame size at byte {pos}"))?
        } else {
            u32::from_be_bytes([tag[pos + 4], tag[pos + 5], tag[pos + 6], tag[pos + 7]]) as usize
        };
        let end = pos.checked_add(10).and_then(|v| v.checked_add(size)).ok_or(format!("bad frame size at byte {pos}"))?;
        if end > tag.len() {
            return Err(format!("a frame runs past the tag (byte {pos})"));
        }
        let flags1 = tag[pos + 9];
        let body = &tag[pos + 10..end];
        if id == &b"SEEK"[..] {
            return Err("the tag has a SEEK frame".into());
        }
        if id == &b"APIC"[..] {
            if flags1 != 0 {
                return Err("a picture frame has frame flags (compressed, encrypted or unsynchronised)".into());
            }
            match apic_type(body) {
                Some(0) | Some(3) => {
                    pos = end;
                    continue;
                }
                Some(_) => {}
                None => return Err("a picture frame cannot be read".into()),
            }
        }
        kept.extend_from_slice(&tag[pos..end]);
        pos = end;
    }
    if tag[pos..].iter().any(|&b| b != 0) {
        return Err("non-zero bytes in the tag padding".into());
    }
    Ok(kept)
}

/// The new front cover frame: Latin-1 encoding, MIME, type 3, empty description, picture bytes.
fn new_apic(cover: &Prepared, ver: u8) -> Result<Vec<u8>, String> {
    let mime = match &cover.mime {
        MimeType::Jpeg => "image/jpeg",
        MimeType::Png => "image/png",
        _ => return Err("this picture type is not handled".into()),
    };
    let mut body: Vec<u8> = Vec::with_capacity(cover.bytes.len() + 32);
    body.push(0);
    body.extend_from_slice(mime.as_bytes());
    body.push(0);
    body.push(3);
    body.push(0);
    body.extend_from_slice(&cover.bytes);
    if body.len() > MAX_TAG - 10 {
        return Err("the picture is too large for a tag".into());
    }
    let mut f: Vec<u8> = Vec::with_capacity(body.len() + 10);
    f.extend_from_slice(b"APIC");
    if ver == 4 {
        f.extend_from_slice(&put_syncsafe(body.len()));
    } else {
        f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    }
    f.extend_from_slice(&[0, 0]);
    f.extend_from_slice(&body);
    Ok(f)
}

/// Writes the song `path` with the new front cover to `tmp`. `path` is only read. `tmp` may be left behind on Err (the caller removes it).
pub fn write_mp3(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    let mut src = std::fs::File::open(path).map_err(|e| format!("cannot open the file ({e})"))?;
    let len = src.metadata().map_err(|e| format!("cannot read the file size ({e})"))?.len();
    let mut head = [0u8; 10];
    src.read_exact(&mut head).map_err(|_| "no ID3v2 tag at the start of the file".to_string())?;
    if head[..3] != b"ID3"[..] {
        return Err("no ID3v2 tag at the start of the file".into());
    }
    let ver = head[3];
    if ver != 3 && ver != 4 {
        return Err(format!("ID3v2.{ver} is not handled"));
    }
    if head[5] != 0 {
        return Err(format!("tag flags {:#04x} are not handled (unsynchronisation, extended header, footer)", head[5]));
    }
    let size = syncsafe(&head[6..10]).ok_or("bad tag size".to_string())?;
    if 10u64 + size as u64 >= len {
        return Err("the tag runs past the end of the file".into());
    }
    let mut tag = vec![0u8; size];
    src.read_exact(&mut tag).map_err(|e| format!("cannot read the tag ({e})"))?;
    // the audio starts right after the tag: a second ID3v2 tag there is not handled
    let mut peek: Vec<u8> = Vec::with_capacity(3);
    (&mut src).take(3).read_to_end(&mut peek).map_err(|e| format!("cannot read the file ({e})"))?;
    if peek.len() < 3 {
        return Err("no audio after the tag".into());
    }
    if peek[..] == b"ID3"[..] {
        return Err("the file has a second ID3v2 tag".into());
    }
    let mut frames = rebuild(&tag, ver)?;
    frames.extend_from_slice(&new_apic(cover, ver)?);
    let total = if frames.len() <= size { size } else { frames.len() + PAD };
    if total > MAX_TAG {
        return Err("the new tag is too large".into());
    }
    frames.resize(total, 0);
    let mut out_head = head;
    out_head[6..10].copy_from_slice(&put_syncsafe(total));
    let f = std::fs::File::create(tmp).map_err(|e| format!("cannot make the temporary copy ({e})"))?;
    let mut out = BufWriter::new(f);
    out.write_all(&out_head).map_err(|e| format!("cannot write the copy ({e})"))?;
    out.write_all(&frames).map_err(|e| format!("cannot write the copy ({e})"))?;
    out.write_all(&peek).map_err(|e| format!("cannot write the copy ({e})"))?;
    std::io::copy(&mut src, &mut out).map_err(|e| format!("cannot write the copy ({e})"))?;
    out.flush().map_err(|e| format!("cannot write the copy ({e})"))?;
    Ok(())
}
