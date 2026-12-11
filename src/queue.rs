// Queue: add, remove, move, sort, save and restore (methods of `App`, moved out of app.rs in v1.9zk, no change).
/// Writes the queue settings on its own thread, in order, as soon as they come (R302: ~300 KB per write at 3000 songs,
/// and a WAL checkpoint now and then, off the UI thread). Dropping it (app exit) waits for the writes still queued.
#[derive(Default)]
struct QueueSaver {
    tx: Option<std::sync::mpsc::Sender<(&'static str, String)>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl QueueSaver {
    /// Without a second database connection or a thread, `put` writes on the caller's connection as before.
    fn new() -> Self {
        let Ok(c) = db::open() else { return Self::default() };
        let (tx, rx) = channel::<(&'static str, String)>();
        let run = move || {
            while let Ok(first) = rx.recv() {
                // while a write waits (database busy), newer values replace older ones of the same key
                let mut batch = vec![first];
                for (k, v) in rx.try_iter() {
                    batch.retain(|(old, _)| *old != k);
                    batch.push((k, v));
                }
                for (k, v) in batch {
                    db::set_setting(&c, k, &v);
                }
            }
        };
        match std::thread::Builder::new().name("queue-save".into()).spawn(run) {
            Ok(t) => Self { tx: Some(tx), thread: Some(t) },
            Err(_) => Self::default(),
        }
    }

    fn put(&self, fallback: &Connection, k: &'static str, v: String) {
        let unsent = match &self.tx {
            Some(tx) => tx.send((k, v)).err().map(|e| e.0),
            None => Some((k, v)),
        };
        if let Some((k, v)) = unsent {
            db::set_setting(fallback, k, &v);
        }
    }
}

impl Drop for QueueSaver {
    fn drop(&mut self) {
        self.tx = None; // ends the thread's loop once the queued writes are done
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl App {
    /// HTML playNext: a song is never in the queue twice (copies are lifted and put right after the playing song);
    /// the playing song itself stays where it is; with an empty queue the songs just start playing.
    fn queue_play_next_many(&mut self, list: Vec<Arc<Song>>) {
        let cur_path = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone());
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let had = !list.is_empty();
        let list: Vec<Arc<Song>> = list.into_iter().filter(|s| Some(&s.path) != cur_path.as_ref() && seen.insert(s.path.clone())).collect();
        if list.is_empty() {
            if had {
                self.say("Already playing"); // R303
            }
            return;
        }
        if self.queue.is_empty() {
            self.play_list(list);
            return;
        }
        let old_cur = self.cur;
        let mut kept: Vec<Arc<Song>> = vec![];
        let mut new_cur = None;
        for (i, s) in self.queue.iter().enumerate() {
            if seen.contains(&s.path) {
                continue;
            }
            if Some(i) == old_cur {
                new_cur = Some(kept.len());
            }
            kept.push(s.clone());
        }
        self.queue = kept;
        self.q_sel_last = None;
        self.cur = new_cur;
        let mut at = self.cur.map_or(0, |c| c + 1).min(self.queue.len());
        let n = list.len();
        for s in list {
            self.queue.insert(at, s);
            at += 1;
        }
        self.status = if n == 1 { "Playing next".into() } else { format!("{n} songs play next") };
        self.save_queue();
    }

    /// HTML addToQueue: songs that are already in the queue are skipped; with an empty queue they start playing.
    fn queue_add_many(&mut self, list: Vec<Arc<Song>>) {
        let mut have: std::collections::HashSet<String> = self.queue.iter().map(|s| s.path.clone()).collect();
        let add: Vec<Arc<Song>> = list.into_iter().filter(|s| have.insert(s.path.clone())).collect();
        if add.is_empty() {
            self.status = "Already in the queue".into();
            return;
        }
        if self.queue.is_empty() {
            self.play_list(add);
            return;
        }
        let n = add.len();
        self.queue.extend(add);
        self.status = if n == 1 { "Added to the queue".into() } else { format!("Added {n} songs to the queue") };
        self.save_queue();
    }

    /// Songs whose path was not in the library before the scan (`known`) go into the queue ABOVE the playing song.
    /// Not on the first scan (empty library), not with an empty queue, songs already queued are skipped.
    /// Nothing playing: appended at the end.
    fn queue_add_new(&mut self, known: &std::collections::HashSet<String>) {
        if known.is_empty() || self.queue.is_empty() {
            return;
        }
        let mut have: std::collections::HashSet<String> = self.queue.iter().map(|s| s.path.clone()).collect();
        let add: Vec<Arc<Song>> = self.songs.iter().filter(|s| !known.contains(&s.path) && have.insert(s.path.clone())).cloned().collect();
        if add.is_empty() {
            return;
        }
        let n = add.len();
        match self.cur.filter(|&c| c < self.queue.len()) {
            Some(c) => {
                // insert at the playing song's index: the new songs sit right above it, the playing song moves down by n
                let tail = self.queue.split_off(c);
                self.queue.extend(add);
                self.queue.extend(tail);
                self.cur = Some(c + n);
            }
            None => self.queue.extend(add),
        }
        self.status = if n == 1 { "Added 1 new song to the queue".into() } else { format!("Added {n} new songs to the queue") };
        self.save_queue();
    }

    /// Show in queue (player bar button left of Show in Directory tab): queue pane on (phone: queue view), queue search cleared,
    /// playing song scrolled to the middle and its row flashed (same flash as Show in Directory).
    fn show_in_queue(&mut self) {
        if self.cur.and_then(|i| self.queue.get(i)).is_none() {
            self.say("Play a song first");
            return;
        }
        self.q_search.clear();
        if self.is_phone {
            self.pview = 2;
        }
        self.ly_set_pane(false);
        self.q_center = true;
        self.show_q = true;
    }

    /// Open file location / open folder(s) / Show in Directory tab (HTML 3987: clear the search, Linear mode, open the song's folder,
    /// scroll the song to the middle and flash its row).
    fn loc_action(&mut self, ctx: &egui::Context, kind: u8, path: &str) {
        match kind {
            3 => {
                // Open file location: Explorer with the file selected (other systems: the folder)
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn();
                }
                #[cfg(not(windows))]
                if let Some(d) = Path::new(path).parent() {
                    let _ = std::process::Command::new("xdg-open").arg(d).spawn();
                }
            }
            6 => {
                // several folders (album / artist / genre / playlist): open each, at most 5 windows
                let ds: Vec<&str> = path.split('\n').filter(|d| !d.is_empty()).collect();
                for d in ds.iter().take(5) {
                    self.loc_action(ctx, 4, d);
                }
                if ds.len() > 5 {
                    self.status = format!("Opened 5 of {} folders", ds.len());
                }
            }
            4 => {
                // Open folder in the file manager
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{path}\"")).spawn();
                }
                #[cfg(not(windows))]
                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
            }
            _ => {
                let Some(i) = self.songs.iter().position(|s| s.path == path) else { return };
                let dir = self.sdir[i].clone();
                self.search.clear();
                self.set_tab(Tab::Dir);
                self.dir_mode = DirMode::Linear;
                self.put("dirmode", "linear");
                self.navigate(Some(dir));
                self.show_path = Some(path.to_string());
            }
        }
    }

    /// Reorder the queue; the playing song stays the playing song and is brought back into view.
    fn queue_sort(&mut self) {
        let Some(by) = self.q_sort else { return };
        let order = qsort::order(&self.queue, by, self.q_sort_desc, &self.stats, &self.added);
        self.cur = self.cur.and_then(|c| order.iter().position(|&i| i == c));
        self.queue = order.into_iter().map(|i| self.queue[i].clone()).collect();
        self.q_sel_last = None;
        self.q_drag = None;
        self.q_prev = None; // centre the playing song again
        self.save_queue();
    }

    fn save_queue(&self) {
        let paths: Vec<&str> = self.queue.iter().map(|s| s.path.as_str()).collect();
        self.qsave.put(&self.db, "queue", paths.join("\n"));
        self.save_cur();
    }

    fn save_cur(&self) {
        let p = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.as_str()).unwrap_or("");
        self.qsave.put(&self.db, "queue_cur", p.to_string());
    }

    fn save_pos(&self) {
        if let (Some(e), Some(_)) = (&self.engine, self.cur) {
            self.qsave.put(&self.db, "queue_pos", e.position().to_string());
        }
    }

    /// Brings back the queue, the current song and its position (paused) from the last run.
    fn restore_queue(&mut self) {
        let Some(saved) = db::get_setting(&self.db, "queue") else { return };
        let by_path: HashMap<&str, &Arc<Song>> = self.songs.iter().map(|s| (s.path.as_str(), s)).collect();
        let q: Vec<Arc<Song>> = saved.split('\n').filter_map(|p| by_path.get(p).map(|s| (*s).clone())).collect();
        let cur_path = db::get_setting(&self.db, "queue_cur").unwrap_or_default();
        let pos: f64 = db::get_setting(&self.db, "queue_pos").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        self.queue = q;
        if let Some(i) = self.queue.iter().position(|s| s.path == cur_path) {
            match &self.engine {
                Some(e) => e.load(&cur_path, pos, false),
                // no output device yet: the reconnect loop loads the song at this spot once one appears (R301, R327)
                None => self.engine_lost = Some((pos, false)),
            }
            self.cur = Some(i);
        }
    }

    fn add_folder_dialog(&mut self, ctx: &egui::Context) {
        // open where the last folder was picked
        let start = db::get_setting(&self.db, "last_dir").or_else(|| self.folders.last().cloned());
        let ask = move || {
            let mut dlg = rfd::FileDialog::new();
            if let Some(d) = start.filter(|d| std::path::Path::new(d).is_dir()) {
                dlg = dlg.set_directory(d);
            }
            dlg.pick_folder()
        };
        self.dialog_open(ctx, ask, |app, ctx, p| {
            let p = p.to_string_lossy().into_owned();
            app.put("last_dir", &p);
            db::add_folder(&app.db, &p);
            app.folders = db::folders(&app.db);
            if app.scan_rx.is_none() {
                app.start_scan(ctx, false);
            } else {
                app.rescan_dirs(ctx, vec![p]); // a scan started meanwhile: the new folder is read when it ends
                app.say("Folder added. It is read when the running scan ends");
            }
        });
    }

    /// Asks for the program that opens "Open album art" (e.g. JPEGView.exe); Cancel keeps the old one.
    fn pick_viewer(&mut self, ctx: &egui::Context) {
        let old = self.viewer.clone();
        let ask = move || {
            let mut dlg = rfd::FileDialog::new().add_filter("Program", &["exe"]);
            if let Some(d) = Path::new(&old).parent().filter(|d| d.is_dir()) {
                dlg = dlg.set_directory(d);
            }
            dlg.pick_file()
        };
        self.dialog_open(ctx, ask, |app, _, p| {
            app.viewer = p.to_string_lossy().into_owned();
            app.put("viewer_path", &app.viewer);
            app.say(&format!("Album art opens in {}", p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        });
    }

    fn queue_play_next(&mut self, s: Arc<Song>) {
        self.queue_play_next_many(vec![s]);
    }

    fn queue_move(&mut self, from: usize, to: usize) {
        if from >= self.queue.len() || to >= self.queue.len() || from == to {
            return;
        }
        let item = self.queue.remove(from);
        self.queue.insert(to, item);
        self.q_sel_last = None;
        if let Some(c) = self.cur {
            self.cur = Some(if c == from {
                to
            } else {
                let mut c2 = c;
                if from < c2 {
                    c2 -= 1;
                }
                if to <= c2 {
                    c2 += 1;
                }
                c2
            });
        }
        // the playing row only changed place: keep the scroll position (HTML moveQueueItem)
        if self.q_prev.is_some() {
            self.q_prev = self.cur;
        }
        let msg = format!("Moved to position {}", to + 1);
        self.status = msg.clone();
        self.flash = Some((Instant::now(), msg));
        self.flash_ms = 3500;
        self.save_queue();
    }

    /// Removing the playing song moves on to the next one, keeping play / pause as it was.
    fn queue_remove(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        let was_cur = self.cur == Some(i);
        let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
        self.queue.remove(i);
        self.q_sel_last = None;
        if let Some(c) = self.cur {
            if i < c {
                self.cur = Some(c - 1);
            }
        }
        if was_cur {
            if self.queue.is_empty() {
                if let Some(e) = &self.engine {
                    e.stop();
                }
                self.cur = None;
            } else {
                let ni = i.min(self.queue.len() - 1);
                self.play_index_ex(ni, playing);
            }
        }
        self.save_queue();
    }

    /// `was` = queued songs the library had before a scan. Drops those the scan removed because the file is deleted, the playing
    /// one too (playback moves on to the next song). Everything under a music folder that cannot be reached (unplugged drive) stays.
    /// The file checks run on a worker (R96): each music folder is looked at once, an unplugged network drive never freezes the UI.
    /// `queue_drop_poll` applies the answer.
    fn queue_drop_deleted(&mut self, was: Vec<String>) {
        let cand: Vec<String> = {
            let now: std::collections::HashSet<&str> = self.songs.iter().map(|s| s.path.as_str()).collect();
            was.into_iter().filter(|p| !now.contains(p.as_str())).collect()
        };
        if cand.is_empty() {
            return;
        }
        let folders = self.folders.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        *QDROP_RX.lock().unwrap() = Some(rx); // a newer scan replaces an answer that is still pending
        std::thread::spawn(move || {
            let roots: Vec<(&String, bool)> = folders.iter().map(|f| (f, Path::new(f).is_dir())).collect();
            let gone: std::collections::HashSet<String> = cand
                .into_iter()
                .filter(|p| !Path::new(p).exists())
                .filter(|p| roots.iter().any(|(f, ok)| *ok && Path::new(p).starts_with(f)))
                .collect();
            let _ = tx.send(gone);
        });
    }

    /// Once per frame: takes the answer of `queue_drop_deleted` and removes those songs from the queue.
    fn queue_drop_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = QDROP_RX.lock().unwrap().take() else { return };
        match rx.try_recv() {
            Ok(gone) => self.queue_remove_set(&gone),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                *QDROP_RX.lock().unwrap() = Some(rx);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Err(_) => {}
        }
    }

    /// The cover bytes as a file in the temp folder, for another program. None (and a message) when it cannot be written.
    fn cover_temp(&mut self, b: &[u8]) -> Option<std::path::PathBuf> {
        let ext = if b.starts_with(&[0x89, 0x50]) { "png" } else if b.starts_with(b"GIF") { "gif" } else if b.starts_with(b"RIFF") { "webp" } else { "jpg" };
        for old in ["png", "gif", "webp", "jpg"].iter().filter(|e| **e != ext) {
            let _ = std::fs::remove_file(std::env::temp_dir().join(format!("rsmus_cover.{old}"))); // one cover file at most is left in the temp folder
        }
        let f = std::env::temp_dir().join(format!("rsmus_cover.{ext}"));
        if std::fs::write(&f, b).is_err() {
            self.say("Could not write the cover file"); // R300: a viewer may still hold the old file open
            return None;
        }
        Some(f)
    }

    /// Runs the choice of `cur_menu` for the song at `path`.
    fn cur_menu_act(&mut self, ctx: &egui::Context, act: Option<u8>, path: &str) {
        match act {
            Some(0) => self.toggle_pin(&format!("t:{path}")),
            Some(1) => self.toggle_fav(path),
            Some(4) => self.loc_action(ctx, 3, path),
            Some(6) => self.details_open(path),
            Some(8) => self.art_open(ctx, path),
            Some(9) => self.taged_open(ctx, vec![path.to_string()]),
            Some(7) => {
                // same as the W key: lyrics pane on / off (phone: open the right pane view)
                let lyrics = if self.is_phone { !(self.pview == 2 && self.ly.shown) } else { !self.ly.shown };
                if self.is_phone {
                    self.pview = 2;
                }
                self.ly_set_pane(lyrics);
            }
            Some(a @ (3 | 5)) => match crate::art::cover_bytes(path) {
                // HTML: the album art opens in a new tab; here it opens in the default image viewer
                Some(b) => {
                    if a == 5 {
                        // "Open album art with...": a program chosen now, for this time only (the saved viewer stays).
                        // The temp file is written after the choice: another cover may have replaced it meanwhile.
                        let ask = || rfd::FileDialog::new().add_filter("Program", &["exe"]).pick_file();
                        self.dialog_open(ctx, ask, move |app, _, v| {
                            if let Some(f) = app.cover_temp(&b) {
                                if std::process::Command::new(v).arg(&f).spawn().is_err() {
                                    app.say("Could not start that program"); // R300
                                }
                            }
                        });
                    } else if let Some(f) = self.cover_temp(&b) {
                        open_image(&f, &self.viewer);
                    }
                }
                None => self.say("This song has no album art"),
            },
            _ => {}
        }
    }

    /// HTML qSelSet: enter / leave select mode (leaving clears the ticks).
    fn q_sel_set(&mut self, on: bool) {
        self.q_sel_mode = on;
        if !on {
            self.q_sel.clear();
            self.q_sel_last = None;
        }
    }

    /// HTML qToggle: tick / untick row `j`; with `range` every row between the last ticked row and `j` gets the new state.
    fn q_toggle(&mut self, j: usize, range: bool) {
        let Some(t) = self.queue.get(j).cloned() else { return };
        if range {
            if let Some(l) = self.q_sel_last.filter(|l| *l < self.queue.len()) {
                let on = !self.q_sel.contains(&t.path);
                for k in l.min(j)..=l.max(j) {
                    let pk = self.queue[k].path.clone();
                    if on {
                        self.q_sel.insert(pk);
                    } else {
                        self.q_sel.remove(&pk);
                    }
                }
                self.q_sel_last = Some(j);
                return;
            }
        }
        if !self.q_sel.remove(&t.path) {
            self.q_sel.insert(t.path.clone());
        }
        self.q_sel_last = Some(j);
    }

    /// HTML removeManyFromQueue: if the playing song goes, the next song that stays takes over (else the one before it).
    fn queue_remove_set(&mut self, set: &std::collections::HashSet<String>) {
        if set.is_empty() || self.queue.is_empty() {
            return;
        }
        let n0 = self.queue.len();
        let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let cur_path = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone());
        let cur_gone = cur_path.as_ref().is_some_and(|p| set.contains(p));
        let mut succ: Option<String> = None;
        if cur_gone {
            let c = self.cur.unwrap_or(0);
            succ = self.queue.iter().skip(c + 1).find(|s| !set.contains(&s.path)).map(|s| s.path.clone());
            if succ.is_none() {
                succ = self.queue.iter().take(c).rev().find(|s| !set.contains(&s.path)).map(|s| s.path.clone());
            }
        }
        self.queue.retain(|s| !set.contains(&s.path));
        self.q_sel_last = None;
        self.hist.retain(|p| !set.contains(p));
        self.q_sel.retain(|p| !set.contains(p));
        let removed = n0 - self.queue.len();
        if cur_gone {
            self.cur = None;
            match succ.and_then(|sp| self.queue.iter().position(|s| s.path == sp)) {
                Some(k) => self.play_index_ex(k, playing),
                None => {
                    if let Some(e) = &self.engine {
                        e.stop();
                    }
                }
            }
        } else {
            self.cur = cur_path.and_then(|p| self.queue.iter().position(|s| s.path == p));
        }
        self.say(&format!("Removed {} song{} from the queue", thousands(removed), if removed == 1 { "" } else { "s" }));
        self.save_queue();
    }

    /// Clear queue keeps the playing song.
    fn queue_clear(&mut self) {
        let keep = self.cur.and_then(|c| self.queue.get(c)).cloned();
        self.queue.clear();
        self.q_sel_last = None;
        self.cur = None;
        if let Some(k) = keep {
            self.queue.push(k);
            self.cur = Some(0);
        }
        self.save_queue();
    }
}
