// Moved out of tagread.rs in v1.9zl, no change (same module scope via `include!`). Part: flac and Vorbis comment fields (also used by ogg).
/// Repeated artist entries (Vorbis `ARTIST`, M4A `\xa9ART`) are several artists: join with "; " (the app splits on ";"), no repeats.
fn add_artist(info: &mut Info, v: &str) {
    if v.is_empty() {
        return;
    }
    if info.artist.is_empty() {
        info.artist = v.to_string();
    } else if !info.artist.split("; ").any(|a| a == v) {
        info.artist.push_str("; ");
        info.artist.push_str(v);
    }
}

fn vorbis_field(k: &str, v: &str, info: &mut Info, date: &mut String, year: &mut String) {
    let v = v.trim();
    match k.to_ascii_uppercase().as_str() {
        "TITLE" => {
            if info.title.is_empty() {
                info.title = v.to_string();
            }
        }
        "ARTIST" => add_artist(info, v),
        "ALBUM" => {
            if info.album.is_empty() {
                info.album = v.to_string();
            }
        }
        "GENRE" => {
            if info.genre.is_empty() {
                info.genre = v.to_string();
            }
        }
        "TRACKNUMBER" => {
            if info.track == 0 {
                info.track = leading_num(v);
            }
        }
        "DATE" => {
            if date.is_empty() {
                *date = year_of(v);
            }
        }
        "YEAR" => {
            if year.is_empty() {
                *year = year_of(v);
            }
        }
        _ => {}
    }
}

fn finish_year(info: &mut Info, date: String, year: String) {
    info.year = if date.is_empty() { year } else { date };
}

// ---------------------------------------------------------------- FLAC

fn flac(r: &mut Rd) -> Option<Info> {
    if !r.head.starts_with(b"fLaC") {
        return None;
    }
    let mut info = Info::default();
    let (mut date, mut year) = (String::new(), String::new());
    let mut pos = 4u64;
    let mut got_si = false;
    for _ in 0..64 {
        let h = r.get(pos, 4)?;
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let len = (h[1] as u64) << 16 | (h[2] as u64) << 8 | h[3] as u64;
        let ds = pos + 4;
        if ds + len > r.size {
            return None;
        }
        if ty == 0 {
            if len < 18 {
                return None;
            }
            let d = r.get(ds, 18)?;
            let sr = ((d[10] as u64) << 12) | ((d[11] as u64) << 4) | ((d[12] as u64) >> 4);
            let total = (((d[13] & 0x0F) as u64) << 32) | be32(&d, 14)? as u64;
            if sr > 0 && total > 0 {
                info.dur = (total as f64 / sr as f64) as f32;
            }
            got_si = true;
        } else if ty == 4 {
            if len > 4 << 20 {
                return None;
            }
            let d = r.get(ds, len as usize)?;
            let mut p = 0usize;
            let vl = le32(&d, p)? as usize;
            p = p.checked_add(4)?.checked_add(vl)?;
            let n = le32(&d, p)?;
            p += 4;
            for _ in 0..n.min(2000) {
                let l = le32(&d, p)? as usize;
                p += 4;
                let e = p.checked_add(l)?;
                let c = d.get(p..e)?;
                p = e;
                let s = String::from_utf8_lossy(c);
                if let Some((k, v)) = s.split_once('=') {
                    vorbis_field(k, v, &mut info, &mut date, &mut year);
                }
            }
        }
        if last {
            break;
        }
        pos = ds + len;
    }
    if !got_si {
        return None;
    }
    finish_year(&mut info, date, year);
    Some(info)
}

// ---------------------------------------------------------------- MP4 / M4A
