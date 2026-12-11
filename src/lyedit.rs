// The lyrics editor (HTML #ed): covers the right pane, paste / type lyrics or press "Stamp line" while the song plays to time each line.
// Included in app.rs.

const LYED_BG: egui::Color32 = egui::Color32::from_rgb(16, 16, 16); // #101010

struct LyEd {
    path: String,
    title: String,
    text: String,
    orig: String,     // the text when the editor opened (what is on disk): differs = unsaved edits
    area: egui::Rect, // the right pane of this frame (set by lyrics_pane)
    right: f32,       // right limit of the title (left edge of the pane switch)
    seen: bool,       // lyrics_pane ran this frame; without it the editor closes
    focus: bool,      // put the cursor into the box (first frame)
    stamp: bool,      // stamp the cursor line before the box is drawn
    follow: bool,     // scroll the cursor into view
}

/// Unsaved text of an editor that had to close (the lyrics pane went away): path and text. `lyed_open` of the same song restores it.
static LYED_KEEP: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// `[mm:ss.xx]` in front of the cursor's line (replacing stamps already there); returns the new cursor (char index).
fn lyed_stamp(text: &mut String, cursor: usize, secs: f64) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let p = cursor.min(chars.len());
    let s = chars[..p].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let e = chars[p..].iter().position(|&c| c == '\n').map_or(chars.len(), |i| p + i);
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    let ts = format!("[{:02}:{:02}.{:02}]", cs / 6000, cs % 6000 / 100, cs % 100);
    let line: String = chars[s..e].iter().collect();
    static STAMPS: std::sync::OnceLock<Option<regex::Regex>> = std::sync::OnceLock::new();
    let re = STAMPS.get_or_init(|| regex::Regex::new(r"^(\s*\[\d+:\d+(?:\.\d+|:\d{2})?\])+\s*").ok());
    let line = match re {
        Some(r) => r.replace(&line, "").into_owned(),
        None => line,
    };
    let new_line = format!("{ts}{line}");
    let mut out: Vec<char> = chars[..s].to_vec();
    out.extend(new_line.chars());
    out.extend(chars[e..].iter());
    let mut pos = s + new_line.chars().count();
    if out.get(pos) == Some(&'\n') {
        pos += 1;
    } else if pos >= out.len() {
        out.push('\n');
        pos = out.len();
    }
    *text = out.into_iter().collect();
    pos
}

/// Writes `file` through a temp file (`<file>.rsmus-tmp`): bytes flushed to disk, then rename. A crash, a power loss or a full disk
/// cannot leave a cut or empty file (R259). True when the file is written. The temp file is removed on failure.
fn write_synced(file: &std::path::Path, text: &str) -> bool {
    use std::io::Write;
    let tmp = file.with_extension("lrc.rsmus-tmp");
    let done = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f); // closed before the rename
        std::fs::rename(&tmp, file)
    })()
    .is_ok();
    if !done {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Writes `<song>.lrc` (see `write_synced`). True when the file is written.
/// File calls only (no `self`): the bulk lookup runs it on its worker threads.
fn ly_file_write(path: &str, text: &str) -> bool {
    write_synced(&std::path::Path::new(path).with_extension("lrc"), text)
}

/// A lyrics file write for the writer thread (R327): the flush to disk never runs on the UI thread.
enum LyWriteJob {
    /// `<song>.lrc`; `kind` is the word for the status line.
    Lrc { path: String, text: String, kind: String },
    /// `<song>.<ext>` (translation or word list) and the database key `<key>:<path>`.
    Side { path: String, ext: String, key: String, text: String },
}

struct LyDone {
    job: LyWriteJob,
    filed: bool,
}

fn ly_run_job(job: LyWriteJob) -> LyDone {
    let filed = match &job {
        LyWriteJob::Lrc { path, text, .. } => ly_file_write(path, text),
        LyWriteJob::Side { path, ext, text, .. } => write_synced(&std::path::Path::new(path).with_extension(ext.as_str()), text),
    };
    LyDone { job, filed }
}

/// One thread that writes lyrics files in the order they were asked for. The app waits for it at exit (`Drop`).
struct LyWriter {
    tx: Option<std::sync::mpsc::Sender<LyWriteJob>>,
    rx: Receiver<LyDone>,
    thread: Option<std::thread::JoinHandle<()>>,
    pending: usize, // jobs sent whose answer has not been taken yet
}

impl LyWriter {
    /// Without the thread (it did not start) `ly_submit` writes on the caller's thread as before.
    fn new() -> Self {
        let (jtx, jrx) = channel::<LyWriteJob>();
        let (dtx, drx) = channel::<LyDone>();
        let run = move || {
            while let Ok(job) = jrx.recv() {
                if dtx.send(ly_run_job(job)).is_err() {
                    break;
                }
                if let Some(c) = LY_CTX.get() {
                    rp(c); // the answer is applied at the next frame
                }
            }
        };
        match std::thread::Builder::new().name("lrc-write".into()).spawn(run) {
            Ok(t) => Self { tx: Some(jtx), rx: drx, thread: Some(t), pending: 0 },
            Err(_) => Self { tx: None, rx: drx, thread: None, pending: 0 },
        }
    }
}

impl Drop for LyWriter {
    fn drop(&mut self) {
        self.tx = None; // ends the thread's loop once the queued writes are done
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl App {
    /// Edit lyrics / Add lyrics: for the song that is loaded.
    fn lyed_open(&mut self) {
        self.ly_write_wait(); // a Save that is still being written must be read back, not the old file
        let Some(s) = self.cur.and_then(|i| self.queue.get(i)).cloned() else { return };
        let stem = std::path::Path::new(&s.path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let title = if s.title.is_empty() { stem } else { s.title.clone() };
        // the same rule as the pane: a newer `.lrc` file beats the database copy
        let dbv = self.ly_db_copy(&s.path);
        let orig = crate::lyrics::read_text(&s.path, dbv).replace("\r\n", "\n");
        let mut text = orig.clone();
        // the draft of another song stays kept (R257)
        let kept = LYED_KEEP.lock().ok().and_then(|mut g| if g.as_ref().is_some_and(|(p, _)| *p == s.path) { g.take() } else { None });
        let mut restored = false;
        if let Some((_, t)) = kept {
            if t != orig {
                text = t;
                restored = true;
            }
        }
        self.lyed = Some(LyEd { path: s.path.clone(), title, text, orig, area: egui::Rect::NOTHING, right: 0.0, seen: true, focus: true, stamp: false, follow: false });
        if restored {
            self.say("Unsaved lyrics from before are back. Save to keep them.");
        }
    }

    /// Sends a file write to the writer thread; its answer is applied by `ly_write_poll`.
    fn ly_submit(&mut self, job: LyWriteJob) {
        let back = match self.lyw.tx.as_ref() {
            Some(tx) => tx.send(job).err().map(|e| e.0),
            None => Some(job),
        };
        match back {
            None => self.lyw.pending += 1,
            Some(job) => {
                let d = ly_run_job(job); // no writer thread: written here
                self.ly_finish(d);
            }
        }
    }

    /// Once per frame: applies the answers of the writer thread.
    fn ly_write_poll(&mut self) {
        while self.lyw.pending > 0 {
            match self.lyw.rx.try_recv() {
                Ok(d) => {
                    self.lyw.pending -= 1;
                    self.ly_finish(d);
                }
                Err(_) => break,
            }
        }
    }

    /// Waits until every file write sent so far is done and applied: a delete must not run before a write that was asked for earlier.
    fn ly_write_wait(&mut self) {
        while self.lyw.pending > 0 {
            match self.lyw.rx.recv() {
                Ok(d) => {
                    self.lyw.pending -= 1;
                    self.ly_finish(d);
                }
                Err(_) => self.lyw.pending = 0,
            }
        }
    }

    /// A file write is done: database, flags, pane and the status line.
    fn ly_finish(&mut self, d: LyDone) {
        match d.job {
            LyWriteJob::Lrc { path, text, kind } => {
                self.ly_write_done(&path, &text, d.filed);
                let file = std::path::Path::new(&path).with_extension("lrc");
                let msg = if d.filed {
                    format!("{kind} saved as {} next to the song", file.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default())
                } else {
                    format!("{kind} saved in the app database (the .lrc file could not be written, folder read-only?)")
                };
                self.say(&msg);
            }
            LyWriteJob::Side { path, key, text, .. } => {
                self.put(&format!("{key}:{path}"), if d.filed { "" } else { text.as_str() });
                if self.ly.path.as_deref() == Some(path.as_str()) {
                    self.ly_reload(); // the pane may have read the old file before the write ended
                }
            }
        }
    }

    /// Second half of the lyrics write: database, flag and refresh. No file call, so it is safe on the UI thread.
    fn ly_write_done(&mut self, path: &str, text: &str, filed: bool) {
        let key = format!("lrc:{path}");
        self.put(&key, if filed { "" } else { text });
        // when the text went to the database: when (an .lrc file that is newer than this wins again, `ly_db_copy`)
        let stamp = if filed { String::new() } else { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()).to_string() };
        self.put(&format!("lrct:{path}"), &stamp);
        self.ly_flag(path, true);
        self.ly_refresh(path);
    }

    /// Writes `<song>.lrc` on the writer thread (the app database when the folder is read-only); the status line comes when it ends.
    fn ly_store(&mut self, path: &str, text: &str, kind: &str) {
        self.ly_submit(LyWriteJob::Lrc { path: path.to_string(), text: text.to_string(), kind: kind.to_string() });
    }

    /// Writes `<song>.tl.lrc` (the app database when the folder is read-only). Empty text removes the translation.
    /// Returns false when the file of a translation to remove could not be deleted (it comes back on the next load).
    fn ly_store_tl(&mut self, path: &str, tl: &str) -> bool {
        self.ly_store_side(path, "tl.lrc", "tlrc", tl)
    }

    /// Writes `<song>.gl.lrc` (the app database when the folder is read-only). Empty text removes the word list.
    fn ly_store_gl(&mut self, path: &str, gl: &str) -> bool {
        self.ly_store_side(path, "gl.lrc", "glrc", gl)
    }

    /// `ly_store_tl` / `ly_store_gl`: the side file `<song>.<ext>` and its database copy `<key>:<path>`.
    fn ly_store_side(&mut self, path: &str, ext: &str, key: &str, tl: &str) -> bool {
        let file = std::path::Path::new(path).with_extension(ext);
        if tl.is_empty() {
            self.ly_write_wait(); // an earlier write of this file must end first
            let gone = !file.exists() || std::fs::remove_file(&file).is_ok();
            self.put(&format!("{key}:{path}"), "");
            return gone;
        }
        // temp + flush + rename (R259) on the writer thread; the database copy is set when it ends
        self.ly_submit(LyWriteJob::Side { path: path.to_string(), ext: ext.to_string(), key: key.to_string(), text: tl.to_string() });
        true
    }

    /// Blank text in the editor = no lyrics any more (HTML saveEd): the .lrc file and the database copy go.
    fn ly_remove(&mut self, path: &str) {
        self.ly_write_wait();
        let tl_gone = self.ly_store_tl(path, "");
        let gl_gone = self.ly_store_gl(path, "");
        let file = std::path::Path::new(path).with_extension("lrc");
        let gone = !file.exists() || std::fs::remove_file(&file).is_ok();
        self.put(&format!("lrc:{path}"), "");
        // a file that could not be deleted is read again on the next load: the song still has lyrics
        if gone {
            self.ly_flag(path, false);
        }
        self.ly_refresh(path);
        self.say(if gone && tl_gone && gl_gone { "Lyrics removed" } else { "Could not delete a lyrics file (read-only folder?)" });
    }

    /// The song's lyrics flag (library rows, " \u{b7} lyrics" in the second line) in the database and in memory.
    fn ly_flag(&mut self, path: &str, on: bool) {
        let _ = self.db.execute("UPDATE songs SET lrc=?2 WHERE path=?1", rusqlite::params![path, on as i32]);
        for s in self.songs.iter_mut().chain(self.queue.iter_mut()) {
            if s.path == path && s.lrc != on {
                Arc::make_mut(s).lrc = on;
            }
        }
    }

    /// Reloads the pane when the saved song is the one that is showing.
    fn ly_refresh(&mut self, path: &str) {
        if self.ly.path.as_deref() == Some(path) {
            self.ly_reload();
            self.ly.off = 0.0;
            self.ly.req = Some(0.0);
            self.ly.center = true;
            self.ly.user_t = -10.0;
        }
    }

    fn lyed_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.lyed.take() else { return };
        // R256: the editor belongs to the song it opened for; stamps and Save must never go to another song
        let moved = self.cur.and_then(|i| self.queue.get(i)).map_or(true, |s| s.path != e.path);
        if !std::mem::take(&mut e.seen) || moved {
            // the lyrics pane is not showing, or another song plays: the editor closes; unsaved text waits for the next "Edit lyrics" of this song
            let unsaved = e.text.replace("\r\n", "\n") != e.orig;
            if unsaved {
                if let Ok(mut g) = LYED_KEEP.lock() {
                    *g = Some((e.path.clone(), e.text.clone()));
                }
                if moved {
                    self.say("Lyrics editor closed: the song changed. Unsaved text comes back with Edit lyrics of that song");
                }
            }
            return;
        }
        let r = e.area;
        if r.width() < 40.0 || r.height() < 40.0 {
            self.lyed = Some(e);
            return;
        }
        let secs = self.engine.as_ref().map_or(0.0, |x| x.position());
        let fid = egui::Id::new("lyed_text");
        let (k_stamp, k_save) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter), i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)));
        let k_esc = esc_key(ctx, "lyed"); // not while CJK typing is composing
        let mut act = self.lyed_prep(ctx, &mut e, secs, fid, k_stamp, k_save, k_esc);
        act = self.lyed_draw(ctx, &mut e, r, fid, act);
        self.lyed_act(ctx, e, act);
    }

    /// Editor keys of this frame: stamp the cursor line, first-frame focus. Returns the action: 1 save, 2 stamp, 3 download, 4 cancel, 0 none.
    fn lyed_prep(&mut self, ctx: &egui::Context, e: &mut LyEd, secs: f64, fid: egui::Id, k_stamp: bool, k_save: bool, k_esc: bool) -> u8 {
        if k_stamp {
            e.stamp = true;
        }
        if e.stamp {
            e.stamp = false;
            let cur = egui::TextEdit::load_state(ctx, fid).and_then(|s| s.cursor.char_range()).map_or(0, |c| c.primary.index.min(c.secondary.index).into());
            let pos = lyed_stamp(&mut e.text, cur, secs);
            let mut st = egui::TextEdit::load_state(ctx, fid).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(pos))));
            st.store(ctx, fid);
            ctx.memory_mut(|m| m.request_focus(fid));
            e.follow = true;
        }
        if e.focus {
            e.focus = false;
            let mut st = egui::TextEdit::load_state(ctx, fid).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
            st.store(ctx, fid);
            ctx.memory_mut(|m| m.request_focus(fid));
        }

        let mut act: u8 = 0; // 1 save, 2 stamp, 3 download, 4 cancel
        if k_save {
            act = 1;
        } else if k_esc {
            act = 4;
        }
        act
    }

    /// The editor box: title, buttons, text area. Returns `act` (changed by a button click).
    fn lyed_draw(&mut self, ctx: &egui::Context, e: &mut LyEd, r: egui::Rect, fid: egui::Id, mut act: u8) -> u8 {
        let mono = egui::FontFamily::Name("ly-mono".into());
        egui::Area::new(egui::Id::new("lyed")).order(egui::Order::Middle).fixed_pos(r.min).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(r);
            ui.allocate_rect(r, egui::Sense::click_and_drag()); // nothing below the editor gets clicks
            ui.painter().rect_filled(r, 0.0, LYED_BG);

            // title: "Lyrics · title", 700, one line with an ellipsis
            let mut j = egui::text::LayoutJob::default();
            j.wrap.max_width = (e.right.min(r.right()) - 14.0 - (r.left() + 14.0)).max(40.0);
            j.wrap.max_rows = 1;
            j.wrap.break_anywhere = true;
            j.wrap.overflow_character = Some('\u{2026}');
            j.append(&format!("Lyrics \u{b7} {}", e.title), 0.0, egui::TextFormat { font_id: bold(16.0), color: egui::Color32::WHITE, line_height: Some(24.0), ..Default::default() });
            let g = ui.painter().layout_job(j);
            ui.painter().galley(egui::pos2(r.left() + 14.0, r.top() + 14.0), g, egui::Color32::WHITE);

            // buttons (flex-wrap: the tip drops to a second row when it does not fit)
            let tip = "Tip: play the song, then Stamp (Ctrl+Enter) on each line.";
            let tipg = ui.painter().layout_no_wrap(tip.to_string(), egui::FontId::proportional(12.0), MUTED);
            let svw = lyp_tw(ui, "Save", 12.8) + 36.0;
            let widths = [lyp_tw(ui, "Stamp line", 12.8) + 28.0, lyp_tw(ui, "Download .lrc", 12.8) + 28.0, lyp_tw(ui, "Cancel", 12.8) + 28.0];
            let row_w = svw + widths.iter().map(|w| 8.0 + w).sum::<f32>() + 8.0 + tipg.size().x;
            let wrapped = row_w > r.width() - 28.0;
            let rows_h = if wrapped { 31.0 + 8.0 + 18.0 } else { 31.0 };
            let top_btn = r.bottom() - 14.0 - rows_h;
            let mut x = r.left() + 14.0;
            if lyp_pill(ui, "lyed_save", egui::Rect::from_min_size(egui::pos2(x, top_btn), egui::vec2(svw, 31.0)), "Save", true, 12.8, true).clicked() {
                act = 1;
            }
            x += svw + 8.0;
            const IDS: [&str; 3] = ["lyed_b0", "lyed_b1", "lyed_b2"];
            for (i, (label, w)) in ["Stamp line", "Download .lrc", "Cancel"].iter().zip(widths).enumerate() {
                let rr = egui::Rect::from_min_size(egui::pos2(x, top_btn + 0.5), egui::vec2(w, 30.0));
                let resp = lyp_pill(ui, IDS[i], rr, label, false, 12.8, true);
                if i == 0 {
                    resp.clone().tip("Ctrl+Enter");
                }
                if resp.clicked() {
                    act = [2, 3, 4][i];
                }
                x += w + 8.0;
            }
            let tip_pos = if wrapped { egui::pos2(r.left() + 14.0, top_btn + 31.0 + 8.0) } else { egui::pos2(x, top_btn + (31.0 - tipg.size().y) / 2.0) };
            ui.painter().galley_with_override_text_color(tip_pos, tipg, egui::Color32::from_white_alpha(191));

            // the box: rgba(0,0,0,.3), radius 6, padding 12, green border while focused
            let bx = egui::Rect::from_min_max(egui::pos2(r.left() + 14.0, r.top() + 14.0 + 24.0 + 10.0), egui::pos2(r.right() - 14.0, top_btn - 10.0));
            if bx.height() > 30.0 {
                let focused = ui.ctx().memory(|m| m.has_focus(fid));
                ui.painter().rect_filled(bx, 6.0, egui::Color32::from_black_alpha(77));
                ui.painter().rect_stroke(bx, 6.0, egui::Stroke::new(1.0, if focused { ACCENT } else { egui::Color32::TRANSPARENT }), egui::StrokeKind::Inside);
                let inner = bx.shrink(12.0);
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                c.set_clip_rect(inner);
                let mut sa = egui::ScrollArea::vertical().id_salt("lyed_scroll").auto_shrink(false);
                if let Some(v) = self.ed_sc.pre(ctx, None) {
                    sa = sa.vertical_scroll_offset(v);
                }
                let over = self.ed_sc.over();
                let sout = sa.show(&mut c, |ui| {
                  ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
                    let out = egui::TextEdit::multiline(&mut e.text)
                        .id(fid)
                        .frame(egui::Frame::NONE)
                        .font(egui::FontId::new(15.2, mono))
                        .text_color(egui::Color32::WHITE)
                        .hint_text(egui::RichText::new("Paste lyrics here. For synced lyrics put [mm:ss.xx] before each line.").color(egui::Color32::from_white_alpha(100)))
                        .desired_width(f32::INFINITY)
                        .min_size(egui::vec2(inner.width(), inner.height()))
                        .show(ui);
                    if std::mem::take(&mut e.follow) {
                        if let Some(cr) = out.state.cursor.char_range() {
                            let rc = out.galley.pos_from_cursor(cr.primary).translate(out.galley_pos.to_vec2());
                            ui.scroll_to_rect(rc.expand2(egui::vec2(0.0, 22.8)), None);
                        }
                    }
                  });
                });
                self.ed_sc.post(ui.layer_id(), sout.inner_rect, sout.content_size.y, sout.state.offset().y);
                self.ed_sc.glow(ui.painter(), sout.inner_rect, self.tint.ac);
            }
        });
        act
    }

    /// Runs the chosen action; puts the editor back (`self.lyed`) unless it closed.
    fn lyed_act(&mut self, ctx: &egui::Context, mut e: LyEd, act: u8) {
        match act {
            1 => {
                let text = e.text.replace("\r\n", "\n");
                if text.trim().is_empty() {
                    self.ly_remove(&e.path);
                } else {
                    self.ly_store(&e.path, &text, "Lyrics");
                }
            }
            2 => {
                e.stamp = true;
                self.lyed = Some(e);
                ctx.request_repaint();
            }
            3 => {
                let stem = std::path::Path::new(&e.path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                let text = e.text.replace("\r\n", "\n"); // the text as it is at the click
                let ask = move || rfd::FileDialog::new().set_file_name(format!("{stem}.lrc")).add_filter("Lyrics file", &["lrc"]).save_file();
                self.dialog_open(ctx, ask, move |app, _, p| match std::fs::write(&p, text) {
                    Ok(()) => app.say("Lyrics file saved"),
                    Err(err) => app.say(&format!("Could not save the file: {err}")),
                });
                self.lyed = Some(e);
            }
            4 => {
                // Cancel / Esc: edits that are not saved ask once
                let dirty = e.text.replace("\r\n", "\n") != e.orig;
                if !close_ok(ctx, "lyed", dirty, e.text.clone()) {
                    self.say("Lyrics not saved yet. Press Cancel or Esc again to discard them, or Save.");
                    self.lyed = Some(e);
                }
            }
            _ => self.lyed = Some(e),
        }
    }
}
