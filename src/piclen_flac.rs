// Moved out of piclen.rs in v1.9zl, no change (same module scope via `include!`).
fn flac(r: &mut Reader, res: &mut Tags) -> Result<(), Fail> {
    let mut pos = 4u64;
    for _ in 0..64 {
        let h = r.get(pos, 4, false)?;
        if h.len() < 4 {
            break;
        }
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7f;
        let len = (h[1] as u64) << 16 | (h[2] as u64) << 8 | h[3] as u64;
        let ds = pos + 4;
        if kind == 4 && len < (1 << 20) {
            let d = r.get(ds, len, false)?;
            let p = 4 + le32(&d, 0).ok_or(Fail::Bad)? as usize;
            // only the structure is checked (a damaged comment block makes the file `Bad`); the comment text was decoded here once and never used
            le32(&d, p).ok_or(Fail::Bad)?;
        } else if kind == 6 && res.pic.is_none() {
            res.pic = Some(Ref::new(Kind::Flac, ds, len));
        }
        pos = ds + len;
        if last {
            break;
        }
    }
    Ok(())
}
