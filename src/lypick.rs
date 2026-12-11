// Lyrics picker (HTML #lyp: lyPicker / lypRender / lypShow / lypSave). Included in app.rs.
// Search = `lysearch.rs` on a thread; the dialog only draws and collects actions. Spec: spec.md "Lyrics".

include!("lypfns.rs");

impl App {
    /// Find lyrics: for the song that is loaded. Asks for consent on the first use (HTML lyConsent).
    fn lyp_open(&mut self) {
        let Some(s) = self.cur.and_then(|i| self.queue.get(i)).cloned() else { return };
        self.lyp_open_song(s);
    }

    /// Find lyrics for any song (menu "Find lyrics online...").
    fn lyp_open_song(&mut self, s: Arc<Song>) {
        if self.ly_job.is_some() {
            self.say("A bulk lyrics lookup is running. Stop it first with the + menu.");
            return;
        }
        self.ly_write_wait(); // the worker below reads the song's lyrics: a write still pending must end first
        let stem = std::path::Path::new(&s.path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let title = if s.title.is_empty() { stem } else { s.title.clone() };
        let q = crate::lysearch::query_of(&title, &s.artist);
        // R152: the song's own lyrics are read on a worker, never on the UI thread at Save
        let synced = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let has_tl = Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let (a, pth) = (synced.clone(), s.path.clone());
            let dbv = self.ly_db_copy(&s.path); // a newer `.lrc` file beats the database copy
            let (t, tdb) = (has_tl.clone(), db::get_setting(&self.db, &format!("tlrc:{}", s.path)));
            let gdb = db::get_setting(&self.db, &format!("glrc:{}", s.path));
            std::thread::spawn(move || {
                t.store(!crate::lyrics::read_tl(&pth, tdb).is_empty() || !crate::lyrics::read_gl(&pth, gdb).is_empty(), std::sync::atomic::Ordering::Relaxed);
                let has = !crate::lyrics::parse(&crate::lyrics::read_text(&pth, dbv)).synced.is_empty();
                a.store(if has { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
            });
        }
        let mut p = LyPick {
            path: s.path.clone(),
            title,
            artist: s.artist.clone(),
            album: s.album.clone(),
            dur: s.dur.round().max(0.0) as u32,
            q: crate::lysearch::default_text(&q),
            body: LyBody::Searching,
            cands: vec![],
            sel: 0,
            note: String::new(),
            rx: None,
            again: None,
            preview: Default::default(),
            act: None,
            fade: vec![],
            glide: None,
            req: Some(0.0),
            user_t: -10.0,
            off: 0.0,
            to_sel: false,
            modal: None,
            synced,
            has_tl,
            has_file: self.ly_has(&s),
        };
        if db::get_setting(&self.db, "lrcOk").as_deref() == Some("1") {
            lyp_start(&mut p, "");
        } else {
            p.modal = Some(LyModal::Consent);
        }
        self.ly.set_open = false;
        self.lyp = Some(p);
    }

    /// HTML lypSave + lySave: <song>.lrc next to the song (replaced); app database only when the folder is read-only.
    /// Returns true when the dialog is done.
    fn lyp_save(&mut self, p: &mut LyPick, confirmed: bool) -> bool {
        let Some(c) = p.cands.get(p.sel) else { return false };
        let syn = c.synced.trim().to_string();
        let text = if syn.is_empty() { c.plain.trim().to_string() } else { syn.clone() };
        if text.is_empty() {
            return false;
        }
        let cur = self.ly.path.as_deref() == Some(p.path.as_str());
        // the song may not be the loaded one: look at its own lyrics (database copy, else the .lrc file) before plain text replaces them
        let has_synced = syn.is_empty()
            && !confirmed
            && if cur {
                !self.ly.doc.synced.is_empty()
            } else {
                // not known yet counts as has: the modal asks once more instead of replacing synced lyrics
                p.synced.load(std::sync::atomic::Ordering::Relaxed) != 1
            };
        if has_synced {
            p.modal = Some(LyModal::Plain);
            return false;
        }
        let kind = if syn.is_empty() { "Lyrics (not synced)" } else { "Synced lyrics" };
        // the old translation belongs to the old lyrics (its lines would not match): removed before `ly_store` refreshes the pane
        self.ly_store_tl(&p.path, "");
        self.ly_store_gl(&p.path, "");
        self.ly_store(&p.path, &text, kind);
        true
    }

    fn lyp_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.lyp.take() else { return };
        let now = ctx.input(|i| i.time);
        lyp_poll(ctx, &mut p);
        let same = self.ly_song() == Some(p.path.as_str());
        let (pos, playing) = self.engine.as_ref().map_or((0.0, false), |e| (e.position(), e.is_playing()));
        let has = if self.ly.path.as_deref() == Some(p.path.as_str()) { !self.ly.doc.is_empty() } else { p.has_file };
        let act_line = if same && !p.preview.synced.is_empty() { p.preview.current(pos) } else { None };
        if same && playing {
            rp_after(ctx, Duration::from_millis(100));
        }

        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(940.0).max(100.0);
        let bh = (screen.height() - 32.0).min(660.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let narrow = screen.width() <= 640.0;
        let mut act: Option<LyAct> = None;
        let to_sel = std::mem::take(&mut p.to_sel);
        // what the dialog needs of the picked candidate, four small values: not a clone of its whole lyrics text every frame
        let sel_cand = p.cands.get(p.sel).map(|c| LySel { kind: c.kind(), has_text: !c.synced.trim().is_empty() || !c.plain.trim().is_empty(), instr: c.instr });
        let list = matches!(p.body, LyBody::List);
        let can_save = list && sel_cand.is_some_and(|c| c.has_text);

        egui::Area::new(egui::Id::new("lyp")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

            lyp_head(&mut b, bx, &mut p, &mut act);

            // body
            let body_top = bx.top() + 96.0;
            let foot_top = bx.bottom() - 55.0;
            let line = egui::Stroke::new(1.0, LYP_LINE);
            b.painter().hline(bx.x_range(), body_top + 0.5, line);
            b.painter().hline(bx.x_range(), foot_top + 0.5, line);
            let body = egui::Rect::from_min_max(egui::pos2(bx.left(), body_top + 1.0), egui::pos2(bx.right(), foot_top));
            let (lrect, rrect) = if narrow {
                let lh = (body.height() * 0.36).max(120.0).min((body.height() - 60.0).max(60.0));
                (egui::Rect::from_min_size(body.min, egui::vec2(body.width(), lh)), egui::Rect::from_min_max(egui::pos2(body.left(), body.top() + lh), body.max))
            } else {
                let lw = (body.width() * 0.4).max(240.0).min(body.width());
                (egui::Rect::from_min_size(body.min, egui::vec2(lw, body.height())), egui::Rect::from_min_max(egui::pos2(body.left() + lw, body.top()), body.max))
            };
            if narrow {
                b.painter().hline(lrect.x_range(), lrect.bottom() - 0.5, line);
            } else {
                b.painter().vline(lrect.right() - 0.5, lrect.y_range(), line);
            }

            if let Some(i) = lyp_matches(&mut b, lrect, narrow, &p, to_sel) {
                act = Some(LyAct::Pick(i));
            }
            let pv = lyp_info(&mut b, rrect, &p, sel_cand, list, same, playing, &mut act);
            self.lyp_lines(&mut b, pv, &mut p, sel_cand, list, same, act_line, now);
            lyp_foot(&mut b, bx, foot_top, &p, sel_cand, list, has, can_save, &mut act);
        });

        // confirm boxes (the HTML uses the browser's confirm())
        if let Some(m) = &p.modal {
            lyp_confirm(ctx, screen, m, &mut act);
        }

        // keys, click on the backdrop
        if act.is_none() {
            act = lyp_keys(ctx, &p, bx, list);
        }
        if self.lyp_apply(&mut p, act) {
            self.lyp = Some(p);
        }
    }

    /// Preview lines of the picked match: layout, auto scroll, highlight, click to seek.
    #[allow(clippy::too_many_arguments)]
    fn lyp_lines(&mut self, b: &mut egui::Ui, pv: egui::Rect, p: &mut LyPick, sel_cand: Option<LySel>, list: bool, same: bool, act_line: Option<usize>, now: f64) {
        let synced = !p.preview.synced.is_empty();
        let pwrap = (pv.width() - 32.0 - 8.0).max(40.0);
        let n = p.preview.len();
        // lay the lines out: (time galley, text galley, top, height)
        let mut rows = vec![];
        let mut y = 8.0;
        for i in 0..n {
            let (time, text) = if synced {
                let l = &p.preview.synced[i];
                (Some(fmt_time(l.0)), if l.1.is_empty() { "\u{266a}".to_string() } else { l.1.clone() })
            } else {
                (None, p.preview.plain[i].clone())
            };
            let tg = time.map(|t| b.painter().layout_no_wrap(t, egui::FontId::monospace(11.52), MUTED));
            let lead = tg.as_ref().map_or(0.0, |g| g.size().x + 10.0);
            let mut j = egui::text::LayoutJob::default();
            j.wrap.max_width = pwrap;
            j.append(&text, lead, egui::TextFormat { font_id: egui::FontId::proportional(16.0), color: egui::Color32::WHITE, line_height: Some(21.6), ..Default::default() });
            let g = b.painter().layout_job(j);
            let h = g.size().y + 2.0 * 4.48;
            rows.push((tg, g, y, h));
            y += h;
        }
        let msg = if list && n == 0 { sel_cand.map(|c| if c.instr { "lrclib.net lists this as an instrumental." } else { "This entry has no lyrics." }) } else { None };
        let content_h = y + 40.0;
        let max_off = (content_h - pv.height()).max(0.0);
        let (scr, press, pp) = b.ctx().input(|i| (i.smooth_scroll_delta.y != 0.0, i.pointer.any_pressed(), i.pointer.hover_pos()));
        if pp.is_some_and(|q| pv.contains(q)) && (scr || press) {
            p.user_t = now;
            p.glide = None;
        }
        if act_line != p.act {
            p.act = act_line;
            if let Some(r) = act_line.and_then(|i| rows.get(i)) {
                if now - p.user_t > 3.0 {
                    p.glide = Some((p.off, (r.2 + r.3 / 2.0 - pv.height() / 2.0).clamp(0.0, max_off), now));
                }
            }
        }
        let mut req = p.req.take();
        if let Some((from, to, t0)) = p.glide {
            let x = ((now - t0) / LY_GLIDE_S).clamp(0.0, 1.0) as f32;
            req = req.or(Some(from + (to - from) * crate::fx::bez(LY_GLIDE, x)));
            if x >= 1.0 {
                p.glide = None;
            } else {
                rp(b.ctx());
            }
        }
        let mut pui = b.new_child(egui::UiBuilder::new().max_rect(pv));
        pui.set_clip_rect(pv);
        pui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let mut sa = egui::ScrollArea::vertical().id_salt("lyp_prev").auto_shrink(false);
        if let Some(v) = req {
            sa = sa.vertical_scroll_offset(v);
        }
        let mut seek: Option<f64> = None;
        let mut moving = false;
        let out = sa.show_viewport(&mut pui, |ui, viewport| {
            let (content, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), content_h), egui::Sense::hover());
            if let Some(m) = msg {
                let mut j = egui::text::LayoutJob::default();
                j.wrap.max_width = pwrap;
                j.append(m, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(16.0), color: egui::Color32::WHITE, line_height: Some(21.6), ..Default::default() });
                let g = ui.painter().layout_job(j);
                ui.painter().galley(content.min + egui::vec2(16.0, 8.0 + 18.0), g, egui::Color32::WHITE);
            }
            for (i, (tg, g, top, h)) in rows.iter().enumerate() {
                let seen = *top + *h >= viewport.min.y - 4.0 && *top <= viewport.max.y + 4.0;
                let r = egui::Rect::from_min_size(egui::pos2(content.left() + 16.0, content.top() + top), egui::vec2(pwrap, *h));
                let mut hov = false;
                if seen && synced && same {
                    let resp = ui.interact(r, ui.make_persistent_id(("lypl", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    hov = resp.hovered();
                    if resp.clicked() {
                        seek = Some(p.preview.synced[i].0);
                    }
                }
                let on = act_line == Some(i);
                let (to_o, to_c) = if !synced { (0.85, 0.0) } else if on { (1.0, 1.0) } else if hov { (0.8, 0.0) } else { (0.45, 0.0) };
                let Some(f) = p.fade.get_mut(i) else { continue };
                let (o, m1) = f[0].to(to_o, now, 0.15, LY_EASE, false);
                let (c, m2) = f[1].to(to_c, now, 0.15, LY_EASE, false);
                if seen {
                    moving |= m1 || m2;
                    let col = egui::Color32::WHITE.lerp_to_gamma(ACCENT, c).gamma_multiply(o);
                    let at = egui::pos2(r.left(), r.top() + 4.48);
                    if let Some(tg) = tg {
                        ui.painter().galley_with_override_text_color(egui::pos2(at.x, at.y + (21.6 - tg.size().y) / 2.0), tg.clone(), MUTED.gamma_multiply(o));
                    }
                    ui.painter().galley_with_override_text_color(at, g.clone(), col);
                }
            }
        });
        if moving {
            rp(b.ctx());
        }
        p.off = out.state.offset().y;
        if let (Some(t), Some(e)) = (seek, &self.engine) {
            e.seek(t);
            self.seek_to = Some((t, Instant::now()));
            p.user_t = -10.0;
        }
    }

    /// Applies what the dialog collected. False = the dialog closes.
    fn lyp_apply(&mut self, p: &mut LyPick, act: Option<LyAct>) -> bool {
        match act {
            None => {}
            Some(LyAct::Close) => return false,
            Some(LyAct::Search(v)) => lyp_start(p, &v),
            Some(LyAct::Pick(i)) => {
                p.sel = i;
                p.to_sel = true;
                lyp_preview(p);
            }
            Some(LyAct::Toggle) => self.toggle_play(),
            Some(LyAct::Save) => {
                if self.lyp_save(p, false) {
                    return false;
                }
            }
            Some(LyAct::ModalOk) => match p.modal.take() {
                Some(LyModal::Consent) => {
                    self.put("lrcOk", "1");
                    lyp_start(p, "");
                }
                Some(LyModal::Plain) => {
                    if self.lyp_save(p, true) {
                        return false;
                    }
                }
                None => {}
            },
            Some(LyAct::ModalNo) => match p.modal.take() {
                Some(LyModal::Consent) => return false,
                _ => {}
            },
        }
        true
    }
}

/// Takes the search result when it is there and starts a search that was waiting.
fn lyp_poll(ctx: &egui::Context, p: &mut LyPick) {
    // search result
    if let Some(rx) = &p.rx {
        match rx.try_recv() {
            Ok(res) => {
                p.rx = None;
                match res {
                    Ok(f) => {
                        p.note = f.note;
                        p.cands = f.cands;
                        if p.cands.is_empty() {
                            p.body = LyBody::Msg("Nothing found. Change the search above (try just the title) and press Search.".into());
                        } else {
                            p.body = LyBody::List;
                            p.sel = p.cands.iter().position(|c| matches!(c.kind(), "Synced" | "Plain")).unwrap_or(0);
                            p.to_sel = true;
                        }
                        lyp_preview(p);
                    }
                    Err(e) => p.body = LyBody::Msg(e),
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => rp_after(ctx, Duration::from_millis(100)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                p.rx = None;
                p.body = LyBody::Msg("The search stopped unexpectedly".into());
            }
        }
    }
    if p.rx.is_none() {
        if let Some(f) = p.again.take() {
            lyp_start(p, &f);
        }
    }
}

/// Head: title, close, search row.
fn lyp_head(b: &mut egui::Ui, bx: egui::Rect, p: &mut LyPick, act: &mut Option<LyAct>) {
    let bw = bx.width();
    // head: title + close
    let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
    let cresp = b.interact(cr, egui::Id::new("lyp_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if cresp.hovered() {
        b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
    }
    icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
    if cresp.clicked() {
        *act = Some(LyAct::Close);
    }
    let mut title = format!("Lyrics for \u{201c}{}\u{201d}", p.title);
    if !p.artist.is_empty() {
        title.push_str(&format!(" \u{b7} {}", p.artist));
    }
    let mut tj = egui::text::LayoutJob::default();
    tj.wrap.max_width = bw - 18.0 - 8.0 - 32.0 - 8.0;
    tj.wrap.max_rows = 1;
    tj.wrap.break_anywhere = true;
    tj.wrap.overflow_character = Some('\u{2026}');
    tj.append(&title, 0.0, egui::TextFormat { font_id: bold(16.8), color: egui::Color32::WHITE, ..Default::default() });
    let tg = b.painter().layout_job(tj);
    b.painter().galley(egui::pos2(bx.left() + 18.0, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);

    // search row
    let sy = bx.top() + 48.0 + 6.0;
    let sw = lyp_tw(&b, "Search", 12.8) + 30.0;
    let fr = egui::Rect::from_min_max(egui::pos2(bx.left() + 18.0, sy), egui::pos2(bx.right() - 18.0 - sw - 8.0, sy + 32.0));
    let fid = egui::Id::new("lyp_q");
    let focused = b.ctx().memory(|m| m.has_focus(fid));
    b.painter().rect_filled(fr, 4.0, LYP_LINE);
    if focused {
        b.painter().rect_stroke(fr, 4.0, egui::Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    }
    let inner = egui::Rect::from_min_max(egui::pos2(fr.left() + 12.0, fr.top()), egui::pos2(fr.right() - 12.0, fr.bottom()));
    let mut tc = b.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let te = egui::TextEdit::singleline(&mut p.q)
        .id(fid)
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new("Artist and title").color(MUTED))
        .desired_width(f32::INFINITY)
        .font(egui::FontId::proportional(13.6))
        .text_color(egui::Color32::WHITE)
        .show(&mut tc);
    let enter = te.response.lost_focus() && b.ctx().input(|i| i.key_pressed(egui::Key::Enter));
    let sr = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - sw, sy), egui::vec2(sw, 32.0));
    let go = lyp_pill(b, "lyp_go", sr, "Search", false, 12.8, true).clicked();
    if (enter || go) && !p.q.trim().is_empty() {
        *act = Some(LyAct::Search(p.q.trim().to_string()));
    }
}

/// Left side: the matches. Returns the clicked one.
fn lyp_matches(b: &mut egui::Ui, lrect: egui::Rect, narrow: bool, p: &LyPick, to_sel: bool) -> Option<usize> {
    // left: matches
    let lin = egui::Rect::from_min_max(lrect.min + egui::vec2(6.0, 6.0), lrect.max - egui::vec2(if narrow { 6.0 } else { 7.0 }, if narrow { 7.0 } else { 6.0 }));
    let mut lui = b.new_child(egui::UiBuilder::new().max_rect(lin));
    lui.set_clip_rect(lin);
    lui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let mut pick: Option<usize> = None;
    egui::ScrollArea::vertical().id_salt("lyp_list").auto_shrink(false).show(&mut lui, |ui| {
        ui.set_width(lin.width() - 6.0);
        match &p.body {
            LyBody::List => {
                for (i, c) in p.cands.iter().enumerate() {
                    if lyp_item(ui, c, i == p.sel, p.dur, to_sel).clicked() {
                        pick = Some(i);
                    }
                }
            }
            other => {
                let s = match other {
                    LyBody::Msg(s) => s.as_str(),
                    _ => "Searching lrclib.net\u{2026}",
                };
                let mut j = egui::text::LayoutJob::default();
                j.wrap.max_width = ui.available_width() - 20.0;
                j.append(s, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(14.4), color: MUTED, line_height: Some(21.6), ..Default::default() });
                let g = ui.painter().layout_job(j);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), g.size().y + 36.0), egui::Sense::hover());
                ui.painter().galley(r.min + egui::vec2(10.0, 18.0), g, MUTED);
            }
        }
    });
    pick
}

/// Right side, top: info line and play button. Returns the rect left for the preview lines.
#[allow(clippy::too_many_arguments)]
fn lyp_info(b: &mut egui::Ui, rrect: egui::Rect, p: &LyPick, sel_cand: Option<LySel>, list: bool, same: bool, playing: bool, act: &mut Option<LyAct>) -> egui::Rect {
    // right: info line + preview
    let info = match (sel_cand, list) {
        (Some(c), true) => {
            let ty = c.kind;
            let n = p.preview.synced.len();
            let mut t = ty.to_string();
            if n > 0 {
                t.push_str(&format!(" \u{b7} {n} lines"));
            }
            t.push_str(" \u{b7} ");
            t.push_str(if n > 0 {
                if !same {
                    "play this song to check the timing against the audio"
                } else if !playing {
                    "press play and check that the highlighted line matches what is sung; click a line to jump there"
                } else {
                    "check that the highlighted line matches what is sung; click a line to jump there"
                }
            } else if ty == "Plain" {
                "plain text, no timing: it can be read, but will not follow the song"
            } else {
                "nothing to save"
            });
            t
        }
        _ => String::new(),
    };
    let show_play = list && same && !p.preview.synced.is_empty();
    let pw = if show_play { lyp_tw(&b, if playing { "Pause" } else { "Play" }, 12.8) + 26.0 } else { 0.0 };
    let mut ij = egui::text::LayoutJob::default();
    ij.wrap.max_width = (rrect.width() - 32.0 - if show_play { pw + 10.0 } else { 0.0 }).max(40.0);
    ij.append(&info, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.48), color: MUTED, ..Default::default() });
    let ig = b.painter().layout_job(ij);
    let ih = ig.size().y.max(if show_play { 26.0 } else { 0.0 });
    b.painter().galley(egui::pos2(rrect.left() + 16.0, rrect.top() + 10.0 + (ih - ig.size().y) / 2.0), ig, MUTED);
    if show_play {
        let r = egui::Rect::from_min_size(egui::pos2(rrect.right() - 16.0 - pw, rrect.top() + 10.0 + (ih - 26.0) / 2.0), egui::vec2(pw, 26.0));
        if lyp_pill(b, "lyp_play", r, if playing { "Pause" } else { "Play" }, false, 12.8, true).clicked() {
            *act = Some(LyAct::Toggle);
        }
    }
    egui::Rect::from_min_max(egui::pos2(rrect.left(), rrect.top() + 10.0 + ih + 6.0), rrect.max)
}

/// Footer: note, Cancel, Save / Replace.
#[allow(clippy::too_many_arguments)]
fn lyp_foot(b: &mut egui::Ui, bx: egui::Rect, foot_top: f32, p: &LyPick, sel_cand: Option<LySel>, list: bool, has: bool, can_save: bool, act: &mut Option<LyAct>) {
    // footer: note, Cancel, Save / Replace
    let mut parts: Vec<String> = vec![];
    if let Some(c) = sel_cand {
        if list && has && c.has_text {
            let tl = if p.has_tl.load(std::sync::atomic::Ordering::Relaxed) { " and removes their translation or word list" } else { "" };
            parts.push(format!("This song already has lyrics; saving replaces them{tl}."));
        }
    }
    if !p.note.is_empty() {
        parts.push(p.note.clone());
    }
    let label = if has { "Replace lyrics" } else { "Save lyrics" };
    let svw = lyp_tw(&b, label, 13.6) + 42.0;
    let fy = foot_top + 1.0;
    let fh = bx.bottom() - fy;
    let svr = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - svw, fy + (fh - 34.0) / 2.0), egui::vec2(svw, 34.0));
    let cw = lyp_tw(&b, "Cancel", 12.8) + 30.0;
    let ccr = egui::Rect::from_min_size(egui::pos2(svr.left() - 8.0 - cw, fy + (fh - 30.0) / 2.0), egui::vec2(cw, 30.0));
    let mut nj = egui::text::LayoutJob::default();
    nj.wrap.max_width = (ccr.left() - 8.0 - (bx.left() + 18.0)).max(40.0);
    nj.append(&parts.join(" \u{b7} "), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.48), color: MUTED, ..Default::default() });
    let ng = b.painter().layout_job(nj);
    b.painter().galley(egui::pos2(bx.left() + 18.0, fy + (fh - ng.size().y) / 2.0), ng, MUTED);
    if lyp_pill(b, "lyp_cancel", ccr, "Cancel", false, 12.8, true).clicked() {
        *act = Some(LyAct::Close);
    }
    if lyp_pill(b, "lyp_save", svr, label, true, 13.6, can_save && p.modal.is_none()).clicked() {
        *act = Some(LyAct::Save);
    }
}

/// Confirm box over the dialog.
fn lyp_confirm(ctx: &egui::Context, screen: egui::Rect, m: &LyModal, act: &mut Option<LyAct>) {
    let text = match m {
        LyModal::Consent => "Look up lyrics online?\n\nOnly the artist, title, album and length of the song are sent to lrclib.net, Musixmatch and NetEase. Found lyrics are saved as .lrc files next to the songs (or in the app database when the folder is read-only).",
        LyModal::Plain => "This song has synced lyrics now, and the ones you picked are plain text without timing. Replace them anyway?",
    };
    egui::Area::new(egui::Id::new("lyp_modal")).order(egui::Order::Tooltip).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
        ui.allocate_rect(screen, egui::Sense::click_and_drag());
        ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(90));
        let w = 400.0f32.min(screen.width() - 32.0);
        let mut j = egui::text::LayoutJob::default();
        j.wrap.max_width = w - 40.0;
        j.append(text, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(14.4), color: egui::Color32::WHITE, line_height: Some(21.0), ..Default::default() });
        let g = ui.painter().layout_job(j);
        let h = 20.0 + g.size().y + 18.0 + 34.0 + 20.0;
        let r = egui::Rect::from_center_size(screen.center(), egui::vec2(w, h));
        ui.painter().add(egui::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) }.as_shape(r, 8.0));
        ui.painter().rect_filled(r, 8.0, LYP_ASIDE_BG);
        ui.painter().galley(r.min + egui::vec2(20.0, 20.0), g.clone(), egui::Color32::WHITE);
        let by = r.bottom() - 20.0 - 34.0;
        let okw = lyp_tw(ui, "OK", 13.6) + 42.0;
        let ok = egui::Rect::from_min_size(egui::pos2(r.right() - 20.0 - okw, by), egui::vec2(okw, 34.0));
        let cw = lyp_tw(ui, "Cancel", 13.6) + 42.0;
        let no = egui::Rect::from_min_size(egui::pos2(ok.left() - 8.0 - cw, by), egui::vec2(cw, 34.0));
        if lyp_pill(ui, "lyp_mok", ok, "OK", true, 13.6, true).clicked() {
            *act = Some(LyAct::ModalOk);
        }
        if lyp_pill(ui, "lyp_mno", no, "Cancel", false, 13.6, true).clicked() {
            *act = Some(LyAct::ModalNo);
        }
    });
}

/// Keys and a click on the backdrop.
fn lyp_keys(ctx: &egui::Context, p: &LyPick, bx: egui::Rect, list: bool) -> Option<LyAct> {
    let esc = esc_key(ctx, "lyp"); // not while CJK typing is composing (R266)
    let (enter, up, down, pressed, pp) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.pointer.any_pressed(), i.pointer.interact_pos()));
    if p.modal.is_some() {
        if esc {
            return Some(LyAct::ModalNo);
        } else if enter {
            return Some(LyAct::ModalOk);
        }
    } else if esc {
        return Some(LyAct::Close);
    } else if pressed && pp.is_some_and(|q| !bx.contains(q)) {
        return Some(LyAct::Close);
    } else if list && !ctx.egui_wants_keyboard_input() {
        if down && p.sel + 1 < p.cands.len() {
            return Some(LyAct::Pick(p.sel + 1));
        } else if up && p.sel > 0 {
            return Some(LyAct::Pick(p.sel - 1));
        }
    }
    None
}

const LYP_ASIDE_BG: egui::Color32 = egui::Color32::from_rgb(40, 40, 40);
