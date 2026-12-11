// Library load, scan start and scan follow-up (methods of `App`, moved out of app.rs in v1.9zk, no change).
impl App {
    fn reload_songs(&mut self) {
        let b = Self::build_lib(&self.db, &self.stats, &self.added);
        self.apply_lib(b);
        // a background reload still waiting is out of date now: this one replaces it, its scan follow-up runs here
        if let Some(j) = self.lib_job.take() {
            self.scan_follow_up(j.was, j.known);
        }
    }

    /// The part of a library reload that does not touch `self`: reads the song table and builds everything derived from it.
    /// Runs on the UI thread (`reload_songs`) or on a worker thread with its own connection (`reload_songs_bg`, R98).
    fn build_lib(c: &Connection, stats: &HashMap<String, (u32, i64)>, added: &HashMap<String, i64>) -> LibBuilt {
        let songs: Vec<Arc<Song>> = db::all_songs(c).into_iter().map(Arc::new).collect();
        let hay: Vec<String> = songs.iter().map(|s| format!("{} {} {} {}", s.title, s.artist, s.album, s.path).to_lowercase()).collect();
        // Title order and group rows depend only on the songs: built here, not on every search key
        let title_ord = qsort::order(&songs, QSort::Title, false, stats, added);
        let sdir: Vec<String> = songs.iter().map(|s| Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        // HTML "Date added": songs seen for the first time get the current time; on the very first run (empty table) the
        // existing library is seeded with each file's modified time so the order means something.
        let first_run = added.is_empty();
        let now = Self::now_ms();
        let mut new_added: Vec<(String, i64)> = songs.iter().filter(|s| !added.contains_key(&s.path)).map(|s| (s.path.clone(), if first_run && s.mtime > 0 { s.mtime } else { now })).collect();
        // R251: when the write fails the rows stay out of `self.added` too, so the next build computes and writes them again
        // (memory and database never disagree; a failed first run is still a first run)
        if !new_added.is_empty() && db::put_added_many(c, &new_added).is_err() {
            new_added.clear();
        }
        let mut seen = std::collections::HashSet::new();
        let art_items: Vec<(String, String, i64)> = songs
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let b = crate::art::base_key(&s.path, &sdir[i], &s.album, s.piclen);
                // unknown picture length (key ends in \0u): loaded on demand only; the next scan may still fill it in
                (!b.ends_with("\0u") && seen.insert(b.clone())).then(|| (b, s.path.clone(), s.piclen))
            })
            .collect();
        LibBuilt { songs, hay, title_ord, sdir, new_added, art_items }
    }

    /// The part of a library reload that changes `self`: cheap, always on the UI thread.
    fn apply_lib(&mut self, b: LibBuilt) {
        self.songs = b.songs;
        // the queue keeps its own Arc<Song> copies (restored at start, before the scan filled in piclen etc.): point them at the fresh rows
        {
            let by_path: HashMap<&str, &Arc<Song>> = self.songs.iter().map(|s| (s.path.as_str(), s)).collect();
            let fresh: Vec<Arc<Song>> = self.queue.iter().map(|q| by_path.get(q.path.as_str()).map_or_else(|| q.clone(), |s| (*s).clone())).collect();
            self.queue = fresh;
        }
        self.hay = b.hay;
        self.title_ord = Arc::new(b.title_ord);
        self.grp.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.menu_ls.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.sdir = b.sdir;
        self.added.extend(b.new_added);
        self.art.warm(b.art_items);
        // `rows` and `view` hold indices into the old `songs`: drop them now, `rebuild_view` refills them before the next draw
        self.rows.clear();
        self.view.clear();
        self.dirty = true;
    }

    /// Library reload after a scan without a pause on big libraries (R98): the build runs on a worker thread, the result is
    /// applied by `lib_poll`. `after` (queue and lyrics follow-up of the scan) runs once the new rows are in.
    fn reload_songs_bg(&mut self, ctx: &egui::Context, was: Vec<String>, known: std::collections::HashSet<String>) {
        let (tx, rx) = channel();
        let (stats, added) = (self.stats.clone(), self.added.clone());
        let ctx2 = ctx.clone();
        let spawned = std::thread::Builder::new().name("lib-build".into()).spawn(move || {
            let Ok(c) = db::open() else { return }; // sender dropped: `lib_poll` reloads on the UI thread
            let b = Self::build_lib(&c, &stats, &added);
            let _ = tx.send(b);
            rp(&ctx2);
        });
        if spawned.is_err() {
            self.reload_songs();
            self.scan_follow_up(was, known);
            return;
        }
        // a job still waiting is replaced: the new one reads the table after the newer scan
        self.lib_job = Some(LibJob { rx, was, known });
        rp_after(ctx, Duration::from_millis(200));
    }

    /// Takes in a finished `reload_songs_bg`. A worker that died without an answer is made up for on the UI thread.
    fn lib_poll(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.lib_job else { return };
        match job.rx.try_recv() {
            Ok(b) => {
                if let Some(j) = self.lib_job.take() {
                    self.apply_lib(b);
                    self.scan_follow_up(j.was, j.known);
                }
            }
            Err(TryRecvError::Empty) => rp_after(ctx, Duration::from_millis(200)),
            Err(TryRecvError::Disconnected) => {
                if let Some(j) = self.lib_job.take() {
                    self.reload_songs();
                    self.scan_follow_up(j.was, j.known);
                }
            }
        }
    }

    /// What follows a library reload after a scan.
    fn scan_follow_up(&mut self, was: Vec<String>, known: std::collections::HashSet<String>) {
        self.queue_drop_deleted(was);
        self.queue_add_new(&known);
        self.ly_reload(); // a .lrc file may have appeared or changed
    }

    fn start_scan(&mut self, ctx: &egui::Context, force: bool) {
        let folders = self.folders.clone();
        self.start_scan_of(ctx, folders, force);
    }

    /// Rescan of folders whose files the player just wrote. While a scan runs they wait for it to end (R214): false then.
    fn rescan_dirs(&mut self, ctx: &egui::Context, dirs: Vec<String>) -> bool {
        if self.scan_rx.is_none() {
            self.start_scan_of(ctx, dirs, false);
            return true;
        }
        for d in dirs {
            if !self.rescan_later.contains(&d) {
                self.rescan_later.push(d);
            }
        }
        false
    }

    /// Starts the rescan that `rescan_dirs` held back. A folder removed from the library meanwhile is left out.
    fn rescan_held(&mut self, ctx: &egui::Context) {
        let mut dirs = std::mem::take(&mut self.rescan_later);
        dirs.retain(|d| self.folders.iter().any(|f| Path::new(d).starts_with(f)));
        self.start_scan_of(ctx, dirs, false);
    }

    /// Scans only `folders` (the HTML "Rescan folder": a root or any folder below it); songs outside them are left alone.
    fn start_scan_of(&mut self, ctx: &egui::Context, folders: Vec<String>, force: bool) {
        if self.scan_rx.is_some() {
            self.say("A scan is already running"); // R253: the click did nothing before, with no word why
            return;
        }
        if folders.is_empty() {
            return;
        }
        if force {
            self.art.clear();
            self.art.hold(true); // released when the scan is done (`scan::Msg::Done`)
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        // forward messages and wake the UI
        let (tx2, rx2) = channel::<scan::Msg>();
        std::thread::spawn(move || {
            for m in rx2 {
                let _ = tx.send(m);
                rp(&ctx);
            }
        });
        std::thread::spawn(move || {
            // whatever happens inside the scan, the UI must get `Done` (else the status sticks on `Scanning...` and no new scan can start)
            let tx3 = tx2.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan::run(folders, force, tx2))).is_err() {
                let _ = tx3.send(scan::Msg::Status("scan stopped by an internal error".into()));
                let _ = tx3.send(scan::Msg::Done { added: 0, removed: 0, note: "scan failed".into() });
            }
        });
        self.scan_rx = Some(rx);
        self.status = if force { "Rebuilding...".into() } else { "Scanning...".into() };
    }
}
