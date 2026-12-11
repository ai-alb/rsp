// Full search (HTML buildFull) and the keyboard-shortcut list (HTML #kbh). Included in app.rs.

impl App {
    fn full_on(&self) -> bool {
        self.full_search && !self.search.trim().is_empty()
    }

    fn toggle_full(&mut self) {
        self.full_search = !self.full_search;
        self.kb = None;
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
        self.say(if self.full_search { "Full search: searching everything \u{b7} press / to type" } else { "Searching only this tab \u{b7} press / to type" });
    }

    /// One grouped list: Songs (10), then Artists, Albums, Genres, Folders (5 each). A kind whose top hit is exactly the
    /// query goes first.
    fn build_full_rows(&mut self, q: &str) -> Vec<Row> {
        let terms: Vec<&str> = q.split_whitespace().collect();
        let whole = terms.join(" ");
        let w0 = terms.first().copied().unwrap_or("");
        let rank = |name: &str| {
            let n = name.to_lowercase();
            if n == whole {
                return 0;
            }
            match n.find(w0) {
                Some(0) => 1,
                Some(at) if n[..at].chars().next_back().is_some_and(|c| !c.is_alphanumeric()) => 2,
                _ => 3,
            }
        };
        let has = |hay: &str| {
            let l = hay.to_lowercase();
            terms.iter().all(|t| l.contains(t))
        };
        // (see-all target, title, rows, best rank)
        let mut secs: Vec<(Tab, &'static str, Vec<FolderRow>, usize)> = vec![];
        for (tab, title) in [(Tab::Artists, "Artists"), (Tab::Albums, "Albums"), (Tab::Genres, "Genres")] {
            // same rows as the tabs (cover = first song with a picture, artist = first artist tag, Title order)
            let mut hits: Vec<(usize, String, FolderRow)> = vec![];
            // no group rows while a group is open (the group view lists songs)
            let table = if self.group.is_some() { Arc::new(Vec::new()) } else { self.group_table(tab) };
            for (_, f) in table.iter() {
                let artist = if tab == Tab::Albums { f.sub.rsplit_once(" \u{b7} ").map_or("", |x| x.0) } else { "" };
                if !has(&format!("{} {}", f.name, artist)) {
                    continue;
                }
                hits.push((rank(&f.name), f.name.to_lowercase(), f.clone()));
            }
            hits.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            let best = hits.first().map_or(9, |h| h.0);
            secs.push((tab, title, hits.into_iter().map(|h| h.2).collect(), best));
        }
        {
            // Playlists (HTML order: after Genres, before Folders)
            let mut hits: Vec<(usize, String, FolderRow)> = vec![];
            for r in self.pl_rows(&[]) {
                let Row::Folder(f) = r else { continue };
                if has(&f.name) {
                    hits.push((rank(&f.name), f.name.to_lowercase(), f));
                }
            }
            hits.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            let best = hits.first().map_or(9, |h| h.0);
            secs.push((Tab::Playlists, "Playlists", hits.into_iter().map(|h| h.2).collect(), best));
        }
        {
            let mut m: HashMap<&str, (usize, usize)> = HashMap::new();
            for (i, d) in self.sdir.iter().enumerate() {
                m.entry(d.as_str()).or_insert((0, i)).0 += 1;
            }
            let mut hits: Vec<(usize, String, FolderRow)> = vec![];
            for (d, (n, first)) in m {
                let p = Path::new(d);
                let name = dir_name(p);
                let parent = p.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                if !has(&format!("{name} {parent}")) {
                    continue;
                }
                hits.push((rank(&name), name.to_lowercase(), FolderRow { agg: Agg::default(), art_song: Some(first), sub: format!("{} - {}", plural(n), parent), name, path: d.to_string(), recursive: false }));
            }
            hits.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)).then_with(|| a.2.path.cmp(&b.2.path)));
            let best = hits.first().map_or(9, |h| h.0);
            secs.push((Tab::Dir, "Folders", hits.into_iter().map(|h| h.2).collect(), best));
        }
        // songs of equal rank follow Title order like the HTML (its song list is sorted by title)
        let tord = self.title_ord.clone();
        self.full_songs = qsort::search_ord(&self.songs, &tord, q);
        // Songs counts as best = 1: only an exact hit of another kind goes above it
        let (first, rest): (Vec<_>, Vec<_>) = secs.into_iter().filter(|s| !s.2.is_empty()).partition(|s| s.3 == 0);
        let mut rows = vec![];
        let push = |rows: &mut Vec<Row>, full_kind: &mut HashMap<usize, Tab>, (tab, title, items, _): (Tab, &'static str, Vec<FolderRow>, usize)| {
            rows.push(Row::Head { title, n: items.len(), all: (items.len() > 5).then_some(tab) });
            for f in items.into_iter().take(5) {
                if tab != Tab::Dir {
                    full_kind.insert(rows.len(), tab);
                }
                rows.push(Row::Folder(f));
            }
        };
        let mut kinds = HashMap::new();
        for s in first {
            push(&mut rows, &mut kinds, s);
        }
        let n = self.full_songs.len();
        if n > 0 {
            rows.push(Row::Head { title: "Songs", n, all: (n > 10).then_some(Tab::Songs) });
            rows.extend(self.full_songs.iter().take(10).map(|&i| Row::Song(i)));
        }
        for s in rest {
            push(&mut rows, &mut kinds, s);
        }
        self.full_kind = kinds;
        rows
    }

    /// "See all": the matching tab, same search text, Full search off.
    fn see_all(&mut self, t: Tab) {
        self.full_search = false;
        self.set_tab(t);
        if t == Tab::Dir {
            self.dir_mode = DirMode::Linear;
            self.lin_path = None;
        }
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
        self.kb = None;
    }

    fn keys_save(&self) {
        self.put("keys", &self.keymap.to_setting());
    }

    /// A key chip of the `?` list is waiting for its key: take it, refuse reserved keys, or ask when another action uses it.
    fn help_capture(&mut self, ctx: &egui::Context) {
        // a chip is waiting for its key
        if let Some((act, slot)) = self.kb_cap {
            let ev = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, m)) = ev {
                if key == egui::Key::Escape {
                    self.kb_cap = None;
                } else if keymap::reserved(key) {
                    self.kb_msg = "Esc, Enter, Tab and / have a fixed job and cannot be used.".to_string();
                } else if (m.ctrl || m.command) && matches!(key, egui::Key::Plus | egui::Key::Equals | egui::Key::Minus | egui::Key::Num0) {
                    self.kb_msg = "Ctrl + and Ctrl - and Ctrl 0 change the text size and cannot be used.".to_string();
                } else {
                    let b = Bind { key, ctrl: m.ctrl || m.command, alt: m.alt, shift: m.shift };
                    self.kb_cap = None;
                    self.kb_msg.clear();
                    if self.keymap.get(act).contains(&Some(b)) {
                        // the action already has this key
                    } else if let Some(o) = self.keymap.owner(&b, (act, slot)) {
                        self.kb_conf = Some((act, slot, b, o));
                    } else {
                        self.keymap.set(act, slot, Some(b));
                        self.keys_save();
                    }
                }
            }
        }
    }

    /// Run what was picked in the `?` list this frame.
    fn help_apply(&mut self, reset: bool, take: bool, cancel: bool, click: Option<(Act, usize)>, clear: Option<(Act, usize)>) {
        if reset {
            self.keymap = Keymap::defaults();
            self.keys_save();
            self.kb_cap = None;
            self.kb_conf = None;
            self.kb_msg.clear();
        }
        if let Some((a, s)) = clear {
            self.keymap.set(a, s, None);
            self.keys_save();
        }
        if let Some(c) = click {
            self.kb_cap = Some(c);
            self.kb_conf = None;
            self.kb_msg.clear();
        }
        if take {
            if let Some((a, s, b, o)) = self.kb_conf.take() {
                self.keymap.unbind(o, &b);
                self.keymap.set(a, s, Some(b));
                self.keys_save();
            }
        }
        if cancel {
            self.kb_conf = None;
        }
    }

    /// The `?` list (HTML #kbh: #181818, radius 10, padding 18 22, up to 760 wide, two columns). Every key chip of an action can be changed:
    /// click it, press the new key (Esc cancels); right-click removes a key; a key that another action uses asks first.
    fn help_panel(&mut self, ctx: &egui::Context) {
        if !self.help_open {
            self.kb_cap = None;
            self.kb_conf = None;
            self.kb_msg.clear();
            return;
        }
        self.help_capture(ctx);
        enum It {
            A(Act),
            F(&'static str, &'static str),
        }
        type Sec = (&'static str, &'static [It]);
        const LEFT: [Sec; 2] = [
            ("Playback", &[It::A(Act::Play), It::A(Act::Next), It::A(Act::Prev), It::F("Wheel over player", "Volume in 1 % steps"), It::F("Ctrl + wheel", "Volume in 5 % steps"), It::A(Act::LyrPrev), It::A(Act::LyrNext), It::A(Act::LyrTl), It::A(Act::LyrGl)]),
            ("Queue pane", &[It::A(Act::Pane), It::F("Drag grip", "Rearrange a song"), It::A(Act::Remove), It::F("Right-click", "Song menu")]),
        ];
        const RIGHT: [Sec; 2] = [
            (
                "Library",
                &[
                    It::F("/", "Search"),
                    It::A(Act::FullSearch),
                    It::A(Act::Maximise),
                    It::A(Act::TabPrev),
                    It::A(Act::TabNext),
                    It::F("Wheel on tabs", "Switch tab"),
                    It::A(Act::Out),
                    It::A(Act::In),
                    It::A(Act::Down),
                    It::A(Act::Up),
                    It::F("Enter", "Play / open the row"),
                    It::A(Act::Back),
                    It::A(Act::Fwd),
                    It::A(Act::FocusPane),
                    It::A(Act::Jump),
                    It::A(Act::Names),
                    It::A(Act::Compact),
                    It::A(Act::Rescan),
                ],
            ),
            ("General", &[It::A(Act::Close), It::A(Act::LowCpu), It::F("Esc", "Close / drop the selection"), It::F("?", "This list"), It::F("Ctrl  + / -", "Text size"), It::F("Ctrl  0", "Text size 100 %")]),
        ];
        let sr = ctx.content_rect();
        egui::Area::new(egui::Id::new("kbh_back")).order(egui::Order::Foreground).fixed_pos(sr.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(sr.size(), egui::Sense::click());
            ui.painter().rect_filled(r, 0.0, egui::Color32::from_black_alpha(153));
            if resp.clicked() {
                self.help_open = false;
            }
        });
        let km = self.keymap.clone();
        let cap = self.kb_cap;
        let conf = self.kb_conf;
        let msg = self.kb_msg.clone();
        let mut click: Option<(Act, usize)> = None;
        let mut clear: Option<(Act, usize)> = None;
        let (mut reset, mut take, mut cancel) = (false, false, false);
        let w = (sr.width() - 32.0).min(900.0);
        let cols = if w >= 800.0 { 2 } else { 1 };
        // height of the list content, measured last frame (the Area is centred, so its own available height cannot be trusted)
        let ch_id = egui::Id::new("kbh_content_h");
        let ch: f32 = ctx.data(|d| d.get_temp(ch_id)).unwrap_or(f32::MAX);
        let area = egui::Area::new(egui::Id::new("kbh")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            egui::Frame::NONE.fill(egui::Color32::from_rgb(24, 24, 24)).corner_radius(10.0).inner_margin(egui::Margin { left: 22, right: 22, top: 18, bottom: 20 }).shadow(egui::Shadow { offset: [0, 12], blur: 48, spread: 0, color: egui::Color32::from_black_alpha(178) }).show(ui, |ui| {
                ui.set_width(w - 44.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Keyboard shortcuts").font(bold(19.0)).color(egui::Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kbtn(ui, "Reset to defaults") {
                            reset = true;
                        }
                    });
                });
                if let Some((_, _, b, o)) = conf {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("{} is used by \"{}\".", b.label(), o.label())).size(14.5).color(ACCENT));
                        if kbtn(ui, "Take it over") {
                            take = true;
                        }
                        if kbtn(ui, "Cancel") {
                            cancel = true;
                        }
                    });
                } else if !msg.is_empty() {
                    ui.label(egui::RichText::new(msg.as_str()).size(14.5).color(ACCENT));
                } else if cap.is_some() {
                    ui.label(egui::RichText::new("Press the new key (Esc cancels).").size(14.5).color(ACCENT));
                } else {
                    ui.label(egui::RichText::new("Click a key, then press the new one. Right-click a key removes it. They do not work while you type in a box. Press ? or Esc to close.").size(14.5).color(MUTED));
                }
                // the list gets all the height the window has left (16 px screen margin, 38 px frame margin, header + hint above); scrolls only if it still does not fit
                let max_h = (sr.height() - 32.0 - 38.0 - ui.min_rect().height() - ui.spacing().item_spacing.y).max(100.0);
                let h = (ch + 1.0).min(max_h);
                let sc = ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let mut section = |ui: &mut egui::Ui, (head, rows): &Sec| {
                        ui.add_space(14.0);
                        ui.label(egui::RichText::new(head.to_uppercase()).font(bold(13.5)).color(MUTED));
                        ui.add_space(4.0);
                        for it in rows.iter() {
                            ui.horizontal(|ui| {
                                ui.set_height(29.0);
                                ui.spacing_mut().item_spacing.x = 3.0;
                                let start = ui.cursor().left();
                                let what = match it {
                                    It::F(keys, what) => {
                                        for k in keys.split("  ") {
                                            kchip(ui, k, 0);
                                        }
                                        *what
                                    }
                                    It::A(a) => {
                                        let slots = km.get(*a);
                                        for (s, slot) in slots.iter().enumerate() {
                                            let waiting = cap == Some((*a, s));
                                            let r = match slot {
                                                _ if waiting => kchip(ui, "Press a key", 2),
                                                Some(b) => kchip(ui, &b.label(), 1),
                                                None => kchip(ui, "+", 3),
                                            };
                                            if r.clicked() {
                                                click = Some((*a, s));
                                            }
                                            if r.secondary_clicked() && slot.is_some() {
                                                clear = Some((*a, s));
                                            }
                                            if slot.is_none() {
                                                break;
                                            }
                                        }
                                        a.label()
                                    }
                                };
                                let used = ui.cursor().left() - start;
                                ui.add_space((185.0 - used).max(8.0));
                                ui.label(egui::RichText::new(what).size(15.5).color(egui::Color32::WHITE));
                            });
                        }
                    };
                    if cols == 2 {
                        ui.columns(2, |c| {
                            for s in &LEFT {
                                section(&mut c[0], s);
                            }
                            for s in &RIGHT {
                                section(&mut c[1], s);
                            }
                        });
                    } else {
                        for s in LEFT.iter().chain(RIGHT.iter()) {
                            section(ui, s);
                        }
                    }
                    })
                });
                let new_ch = sc.inner.content_size.y;
                if (new_ch - ch).abs() > 0.5 {
                    ctx.data_mut(|d| d.insert_temp(ch_id, new_ch));
                    ctx.request_repaint();
                }
            });
        });
        ctx.move_to_top(area.response.layer_id);
        self.help_apply(reset, take, cancel, click, clear);
    }
}

/// A key chip of the `?` list. kind: 0 fixed key, 1 key that can be changed, 2 waiting for a key, 3 empty slot ("+").
fn kchip(ui: &mut egui::Ui, text: &str, kind: u8) -> egui::Response {
    let (fill, stroke, ink) = match kind {
        2 => (egui::Color32::from_rgb(42, 42, 42), ACCENT, ACCENT),
        3 => (egui::Color32::TRANSPARENT, egui::Color32::from_rgb(58, 58, 58), MUTED),
        _ => (egui::Color32::from_rgb(42, 42, 42), egui::Color32::from_rgb(68, 68, 68), egui::Color32::WHITE),
    };
    let g = ui.painter().layout_no_wrap(text.to_string(), semibold(14.0), ink);
    let sense = if kind == 0 { egui::Sense::hover() } else { egui::Sense::click() };
    let (r, resp) = ui.allocate_exact_size(egui::vec2((g.size().x + 14.0).max(26.0), 24.0), sense);
    ui.painter().rect(r, 5.0, fill, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, ink);
    if kind == 0 {
        resp
    } else {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// Small button of the `?` list.
fn kbtn(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(text).size(14.5).color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(42, 42, 42)).corner_radius(5.0)).clicked()
}
