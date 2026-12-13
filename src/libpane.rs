// Moved out of `fn ui` in app.rs in v1.9zs (split): the panel closure body as a method, captured locals passed as arguments.
impl App {
    #[allow(clippy::too_many_arguments)]
    fn lib_pane(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, phone: bool, th: &theme::Theme, ac: egui::Color32, lib_a: egui::Color32, lib_b: egui::Color32, lib_rect: &mut egui::Rect) {
        *lib_rect = ui.max_rect();
        theme::grad(ui.painter(), ui.max_rect(), lib_a, lib_b, th);
        // #list has padding 0 8; header, tabs and search start at 16 (an extra 8 at the start of each of those rows)
        contained(ui, egui::Margin::symmetric(8, 0), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(12.0);
        let idle = self.scan_rx.is_none() && !self.folders.is_empty();
        let mut remove: Option<String> = None;
        self.lib_head(ui, ctx, phone, idle, ac, &mut remove);
        if !self.engine_err.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, format!("Audio unavailable: {}", self.engine_err));
        }
        ui.add_space(12.0);
        self.lib_tabs(ui);
        ui.add_space(12.0);
        // #sw: padding 4 16 8, gap 6; the box takes what the 32 px circles leave
        self.lib_search(ui, ac);
        ui.add_space(8.0);
        // .stat: padding 0 16 6, .78rem, green
        self.lib_stat(ui);
        ui.add_space(6.0);
        // Directory: inside a folder show back, cover, name, shuffle and play
        let mut pl_out: Vec<(u8, egui::Pos2, String)> = vec![]; // playlist menu rows (pl_menu)
        let pl_open_id: Option<i64> = if self.tab == Tab::Playlists { self.group.as_deref().and_then(|k| k.parse().ok()) } else { None };
        let mut go_back = false;
        let mut play_all = false;
        let mut shuf_all = false;
        self.lib_dirhead(ui, pl_open_id, &mut pl_out, &mut go_back, &mut play_all, &mut shuf_all);
        if let Some(f) = remove {
            self.ly_ask = Some(LyAsk::RemoveFolder(f)); // asks first (R144), `ly_ask_ui` does the removal
        }
        ui.add_space(6.0);

        let cur_path = self.cur.and_then(|i| self.queue.get(i)).map(|s| s.path.clone());
        let row_h = LIST_ROW_H;
        let n = self.rows.len();
        let in_dir = self.tab == Tab::Dir;
        let lib_file = self.eff_file();
        let grouped_tab = self.tab.grouped();
        let tab_now = self.tab;
        let audio_on = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let cur_dir = cur_path.as_deref().and_then(|p| Path::new(p).parent()).map(|p| p.to_string_lossy().into_owned());
        let full = self.full_on();
        let idle_scan = self.scan_rx.is_none();
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut lib_sa = egui::ScrollArea::vertical().id_salt(("lib_scroll", self.nav_gen)).auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        let lib_req = self.lib_req.take();
        self.lib_sc.set_rows(row_h, 8.0 + 48.0); // cover: x 8, 48 wide (`librows.rs`)
        if let Some(y) = self.lib_sc.pre(ctx, lib_req) {
            lib_sa = lib_sa.vertical_scroll_offset(y);
        }
        let over = self.lib_sc.over();
        let kb_l = self.kb_row(KB_LIB);
        let az_pad = if self.az_on { AZ_PAD } else { 0.0 };
        let cx = LibRowCx { cur_path, cur_dir, row_h, n, in_dir, lib_file, grouped_tab, tab_now, audio_on, full, idle_scan, kb_l, pl_open_id, now };
        let mut o = LibRowOut { pl_out, ..Default::default() };
        let lib_out = lib_sa.show_rows(ui, row_h, n, |ui, range| {
            // overscroll: the rows move, the clip stays (it is moved along with the shapes, so shift it first)
            ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
            ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
            if az_pad > 0.0 {
                ui.set_max_width(ui.available_width() - az_pad); // #lw.hasidx #list{padding-right:26px}
            }

            self.lib_rows(ui, range, &cx, &mut o);
            });
        });
        self.lib_after(ui, ctx, lib_out.inner_rect, lib_out.content_size.y, lib_out.state.offset().y, ac, n, kb_l, full, o, shuf_all, go_back, play_all);
        });
    }

    /// After the list: runs what the rows picked (menus, plays, pins, navigation) and updates the list view state.
    #[allow(clippy::too_many_arguments)]
    fn lib_after(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, inner: egui::Rect, content_h: f32, off: f32, ac: egui::Color32, n: usize, kb_l: Option<usize>, full: bool, o: LibRowOut, shuf_all: bool, go_back: bool, play_all: bool) {
        let LibRowOut { mut pl_out, pl_adds, pl_ops, play, hov_ri, see, nav, open_group, det_req, ly_req, locs, tog_play, rescans, toggles, acts } = o;
        self.lib_view_h = inner.height();
        self.lib_off = off;
        self.lib_list = inner;
        for (k, p) in locs {
            self.loc_action(ctx, k, &p);
        }
        for l in ly_req {
            self.ly_menu_songs(ctx, l);
        }
        if let Some(p) = det_req {
            self.details_open(&p);
        }
        self.pl_menu_run(ctx, std::mem::take(&mut pl_out));
        for (k, id, p) in pl_ops {
            match k {
                0 => self.pl_move(id, &p, -1),
                1 => self.pl_move(id, &p, 1),
                _ => self.pl_remove(id, &p),
            }
        }
        for (l, at, qs) in pl_adds {
            self.pl_open(l, at, qs);
        }
        if let Some(d) = rescans.into_iter().next() {
            self.start_scan_of(ctx, vec![d], false);
        }
        self.lib_sc.post(ui.layer_id(), inner, content_h, off);
        self.lib_sc.glow(ui.painter(), inner, ac);
        if let Some(y) = hsb(ui, "lib", inner, content_h, off, 0.0) {
            self.lib_req = Some(y);
        }
        self.az_ui(ui, inner, off);
        for (k, v) in toggles {
            if k == 0 {
                self.toggle_pin(&v);
            } else {
                self.toggle_fav(&v);
            }
        }
        self.lib_empty(ui, n);
        for (kind, list) in acts {
            match kind {
                0 => self.queue_play_next_many(list),
                1 => self.queue_add_many(list),
                _ => self.play_list(list),
            }
        }
        if tog_play {
            self.toggle_play();
        }
        if let Some(ri) = hov_ri.or(kb_l) {
            self.hov_cand = Some(HovTarget::Row(ri));
        }
        if let Some(ri) = play {
            self.play_from_rows(ri);
        }
        if shuf_all {
            let idxs: Vec<usize> = self.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Song(_))).map(|(i, _)| i).collect();
            if !idxs.is_empty() {
                self.shuffle = true;
                self.put("shuffle", "1");
                let k = (self.rand() % idxs.len() as u64) as usize;
                self.play_from_rows(idxs[k]);
            }
        }
        if go_back {
            self.go_back();
        }
        if play_all {
            if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(_))) {
                self.play_from_rows(ri);
            }
        }
        if let Some(t) = see {
            self.see_all(t);
        }
        if let Some((t, g)) = open_group {
            if full {
                self.search.clear();
                self.set_tab(t);
            }
            self.group = Some(g);
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.dirty = true;
        }
        if let Some(p) = nav {
            if full {
                self.search.clear();
                self.dir_mode = DirMode::Linear;
            }
            if self.tab != Tab::Dir {
                self.set_tab(Tab::Dir); // a pinned folder opens in the Directory tab
            }
            self.navigate(Some(p));
        }
    }

    /// Folder / group / playlist header above the list: back, cover, name, shuffle, play and playlist menu.
    fn lib_dirhead(&mut self, ui: &mut egui::Ui, pl_open_id: Option<i64>, pl_out: &mut Vec<(u8, egui::Pos2, String)>, go_back: &mut bool, play_all: &mut bool, shuf_all: &mut bool) {
        let none = egui::Color32::TRANSPARENT;
        let ink = MUTED;
        if !self.full_on() && ((self.tab == Tab::Dir && self.can_go_back()) || (self.tab.grouped() && self.group.is_some())) {
            let name = if self.tab == Tab::Playlists { self.pl_name_of(self.group.as_deref().unwrap_or("")) } else if self.tab.grouped() { Self::group_label(self.tab, self.group.as_deref().unwrap_or("")) } else { self.cur_dir().map(|p| dir_name(Path::new(&p))).unwrap_or_default() };
            let sub = if self.row_folders > 0 { format!("{} folders, {}", self.row_folders, plural(self.row_songs)) } else { plural(self.row_songs) };
            let art = self
                .rows
                .iter()
                .find_map(|r| match r {
                    Row::Song(i) => Some(*i),
                    Row::Folder(f) => f.art_song,
                    Row::Head { .. } => None,
                })
                .and_then(|i| art_of(&self.art, &self.songs[i], false));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.set_min_height(56.0); // the row is as tall as the cover from the start, so the back button centres on it
                if icon_btn(ui, ph::CARET_LEFT, 30.0, false, none, ink, "Back").clicked() {
                    *go_back = true;
                }
                let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 4.0, egui::Color32::from_gray(38));
                if let Some(t) = &art {
                    egui::Image::new((t.id(), r.size())).corner_radius(4.0).paint_at(ui, r);
                }
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&name).strong().size(15.0));
                    ui.label(egui::RichText::new(sub).size(12.5).weak());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn(ui, ph::PLAY, 46.0, true, ACCENT, egui::Color32::BLACK, "Play").clicked() && self.row_songs > 0 {
                        *play_all = true;
                    }
                    if icon_btn(ui, ph::SHUFFLE, 34.0, false, none, ink, "Shuffle play").clicked() && self.row_songs > 0 {
                        *shuf_all = true;
                    }
                    if pl_open_id.is_some() {
                        let mb = icon_btn(ui, ph::DOTS_THREE, 34.0, false, none, ink, "More");
                        egui::Popup::menu(&mb).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                            menu_style(ui, 210.0);
                            if let Some(k) = self.group.clone() {
                                pl_menu(ui, &k, self.pins.contains(&format!("p:{}", self.pl_name_of(&k))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &k, false).len(), pl_out);
                            }
                        });
                    }
                });
            });
        }
    }

    /// Message under an empty library list.
    fn lib_empty(&self, ui: &mut egui::Ui, n: usize) {
        if n == 0 && self.scan_rx.is_none() && (self.tab == Tab::Pinned || self.tab.smart() || (self.tab.grouped() && self.group.is_none())) {
            ui.add_space(16.0);
            for l in self.tab.empty_msg().lines() {
                ui.label(egui::RichText::new(l).size(13.6).color(MUTED));
            }
        } else if n == 0 && self.scan_rx.is_none() {
            ui.weak(if self.songs.is_empty() {
                "No songs yet."
            } else if self.search.trim().is_empty() {
                "Nothing in this folder."
            } else {
                "Nothing matches the search."
            });
        }
    }

    /// Library panel header row: title, Add music menu, rescan, name mode, compact mode.
    fn lib_head(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, phone: bool, idle: bool, ac: egui::Color32, remove: &mut Option<String>) {
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 10.0;
            icons::show(ui, "lib", 24.0, MUTED);
            ui.label(egui::RichText::new("Your Library").family(egui::FontFamily::Name("bold".into())).size(16.0).color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if phone {
                    ui.add_space(WIN_BTNS_W + 10.0); // clear gap to the window buttons
                }
                let add_btn = circ(ui, ph::PLUS, MUTED, "Add music");
                egui::Popup::menu(&add_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    menu_style(ui, 250.0);
                    if mitem(ui, Some(ph::FOLDER), "Add folder", false).clicked() {
                        self.add_folder_dialog(ctx);
                    }
                    if mitem(ui, Some(ph::ARROWS_CLOCKWISE), "Rescan library", false).tip("Read new and changed files").clicked() && idle {
                        self.start_scan(ctx, false);
                    }
                    if mitem(ui, Some(ph::LRCDL), if self.ly_job.is_some() { "Stop fetching lyrics" } else { "Fetch missing lyrics from web" }, false).tip("Look up synced lyrics on lrclib.net for songs that have none").clicked() {
                        let all = self.songs.clone();
                        self.ly_fetch_many(ctx, all);
                    }
                    let cq = match self.cover_q {
                        1 => "640 px",
                        2 => "1200 px",
                        _ => "Auto",
                    };
                    if mitem(ui, Some("svg:img"), &format!("Cover quality: {cq}"), false).tip("Now Playing cover: Auto = 1200 px when the cover on screen is bigger than 640 px, then 640 px only, then always 1200 px").clicked() {
                        self.cover_q = (self.cover_q + 1) % 3;
                        self.put("cover_q", match self.cover_q { 1 => "640", 2 => "1200", _ => "auto" });
                        self.art_hi_t = None;
                    }
                    let zt = format!("Text size: {} %", (self.zoom * 100.0).round());
                    if mitem(ui, Some("svg:img"), &zt, false).tip("Click: next size, after the largest back to 100 %. Also Ctrl + / Ctrl - and Ctrl 0 (100 %)").clicked() {
                        let i = ZSTEPS.iter().position(|s| (*s - self.zoom).abs() < 0.001).unwrap_or(0);
                        self.zoom_set(ctx, ZSTEPS[(i + 1) % ZSTEPS.len()]);
                    }
                    let vn = Path::new(&self.viewer).file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|_| !self.viewer.is_empty());
                    if mitem(ui, Some("svg:img"), &format!("Image viewer: {}", vn.as_deref().unwrap_or("not set")), false).tip("Program that opens \"Open album art\" (e.g. JPEGView.exe). Not set = Edge / browser / Paint").clicked() {
                        self.pick_viewer(ctx);
                    }
                    if mitem(ui, Some(ph::EDIT), "Keyboard shortcuts", false).tip("Show the shortcuts and change them (also: ?)").clicked() {
                        self.help_open = true;
                        ui.close();
                    }
                    if mitem(ui, Some("svg:img"), "Lyrics: English translation", self.ly.tl_on).tip("Show a small English line under each lyric line when the song has a translation (LLM copy / LLM paste in the lyrics pane)").clicked() {
                        self.ly_tl_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Lyrics: word by word", self.ly.gl_on).tip("Show a small word = meaning list under each lyric line when the song has one (LLM copy / LLM paste in the lyrics pane)").clicked() {
                        self.ly_gl_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Low CPU mode", self.low_cpu).tip("Hides the visualiser (the cover gets its space), straight seek bar, no equaliser on the playing row, time and seek handle update twice a second. Saves CPU while playing.").clicked() {
                        self.low_cpu_toggle();
                    }
                    if (!self.ly.doc.trans.is_empty() || !self.ly.doc.gloss.is_empty()) && mitem(ui, Some(ph::TRASH), "Lyrics: remove translation", false).tip("Delete the English lines and the word list of this song. The lyrics stay.").clicked() {
                        if let Some(p) = self.ly.path.clone() {
                            self.ly_ask = Some(LyAsk::RemoveTl(p));
                        }
                        ui.close();
                    }
                    let nl = if self.noto_rx.is_some() { "Downloading Noto fonts..." } else { "Download Noto fonts" };
                    if mitem(ui, Some("svg:img"), nl, false).tip("Noto Sans for Indian scripts, Chinese, Japanese and Korean (about 24 MB, only the ones Windows lacks). Saved in a folder that opens when done: select all, right-click Install, restart rsmus").clicked() {
                        self.noto_menu(ctx);
                        ui.close();
                    }
                    if mitem(ui, Some(ph::FOLDER), "Open data folder", false).tip("%APPDATA%\\rsmus: library database, settings, downloaded Noto fonts").clicked() {
                        let dir = db::data_dir();
                        #[cfg(windows)]
                        {
                            use std::os::windows::process::CommandExt;
                            let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", dir.display())).spawn();
                        }
                        #[cfg(not(windows))]
                        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
                        ui.close();
                    }
                    if mitem(ui, Some(ph::TRASH), "Rebuild database", false).tip("Forget all stored tags and covers and read every file again").clicked() && idle {
                        self.start_scan(ctx, true);
                    }
                    msep(ui);
                    mhead(ui, "Library folders");
                    if self.folders.is_empty() {
                        mitem(ui, None, "No folders yet", false);
                    }
                    for f in &self.folders {
                        let (_, x) = mitem_x(ui, Some(ph::FOLDER), f, false, Some(ph::X));
                        if x {
                            *remove = Some(f.clone());
                        }
                    }
                });
                if circ_spin(ui, "Rescan", self.scan_rx.is_some()).clicked() && idle {
                    self.start_scan(ctx, false);
                }
                // HTML #namebtn and #cmpb (right to left here: grid, tag, +)
                let f = self.eff_file();
                let tip = if f { "Showing file names \u{2013} click to show tag titles (A)" } else { "Showing tag titles \u{2013} click to show file names (A)" };
                if circ_toggle(ui, if f { "svg:file" } else { "svg:tag" }, f, ac, tip) {
                    self.toggle_name_mode();
                }
                let tip = if self.compact { "Compact mode is on: click for normal mode (C)" } else { "Normal mode: click for compact mode, symbols only (C)" };
                if circ_toggle(ui, "svg:grid", self.compact, ac, tip) {
                    self.toggle_compact();
                }
            });
        });
    }

    /// Library tab row (Songs, Directory, Pinned, More, Playlists) and the wheel-over-tabs switch.
    fn lib_tabs(&mut self, ui: &mut egui::Ui) {
        let tab_row = ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            let mut pick: Option<Tab> = None;
            let words = !self.compact;
            let more_on = self.tab.in_more();
            let more_label = if more_on { self.tab.label() } else { "More" };
            // HTML fitTabs: tabs that do not fit go into the More menu; the current one, Linear / Tree and More stay,
            // and the tabs nearest to the current one stay longest. User order: Songs sits left of Directory.
            const ROW: [(Tab, &str); 4] = [(Tab::Songs, "Songs"), (Tab::Dir, "Directory"), (Tab::Pinned, "Pinned"), (Tab::Playlists, "Playlists")];
            // place of each chip in the row (More sits between Pinned and Playlists); Playlists is hidden without playlists
            const POS: [isize; 4] = [0, 1, 2, 4];
            let pl_vis = !self.playlists.is_empty() || self.tab == Tab::Playlists;
            let mut shown = [false; 4];
            {
                let avail = ui.available_width() - 8.0;
                let w: Vec<f32> = ROW.iter().map(|(_, l)| if words { word_w(ui, l) + 24.0 } else { 40.0 }).collect();
                let mut tot = if words { word_w(ui, more_label) + 44.0 } else { 62.0 };
                if self.tab == Tab::Dir {
                    tot += 2.0 * (8.0 + if words { 0.0 } else { 40.0 });
                    if words {
                        tot += word_w(ui, "Linear") + word_w(ui, "Tree") + 48.0;
                    }
                }
                let act = ROW.iter().position(|(t, _)| *t == self.tab);
                if let Some(i) = act {
                    shown[i] = true;
                    tot += w[i] + 8.0;
                }
                let ai = act.map_or(3, |i| POS[i]);
                let mut rest: Vec<usize> = (0..4).filter(|i| Some(*i) != act && (*i < 3 || pl_vis)).collect();
                rest.sort_by_key(|i| (POS[*i] - ai).abs());
                for i in rest {
                    if tot + 8.0 + w[i] <= avail {
                        tot += 8.0 + w[i];
                        shown[i] = true;
                    }
                }
            }
            if shown[0] && chip(ui, ph::PLAYLIST, self.tab == Tab::Songs, true, "Songs", words) {
                pick = Some(Tab::Songs);
            }
            if shown[1] && chip(ui, ph::FOLDER, self.tab == Tab::Dir, true, "Directory", words) && self.tab != Tab::Dir {
                self.set_tab(Tab::Dir); // R252: same path as the other chips (also clears `group`)
            }
            if self.tab == Tab::Dir {
                for (m, icon, tip, key) in [(DirMode::Linear, ph::LIST, "Linear", "linear"), (DirMode::Tree, ph::TREE_STRUCTURE, "Tree", "tree")] {
                    if chip(ui, icon, self.dir_mode == m, false, tip, words) && self.dir_mode != m {
                        self.dir_mode = m;
                        self.dirty = true;
                        self.nav_gen = self.nav_gen.wrapping_add(1);
                        self.put("dirmode", key);
                    }
                }
            }
            if shown[2] && chip(ui, ph::PIN, self.tab == Tab::Pinned, true, "Pinned", words) {
                pick = Some(Tab::Pinned);
            }
            // More (HTML #morebtn): the lists under it; shows the chosen list's name while one is open
            let more = more_chip(ui, more_on, more_label, if more_on { self.tab.icon() } else { ph::DOTS_THREE }, words);
            egui::Popup::menu(&more).align(egui::RectAlign::BOTTOM_START).gap(6.0).show(|ui| {
                menu_style(ui, 190.0);
                for (i, (t, l)) in ROW.iter().enumerate() {
                    if !shown[i] && (i < 3 || pl_vis) && mitem(ui, Some(t.icon()), l, false).clicked() {
                        pick = Some(*t);
                        ui.close();
                    }
                }
                for (n, t) in [Tab::Albums, Tab::Artists, Tab::Genres, Tab::Years, Tab::RecentAdd, Tab::RecentPlay, Tab::Favs, Tab::MostPlayed, Tab::Unplayed].into_iter().enumerate() {
                    if n == 4 {
                        msep(ui);
                    }
                    if mitem(ui, Some(t.icon()), t.label(), self.tab == t).clicked() {
                        pick = Some(t);
                        ui.close();
                    }
                }
            });
            // Playlists chip (right of More): hidden while there are no playlists, unless it is the open tab
            if pl_vis && shown[3] && chip(ui, ph::PLIST, self.tab == Tab::Playlists, true, "Playlists", words) {
                pick = Some(Tab::Playlists);
            }
            if let Some(t) = pick {
                self.set_tab(t);
            }
        });
        // wheel over the tab row (48 px high) switches tab, cyclic, in the HTML's tab order; the search box is cleared (setTabNow)
        let r = tab_row.response.rect;
        let hit = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), (r.top() - 8.0)..=(r.bottom() + 8.0));
        if ui.rect_contains_pointer(hit) {
            let (events, now_ms) = ui.input(|i| (i.events.clone(), i.time * 1000.0));
            for ev in events {
                let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev else { continue };
                if modifiers.ctrl {
                    continue;
                }
                let d = if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
                let px = match unit {
                    egui::MouseWheelUnit::Point => 1.0,
                    egui::MouseWheelUnit::Line => 100.0,
                    egui::MouseWheelUnit::Page => 300.0,
                };
                let steps = self.tab_wheel.step(-d * px, now_ms);
                if steps != 0 {
                    const ORDER: [Tab; 13] = TAB_ORDER;
                    let at = ORDER.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
                    let next = ORDER[(at + steps).rem_euclid(ORDER.len() as isize) as usize];
                    if !self.search.is_empty() {
                        self.search.clear();
                        self.dirty = true;
                    }
                    self.set_tab(next);
                }
            }
        }
    }

    /// Library search row: box, clear, Full search toggle, sort menu, playlist sort + New playlist.
    fn lib_search(&mut self, ui: &mut egui::Ui, ac: egui::Color32) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let sort_ci = if self.full_on() { None } else { self.sort_ctx() };
            let pl_list = self.tab == Tab::Playlists && self.group.is_none() && !self.full_on();
            let buttons = 1.0 + if sort_ci.is_some() { 1.0 } else { 0.0 } + if self.search.is_empty() { 0.0 } else { 1.0 } + if pl_list { 2.0 } else { 0.0 };
            let w = (ui.available_width() - 8.0 - buttons * (32.0 + 6.0)).max(60.0); // HTML #sw: right padding 16
            let r = ui.add(egui::TextEdit::singleline(&mut self.search).id_salt("lib_search").hint_text(match self.tab {
                _ if self.full_search => "Search songs, albums, artists, genres, folders".to_string(),
                Tab::Songs => "Search songs".to_string(),
                Tab::Dir => "Search this folder".to_string(),
                Tab::Pinned => "Search pinned items".to_string(),
                t => format!("Search {}", t.label().to_lowercase()),
            }).font(egui::FontId::proportional(13.6)).desired_width(w).margin(egui::Margin::symmetric(12, 8)));
            if r.changed() {
                self.dirty = true;
                self.kb = None;
            }
            if std::mem::take(&mut self.focus_search) {
                r.request_focus();
            }
            if !self.search.is_empty() && circ(ui, ph::X, MUTED, "Clear search").clicked() {
                self.search.clear();
                self.dirty = true;
            }
            // HTML #scope: Full search on / off
            if circ_toggle(ui, ph::MAGNIFYING_GLASS, self.full_search, ac, "Full search: everything (Alt+F)") {
                self.toggle_full();
            }
            if let Some(ci) = sort_ci {
                let sort_btn = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort");
                // HTML #smenu: stays open while you pick (checked item green + tick, "Descending" check item, no Ascending item)
                egui::Popup::menu(&sort_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    menu_style(ui, 190.0);
                    mhead(ui, "Sort by");
                    let list: &[(QSort, &str)] = match ci {
                        0 => &qsort::SORTS,
                        1 => &qsort::INFOLDER,
                        _ => &qsort::FOLDERS,
                    };
                    let mut changed = false;
                    for (k, n) in list {
                        if mitem(ui, None, n, self.sorts[ci].0 == *k).clicked() {
                            if self.sorts[ci].0 != *k {
                                self.sorts[ci].1 = *k == QSort::Modified; // Date modified starts newest first, the others ascending
                            }
                            self.sorts[ci].0 = *k;
                            changed = true;
                        }
                    }
                    msep(ui);
                    if mitem(ui, None, "Descending", self.sorts[ci].1).clicked() {
                        self.sorts[ci].1 = !self.sorts[ci].1;
                        changed = true;
                    }
                    if changed {
                        self.save_sorts();
                        self.dirty = true;
                        self.lib_req = Some(0.0);
                    }
                });
            }
            if pl_list {
                // playlist list: sort menu (created / name / song count) and New playlist
                let sb = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort");
                egui::Popup::menu(&sb).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    menu_style(ui, 190.0);
                    mhead(ui, "Sort by");
                    let mut changed = false;
                    for (k, nm) in [(0u8, "Date created"), (1, "Name"), (2, "Song count")] {
                        if mitem(ui, None, nm, self.pl_sort.0 == k).clicked() {
                            if self.pl_sort.0 != k {
                                self.pl_sort.1 = k == 2;
                            }
                            self.pl_sort.0 = k;
                            changed = true;
                        }
                    }
                    msep(ui);
                    if mitem(ui, None, "Descending", self.pl_sort.1).clicked() {
                        self.pl_sort.1 = !self.pl_sort.1;
                        changed = true;
                    }
                    if changed {
                        self.pl_sort_save();
                        self.dirty = true;
                        self.lib_req = Some(0.0);
                    }
                });
                let nb = circ(ui, ph::PLUS, MUTED, "New playlist");
                if nb.clicked() {
                    self.pl_new_dialog(nb.rect.left_bottom() + egui::vec2(0.0, 6.0));
                }
            }
        });
    }

    /// Library status line under the search row (counts, scan status, cover warm-up).
    fn lib_stat(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let line = |t: String| egui::RichText::new(t).size(12.5).color(ACCENT);
            if self.full_on() {
                if self.rows.is_empty() {
                    ui.label(line("No results".to_string()));
                }
            } else if self.tab.grouped() && self.group.is_none() {
                ui.label(line(format!("{} {}", self.row_folders, self.tab.label().to_lowercase())));
            } else if matches!(self.tab, Tab::Dir | Tab::Pinned) && self.row_folders > 0 {
                ui.label(line(format!("{} folders, {}", self.row_folders, plural(self.row_songs))));
            } else {
                ui.label(line(plural(self.row_songs)));
            }
            ui.label(line(self.status.clone()));
            let left = self.art.warm_left();
            if left > 0 {
                ui.label(line(format!("Covers: {left} left")));
            }
        });
    }
}
