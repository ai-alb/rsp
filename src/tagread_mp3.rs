// Moved out of tagread.rs in v1.9zl, no change (same module scope via `include!`). Part: mp3 / ID3 (ID3 text, legacy charset repair, mp3 frames, duration).
fn id3_text(d: &[u8]) -> String {
    id3_values(d).into_iter().next().unwrap_or_default()
}

/// All strings of an ID3v2 text frame. ID3v2.4 stores several strings in one frame, each ended by the encoding's terminator.
fn id3_values(d: &[u8]) -> Vec<String> {
    let Some((&e, b)) = d.split_first() else { return Vec::new() };
    let s = match e {
        1 | 2 => utf16(b, e == 2),
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => b.iter().map(|&c| c as char).collect(),
    };
    s.split('\0').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Artist frame: every name, joined with "; " (the app splits artists on ";").
fn id3_artist(d: &[u8]) -> String {
    id3_values(d).join("; ")
}

/// Name for a `TCON` genre reference, the same first genre lofty reads: `17`, `(17)`, `(17)Rock` -> `Rock`, `(RX)` -> `Remix`,
/// `((x` -> the literal `(x`. None: plain text, kept as it is.
fn id3_genre(v: &str) -> Option<String> {
    // escape only for ASCII: other text stays whole for `fix_legacy`
    if let Some(rest) = v.strip_prefix("((").filter(|_| v.is_ascii()) {
        return Some(format!("({rest}"));
    }
    let token = match v.strip_prefix('(') {
        Some(r) => r.split_once(')')?.0,
        None => v,
    };
    match token {
        "RX" => Some("Remix".to_string()),
        "CR" => Some("Cover".to_string()),
        t if t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit()) => {
            crate::piclen::GENRES.get(t.parse::<usize>().ok()?).map(|g| g.to_string())
        }
        _ => None,
    }
}

/// Raw bytes of an ID3v2 text frame in encoding 0 when they are not plain ASCII (candidates for `fix_legacy`).
fn enc0_raw(d: &[u8], multi: bool) -> Option<Vec<u8>> {
    if d.first() != Some(&0) {
        return None;
    }
    let mut b: Vec<u8> = Vec::new();
    for v in d[1..].split(|&c| c == 0).filter(|v| !v.is_empty()) {
        if !b.is_empty() {
            b.extend_from_slice(b"; ");
        }
        b.extend_from_slice(v);
        if !multi {
            break;
        }
    }
    if b.is_ascii() {
        None
    } else {
        Some(b)
    }
}

/// ID3 encoding 0 means ISO-8859-1, but CJK libraries often hold GBK / Big5 / Shift-JIS / EUC-KR bytes there (and some taggers
/// write UTF-8). `legacy` holds the raw bytes of the title / artist / album / genre (1..=4) that are not plain ASCII. Valid UTF-8
/// is taken as UTF-8. The rest of the file is judged as one text (a short name alone is too ambiguous) by `chardetng`; only a
/// CJK multi-byte answer is used, anything else keeps the Latin-1 text. A field that does not decode cleanly keeps Latin-1 too.
fn fix_legacy(info: &mut Info, legacy: &[(u8, Vec<u8>)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if legacy.is_empty() {
        return out;
    }
    let mut rest: Vec<&(u8, Vec<u8>)> = Vec::new();
    for l in legacy {
        match std::str::from_utf8(&l.1) {
            Ok(t) => {
                let t = t.trim().to_string();
                note_fix(&mut out, &l.1, &t);
                set_field(info, l.0, t);
            }
            Err(_) => rest.push(l),
        }
    }
    if rest.is_empty() {
        return out;
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    for (i, l) in rest.iter().enumerate() {
        det.feed(&l.1, i + 1 == rest.len());
    }
    let enc = det.guess(None, chardetng::Utf8Detection::Deny);
    let cjk = [encoding_rs::GBK, encoding_rs::GB18030, encoding_rs::BIG5, encoding_rs::SHIFT_JIS, encoding_rs::EUC_JP, encoding_rs::EUC_KR];
    if !cjk.contains(&enc) {
        return out;
    }
    for l in rest {
        let (t, _) = enc.decode_without_bom_handling(&l.1);
        // an ID3v1 field cut at 30 bytes can end inside a character
        let t = t.trim_end_matches('\u{FFFD}').trim();
        if !t.contains('\u{FFFD}') {
            note_fix(&mut out, &l.1, t);
            set_field(info, l.0, t.to_string());
        }
    }
    out
}

/// Remembers that the raw bytes `raw` (which lofty reads as Latin-1) were repaired to `fixed`: the whole text, and each
/// "; "-separated name when both sides split the same way (lofty keeps several artists as separate items).
fn note_fix(out: &mut Vec<(String, String)>, raw: &[u8], fixed: &str) {
    let from: String = raw.iter().map(|&c| c as char).collect::<String>().trim().to_string();
    if from.is_empty() || from == fixed {
        return;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (from.split("; ").collect(), fixed.split("; ").collect());
    if a.len() == b.len() && a.len() > 1 {
        for (x, y) in a.iter().zip(b.iter()) {
            if !x.is_empty() && x != y {
                out.push((x.to_string(), y.to_string()));
            }
        }
    }
    out.push((from, fixed.to_string()));
}

/// Repairs `tagread` made to the legacy-charset text of an MP3 (ID3 encoding 0 / ID3v1 holding GBK, Shift-JIS, UTF-8 ...). Other
/// tag readers (lofty: song details, tag editor) show the same text through `fixed`, so a song has one spelling everywhere (R179).
pub fn repairs(path: &str) -> Vec<(String, String)> {
    if !path.to_lowercase().ends_with(".mp3") {
        return Vec::new();
    }
    read(path).map(|i| i.fixes).unwrap_or_default()
}

/// `text` as read by lofty, repaired when `repairs` holds a repair for exactly that text.
pub fn fixed(rep: &[(String, String)], text: &str) -> String {
    let t = text.trim();
    match rep.iter().find(|(from, _)| from == t) {
        Some((_, to)) => to.clone(),
        None => text.to_string(),
    }
}

fn set_field(info: &mut Info, which: u8, v: String) {
    match which {
        1 => info.title = v,
        2 => info.artist = v,
        3 => info.album = v,
        _ => info.genre = v,
    }
}

/// Decoded UTF-16 text with terminators kept (`\0`), for frames that hold several strings.
fn utf16(b: &[u8], be_default: bool) -> String {
    let mut be = be_default;
    let mut b = b;
    if b.len() >= 2 {
        if b[0] == 0xFF && b[1] == 0xFE {
            be = false;
            b = &b[2..];
        } else if b[0] == 0xFE && b[1] == 0xFF {
            be = true;
            b = &b[2..];
        }
    }
    let it = b.chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) });
    char::decode_utf16(it).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

fn mp3(r: &mut Rd) -> Option<Info> {
    let mut info = Info::default();
    let mut audio = 0u64;
    let has_v2 = r.head.starts_with(b"ID3");
    let mut legacy: Vec<(u8, Vec<u8>)> = Vec::new();
    if has_v2 {
        let h = r.get(0, 10)?;
        let (ver, flags) = (h[3], h[5]);
        if !(2..=4).contains(&ver) || flags & 0x80 != 0 {
            return None; // unsynchronised or unknown version: lofty
        }
        let tsize = syncsafe(&h[6..10]);
        let end = 10 + tsize;
        if end > r.size {
            return None;
        }
        audio = end + if flags & 0x10 != 0 { 10 } else { 0 };
        id3v2(r, ver, flags, end, &mut info, &mut legacy)?;
    } else if r.size >= 128 {
        // ID3v1 only when there is no ID3v2 (lofty's primary tag is the ID3v2 one)
        let t = r.get(r.size - 128, 128)?;
        if t.starts_with(b"TAG") {
            let f = |a: usize, b: usize| -> String {
                t[a..b].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect::<String>().trim().to_string()
            };
            info.title = f(3, 33);
            info.artist = f(33, 63);
            info.album = f(63, 93);
            for (w, a, b) in [(1u8, 3usize, 33usize), (2, 33, 63), (3, 63, 93)] {
                let raw: Vec<u8> = t[a..b].iter().copied().take_while(|&c| c != 0).collect();
                if !raw.is_ascii() {
                    legacy.push((w, raw));
                }
            }
            info.year = year_of(&f(93, 97));
            if t[125] == 0 && t[126] != 0 {
                info.track = t[126] as u32;
            }
            if t[127] != 255 {
                info.genre = genre_name(t[127] as usize);
            }
        }
    }
    info.fixes = fix_legacy(&mut info, &legacy);
    info.dur = mp3_dur(r, audio)?;
    Some(info)
}

fn id3v2(r: &mut Rd, ver: u8, flags: u8, end: u64, info: &mut Info, legacy: &mut Vec<(u8, Vec<u8>)>) -> Option<()> {
    let mut pos = 10u64;
    if flags & 0x40 != 0 {
        let h = r.get(10, 4)?;
        pos += if ver == 4 { syncsafe(&h) } else { be32(&h, 0)? as u64 + 4 };
    }
    let hl: u64 = if ver == 2 { 6 } else { 10 };
    let (mut tdrc, mut tyer) = (String::new(), String::new());
    let mut frames = 0;
    loop {
        if pos + hl > end {
            break;
        }
        if frames == 400 {
            // names may follow the cap: let lofty read the whole tag
            if info.title.is_empty() || info.artist.is_empty() {
                return None;
            }
            break;
        }
        frames += 1;
        let h = r.get(pos, hl as usize)?;
        if h[0] == 0 {
            break;
        }
        let idl = if ver == 2 { 3 } else { 4 };
        let id = &h[..idl];
        let fs = match ver {
            2 => (h[3] as u64) << 16 | (h[4] as u64) << 8 | h[5] as u64,
            3 => be32(&h, 4)? as u64,
            _ => syncsafe(&h[4..8]),
        };
        let ds = pos + hl;
        if ds + fs > r.size {
            break;
        }
        if fs == 0 {
            pos = ds; // empty frame left by a buggy tagger: more frames follow
            continue;
        }
        let fl = if ver == 2 { 0 } else { h[9] };
        let odd = (ver == 3 && fl & 0xC0 != 0) || (ver == 4 && fl & 0x0F != 0);
        let which = match id {
            b"TIT2" | b"TT2" => 1,
            b"TPE1" | b"TP1" => 2,
            b"TALB" | b"TAL" => 3,
            b"TCON" | b"TCO" => 4,
            b"TRCK" | b"TRK" => 5,
            b"TDRC" => 6,
            b"TYER" | b"TYE" => 7,
            _ => 0,
        };
        if which != 0 {
            if odd {
                return None;
            }
            let d = r.get(ds, (fs as usize).min(2048))?;
            let txt = if which == 2 { id3_artist(&d) } else { id3_text(&d) };
            let unset = match which {
                1 => info.title.is_empty(),
                2 => info.artist.is_empty(),
                3 => info.album.is_empty(),
                4 => info.genre.is_empty(),
                _ => false,
            };
            let genre = if which == 4 { id3_genre(&txt) } else { None };
            if unset && genre.is_none() {
                if let Some(raw) = enc0_raw(&d, which == 2) {
                    legacy.push((which, raw));
                }
            }
            match which {
                1 => {
                    if info.title.is_empty() {
                        info.title = txt;
                    }
                }
                2 => {
                    if info.artist.is_empty() {
                        info.artist = txt;
                    }
                }
                3 => {
                    if info.album.is_empty() {
                        info.album = txt;
                    }
                }
                4 => {
                    if info.genre.is_empty() {
                        info.genre = genre.unwrap_or(txt);
                    }
                }
                5 => {
                    if info.track == 0 {
                        info.track = leading_num(&txt);
                    }
                }
                6 => {
                    if tdrc.is_empty() {
                        tdrc = year_of(&txt);
                    }
                }
                _ => {
                    if tyer.is_empty() {
                        tyer = year_of(&txt);
                    }
                }
            }
        }
        pos = ds + fs;
    }
    info.year = if tdrc.is_empty() { tyer } else { tdrc };
    Some(())
}

struct Hdr {
    ver: u8, // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
    layer: u8,
    br: u32, // kbit/s
    sr: u32,
    mono: bool,
    len: u64,
    spf: u32,
}

fn parse_hdr(b: &[u8]) -> Option<Hdr> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let v = (b[1] >> 3) & 3;
    let l = (b[1] >> 1) & 3;
    if v == 1 || l == 0 {
        return None;
    }
    let bi = (b[2] >> 4) as usize;
    let si = ((b[2] >> 2) & 3) as usize;
    if bi == 0 || bi == 15 || si == 3 {
        return None;
    }
    let pad = ((b[2] >> 1) & 1) as u64;
    let layer = 4 - l;
    const M1L1: [u32; 14] = [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448];
    const M1L2: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const M1L3: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const M2L1: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256];
    const M2L23: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let br = match (v == 3, layer) {
        (true, 1) => M1L1[bi - 1],
        (true, 2) => M1L2[bi - 1],
        (true, _) => M1L3[bi - 1],
        (false, 1) => M2L1[bi - 1],
        (false, _) => M2L23[bi - 1],
    };
    const SR1: [u32; 3] = [44100, 48000, 32000];
    let sr = SR1[si] / if v == 3 { 1 } else if v == 2 { 2 } else { 4 };
    let brb = br as u64 * 1000;
    let len = match layer {
        1 => (12 * brb / sr as u64 + pad) * 4,
        2 => 144 * brb / sr as u64 + pad,
        _ => (if v == 3 { 144 } else { 72 }) * brb / sr as u64 + pad,
    };
    let spf = match layer {
        1 => 384,
        2 => 1152,
        _ => {
            if v == 3 {
                1152
            } else {
                576
            }
        }
    };
    Some(Hdr { ver: v, layer, br, sr, mono: (b[3] >> 6) == 3, len, spf })
}

/// Duration in seconds, the way lofty computes it.
fn mp3_dur(r: &mut Rd, audio: u64) -> Option<f32> {
    if audio + 4 > r.size {
        return None;
    }
    let n = (16384u64.min(r.size - audio)) as usize;
    let buf = r.get(audio, n)?;
    // first frame: a valid header whose successor is also a valid header (or the end of the file)
    let mut found: Option<(u64, Hdr)> = None;
    let mut i = 0usize;
    while i + 4 <= buf.len() {
        if buf[i] == 0xFF {
            if let Some(h) = parse_hdr(&buf[i..i + 4]) {
                let at = audio + i as u64;
                let next = at + h.len;
                let ok = if next + 4 <= r.size {
                    let nb = r.get(next, 4)?;
                    parse_hdr(&nb).is_some_and(|n2| n2.ver == h.ver && n2.layer == h.layer && n2.sr == h.sr)
                } else {
                    true
                };
                if ok {
                    found = Some((at, h));
                    break;
                }
            }
        }
        i += 1;
    }
    let (first, h) = found?;
    let side: u64 = if h.ver == 3 {
        if h.mono {
            17
        } else {
            32
        }
    } else if h.mono {
        9
    } else {
        17
    };
    // Xing / Info (frames and bytes both present) or VBRI
    let mut vbr: Option<(bool, u32, u32)> = None; // (is Info = CBR, frames, bytes)
    let xp = first + 4 + side;
    if xp + 16 <= r.size {
        let x = r.get(xp, 16)?;
        if &x[..4] == b"Xing" || &x[..4] == b"Info" {
            if x[7] & 3 == 3 {
                vbr = Some((&x[..4] == b"Info", be32(&x, 8)?, be32(&x, 12)?));
            }
        }
    }
    let vp = first + 4 + 32;
    if vbr.is_none() && vp + 18 <= r.size {
        let x = r.get(vp, 18)?;
        if &x[..4] == b"VBRI" {
            vbr = Some((false, be32(&x, 14)?, be32(&x, 10)?));
        }
    }
    if let Some((_, frames, bytes)) = vbr {
        if frames > 0 && bytes > 0 && h.sr > 0 {
            let ms = (h.spf as u64 * 1000 * frames as u64 + h.sr as u64 / 2) / h.sr as u64;
            return Some(ms as f32 / 1000.0);
        }
    }
    // no usable VBR header: stream length / bitrate of the first frame (stream ends before a trailing ID3v1)
    let mut end = r.size;
    if end >= 128 && r.get(end - 128, 3)? == b"TAG" {
        end -= 128;
    }
    if end <= first || h.br == 0 {
        return None;
    }
    let bits = (end - first) * 8;
    let ms = (bits + h.br as u64 / 2) / h.br as u64;
    Some(ms as f32 / 1000.0)
}

// ---------------------------------------------------------------- Vorbis comments (flac, ogg)
