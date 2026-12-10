// Moved out of piclen.rs in v1.9zl, no change (same module scope via `include!`).
/// Bytes `off..off+len` of the Ogg comment packet.
fn ogg_read(
    chunks: &[Chunk],
    off: u64,
    len: u64,
    mut get: impl FnMut(u64, u64) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    for c in chunks {
        if c.lo + c.n <= off {
            continue;
        }
        if c.lo >= off + len {
            break;
        }
        let a = c.fo + off.max(c.lo) - c.lo;
        let b = c.fo + (off + len).min(c.lo + c.n) - c.lo;
        out.extend(get(a, b - a)?);
    }
    Ok(out)
}

fn ogg(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut chunks: Vec<Chunk> = Vec::new();
    let (mut pos, mut pk, mut lo) = (0u64, 0u32, 0u64);
    for _ in 0..600 {
        if pk >= 2 || pos + 27 > r.size {
            break;
        }
        let h = r.get(pos, 27 + 255, true)?;
        if h.len() < 27 || &h[..4] != b"OggS" {
            return Ok(());
        }
        let ns = h[26] as usize;
        let mut fo = pos + 27 + ns as u64;
        for s in 0..ns {
            let l = *h.get(27 + s).ok_or(Fail::Bad)? as u64;
            if pk == 1 && l != 0 {
                match chunks.last_mut() {
                    Some(c) if c.fo + c.n == fo => c.n += l,
                    _ => chunks.push(Chunk { lo, fo, n: l }),
                }
                lo += l;
            }
            fo += l;
            if l < 255 {
                pk += 1;
            }
        }
        pos = fo;
    }
    if pk < 2 || lo == 0 {
        return Ok(());
    }
    let rd = |r: &mut Reader, o: u64, l: u64| ogg_read(&chunks, o, l, |a, n| r.get(a, n, false));
    let u32at = |r: &mut Reader, o: u64| -> Result<u64, Fail> { Ok(le32(&rd(r, o, 4)?, 0).ok_or(Fail::Bad)? as u64) };
    let hd = rd(r, 0, 8)?;
    let mut p = if hd == b"OpusTags" {
        8
    } else if hd.len() >= 7 && hd[0] == 3 && &hd[1..7] == b"vorbis" {
        7
    } else {
        return Ok(());
    };
    p += 4 + u32at(r, p)?;
    let cnt = u32at(r, p)?;
    p += 4;
    let mut pic = None;
    for _ in 0..cnt.min(200) {
        if p + 4 > lo {
            break;
        }
        let l = u32at(r, p)?;
        p += 4;
        if p + l > lo {
            break;
        }
        let raw = rd(r, p, l.min(64))?;
        // the `=` is looked up in the bytes: in the lossy text an invalid byte before it grows to 3 bytes and shifts the offset
        if let Some(q) = raw.iter().position(|&b| b == b'=').filter(|&q| q > 0) {
            let skip = q as u64 + 1;
            let key = utf8(&raw[..q]).to_uppercase();
            if key == "METADATA_BLOCK_PICTURE" {
                if pic.is_none() {
                    pic = Some((p + skip, l.saturating_sub(skip)));
                }
            } else {
                let slot = match key.as_str() {
                    "TITLE" => Some(&mut res.title),
                    "ARTIST" => Some(&mut res.artist),
                    "ALBUM" => Some(&mut res.album),
                    "GENRE" => Some(&mut res.genre),
                    _ => None,
                };
                if let Some(slot) = slot {
                    first(slot, || Ok(trim(&utf8(&rd(r, p + skip, l.saturating_sub(skip).min(2048))?))))?;
                }
            }
        }
        p += l;
    }
    res.pic = pic.map(|(off, len)| Ref::new(Kind::Ogg, off, len));
    Ok(())
}
