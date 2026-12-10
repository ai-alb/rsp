// Surgical cover write for Opus (Ogg). Builds a temporary copy of the song in which only the tag pages (the OpusTags packet) are replaced:
// the front cover picture comment (METADATA_BLOCK_PICTURE, type 3 and 0) is swapped, every other comment is copied byte for byte, and the
// audio pages are copied unchanged. The file is read page by page and the copy is written page by page: no whole-file buffer (R40). When the new tag needs a different number of pages, the later pages get a new sequence number and CRC
// (the audio data inside is not touched). The caller (`artedit`) reads the copy back, checks it and swaps it in.
// Anything this code does not understand returns Err and the caller falls back to the lofty write. Blocking: call from a thread.
use crate::artedit::Prepared;
use lofty::picture::MimeType;
use std::path::Path;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PIC_KEY: &[u8] = b"METADATA_BLOCK_PICTURE";

/// Longest tag packet read into RAM by the direct Opus write (R191).
const TAG_PACKET_MAX: usize = 64 << 20;

fn b64_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity((data.len() + 2) / 3 * 4);
    for ch in data.chunks(3) {
        let b0 = ch[0] as u32;
        let b1 = *ch.get(1).unwrap_or(&0) as u32;
        let b2 = *ch.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        s.push(B64[((n >> 18) & 63) as usize] as char);
        s.push(B64[((n >> 12) & 63) as usize] as char);
        s.push(if ch.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
        s.push(if ch.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    s
}

fn b64_val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Picture type of a METADATA_BLOCK_PICTURE value: the first 4 bytes (big endian) of the decoded data. Needs the first 8 base64 characters.
fn pic_type(v: &[u8]) -> Option<u32> {
    if v.len() < 8 {
        return None;
    }
    let mut n: u64 = 0;
    for &c in &v[..8] {
        n = (n << 6) | b64_val(c)? as u64;
    }
    // 8 chars = 48 bits = 6 bytes; the first 4 bytes are the type
    Some((n >> 16) as u32)
}

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (i, e) in t.iter_mut().enumerate() {
        let mut r = (i as u32) << 24;
        for _ in 0..8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04C1_1DB7 } else { r << 1 };
        }
        *e = r;
    }
    t
}

/// Ogg page CRC: polynomial 0x04C11DB7, start 0, no bit reflection, no final xor; computed with the CRC field set to zero.
fn crc(t: &[u32; 256], data: &[u8]) -> u32 {
    let mut c = 0u32;
    for &b in data {
        c = (c << 8) ^ t[(((c >> 24) as u8) ^ b) as usize];
    }
    c
}

struct Page {
    body: usize,
    end: usize,
    flags: u8,
    granule: u64,
    serial: u32,
    seq: u32,
    segs: Vec<u8>,
}

fn parse_pages(d: &[u8]) -> Result<Vec<Page>, String> {
    let mut v = Vec::new();
    let mut pos = 0usize;
    while pos < d.len() {
        if d.len() < pos + 27 || &d[pos..pos + 4] != b"OggS" || d[pos + 4] != 0 {
            return Err(format!("not a plain Ogg page at byte {pos}"));
        }
        let nseg = d[pos + 26] as usize;
        let tbl_end = pos + 27 + nseg;
        if d.len() < tbl_end {
            return Err("the file ends inside a page header".into());
        }
        let segs = d[pos + 27..tbl_end].to_vec();
        let blen: usize = segs.iter().map(|&s| s as usize).sum();
        let end = tbl_end + blen;
        if d.len() < end {
            return Err("the file ends inside a page".into());
        }
        v.push(Page {
            body: tbl_end,
            end,
            flags: d[pos + 5],
            granule: u64::from_le_bytes(d[pos + 6..pos + 14].try_into().unwrap()),
            serial: u32::from_le_bytes(d[pos + 14..pos + 18].try_into().unwrap()),
            seq: u32::from_le_bytes(d[pos + 18..pos + 22].try_into().unwrap()),
            segs,
        });
        pos = end;
    }
    Ok(v)
}

/// Reads the page at byte `pos` of `r` (which must sit there). Returns the page (positions are relative to the raw bytes) and its raw bytes,
/// or None at the end of the file.
fn read_page(r: &mut impl std::io::Read, pos: u64, flen: u64) -> Result<Option<(Page, Vec<u8>)>, String> {
    if pos >= flen {
        return Ok(None);
    }
    let ioerr = |e: std::io::Error| format!("cannot read the file ({e})");
    let mut h = [0u8; 27];
    if flen < pos + 27 {
        return Err(format!("not a plain Ogg page at byte {pos}"));
    }
    r.read_exact(&mut h).map_err(ioerr)?;
    if &h[..4] != b"OggS" || h[4] != 0 {
        return Err(format!("not a plain Ogg page at byte {pos}"));
    }
    let nseg = h[26] as usize;
    if flen < pos + 27 + nseg as u64 {
        return Err("the file ends inside a page header".into());
    }
    let mut segs = vec![0u8; nseg];
    r.read_exact(&mut segs).map_err(ioerr)?;
    let blen: usize = segs.iter().map(|&s| s as usize).sum();
    if flen < pos + 27 + nseg as u64 + blen as u64 {
        return Err("the file ends inside a page".into());
    }
    let mut raw = Vec::with_capacity(27 + nseg + blen);
    raw.extend_from_slice(&h);
    raw.extend_from_slice(&segs);
    raw.resize(27 + nseg + blen, 0);
    r.read_exact(&mut raw[27 + nseg..]).map_err(ioerr)?;
    let page = Page {
        body: 27 + nseg,
        end: raw.len(),
        flags: h[5],
        granule: u64::from_le_bytes(h[6..14].try_into().unwrap()),
        serial: u32::from_le_bytes(h[14..18].try_into().unwrap()),
        seq: u32::from_le_bytes(h[18..22].try_into().unwrap()),
        segs,
    };
    Ok(Some((page, raw)))
}

fn rd32(d: &[u8], pos: usize) -> Result<usize, String> {
    d.get(pos..pos + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| "the tag packet is cut short".to_string())
}

/// The new OpusTags packet: old vendor string, every comment except picture type 3 and 0, then the new picture comment.
fn new_packet(old: &[u8], cover: &Prepared) -> Result<Vec<u8>, String> {
    if !old.starts_with(b"OpusTags") {
        return Err("the tag packet is not OpusTags".into());
    }
    let vlen = rd32(old, 8)?;
    let vend = 12usize.checked_add(vlen).ok_or("bad vendor length")?;
    let vendor = old.get(12..vend).ok_or("the tag packet is cut short")?;
    let count = rd32(old, vend)?;
    let mut pos = vend + 4;
    let mut kept: Vec<&[u8]> = Vec::new();
    for _ in 0..count {
        let len = rd32(old, pos)?;
        let end = (pos + 4).checked_add(len).ok_or("bad comment length")?;
        let c = old.get(pos + 4..end).ok_or("the tag packet is cut short")?;
        pos = end;
        if let Some(eq) = c.iter().position(|&b| b == b'=') {
            if c[..eq].eq_ignore_ascii_case(PIC_KEY) {
                match pic_type(&c[eq + 1..]) {
                    Some(0) | Some(3) => continue,
                    Some(_) => {}
                    None => return Err("a picture comment cannot be read".into()),
                }
            }
        }
        kept.push(c);
    }
    if old[pos..].iter().any(|&b| b != 0) {
        return Err("unknown data after the comments".into());
    }
    // FLAC picture block: type, MIME, description, width, height, depth, colours, data length, data
    let mime = match &cover.mime {
        MimeType::Jpeg => "image/jpeg",
        MimeType::Png => "image/png",
        _ => return Err("this picture type is not handled".into()),
    };
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(&cover.bytes[..]))
        .with_guessed_format()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_dimensions().map_err(|e| e.to_string()))
        .map_err(|e| format!("cannot read the picture size ({e})"))?;
    let mut blk: Vec<u8> = Vec::with_capacity(cover.bytes.len() + 64);
    blk.extend_from_slice(&3u32.to_be_bytes());
    blk.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    blk.extend_from_slice(mime.as_bytes());
    blk.extend_from_slice(&0u32.to_be_bytes());
    blk.extend_from_slice(&w.to_be_bytes());
    blk.extend_from_slice(&h.to_be_bytes());
    blk.extend_from_slice(&24u32.to_be_bytes());
    blk.extend_from_slice(&0u32.to_be_bytes());
    blk.extend_from_slice(&(cover.bytes.len() as u32).to_be_bytes());
    blk.extend_from_slice(&cover.bytes);
    let mut pic: Vec<u8> = Vec::with_capacity(blk.len() / 3 * 4 + 40);
    pic.extend_from_slice(PIC_KEY);
    pic.push(b'=');
    pic.extend_from_slice(b64_encode(&blk).as_bytes());
    let mut out: Vec<u8> = Vec::with_capacity(old.len() + pic.len() + 16);
    out.extend_from_slice(b"OpusTags");
    out.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor);
    out.extend_from_slice(&((kept.len() + 1) as u32).to_le_bytes());
    for c in kept {
        out.extend_from_slice(&(c.len() as u32).to_le_bytes());
        out.extend_from_slice(c);
    }
    out.extend_from_slice(&(pic.len() as u32).to_le_bytes());
    out.extend_from_slice(&pic);
    if out.len() > u32::MAX as usize / 2 {
        return Err("the new tag is too large".into());
    }
    Ok(out)
}

/// Cuts `packet` into Ogg pages (at most 255 segments each). The first page starts the packet, later ones are marked as continued.
/// The last page carries `last_granule`, the others -1 (no packet ends on them).
fn make_pages(t: &[u32; 256], packet: &[u8], serial: u32, first_seq: u32, last_granule: u64) -> Vec<u8> {
    let mut lacing: Vec<u8> = vec![255u8; packet.len() / 255];
    lacing.push((packet.len() % 255) as u8);
    let n_pages = lacing.len().div_ceil(255);
    let mut out: Vec<u8> = Vec::with_capacity(packet.len() + n_pages * 300);
    let mut off = 0usize;
    for (i, chunk) in lacing.chunks(255).enumerate() {
        let blen: usize = chunk.iter().map(|&s| s as usize).sum();
        let last = i + 1 == n_pages;
        let mut p: Vec<u8> = Vec::with_capacity(27 + chunk.len() + blen);
        p.extend_from_slice(b"OggS");
        p.push(0);
        p.push(if i > 0 { 0x01 } else { 0x00 });
        p.extend_from_slice(&(if last { last_granule } else { u64::MAX }).to_le_bytes());
        p.extend_from_slice(&serial.to_le_bytes());
        p.extend_from_slice(&first_seq.wrapping_add(i as u32).to_le_bytes());
        p.extend_from_slice(&[0, 0, 0, 0]);
        p.push(chunk.len() as u8);
        p.extend_from_slice(chunk);
        p.extend_from_slice(&packet[off..off + blen]);
        off += blen;
        let c = crc(t, &p);
        p[22..26].copy_from_slice(&c.to_le_bytes());
        out.extend_from_slice(&p);
    }
    out
}

/// Writes the song `path` with the new front cover to `tmp`. `path` is only read. `tmp` may be left behind on Err (the caller removes it).
/// Reads and writes one page at a time (a page is at most about 65 KB), so memory use does not depend on the file size.
pub fn write_opus(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    use std::io::{BufReader, BufWriter, Write};
    let f = std::fs::File::open(path).map_err(|e| format!("cannot read the file ({e})"))?;
    let flen = f.metadata().map_err(|e| format!("cannot read the file ({e})"))?.len();
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut pos = 0u64;
    let (p0, raw0) = read_page(&mut r, pos, flen)?.ok_or("too few Ogg pages")?;
    pos += raw0.len() as u64;
    if p0.flags & 0x02 == 0 || !raw0[p0.body..p0.end].starts_with(b"OpusHead") {
        return Err("not an Opus stream".into());
    }
    if p0.segs.last().is_none_or(|&s| s == 255) {
        return Err("the Opus header page is not a whole packet".into());
    }
    // one stream only: every later page has the serial of the first and no start flag
    let same = |p: &Page| -> Result<(), String> {
        if p.serial != p0.serial || p.flags & 0x02 != 0 {
            return Err("the file holds more than one stream (chained or multiplexed)".into());
        }
        Ok(())
    };
    // the tag packet: pages 1.. until a packet ends; it must end at the end of its last page (no audio on a tag page)
    let mut old: Vec<u8> = Vec::new();
    let mut n_old = 0usize;
    let mut first_seq = 0u32;
    let mut last_granule: u64;
    loop {
        let (p, raw) = read_page(&mut r, pos, flen)?.ok_or("the tag packet never ends")?;
        pos += raw.len() as u64;
        same(&p)?;
        if n_old == 0 && p.flags & 0x01 != 0 {
            return Err("the tag packet starts as a continued packet".into());
        }
        if n_old > 0 && p.flags & 0x01 == 0 {
            return Err("the tag packet is broken".into());
        }
        if n_old == 0 {
            first_seq = p.seq;
        }
        old.extend_from_slice(&raw[p.body..p.end]);
        if old.len() > TAG_PACKET_MAX {
            return Err("the tag packet is over 64 MB".into()); // hostile file: no more RAM (R191), the caller falls back to the lofty write
        }
        n_old += 1;
        last_granule = p.granule;
        if let Some(i) = p.segs.iter().position(|&s| s < 255) {
            if i + 1 != p.segs.len() {
                return Err("audio shares a page with the tags".into());
            }
            break;
        }
    }
    // the first audio page must not continue the tag packet
    let (a0, araw0) = match read_page(&mut r, pos, flen)? {
        Some(x) => x,
        None => return Err("no audio pages after the tags".into()),
    };
    pos += araw0.len() as u64;
    if a0.flags & 0x01 != 0 {
        return Err("the first audio page continues the tag packet".into());
    }
    same(&a0)?;
    let packet = new_packet(&old, cover)?;
    let t = crc_table();
    let tag_pages = make_pages(&t, &packet, p0.serial, first_seq, last_granule);
    let new_count = parse_pages(&tag_pages)?.len();
    let werr = |e: std::io::Error| format!("cannot write the copy ({e})");
    let tf = std::fs::File::create(tmp).map_err(werr)?;
    let mut w = BufWriter::with_capacity(1 << 20, tf);
    w.write_all(&raw0).map_err(werr)?;
    w.write_all(&tag_pages).map_err(werr)?;
    // audio pages: unchanged when the tag page count stays, else a new sequence number and CRC (the audio bytes stay as they are)
    let delta = new_count as i64 - n_old as i64;
    let mut cur = Some((a0, araw0));
    while let Some((p, mut b)) = cur {
        same(&p)?;
        if delta != 0 {
            let seq = (p.seq as i64 + delta) as u32;
            b[18..22].copy_from_slice(&seq.to_le_bytes());
            b[22..26].copy_from_slice(&[0, 0, 0, 0]);
            let c = crc(&t, &b);
            b[22..26].copy_from_slice(&c.to_le_bytes());
        }
        w.write_all(&b).map_err(werr)?;
        cur = read_page(&mut r, pos, flen)?;
        if let Some((_, rb)) = &cur {
            pos += rb.len() as u64;
        }
    }
    w.flush().map_err(werr)?;
    Ok(())
}
