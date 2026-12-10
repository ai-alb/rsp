// Surgical cover write for M4A (MP4 audio). Builds a temporary copy of the song in which only the `covr` atoms inside
// `moov/udta/meta/ilst` change: every old `covr` atom is dropped, one new `covr` atom (JPEG / PNG) takes the place of the first one
// (else goes to the end of `ilst`), everything else is copied byte for byte. The sizes of `ilst`, `meta`, `udta` and `moov` are fixed.
// When `moov` grows or shrinks and sits before the audio data, every chunk offset in `stco` / `co64` that points behind `moov` is
// shifted by the same amount, and each shifted offset is checked against the original bytes before anything is written.
// Only `moov` is held in memory; the rest of the file is streamed from the song to the copy (R40).
// The caller (`artedit`) reads the copy back, checks it and swaps it in. Anything this code does not understand (fragmented MP4,
// 64-bit box sizes on the path, no `ilst`, ...) returns Err and the caller falls back to the lofty write. Blocking: call from a thread.
use crate::artedit::Prepared;
use lofty::picture::MimeType;
use std::path::Path;

/// One box: type, start of the box, header length, end of the box.
#[derive(Clone, Copy)]
struct Bx {
    ty: [u8; 4],
    s: usize,
    hdr: usize,
    e: usize,
}

/// The boxes that lie between `s` and `e` (they must fill the range exactly).
fn children(d: &[u8], s: usize, e: usize) -> Result<Vec<Bx>, String> {
    let mut v = Vec::new();
    let mut p = s;
    while p < e {
        let h = d.get(p..p + 8).filter(|_| p + 8 <= e).ok_or("a box header is cut off")?;
        let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let ty = [h[4], h[5], h[6], h[7]];
        let (hdr, size) = match size32 {
            0 => (8usize, (e - p) as u64),
            1 => {
                let l = d.get(p + 8..p + 16).filter(|_| p + 16 <= e).ok_or("a box header is cut off")?;
                (16usize, u64::from_be_bytes([l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7]]))
            }
            n => (8usize, n),
        };
        if size < hdr as u64 || size > (e - p) as u64 { // no `p + size`: a 64-bit size near u64::MAX wrapped (R190)
            return Err("a box runs past its parent".into());
        }
        v.push(Bx { ty, s: p, hdr, e: p + size as usize });
        p += size as usize;
    }
    Ok(v)
}

/// The top-level boxes of the file, read by seeking over the bodies (nothing but 16 header bytes per box is read).
fn top_level(f: &mut std::fs::File, flen: u64) -> Result<Vec<Bx>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let ioerr = |e: std::io::Error| format!("cannot read the file ({e})");
    let mut v = Vec::new();
    let mut p = 0u64;
    while p < flen {
        let avail = (flen - p).min(16) as usize;
        if avail < 8 {
            return Err("a box header is cut off".into());
        }
        f.seek(SeekFrom::Start(p)).map_err(ioerr)?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..avail]).map_err(ioerr)?;
        let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let ty = [h[4], h[5], h[6], h[7]];
        let (hdr, size) = match size32 {
            0 => (8usize, flen - p),
            1 => {
                if avail < 16 {
                    return Err("a box header is cut off".into());
                }
                (16usize, u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]))
            }
            n => (8usize, n),
        };
        if size < hdr as u64 || size > flen - p { // same, no wrap (R190)
            return Err("a box runs past its parent".into());
        }
        v.push(Bx { ty, s: p as usize, hdr, e: (p + size) as usize });
        p += size;
    }
    Ok(v)
}

/// The first child of type `ty`; the path to it must use plain 8 byte headers (so its size can be rewritten).
fn plain_child(d: &[u8], s: usize, e: usize, ty: &[u8; 4]) -> Result<Option<Bx>, String> {
    let c = children(d, s, e)?.into_iter().find(|b| &b.ty == ty);
    if let Some(b) = c {
        if b.hdr != 8 {
            return Err("a box on the path uses a 64 bit size".into());
        }
    }
    Ok(c)
}

/// Header + body as one box.
fn wrap(ty: &[u8; 4], body: &[u8]) -> Result<Vec<u8>, String> {
    let size = 8 + body.len();
    if size as u64 > u32::MAX as u64 {
        return Err("a box would be larger than 4 GB".into());
    }
    let mut v = Vec::with_capacity(size);
    v.extend_from_slice(&(size as u32).to_be_bytes());
    v.extend_from_slice(ty);
    v.extend_from_slice(body);
    Ok(v)
}

/// The body range `s..e` with its first child of type `ty` replaced by `new` (a whole box).
fn swap_child(d: &[u8], s: usize, e: usize, ty: &[u8; 4], new: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(e - s + new.len());
    let mut done = false;
    for c in children(d, s, e)? {
        if !done && &c.ty == ty {
            out.extend_from_slice(new);
            done = true;
        } else {
            out.extend_from_slice(&d[c.s..c.e]);
        }
    }
    if done {
        Ok(out)
    } else {
        Err("box not found".into())
    }
}

/// The `covr` atom for the new cover: covr > data (type 13 = JPEG, 14 = PNG, locale 0) > image bytes.
fn covr_atom(cover: &Prepared) -> Result<Vec<u8>, String> {
    let flag: u32 = match cover.mime {
        MimeType::Jpeg => 13,
        MimeType::Png => 14,
        _ => return Err("the cover is neither JPEG nor PNG".into()),
    };
    let mut data = Vec::with_capacity(cover.bytes.len() + 8);
    data.extend_from_slice(&flag.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&cover.bytes);
    wrap(b"covr", &wrap(b"data", &data)?)
}

/// Shifts every `stco` / `co64` entry that points at or behind `old_end` by `delta`. `moov` is the new moov box. Returns (old, new)
/// offset pairs of the shifted entries, for the check.
fn shift_offsets(moov: &mut [u8], delta: i64, old_end: u64) -> Result<Vec<(u64, u64)>, String> {
    // walk moov > trak > mdia > minf > stbl > stco / co64 (positions in `moov`)
    let mut tables: Vec<(Bx, bool)> = Vec::new(); // (box, is_co64)
    let end = moov.len();
    for trak in children(moov, 8, end)?.into_iter().filter(|b| &b.ty == b"trak") {
        let mut cur = vec![(trak.s + trak.hdr, trak.e)];
        for name in [b"mdia", b"minf", b"stbl"] {
            let mut next = Vec::new();
            for (s, e) in cur {
                for c in children(moov, s, e)?.into_iter().filter(|b| &b.ty == name) {
                    next.push((c.s + c.hdr, c.e));
                }
            }
            cur = next;
        }
        for (s, e) in cur {
            for c in children(moov, s, e)? {
                if &c.ty == b"stco" {
                    tables.push((c, false));
                } else if &c.ty == b"co64" {
                    tables.push((c, true));
                }
            }
        }
    }
    let mut pairs = Vec::new();
    for (b, wide) in tables {
        let body = b.s + b.hdr;
        let n = moov.get(body + 4..body + 8).ok_or("a chunk offset table is cut off")?;
        let count = u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize;
        let w = if wide { 8 } else { 4 };
        if body + 8 + count * w > b.e {
            return Err("a chunk offset table is cut off".into());
        }
        for i in 0..count {
            let p = body + 8 + i * w;
            let old = if wide {
                u64::from_be_bytes(moov[p..p + 8].try_into().unwrap())
            } else {
                u32::from_be_bytes(moov[p..p + 4].try_into().unwrap()) as u64
            };
            if old < old_end {
                continue; // before moov: not moved
            }
            let new = (old as i64).checked_add(delta).filter(|n| *n >= 0).ok_or("a chunk offset would go below zero")? as u64;
            if wide {
                moov[p..p + 8].copy_from_slice(&new.to_be_bytes());
            } else {
                let n32 = u32::try_from(new).map_err(|_| "a chunk offset no longer fits in 32 bits")?;
                moov[p..p + 4].copy_from_slice(&n32.to_be_bytes());
            }
            pairs.push((old, new));
        }
    }
    Ok(pairs)
}

/// Copies `len` bytes of `src` starting at `from` to `w`; Err when fewer bytes came.
fn copy_range(src: &mut std::fs::File, from: u64, len: u64, w: &mut impl std::io::Write) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom};
    src.seek(SeekFrom::Start(from)).map_err(|e| format!("cannot read the file ({e})"))?;
    let n = std::io::copy(&mut src.by_ref().take(len), w).map_err(|e| format!("cannot write the temporary copy ({e})"))?;
    if n != len {
        return Err("the file was cut off while copying".into());
    }
    Ok(())
}

/// Writes the song `path` with the new cover to `tmp`. `path` is only read. `tmp` may be left behind on Err (the caller removes it).
pub fn write_m4a(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
    let ioerr = |e: std::io::Error| format!("cannot read the file ({e})");
    let werr = |e: std::io::Error| format!("cannot write the temporary copy ({e})");
    let mut src = std::fs::File::open(path).map_err(ioerr)?;
    let flen = src.metadata().map_err(ioerr)?.len();
    let top = top_level(&mut src, flen)?;
    if !top.iter().any(|b| &b.ty == b"ftyp") {
        return Err("not a plain MP4 file (no ftyp box)".into());
    }
    if top.iter().any(|b| matches!(&b.ty, b"moof" | b"mfra" | b"sidx")) {
        return Err("fragmented MP4 is not handled".into());
    }
    let moovs: Vec<&Bx> = top.iter().filter(|b| &b.ty == b"moov").collect();
    if moovs.len() != 1 || moovs[0].hdr != 8 {
        return Err("no single moov box with a plain header".into());
    }
    let moov_abs = *moovs[0];
    // only moov is read into memory; `d` holds it alone, so inside it positions start at 0
    let mut d = vec![0u8; moov_abs.e - moov_abs.s];
    src.seek(SeekFrom::Start(moov_abs.s as u64)).map_err(ioerr)?;
    src.read_exact(&mut d).map_err(ioerr)?;
    let moov = Bx { ty: *b"moov", s: 0, hdr: 8, e: d.len() };
    let (ms, me) = (moov.s + 8, moov.e);
    let udta = plain_child(&d, ms, me, b"udta")?.ok_or("no udta box (the file has no tags yet)")?;
    let meta = plain_child(&d, udta.s + 8, udta.e, b"meta")?.ok_or("no meta box")?;
    // meta is normally a full box (4 bytes version / flags before the children); old QuickTime files have none
    let flags: usize = if d.get(meta.s + 16..meta.s + 20) == Some(b"hdlr") {
        4
    } else if d.get(meta.s + 12..meta.s + 16) == Some(b"hdlr") {
        0
    } else {
        return Err("meta box has no hdlr where expected".into());
    };
    let cs = meta.s + 8 + flags;
    let ilst = plain_child(&d, cs, meta.e, b"ilst")?.ok_or("no ilst box")?;

    // new ilst: drop every covr, the new one takes the place of the first dropped one, else it goes to the end
    let new_covr = covr_atom(cover)?;
    let mut ilst_body = Vec::with_capacity(ilst.e - ilst.s + new_covr.len());
    let mut placed = false;
    for c in children(&d, ilst.s + 8, ilst.e)? {
        if &c.ty == b"covr" {
            if !placed {
                ilst_body.extend_from_slice(&new_covr);
                placed = true;
            }
        } else {
            ilst_body.extend_from_slice(&d[c.s..c.e]);
        }
    }
    if !placed {
        ilst_body.extend_from_slice(&new_covr);
    }
    let new_ilst = wrap(b"ilst", &ilst_body)?;
    let mut meta_body = d[meta.s + 8..cs].to_vec();
    meta_body.extend_from_slice(&swap_child(&d, cs, meta.e, b"ilst", &new_ilst)?);
    let new_meta = wrap(b"meta", &meta_body)?;
    let new_udta = wrap(b"udta", &swap_child(&d, udta.s + 8, udta.e, b"meta", &new_meta)?)?;
    let mut new_moov = wrap(b"moov", &swap_child(&d, ms, me, b"udta", &new_udta)?)?;

    let delta = new_moov.len() as i64 - (moov_abs.e - moov_abs.s) as i64;
    // chunk offsets are absolute file offsets: the shift limit is the end of moov in the file
    let pairs = if delta != 0 { shift_offsets(&mut new_moov, delta, moov_abs.e as u64)? } else { Vec::new() };
    let out_len = (flen as i64 + delta) as u64;

    // copy: everything before moov, the new moov, everything behind it (streamed, never held in memory)
    {
        let tf = std::fs::File::create(tmp).map_err(werr)?;
        let mut w = BufWriter::with_capacity(1 << 20, tf);
        copy_range(&mut src, 0, moov_abs.s as u64, &mut w)?;
        w.write_all(&new_moov).map_err(werr)?;
        copy_range(&mut src, moov_abs.e as u64, flen - moov_abs.e as u64, &mut w)?;
        w.flush().map_err(werr)?;
    }

    // the audio must not have moved: the bytes at every shifted chunk offset equal the bytes at the old offset
    if !pairs.is_empty() {
        let mut copy = std::fs::File::open(tmp).map_err(|e| format!("cannot read the temporary copy ({e})"))?;
        if copy.metadata().map_err(ioerr)?.len() != out_len {
            return Err("check failed: the temporary copy has the wrong size".into());
        }
        for (old, new) in pairs {
            if old > flen {
                return Err("check failed: a shifted chunk offset does not point at the same audio bytes".into());
            }
            let len = 16.min(flen - old) as usize;
            if new + len as u64 > out_len {
                return Err("check failed: a shifted chunk offset does not point at the same audio bytes".into());
            }
            let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
            src.seek(SeekFrom::Start(old)).map_err(ioerr)?;
            src.read_exact(&mut a[..len]).map_err(ioerr)?;
            copy.seek(SeekFrom::Start(new)).map_err(ioerr)?;
            copy.read_exact(&mut b[..len]).map_err(ioerr)?;
            if a[..len] != b[..len] {
                return Err("check failed: a shifted chunk offset does not point at the same audio bytes".into());
            }
        }
    }
    Ok(())
}
