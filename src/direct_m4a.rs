// Surgical cover write for M4A (MP4 audio). Builds a temporary copy of the song in which only the `covr` atoms inside
// `moov/udta/meta/ilst` change: every old `covr` atom is dropped, one new `covr` atom (JPEG / PNG) takes the place of the first one
// (else goes to the end of `ilst`), everything else is copied byte for byte. The sizes of `ilst`, `meta`, `udta` and `moov` are fixed.
// When `moov` grows or shrinks and sits before the audio data, every chunk offset in `stco` / `co64` that points behind `moov` is
// shifted by the same amount, and each shifted offset is checked against the original bytes before anything is written.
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
        if size < hdr as u64 || p as u64 + size > e as u64 {
            return Err("a box runs past its parent".into());
        }
        v.push(Bx { ty, s: p, hdr, e: p + size as usize });
        p += size as usize;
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

/// Writes the song `path` with the new cover to `tmp`. `path` is only read. `tmp` may be left behind on Err (the caller removes it).
pub fn write_m4a(path: &Path, tmp: &Path, cover: &Prepared) -> Result<(), String> {
    let d = std::fs::read(path).map_err(|e| format!("cannot read the file ({e})"))?;
    let top = children(&d, 0, d.len())?;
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
    let moov = *moovs[0];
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

    let delta = new_moov.len() as i64 - (moov.e - moov.s) as i64;
    let pairs = if delta != 0 { shift_offsets(&mut new_moov, delta, moov.e as u64)? } else { Vec::new() };

    let mut out = Vec::with_capacity((d.len() as i64 + delta) as usize);
    out.extend_from_slice(&d[..moov.s]);
    out.extend_from_slice(&new_moov);
    out.extend_from_slice(&d[moov.e..]);

    // the audio must not have moved: the bytes at every shifted chunk offset equal the bytes at the old offset
    for (old, new) in pairs {
        let (o, n) = (old as usize, new as usize);
        let len = 16.min(d.len().saturating_sub(o));
        if o > d.len() || n + len > out.len() || d[o..o + len] != out[n..n + len] {
            return Err("check failed: a shifted chunk offset does not point at the same audio bytes".into());
        }
    }
    std::fs::write(tmp, &out).map_err(|e| format!("cannot write the temporary copy ({e})"))
}
