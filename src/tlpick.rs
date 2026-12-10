// "English tags": a list of songs with Korean / Chinese / Japanese titles, albums or artists. Left: the original text, right: the English
// text (editable). The user checks what to write; nothing is written before "Write". Opened from the tag editor (several songs).
// Writing uses `tagedit::write` per song (temp copy, read back, rename). Included in app.rs.

struct TlRow {
    path: String,
    name: String, // file name, for the error lines
    t: String,    // original title
    a: String,    // original album
    ar: String,   // original artist
    et: String,   // English title (editable)
    ea: String,   // English album (editable)
    ear: String,  // English artist (editable)
    ft: bool,     // title field is settled (filled, edited, or nothing to translate)
    fa: bool,
    far: bool,
    st: [u8; 2], // where the English title / album came from: 0 unknown, 1 official (web), 2 machine (ML), 3 typed by hand, 4 LLM
    on: bool,
    llm: bool,       // row made from pasted LLM text: its `show` fields come from the text, whatever the translator says
    show: [bool; 3], // title, album, artist: which fields are shown and written (set at open, the artist one when its lookup settles)
}

struct TlPick {
    rows: Vec<TlRow>,
    save: Option<Receiver<TagDone>>,
    msg: Option<String>,
    touched: bool, // the user checked, unchecked or typed in the list, or the rows came from pasted LLM text
}

/// What would be written for one row: only fields that need translation, have an English text and differ from the original.
fn tlp_edit(r: &TlRow) -> Vec<(ItemKey, Vec<String>)> {
    let mut set = Vec::new();
    let sh = tlp_show(r);
    let et = r.et.trim();
    if sh[0] && !et.is_empty() && et != r.t.trim() {
        set.push((ItemKey::TrackTitle, vec![et.to_string()]));
    }
    let ea = r.ea.trim();
    if sh[1] && !ea.is_empty() && ea != r.a.trim() {
        set.push((ItemKey::AlbumTitle, vec![ea.to_string()]));
    }
    let ear = r.ear.trim();
    if sh[2] && !ear.is_empty() && ear != r.ar.trim() {
        set.push((ItemKey::TrackArtist, vec![ear.to_string()]));
    }
    set
}

/// Which fields of a row are shown and written: title, album, artist. Read from the row: the translator and name locks
/// run once per row (at open, and when the artist lookup settles), not at every use in every frame.
fn tlp_show(r: &TlRow) -> [bool; 3] {
    r.show
}

/// Lines of the LLM answer: `number | artist | album | title`, a trailing ` ?` (the LLM was not sure) is dropped. Returns (number,
/// [artist, album, title]) per line, and how many lines with a `|` could not be used (chatter without a `|` is ignored).
fn tlp_parse_llm(text: &str) -> (Vec<(usize, [String; 3])>, usize) {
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
        let parts: Vec<&str> = l.splitn(4, '|').collect();
        let num = parts[0].trim().trim_start_matches('#').trim_end_matches(|c: char| c == '.' || c == ')').trim().parse::<usize>().ok();
        match (num, parts.len()) {
            (Some(n), 4) => out.push((n, [parts[1].trim().to_string(), parts[2].trim().to_string(), parts[3].trim().to_string()])),
            _ => bad += 1,
        }
    }
    (out, bad)
}

const LLM_PROMPT: &str = "These song tags came out wrong (garbled, romanized or mistranslated). Correct each one to the official English artist, album and title. Keep every line, its number and the format: Number | Artist | Album | Title. If you are not sure, keep the original text and add \" ?\" (a space and a question mark) at the end of the line. Reply with the corrected lines only, no comments, no code block.\n\n";

/// A tag text for one line of the LLM list: no `|`, no line breaks.
fn tlp_clean(s: &str) -> String {
    s.replace('|', "/").replace(['\r', '\n'], " ").trim().to_string()
}

/// True when the artist tag has a name that gets an English text (your name, official name or romanization).
fn tlp_art(s: &str) -> bool {
    crate::roman::english_artist(s).0.is_some()
}

impl App {
    /// Current artist, album and title of each path (None = song not in the library or queue).
    fn tlp_current(&self, paths: &[String]) -> Vec<Option<(String, String, String)>> {
        let want: std::collections::HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
        let mut cur: Vec<Option<(String, String, String)>> = vec![None; paths.len()];
        for s in self.songs.iter().chain(self.queue.iter()) {
            if let Some(&i) = want.get(s.path.as_str()) {
                if cur[i].is_none() {
                    cur[i] = Some((s.artist.clone(), s.album.clone(), s.title.clone()));
                }
            }
        }
        cur
    }

    /// Copies the prompt and one numbered line `number | artist | album | title` per song to the clipboard.
    fn tlp_copy_llm(&mut self, ctx: &egui::Context, paths: &[String]) {
        let cur = self.tlp_current(paths);
        let mut text = String::from(LLM_PROMPT);
        let mut n = 0;
        for (i, c) in cur.iter().enumerate() {
            if let Some((ar, al, ti)) = c {
                text.push_str(&format!("{} | {} | {} | {}\n", i + 1, tlp_clean(ar), tlp_clean(al), tlp_clean(ti)));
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

    /// Opens the list for the lines pasted from the LLM. Err = text for the tag editor, which stays open.
    fn tlp_open_llm(&mut self, ctx: &egui::Context, paths: &[String], text: &str) -> Result<(), String> {
        let (items, mut bad) = tlp_parse_llm(text);
        let cur = self.tlp_current(paths);
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        for (n, f) in items {
            if n == 0 || n > paths.len() || cur[n - 1].is_none() || !seen.insert(n) {
                bad += 1;
                continue;
            }
            let Some((ca, cb, ct)) = cur[n - 1].clone() else { continue };
            let [ear, ea, et] = f;
            let lshow = [!et.is_empty() && et != ct.trim(), !ea.is_empty() && ea != cb.trim(), !ear.is_empty() && ear != ca.trim()];
            if !lshow.iter().any(|x| *x) {
                continue;
            }
            let p = &paths[n - 1];
            let name = Path::new(p).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            rows.push((n, TlRow { path: p.clone(), name, t: ct, a: cb, ar: ca, et, ea, ear, ft: true, fa: true, far: true, st: [4; 2], on: false, llm: true, show: lshow }));
        }
        let skipped = if bad > 0 { format!(", {bad} line{} skipped", if bad == 1 { "" } else { "s" }) } else { String::new() };
        if rows.is_empty() {
            return Err(format!("Nothing to change in the pasted text{skipped}. Expected lines like: 1 | Artist | Album | Title"));
        }
        rows.sort_by_key(|r| r.0);
        let rows: Vec<TlRow> = rows.into_iter().map(|r| r.1).collect();
        if bad > 0 {
            self.say(&format!("{} song{} to change{skipped}", rows.len(), if rows.len() == 1 { "" } else { "s" }));
        }
        self.tlp = Some(TlPick { rows, save: None, msg: Some("Pasted text is not checked. Check the rows you trust, then write.".to_string()), touched: true });
        ctx.request_repaint();
        Ok(())
    }

    /// Opens the list for these songs (only those with a title or album that can be translated).
    fn tlp_open(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        let mut rows = Vec::new();
        // path -> first song in library, then queue (one pass, not one scan per path)
        let mut by_path = std::collections::HashMap::new();
        for s in self.songs.iter().chain(self.queue.iter()) {
            by_path.entry(s.path.as_str()).or_insert(s);
        }
        for p in &paths {
            let Some(s) = by_path.get(p.as_str()).copied() else { continue };
            let (wt, wa, wr) = (crate::trans::wants(&s.title), crate::trans::wants(&s.album), tlp_art(&s.artist));
            if !wt && !wa && !wr {
                continue;
            }
            let name = Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            rows.push(TlRow { path: p.clone(), name, t: s.title.clone(), a: s.album.clone(), ar: s.artist.clone(), et: String::new(), ea: String::new(), ear: String::new(), ft: !wt, fa: !wa, far: !wr, st: [0; 2], on: true, llm: false, show: [wt, wa, wr] });
        }
        if rows.is_empty() {
            self.say("No Korean, Chinese or Japanese titles, albums or artists in these songs");
            return;
        }
        self.tlp = Some(TlPick { rows, save: None, msg: None, touched: false });
        ctx.request_repaint();
    }

    fn tlp_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.tlp.take() else { return };
        // a write that finished
        let res = p.save.as_ref().map(|rx| rx.try_recv());
        match res {
            Some(Ok(done)) => {
                p.save = None;
                if done.ok > 0 {
                    let paths: Vec<String> = p.rows.iter().filter(|r| r.on && !tlp_edit(r).is_empty()).map(|r| r.path.clone()).collect();
                    self.taged_saved(ctx, &paths);
                }
                if done.errs.is_empty() {
                    return;
                }
                p.msg = Some(format!("Saved {} of {} songs. {} failed, first problem: {}", done.ok, done.total, done.errs.len(), done.errs[0]));
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => ctx.request_repaint_after(Duration::from_millis(100)),
            Some(Err(_)) => {
                p.save = None;
                p.msg = Some("The write stopped unexpectedly".to_string());
            }
            None => {}
        }
        // English texts that arrived
        let mut waiting = false;
        for r in p.rows.iter_mut() {
            if !r.ft {
                match crate::trans::ask(&r.t) {
                    Some(en) => {
                        r.et = en;
                        r.ft = true;
                        r.st[0] = if crate::trans::is_official(&r.t) { 1 } else { 2 };
                        if r.st[0] == 2 {
                            r.on = false; // a machine guess is not written until the user checks the row
                        }
                    }
                    None => waiting = true,
                }
            }
            if !r.fa {
                match crate::trans::ask(&r.a) {
                    Some(en) => {
                        r.ea = en;
                        r.fa = true;
                        r.st[1] = if crate::trans::is_official(&r.a) { 1 } else { 2 };
                        if r.st[1] == 2 {
                            r.on = false;
                        }
                    }
                    None => waiting = true,
                }
            }
        }
        for r in p.rows.iter_mut() {
            if !r.far {
                // artist: your name, the official name (waits for the lookup), else the romanization
                let (en, pend) = crate::roman::english_artist(&r.ar);
                if pend {
                    waiting = true;
                } else {
                    r.show[2] = en.is_some(); // same test as `tlp_art`, once the official lookup has answered
                    r.ear = en.unwrap_or_default();
                    r.far = true;
                }
            }
        }
        if waiting {
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        let saving = p.save.is_some();
        let n_write = p.rows.iter().filter(|r| r.on && !tlp_edit(r).is_empty()).count();
        let n_rows = p.rows.len();
        let heights: Vec<f32> = p.rows.iter().map(|r| tlp_show(r).iter().filter(|x| **x).count() as f32 * 40.0 + 8.0).collect();
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(820.0).max(100.0);
        let bh = (screen.height() - 32.0).min(720.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let (mut close, mut do_write, mut toggle_all) = (false, false, false);
        let mut touched = false;
        let amber = egui::Color32::from_rgb(255, 176, 64);
        egui::Area::new(egui::Id::new("tlpick")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            let fl = bx.left() + 18.0;

            // head
            let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
            let cresp = b.interact(cr, egui::Id::new("tlp_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if cresp.hovered() {
                b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
            }
            icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
            if cresp.clicked() {
                close = true;
            }
            let head = format!("{} for {n_rows} song{}", if p.rows.first().is_some_and(|r| r.llm) { "Corrected tags" } else { "English tags" }, if n_rows == 1 { "" } else { "s" });
            let tg = art_line(&b, &head, bold(16.8), egui::Color32::WHITE, bw - 18.0 - 8.0 - 32.0 - 8.0);
            b.painter().galley(egui::pos2(fl, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);

            // footer
            let by = bx.bottom() - 18.0 - 34.0;
            let mut foot_top = by - 12.0;
            if let Some(m) = &p.msg {
                let mg = b.painter().layout(m.clone(), egui::FontId::proportional(12.5), amber, bx.width() - 36.0);
                let mh = mg.size().y;
                b.painter().galley(egui::pos2(fl, by - 8.0 - mh), mg, egui::Color32::WHITE);
                foot_top -= mh + 8.0;
            }
            let cw = lyp_tw(&b, "Close", 13.6) + 42.0;
            let cl = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - cw, by), egui::vec2(cw, 34.0));
            let wl = if saving { "Writing...".to_string() } else { format!("Write {n_write} song{}", if n_write == 1 { "" } else { "s" }) };
            let ww = lyp_tw(&b, &wl, 13.6).max(lyp_tw(&b, "Write 000 songs", 13.6)) + 42.0;
            let wr = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - ww, by), egui::vec2(ww, 34.0));
            let tw = lyp_tw(&b, "Check all / none", 13.6) + 42.0;
            let tr = egui::Rect::from_min_size(egui::pos2(wr.left() - 8.0 - tw, by), egui::vec2(tw, 34.0));
            if lyp_pill(&mut b, "tlp_close", cl, "Close", false, 13.6, !saving).clicked() {
                close = true;
            }
            if lyp_pill(&mut b, "tlp_write", wr, &wl, true, 13.6, n_write > 0 && !saving).clicked() {
                do_write = true;
            }
            if lyp_pill(&mut b, "tlp_all", tr, "Check all / none", false, 13.6, !saving).clicked() {
                toggle_all = true;
            }
            let lw = tr.left() - 12.0 - fl;
            if lw > 80.0 {
                let fg = art_line(&b, "Left: tag now. Right: English, you can edit it. ML = machine guess, starts unchecked. Only checked songs are written.", egui::FontId::proportional(12.5), MUTED, lw);
                b.painter().galley(egui::pos2(fl, by + 17.0 - fg.size().y / 2.0), fg, egui::Color32::WHITE);
            }

            // body
            let top = bx.top() + 56.0;
            let gr = egui::Rect::from_min_max(egui::pos2(fl, top), egui::pos2(bx.right() - 18.0, foot_top));
            if gr.height() <= 40.0 {
                return;
            }
            let mut gb = b.new_child(egui::UiBuilder::new().max_rect(gr));
            gb.set_clip_rect(gr);
            let total: f32 = heights.iter().sum();
            egui::ScrollArea::vertical().id_salt("tlp_sc").auto_shrink([false, false]).show_viewport(&mut gb, |ui, viewport| {
                let w = ui.available_width();
                let (area, _) = ui.allocate_exact_size(egui::vec2(w, total), egui::Sense::hover());
                let ow = ((w - 36.0) * 0.40).max(60.0);
                let mut y = 0.0f32;
                for (i, r) in p.rows.iter_mut().enumerate() {
                    let h = heights[i];
                    if y + h < viewport.min.y - 4.0 || y > viewport.max.y + 4.0 {
                        y += h;
                        continue;
                    }
                    let top = area.top() + y;
                    let cb = egui::Rect::from_min_size(egui::pos2(area.left(), top + 6.0), egui::vec2(24.0, 24.0));
                    if ui.put(cb, egui::Checkbox::without_text(&mut r.on)).changed() {
                        touched = true;
                    }
                    let mut line = 0.0f32;
                    let wants3 = tlp_show(r);
                    for field in 0..3 {
                        let (want, orig, id) = match field {
                            0 => (wants3[0], r.t.clone(), format!("tlp_t{i}")),
                            1 => (wants3[1], r.a.clone(), format!("tlp_a{i}")),
                            _ => (wants3[2], r.ar.clone(), format!("tlp_r{i}")),
                        };
                        if !want {
                            continue;
                        }
                        let ry = top + 4.0 + line * 40.0;
                        let tag = ["Title", "Album", "Artist"][field];
                        let lab = if field < 2 { ["", "official", "ML", "edited", "LLM"][r.st[field] as usize] } else { "" };
                        let head = if lab.is_empty() { tag.to_string() } else { format!("{tag} ({lab})") };
                        let g = art_line(ui, &format!("{head}: {orig}"), egui::FontId::proportional(13.0), MUTED, ow);
                        ui.painter().galley(egui::pos2(area.left() + 32.0, ry + 16.0 - g.size().y / 2.0), g, egui::Color32::WHITE);
                        let fr = egui::Rect::from_min_size(egui::pos2(area.left() + 32.0 + ow + 8.0, ry), egui::vec2((w - 32.0 - ow - 8.0).max(60.0), 32.0));
                        let (text, settled) = match field {
                            0 => (&mut r.et, &mut r.ft),
                            1 => (&mut r.ea, &mut r.fa),
                            _ => (&mut r.ear, &mut r.far),
                        };
                        let before = text.clone();
                        art_field(ui, fr, &id, text, if *settled { "" } else { "waiting for the translator..." });
                        let changed = *text != before;
                        if changed {
                            *settled = true; // typed by hand: the translation must not overwrite it
                            touched = true;
                        }
                        if changed && field < 2 {
                            r.st[field] = 3;
                        }
                        line += 1.0;
                    }
                    ui.painter().hline(area.left()..=area.right(), top + h - 2.0, egui::Stroke::new(1.0, LYP_LINE));
                    y += h;
                }
            });
        });
        if touched || toggle_all {
            p.touched = true;
        }
        if toggle_all {
            let any_off = p.rows.iter().any(|r| !r.on);
            for r in p.rows.iter_mut() {
                r.on = any_off;
            }
        }
        if do_write && !saving {
            let jobs: Vec<(std::path::PathBuf, crate::tagedit::Edit)> =
                p.rows.iter().filter(|r| r.on).map(|r| (std::path::PathBuf::from(&r.path), crate::tagedit::Edit { set: tlp_edit(r) })).filter(|(_, e)| !e.set.is_empty()).collect();
            let names: Vec<String> = p.rows.iter().filter(|r| r.on && !tlp_edit(r).is_empty()).map(|r| r.name.clone()).collect();
            if !jobs.is_empty() {
                let (tx, rx) = channel();
                let c2 = ctx.clone();
                std::thread::spawn(move || {
                    let total = jobs.len();
                    let mut ok = 0;
                    let mut errs = Vec::new();
                    for (i, (path, edit)) in jobs.iter().enumerate() {
                        match crate::tagedit::write(path, edit) {
                            Ok(()) => ok += 1,
                            Err(m) => errs.push(format!("{}: {m}", names.get(i).cloned().unwrap_or_default())),
                        }
                    }
                    let _ = tx.send(TagDone { ok, total, errs });
                    c2.request_repaint();
                });
                p.save = Some(rx);
                p.msg = None;
            }
        }
        if esc_key(ctx, "tlp") {
            close = true;
        }
        if close && !saving {
            let sig: String = p.rows.iter().map(|r| format!("{}{}\u{1}{}\u{1}{}\u{2}", r.on, r.et, r.ea, r.ear)).collect();
            if close_ok(ctx, "tlp", p.touched && p.rows.iter().any(|r| r.on && !tlp_edit(r).is_empty()), sig) {
                return;
            }
            self.say("Checks and edits not written yet. Close again to discard them, or Write.");
        }
        self.tlp = Some(p);
    }
}
