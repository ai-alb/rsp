// Moved out of tagread.rs in v1.9zl, no change (same module scope via `include!`). Part: ogg / opus.
/// Reads the packet data of the pages after `next` as one byte stream (picture comments can be skipped without reading).
struct Pg<'a> {
    r: &'a mut Rd,
    next: u64,
    dpos: u64,
    rem: u64,
}

impl Pg<'_> {
    fn page(&mut self) -> Option<()> {
        let h = self.r.get(self.next, 27)?;
        if &h[..4] != b"OggS" {
            return None;
        }
        let ns = h[26] as usize;
        let tbl = self.r.get(self.next + 27, ns)?;
        let dl: u64 = tbl.iter().map(|&x| x as u64).sum();
        self.dpos = self.next + 27 + ns as u64;
        self.rem = dl;
        self.next = self.dpos + dl;
        if self.next > self.r.size {
            return None;
        }
        Some(())
    }
    fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(n.min(65536));
        while out.len() < n {
            if self.rem == 0 {
                self.page()?;
                continue;
            }
            let k = ((n - out.len()) as u64).min(self.rem) as usize;
            let b = self.r.get(self.dpos, k)?;
            out.extend_from_slice(&b);
            self.dpos += k as u64;
            self.rem -= k as u64;
        }
        Some(out)
    }
    fn skip(&mut self, mut n: u64) -> Option<()> {
        while n > 0 {
            if self.rem == 0 {
                self.page()?;
                continue;
            }
            let k = n.min(self.rem);
            self.dpos += k;
            self.rem -= k;
            n -= k;
        }
        Some(())
    }
}

fn ogg(r: &mut Rd) -> Option<Info> {
    let h = r.get(0, 27)?;
    if &h[..4] != b"OggS" {
        return None;
    }
    let ns = h[26] as usize;
    let tbl = r.get(27, ns)?;
    let dl: u64 = tbl.iter().map(|&x| x as u64).sum();
    let ds = 27 + ns as u64;
    let idp = r.get(ds, dl.min(64) as usize)?;
    let (sr, pre, opus, mlen) = if idp.starts_with(b"OpusHead") && idp.len() >= 12 {
        (48000u64, u16::from_le_bytes([idp[10], idp[11]]) as u64, true, 8usize)
    } else if idp.starts_with(b"\x01vorbis") && idp.len() >= 16 {
        (le32(&idp, 12)? as u64, 0u64, false, 7usize)
    } else {
        return None;
    };
    if sr == 0 {
        return None;
    }
    let mut info = Info::default();
    let (mut date, mut year) = (String::new(), String::new());
    {
        let mut pg = Pg { r: &mut *r, next: ds + dl, dpos: 0, rem: 0 };
        let magic = pg.take(mlen)?;
        let ok = if opus { magic == b"OpusTags" } else { magic == b"\x03vorbis" };
        if !ok {
            return None;
        }
        let vl = le32(&pg.take(4)?, 0)? as u64;
        pg.skip(vl)?;
        let n = le32(&pg.take(4)?, 0)?;
        for _ in 0..n.min(2000) {
            let l = le32(&pg.take(4)?, 0)? as u64;
            // read only the start of a comment; a picture (METADATA_BLOCK_PICTURE / COVERART) or anything huge is skipped unread
            let mut c = pg.take(l.min(32) as usize)?;
            let up = c.to_ascii_uppercase();
            if l > 1 << 20 || up.starts_with(b"METADATA_BLOCK_PICTURE=") || up.starts_with(b"COVERART=") {
                pg.skip(l - c.len() as u64)?;
                continue;
            }
            let rest = pg.take((l - c.len() as u64) as usize)?;
            c.extend_from_slice(&rest);
            let s = String::from_utf8_lossy(&c);
            if let Some((k, v)) = s.split_once('=') {
                vorbis_field(k, v, &mut info, &mut date, &mut year);
            }
        }
    }
    finish_year(&mut info, date, year);
    // duration: granule position of the last page
    let n = (65536u64.min(r.size)) as usize;
    let tail = r.get(r.size - n as u64, n)?;
    if tail.len() < 27 {
        return None;
    }
    let mut gran: Option<u64> = None;
    for i in (0..=tail.len() - 27).rev() {
        if &tail[i..i + 4] == b"OggS" {
            let g = u64::from_le_bytes(tail[i + 6..i + 14].try_into().ok()?);
            if g != u64::MAX {
                gran = Some(g);
                break;
            }
        }
    }
    let g = gran?;
    let secs = if opus { g.saturating_sub(pre) as f64 / 48000.0 } else { g as f64 / sr as f64 };
    info.dur = secs as f32;
    Some(info)
}
