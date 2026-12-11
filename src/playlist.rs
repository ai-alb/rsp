// Playlists (HTML 3812-4030: playlists, pickPlaylist, name dialog, delete confirm). Included in app.rs.
// A playlist is a name plus an ordered list of song paths. Songs that are not in the library right now stay in the list
// (HTML "missing") and come back in place when the file returns. A song is never twice in one playlist.
// The picker / name / delete dialogs are one popup (HTML #cmenu in mode pick / name / del): bg #282828, radius 6, padding 4,
// shadow 0 16px 32px rgba(0,0,0,.5), min width 210, max 300; list max-height min(40vh, 280px).

struct Playlist {
    id: i64,
    name: String,
    keys: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum NameKind {
    New,
    NewAdd,
    Rename(i64),
}

enum PlMode {
    Pick,
    Name { title: String, value: String, ok: &'static str, kind: NameKind, first: bool },
    Del(i64),
}

struct PlPop {
    songs: Vec<Arc<Song>>,
    mode: PlMode,
    pos: egui::Pos2,
    fresh: bool,
    qsel: bool, // opened from the queue's select mode: leave select mode after adding
    up: bool,   // anchored above a button at the bottom (HTML placeCm: right edge on the button, opens upwards)
    counts: Option<Vec<usize>>, // pick mode: songs of each playlist that are in the library, worked out on the first frame (not at every frame)
}

enum PlAct {
    Add(i64),
    ToName,
    Create(String, NameKind),
    Rename(i64, String),
    Delete(i64),
    Close,
}

/// Top-left of the menu that is being drawn (the dialog that replaces it opens at the same place, like the HTML).
fn menu_at(ui: &egui::Ui) -> egui::Pos2 {
    ui.min_rect().left_top() - egui::vec2(4.0, 4.0)
}

/// Menu row with the song count on the right (HTML `.pls button span`: margin-left auto, #b3b3b3, .8rem).
fn mitem_count(ui: &mut egui::Ui, icon: &str, label: &str, count: usize) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let cy = rect.center().y;
    if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, egui::Color32::from_rgb(62, 62, 62));
    }
    paint_glyph(ui.painter(), egui::pos2(rect.left() + 21.0, cy), icon, 18.0, false, MUTED);
    let g = ui.painter().layout_no_wrap(count.to_string(), egui::FontId::proportional(12.8), MUTED);
    let gw = g.size().x;
    let gh = g.size().y;
    ui.painter().galley(egui::pos2(rect.right() - 12.0 - gw, cy - gh / 2.0), g, MUTED);
    let clip = egui::Rect::from_min_max(egui::pos2(rect.left() + 42.0, rect.top()), egui::pos2(rect.right() - 24.0 - gw, rect.bottom()));
    let lg = lay_ell(ui.painter(), label, &egui::FontId::proportional(14.4), egui::Color32::WHITE, clip.width());
    ui.painter().galley(egui::pos2(rect.left() + 42.0, cy - lg.size().y / 2.0), lg, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `.acts button` (padding 7 14, radius 999, chip bg #2a2a2a) and `.pri` (white, black text, hover #e6e6e6).
fn pl_pill(ui: &mut egui::Ui, text: &str, pri: bool) -> egui::Response {
    let ink = if pri { egui::Color32::BLACK } else { egui::Color32::WHITE };
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.4), ink);
    let size = egui::vec2(g.size().x + 28.0, g.size().y + 14.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hov = resp.hovered();
    let bg = if pri { egui::Color32::from_gray(if hov { 230 } else { 255 }) } else { egui::Color32::from_gray(if hov { 51 } else { 42 }) };
    ui.painter().rect_filled(rect, rect.height() / 2.0, bg);
    let at = rect.center() - g.size() / 2.0;
    ui.painter().galley(at, g, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Rows of the playlist menu (HTML kind 'p': Play next, Add to queue, Add to playlist, Rename, Delete; Play comes first like the folder menu).
/// Codes pushed: 0 Play, 1 Play next, 2 Add to queue, 3 Add to playlist, 4 Rename, 5 Delete, 6 Pin / Unpin, 8 Open folder, 9 Lyrics.
fn pl_menu(ui: &mut egui::Ui, id: &str, pinned: bool, nsongs: usize, out: &mut Vec<(u8, egui::Pos2, String)>) {
    for (code, icon, label) in [(0u8, ph::PLAY, "Play"), (1, ph::SKIP_FORWARD, "Play next"), (2, ph::QUEUE, "Add to queue"), (3, ph::LIST_PLUS, "Add to playlist\u{2026}")] {
        if mitem(ui, Some(icon), label, false).clicked() {
            out.push((code, menu_at(ui), id.to_string()));
            ui.close();
        }
    }
    if mitem(ui, Some(ph::PIN), if pinned { "Unpin" } else { "Pin" }, false).clicked() {
        out.push((6, menu_at(ui), id.to_string()));
        ui.close();
    }
    msep(ui);
    if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
        out.push((8, menu_at(ui), id.to_string()));
        ui.close();
    }
    if nsongs > 0 {
        msep(ui);
        if mitem(ui, Some(ph::LRCDL), if nsongs == 1 { "Find lyrics online\u{2026}" } else { "Fetch lyrics from web" }, false).clicked() {
            out.push((9, menu_at(ui), id.to_string()));
            ui.close();
        }
    }
    msep(ui);
    if mitem(ui, Some(ph::EDIT), "Rename playlist", false).clicked() {
        out.push((4, menu_at(ui), id.to_string()));
        ui.close();
    }
    if mitem(ui, Some(ph::TRASH), "Delete playlist", false).clicked() {
        out.push((5, menu_at(ui), id.to_string()));
        ui.close();
    }
}

impl App {
    fn pl_find(&self, id: i64) -> Option<usize> {
        self.playlists.iter().position(|p| p.id == id)
    }

    fn pl_name_of(&self, key: &str) -> String {
        key.parse::<i64>().ok().and_then(|id| self.pl_find(id)).map(|i| self.playlists[i].name.clone()).unwrap_or_default()
    }

    /// path -> index in `songs`.
    fn path_map(&self) -> HashMap<&str, usize> {
        self.songs.iter().enumerate().map(|(i, s)| (s.path.as_str(), i)).collect()
    }

    /// Songs of a playlist that are in the library, in the playlist's order.
    fn pl_songs(&self, key: &str) -> Vec<Arc<Song>> {
        let Some(pi) = key.parse::<i64>().ok().and_then(|id| self.pl_find(id)) else { return vec![] };
        let m = self.path_map();
        self.playlists[pi].keys.iter().filter_map(|k| m.get(k.as_str()).map(|&i| self.songs[i].clone())).collect()
    }

    /// Row indices (into `songs`) of an open playlist; `terms` filters like the library search.
    fn build_playlist_rows(&self, terms: &[&str]) -> Vec<Row> {
        let m = self.path_map();
        if let Some(key) = &self.group {
            let Some(pi) = key.parse::<i64>().ok().and_then(|id| self.pl_find(id)) else { return vec![] };
            return self.playlists[pi].keys.iter().filter_map(|k| m.get(k.as_str()).copied()).filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).map(Row::Song).collect();
        }
        self.pl_rows(terms)
    }

    /// The playlist rows themselves (Playlists tab, Pinned tab, Full search), in the playlist sort.
    fn pl_rows(&self, terms: &[&str]) -> Vec<Row> {
        let m = self.path_map();
        let mut v: Vec<(&Playlist, usize, Option<usize>)> = self
            .playlists
            .iter()
            .filter(|p| {
                let l = p.name.to_lowercase();
                terms.iter().all(|t| l.contains(t))
            })
            .map(|p| {
                let present: Vec<usize> = p.keys.iter().filter_map(|k| m.get(k.as_str()).copied()).collect();
                (p, present.len(), present.first().copied())
            })
            .collect();
        let (by, desc) = self.pl_sort;
        v.sort_by(|a, b| {
            let o = match by {
                1 => qsort::skey(&a.0.name).cmp(&qsort::skey(&b.0.name)),
                2 => a.1.cmp(&b.1).then(a.0.id.cmp(&b.0.id)),
                _ => a.0.id.cmp(&b.0.id),
            };
            if desc { o.reverse() } else { o }
        });
        v.into_iter()
            .map(|(p, n, first)| {
                let missing = p.keys.len() - n;
                let sub = format!("Playlist \u{b7} {}{}", plural(n), if missing > 0 { format!(" \u{b7} {missing} missing") } else { String::new() });
                Row::Folder(FolderRow { agg: Agg::default(), art_song: first, name: p.name.clone(), sub, path: p.id.to_string(), recursive: false })
            })
            .collect()
    }

    /// False when the write failed (R237): the status line says so and the list on disk stays as it was.
    fn pl_save(&mut self, id: i64) -> bool {
        let Some(i) = self.pl_find(id) else { return true };
        if db::save_playlist_items(&self.db, id, &self.playlists[i].keys) {
            return true;
        }
        self.say("Could not save the playlist (database busy). It is unchanged on disk.");
        false
    }

    fn pl_refresh(&mut self) {
        if self.tab == Tab::Playlists {
            self.dirty = true;
        }
    }

    /// None when the database refused the new playlist (R238); the status line says so.
    fn pl_new(&mut self, name: &str) -> Option<i64> {
        let nm = name.trim();
        let nm = if nm.is_empty() { format!("Playlist {}", self.playlists.len() + 1) } else { nm.to_string() };
        let Some(id) = db::new_playlist(&self.db, &nm) else {
            self.say("Could not create the playlist (database busy).");
            return None;
        };
        self.playlists.push(Playlist { id, name: nm, keys: vec![] });
        self.pl_refresh();
        Some(id)
    }

    /// HTML addToPlaylist: songs already in the playlist are skipped.
    fn pl_add(&mut self, id: i64, songs: &[Arc<Song>]) {
        let Some(pi) = self.pl_find(id) else { return };
        let mut have: std::collections::HashSet<String> = self.playlists[pi].keys.iter().cloned().collect();
        let mut n = 0usize;
        for s in songs {
            if have.insert(s.path.clone()) {
                self.playlists[pi].keys.push(s.path.clone());
                n += 1;
            }
        }
        let name = self.playlists[pi].name.clone();
        let saved = n == 0 || self.pl_save(id);
        if n > 0 {
            self.pl_refresh();
        }
        if !saved {
            return; // pl_save has said why
        }
        let msg = if n > 0 { format!("Added {} to \u{201c}{}\u{201d}", plural(n), name) } else { format!("Already in \u{201c}{name}\u{201d}") };
        self.say(&msg);
    }

    fn pl_rename(&mut self, id: i64, nm: &str) {
        let nm = nm.trim();
        let Some(pi) = self.pl_find(id) else { return };
        if nm.is_empty() {
            self.say("Playlist name is empty"); // R291: the dialog is closed already, say why nothing changed
            return;
        }
        // HTML renamePlaylist: a pin follows the new name
        let (ok, nk) = (format!("p:{}", self.playlists[pi].name), format!("p:{nm}"));
        // same-named playlists share one pin key: a twin that keeps the old name keeps the pin too (R290)
        let twin = self.playlists.iter().any(|q| q.id != id && q.name == self.playlists[pi].name);
        if self.pins.contains(&ok) && !twin {
            self.pins.remove(&ok);
            self.pins.insert(nk.clone());
            db::set_pin(&self.db, &ok, false);
            db::set_pin(&self.db, &nk, true);
        }
        self.playlists[pi].name = nm.to_string();
        db::rename_playlist(&self.db, id, nm);
        self.pl_refresh();
    }

    fn pl_delete(&mut self, id: i64) {
        let Some(pi) = self.pl_find(id) else { return };
        let p = self.playlists.remove(pi);
        let gone = db::delete_playlist(&self.db, id);
        // the pin of a deleted playlist goes too (a new playlist with the same name must not start pinned)
        let pk = format!("p:{}", p.name);
        if self.pins.contains(&pk) && !self.playlists.iter().any(|q| q.name == p.name) {
            self.pins.remove(&pk);
            db::set_pin(&self.db, &pk, false);
            if self.tab == Tab::Pinned {
                self.dirty = true;
            }
        }
        if self.tab == Tab::Playlists && self.group.as_deref() == Some(id.to_string().as_str()) {
            self.group = None;
            self.nav_gen = self.nav_gen.wrapping_add(1);
        }
        self.pl_refresh();
        if gone {
            self.say(&format!("Deleted \u{201c}{}\u{201d}", p.name));
        } else {
            self.say(&format!("Could not delete \u{201c}{}\u{201d} on disk (database busy). It comes back at restart.", p.name));
        }
    }

    fn pl_remove(&mut self, id: i64, path: &str) {
        let Some(pi) = self.pl_find(id) else { return };
        let Some(i) = self.playlists[pi].keys.iter().position(|k| k == path) else { return };
        self.playlists[pi].keys.remove(i);
        let name = self.playlists[pi].name.clone();
        let saved = self.pl_save(id);
        self.pl_refresh();
        if !saved {
            return; // pl_save has said why
        }
        self.say(&format!("Removed from \u{201c}{name}\u{201d}"));
    }

    /// HTML moveInPlaylist: swaps with the next song that is in the library (missing songs keep their place).
    fn pl_move(&mut self, id: i64, path: &str, d: isize) {
        let Some(pi) = self.pl_find(id) else { return };
        let present: std::collections::HashSet<String> = {
            let m = self.path_map();
            self.playlists[pi].keys.iter().filter(|k| m.contains_key(k.as_str())).cloned().collect()
        };
        let keys = &mut self.playlists[pi].keys;
        let Some(i) = keys.iter().position(|k| k == path) else { return };
        let mut j = i as isize + d;
        while j >= 0 && (j as usize) < keys.len() && !present.contains(&keys[j as usize]) {
            j += d;
        }
        if j < 0 || j as usize >= keys.len() {
            return;
        }
        keys.swap(i, j as usize);
        self.pl_save(id);
        self.pl_refresh();
    }

    /// "Add to playlist..." picker at `at` for `songs`.
    fn pl_open(&mut self, songs: Vec<Arc<Song>>, at: egui::Pos2, qsel: bool) {
        if songs.is_empty() {
            return;
        }
        self.pl_pop = Some(PlPop { songs, mode: PlMode::Pick, pos: at, fresh: true, qsel, up: false, counts: None });
    }

    /// Same, anchored above a button at the bottom of the window: `at` = right edge / top of the button.
    fn pl_open_up(&mut self, songs: Vec<Arc<Song>>, at: egui::Pos2) {
        if songs.is_empty() {
            return;
        }
        self.pl_pop = Some(PlPop { songs, mode: PlMode::Pick, pos: at, fresh: true, qsel: false, up: true, counts: None });
    }

    fn pl_new_dialog(&mut self, at: egui::Pos2) {
        let value = format!("Playlist {}", self.playlists.len() + 1);
        self.pl_pop = Some(PlPop { songs: vec![], mode: PlMode::Name { title: "New playlist".into(), value, ok: "Create", kind: NameKind::New, first: true }, pos: at, fresh: true, qsel: false, up: false, counts: None });
    }

    fn pl_rename_dialog(&mut self, id: i64, at: egui::Pos2) {
        let value = self.pl_find(id).map(|i| self.playlists[i].name.clone()).unwrap_or_default();
        self.pl_pop = Some(PlPop { songs: vec![], mode: PlMode::Name { title: "Rename playlist".into(), value, ok: "Save", kind: NameKind::Rename(id), first: true }, pos: at, fresh: true, qsel: false, up: false, counts: None });
    }

    fn pl_delete_dialog(&mut self, id: i64, at: egui::Pos2) {
        self.pl_pop = Some(PlPop { songs: vec![], mode: PlMode::Del(id), pos: at, fresh: true, qsel: false, up: false, counts: None });
    }

    /// Runs the rows of a playlist menu (`pl_menu`).
    fn pl_menu_run(&mut self, ctx: &egui::Context, items: Vec<(u8, egui::Pos2, String)>) {
        for (code, at, key) in items {
            let Ok(id) = key.parse::<i64>() else { continue };
            match code {
                0 => {
                    let l = self.pl_songs(&key);
                    self.play_list(l);
                }
                1 => {
                    let l = self.pl_songs(&key);
                    self.queue_play_next_many(l);
                }
                2 => {
                    let l = self.pl_songs(&key);
                    self.queue_add_many(l);
                }
                3 => {
                    let l = self.pl_songs(&key);
                    self.pl_open(l, at, false);
                }
                4 => self.pl_rename_dialog(id, at),
                6 => {
                    let pk = format!("p:{}", self.pl_name_of(&key));
                    self.toggle_pin(&pk);
                }
                9 => {
                    let l = self.pl_songs(&key);
                    self.ly_menu_songs(ctx, l);
                }
                8 => {
                    let mut ds: Vec<String> = vec![];
                    for s in self.pl_songs(&key) {
                        if let Some(d) = Path::new(&s.path).parent().map(|d| d.to_string_lossy().into_owned()) {
                            if !d.is_empty() && !ds.contains(&d) {
                                ds.push(d);
                            }
                        }
                    }
                    if !ds.is_empty() {
                        self.loc_action(ctx, 6, &ds.join("\n"));
                    }
                }
                _ => self.pl_delete_dialog(id, at),
            }
        }
    }

    fn pl_sort_save(&self) {
        self.put("plsort", &format!("{},{}", self.pl_sort.0, u8::from(self.pl_sort.1)));
    }

    /// The popup itself; called once per frame from `ui`.
    fn pl_popup(&mut self, ctx: &egui::Context) {
        let Some(mut pop) = self.pl_pop.take() else { return };
        let fresh = std::mem::take(&mut pop.fresh);
        let mut act: Option<PlAct> = None;
        let screen_h = ctx.content_rect().height();
        let frame = egui::Frame::NONE
            .fill(egui::Color32::from_rgb(40, 40, 40))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(4))
            .shadow(egui::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) });
        let out = egui::Area::new(egui::Id::new("pl_pop")).order(egui::Order::Foreground).pivot(if pop.up { egui::Align2::RIGHT_BOTTOM } else { egui::Align2::LEFT_TOP }).fixed_pos(pop.pos).constrain(true).show(ctx, |ui| {
            frame.show(ui, |ui| {
                menu_style(ui, 210.0);
                match &mut pop.mode {
                    PlMode::Pick => {
                        mhead(ui, "Add to playlist");
                        if !self.playlists.is_empty() {
                            if pop.counts.as_ref().map_or(true, |c| c.len() != self.playlists.len()) {
                                let m = self.path_map();
                                pop.counts = Some(self.playlists.iter().map(|p| p.keys.iter().filter(|k| m.contains_key(k.as_str())).count()).collect());
                            }
                            let counts = pop.counts.as_deref().unwrap_or(&[]);
                            egui::ScrollArea::vertical().max_height((screen_h * 0.4).min(280.0)).auto_shrink([false, true]).show(ui, |ui| {
                                for (pi, p) in self.playlists.iter().enumerate() {
                                    let n = counts.get(pi).copied().unwrap_or(0);
                                    if mitem_count(ui, ph::QUEUE, &p.name, n).clicked() {
                                        act = Some(PlAct::Add(p.id));
                                    }
                                }
                            });
                            msep(ui);
                        }
                        if mitem(ui, Some(ph::PLUS), "New playlist\u{2026}", false).clicked() {
                            act = Some(PlAct::ToName);
                        }
                    }
                    PlMode::Name { title, value, ok, kind, first } => {
                        mhead(ui, title);
                        let id = egui::Id::new("pl_name_edit");
                        let focused = ui.memory(|m| m.has_focus(id));
                        ui.add_space(4.0);
                        let mut te_out = None;
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let w = ui.available_width() - 8.0;
                            egui::Frame::NONE
                                .fill(egui::Color32::from_gray(42))
                                .stroke(egui::Stroke::new(1.0, if focused { ACCENT } else { egui::Color32::TRANSPARENT }))
                                .corner_radius(4.0)
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width(w - 22.0);
                                    te_out = Some(egui::TextEdit::singleline(value).id(id).frame(egui::Frame::NONE).char_limit(80).desired_width(f32::INFINITY).font(egui::FontId::proportional(14.4)).text_color(egui::Color32::WHITE).show(ui));
                                });
                        });
                        if let Some(mut te) = te_out {
                            if *first {
                                *first = false;
                                te.response.request_focus();
                                let n = value.chars().count();
                                te.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                                te.state.store(ctx, id);
                            }
                            if te.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                act = Some(if let NameKind::Rename(rid) = *kind { PlAct::Rename(rid, value.clone()) } else { PlAct::Create(value.clone(), *kind) });
                            }
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if pl_pill(ui, ok, true).clicked() {
                                act = Some(if let NameKind::Rename(rid) = *kind { PlAct::Rename(rid, value.clone()) } else { PlAct::Create(value.clone(), *kind) });
                            }
                            if pl_pill(ui, "Cancel", false).clicked() {
                                act = Some(PlAct::Close);
                            }
                        });
                        ui.add_space(8.0);
                    }
                    PlMode::Del(id) => {
                        let name = self.pl_find(*id).map(|i| self.playlists[i].name.clone()).unwrap_or_default();
                        mhead(ui, &format!("Delete \u{201c}{name}\u{201d}?"));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if pl_pill(ui, "Delete", true).clicked() {
                                act = Some(PlAct::Delete(*id));
                            }
                            if pl_pill(ui, "Cancel", false).clicked() {
                                act = Some(PlAct::Close);
                            }
                        });
                        ui.add_space(8.0);
                    }
                }
            });
        });
        // Esc closes; a click outside closes (not on the frame that opened it)
        if act.is_none() {
            let esc = esc_key(ctx, "playlist"); // not while CJK typing is composing (R266)
            let outside = !fresh && ctx.input(|i| i.pointer.any_pressed()) && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !out.response.rect.contains(p));
            if esc || outside {
                act = Some(PlAct::Close);
            }
        }
        let qsel = pop.qsel;
        match act {
            None => {
                self.pl_pop = Some(pop);
                // R289: one more frame after the popup opens (it settles its size); after that input wakes the app, an open menu does not burn CPU
                if fresh {
                    ctx.request_repaint();
                }
            }
            Some(PlAct::Close) => {}
            Some(PlAct::Add(id)) => {
                self.pl_add(id, &pop.songs);
                if qsel {
                    self.q_sel_set(false);
                }
            }
            Some(PlAct::ToName) => {
                let value = format!("Playlist {}", self.playlists.len() + 1);
                pop.mode = PlMode::Name { title: "New playlist".into(), value, ok: "Create & add", kind: NameKind::NewAdd, first: true };
                self.pl_pop = Some(pop);
            }
            Some(PlAct::Create(name, kind)) => {
                let Some(id) = self.pl_new(&name) else { return };
                if kind == NameKind::NewAdd {
                    self.pl_add(id, &pop.songs);
                    if qsel {
                        self.q_sel_set(false);
                    }
                } else {
                    let nm = self.pl_find(id).map(|i| self.playlists[i].name.clone()).unwrap_or_default();
                    self.say(&format!("Created \u{201c}{nm}\u{201d}"));
                }
            }
            Some(PlAct::Rename(id, name)) => self.pl_rename(id, &name),
            Some(PlAct::Delete(id)) => self.pl_delete(id),
        }
    }
}
