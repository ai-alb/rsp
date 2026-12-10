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
        let none = egui::Color32::TRANSPARENT;
        let ink = MUTED;
        let mut remove: Option<String> = None;
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(icons::image("lib", 24.0, MUTED));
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
                    if mitem(ui, Some("svg:img"), &zt, false).tip("Click: next size, after the largest back to 80 %. Also Ctrl + / Ctrl - and Ctrl 0 (100 %)").clicked() {
                        let i = ZSTEPS.iter().position(|s| (*s - self.zoom).abs() < 0.001).unwrap_or(2);
                        self.zoom_set(ctx, ZSTEPS[(i + 1) % ZSTEPS.len()]);
                    }
                    let vn = Path::new(&self.viewer).file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|_| !self.viewer.is_empty());
                    if mitem(ui, Some("svg:img"), &format!("Image viewer: {}", vn.as_deref().unwrap_or("not set")), false).tip("Program that opens \"Open album art\" (e.g. JPEGView.exe). Not set = Edge / browser / Paint").clicked() {
                        self.pick_viewer();
                    }
                    if mitem(ui, Some(ph::EDIT), "Keyboard shortcuts", false).tip("Show the shortcuts and change them (also: ?)").clicked() {
                        self.help_open = true;
                        ui.close();
                    }
                    if mitem(ui, Some(ph::TRASH), "Clear name cache", false).tip("Forget all romanized names and official artist names, and turn romanized names off").clicked() {
                        self.rom_clear_cache(ctx);
                        ui.close();
                    }
                    if mitem(ui, Some("svg:img"), "Official artist names", crate::official::is_on()).tip("Look up the official English name of Korean, Chinese and Japanese artists on MusicBrainz and show it with romanized names (O). Online: the names are sent to musicbrainz.org, one per second. Results are kept in the database. Names MusicBrainz does not know keep the romanization").clicked() {
                        self.official_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Edit name overrides", false).tip("Open names.txt in the text editor: one line per artist, original name = English name. Your names win over official names and romanization (needs O on)").clicked() {
                        self.names_edit();
                        ui.close();
                    }
                    if mitem(ui, Some("svg:img"), "Reload name overrides", false).tip("Read names.txt again after saving it").clicked() {
                        self.names_reload(ctx);
                        ui.close();
                    }
                    if mitem(ui, Some("svg:img"), "English titles and albums", crate::trans::is_on()).tip("Show an English translation after Korean, Chinese and Japanese titles and albums (G). Online: the texts are sent to Microsoft Edge translate (or Google). Results are kept in the database").clicked() {
                        self.trans_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Official English titles and albums (web)", crate::trans::official_tags_on()).tip("On: an English title or album is looked up on the web first: iTunes, then MusicBrainz, NetEase, Deezer (the sources of Find tags online). The first source with an English answer wins. Nothing found: the machine translation. Slow (a few seconds per text), in the background. Files are not changed: write them in the English tags list after you check them. Already translated texts stay: use Clear translation cache to look them up again").clicked() {
                        self.trans_official_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Lyrics: English translation", crate::trans::lyrics_on()).tip("Show a small English line under each lyric line that has Korean, Chinese or Japanese text. Works with O and G off. Online: the lines are sent to Microsoft Edge translate (or Google)").clicked() {
                        self.trans_lyrics_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Lyrics: translate the whole song (context)", crate::trans::context_on()).tip("On: all lines of a song go to the translator as one text, so it sees the context (better for dropped subjects and repeated phrases). If the line count of the answer does not match, the song is translated line by line. Off: line by line, only the lines with Korean, Chinese or Japanese text. Needs O on").clicked() {
                        self.trans_ctx_toggle(ctx);
                    }
                    if mitem(ui, Some("svg:img"), "Lyrics: use NetEase translation", crate::trans::netease_on()).tip("On: when a song has a NetEase human translation (found with the lyrics, shown with a Translation mark in the lyrics picker), it is shown under the lines, in English. Off: every line is translated by the online translator instead").clicked() {
                        self.trans_netease_toggle(ctx);
                    }
                    if mitem(ui, Some(ph::TRASH), "Clear translation cache", false).tip("Forget all translated titles and albums and turn them off").clicked() {
                        self.trans_clear_cache(ctx);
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
                            remove = Some(f.clone());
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
                let on = crate::roman::is_on();
                let tip = if on { "Romanized artist names, English titles, albums and lyric lines are on \u{2013} click to show the original text (O)" } else { "Original text \u{2013} click to show Korean, Chinese and Japanese artist names romanized, and titles, albums and lyric lines in English (O). Online for titles, albums and lyrics: the text is sent to Microsoft or Google" };
                if circ_toggle(ui, "svg:roman", on, ac, tip) {
                    self.rom_toggle(ctx);
                }
                let tip = if self.compact { "Compact mode is on: click for normal mode (C)" } else { "Normal mode: click for compact mode, symbols only (C)" };
                if circ_toggle(ui, "svg:grid", self.compact, ac, tip) {
                    self.toggle_compact();
                }
            });
        });
        if !self.engine_err.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, format!("Audio unavailable: {}", self.engine_err));
        }
        ui.add_space(12.0);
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
                self.tab = Tab::Dir;
                self.dirty = true;
                self.nav_gen = self.nav_gen.wrapping_add(1);
                self.put("tab", "dir");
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
        ui.add_space(12.0);
        // #sw: padding 4 16 8, gap 6; the box takes what the 32 px circles leave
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
        ui.add_space(8.0);
        // .stat: padding 0 16 6, .78rem, green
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
        ui.add_space(6.0);
        // Directory: inside a folder show back, cover, name, shuffle and play
        let mut pl_out: Vec<(u8, egui::Pos2, String)> = vec![]; // playlist menu rows (pl_menu)
        let mut pl_adds: Vec<(Vec<Arc<Song>>, egui::Pos2, bool)> = vec![]; // "Add to playlist..." picks
        let mut pl_ops: Vec<(u8, i64, String)> = vec![]; // 0 move up, 1 move down, 2 remove (song rows inside a playlist)
        let pl_open_id: Option<i64> = if self.tab == Tab::Playlists { self.group.as_deref().and_then(|k| k.parse().ok()) } else { None };
        let mut go_back = false;
        let mut play_all = false;
        let mut shuf_all = false;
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
                    go_back = true;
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
                        play_all = true;
                    }
                    if icon_btn(ui, ph::SHUFFLE, 34.0, false, none, ink, "Shuffle play").clicked() && self.row_songs > 0 {
                        shuf_all = true;
                    }
                    if pl_open_id.is_some() {
                        let mb = icon_btn(ui, ph::DOTS_THREE, 34.0, false, none, ink, "More");
                        egui::Popup::menu(&mb).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                            menu_style(ui, 210.0);
                            if let Some(k) = self.group.clone() {
                                pl_menu(ui, &k, self.pins.contains(&format!("p:{}", self.pl_name_of(&k))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &k, false).len(), &mut pl_out);
                            }
                        });
                    }
                });
            });
        }
        if let Some(f) = remove {
            self.ly_ask = Some(LyAsk::RemoveFolder(f)); // asks first (R144), `ly_ask_ui` does the removal
        }
        ui.add_space(6.0);

        let cur_path = self.cur.and_then(|i| self.queue.get(i)).map(|s| s.path.clone());
        let row_h = 64.0;
        let n = self.rows.len();
        let in_dir = self.tab == Tab::Dir;
        let lib_file = self.eff_file();
        let grouped_tab = self.tab.grouped();
        let tab_now = self.tab;
        let audio_on = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let cur_dir = cur_path.as_deref().and_then(|p| Path::new(p).parent()).map(|p| p.to_string_lossy().into_owned());
        let mut play: Option<usize> = None;
        let mut hov_ri: Option<usize> = None; // row under the pointer (cover preload)
        let mut see: Option<Tab> = None;
        let full = self.full_on();
        let mut nav: Option<String> = None;
        let mut open_group: Option<(Tab, String)> = None;
        let mut det_req: Option<String> = None; // "Song details" menu item: path of the song
        let mut ly_req: Vec<Vec<Arc<Song>>> = vec![]; // lyrics menu items: one song = Find lyrics online, several = Fetch lyrics from web
        let mut locs: Vec<(u8, String)> = vec![]; // 6 = open several folders, 1 = show in Directory tab, 3 = open file location, 4 = open folder
        let mut tog_play = false; // cover button of the playing song / folder: play / pause
        let mut rescans: Vec<String> = vec![]; // folders to rescan (row button / menu)
        let idle_scan = self.scan_rx.is_none();
        let mut toggles: Vec<(u8, String)> = vec![]; // 0 = pin / unpin key, 1 = favourite / unfavourite path
        let mut acts: Vec<(u8, Vec<Arc<Song>>)> = vec![]; // 0 = play next, 1 = add to queue, 2 = play now
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut lib_sa = egui::ScrollArea::vertical().id_salt(("lib_scroll", self.nav_gen)).auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        let lib_req = self.lib_req.take();
        if let Some(y) = self.lib_sc.pre(ctx, lib_req) {
            lib_sa = lib_sa.vertical_scroll_offset(y);
        }
        let over = self.lib_sc.over();
        let kb_l = self.kb_row(KB_LIB);
        let az_pad = if self.az_on { AZ_PAD } else { 0.0 };
        let lib_out = lib_sa.show_rows(ui, row_h, n, |ui, range| {
            // overscroll: the rows move, the clip stays (it is moved along with the shapes, so shift it first)
            ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
            ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
            if az_pad > 0.0 {
                ui.set_max_width(ui.available_width() - az_pad); // #lw.hasidx #list{padding-right:26px}
            }

            let hterms: Vec<String> = self.search.trim().to_lowercase().split_whitespace().map(String::from).collect();
            for ri in range {
                match &self.rows[ri] {
                    Row::Song(si) => {
                        let s = self.songs[*si].clone();
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                        let playing = cur_path.as_deref() == Some(s.path.as_str());
                        row_bg(ui, rect, &resp, playing);
                        if kb_l == Some(ri) {
                            kb_ring(ui, rect);
                        }
                        if let Some((hp, ht)) = &self.hl {
                            if *hp == s.path {
                                let e = (now - ht) as f32;
                                let a = if e < 1.32 { 1.0 } else { (1.0 - (e - 1.32) / 0.88).max(0.0) };
                                ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgba_unmultiplied(29, 185, 84, (0.28 * 255.0 * a) as u8));
                            }
                        }
                        let hov = row_hovered(ui, rect, &resp);
                        if hov {
                            hov_ri = Some(ri);
                        }
                        let art = art_of(&self.art, &s, false);
                        let (sub_txt, sub_hl) = song_sub(&s, &hterms);
                        row_draw_p(ui, rect, 8.0, 68.0, &shown_title(&s, lib_file), &sub_txt, playing, false, art.as_ref(), 44.0, &hterms, 0, sub_hl);
                        if hov {
                            row_play_overlay(ui, rect, 8.0, playing && audio_on);
                        }
                        if playing {
                            row_eq(ui, rect, &self.eq);
                        }
                        let mresp = row_more(ui, rect, ("l", ri), hov);
                        // HTML list.onclick: the cover button of the current song = play / pause (never restarts); other covers play
                        let cov = on_cover(ui, rect, 8.0);
                        if resp.clicked() && cov && playing && !mresp.hovered() {
                            tog_play = true;
                        } else if (resp.double_clicked() || (resp.clicked() && cov)) && !mresp.hovered() && !(cov && playing) {
                            play = Some(ri);
                        }
                        let mut menu = |ui: &mut egui::Ui| {
                            menu_style(ui, 210.0);
                            if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                acts.push((0, vec![s.clone()]));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                                acts.push((1, vec![s.clone()]));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                pl_adds.push((vec![s.clone()], menu_at(ui), false));
                                ui.close();
                            }
                            msep(ui);
                            let pk = format!("t:{}", s.path);
                            if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                toggles.push((0, pk));
                                ui.close();
                            }
                            let is_fav = self.favs.contains(&s.path);
                            if mitem(ui, Some(if is_fav { ph::HEART_FILL } else { ph::HEART }), if is_fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
                                toggles.push((1, s.path.clone()));
                                ui.close();
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
                                locs.push((3, s.path.clone()));
                                ui.close();
                            }
                            if !in_dir || self.lin_path.as_deref() != Some(self.sdir[*si].as_str()) || self.dir_mode != DirMode::Linear {
                                if mitem(ui, Some(ph::QUEUE), "Show in Directory tab", false).clicked() {
                                    locs.push((1, s.path.clone()));
                                    ui.close();
                                }
                            }
                            if let Some(pid) = pl_open_id {
                                // HTML: Move up / Move down only while the search box is empty
                                let free = self.search.trim().is_empty();
                                msep(ui);
                                if free && ri > 0 && mitem(ui, Some(ph::CARET_UP), "Move up", false).clicked() {
                                    pl_ops.push((0, pid, s.path.clone()));
                                    ui.close();
                                }
                                if free && ri + 1 < n && mitem(ui, Some(ph::CARET_DOWN), "Move down", false).clicked() {
                                    pl_ops.push((1, pid, s.path.clone()));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::MINUS), "Remove from this playlist", false).clicked() {
                                    pl_ops.push((2, pid, s.path.clone()));
                                    ui.close();
                                }
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::LRCDL), "Find lyrics online\u{2026}", false).clicked() {
                                ly_req.push(vec![s.clone()]);
                                ui.close();
                            }
                            if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
                                det_req = Some(s.path.clone());
                                ui.close();
                            }
                        };
                        resp.context_menu(|ui| menu(ui));
                        egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                    }
                    Row::Head { title, n, all } => {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::hover());
                        let p = ui.painter();
                        // first heading (user: no gap above it): centred in its row instead of sitting at the bottom
                        let bot = if ri == 0 { rect.center().y + 14.0 } else { rect.bottom() };
                        let t = p.text(egui::pos2(rect.left() + 8.0, bot - 6.0), egui::Align2::LEFT_BOTTOM, *title, bold(19.2), egui::Color32::WHITE);
                        p.text(egui::pos2(t.right() + 8.0, bot - 8.0), egui::Align2::LEFT_BOTTOM, thousands(*n), egui::FontId::proportional(12.5), MUTED);
                        if let Some(tab) = all {
                            let b = egui::Rect::from_min_size(egui::pos2(rect.right() - 84.0, bot - 34.0), egui::vec2(76.0, 28.0));
                            let r = ui.interact(b, ui.id().with(("seeall", ri)), egui::Sense::click());
                            ui.painter().rect_filled(b, 14.0, egui::Color32::from_gray(if r.hovered() { 51 } else { 42 }));
                            ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, "See all", semibold(12.5), egui::Color32::WHITE);
                            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                see = Some(*tab);
                            }
                        }
                    }
                    Row::Folder(f) => {
                        // the tab this row is a group of (an album / artist / genre list, or a Full search hit)
                        let rk = if full || self.tab == Tab::Pinned { self.full_kind.get(&ri).copied() } else { grouped_tab.then_some(tab_now) };
                        let grouped_tab = rk.is_some();
                        let tab_now = rk.unwrap_or(tab_now);
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                        row_bg(ui, rect, &resp, false);
                        if kb_l == Some(ri) {
                            kb_ring(ui, rect);
                        }
                        let hov = row_hovered(ui, rect, &resp);
                        if hov {
                            hov_ri = Some(ri);
                        }
                        // HTML markPlaying: folder rows (linear: its own folder, tree: also sub-folders) are `on`; album / artist / genre group rows never are
                        let on = if grouped_tab { false } else { cur_dir.as_deref().is_some_and(|d| if f.recursive { Path::new(d).starts_with(Path::new(&f.path)) } else { d == f.path }) };
                        let art = f.art_song.and_then(|i| art_of(&self.art, &self.songs[i], false));
                        // HTML rbBtn: every folder row (not album / artist / genre groups) has a rescan button, padding-right 78
                        let has_rb = !grouped_tab;
                        let pad = if has_rb { 78.0 } else { 44.0 };
                        // romanized names: the artist rows and the artist shown under an album
                        let name = if grouped_tab && tab_now == Tab::Artists {
                            crate::roman::show(&f.name).into_owned()
                        } else if grouped_tab && tab_now == Tab::Albums {
                            crate::trans::shown(&f.name).into_owned()
                        } else {
                            f.name.clone()
                        };
                        let sub = match f.sub.split_once(" \u{b7} ") {
                            Some((a, rest)) if grouped_tab && tab_now == Tab::Albums => format!("{} \u{b7} {rest}", crate::roman::show(a)),
                            _ => f.sub.clone(),
                        };
                        // HTML groupRow: the name and the album's artist are highlighted, the song count is not
                        let sub_hl = if grouped_tab && tab_now == Tab::Albums { sub.find(" \u{b7} ").unwrap_or(0) } else { 0 };
                        // HTML folder row: "N songs · hl(parent)": the parent folder's name is highlighted too
                        let (sub_from, sub_hl) = if !grouped_tab { sub.find(" - ").map_or((0, 0), |i| (i + 3, sub.len())) } else { (0, sub_hl) };
                        row_draw_p(ui, rect, 8.0, 68.0, &name, &sub, on, true, art.as_ref(), pad, &hterms, sub_from, sub_hl);
                        if hov {
                            row_play_overlay(ui, rect, 8.0, on && audio_on);
                        }
                        if on {
                            row_eq_p(ui, rect, &self.eq, pad - 44.0);
                        }
                        let mresp = row_more(ui, rect, ("l", ri), hov);
                        let rbresp = has_rb.then(|| row_rb(ui, rect, ("l", ri), hov, !idle_scan));
                        if let Some(rb) = &rbresp {
                            if rb.clicked() {
                                rescans.push(f.path.clone());
                            }
                        }
                        let rb_hot = rbresp.as_ref().is_some_and(|r| r.hovered());
                        if resp.clicked() && !mresp.hovered() && !rb_hot {
                            if on && on_cover(ui, rect, 8.0) {
                                tog_play = true; // folder that holds the current song: cover = play / pause
                            } else if on_cover(ui, rect, 8.0) {
                                // HTML: the play button on a folder / group cover plays all its songs
                                acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                            } else if grouped_tab {
                                open_group = Some((tab_now, f.path.clone()));
                            } else {
                                nav = Some(f.path.clone());
                            }
                        }
                        let mut menu = |ui: &mut egui::Ui| {
                            menu_style(ui, 210.0);
                            if tab_now == Tab::Playlists && grouped_tab {
                                pl_menu(ui, &f.path, self.pins.contains(&format!("p:{}", self.pl_name_of(&f.path))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &f.path, false).len(), &mut pl_out);
                                return;
                            }
                            if mitem(ui, Some(ph::PLAY), "Play", false).clicked() {
                                acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                acts.push((0, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                                acts.push((1, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                pl_adds.push((if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }, menu_at(ui), false));
                                ui.close();
                            }
                            if grouped_tab {
                                let gk = match tab_now {
                                    Tab::Albums => Some("album"),
                                    Tab::Artists => Some("artist"),
                                    Tab::Genres => Some("genre"),
                                    _ => None,
                                };
                                if let Some(gk) = gk {
                                    let pk = format!("g:{gk}:{}", f.path.to_lowercase());
                                    if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                        toggles.push((0, pk));
                                        ui.close();
                                    }
                                    msep(ui);
                                    let group_dirs = |gs: Vec<Arc<Song>>| {
                                        let mut ds: Vec<String> = vec![];
                                        for s in gs {
                                            if let Some(d) = Path::new(&s.path).parent().map(|d| d.to_string_lossy().into_owned()) {
                                                if !ds.contains(&d) {
                                                    ds.push(d);
                                                }
                                            }
                                        }
                                        ds
                                    };
                                    if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
                                        let ds = group_dirs(self.group_songs(tab_now, &f.path));
                                        if !ds.is_empty() {
                                            locs.push((6, ds.join("\n")));
                                        }
                                        ui.close();
                                    }
                                }
                            }
                            if !grouped_tab {
                                msep(ui);
                                let pk = format!("d:{}", f.path);
                                if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                    toggles.push((0, pk));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
                                    locs.push((4, f.path.clone()));
                                    ui.close();
                                }
                                msep(ui);
                                if mitem(ui, Some(ph::ARROWS_CLOCKWISE), "Rescan folder", false).clicked() {
                                    rescans.push(f.path.clone());
                                    ui.close();
                                }
                            }
                            let ls = self.menu_songs(ui.input(|i| i.time), tab_now, grouped_tab, &f.path, f.recursive);
                            if !ls.is_empty() {
                                msep(ui);
                                if mitem(ui, Some(ph::LRCDL), if ls.len() == 1 { "Find lyrics online\u{2026}" } else { "Fetch lyrics from web" }, false).clicked() {
                                    ly_req.push(ls.to_vec());
                                    ui.close();
                                }
                            }
                        };
                        resp.context_menu(|ui| menu(ui));
                        egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                    }
                }
            }
            });
        });
        self.lib_view_h = lib_out.inner_rect.height();
        self.lib_off = lib_out.state.offset().y;
        self.lib_list = lib_out.inner_rect;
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
        self.lib_sc.post(ui.layer_id(), lib_out.inner_rect, lib_out.content_size.y, lib_out.state.offset().y);
        self.lib_sc.glow(ui.painter(), lib_out.inner_rect, ac);
        if let Some(y) = hsb(ui, "lib", lib_out.inner_rect, lib_out.content_size.y, lib_out.state.offset().y, 0.0) {
            self.lib_req = Some(y);
        }
        self.az_ui(ui, lib_out.inner_rect, lib_out.state.offset().y);
        for (k, v) in toggles {
            if k == 0 {
                self.toggle_pin(&v);
            } else {
                self.toggle_fav(&v);
            }
        }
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
        });
    }
}
