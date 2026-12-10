// Moved out of piclen.rs in v1.9zl, no change (same module scope via `include!`).
fn id3(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let h = r.get(0, 14, false)?;
    if h.len() < 14 {
        return Err(Fail::Bad);
    }
    let (ver, flags) = (h[3], h[5]);
    if !(2..=4).contains(&ver) || flags & 0x80 != 0 {
        return Err(Fail::Slow);
    }
    let mut pos = 10u64;
    let end = (10 + syncsafe(&h[6..10])).min(r.size);
    if flags & 0x40 != 0 {
        pos += if ver == 4 { syncsafe(&h[10..14]) } else { be32(&h, 10).ok_or(Fail::Bad)? as u64 + 4 };
    }
    let hl = if ver == 2 { 6 } else { 10 };
    for _ in 0..300 {
        if pos + hl > end {
            break;
        }
        let h = r.get(pos, hl, false)?;
        if (h.len() as u64) < hl || h[0] == 0 {
            break;
        }
        let idl = if ver == 2 { 3 } else { 4 };
        let id: Vec<u8> = h[..idl].iter().copied().filter(|&c| c != 0).collect();
        let fs = match ver {
            2 => (h[3] as u64) << 16 | (h[4] as u64) << 8 | h[5] as u64,
            3 => be32(&h, 4).ok_or(Fail::Bad)? as u64,
            _ => syncsafe(&h[4..8]),
        };
        let ds = pos + hl;
        let fl = if ver == 2 { 0 } else { h[9] };
        let odd = (ver == 3 && fl & 0xC0 != 0) || (ver == 4 && fl & 0x0F != 0);
        if fs == 0 || ds + fs > r.size {
            break;
        }
        let slot = match id.as_slice() {
            b"TIT2" | b"TT2" => Some(&mut res.title),
            b"TPE1" | b"TP1" => Some(&mut res.artist),
            b"TALB" | b"TAL" => Some(&mut res.album),
            b"TCON" | b"TCO" => Some(&mut res.genre),
            other => {
                if (other == b"APIC" || other == b"PIC") && !odd && res.pic.is_none() && fs > 16 {
                    res.pic = Some(Ref::new(if ver == 2 { Kind::Pic2 } else { Kind::Apic }, ds, fs));
                }
                None
            }
        };
        if let (Some(slot), false) = (slot, odd) {
            first(slot, || Ok(decode_text(&r.get(ds, fs.min(2048), false)?)))?;
        }
        pos = ds + fs;
    }
    Ok(())
}
