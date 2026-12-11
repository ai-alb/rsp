// Playback: audio engine rebuild, play / next / prev, auto-advance, preload (methods of `App`, moved out of app.rs in v1.9zk, no change).
impl App {
    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    /// Opens a new audio Engine after the old one died (`engine_lost` holds where to resume). Keeps `engine_lost` when no device is there yet.
    fn rebuild_engine(&mut self) {
        let Some((pos, playing)) = self.engine_lost else { return };
        // device enumeration can block: a worker checks first, Engine::new runs here only when a device is there
        let found = match self.engine_probe.as_ref().map(|r| r.try_recv()) {
            Some(Ok(b)) => Some(b),
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            Some(Err(_)) | None => None,
        };
        self.engine_probe = None;
        if found == Some(false) {
            // no device yet: the next try (2 s later) starts a new check
            self.engine_err = "no audio output device".into();
            return;
        }
        if found != Some(true) {
            let (tx, rx) = std::sync::mpsc::channel();
            if std::thread::Builder::new().name("audio-probe".into()).spawn(move || {
                let _ = tx.send(Engine::device_ok());
            }).is_ok() {
                self.engine_probe = Some(rx);
            }
            return;
        }
        match Engine::new() {
            Ok(e) => {
                e.set_volume(self.volume);
                if let Some(s) = self.cur.and_then(|i| self.queue.get(i)) {
                    e.load(&s.path, pos, playing);
                }
                self.engine = Some(e);
                self.engine_err.clear();
                self.engine_lost = None;
                self.status = "Audio device reconnected".into();
            }
            Err(err) => {
                self.engine_err = err;
            }
        }
    }

    fn play_index(&mut self, i: usize) {
        self.play_index_ex(i, true);
    }

    fn play_index_ex(&mut self, i: usize, play: bool) {
        if i >= self.queue.len() {
            return;
        }
        match &self.engine {
            Some(e) => e.load(&self.queue[i].path, 0.0, play),
            None => {
                // no output device: the song is still the current one and starts when a device appears (R328)
                self.engine_lost = Some((0.0, play));
                if play {
                    self.say("No audio output device. The song starts when one is connected");
                }
            }
        }
        self.now_playing(i);
    }

    /// Everything a song change does apart from the audio.
    fn now_playing(&mut self, i: usize) {
        if let Some(s) = self.queue.get(i) {
            // HTML pushHist: the song we leave goes on the history (Previous walks back through it)
            if let Some(old) = self.cur.and_then(|c| self.queue.get(c)) {
                if old.path != s.path {
                    self.hist.push(old.path.clone());
                    if self.hist.len() > 200 {
                        self.hist.remove(0);
                    }
                }
            }
            self.cur = Some(i);
            self.pre_sent = None;
            self.shuf_next = None;
            // the big cover is asked for now, not at the first draw (which may come late), and the next file is read ahead
            let _ = art_of(&self.art, s, true);
            let n = self.queue.len();
            let nx = if self.shuffle || n < 2 { None } else if i + 1 < n { Some(i + 1) } else if self.repeat == Repeat::All { Some(0) } else { None };
            if let Some(nx) = nx {
                prefetch_file(self.queue[nx].path.clone());
            }
            self.cnt_done = false;
            self.listened = 0.0;
            self.stat_pos = 0.0;
            self.stat_at = None;
            self.last_set = false;
            self.seeking = None;
            self.save_cur();
            self.qsave.put(&self.db, "queue_pos", "0".to_string());
        }
    }

    /// The queue becomes the songs of the list (folder rows skipped) and playback starts at row `ri`.
    fn play_from_rows(&mut self, ri: usize) {
        let mut q = vec![];
        let mut start = 0;
        if self.full_on() {
            if let Some(Row::Song(si)) = self.rows.get(ri) {
                start = self.full_songs.iter().position(|i| i == si).unwrap_or(0);
            }
            q = self.full_songs.iter().map(|&i| self.songs[i].clone()).collect();
        } else {
            for (i, r) in self.rows.iter().enumerate() {
                if let Row::Song(si) = r {
                    if i == ri {
                        start = q.len();
                    }
                    q.push(self.songs[*si].clone());
                }
            }
        }
        self.queue = q;
        self.q_sel_last = None;
        self.save_queue();
        self.want_np = true;
        self.play_index(start);
    }

    fn play_list(&mut self, list: Vec<Arc<Song>>) {
        if list.is_empty() {
            return;
        }
        self.queue = list;
        self.q_sel_last = None;
        self.save_queue();
        self.want_np = true;
        self.play_index(0);
    }

    /// Shuffle: a random other row, picked once and kept until the song changes (the preload needs it early).
    fn shuffle_pick(&mut self, c: usize) -> usize {
        let n = self.queue.len();
        let kept = self.shuf_next.as_ref().and_then(|p| self.queue.iter().position(|s| &s.path == p)).filter(|&i| i != c);
        if let Some(i) = kept {
            return i;
        }
        let mut r = (self.rand() % n as u64) as usize;
        if r == c {
            r = (r + 1) % n;
        }
        self.shuf_next = Some(self.queue[r].path.clone());
        r
    }

    /// The row that follows when the playing song ends by itself (None = playback stops there).
    fn auto_next(&mut self) -> Option<usize> {
        let n = self.queue.len();
        let c = self.cur.filter(|&c| c < n)?;
        if self.repeat == Repeat::One {
            Some(c)
        } else if self.shuffle && n > 1 {
            Some(self.shuffle_pick(c))
        } else if c + 1 < n {
            Some(c + 1)
        } else if self.repeat == Repeat::All {
            Some(0)
        } else {
            None
        }
    }

    /// The engine went on into the preloaded song by itself: show it.
    fn advanced(&mut self, path: &str) {
        let expect = self.auto_next().filter(|&i| self.queue[i].path == path);
        match expect.or_else(|| self.queue.iter().position(|s| s.path == path)) {
            Some(i) => self.now_playing(i),
            None => self.next(true), // it left the queue at the last moment
        }
    }

    /// Names the next song to the engine once the playing one is 2 s in, and again whenever it changes (queue edit, shuffle, repeat).
    fn preload_tick(&mut self) {
        if self.cur.is_none() {
            self.pre_sent = None;
            return;
        }
        if self.pre_sent.is_none() && !self.engine.as_ref().is_some_and(|e| e.is_playing() && e.position() >= 2.0) {
            return;
        }
        let next = self.auto_next();
        let want = next.map(|i| self.queue[i].path.clone());
        if self.pre_sent.as_ref() != Some(&want) {
            if let Some(e) = &self.engine {
                e.preload(want.as_deref());
            }
            // the cover of the next song is made now (also with shuffle), so it is ready when the song starts:
            // a first play used to show the blurry 96 px thumbnail until the big picture was read and decoded
            if let Some(i) = next {
                let _ = art_of(&self.art, &self.queue[i], true);
            }
            self.pre_sent = Some(want);
        }
        // the previous song's cover too, once the next song's is done (Prev after a short play)
        if let (Some(i), Some(c)) = (next, self.cur) {
            if c > 0 && self.pre_prev.as_deref() != Some(self.queue[c - 1].path.as_str()) {
                let (n, p) = (&self.queue[i], &self.queue[c - 1]);
                let dir_of = |s: &Arc<Song>| Path::new(&s.path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                if self.art.settled(&n.path, &dir_of(n), &n.album, n.piclen) {
                    self.art.hover(&p.path, &dir_of(p), &p.album, p.piclen);
                    self.pre_prev = Some(p.path.clone());
                }
            }
        }
    }

    /// Hover preload: a double click is nearly always preceded by the pointer resting on the row, long enough to read the cover.
    /// The cover (640 px) is asked for after the pointer has rested on one row for `HOVER_DWELL` s, so scrolling under a parked pointer
    /// asks for nothing. A folder / group row asks for the song that would play first. The keyboard-focused row counts like a hovered one.
    fn hover_preload(&mut self, ctx: &egui::Context, now: f64, t: Option<HovTarget>) {
        const HOVER_DWELL: f64 = 0.15;
        let id = match &t {
            None => None,
            Some(HovTarget::Song(s)) => Some(s.path.clone()),
            Some(HovTarget::Row(ri)) => match self.rows.get(*ri) {
                Some(Row::Song(si)) => self.songs.get(*si).map(|s| s.path.clone()),
                Some(Row::Folder(f)) => Some(format!("\0{}", f.path)),
                _ => None,
            },
        };
        if id != self.hov_id {
            self.hov_id = id.clone();
            self.hov_since = now;
        }
        let Some(id) = id else { return };
        if self.hov_sent.as_deref() == Some(id.as_str()) {
            return;
        }
        let wait = HOVER_DWELL - (now - self.hov_since);
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_millis((wait * 1000.0) as u64 + 10));
            return;
        }
        let song: Option<Arc<Song>> = match t {
            Some(HovTarget::Song(s)) => Some(s),
            Some(HovTarget::Row(ri)) => match &self.rows[ri] {
                Row::Song(si) => Some(self.songs[*si].clone()),
                Row::Folder(f) => {
                    let rk = if self.full_on() || self.tab == Tab::Pinned { self.full_kind.get(&ri).copied() } else { self.tab.grouped().then_some(self.tab) };
                    let list = match rk {
                        Some(k) => self.group_songs(k, &f.path),
                        None => self.folder_songs(&f.path, f.recursive),
                    };
                    list.first().cloned()
                }
                _ => None,
            },
            None => None,
        };
        self.hov_sent = Some(id);
        if let Some(s) = song {
            let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            self.art.hover(&s.path, &dir, &s.album, s.piclen);
        }
    }

    /// HTML `next(auto)`: a song that ends by itself on the last row stops (the song stays selected, paused at its start);
    /// the Next button / mouse forward button wraps to the first song.
    fn next(&mut self, auto: bool) {
        let n = self.queue.len();
        let Some(c) = self.cur else { return };
        if n == 0 {
            return;
        }
        if auto && self.repeat == Repeat::One {
            return self.play_index(c);
        }
        let nx = if self.shuffle && n > 1 {
            Some(self.shuffle_pick(c))
        } else if c + 1 < n {
            Some(c + 1)
        } else if self.repeat == Repeat::All || !auto {
            Some(0)
        } else {
            None
        };
        match nx {
            Some(i) => self.play_index(i),
            None => self.play_index_ex(c, false),
        }
    }

    /// HTML `prev()`: past 3 s restart; else back through the history (songs still in the queue); else the row above, wrapping to the last.
    fn prev(&mut self) {
        let Some(c) = self.cur else { return };
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        if self.engine.as_ref().is_some_and(|e| e.position() > 3.0) {
            return self.play_index(c);
        }
        let cur_path = self.queue[c].path.clone();
        let mut target = None;
        while let Some(h) = self.hist.pop() {
            if h != cur_path {
                if let Some(i) = self.queue.iter().position(|s| s.path == h) {
                    target = Some(i);
                    break;
                }
            }
        }
        let i = target.unwrap_or((c + n - 1) % n);
        self.play_index(i);
        if self.hist.last() == Some(&cur_path) {
            self.hist.pop(); // going back must not put the song we left on the history
        }
    }

    fn toggle_play(&mut self) {
        if self.cur.is_none() {
            if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(_))) {
                self.play_from_rows(ri);
            }
            return;
        }
        match &self.engine {
            Some(e) => e.set_playing(!e.is_playing()),
            // no output device: flip what happens when one appears (R328)
            None => {
                if let Some((pos, playing)) = self.engine_lost {
                    self.engine_lost = Some((pos, !playing));
                    self.say(if playing { "Paused" } else { "No audio output device. The song starts when one is connected" });
                }
            }
        }
    }
}
