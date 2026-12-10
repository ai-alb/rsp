// Moved out of tagread.rs in v1.9zl, no change (same module scope via `include!`). Part: m4a / mp4.
/// (total size, type, header length) of the atom at `pos`.
fn atom_hdr(r: &mut Rd, pos: u64) -> Option<(u64, [u8; 4], u64)> {
    let h = r.get(pos, 8)?;
    let s32 = be32(&h, 0)? as u64;
    let ty: [u8; 4] = h[4..8].try_into().ok()?;
    let (size, hl) = if s32 == 1 {
        let e = r.get(pos + 8, 8)?;
        (be64(&e, 0)?, 16u64)
    } else if s32 == 0 {
        (r.size.checked_sub(pos)?, 8u64)
    } else {
        (s32, 8u64)
    };
    // (a 64-bit atom size near u64::MAX must not wrap the sum)
    if size < hl || pos.checked_add(size).is_none_or(|e| e > r.size) {
        return None;
    }
    Some((size, ty, hl))
}

/// First child atom `name` between `start` and `end`: (data start, atom end).
fn find_child(r: &mut Rd, start: u64, end: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = start;
    for _ in 0..200 {
        if pos + 8 > end {
            return None;
        }
        let (size, ty, hl) = atom_hdr(r, pos)?;
        if &ty == name {
            return Some((pos + hl, pos + size));
        }
        pos += size;
    }
    None
}

fn mp4(r: &mut Rd) -> Option<Info> {
    if r.head.len() < 8 || &r.head[4..8] != b"ftyp" {
        return None;
    }
    let mut pos = 0u64;
    for _ in 0..64 {
        if pos + 8 > r.size {
            return None;
        }
        let (size, ty, hl) = atom_hdr(r, pos)?;
        if &ty == b"moov" {
            return moov(r, pos + hl, pos + size);
        }
        pos += size;
    }
    None
}

fn moov(r: &mut Rd, start: u64, end: u64) -> Option<Info> {
    let mut info = Info::default();
    let (mds, _) = find_child(r, start, end, b"mvhd")?;
    let d = r.get(mds, 32usize.min((end - mds) as usize))?;
    let (ts, dur) = if d.first() == Some(&1) { (be32(&d, 20)? as u64, be64(&d, 24)?) } else { (be32(&d, 12)? as u64, be32(&d, 16)? as u64) };
    if ts == 0 {
        return None;
    }
    info.dur = (dur as f64 / ts as f64) as f32;
    // tags: moov / udta / meta / ilst (all optional)
    if let Some((us, ue)) = find_child(r, start, end, b"udta") {
        if let Some((ms, me)) = find_child(r, us, ue, b"meta") {
            if let Some((is, ie)) = find_child(r, ms + 4, me, b"ilst") {
                ilst(r, is, ie, &mut info);
            }
        }
    }
    Some(info)
}

fn ilst(r: &mut Rd, start: u64, end: u64, info: &mut Info) {
    let mut pos = start;
    for _ in 0..200 {
        if pos + 8 > end {
            break;
        }
        let Some((size, ty, hl)) = atom_hdr(r, pos) else { break };
        let item = pos;
        pos += size;
        let want = matches!(&ty, b"\xa9nam" | b"\xa9ART" | b"\xa9alb" | b"\xa9gen" | b"\xa9day" | b"gnre" | b"trkn");
        if !want {
            continue;
        }
        let ds = item + hl;
        let Some((dsize, dty, dhl)) = atom_hdr(r, ds) else { continue };
        if &dty != b"data" || dsize < dhl + 8 {
            continue;
        }
        let plen = ((dsize - dhl - 8) as usize).min(2048);
        let Some(p) = r.get(ds + dhl + 8, plen) else { continue };
        let text = || String::from_utf8_lossy(&p).trim().to_string();
        match &ty {
            b"\xa9nam" => {
                if info.title.is_empty() {
                    info.title = text();
                }
            }
            b"\xa9ART" => add_artist(info, &text()),
            b"\xa9alb" => {
                if info.album.is_empty() {
                    info.album = text();
                }
            }
            b"\xa9gen" => {
                if info.genre.is_empty() {
                    info.genre = text();
                }
            }
            b"\xa9day" => {
                if info.year.is_empty() {
                    info.year = year_of(&text());
                }
            }
            b"gnre" => {
                if info.genre.is_empty() && p.len() >= 2 {
                    let n = u16::from_be_bytes([p[0], p[1]]) as usize;
                    if n >= 1 {
                        info.genre = genre_name(n - 1);
                    }
                }
            }
            _ => {
                // trkn: 2 bytes padding, track (2), total (2)
                if info.track == 0 && p.len() >= 4 {
                    info.track = u16::from_be_bytes([p[2], p[3]]) as u32;
                }
            }
        }
    }
}

// ---------------------------------------------------------------- Ogg (Vorbis / Opus)
