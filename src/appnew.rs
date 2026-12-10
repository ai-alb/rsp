// Moved out of app.rs in v1.9zr, no change (same module scope via `include!`).
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        let db = db::open().expect("cannot open the library database");
        let (engine, engine_err) = match Engine::new() {
            Ok(e) => (Some(e), String::new()),
            Err(e) => (None, e),
        };
        let volume = db::get_setting(&db, "volume").and_then(|v| v.parse().ok()).unwrap_or(0.8f32);
        if let Some(e) = &engine {
            e.set_volume(volume);
        }
        let shuffle = db::get_setting(&db, "shuffle").as_deref() == Some("1");
        let viewer = db::get_setting(&db, "viewer_path").unwrap_or_default();
        let keymap = Keymap::load(&db::get_setting(&db, "keys").unwrap_or_default());
        let cover_q: u8 = match db::get_setting(&db, "cover_q").as_deref() {
            Some("640") => 1,
            Some("1200") => 2,
            _ => 0,
        };
        let repeat = match db::get_setting(&db, "repeat").as_deref() {
            Some("all") => Repeat::All,
            Some("one") => Repeat::One,
            _ => Repeat::Off,
        };
        let zoom = zoom_load(&db);
        cc.egui_ctx.set_zoom_factor(zoom);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false); // own Ctrl + / - / 0 (saved, keeps the minimum window size)
        setup_style(&cc.egui_ctx);
        setup_fonts(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let tab = Tab::Dir; // the app always opens on the Directory tab (user request); the last tab is no longer restored
        let pins = db::load_pins(&db);
        let favs = db::load_favs(&db);
        let stats = db::load_stats(&db);
        let dir_mode = if db::get_setting(&db, "dirmode").as_deref() == Some("tree") { DirMode::Tree } else { DirMode::Linear };
        let th = db::get_setting(&db, "theme").map(|v| theme::Theme::parse(&v)).unwrap_or_default();
        let pane_sw: Option<f32> = db::get_setting(&db, "pane_sw").and_then(|v| v.parse().ok());
        let pane_np: Option<f32> = db::get_setting(&db, "pane_qw").and_then(|v| v.parse().ok());
        let win0: (f32, f32, bool) = db::get_setting(&db, "win")
            .and_then(|v| {
                let p: Vec<&str> = v.split(',').collect();
                Some((p.first()?.parse().ok()?, p.get(1)?.parse().ok()?, p.get(2)? == &"1"))
            })
            .unwrap_or((0.0, 0.0, false));
        let sorts0 = Self::parse_sorts(db::get_setting(&db, "sorts").as_deref());
        let added0 = db::load_added(&db);
        let playlists0: Vec<Playlist> = db::load_playlists(&db).into_iter().map(|(id, name, keys)| Playlist { id, name, keys }).collect();
        let plsort0: (u8, bool) = db::get_setting(&db, "plsort")
            .and_then(|v| {
                let mut it = v.split(',');
                Some((it.next()?.parse().ok()?, it.next()? == "1"))
            })
            .unwrap_or((0, false));
        let mut app = App {
            art: ArtCache::new(&cc.egui_ctx),
            folders: db::folders(&db),
            db,
            engine,
            engine_err,
            engine_lost: None,
            engine_retry: Instant::now(),
            engine_probe: None,
            songs: vec![],
            hay: vec![],
            title_ord: Arc::new(vec![]),
            grp: std::sync::Mutex::new(vec![]),
            menu_ls: std::sync::Mutex::new(None),
            sdir: vec![],
            view: vec![],
            rows: vec![],
            row_songs: 0,
            row_folders: 0,
            tab,
            dir_mode,
            lin_path: None,
            group: None,
            show_path: None,
            hl: None,
            q_hl: None,
            show_q: false,
            lib_view_h: 600.0,
            tree_path: None,
            nav_gen: 0,
            search: String::new(),
            sorts: sorts0,
            added: added0,
            dirty: true,
            queue: vec![],
            cur: None,
            shuffle,
            repeat,
            volume,
            vol_before: if volume > 0.0 { volume } else { 0.8 },
            seeking: None,
            scan_rx: None,
            lib_job: None,
            status: String::new(),
            q_drag: None,
            q_view: egui::Rect::NOTHING,
            flash: None,
            flash_ms: 3500,
            tab_wheel: TabWheel::default(),
            q_search: String::new(),
            q_hits: Arc::new(vec![]),
            q_hits_key: (String::new(), 0),
            q_sort: None,
            q_sort_desc: false,
            q_prev: None,
            pins,
            favs,
            stats,
            pre_sent: None,
            pre_prev: None,
            hov_cand: None,
            hov_id: None,
            hov_since: 0.0,
            hov_sent: None,
            shuf_next: None,
            cnt_done: false,
            listened: 0.0,
            stat_pos: 0.0,
            stat_at: None,
            last_set: false,
            q_center: true,
            hist: vec![],
            q_off: 0.0,
            q_view_h: 0.0,
            pane_sw,
            pane_np,
            win_seen: win0,
            win_saved: win0,
            win_changed: 0.0,
            volw: crate::fx::VolWheel::new(),
            vhud_t: -10.0,
            fav_req: None,
            fav_fx: None,
            play_fx: crate::fx::BtnFx::new(),
            art_fx: crate::fx::ArtFx::new(),
            zoom,
            cover_q,
            viewer,
            art_hi_t: None,
            bar_rect: egui::Rect::NOTHING,
            seek_rect: egui::Rect::NOTHING,
            np_rect: egui::Rect::NOTHING,
            viz_rect: egui::Rect::NOTHING,
            q_req: None,
            lib_req: None,
            lib_sc: crate::scroll::Scroller::new(),
            q_sc: crate::scroll::Scroller::new(),
            ly: crate::lyrics::State::new(false, Default::default()),
            lyp: None,
            lyed: None,
            ly_job: None,
            details: None,
            arted: None,
            taged: None,
            tf: None,
            tlp: None,
            ly_ask: None,
            ly_sc: crate::scroll::Scroller::new(),
            ed_sc: crate::scroll::Scroller::new(),
            q_sel_mode: false,
            q_sel: std::collections::HashSet::new(),
            q_sel_last: None,
            q_rc: None,
            q_rc_until: 0.0,
            pos_saved: Instant::now(),
            tint: theme::TintAnim::new(),
            th,
            th_open: false,
            pview: 0,
            want_np: false,
            view_init: false,
            wd_cand: None,
            wd_stage: 0,
            wd_frames: 0,
            wd_to: egui::Pos2::ZERO,
            wd_rel: egui::Vec2::ZERO,
            mv_pos: None,
            is_phone: false,
            was_phone: None,
            full_search: false,
            full_songs: Vec::new(),
            full_kind: Default::default(),
            help_open: false,
            keymap,
            kb_cap: None,
            kb_conf: None,
            kb_msg: String::new(),
            kb: None,
            back_focus: None,
            az_first: [-1; 27],
            az_on: false,
            az_cur: 27,
            az_until: 0.0,
            az_bub_until: 0.0,
            az_drag: false,
            az_last_off: 0.0,
            navh: Vec::new(),
            navi: 0,
            focus_search: false,
            lib_off: 0.0,
            lib_list: egui::Rect::NOTHING,
            compact: true,
            name_file: None,
            mv_open: false,
            mvb_rect: egui::Rect::NOTHING,
            th_btn: egui::Rect::NOTHING,
            viz: crate::viz::Viz::new(),
            eq: crate::eq::Eq::new(),
            sqw: crate::seekwave::SeekWave::new(),
            tint_key: String::new(),
            tint_ready: false,
            seek_to: None,
            playlists: playlists0,
            pl_pop: None,
            pl_sort: plsort0,
            rng: 0x9E3779B97F4A7C15 ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64),
        };
        app.compact = db::get_setting(&app.db, "compact").as_deref() != Some("0");
        app.name_file = db::get_setting(&app.db, "nm").map(|v| v == "file");
        let style = db::get_setting(&app.db, "lyset").map(|v| crate::lyrics::Style::parse(&v)).unwrap_or_default();
        app.ly = crate::lyrics::State::new(db::get_setting(&app.db, "pane").as_deref() == Some("lyrics"), style);
        db::roman_clear(&app.db); // names looked up online by v1.5x builds: no longer used
        crate::roman::set_on(db::get_setting(&app.db, "rom").as_deref() != Some("0"));
        crate::trans::set_on(db::get_setting(&app.db, "trans").as_deref() != Some("0"));
        crate::trans::set_context(db::get_setting(&app.db, "transctx").as_deref() != Some("0"));
        crate::trans::set_netease(db::get_setting(&app.db, "nete").as_deref() != Some("0"));
        crate::trans::set_lyrics(db::get_setting(&app.db, "lytr").as_deref() != Some("0"));
        crate::trans::set_official_tags(db::get_setting(&app.db, "offt").as_deref() != Some("0"));
        crate::trans::seed(db::trans_load(&app.db));
        crate::trans::seed_official(db::off_load(&app.db));
        {
            let c = cc.egui_ctx.clone();
            crate::trans::set_repaint(Box::new(move || rp(&c))); // a finished translation needs a redraw
        }
        crate::roman::over_load();
        crate::official::set_on(db::get_setting(&app.db, "official").as_deref() != Some("0"));
        crate::official::seed(db::official_load(&app.db));
        {
            let c = cc.egui_ctx.clone();
            crate::official::set_repaint(Box::new(move || rp(&c))); // a finished lookup needs a redraw
        }
        crate::jadict::load_bg(&cc.egui_ctx);
        app.reload_songs();
        app.restore_queue();
        if !app.folders.is_empty() {
            app.start_scan(&cc.egui_ctx, false);
        }
        app
    }

    /// Picks the cover colour of the playing song and starts the .8 s colour fade (setTint in the HTML).
    fn update_tint(&mut self, ctx: &egui::Context, now: f64) {
        let song = self.cur.and_then(|i| self.queue.get(i)).cloned();
        let key = match &song {
            Some(s) => {
                let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                crate::art::base_key(&s.path, &dir, &s.album, s.piclen)
            }
            None => String::new(),
        };
        if key != self.tint_key {
            self.tint_key = key;
            self.tint_ready = false;
        }
        if self.tint_ready {
            return;
        }
        match &song {
            None => {
                let (t, ac) = theme::fallback(&self.th);
                self.tint.set(t, ac, now);
                self.tint_ready = true;
            }
            Some(s) => {
                let _ = art_of(&self.art, s, false); // makes sure the cover is being loaded
                let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                match self.art.pixels32(&s.path, &dir, &s.album, s.piclen) {
                    Some(Some(px)) => {
                        let (c1, c2) = theme::pick(&self.th, &px);
                        let (t, ac) = theme::make(&self.th, c1, c2);
                        self.tint.set(t, ac, now);
                        self.tint_ready = true;
                    }
                    Some(None) => {
                        let (t, ac) = theme::fallback(&self.th);
                        self.tint.set(t, ac, now);
                        self.tint_ready = true;
                    }
                    None => ctx.request_repaint_after(Duration::from_millis(60)),
                }
            }
        }
    }

    fn say(&mut self, msg: &str) {
        self.status = msg.to_string();
        self.flash = Some((Instant::now(), msg.to_string()));
        self.flash_ms = 3500;
    }

    fn toggle_compact(&mut self) {
        self.compact = !self.compact;
        self.put("compact", if self.compact { "1" } else { "0" });
        self.say(if self.compact { "Compact mode: symbols" } else { "Normal mode: words" });
    }

    /// HTML effName(): file names in the Directory until the toggle is used.
    fn eff_file(&self) -> bool {
        self.name_file.unwrap_or(self.tab == Tab::Dir)
    }

    fn toggle_name_mode(&mut self) {
        let f = !self.eff_file();
        self.name_file = Some(f);
        self.put("nm", if f { "file" } else { "tag" });
        self.say(if f { "Showing file names everywhere" } else { "Showing tag titles everywhere" });
    }

    fn put(&self, k: &str, v: &str) {
        db::set_setting(&self.db, k, v);
    }

    /// Saves the volume only when it differs from the last saved value (R136): a held press or a drag without movement writes nothing.
    fn put_volume(&self, v: f32) {
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);
        if LAST.swap(v.to_bits(), std::sync::atomic::Ordering::Relaxed) != v.to_bits() {
            self.put("volume", &v.to_string());
        }
    }
}
