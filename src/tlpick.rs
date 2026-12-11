// "LLM copy" / "LLM paste" in the tag editor (one or many songs). Copy puts a prompt and one numbered line per song on the clipboard:
// `number | artist | album | title | track | year | genre`. Paste reads the LLM's answer in the same format and writes the changed
// fields straight away (no check list: the user checks the answer in the LLM page). Writing uses `tagedit::write` per song (temp copy,
// read back, rename) on a thread; the result comes back through the tag editor's `save` channel. Included in app.rs.

/// Fields of one LLM line, in line order after the number.
const TLP_FIELDS: usize = 6; // artist, album, title, track, year, genre

/// Tag keys of the fields, same order as `TLP_FIELDS`.
fn tlp_key(f: usize) -> ItemKey {
    [ItemKey::TrackArtist, ItemKey::AlbumTitle, ItemKey::TrackTitle, ItemKey::TrackNumber, ItemKey::RecordingDate, ItemKey::Genre][f]
}

/// Track number as written: the part before a `/`, a number above 0, no leading zeros. "" = none or not a number.
fn tlp_track(s: &str) -> String {
    match s.split('/').next().unwrap_or("").trim().parse::<u32>() {
        Ok(n) if n > 0 => n.to_string(),
        _ => String::new(),
    }
}

/// Year as written: four digits, optionally a date after it (`1999-05-01`). "" = not a year.
fn tlp_year(s: &str) -> String {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() >= 4 && b[..4].iter().all(|c| c.is_ascii_digit()) && b[4..].iter().all(|c| c.is_ascii_digit() || *c == b'-') {
        s.to_string()
    } else {
        String::new()
    }
}

/// One field of the LLM answer, cleaned: a lone `?` (unknown) is empty; track and year must be numbers, else empty.
fn tlp_norm(f: usize, s: &str) -> String {
    let s = s.trim();
    if s == "?" {
        return String::new();
    }
    match f {
        3 => tlp_track(s),
        4 => tlp_year(s),
        _ => s.to_string(),
    }
}

/// Lines of the LLM answer: `number | artist | album | title | track | year | genre` (the older 4-field form
/// `number | artist | album | title` is taken too). A trailing ` ?` (the LLM was not sure) is dropped. Returns (number, fields) per
/// line, and how many lines with a `|` could not be used (chatter without a `|` is ignored).
fn tlp_parse_llm(text: &str) -> (Vec<(usize, [String; TLP_FIELDS])>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    for line in text.lines() {
        let mut l = line.trim();
        if l.is_empty() || l.starts_with("```") || !l.contains('|') {
            continue;
        }
        if l.ends_with(" ?") {
            l = l[..l.len() - 2].trim_end();
        }
        let parts: Vec<&str> = l.split('|').collect(); // a line with more cells than 7 is not used (texts were copied without `|`)
        let num = parts[0].trim().trim_start_matches('#').trim_end_matches(|c: char| c == '.' || c == ')').trim().parse::<usize>().ok();
        match (num, parts.len()) {
            (Some(n), 4) | (Some(n), 7) => {
                let mut f: [String; TLP_FIELDS] = Default::default();
                for (i, p) in parts[1..].iter().enumerate() {
                    f[i] = tlp_norm(i, p);
                }
                out.push((n, f));
            }
            _ => bad += 1,
        }
    }
    (out, bad)
}

const LLM_PROMPT: &str = "These song tags came out wrong (garbled, romanized or mistranslated) or are missing. Correct each one to the official English artist, album and title, and fill in the track number on that album, the release year and the genre. Keep every line, its number and the format: Number | Artist | Album | Title | Track | Year | Genre. Track is a plain number, Year is four digits. Leave a field empty if you do not know it. If you are not sure of a line, keep the original text and add \" ?\" (a space and a question mark) at the end of the line. Reply with the corrected lines only, no comments, no code block.\n\n";

/// A tag text for one line of the LLM list: no `|`, no line breaks.
fn tlp_clean(s: &str) -> String {
    s.replace('|', "/").replace(['\r', '\n'], " ").trim().to_string()
}

/// What to write for one song: fields with a new text that differs from the current one.
fn tlp_edit(cur: &[String; TLP_FIELDS], new: &[String; TLP_FIELDS]) -> Vec<(ItemKey, Vec<String>)> {
    let mut set = Vec::new();
    for f in 0..TLP_FIELDS {
        let n = new[f].trim();
        let c = if f == 3 { tlp_track(&cur[f]) } else { cur[f].trim().to_string() };
        if !n.is_empty() && n != c {
            set.push((tlp_key(f), vec![n.to_string()]));
        }
    }
    set
}

impl App {
    /// Current artist, album, title, track, year and genre of each path (None = song not in the library or queue).
    fn tlp_current(&self, paths: &[String]) -> Vec<Option<[String; TLP_FIELDS]>> {
        let want: std::collections::HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
        let mut cur: Vec<Option<[String; TLP_FIELDS]>> = vec![None; paths.len()];
        for s in self.songs.iter().chain(self.queue.iter()) {
            if let Some(&i) = want.get(s.path.as_str()) {
                if cur[i].is_none() {
                    let track = if s.track > 0 { s.track.to_string() } else { String::new() };
                    cur[i] = Some([s.artist.clone(), s.album.clone(), s.title.clone(), track, s.year.clone(), s.genre.clone()]);
                }
            }
        }
        cur
    }

    /// Copies the prompt and one numbered line `number | artist | album | title | track | year | genre` per song to the clipboard.
    fn tlp_copy_llm(&mut self, ctx: &egui::Context, paths: &[String]) {
        let cur = self.tlp_current(paths);
        let mut text = String::from(LLM_PROMPT);
        let mut n = 0;
        for (i, c) in cur.iter().enumerate() {
            if let Some(f) = c {
                let cells: Vec<String> = f.iter().map(|x| tlp_clean(x)).collect();
                text.push_str(&format!("{} | {}\n", i + 1, cells.join(" | ")));
                n += 1;
            }
        }
        if n == 0 {
            self.say("No songs to copy");
            return;
        }
        ctx.copy_text(text);
        self.say(&format!("Copied the tags of {n} song{} with the prompt. Paste it into your LLM", if n == 1 { "" } else { "s" }));
    }

    /// Writes the fields of the pasted LLM lines that differ from the songs' tags, on a thread; the result arrives through `e.save`.
    /// Err = text for the tag editor (nothing written).
    fn tlp_write_llm(&mut self, ctx: &egui::Context, e: &mut TagEd, text: &str) -> Result<(), String> {
        let (items, mut bad) = tlp_parse_llm(text);
        let cur = self.tlp_current(&e.paths);
        let mut seen = std::collections::HashSet::new();
        let mut jobs: Vec<(std::path::PathBuf, crate::tagedit::Edit)> = Vec::new();
        for (n, f) in items {
            if n == 0 || n > e.paths.len() || !seen.insert(n) {
                bad += 1;
                continue;
            }
            let Some(c) = &cur[n - 1] else {
                bad += 1;
                continue;
            };
            let set = tlp_edit(c, &f);
            if !set.is_empty() {
                jobs.push((std::path::PathBuf::from(&e.paths[n - 1]), crate::tagedit::Edit { set }));
            }
        }
        let skipped = if bad > 0 { format!(", {bad} line{} of the answer skipped", if bad == 1 { "" } else { "s" }) } else { String::new() };
        if jobs.is_empty() {
            return Err(format!("Nothing to change in the pasted text{skipped}. Expected lines like: 1 | Artist | Album | Title | Track | Year | Genre"));
        }
        // the songs written by an earlier Save are not skipped here, and a later Save of typed tags starts fresh (R348)
        e.done.clear();
        e.done_sig = "\u{0}llm".to_string();
        e.llm_note = skipped;
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let total = jobs.len();
            let mut written = Vec::new();
            let mut errs = Vec::new();
            for (path, edit) in &jobs {
                match crate::tagedit::write(path, edit) {
                    Ok(()) => written.push(path.to_string_lossy().into_owned()),
                    Err(m) => {
                        let name = path.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                        errs.push(if total == 1 { m } else { format!("{name}: {m}") });
                    }
                }
            }
            let _ = tx.send((TagDone { ok: written.len(), total, errs }, written));
            c2.request_repaint();
        });
        e.save = Some(rx);
        e.msg = None;
        ctx.request_repaint();
        Ok(())
    }
}
