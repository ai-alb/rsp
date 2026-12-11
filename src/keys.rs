// The HTML's keyboard movement (included in app.rs): J / K rows, H / L up / in, M panes, Backspace / ; history,
// E / R tabs, D remove, / search, Enter play / open.
const TAB_ORDER: [Tab; 13] = [Tab::Songs, Tab::Dir, Tab::Pinned, Tab::Albums, Tab::Artists, Tab::Genres, Tab::Years, Tab::RecentAdd, Tab::RecentPlay, Tab::Favs, Tab::MostPlayed, Tab::Unplayed, Tab::Playlists];

const KB_LIB: u8 = 0;
const KB_NP: u8 = 1;
const KB_QUEUE: u8 = 2;

/// A library place, for Backspace / ; (HTML navH).
struct NavState {
    tab: Tab,
    dir_mode: DirMode,
    lin: Option<String>,
    tree: Option<String>,
    group: Option<String>,
    sc: f32,
}

impl App {
    fn kb_key(&self, pane: u8) -> Option<KbList> {
        (pane == KB_LIB).then(|| (self.nav_gen, self.search.clone(), self.tab.key()))
    }

    /// The focused row of a pane (None when the list has changed since).
    fn kb_row(&self, pane: u8) -> Option<usize> {
        let same = |l: &KbList| l.0 == self.nav_gen && l.1 == self.search && l.2 == self.tab.key();
        self.kb.as_ref().filter(|k| k.0 == pane && (pane != KB_LIB || k.2.as_ref().is_some_and(same))).map(|k| k.1)
    }

    fn q_rows(&self) -> usize {
        if self.q_search.trim().is_empty() {
            self.queue.len()
        } else {
            self.q_hits.len()
        }
    }

    fn q_song_at(&self, row: usize) -> Option<usize> {
        if self.q_search.trim().is_empty() {
            (row < self.queue.len()).then_some(row)
        } else {
            self.q_hits.get(row).copied()
        }
    }

    /// Focus row `i` of the library / queue and scroll it into view.
    fn kb_focus(&mut self, pane: u8, i: usize) {
        let (off, view) = if pane == KB_QUEUE { (self.q_off, self.q_view_h) } else { (self.lib_off, self.lib_view_h) };
        let top = i as f32 * LIST_ROW_H;
        let want = if top < off {
            Some(top)
        } else if top + LIST_ROW_H > off + view {
            Some(top + LIST_ROW_H - view)
        } else {
            None
        };
        if pane == KB_QUEUE {
            self.q_req = want.or(self.q_req);
            self.q_center = false;
        } else {
            self.lib_req = want.or(self.lib_req);
        }
        if let Some(w) = want {
            // keep a held key in step before the next frame is drawn
            if pane == KB_QUEUE {
                self.q_off = w;
            } else {
                self.lib_off = w;
            }
        }
        self.kb = Some((pane, i, self.kb_key(pane)));
    }

    fn kb_pane(&self, ctx: &egui::Context) -> u8 {
        if let Some(k) = &self.kb {
            return if k.0 == KB_NP { KB_LIB } else { k.0 };
        }
        let p = ctx.input(|i| i.pointer.hover_pos());
        if p.is_some_and(|p| self.q_view.contains(p)) {
            KB_QUEUE
        } else {
            KB_LIB
        }
    }

    fn kb_move(&mut self, ctx: &egui::Context, down: bool) {
        let pane = self.kb_pane(ctx);
        let n = if pane == KB_QUEUE { self.q_rows() } else { self.rows.len() };
        if n == 0 {
            return;
        }
        self.pview = if pane == KB_QUEUE { 2 } else { 0 };
        let mut i = match self.kb_row(pane).filter(|i| *i < n) {
            Some(c) => {
                if down {
                    (c + 1).min(n - 1)
                } else {
                    c.saturating_sub(1)
                }
            }
            None => {
                let off = if pane == KB_QUEUE { self.q_off } else { self.lib_off };
                ((off / LIST_ROW_H).ceil() as usize).min(n - 1) // nothing selected yet: the first row in view
            }
        };
        // Full search headings are not rows
        while pane == KB_LIB && matches!(self.rows.get(i), Some(Row::Head { .. })) {
            let next = if down || i == 0 { i + 1 } else { i - 1 };
            if next >= n {
                return;
            }
            i = next;
        }
        self.kb_focus(pane, i);
    }

    /// M: library -> now playing -> queue -> library.
    fn kb_next_pane(&mut self) {
        let to = match self.kb.as_ref().map(|k| k.0) {
            Some(KB_LIB) => KB_NP,
            Some(KB_NP) => KB_QUEUE,
            _ => KB_LIB,
        };
        self.kb_to(to);
    }

    /// Focus a pane on a sensible row: the playing song, else the first row in view.
    fn kb_to(&mut self, pane: u8) {
        if pane == KB_NP {
            self.kb = Some((KB_NP, 0, None));
            self.pview = 1;
        } else if pane == KB_QUEUE {
            self.pview = 2;
            if self.ly.shown {
                self.ly_set_pane(false);
            }
            let n = self.q_rows();
            if n > 0 {
                // R340: while the queue is searched the rows are the hits, so the playing song's row is its place among them
                let row = if self.q_search.trim().is_empty() { self.cur } else { self.cur.and_then(|c| self.q_hits.iter().position(|h| *h == c)) };
                let i = row.unwrap_or(0).min(n - 1);
                self.kb_focus(KB_QUEUE, i);
            } else {
                self.kb = Some((KB_QUEUE, 0, None));
            }
        } else {
            self.pview = 0;
            let n = self.rows.len();
            if n > 0 {
                let cur = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone());
                let i = cur
                    .and_then(|p| self.rows.iter().position(|r| matches!(r, Row::Song(si) if self.songs[*si].path == p)))
                    .unwrap_or_else(|| ((self.lib_off / LIST_ROW_H).ceil() as usize).min(n - 1));
                self.kb_focus(KB_LIB, i);
            } else {
                self.kb = Some((KB_LIB, 0, self.kb_key(KB_LIB)));
            }
        }
    }

    /// Opens the folder / group in row `ri`; false if the row is not one.
    fn open_row(&mut self, ri: usize) -> bool {
        let Some(Row::Folder(f)) = self.rows.get(ri) else { return false };
        let path = f.path.clone();
        let full = self.full_on();
        let kind = if full || self.tab == Tab::Pinned { self.full_kind.get(&ri).copied() } else { self.tab.grouped().then_some(self.tab) };
        if full {
            self.search.clear();
            self.dir_mode = DirMode::Linear;
        }
        if let Some(t) = kind {
            if self.tab != t {
                self.set_tab(t);
            }
            self.group = Some(path);
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.dirty = true;
        } else {
            if self.tab != Tab::Dir {
                self.set_tab(Tab::Dir);
            }
            self.navigate(Some(path));
        }
        self.kb = None;
        true
    }

    /// L: the focused folder, else the one under the pointer, else the one holding the playing song.
    fn level_in(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.kb_row(KB_LIB) {
            if self.open_row(i) {
                return;
            }
        }
        let hover = ctx.input(|i| i.pointer.hover_pos()).filter(|p| self.lib_list.contains(*p));
        if let Some(p) = hover {
            let i = ((p.y - self.lib_list.top() + self.lib_off) / LIST_ROW_H).floor().max(0.0) as usize;
            if self.open_row(i) {
                return;
            }
        }
        let cur = self.cur.and_then(|c| self.queue.get(c)).cloned();
        if let Some(s) = cur {
            let dir = Path::new(&s.path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
            let tab = self.tab;
            let found = self.rows.iter().position(|r| match r {
                Row::Folder(f) if tab.grouped() => Self::in_group(tab, &s, f.path.as_str()),
                Row::Folder(f) => {
                    if f.recursive {
                        dir.starts_with(&f.path)
                    } else {
                        dir == Path::new(&f.path)
                    }
                }
                Row::Song(_) | Row::Head { .. } => false,
            });
            if let Some(i) = found {
                self.open_row(i);
                return;
            }
        }
        self.say("Point at (or focus) a folder, album, artist or genre, then press L");
    }

    /// H: one level up.
    fn level_up(&mut self) {
        self.pview = 0;
        if (self.tab == Tab::Dir && self.can_go_back()) || (self.tab.grouped() && self.group.is_some()) {
            self.search.clear();
            self.go_back();
            self.kb = None;
        } else {
            self.say("Already at the top level");
        }
    }

    /// After Back / H: put the list where it was when that place was left (HTML savedScroll).
    fn restore_back_scroll(&mut self) {
        // Tree with one library folder: "nothing opened" and "that folder opened" are the same place
        let only = (self.folders.len() == 1).then(|| self.folders[0].clone());
        let tree = |t: &Option<String>| t.clone().or_else(|| only.clone());
        let upto = (self.navi + 1).min(self.navh.len());
        let found = self.navh[..upto].iter().rev().find(|e| {
            e.tab == self.tab
                && if self.tab.grouped() {
                    e.group == self.group
                } else if self.dir_mode == DirMode::Linear {
                    e.dir_mode == self.dir_mode && e.lin == self.lin_path
                } else {
                    e.dir_mode == self.dir_mode && tree(&e.tree) == tree(&self.tree_path)
                }
        });
        if let Some(sc) = found.map(|e| e.sc) {
            self.lib_req = Some(sc);
        }
    }

    /// Remembers every library place shown (called once per frame).
    fn nav_note(&mut self) {
        let same = self.navh.get(self.navi).is_some_and(|e| e.tab == self.tab && e.dir_mode == self.dir_mode && e.lin == self.lin_path && e.tree == self.tree_path && e.group == self.group);
        if same {
            self.navh[self.navi].sc = self.lib_off;
            return;
        }
        self.navh.truncate(if self.navh.is_empty() { 0 } else { self.navi + 1 });
        self.navh.push(NavState { tab: self.tab, dir_mode: self.dir_mode, lin: self.lin_path.clone(), tree: self.tree_path.clone(), group: self.group.clone(), sc: 0.0 });
        if self.navh.len() > 100 {
            self.navh.remove(0);
        }
        self.navi = self.navh.len() - 1;
    }

    fn nav_go(&mut self, forward: bool) {
        let j = if forward { Some(self.navi + 1).filter(|j| *j < self.navh.len()) } else { self.navi.checked_sub(1) };
        let Some(j) = j else {
            self.say(if forward { "Nothing further forward" } else { "Nothing further back" });
            return;
        };
        let e = &self.navh[j];
        let (tab, mode, lin, tree, group, sc) = (e.tab, e.dir_mode, e.lin.clone(), e.tree.clone(), e.group.clone(), e.sc);
        self.navi = j;
        self.tab = tab;
        self.dir_mode = mode;
        self.lin_path = lin;
        self.tree_path = tree;
        self.group = group;
        self.search.clear();
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
        self.lib_req = Some(sc);
        self.pview = 0;
        self.kb = None;
    }

    /// A dialog is open: keys and mouse side buttons must not reach the lists behind it (R248, R194). The lyrics editor is not in
    /// this list on purpose: Play / Next / Prev keep working while lines are stamped (`kb_keys` blocks the list keys for it itself).
    fn modal_open(&self) -> bool {
        self.lyp.is_some() || self.ly_ask.is_some() || self.tf.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some()
    }

    /// Single-key shortcuts of the HTML (not while typing or with a menu open).
    fn kb_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.kb = None;
        }
        if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) || self.lyed.is_some() || self.modal_open() {
            return;
        }
        let question = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "?")));
        if self.help_open {
            if self.kb_cap.is_some() {
                return; // a key chip waits for its new key (help_panel reads it)
            }
            let pk = self.keymap.pressed(ctx);
            if question || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || Keymap::is(pk, Act::Close) {
                self.help_open = false;
            }
            return;
        }
        if question {
            self.help_open = true;
            return;
        }
        use egui::Key as K;
        let fixed = |k: K| ctx.input(|i| i.key_pressed(k) && !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command); // keys that cannot be changed
        let pk = self.keymap.pressed(ctx);
        let hit = |a: Act| Keymap::is(pk, a);
        if hit(Act::Down) {
            self.kb_move(ctx, true);
        }
        if hit(Act::Up) {
            self.kb_move(ctx, false);
        }
        if hit(Act::Out) {
            self.level_up();
        }
        if hit(Act::In) {
            self.level_in(ctx);
        }
        if hit(Act::FocusPane) {
            self.kb_next_pane();
        }
        if hit(Act::Jump) {
            // library <-> queue
            let to = if self.kb_pane(ctx) == KB_QUEUE { KB_LIB } else { KB_QUEUE };
            self.kb_to(to);
        }
        if hit(Act::FullSearch) {
            self.toggle_full();
        }
        if hit(Act::Maximise) {
            // F: maximised -> phone size (phone_size), anything else -> maximised
            let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            if maxed {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(crate::phone_size(ctx)));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
        if hit(Act::Pane) {
            if self.is_phone {
                // phone: the right pane is its own view (pview 2); show it with the pane toggled like the HTML's W
                let lyrics = !(self.pview == 2 && self.ly.shown);
                self.pview = 2;
                self.ly_set_pane(lyrics);
            } else {
                let to = !self.ly.shown;
                self.ly_set_pane(to);
            }
        }
        for (act, forward) in [(Act::LyrPrev, false), (Act::LyrNext, true)] {
            if hit(act) {
                self.ly_step(forward);
            }
        }
        if hit(Act::Rescan) && self.scan_rx.is_none() && !self.folders.is_empty() {
            self.start_scan(ctx, false); // quick rescan (user: U; P stays previous song)
        }
        if hit(Act::Back) {
            self.nav_go(false);
        }
        if hit(Act::Fwd) {
            self.nav_go(true);
        }
        if fixed(K::Escape) || hit(Act::Close) {
            self.kb = None;
            if self.q_sel_mode {
                self.q_sel_set(false); // HTML: Esc / Q leave select mode
            }
        }
        for (act, step) in [(Act::TabPrev, -1isize), (Act::TabNext, 1)] {
            if hit(act) {
                let at = TAB_ORDER.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
                let next = TAB_ORDER[(at + step).rem_euclid(TAB_ORDER.len() as isize) as usize];
                self.search.clear();
                self.set_tab(next);
                self.dirty = true;
                self.pview = 0;
                self.kb = None;
            }
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "/"))) {
            self.focus_search = true;
            self.pview = 0;
            self.kb = None;
        }
        if fixed(K::Enter) {
            match self.kb.as_ref().map(|k| k.0) {
                Some(KB_LIB) => {
                    if let Some(i) = self.kb_row(KB_LIB) {
                        if matches!(self.rows.get(i), Some(Row::Song(_))) {
                            self.play_from_rows(i);
                        } else {
                            self.open_row(i);
                        }
                    }
                }
                Some(KB_NP) => self.toggle_play(),
                Some(KB_QUEUE) => {
                    if let Some(s) = self.kb_row(KB_QUEUE).and_then(|r| self.q_song_at(r)) {
                        if self.cur != Some(s) {
                            self.play_index(s);
                        }
                    }
                }
                _ => {}
            }
        }
        if hit(Act::Remove) && self.q_sel_mode && !self.q_sel.is_empty() {
            let set = self.q_sel.clone(); // select mode: D removes the ticked songs
            self.queue_remove_set(&set);
        } else if hit(Act::Remove) {
            if let Some(r) = self.kb_row(KB_QUEUE) {
                if let Some(s) = self.q_song_at(r) {
                    self.queue_remove(s);
                    let n = self.queue.len();
                    if n > 0 && self.q_search.trim().is_empty() {
                        self.kb_focus(KB_QUEUE, r.min(n - 1));
                    } else {
                        self.kb = None;
                    }
                }
            }
        }
    }
}

/// Focus ring of the keyboard-selected row (HTML .row:focus-visible: 2 px green, inside).
fn kb_ring(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_filled(rect, 4.0, egui::Color32::from_white_alpha(14));
    ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
}

/// Escape for a dialog that holds typed text. While an input method (IME, CJK typing) is composing, Escape only ends the
/// composition: it does not close the dialog. The key press is always consumed. `id` names the dialog.
fn esc_key(ctx: &egui::Context, id: &str) -> bool {
    let now = ctx.input(|i| i.time);
    let key = egui::Id::new(("esc_ime", id));
    if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))) {
        ctx.data_mut(|d| d.insert_temp(key, now));
    }
    let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let last = ctx.data(|d| d.get_temp::<f64>(key)).unwrap_or(-10.0);
    esc && now - last > 0.3
}

/// A dialog with unsaved work does not close on the first request: this returns false then (the caller tells the user). The same
/// request again, with nothing changed since (`sig` = a summary of the work), closes. Nothing unsaved (`dirty` false) closes at once.
fn close_ok(ctx: &egui::Context, id: &str, dirty: bool, sig: String) -> bool {
    let key = egui::Id::new(("close_warn", id));
    let now = ctx.input(|i| i.time);
    let warned = ctx.data(|d| d.get_temp::<(String, f64)>(key));
    // the warning is only good for 15 s: an old one (dialog closed another way) must not let a later close skip it
    if !dirty || warned.is_some_and(|(s, t)| s == sig && now - t < 15.0) {
        ctx.data_mut(|d| d.remove::<(String, f64)>(key));
        return true;
    }
    ctx.data_mut(|d| d.insert_temp(key, (sig, now)));
    false
}
