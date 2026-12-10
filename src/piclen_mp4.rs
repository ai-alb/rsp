// Moved out of piclen.rs in v1.9zl, no change (same module scope via `include!`).
struct Atom {
    kind: [u8; 4],
    sz: u64,
    hl: u64,
    pos: u64,
}

fn atom(r: &mut Reader, p: u64) -> io::Result<Option<Atom>> {
    let h = r.get(p, 16, false)?;
    if h.len() < 8 {
        return Ok(None);
    }
    let mut sz = be32(&h, 0).unwrap_or(0) as u64;
    let mut hl = 8;
    if sz == 1 && h.len() >= 16 {
        sz = u64::from_be_bytes(h[8..16].try_into().unwrap());
        hl = 16;
    } else if sz == 0 {
        sz = r.size.saturating_sub(p);
    }
    // an absurd size would overflow the position arithmetic
    sz = sz.min(1 << 50);
    Ok(Some(Atom { kind: [h[4], h[5], h[6], h[7]], sz, hl, pos: p }))
}

fn find(r: &mut Reader, par: &Atom, skip: u64, kind: &[u8; 4]) -> io::Result<Option<Atom>> {
    let mut p = par.pos + par.hl + skip;
    let end = par.pos + par.sz;
    for _ in 0..400 {
        if p + 8 > end {
            break;
        }
        let Some(c) = atom(r, p)? else { return Ok(None) };
        if c.sz < 8 {
            return Ok(None);
        }
        if &c.kind == kind {
            return Ok(Some(c));
        }
        p += c.sz;
    }
    Ok(None)
}

fn mp4(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut moov = None;
    let mut pos = 0u64;
    for _ in 0..64 {
        if pos + 8 > r.size {
            break;
        }
        let Some(c) = atom(r, pos)? else { break };
        if c.sz < 8 {
            break;
        }
        if &c.kind == b"moov" {
            moov = Some(c);
            break;
        }
        pos += c.sz;
    }
    let Some(moov) = moov else { return Ok(()) };
    let Some(udta) = find(r, &moov, 0, b"udta")? else { return Ok(()) };
    let Some(meta) = find(r, &udta, 0, b"meta")? else { return Ok(()) };
    let Some(ilst) = find(r, &meta, 4, b"ilst")? else { return Ok(()) };
    let mut p = ilst.pos + ilst.hl;
    let end = ilst.pos + ilst.sz;
    for _ in 0..200 {
        if p + 8 > end {
            break;
        }
        let Some(it) = atom(r, p)? else { break };
        if it.sz < 8 {
            break;
        }
        if matches!(&it.kind, b"\xa9nam" | b"\xa9ART" | b"\xa9alb" | b"\xa9gen" | b"gnre" | b"covr") {
            if let Some(d) = atom(r, it.pos + it.hl)? {
                if &d.kind == b"data" && d.sz > 16 {
                    let (off, len) = (d.pos + 16, d.sz - 16);
                    match &it.kind {
                        b"covr" => {
                            if res.pic.is_none() {
                                res.pic = Some(Ref { kind: Kind::Raw, off, len });
                            }
                        }
                        b"gnre" => {
                            if res.genre.is_empty() && len >= 2 {
                                let b = r.get(off, 2, false)?;
                                if b.len() >= 2 {
                                    let n = ((b[0] as i64) << 8 | b[1] as i64) - 1;
                                    if n >= 0 {
                                        res.genre = GENRES.get(n as usize).copied().unwrap_or("").to_string();
                                    }
                                }
                            }
                        }
                        _ => {
                            let slot = match &it.kind {
                                b"\xa9nam" => &mut res.title,
                                b"\xa9ART" => &mut res.artist,
                                b"\xa9gen" => &mut res.genre,
                                _ => &mut res.album,
                            };
                            first(slot, || Ok(trim(&utf8(&r.get(off, len.min(2048), false)?))))?;
                        }
                    }
                }
            }
        }
        p += it.sz;
    }
    Ok(())
}
