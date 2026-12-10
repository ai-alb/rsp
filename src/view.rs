// View rows: folder tree, groups, sorting, pins, favourites, stats (methods of `App`, moved out of app.rs in v1.9zk, no change).
impl App {
    fn rebuild_view(&mut self) {
        let q = self.search.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        let mut v: Vec<usize> = (0..self.songs.len()).filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).collect();
        if self.tab == Tab::Songs {
            let (by, desc) = self.sorts[0];
            let sub: Vec<Arc<Song>> = v.iter().map(|&i| self.songs[i].clone()).collect();
            let ord = qsort::order(&sub, by, desc, &self.stats, &self.added);
            v = ord.into_iter().map(|k| v[k]).collect();
        }
        self.view = v;
        self.full_kind.clear();
        self.rows = match self.tab {
            _ if self.full_search && !terms.is_empty() => self.build_full_rows(&q),
            Tab::Songs => self.view.iter().map(|&i| Row::Song(i)).collect(),
            Tab::Dir => self.build_dir_rows(&terms),
            Tab::Pinned => self.build_pinned_rows(&terms),
            Tab::Playlists => self.build_playlist_rows(&terms),
            t if t.grouped() => self.build_group_rows(t, &terms),
            t => self.smart_rows(t, &terms),
        };
        if self.tab == Tab::Pinned && !(self.full_search && !terms.is_empty()) {
            // pinned playlist / artist / album / genre rows behave like the rows of those tabs (section by the heading above)
            let mut sec: Option<Tab> = None;
            let mut kinds: Vec<(usize, Tab)> = vec![];
            for (i, r) in self.rows.iter().enumerate() {
                match r {
                    Row::Head { title, .. } => {
                        sec = match *title {
                            "Playlists" => Some(Tab::Playlists),
                            "Artists" => Some(Tab::Artists),
                            "Albums" => Some(Tab::Albums),
                            "Genres" => Some(Tab::Genres),
                            _ => None,
                        }
                    }
                    Row::Folder(_) => {
                        if let Some(t) = sec {
                            kinds.push((i, t));
                        }
                    }
                    _ => {}
                }
            }
            for (i, t) in kinds {
                self.full_kind.insert(i, t);
            }
        }
        self.row_songs = self.rows.iter().filter(|r| matches!(r, Row::Song(_))).count();
        self.row_folders = self.rows.iter().filter(|r| matches!(r, Row::Folder(_))).count();
        self.dirty = false;
        self.az_build();
    }

    /// Tree: the folder being browsed. With a single library folder the tree starts inside it.
    fn tree_eff(&self) -> Option<String> {
        match (&self.tree_path, self.folders.len()) {
            (Some(p), _) => Some(p.clone()),
            (None, 1) => Some(self.folders[0].clone()),
            _ => None,
        }
    }

    fn is_root(&self, p: &str) -> bool {
        self.folders.iter().any(|r| Path::new(r) == Path::new(p))
    }

    fn cur_dir(&self) -> Option<String> {
        match self.dir_mode {
            DirMode::Linear => self.lin_path.clone(),
            DirMode::Tree => self.tree_eff(),
        }
    }

    fn can_go_back(&self) -> bool {
        match self.dir_mode {
            DirMode::Linear => self.lin_path.is_some(),
            DirMode::Tree => self.tree_eff().is_some_and(|p| !(self.is_root(&p) && self.folders.len() == 1)),
        }
    }

    fn navigate(&mut self, p: Option<String>) {
        match self.dir_mode {
            DirMode::Linear => self.lin_path = p,
            DirMode::Tree => self.tree_path = p,
        }
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
    }

    fn go_back(&mut self) {
        self.back_focus = if self.tab.grouped() {
            self.group.clone()
        } else if self.dir_mode == DirMode::Linear {
            self.lin_path.clone()
        } else {
            self.tree_eff()
        };
        self.go_up();
        self.restore_back_scroll();
    }

    fn go_up(&mut self) {
        if self.tab.grouped() {
            self.group = None;
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.dirty = true;
            return;
        }
        match self.dir_mode {
            DirMode::Linear => self.navigate(None),
            DirMode::Tree => {
                if let Some(p) = self.tree_eff() {
                    let par = if self.is_root(&p) { None } else { Path::new(&p).parent().map(|x| x.to_string_lossy().into_owned()) };
                    self.navigate(par);
                }
            }
        }
    }

    /// Directory tab: folders (with their song counts) first, then the songs of the opened folder by file name.
    fn build_dir_rows(&self, terms: &[&str]) -> Vec<Row> {
        let name_ok = |s: &str| {
            let l = s.to_lowercase();
            terms.iter().all(|t| l.contains(t))
        };
        let mut folders: Vec<FolderRow> = vec![];
        let mut songs: Vec<usize> = vec![];
        match self.dir_mode {
            DirMode::Linear => match &self.lin_path {
                None => {
                    let mut m: HashMap<&str, (Agg, usize)> = HashMap::new();
                    for (i, d) in self.sdir.iter().enumerate() {
                        let e = m.entry(d.as_str()).or_insert((Agg::default(), i));
                        self.agg_add(&mut e.0, i);
                    }
                    for (d, (ag, first)) in m {
                        let n = ag.n;
                        let p = Path::new(d);
                        let name = dir_name(p);
                        let parent = p.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                        if name_ok(&format!("{name} {parent}")) {
                            folders.push(FolderRow { agg: ag, art_song: Some(first), sub: format!("{} - {}", plural(n), parent), name, path: d.to_string(), recursive: false });
                        }
                    }
                }
                Some(p) => songs = (0..self.songs.len()).filter(|&i| self.sdir[i] == *p).collect(),
            },
            DirMode::Tree => match self.tree_eff() {
                None => {
                    for root in &self.folders {
                        let inside: Vec<usize> = (0..self.sdir.len()).filter(|&i| Path::new(self.sdir[i].as_str()).starts_with(root)).collect();
                        let n = inside.len();
                        let name = dir_name(Path::new(root));
                        if name_ok(&name) {
                            let mut ag = Agg::default();
                            for &i in &inside {
                                self.agg_add(&mut ag, i);
                            }
                            folders.push(FolderRow { agg: ag, art_song: inside.first().copied(), sub: plural(n), name, path: root.clone(), recursive: true });
                        }
                    }
                }
                Some(p) => {
                    let pp = Path::new(&p);
                    let mut m: HashMap<String, (Agg, usize)> = HashMap::new();
                    for (i, d) in self.sdir.iter().enumerate() {
                        let dp = Path::new(d.as_str());
                        if dp == pp {
                            songs.push(i);
                        } else if let Ok(rel) = dp.strip_prefix(pp) {
                            if let Some(c) = rel.components().next() {
                                let e = m.entry(c.as_os_str().to_string_lossy().into_owned()).or_insert((Agg::default(), i));
                                self.agg_add(&mut e.0, i);
                            }
                        }
                    }
                    for (name, (ag, first)) in m {
                        let n = ag.n;
                        if name_ok(&name) {
                            folders.push(FolderRow { agg: ag, art_song: Some(first), sub: plural(n), path: pp.join(&name).to_string_lossy().into_owned(), name, recursive: true });
                        }
                    }
                }
            },
        }
        let tree = self.dir_mode == DirMode::Tree;
        let (fk, fd) = if tree || self.lin_path.is_some() { self.sorts[1] } else { self.sorts[2] };
        let folders = self.sort_folder_rows(folders, fk, fd, tree);
        songs.retain(|&i| terms.iter().all(|t| self.hay[i].contains(t)));
        let (sk, sd) = self.sorts[1];
        let sub: Vec<Arc<Song>> = songs.iter().map(|&i| self.songs[i].clone()).collect();
        let ord = qsort::order(&sub, sk, sd, &self.stats, &self.added);
        let songs: Vec<usize> = ord.into_iter().map(|k| songs[k]).collect();
        folders.into_iter().map(Row::Folder).chain(songs.into_iter().map(Row::Song)).collect()
    }

    fn agg_add(&self, a: &mut Agg, i: usize) {
        let s = &self.songs[i];
        let added = self.added.get(&s.path).copied().unwrap_or(0);
        let (n, last) = self.stats.get(&s.path).copied().unwrap_or((0, 0));
        if a.n == 0 || (added != 0 && (a.added == 0 || added < a.added)) {
            a.added = added;
        }
        a.n += 1;
        a.modified = a.modified.max(s.mtime);
        a.size += s.size;
        a.plays += u64::from(n);
        a.last = a.last.max(last);
    }

    /// HTML folder sort: numeric keys compare value (x direction) then name; `sub` (tree) = other keys sort by name ascending.
    fn sort_folder_rows(&self, v: Vec<FolderRow>, by: QSort, desc: bool, sub: bool) -> Vec<FolderRow> {
        use std::cmp::Ordering;
        let numeric = matches!(by, QSort::Count | QSort::Modified | QSort::Added | QSort::Size | QSort::Plays | QSort::LastPlayed);
        let keys: Vec<(String, String, i64)> = v
            .iter()
            .map(|f| {
                let nv = match by {
                    QSort::Count => f.agg.n as i64,
                    QSort::Modified => f.agg.modified,
                    QSort::Added => f.agg.added,
                    QSort::Size => f.agg.size as i64,
                    QSort::Plays => f.agg.plays as i64,
                    QSort::LastPlayed => f.agg.last,
                    _ => 0,
                };
                (qsort::skey(&f.name), qsort::skey(&f.path), nv)
            })
            .collect();
        let flip = |o: Ordering| if desc { o.reverse() } else { o };
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|&a, &b| {
            let (x, y) = (&keys[a], &keys[b]);
            if numeric {
                flip(x.2.cmp(&y.2)).then_with(|| x.0.cmp(&y.0))
            } else if sub {
                x.0.cmp(&y.0)
            } else if by == QSort::Path {
                flip(x.1.cmp(&y.1)).then_with(|| x.0.cmp(&y.0))
            } else {
                flip(x.0.cmp(&y.0))
            }
        });
        let mut slots: Vec<Option<FolderRow>> = v.into_iter().map(Some).collect();
        idx.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    fn parse_sorts(v: Option<&str>) -> [(QSort, bool); 3] {
        // user default for every library list: Date modified, newest first (a saved choice overrides it)
        let mut out = [(QSort::Modified, true); 3];
        if let Some(v) = v {
            for (i, part) in v.split('|').take(3).enumerate() {
                if let Some((k, d)) = part.split_once(',') {
                    if let Some(q) = QSort::from_key(k) {
                        out[i] = (q, d == "1");
                    }
                }
            }
        }
        out
    }

    fn save_sorts(&self) {
        let s: Vec<String> = self.sorts.iter().map(|(k, d)| format!("{},{}", k.key(), u8::from(*d))).collect();
        self.put("sorts", &s.join("|"));
    }

    /// Which sort list the library funnel edits (HTML sortTab): 0 Songs, 1 inside a folder / tree, 2 Directory folder list.
    fn sort_ctx(&self) -> Option<usize> {
        match self.tab {
            Tab::Songs => Some(0),
            Tab::Dir => Some(if self.dir_mode == DirMode::Tree || self.lin_path.is_some() { 1 } else { 2 }),
            _ => None,
        }
    }

    /// Songs of a folder (and of its sub-folders when `recursive`), in folder then file-name order.
    fn folder_songs(&self, path: &str, recursive: bool) -> Vec<Arc<Song>> {
        let pp = Path::new(path);
        let mut v: Vec<usize> = (0..self.songs.len())
            .filter(|&i| if recursive { Path::new(self.sdir[i].as_str()).starts_with(pp) } else { self.sdir[i] == path })
            .collect();
        v.sort_by_cached_key(|&i| (self.sdir[i].to_lowercase(), file_stem(&self.songs[i].path).to_lowercase()));
        v.into_iter().map(|i| self.songs[i].clone()).collect()
    }


    fn now_ms() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }

    fn set_tab(&mut self, t: Tab) {
        if self.tab != t {
            self.tab = t;
            self.group = None;
            self.dirty = true;
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.put("tab", t.key());
        }
    }

    fn toggle_pin(&mut self, key: &str) {
        let on = !self.pins.contains(key);
        if on {
            self.pins.insert(key.to_string());
        } else {
            self.pins.remove(key);
        }
        db::set_pin(&self.db, key, on);
        if self.tab == Tab::Pinned {
            self.dirty = true;
        }
        self.status = if on { "Pinned".into() } else { "Unpinned".into() };
    }

    fn toggle_fav(&mut self, path: &str) {
        let on = !self.favs.contains(path);
        if on {
            self.favs.insert(path.to_string());
        } else {
            self.favs.remove(path);
        }
        db::set_fav(&self.db, path, on);
        if self.cur.and_then(|i| self.queue.get(i)).is_some_and(|s| s.path == path) {
            self.fav_req = Some(on); // HTML: favBurst only when it is the playing song
        }
        if self.tab == Tab::Favs {
            self.dirty = true;
        }
        self.status = if on { "Added to favourites".into() } else { "Removed from favourites".into() };
    }

    /// HTML playStart / playTick: last played is set when a song starts, the play count goes up after min(30 s, half the song).
    fn stats_tick(&mut self) {
        let Some(path) = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone()) else { return };
        let Some(e) = &self.engine else { return };
        let dur = self.cur.and_then(|c| self.queue.get(c)).map_or(0.0, |s| if s.dur > 0.0 { s.dur as f64 } else { e.duration(&s.path).unwrap_or(0.0) });
        if !e.is_playing() {
            return;
        }
        let pos = e.position();
        if !self.last_set {
            self.last_set = true;
            let n = self.stats.get(&path).map_or(0, |x| x.0);
            let now = Self::now_ms();
            self.stats.insert(path.clone(), (n, now));
            db::put_stat(&self.db, &path, n, now);
        }
        // listened time: a step that matches the wall clock is playing, any other step (either way) is a seek and does not count
        // (a step is playing when it matches the wall clock: a long gap between frames, minimized window or UI stall, still counts)
        let at = Instant::now();
        let wall = self.stat_at.map_or(0.0, |t| at.duration_since(t).as_secs_f64());
        self.stat_at = Some(at);
        let step = pos - self.stat_pos;
        if step >= 0.0 && (step - wall).abs() < 1.5 {
            self.listened += step;
        }
        self.stat_pos = pos;
        if !self.cnt_done && self.listened >= 30.0f64.min((if dur > 0.0 { dur } else { 60.0 }) * 0.5) {
            self.cnt_done = true;
            let n = self.stats.get(&path).map_or(0, |x| x.0) + 1;
            let now = Self::now_ms();
            self.stats.insert(path.clone(), (n, now));
            db::put_stat(&self.db, &path, n, now);
        }
    }

    /// More menu lists (HTML SMART): recently added / played, favourites, most played, not played.
    /// The group a song belongs to in an Albums / Artists / Genres tab ("" = none).
    fn group_of(t: Tab, s: &Song) -> &str {
        match t {
            Tab::Albums => s.album.as_str(),
            Tab::Artists => s.artist.as_str(),
            Tab::Years => s.year.as_str(),
            _ => s.genre.as_str(),
        }
    }

    /// True if the song belongs to the group `key` of tab `t` (artists and genres match every name of a multi-name tag).
    fn in_group(t: Tab, s: &Song, key: &str) -> bool {
        let raw = Self::group_of(t, s);
        if raw == key {
            return true;
        }
        if matches!(t, Tab::Albums) && !key.is_empty() {
            return raw.eq_ignore_ascii_case(key) || (!raw.is_ascii() && raw.to_lowercase() == key.to_lowercase());
        }
        if matches!(t, Tab::Artists | Tab::Genres) && !key.is_empty() {
            let k = key.to_lowercase();
            return tag_parts(raw).iter().any(|x| x.to_lowercase() == k);
        }
        false
    }

    /// HTML openCollection: jump to the artist / album page of a tag (links under the cover and in the player bar).
    fn open_tag(&mut self, t: Tab, name: &str, _now: f64) {
        if name.is_empty() {
            return;
        }
        self.search.clear();
        if self.tab != t {
            self.set_tab(t);
        }
        self.group = Some(name.to_string());
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
        self.pview = 0;
        self.kb = None;
    }

    fn group_label(t: Tab, key: &str) -> String {
        if !key.is_empty() {
            return key.to_string();
        }
        match t {
            Tab::Albums => "Unknown album".into(),
            Tab::Artists => "Unknown artist".into(),
            Tab::Years => "No year".into(),
            _ => "No genre".into(),
        }
    }

    /// Songs behind a folder / group / playlist row, for the menu of that row. The menu code runs at every frame while the menu is open, and
    /// the list costs a pass over the whole library: it is made once and reused while frames follow each other within half a second.
    /// (A gap longer than that, or another row, or a reload of the library: made again, so edits made meanwhile are seen.)
    fn menu_songs(&self, now: f64, tab: Tab, grouped: bool, path: &str, recursive: bool) -> Arc<Vec<Arc<Song>>> {
        let key = (tab, grouped, path.to_string(), recursive, self.songs.len());
        let mut g = self.menu_ls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = g.as_mut() {
            if m.key == key && now - m.seen < 0.5 {
                m.seen = now;
                return m.songs.clone();
            }
        }
        let songs = Arc::new(if grouped { self.group_songs(tab, path) } else { self.folder_songs(path, recursive) });
        *g = Some(MenuLs { key, seen: now, songs: songs.clone() });
        songs
    }

    /// Songs of one group, in the order the HTML shows them (album: track order; artist: album then track; genre: artist, album, track).
    fn group_songs(&self, t: Tab, key: &str) -> Vec<Arc<Song>> {
        if t == Tab::Playlists {
            return self.pl_songs(key);
        }
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        let mut v: Vec<usize> = (0..s.len()).filter(|&i| Self::in_group(t, &s[i], key)).collect();
        match t {
            Tab::Albums => v.sort_by_cached_key(|&i| (s[i].track, lc(&s[i].title))),
            Tab::Artists => v.sort_by_cached_key(|&i| (lc(&s[i].album), s[i].track, lc(&s[i].title))),
            _ => v.sort_by_cached_key(|&i| (lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title))),
        }
        v.into_iter().map(|i| s[i].clone()).collect()
    }

    /// Albums / Artists / Genres: the list of groups, or the songs of the opened group.
    fn build_group_rows(&self, t: Tab, terms: &[&str]) -> Vec<Row> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        if let Some(key) = &self.group {
            let mut v: Vec<usize> = (0..s.len()).filter(|&i| Self::in_group(t, &s[i], key.as_str())).collect();
            match t {
                Tab::Albums => v.sort_by_cached_key(|&i| (s[i].track, lc(&s[i].title))),
                Tab::Artists => v.sort_by_cached_key(|&i| (lc(&s[i].album), s[i].track, lc(&s[i].title))),
                _ => v.sort_by_cached_key(|&i| (lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title))),
            }
            return v.into_iter().filter(|&i| terms.iter().all(|x| self.hay[i].contains(x))).map(Row::Song).collect();
        }
        let table = self.group_table(t);
        table.iter().filter(|(l, _)| terms.iter().all(|x| l.contains(x))).map(|(_, f)| Row::Folder(f.clone())).collect()
    }

    /// Every group row of tab `t` with its lower case `name sub` text. Built once per library (`grp`, cleared in `reload_songs`).
    fn group_table(&self, t: Tab) -> Arc<Vec<(String, FolderRow)>> {
        if let Some((_, r)) = self.grp.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == t) {
            return r.clone();
        }
        let r = Arc::new(self.group_table_build(t));
        self.grp.lock().unwrap_or_else(|e| e.into_inner()).push((t, r.clone()));
        r
    }

    fn group_table_build(&self, t: Tab) -> Vec<(String, FolderRow)> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        // key -> (songs, first song index). Like the HTML the songs are taken in the current sort order: the group's cover is
        // the first song that has a picture (`best`), its artist the first non-empty artist tag (`fa`).
        // v0.11e: always Title order (the HTML default; the exe's own default sort is Date modified), so the album row shows
        // the same cover / artist as the HTML
        // v0.11g: names are grouped without regard to case like the HTML (key = lower case, shown name = first song's tag)
        let ci = matches!(t, Tab::Albums | Tab::Artists | Tab::Genres);
        let mut m: HashMap<String, (usize, usize)> = HashMap::new();
        let mut disp: HashMap<String, &str> = HashMap::new();
        let mut best: HashMap<String, usize> = HashMap::new();
        let mut fa: HashMap<String, usize> = HashMap::new();
        for &i in self.title_ord.iter() {
            let x = &s[i];
            let ks: Vec<&str> = if t == Tab::Artists || t == Tab::Genres {
                // HTML artistParts / genreParts: a song counts for every name in its tag
                let ps = tag_parts(if t == Tab::Artists { x.artist.as_str() } else { x.genre.as_str() });
                if ps.is_empty() && t == Tab::Artists {
                    vec![""]
                } else {
                    ps
                }
            } else if (t == Tab::Genres && x.genre.is_empty()) || (t == Tab::Years && x.year.is_empty()) {
                vec![]
            } else {
                vec![Self::group_of(t, x)]
            };
            for k in ks {
                let lk = if ci { k.to_lowercase() } else { k.to_string() };
                disp.entry(lk.clone()).or_insert(k);
                m.entry(lk.clone()).or_insert((0, i)).0 += 1;
                if x.piclen != 0 {
                    best.entry(lk.clone()).or_insert(i);
                }
                if !x.artist.is_empty() {
                    fa.entry(lk).or_insert(i);
                }
            }
        }
        let mut groups: Vec<(String, &str, (usize, usize))> = m.into_iter().map(|(lk, v)| {
            let k = disp[&lk];
            (lk, k, v)
        }).collect();
        if t == Tab::Years {
            groups.sort_by_cached_key(|(_, k, _)| std::cmp::Reverse(k.parse::<u32>().unwrap_or(0))); // newest year first
        } else {
            groups.sort_by_cached_key(|(_, k, _)| (k.is_empty(), qsort::lower_fold(k)));
        }
        groups
            .into_iter()
            .map(|(lk, k, (n, first))| {
                let name = Self::group_label(t, k);
                let sub = match t {
                    Tab::Albums => {
                        let a = fa.get(&lk).and_then(|&i| tag_parts(s[i].artist.as_str()).into_iter().next()).unwrap_or("");
                        if a.is_empty() { plural(n) } else { format!("{} \u{b7} {}", a, plural(n)) }
                    }
                    _ => plural(n),
                };
                let l = lc(&format!("{name} {sub}"));
                (l, FolderRow { agg: Agg::default(), art_song: Some(best.get(&lk).copied().unwrap_or(first)), name, sub, path: k.to_string(), recursive: false })
            })
            .collect()
    }

    fn smart_rows(&self, t: Tab, terms: &[&str]) -> Vec<Row> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        let n_of = |i: usize| self.stats.get(&s[i].path).map_or(0, |x| x.0);
        let last_of = |i: usize| self.stats.get(&s[i].path).map_or(0, |x| x.1);
        let mut v: Vec<usize> = (0..s.len()).collect();
        match t {
            Tab::RecentAdd => {
                v.sort_by_cached_key(|&i| (std::cmp::Reverse(s[i].mtime), lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title)));
                v.truncate(200);
            }
            Tab::RecentPlay => {
                v.retain(|&i| last_of(i) > 0);
                v.sort_by_key(|&i| std::cmp::Reverse(last_of(i)));
                v.truncate(200);
            }
            Tab::Favs => {
                v.retain(|&i| self.favs.contains(&s[i].path));
                v.sort_by_cached_key(|&i| lc(&s[i].title));
            }
            Tab::MostPlayed => {
                v.retain(|&i| n_of(i) > 0);
                v.sort_by_key(|&i| (std::cmp::Reverse(n_of(i)), std::cmp::Reverse(last_of(i))));
                v.truncate(200);
            }
            _ => {
                v.retain(|&i| n_of(i) == 0);
                v.sort_by_cached_key(|&i| lc(&s[i].title));
            }
        }
        v.into_iter().filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).map(Row::Song).collect()
    }

    /// Pinned tab: pinned folders first, then pinned songs.
    fn build_pinned_rows(&self, terms: &[&str]) -> Vec<Row> {
        // HTML pinnedItems: sections Playlists (pin key `p:<name>`), Folders (`d:`), Artists / Albums / Genres (`g:<kind>:<key>`), Songs (`t:`)
        let mut rows: Vec<Row> = vec![];
        let add = |rows: &mut Vec<Row>, title: &'static str, items: Vec<Row>| {
            if !items.is_empty() {
                rows.push(Row::Head { title, n: items.len(), all: None });
                rows.extend(items);
            }
        };
        let pls: Vec<Row> = self.pl_rows(terms).into_iter().filter(|r| matches!(r, Row::Folder(f) if self.pins.contains(&format!("p:{}", self.pl_name_of(&f.path))))).collect();
        add(&mut rows, "Playlists", pls);
        let mut dirs: Vec<&str> = self.pins.iter().filter_map(|k| k.strip_prefix("d:")).collect();
        dirs.sort_by_key(|d| d.to_lowercase());
        let mut drows: Vec<Row> = vec![];
        for d in dirs {
            let name = dir_name(Path::new(d));
            let l = name.to_lowercase();
            if !terms.iter().all(|t| l.contains(t)) {
                continue;
            }
            let pp = Path::new(d);
            let inside: Vec<usize> = (0..self.songs.len()).filter(|&i| Path::new(self.sdir[i].as_str()).starts_with(pp)).collect();
            if inside.is_empty() {
                continue;
            }
            drows.push(Row::Folder(FolderRow { agg: Agg::default(), art_song: inside.first().copied(), name, sub: plural(inside.len()), path: d.to_string(), recursive: true }));
        }
        add(&mut rows, "Folders", drows);
        for (kind, tab, title) in [("artist", Tab::Artists, "Artists"), ("album", Tab::Albums, "Albums"), ("genre", Tab::Genres, "Genres")] {
            let pre = format!("g:{kind}:");
            if !self.pins.iter().any(|k| k.starts_with(&pre)) {
                continue;
            }
            let g: Vec<Row> = self.build_group_rows(tab, terms).into_iter().filter(|r| matches!(r, Row::Folder(f) if self.pins.contains(&format!("{pre}{}", f.path.to_lowercase())))).collect();
            add(&mut rows, title, g);
        }
        let mut songs: Vec<usize> = (0..self.songs.len()).filter(|&i| self.pins.contains(&format!("t:{}", self.songs[i].path))).filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).collect();
        songs.sort_by_cached_key(|&i| self.songs[i].title.to_lowercase());
        add(&mut rows, "Songs", songs.into_iter().map(Row::Song).collect());
        rows
    }
}
