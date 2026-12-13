// Queue panel. `queue_pane` lays it out; header, search row, pointer drag, row menu and the
// actions picked during a frame are separate methods below.

/// What was picked in the queue panel this frame; `q_apply` runs it after the list is drawn.
#[derive(Default)]
struct QActs {
    play: Option<usize>,
    cover_tog: bool, // click on the playing song's cover: play / pause
    remove: Option<usize>,
    mv: Option<(usize, usize)>,
    next: Option<usize>,
    det: Option<String>, // "Song details" menu item: path of the song
    ly: Vec<Arc<Song>>,
    locs: Vec<(u8, String)>, // 1 = show in Directory tab, 3 = open file location
    tog: Vec<(u8, String)>, // 0 = pin, 1 = favourite
    toggle: Option<(usize, bool)>, // select mode: row clicked (index, shift held)
    selhere: Option<usize>,
    multi: Option<u8>, // menu of a ticked row: 0 = play next, 1 = remove
    pl: Vec<(Vec<Arc<Song>>, egui::Pos2, bool)>, // "Add to playlist..." picks (songs, place, leave select mode)
    rm_set: Option<std::collections::HashSet<String>>,
    clear: bool,
}

/// Per-frame settings every queue row needs (read-only).
struct QRowCtx {
    row_h: f32,
    tx: f32,  // text left (grid with select mode)
    txt: f32, // text width reserve
    now: f64,
    filtering: bool,
    sel_mode: bool,
    q_file: bool,
    audio_on: bool,
    qn: usize,
    rc_block: bool,
    kb_q: Option<usize>,
}

/// What the rows saw this frame; `queue_pane` acts on it after the list.
#[derive(Default)]
struct QRowOut {
    rc_press: Option<(usize, egui::Pos2)>, // right-click press on a row (swipe select)
    q_press: Option<(usize, f32)>,         // press on a grip (drag)
    hov_q: Option<Arc<Song>>,              // row under the pointer
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn queue_pane(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, phone: bool, th: &theme::Theme, ac: egui::Color32, np_a: egui::Color32, np_b: egui::Color32, q_a: egui::Color32, q_b: egui::Color32, tools_gap: f32, q_rect: &mut egui::Rect) {
        *q_rect = ui.max_rect();
        // phone: the pane is inset 16 px on the player-gradient background (HTML #now padding 16, #lyc)
        let q_area = if phone {
            theme::grad(ui.painter(), ui.max_rect(), np_a, np_b, th);
            ui.max_rect().shrink(16.0)
        } else {
            ui.max_rect()
        };
        theme::grad(ui.painter(), q_area, q_a, q_b, th);
        if self.ly.shown {
            self.q_lyrics(ui, ctx, phone, q_area, q_a, q_b, ac, tools_gap, *q_rect);
            return;
        }
        let q_margin = if phone { egui::Margin { left: 28, right: 28, top: 16, bottom: 16 } } else { egui::Margin::symmetric(12, 0) };
        contained(ui, q_margin, |ui| {
        // #uh: padding 46 2 6 8, a 32 px row (title, then 32 px circle buttons under the Theme button), gap 4, centred totals
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(if phone { 0.0 } else { 46.0 });
        let mut acts = QActs::default();
        let n = self.queue.len();
        self.q_head(ui, phone, n, &mut acts);
        let q_changed = self.q_search_row(ui, n);
        ui.add_space(6.0);

        let row_h = LIST_ROW_H;
        let qn = self.queue.len();
        let filtering = !self.q_search.trim().is_empty();
        let hits = self.q_hits_prepare(filtering, qn);
        let rows = hits.as_ref().map_or(qn, |h| h.len());
        if q_changed && !filtering {
            self.q_center = true; // back to the playing song
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = ui.input(|i| i.time);
        let scroll_by = self.q_pointer(ui, qn, row_h, now, filtering);
        let rc_block = self.q_rc.as_ref().is_some_and(|r| r.go) || now < self.q_rc_until;
        let sel_mode = self.q_sel_mode;
        let (tx, txt) = if sel_mode { (40.0f32, 100.0f32) } else { (24.0f32, 84.0f32) }; // HTML #upn.selmode li .row padding-left 40
        let audio_on = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let q_file = self.name_file == Some(true);
        // centre the playing song: nothing to do near the top (offset stays 0), in the middle of the view once past the middle,
        // and the natural end of the list near the bottom (clamped); runs at start and whenever the playing row changes
        let q_want = self.q_scroll_to(ui, qn, row_h, filtering, q_changed, scroll_by);
        let mut q_sa = egui::ScrollArea::vertical().id_salt("queue_scroll").auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        self.q_sc.set_rows(row_h, tx + 48.0); // cover: x `tx`, 48 wide
        if let Some(y) = self.q_sc.pre(ui.ctx(), q_want) {
            q_sa = q_sa.vertical_scroll_offset(y);
        }
        let over = self.q_sc.over();
        let kb_q = self.kb_row(KB_QUEUE);
        let mut out = QRowOut::default(); // what the rows saw: press for a drag, right-click press, row under the pointer (cover preload)
        let rc = QRowCtx { row_h, tx, txt, now, filtering, sel_mode, q_file, audio_on, qn, rc_block, kb_q };
        let q_out = q_sa.show_viewport(ui, |ui, viewport| {
            ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
            ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
            // all rows keep their place in the content; only those near the view are drawn (HTML BUF), as dragged rows move out of their slot
            let (content, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), rows as f32 * row_h), egui::Sense::hover());
            let first = ((viewport.min.y / row_h).floor().max(0.0) as usize).saturating_sub(2);
            let last = ((viewport.max.y / row_h).ceil().max(0.0) as usize + 2).min(rows);
            let row_rect = |i: usize| egui::Rect::from_min_size(egui::pos2(content.left(), content.top() + i as f32 * row_h), egui::vec2(content.width(), row_h));
            if let Some(d) = self.q_drag.as_mut() {
                d.update(content.top());
            }
            let drag_j = self.q_drag.as_ref().filter(|d| d.go).map(|d| d.j);
            for slot in first..last {
                let i = hits.as_ref().map_or(slot, |h| h[slot]);
                if drag_j == Some(i) {
                    continue; // drawn last, on top
                }
                let rect = row_rect(slot);
                self.q_row(ui, slot, i, rect, drag_j.is_some(), &rc, &mut out, &mut acts);
            }
            // the dragged row on top: #2c2c2c, radius 6, shadow 0 8px 24px rgba(0,0,0,.55), scale 1.02
            if let Some(j) = drag_j {
                self.q_drag_row(ui, j, row_rect(j), now, q_file);
            }
            });
        });
        self.q_presses(ui, &out, rc_block, qn, row_h);
        self.q_after(ui, q_out.inner_rect, q_out.content_size.y, q_out.state.offset().y, ac, qn, rows, filtering);
        self.q_apply(ctx, acts, kb_q, out.hov_q);
        });
        if !phone {
            self.ly_pact(ui, q_area);
        }
    }

    /// Queue pane while the lyrics show: the lyrics pane takes the place of the list; right-click anywhere goes back to the player.
    #[allow(clippy::too_many_arguments)]
    fn q_lyrics(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, phone: bool, q_area: egui::Rect, q_a: egui::Color32, q_b: egui::Color32, ac: egui::Color32, tools_gap: f32, q_rect: egui::Rect) {
        let tools_right = if phone { ctx.content_rect().right() } else { q_area.right() } - tools_gap; // phone: the pane is inset
        self.lyrics_pane(ui, q_area, q_a, q_b, ac, tools_right, phone);
        if !phone {
            self.ly_pact(ui, q_area);
        }
        // right-click anywhere on the lyrics goes straight to the player (phone: the player view; wide: leave the lyrics pane)
        let ly_bg = ui.interact(q_area, ui.make_persistent_id("ly_bg"), egui::Sense::hover());
        if ly_bg.contains_pointer() && self.lyed.is_none() && ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary)) {
            if phone {
                self.pview = 1;
            } else {
                self.ly_set_pane(false);
            }
        }
        ui.allocate_rect(q_rect, egui::Sense::hover());
    }

    /// While searching the list shows the matches only: makes the match cache when the text or the queue changed, lets go of it when the search closed.
    fn q_hits_prepare(&mut self, filtering: bool, qn: usize) -> Option<Arc<Vec<usize>>> {
        // while searching, the list shows the matches only (no dragging); the cache is redone when the text or the queue changes
        if filtering {
            // R296: the key holds the songs themselves, so a replaced song (tag edit, rescan) is never taken for the old one
            let same = self.q_hits_key.0 == self.q_search && self.q_hits_key.1.len() == qn && self.q_hits_key.1.iter().zip(self.queue.iter()).all(|(a, b)| Arc::ptr_eq(a, b));
            if !same {
                self.q_hits = Arc::new(qsort::search(&self.queue, &self.q_search));
                self.q_hits_key = (self.q_search.clone(), self.queue.clone());
            }
            self.q_drag = None;
        } else if !self.q_hits_key.1.is_empty() {
            self.q_hits_key = (String::new(), Vec::new()); // search closed: let go of the songs held for the cache
        }
        filtering.then(|| Arc::clone(&self.q_hits))
    }

    /// One queue row: background, text, grip, `...` button, clicks and menus. What it picked goes into `acts` / `o` for `q_apply` and the press handling.
    #[allow(clippy::too_many_arguments)]
    fn q_row(&mut self, ui: &mut egui::Ui, slot: usize, i: usize, rect: egui::Rect, dragging: bool, c: &QRowCtx, o: &mut QRowOut, acts: &mut QActs) {
        let s = self.queue[i].clone();
        let resp = ui.interact(rect, ui.make_persistent_id(("qrow", i)), egui::Sense::click());
        let playing = self.cur == Some(i);
        let sel_row = c.sel_mode && self.q_sel.contains(&s.path);
        if !c.filtering && resp.contains_pointer() && ui.input(|inp| inp.pointer.button_pressed(egui::PointerButton::Secondary)) {
            if let Some(p) = ui.input(|inp| inp.pointer.interact_pos()) {
                o.rc_press = Some((i, p));
            }
        }
        let off = self.q_drag.as_mut().map_or(0.0, |d| d.offset(i, c.now));
        let vrect = rect.translate(egui::vec2(0.0, off));
        {
            let hov_row = !dragging && row_hovered(ui, rect, &resp);
            if !dragging {
                if sel_row {
                    ui.painter().rect_filled(vrect, 4.0, egui::Color32::from_white_alpha(20)); // #upn li.sel
                } else {
                    row_bg(ui, vrect, &resp);
                    if playing {
                        if let Some(ht) = self.q_hl {
                            let e = (c.now - ht) as f32;
                            let a = if e < 1.32 { 1.0 } else { (1.0 - (e - 1.32) / 0.88).max(0.0) };
                            ui.painter().rect_filled(vrect, 4.0, egui::Color32::from_rgba_unmultiplied(29, 185, 84, (0.28 * 255.0 * a) as u8));
                        }
                    }
                }
                if c.kb_q == Some(slot) {
                    kb_ring(ui, vrect);
                }
            }
            let art = art_of(&self.art, &s, false);
            row_draw(ui, vrect, c.tx, c.txt, &shown_title(&s, c.q_file), &artist_of(&s), playing, false, art.as_ref());
            if c.sel_mode {
                q_check(ui, vrect, sel_row);
            }
            if hov_row {
                o.hov_q = Some(s.clone());
                row_play_overlay(ui, vrect, c.tx, playing && c.audio_on);
            }
            if playing {
                row_eq(ui, vrect, &self.eq);
            }
            // grip (HTML: left 2, 20 wide, opacity 0 -> 1 on hover, .12 s)
            let grip = egui::Rect::from_min_size(rect.min, egui::vec2(22.0, c.row_h));
            if !c.filtering && !c.sel_mode {
                let gr = ui.interact(grip, ui.make_persistent_id(("qgrip", i)), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                let ga = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("qgrip_a", i)), hov_row || (!dragging && gr.hovered()), 0.12);
                if ga > 0.0 {
                    icons::paint(ui.painter(), egui::pos2(vrect.left() + 12.0, vrect.center().y), 16.0, "grip", MUTED.gamma_multiply(ga));
                }
                if gr.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                    if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                        o.q_press = Some((i, p.y));
                    }
                }
            }
            // "..." (HTML .mb: 32 circle, right 6, top 16, fades in on hover .12 s, hover bg #2a2a2a)
            let mc = egui::pos2(vrect.right() - 22.0, vrect.center().y);
            let mr = egui::Rect::from_center_size(mc, egui::vec2(32.0, 32.0));
            let mresp = ui.interact(mr, ui.make_persistent_id(("qmore", i)), egui::Sense::click());
            let ma = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("qmore_a", i)), !dragging && (hov_row || mresp.hovered()), 0.12);
            if ma > 0.0 {
                if mresp.hovered() {
                    ui.painter().circle_filled(mc, 16.0, egui::Color32::from_rgb(42, 42, 42).gamma_multiply(ma));
                }
                icons::paint(ui.painter(), mc, 20.0, "more", (if mresp.hovered() { egui::Color32::WHITE } else { MUTED }).gamma_multiply(ma));
            }
            // HTML upn.onclick: cover of the current song = play / pause; clicking any other song plays it
            let cov = on_cover(ui, vrect, c.tx);
            if c.sel_mode {
                if resp.clicked() && !mresp.hovered() {
                    acts.toggle = Some((i, ui.input(|inp| inp.modifiers.shift)));
                }
            } else if resp.clicked() && cov && playing && !mresp.hovered() {
                acts.cover_tog = true;
            } else if (resp.double_clicked() || (resp.clicked() && cov)) && !mresp.hovered() && !(cov && playing) {
                acts.play = Some(i);
            }
            let mut menu = |ui: &mut egui::Ui| self.q_row_menu(ui, i, &s, c.qn, c.filtering, &mut *acts);
            if !c.rc_block {
                resp.context_menu(|ui| menu(ui));
            }
            egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
        }
    }

    /// After the list: a right-click press starts the swipe select, a grip press starts a drag; the grabbing cursor while it runs.
    fn q_presses(&mut self, ui: &mut egui::Ui, o: &QRowOut, rc_block: bool, qn: usize, row_h: f32) {
        if let Some((i, p)) = o.rc_press {
            if self.q_rc.is_none() && self.q_drag.is_none() && !rc_block {
                self.q_rc = Some(QRc { j0: i, x0: p.x, y0: p.y, go: false, j1: None, base: std::collections::HashSet::new(), mode: true });
                rp(ui.ctx());
            }
        }
        if let Some((i, y)) = o.q_press {
            if self.q_drag.is_none() {
                self.q_drag = Some(QueueDrag::new(i, qn, row_h, y));
                rp(ui.ctx());
            }
        }
        if self.q_drag.as_ref().is_some_and(|d| d.go) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }

    /// After the list: remembers the view (rect, offset), scroll glow and bar, and paints the empty / no-match hint.
    #[allow(clippy::too_many_arguments)]
    fn q_after(&mut self, ui: &mut egui::Ui, inner: egui::Rect, content_h: f32, off: f32, ac: egui::Color32, qn: usize, rows: usize, filtering: bool) {
        self.q_view = inner;
        self.q_off = off;
        self.q_view_h = inner.height();
        self.q_sc.post(ui.layer_id(), inner, content_h, self.q_off);
        self.q_sc.glow(ui.painter(), inner, ac);
        if let Some(y) = hsb(ui, "queue", inner, content_h, off, 4.0) {
            self.q_req = Some(y);
        }
        // R294: painted into the list area; the `ScrollArea` takes all free height, a label after it falls outside the pane
        let hint = if qn == 0 {
            Some("The queue is empty. Double-click a song in the library, or right-click > Add to queue.")
        } else if filtering && rows == 0 {
            Some("No songs match your search.")
        } else {
            None
        };
        if let Some(h) = hint {
            let r = inner.shrink(8.0);
            let col = ui.visuals().weak_text_color();
            let g = ui.painter().layout(h.to_string(), egui::FontId::proportional(14.0), col, r.width().max(0.0));
            ui.painter().with_clip_rect(r).galley(r.min, g, col);
        }
    }

    /// Queue header: title, select / menu buttons, total and left time.
    fn q_head(&mut self, ui: &mut egui::Ui, phone: bool, n: usize, a: &mut QActs) {
        let head = if self.q_sel_mode {
            let k = self.q_sel.len();
            if k > 0 { format!("{} SELECTED", thousands(k)) } else { "SELECT SONGS".to_string() }
        } else if n == 0 { "QUEUE".to_string() } else { format!("QUEUE \u{b7} {} SONG{}{}", thousands(n), if n == 1 { "" } else { "S" }, if self.shuffle { " \u{b7} SHUFFLE ON" } else { "" }) };
        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
        let (left_x, right_x) = (row.left() + 8.0 + if phone { 38.0 } else { 0.0 }, if phone { (row.right() - 2.0).min(ui.ctx().content_rect().right() - WIN_BTNS_W - 10.0) } else { row.right() - 2.0 }); // phone: 46 px left padding clears the round Player button; the header buttons stop left of the window buttons
        let nb = if self.q_sel_mode { 6.0 } else if n > 0 { 2.0 } else { 0.0 }; // header buttons
        let hp = ui.painter().with_clip_rect(egui::Rect::from_min_max(egui::pos2(left_x, row.top()), egui::pos2(right_x - nb * 40.0, row.bottom())));
        let mut sel_on = false;
        // one galley for the whole title (letter spacing .07em), not one per letter every frame
        let mut job = egui::text::LayoutJob::default();
        job.append(&head, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: MUTED, extra_letter_spacing: 12.0 * 0.07, ..Default::default() });
        let g = hp.layout_job(job);
        hp.galley(egui::pos2(left_x, row.center().y - g.size().y / 2.0), g, MUTED);
        if self.q_sel_mode {
            // select mode (HTML paintUh): All / None, Playlist, Remove, Done
            let k = self.q_sel.len();
            let all = n > 0 && k == n;
            let cy = if phone { ui.ctx().content_rect().top() + 26.0 } else { row.center().y }; // phone: the buttons share the row of the window buttons (centre y 26)
            if q_ub(ui, "q_done", egui::pos2(right_x - 16.0, cy), "check", "Done", true).clicked() {
                self.q_sel_set(false);
            }
            if q_ub(ui, "q_rm", egui::pos2(right_x - 56.0, cy), "trash", "Remove the selected songs from the queue (D)", k > 0).clicked() {
                a.rm_set = Some(self.q_sel.clone());
            }
            if q_ub(ui, "q_pl", egui::pos2(right_x - 96.0, cy), "addpl", "Add the selected songs to a playlist", k > 0).clicked() {
                let l: Vec<Arc<Song>> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).cloned().collect();
                a.pl.push((l, egui::pos2(right_x - 150.0, row.bottom() + 6.0), true));
            }
            if q_ub(ui, "q_tags", egui::pos2(right_x - 176.0, cy), "edit", "Edit the tags of the selected songs", k > 0).clicked() {
                let mut seen = std::collections::HashSet::new();
                let paths: Vec<String> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path) && seen.insert(s.path.clone())).map(|s| s.path.clone()).collect();
                let c2 = ui.ctx().clone();
                self.taged_open(&c2, paths);
            }
            if q_ub(ui, "q_art", egui::pos2(right_x - 216.0, cy), "img", "Set the album art of the selected songs", k > 0).clicked() {
                let mut seen = std::collections::HashSet::new();
                let paths: Vec<String> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path) && seen.insert(s.path.clone())).map(|s| s.path.clone()).collect();
                let c2 = ui.ctx().clone();
                self.art_open_many(&c2, paths);
            }
            if q_ub(ui, "q_all", egui::pos2(right_x - 136.0, cy), if all { "selnone" } else { "selall" }, if all { "Select none" } else { "Select all" }, true).clicked() {
                if all {
                    self.q_sel.clear();
                } else {
                    for s in &self.queue {
                        self.q_sel.insert(s.path.clone());
                    }
                }
                self.q_sel_last = None;
            }
        } else if n > 0 {
            let cy = if phone { ui.ctx().content_rect().top() + 26.0 } else { row.center().y }; // phone: the buttons share the row of the window buttons (centre y 26)
            if q_ub(ui, "q_sel", egui::pos2(right_x - 56.0, cy), "check", "Select songs", true).clicked() {
                sel_on = true;
            }
            let mresp = q_ub(ui, "q_more", egui::pos2(right_x - 16.0, cy), "more", "", true);
            egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                menu_style(ui, 270.0);
                if mitem(ui, Some(ph::LIST_PLUS), "Add whole queue to playlist\u{2026}", false).clicked() {
                    a.pl.push((self.queue.clone(), menu_at(ui), false));
                    ui.close();
                }
                if mitem(ui, Some(ph::CHECK), "Select songs", false).clicked() {
                    sel_on = true;
                    ui.close();
                }
                msep(ui);
                if mitem(ui, Some(ph::TRASH), "Clear queue (keep playing song)", false).clicked() {
                    a.clear = true;
                    ui.close();
                }
            });
        }
        if sel_on {
            self.q_sel_set(true);
        }
        if n > 0 && !self.q_sel_mode {
            // lengths that are not known yet count as 0 and add a "+"
            let dur_of = |s: &Arc<Song>| (s.dur as f64).max(0.0);
            // one pass over the queue: total, sum after the playing song, any unknown length
            let (mut total, mut after, mut unknown) = (0.0f64, 0.0f64, false);
            for (i, s) in self.queue.iter().enumerate() {
                let d = dur_of(s);
                total += d;
                unknown |= s.dur as f64 <= 0.0;
                if self.cur.is_some_and(|c| i > c) {
                    after += d;
                }
            }
            let plus = if unknown { "+" } else { "" };
            let left = match self.cur {
                Some(c) => {
                    let played = self.engine.as_ref().map_or(0.0, |e| e.position());
                    after + self.queue.get(c).map_or(0.0, |s| (dur_of(s) - played).max(0.0))
                }
                None => total,
            };
            ui.add_space(4.0);
            let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 17.0), egui::Sense::hover());
            let mid = egui::pos2((line.left() + 8.0 + line.right() - 2.0) / 2.0, line.center().y);
            ui.painter().text(mid, egui::Align2::CENTER_CENTER, format!("{}{plus} total \u{b7} {}{plus} left", fmt_len(total), fmt_len(left)), egui::FontId::proportional(12.5), egui::Color32::from_gray(208));
        }
    }

    /// Queue search box and sort menu. True when the search text changed.
    fn q_search_row(&mut self, ui: &mut egui::Ui, n: usize) -> bool {
        // search + sort (user's addition; styled like the library's #sw row: box, 32 px circles, gap 6)
        let mut q_changed = false;
        let mut resort = false;
        if n > 0 {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                let buttons = if self.q_search.is_empty() { 1.0 } else { 2.0 };
                let w = (ui.available_width() - 2.0 - buttons * (32.0 + 6.0)).max(60.0); // sort circle lines up with the "..." circle above
                let r = ui.add(egui::TextEdit::singleline(&mut self.q_search).id_salt("queue_search").hint_text("Search queue").font(egui::FontId::proportional(13.6)).desired_width(w).margin(egui::Margin::symmetric(12, 8)));
                q_changed = r.changed();
                let esc = if r.has_focus() || r.lost_focus() { esc_key(ui.ctx(), "qsearch") } else { false }; // not while CJK typing is composing (R266)
                if r.lost_focus() && esc && !self.q_search.is_empty() {
                    self.q_search.clear();
                    q_changed = true;
                }
                if !self.q_search.is_empty() && circ(ui, ph::X, MUTED, "Clear search").clicked() {
                    self.q_search.clear();
                    q_changed = true;
                }
                let sort_btn = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort queue");
                egui::Popup::menu(&sort_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).show(|ui| {
                    menu_style(ui, 190.0);
                    mhead(ui, "Sort by");
                    for (by, name) in qsort::SORTS {
                        if mitem(ui, None, name, self.q_sort == Some(by)).clicked() {
                            // a new field starts ascending, Date modified newest first
                            if self.q_sort != Some(by) {
                                self.q_sort_desc = by == QSort::Modified;
                            }
                            self.q_sort = Some(by);
                            resort = true;
                            ui.close();
                        }
                    }
                    msep(ui);
                    if mitem(ui, None, "Descending", self.q_sort_desc).clicked() {
                        self.q_sort_desc = !self.q_sort_desc;
                        resort = true;
                        ui.close();
                    }
                });
            });
        } else {
            self.q_search.clear();
        }
        if resort {
            self.queue_sort();
        }
        q_changed
    }

    /// Scroll target for the queue list this frame (centre the playing song, search reset, pointer scroll, scrollbar request).
    fn q_scroll_to(&mut self, ui: &egui::Ui, qn: usize, row_h: f32, filtering: bool, q_changed: bool, scroll_by: Option<f32>) -> Option<f32> {
        let mut q_want = self.q_req.take();
        if let Some(c) = self.cur.filter(|_| qn > 0 && !filtering) {
            if self.q_prev != Some(c) {
                self.q_center = true;
                self.q_prev = Some(c);
            }
            if self.q_center && self.q_view_h > 0.0 && self.q_drag.is_none() {
                let max_off = (qn as f32 * row_h - self.q_view_h).max(0.0);
                q_want = Some((c as f32 * row_h - (self.q_view_h - row_h) / 2.0).clamp(0.0, max_off));
                self.q_center = false;
            } else if self.q_center {
                if self.q_view_h > 0.0 {
                    rp(ui.ctx()); // a drag is on: next frame decides
                } else {
                    rp_after(ui.ctx(), std::time::Duration::from_millis(100)); // pane has no height yet (first frame, tiny window): no frame loop
                }
            }
        } else if !filtering {
            self.q_prev = None;
        }
        if q_changed && filtering {
            q_want = Some(0.0);
        }
        if scroll_by.is_some() {
            q_want = scroll_by;
        }
        q_want
    }

    /// The dragged queue row, drawn on top of the list.
    fn q_drag_row(&mut self, ui: &mut egui::Ui, j: usize, row: egui::Rect, now: f64, q_file: bool) {
        let s = self.queue[j].clone();
        let (off, scale) = self.q_drag.as_mut().map_or((0.0, 1.0), |d| (d.offset(j, now), d.scale(now)));
        let r = row.translate(egui::vec2(0.0, off));
        let tf = egui::emath::TSTransform::new(r.center().to_vec2() * (1.0 - scale), scale);
        let playing = self.cur == Some(j);
        ui.with_visual_transform(tf, |ui| {
            let pt = ui.painter();
            pt.add(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: egui::Color32::from_black_alpha(140) }.as_shape(r, 6.0));
            pt.rect_filled(r, 6.0, egui::Color32::from_rgb(44, 44, 44));
            let art = art_of(&self.art, &s, false);
            row_draw(ui, r, 24.0, 84.0, &shown_title(&s, q_file), &artist_of(&s), playing, false, art.as_ref());
            if playing {
                row_eq(ui, r, &self.eq);
            }
            icons::paint(ui.painter(), egui::pos2(r.left() + 12.0, r.center().y), 16.0, "grip", MUTED);
        });
    }

    /// Queue pointer work before the list: drag-to-reorder, select cleanup, right-drag select.
    /// Returns the scroll offset wanted by a drag near an edge.
    fn q_pointer(&mut self, ui: &egui::Ui, qn: usize, row_h: f32, now: f64, filtering: bool) -> Option<f32> {
        // drag-to-reorder (HTML qd): driven by the raw pointer, so it goes on when the grip row scrolls out of view
        let mut scroll_by = None;
        if self.q_drag.as_ref().is_some_and(|d| d.n != qn) {
            self.q_drag = None;
        }
        if let Some(d) = self.q_drag.as_mut() {
            let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
            if !d.settling() {
                if let Some(p) = pos {
                    d.pointer(p.y, self.q_view.top(), self.q_off);
                }
                let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if esc || !down {
                    if d.go {
                        d.release(!esc, now);
                    } else {
                        self.q_drag = None; // a press without movement
                    }
                }
            }
            if let Some(d) = self.q_drag.as_ref() {
                let dt = ui.input(|i| i.stable_dt).min(0.1);
                let v = d.autoscroll(self.q_view.top(), self.q_view.bottom(), dt);
                if v != 0.0 {
                    let max_off = (qn as f32 * row_h - self.q_view.height()).max(0.0);
                    scroll_by = Some((self.q_off + v).clamp(0.0, max_off));
                }
                rp(ui.ctx());
            }
        }
        // the glide is over: move the song now, before the list is drawn, so no frame shows the old order
        if let Some(m) = self.q_drag.as_ref().and_then(|d| d.finished(now)) {
            self.q_drag = None;
            if let Some((f, t)) = m {
                self.queue_move(f, t);
            }
        }
        // select mode: songs that left the queue are no longer ticked; an empty queue ends the mode
        if qn == 0 && self.q_sel_mode {
            self.q_sel_set(false);
        }
        if !self.q_sel.is_empty() {
            let present = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).count();
            if present != self.q_sel.len() {
                let have: std::collections::HashSet<&String> = self.queue.iter().map(|s| &s.path).collect();
                self.q_sel.retain(|p| have.contains(p));
            }
        }
        // right-button drag (HTML rc): selects the rows it passes over, the list scrolls near its edges; a plain right-click still opens the menu
        if filtering || self.q_drag.is_some() {
            self.q_rc = None;
        }
        if let Some(mut rc) = self.q_rc.take() {
            let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.button_down(egui::PointerButton::Secondary)));
            if let Some(p) = pos.filter(|_| down) {
                if !rc.go && ((p.y - rc.y0).abs() >= 5.0 || (p.x - rc.x0).abs() >= 5.0) {
                    rc.go = true;
                    self.q_sel_mode = true;
                    rc.base = self.q_sel.clone();
                    rc.mode = self.queue.get(rc.j0).is_some_and(|s| !self.q_sel.contains(&s.path));
                }
                if rc.go {
                    let j = (((p.y - self.q_view.top() + self.q_off) / row_h).floor().max(0.0) as usize).min(qn.saturating_sub(1));
                    if rc.j1 != Some(j) {
                        rc.j1 = Some(j);
                        self.q_sel = rc.base.clone();
                        for k in rc.j0.min(j)..=rc.j0.max(j) {
                            if let Some(sk) = self.queue.get(k) {
                                if rc.mode {
                                    self.q_sel.insert(sk.path.clone());
                                } else {
                                    self.q_sel.remove(&sk.path);
                                }
                            }
                        }
                        self.q_sel_last = Some(j);
                    }
                    let z = 48.0;
                    let (top, bot) = (self.q_view.top(), self.q_view.bottom());
                    let v = if p.y < top + z { -((top + z - p.y) / z * 16.0).ceil() } else if p.y > bot - z { ((p.y - (bot - z)) / z * 16.0).ceil() } else { 0.0 };
                    if v != 0.0 {
                        let max_off = (qn as f32 * row_h - self.q_view.height()).max(0.0);
                        scroll_by = Some((self.q_off + v).clamp(0.0, max_off));
                    }
                }
            }
            if down {
                self.q_rc = Some(rc);
                rp(ui.ctx());
            } else if rc.go {
                self.q_rc_until = now + 0.6; // the release must not open the context menu
            }
        }
        scroll_by
    }

    /// Menu of one queue row (right-click and the "..." button).
    fn q_row_menu(&self, ui: &mut egui::Ui, i: usize, s: &Arc<Song>, qn: usize, filtering: bool, a: &mut QActs) {
        menu_style(ui, 210.0);
        if self.q_sel_mode && self.q_sel.contains(&s.path) {
            // a ticked row: the menu is for all ticked songs (HTML qselm)
            let k = self.q_sel.len();
            mhead(ui, &format!("{} song{} selected", thousands(k), if k == 1 { "" } else { "s" }));
            if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                a.multi = Some(0);
                ui.close();
            }
            if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                let l: Vec<Arc<Song>> = self.queue.iter().filter(|x| self.q_sel.contains(&x.path)).cloned().collect();
                a.pl.push((l, menu_at(ui), true));
                ui.close();
            }
            msep(ui);
            if mitem(ui, Some(ph::MINUS), "Remove from queue", false).clicked() {
                a.multi = Some(1);
                ui.close();
            }
            return;
        }
        if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
            a.next = Some(i);
            ui.close();
        }
        if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
            a.pl.push((vec![s.clone()], menu_at(ui), false));
            ui.close();
        }
        let pk = format!("t:{}", s.path);
        if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
            a.tog.push((0, pk));
            ui.close();
        }
        let is_fav = self.favs.contains(&s.path);
        if mitem(ui, Some(if is_fav { ph::HEART_FILL } else { ph::HEART }), if is_fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
            a.tog.push((1, s.path.clone()));
            ui.close();
        }
        msep(ui);
        if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
            a.locs.push((3, s.path.clone()));
            ui.close();
        }
        if mitem(ui, Some(ph::QUEUE), "Show in Directory tab", false).clicked() {
            a.locs.push((1, s.path.clone()));
            ui.close();
        }
        if !filtering && (i > 0 || i + 1 < qn) {
            msep(ui);
        }
        if !filtering && i > 0 && mitem(ui, Some(ph::CARET_UP), "Move up", false).clicked() {
            a.mv = Some((i, i - 1));
            ui.close();
        }
        if !filtering && i + 1 < qn && mitem(ui, Some(ph::CARET_DOWN), "Move down", false).clicked() {
            a.mv = Some((i, i + 1));
            ui.close();
        }
        if !self.q_sel_mode && mitem(ui, Some(ph::CHECK), "Select", false).clicked() {
            a.selhere = Some(i);
            ui.close();
        }
        msep(ui);
        if mitem(ui, Some(ph::MINUS), "Remove from queue", false).clicked() {
            a.remove = Some(i);
            ui.close();
        }
        msep(ui);
        if mitem(ui, Some(ph::LRCDL), "Find lyrics online\u{2026}", false).clicked() {
            a.ly.push(s.clone());
            ui.close();
        }
        if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
            a.det = Some(s.path.clone());
            ui.close();
        }
    }

    /// Run what was picked in the queue panel this frame.
    fn q_apply(&mut self, ctx: &egui::Context, a: QActs, kb_q: Option<usize>, hov_q: Option<Arc<Song>>) {
        let QActs { play: q_play, cover_tog: q_cover_tog, remove: q_remove, mv: q_move, next: q_next, det: q_det, ly: q_ly, locs: q_locs, tog: q_tog, toggle: q_toggle, selhere: q_selhere, multi: q_multi, pl: pl_q, mut rm_set, clear } = a;
        for (k, v) in q_tog {
            if k == 0 {
                self.toggle_pin(&v);
            } else {
                self.toggle_fav(&v);
            }
        }
        for l in q_ly {
            self.ly_menu_songs(ctx, vec![l]);
        }
        if let Some(p) = q_det {
            self.details_open(&p);
        }
        for (k, p) in q_locs {
            self.loc_action(ctx, k, &p);
        }
        if let Some((j, range)) = q_toggle {
            self.q_toggle(j, range);
        }
        if let Some(i) = q_selhere {
            self.q_sel_mode = true;
            if let Some(sk) = self.queue.get(i) {
                self.q_sel.insert(sk.path.clone());
            }
            self.q_sel_last = Some(i);
        }
        if let Some(s) = hov_q {
            self.hov_cand = Some(HovTarget::Song(s));
        } else if self.hov_cand.is_none() {
            if let Some(s) = kb_q.and_then(|r| self.q_song_at(r)).and_then(|i| self.queue.get(i).cloned()) {
                self.hov_cand = Some(HovTarget::Song(s));
            }
        }
        match q_multi {
            Some(0) => {
                let list: Vec<Arc<Song>> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).cloned().collect();
                self.queue_play_next_many(list);
            }
            Some(1) => rm_set = Some(self.q_sel.clone()),
            _ => {}
        }
        if let Some(set) = rm_set.take() {
            self.queue_remove_set(&set);
        }
        for (l, at, qs) in pl_q {
            self.pl_open(l, at, qs);
        }
        if let Some((f, t)) = q_move {
            self.queue_move(f, t);
        }
        if let Some(i) = q_next {
            if let Some(s) = self.queue.get(i).cloned() {
                self.queue_play_next(s);
            }
        }
        if let Some(i) = q_remove {
            self.queue_remove(i);
        } else if let Some(i) = q_play {
            self.play_index(i);
        }
        if q_cover_tog {
            self.toggle_play();
        }
        if clear {
            self.queue_clear();
        }
    }
}
