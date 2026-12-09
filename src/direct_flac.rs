// Surgical cover write for FLAC. Builds a temporary copy of the song in which only the metadata blocks change: PICTURE blocks of type 3
// (front cover) and 0 (other) are dropped, the new front cover is added as a PICTURE block, every other block (STREAMINFO, SEEKTABLE,
// VORBIS_COMMENT, CUESHEET, APPLICATION, PADDING, other pictures) is copied byte for byte, and the audio frames are copied unchanged.
// The caller (`artedit`) reads the copy back, checks it and swaps it in. Anything this code does not understand returns Err and the
// caller falls back to the lofty write. Blocking: call from a thread.
use crate::artedit::Prepared;
use lofty::picture::MimeType;
use std::path::Path;

const T_PICTURE: u8 = 6;
const MAX_BLOCK: usize = 0x00FF_FFFF;

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// The PICTURE block body for the new cover: front cover, no description, size from the decoded picture, 24 bit colour.
fn picture_block(cover: &Prepared) -> Result<Vec<u8>, String> {
    let mime: &[u8] = match cover.mime {
        MimeType::Png => b"image/png",
        MimeType::Jpeg => b"image/jpeg",
        _ => return Err("the cover is neither JPEG nor PNG".into()),
    };
    let (iw, ih) = image::ImageReader::new(std::io::Cursor::new(&cover.bytes[..]))
        .with_guessed_format()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_dimensions().map_err(|e| e.to_string()))
        .map_err(|e| format!("cannot read the cover size ({e})"))?;
    let mut b = Vec::with_capacity(cover.bytes.len() + 64);
    b.extend_from_slice(&3u32.to_be_bytes()); // picture type: front cover
    b.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    b.extend_from_slice(mime);
    b.extend_from_slice(&0u32.to_be_bytes()); // description length
    b.extend_from_slice(&iw.to_be_bytes());
    b.extend_from_slice(&ih.to_be_bytes());
    b.extend_from_slice(&24u32.to_be_bytes()); // bits per pixel
    b.extend_from_slice(&0u32.to_be_bytes()); // palette colours (0: not indexed)
    b.extend_from_slice(&(cover.bytes.len() as u32).to_be_bytes());
    b.extend_from_slice(&cover.bytes);
    Ok(b)
}

/// Writes the song `path` with the new front cover to `tmp`. `path` is only read. `tmp` may be left behind on Err (the caller removes it).
pub fn write_flac(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    let d = std::fs::read(path).map_err(|e| format!("cannot read the file ({e})"))?;
    if d.len() < 8 || &d[..4] != b"fLaC" {
        return Err("not a plain FLAC file (no fLaC marker at the start)".into());
    }
    // metadata blocks: (type, body start, body end)
    let mut blocks: Vec<(u8, usize, usize)> = Vec::new();
    let mut pos = 4usize;
    loop {
        let h = d.get(pos..pos + 4).ok_or("the metadata blocks are cut off")?;
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let len = ((h[1] as usize) << 16) | ((h[2] as usize) << 8) | h[3] as usize;
        let (s, e) = (pos + 4, pos + 4 + len);
        if e > d.len() {
            return Err("a metadata block runs past the end of the file".into());
        }
        if blocks.is_empty() && ty != 0 {
            return Err("the first block is not STREAMINFO".into());
        }
        if ty == 127 {
            return Err("invalid block type".into());
        }
        blocks.push((ty, s, e));
        pos = e;
        if last {
            break;
        }
    }
    let audio = &d[pos..];
    if audio.len() < 2 {
        return Err("no audio frames after the metadata".into());
    }
    // the new block takes the place of the first dropped front cover, else it goes to the end
    let new_body = picture_block(cover)?;
    if new_body.len() > MAX_BLOCK {
        return Err("the cover is too large for a FLAC picture block".into());
    }
    let mut out_blocks: Vec<(u8, &[u8])> = Vec::new();
    let mut placed = false;
    for &(ty, s, e) in &blocks {
        let body = &d[s..e];
        let drop = ty == T_PICTURE && body.len() >= 4 && matches!(be32(body), 0 | 3);
        if drop {
            if !placed {
                out_blocks.push((T_PICTURE, new_body.as_slice()));
                placed = true;
            }
            continue;
        }
        out_blocks.push((ty, body));
    }
    if !placed {
        out_blocks.push((T_PICTURE, new_body.as_slice()));
    }
    let total: usize = 4 + out_blocks.iter().map(|b| 4 + b.1.len()).sum::<usize>() + audio.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"fLaC");
    let n = out_blocks.len();
    for (i, (ty, body)) in out_blocks.iter().enumerate() {
        out.push(*ty | if i + 1 == n { 0x80 } else { 0 });
        out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend_from_slice(body);
    }
    out.extend_from_slice(audio);
    std::fs::write(tmp, &out).map_err(|e| format!("cannot write the temporary copy ({e})"))
}
