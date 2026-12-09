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
/// Only the metadata blocks are held in memory; the audio frames are streamed from the song to `tmp` (R30).
pub fn write_flac(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    use std::io::{BufReader, BufWriter, Read, Write};
    let f = std::fs::File::open(path).map_err(|e| format!("cannot read the file ({e})"))?;
    let flen = f.metadata().map_err(|e| format!("cannot read the file ({e})"))?.len();
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut marker = [0u8; 4];
    if flen < 8 || r.read_exact(&mut marker).is_err() || &marker != b"fLaC" {
        return Err("not a plain FLAC file (no fLaC marker at the start)".into());
    }
    // metadata blocks: (type, body)
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut pos = 4u64;
    loop {
        let mut h = [0u8; 4];
        r.read_exact(&mut h).map_err(|_| "the metadata blocks are cut off".to_string())?;
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let len = (((h[1] as usize) << 16) | ((h[2] as usize) << 8) | h[3] as usize) as u64;
        let end = pos + 4 + len;
        if end > flen {
            return Err("a metadata block runs past the end of the file".into());
        }
        if blocks.is_empty() && ty != 0 {
            return Err("the first block is not STREAMINFO".into());
        }
        if ty == 127 {
            return Err("invalid block type".into());
        }
        let mut body = vec![0u8; len as usize];
        r.read_exact(&mut body).map_err(|e| format!("cannot read the file ({e})"))?;
        blocks.push((ty, body));
        pos = end;
        if last {
            break;
        }
    }
    let audio_len = flen - pos;
    if audio_len < 2 {
        return Err("no audio frames after the metadata".into());
    }
    // the new block takes the place of the first dropped front cover, else it goes to the end
    let new_body = picture_block(cover)?;
    if new_body.len() > MAX_BLOCK {
        return Err("the cover is too large for a FLAC picture block".into());
    }
    let mut out_blocks: Vec<(u8, &[u8])> = Vec::new();
    let mut placed = false;
    for (ty, body) in &blocks {
        let drop = *ty == T_PICTURE && body.len() >= 4 && matches!(be32(body), 0 | 3);
        if drop {
            if !placed {
                out_blocks.push((T_PICTURE, new_body.as_slice()));
                placed = true;
            }
            continue;
        }
        out_blocks.push((*ty, body.as_slice()));
    }
    if !placed {
        out_blocks.push((T_PICTURE, new_body.as_slice()));
    }
    let tf = std::fs::File::create(tmp).map_err(|e| format!("cannot write the temporary copy ({e})"))?;
    let mut w = BufWriter::with_capacity(1 << 20, tf);
    let werr = |e: std::io::Error| format!("cannot write the temporary copy ({e})");
    w.write_all(b"fLaC").map_err(werr)?;
    let n = out_blocks.len();
    for (i, (ty, body)) in out_blocks.iter().enumerate() {
        w.write_all(&[*ty | if i + 1 == n { 0x80 } else { 0 }]).map_err(werr)?;
        w.write_all(&(body.len() as u32).to_be_bytes()[1..]).map_err(werr)?;
        w.write_all(body).map_err(werr)?;
    }
    // audio frames, streamed unchanged; the count must match what the header scan found
    let copied = std::io::copy(&mut r.take(audio_len), &mut w).map_err(werr)?;
    if copied != audio_len {
        return Err("the audio frames were cut off while copying".into());
    }
    w.flush().map_err(werr)
}
