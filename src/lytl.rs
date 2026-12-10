// Lyrics translation by an LLM: "Copy for LLM" puts the lyrics with a prompt on the clipboard, the answer comes back with
// "Paste translation" or Ctrl+V and is saved as `<song>.tl.lrc` (same times as the lyric lines). Included in app.rs.

const TL_PROMPT: &str = "Translate these song lyric lines into English. Keep every line and its number. Answer only with lines in the format: number | English line. Do not merge, split or skip lines. Leave the English text empty for a line that is only a sound or a name.\n\n";

/// Lines of an LLM answer as `(number, text)`: `1 | text`, also `1. text`, `1: text`, `1) text`, `1 - text`. Markdown marks around a line are ignored.
fn ly_tl_parse(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let l = raw.trim().trim_start_matches(['*', '`', '>', '#', ' ']);
        let digits = l.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || digits > 4 {
            continue;
        }
        let Ok(n) = l[..digits].parse::<usize>() else { continue };
        let rest = l[digits..].trim_start_matches([' ', '\t', '|', '.', ':', ')', '-']);
        let rest = rest.trim().trim_end_matches(['*', '`']).trim();
        out.push((n, rest.to_string()));
    }
    out
}

/// `mm:ss.xx` of an LRC time tag.
fn ly_tl_stamp(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, (cs % 6000) / 100, cs % 100)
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
        let mut text = String::from(TL_PROMPT);
        for (n, (_, t)) in lines.iter().enumerate() {
            text.push_str(&format!("{} | {}\n", n + 1, t.replace(['\r', '\n', '|'], " ")));
        }
        ctx.copy_text(text);
        self.say(&format!("Copied {} lyric lines with the prompt. Paste them into your LLM, copy its answer, then press Ctrl+V here", lines.len()));
    }

    /// Asks the clipboard for the answer of the LLM: the text arrives as a paste event (`ly_tl_watch`).
    fn ly_tl_paste_ask(&mut self, ctx: &egui::Context) {
        self.ly.tl_wait = Some(Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    /// Saves pasted LLM text as the translation of the showing song. Returns the number of translated lines. At least half of the
    /// lines must be found by their numbers, else nothing is written.
    fn ly_tl_apply(&mut self, text: &str) -> Result<usize, String> {
        let Some(path) = self.ly.path.clone() else { return Err("No song".to_string()) };
        let lines = self.ly_tl_lines();
        if lines.is_empty() {
            return Err("This song has no timed lyrics".to_string());
        }
        let mut by: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
        for (n, t) in ly_tl_parse(text) {
            by.entry(n).or_insert(t);
        }
        let mut out = String::new();
        let mut hit = 0;
        for (n, (i, _)) in lines.iter().enumerate() {
            if let Some(t) = by.get(&(n + 1)).filter(|t| !t.is_empty()) {
                out.push_str(&format!("[{}]{}\n", ly_tl_stamp(self.ly.doc.synced[*i].0), t));
                hit += 1;
            }
        }
        if hit * 2 < lines.len() {
            return Err(format!("Only {hit} of {} lines found. Copy the whole answer of the LLM, with the line numbers", lines.len()));
        }
        self.ly_store_tl(&path, &out);
        self.ly_reload();
        if !self.ly.tl_on {
            self.ly.tl_on = true; // the lines would not show otherwise
            self.put("lytr", "1");
        }
        Ok(hit)
    }

    /// Once per frame: the answer asked by `Paste translation`, or a Ctrl+V of an LLM answer while the lyrics show.
    fn ly_tl_watch(&mut self, ctx: &egui::Context) {
        let paste = ctx.input(|i| i.events.iter().find_map(|ev| if let egui::Event::Paste(t) = ev { Some(t.clone()) } else { None }));
        if let Some(t0) = self.ly.tl_wait {
            match paste {
                Some(text) => {
                    self.ly.tl_wait = None;
                    let r = self.ly_tl_apply(&text);
                    match r {
                        Ok(n) => self.say(&format!("Translation saved: {n} lines")),
                        Err(m) => self.say(&m),
                    }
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
        let busy = ctx.egui_wants_keyboard_input() || self.help_open || self.lyp.is_some() || self.lyed.is_some() || self.ly_ask.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some();
        if busy || self.ly.doc.synced.is_empty() {
            return;
        }
        // Ctrl+V without a request: only an answer that clearly fits these lines is used, anything else is ignored
        if let Ok(n) = self.ly_tl_apply(&text) {
            self.say(&format!("Translation saved: {n} lines"));
        }
    }

    /// Menu: the English line under each lyric line on / off.
    fn ly_tl_toggle(&mut self, ctx: &egui::Context) {
        self.ly.tl_on = !self.ly.tl_on;
        self.put("lytr", if self.ly.tl_on { "1" } else { "0" });
        self.say(if self.ly.tl_on { "Lyrics: English line under each line on" } else { "Lyrics: English line under each line off" });
        ctx.request_repaint();
    }
}
