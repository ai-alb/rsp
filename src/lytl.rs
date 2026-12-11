// Lyrics translation by an LLM: "LLM copy" puts the lyrics with a prompt on the clipboard, the answer comes back with
// "LLM paste" or Ctrl+V and is saved as `<song>.tl.lrc` (English lines) and `<song>.gl.lrc` (word = meaning lists), same times
// as the lyric lines. One answer line: `number | English line || word = meaning ; word = meaning`. Included in app.rs.

/// The prompt that goes before the numbered lyric lines. `n` = number of lines, `song` = "title by artist" or empty.
fn ly_tl_prompt(n: usize, song: &str) -> String {
    let mut p = String::from("You translate song lyrics into English and explain every word, for a listener who follows along line by line and learns the language.\n");
    if !song.is_empty() {
        p.push_str(&format!("Song: {song}\n"));
    }
    p.push_str(&format!(
        "Below are {n} lyric lines, each as `number | original line`. The language may be Korean, Japanese, Chinese or another one, and may change from line to line.\n\n\
Rules:\n\
- Answer with exactly {n} lines, numbered 1 to {n}, same numbers, same order. Never merge, split, skip or reorder lines.\n\
- Format of every answer line: number | English line || word = meaning ; word = meaning ; word = meaning\n\
- Translate meaning and feeling, not word by word. Natural English a native speaker would accept as lyrics. Keep tone, slang, imagery. Do not censor or soften.\n\
- Read all lines first and use the whole song as context: who speaks, to whom, tense, pronouns. A sentence that runs over several lines: each line gets its own part that still reads well alone.\n\
- A phrase that repeats (chorus) gets the same English every time.\n\
- Idioms: give the meaning, not the literal words. Names of people and places stay as they are.\n\
- After `||` list the words of the original line, in the order of the line, one `word = meaning` pair for each, separated by ` ; `. Write each word as it stands in the line (original script, no romanization). Particles and endings stay with their word. The meaning is what that word means in this line, in one to three English words, for example `눈물이 = tears` or `食べた = ate`. The same word gets the same meaning every time.\n\
- Leave the whole text empty (for example `7 |`, no `||`) for a line that is only sounds (la la, oh, yeah) or only a name, and for a line that is already fully English. A mixed line gets one full English line and pairs for its non-English words.\n\
- No notes, no explanation, no intro, no outro, no romanization. Never use the characters | or ; inside the English text, a word or a meaning (use a comma instead).\n\
- Put the whole answer in one code block, so it can be copied as is.\n\n"
    ));
    p
}

/// Lines of an LLM answer as `(number, text)`: `1 | text`, also `1. text`, `1: text`, `1) text`, `1 - text`, table rows `| 1 | text |`.
/// Markdown marks around a line are ignored. Text copied from a rendered chat page can hold many answer lines on one line
/// (soft line breaks become spaces): such a line is cut at every `n |` mark.
fn ly_tl_parse(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let l = raw.trim();
        let mut cuts: Vec<usize> = ly_tl_marks(l).into_iter().filter(|&c| c > 0).collect();
        cuts.push(l.len());
        let mut from = 0;
        for c in cuts {
            if let Some(x) = ly_tl_one(&l[from..c]) {
                out.push(x);
            }
            from = c;
        }
    }
    out
}

/// One answer line: the number and the English text after it.
fn ly_tl_one(seg: &str) -> Option<(usize, String)> {
    let l = seg.trim().trim_start_matches(['*', '`', '>', '#', '|', '-', '+', ' ', '\t']);
    let digits = l.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let n = l[..digits].parse::<usize>().ok()?;
    let rest = l[digits..].trim_start_matches([' ', '\t', '|', '.', ':', ')', '-', '*']);
    let rest = rest.trim().trim_end_matches(['*', '`', '|', ' ', '\t']).trim();
    Some((n, rest.to_string()))
}

/// Byte offsets of every `n |` mark in a line (1 to 4 digits at the line start or after a space, then `|`, spaces or `*` between).
fn ly_tl_marks(l: &str) -> Vec<usize> {
    let b = l.as_bytes();
    let mut v = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\t') {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let mut k = j;
            while k < b.len() && matches!(b[k], b' ' | b'\t' | b'*') {
                k += 1;
            }
            // `||` is the divider between the English line and the word list, not the mark of a new answer line
            if j - i <= 4 && k < b.len() && b[k] == b'|' && b.get(k + 1) != Some(&b'|') {
                v.push(i);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    v
}

/// `mm:ss.xx` of an LRC time tag.
fn ly_tl_stamp(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, (cs % 6000) / 100, cs % 100)
}

/// Hash of the lyric lines that went to the LLM. Only compared inside one run of the app.
fn ly_tl_hash(lines: &[(usize, String)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (_, t) in lines {
        t.hash(&mut h);
    }
    h.finish()
}

impl App {
    /// The synced lines that get a translation: `(index in the doc, text)`, without empty lines and the note mark.
    fn ly_tl_lines(&self) -> Vec<(usize, String)> {
        self.ly.doc.synced.iter().enumerate().filter(|(_, l)| !l.1.trim().is_empty() && l.1.trim() != "\u{266a}").map(|(i, l)| (i, l.1.trim().to_string())).collect()
    }

    /// Copies the prompt and one numbered line per lyric line to the clipboard.
    fn ly_tl_copy(&mut self, ctx: &egui::Context) {
        let lines = self.ly_tl_lines();
        if lines.is_empty() {
            self.say("No timed lyrics to copy");
            return;
        }
        let song = self.cur.and_then(|i| self.queue.get(i)).map(|s| match (s.title.trim(), s.artist.trim()) {
            (t, "") => t.to_string(),
            ("", a) => a.to_string(),
            (t, a) => format!("{t} by {a}"),
        }).unwrap_or_default();
        let mut text = ly_tl_prompt(lines.len(), &song.replace(['\r', '\n'], " "));
        for (n, (_, t)) in lines.iter().enumerate() {
            text.push_str(&format!("{} | {}\n", n + 1, t.replace(['\r', '\n', '|'], " ")));
        }
        self.ly.tl_src = self.ly.path.clone().map(|p| (p, ly_tl_hash(&lines)));
        ctx.copy_text(text);
        self.say(&format!("Copied {} lyric lines with the prompt. Paste them into your LLM, copy its answer, then press Ctrl+V here", lines.len()));
    }

    /// Asks the clipboard for the answer of the LLM: the text arrives as a paste event (`ly_tl_watch`).
    fn ly_tl_paste_ask(&mut self, ctx: &egui::Context) {
        self.ly.tl_wait = Some(Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    /// Saves pasted LLM text as the translation and the word lists of the showing song. Returns the number of translated lines and of
    /// lines with a word list. At least half of the lines must be found by their numbers, else nothing is written. A word list that
    /// is missing leaves the translation as the only result (an answer of an older prompt).
    fn ly_tl_apply(&mut self, text: &str) -> Result<(usize, usize), String> {
        let Some(path) = self.ly.path.clone() else { return Err("No song".to_string()) };
        let lines = self.ly_tl_lines();
        if lines.is_empty() {
            return Err("This song has no timed lyrics".to_string());
        }
        // R278: the answer must be for the lyrics that were copied (an answer takes a while: the song may have changed since)
        if let Some((p, h)) = &self.ly.tl_src {
            if *p != path || *h != ly_tl_hash(&lines) {
                return Err("These lyrics are not the ones that were copied. Press LLM copy again for this song".to_string());
            }
        }
        let mut by: std::collections::HashMap<usize, (String, String)> = std::collections::HashMap::new();
        for (n, t) in ly_tl_parse(text) {
            // `English line || word = meaning ; ...`; a chat copy holds the question first and the answer after it: the last text of a number wins (R277)
            let (en, gl) = t.split_once("||").map_or((t.as_str(), ""), |(a, b)| (a, b));
            by.insert(n, (en.trim().trim_end_matches('|').trim().to_string(), gl.trim().trim_start_matches('|').trim().to_string()));
        }
        let mut out = String::new();
        let mut gl_out = String::new();
        let (mut hit, mut gl_hit) = (0, 0);
        let mut same = 0;
        let mut found = 0; // R341: lines the answer numbers, also those left empty on purpose (sounds, names, English lines)
        for (n, (i, orig)) in lines.iter().enumerate() {
            let Some((t, g)) = by.get(&(n + 1)) else { continue };
            found += 1;
            let stamp = ly_tl_stamp(self.ly.doc.synced[*i].0);
            if !t.is_empty() {
                if *t == orig.replace(['\r', '\n', '|'], " ").trim() {
                    same += 1;
                }
                out.push_str(&format!("[{stamp}]{t}\n"));
                hit += 1;
            }
            if g.contains('=') {
                gl_out.push_str(&format!("[{stamp}]{g}\n"));
                gl_hit += 1;
            }
        }
        if found * 2 < lines.len() {
            return Err(format!("Only {found} of {} lines found. Copy the whole answer of the LLM, with the line numbers", lines.len()));
        }
        if hit == 0 && gl_hit == 0 {
            return Err("The answer has no English lines and no word lists".to_string());
        }
        // R277: the clipboard still holds the lyrics copied for the LLM, not its answer
        if hit >= 3 && same * 10 >= hit * 9 {
            return Err("The pasted text is the lyrics themselves, not a translation. Copy the answer of the LLM first".to_string());
        }
        if hit > 0 {
            self.ly_store_tl(&path, &out); // no English line at all (an English song): the translation that is there stays
        }
        if gl_hit > 0 {
            self.ly_store_gl(&path, &gl_out);
        }
        self.ly_reload();
        if hit > 0 && !self.ly.tl_on {
            self.ly.tl_on = true; // the lines would not show otherwise
            self.put("lytr", "1");
        }
        if gl_hit > 0 && !self.ly.gl_on {
            self.ly.gl_on = true;
            self.put("lygl", "1");
        }
        Ok((hit, gl_hit))
    }

    /// The message after `ly_tl_apply`.
    fn ly_tl_report(&mut self, r: Result<(usize, usize), String>) {
        match r {
            Ok((n, 0)) => self.say(&format!("Translation saved: {n} lines")),
            Ok((0, w)) => self.say(&format!("Word lists saved: {w} lines. The answer has no English lines")),
            Ok((n, w)) => self.say(&format!("Translation saved: {n} lines, word lists: {w} lines")),
            Err(m) => self.say(&m),
        }
    }

    /// Once per frame: the answer asked by `LLM paste`, or a Ctrl+V of an LLM answer while the lyrics show.
    fn ly_tl_watch(&mut self, ctx: &egui::Context) {
        let paste = ctx.input(|i| i.events.iter().find_map(|ev| if let egui::Event::Paste(t) = ev { Some(t.clone()) } else { None }));
        if let Some(t0) = self.ly.tl_wait {
            match paste {
                Some(text) => {
                    self.ly.tl_wait = None;
                    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
                    let r = self.ly_tl_apply(&text);
                    self.ly_tl_report(r);
                }
                None if t0.elapsed() > Duration::from_secs(2) => {
                    self.ly.tl_wait = None;
                    self.say("Nothing to paste. Copy the answer of the LLM first.");
                }
                None => ctx.request_repaint_after(Duration::from_millis(100)),
            }
            return;
        }
        let Some(text) = paste else { return };
        let busy = self.help_open || self.lyp.is_some() || self.lyed.is_some() || self.ly_ask.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some();
        if busy || self.ly.doc.synced.is_empty() {
            return;
        }
        // Ctrl+V without a request: only text with numbered answer lines counts, all other text is left to the app. Such an answer is
        // taken out of the input, so a text field with focus (the library search keeps it after a search) does not get it.
        let marked = ly_tl_parse(&text).len() >= 2;
        if !marked {
            return;
        }
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
        let r = self.ly_tl_apply(&text);
        self.ly_tl_report(r);
    }

    /// Menu: the word list under each lyric line on / off.
    fn ly_gl_toggle(&mut self, ctx: &egui::Context) {
        self.ly.gl_on = !self.ly.gl_on;
        self.put("lygl", if self.ly.gl_on { "1" } else { "0" });
        self.say(if self.ly.gl_on { "Lyrics: word list under each line on" } else { "Lyrics: word list under each line off" });
        ctx.request_repaint();
    }

    /// Menu: the English line under each lyric line on / off.
    fn ly_tl_toggle(&mut self, ctx: &egui::Context) {
        self.ly.tl_on = !self.ly.tl_on;
        self.put("lytr", if self.ly.tl_on { "1" } else { "0" });
        self.say(if self.ly.tl_on { "Lyrics: English line under each line on" } else { "Lyrics: English line under each line off" });
        ctx.request_repaint();
    }
}
