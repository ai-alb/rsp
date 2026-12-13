// The right pane's lyrics (HTML #lyr), the Queue / Lyrics pills (#pact, #ptabs) and the "Aa" panel (#lset). Included in app.rs.

const LY_EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0]; // CSS `ease`
const LY_GLIDE: [f32; 4] = [0.42, 0.0, 0.58, 1.0]; // smooth scroll to the current line (the browser's own motion)
const LY_GLIDE_S: f64 = 0.35;
const LY_ASIDE: egui::Color32 = egui::Color32::from_rgb(40, 40, 40); // #lset

/// A .pill: grows to 1.03 on hover, .97 while pressed (.12 s). Icon and / or text, centred.
#[allow(clippy::too_many_arguments)]
fn ly_pill(ui: &mut egui::Ui, id: &str, rect: egui::Rect, icon: Option<&str>, text: Option<&str>, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.make_persistent_id(id), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let target = if resp.is_pointer_button_down_on() { 0.97 } else if resp.hovered() { 1.03 } else { 1.0 };
    let k = ui.ctx().animate_value_with_time(resp.id.with("s"), target, 0.12);
    let r = egui::Rect::from_center_size(rect.center(), rect.size() * k);
    let p = ui.painter();
    p.rect_filled(r, r.height() / 2.0, fill);
    match (icon, text) {
        (Some(i), _) => icons::paint(p, r.center(), 16.0 * k, i, ink),
        (None, Some(t)) => {
            p.text(r.center() + egui::vec2(0.0, PILL_NUDGE), egui::Align2::CENTER_CENTER, t, semibold(12.8), ink);
        }
        _ => {}
    }
    resp.tip(tip)
}

fn ly_word_w(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), semibold(12.8), egui::Color32::WHITE).size().x.ceil() + 30.0
}

/// Label (value at the right) over a 4 px range: white fill, accent while hovered, thumb only then.
fn ly_slider(ui: &mut egui::Ui, w: f32, label: &str, shown: &str, v: &mut i32, lo: i32, hi: i32, st: i32, ac: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::hover());
    ui.painter().text(rect.left_top() + egui::vec2(0.0, 8.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.6), MUTED);
    ui.painter().text(rect.right_top() + egui::vec2(0.0, 8.0), egui::Align2::RIGHT_CENTER, shown, egui::FontId::proportional(13.6), MUTED);
    let track = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - 4.0), egui::vec2(w, 4.0));
    let hit = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 10.0), rect.right_bottom() + egui::vec2(0.0, 5.0));
    let resp = ui.interact(hit, ui.make_persistent_id(("lys", label)), egui::Sense::click_and_drag());
    if resp.dragged() || resp.is_pointer_button_down_on() {
        if let Some(p) = resp.interact_pointer_pos() {
            let f = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            *v = (((f * (hi - lo) as f32) / st as f32).round() as i32 * st + lo).clamp(lo, hi);
        }
    }
    let hot = resp.hovered() || resp.dragged();
    let x = track.left() + track.width() * (*v - lo) as f32 / (hi - lo) as f32;
    let p = ui.painter();
    p.rect_filled(track, 2.0, egui::Color32::from_gray(77));
    p.rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(x, track.max.y)), 2.0, if hot { ac } else { egui::Color32::WHITE });
    if hot {
        p.circle_filled(egui::pos2(x, track.center().y), 6.0, egui::Color32::WHITE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// The .lrc read in flight (song path, receiver): the file lives on the music drive, which may be busy with the song itself.
static LY_RX: std::sync::Mutex<Option<(String, Receiver<(String, String, String)>)>> = std::sync::Mutex::new(None);

/// Context for the wake of the `.lrc` read worker (R280). Set by `ly_poll`, which runs every frame before `ly_sync` starts a read.
static LY_CTX: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

impl App {
    fn ly_song(&self) -> Option<&str> {
        self.cur.and_then(|i| self.queue.get(i)).map(|s| s.path.as_str())
    }

    /// Once per frame, before the panes: load the .lrc of a new song and decide what the right pane shows.
    fn ly_sync(&mut self) {
        let path = self.ly_song();
        if path != self.ly.path.as_deref() {
            self.ly.path = path.map(str::to_string);
            if self.cur.and_then(|i| self.queue.get(i)).is_some_and(|s| crate::noto::needed([s.title.as_str(), s.artist.as_str(), s.album.as_str()])) {
                self.noto_ask(); // the song's own tags are in an Indian script
            }
            self.ly.over = None; // a choice made in auto-hide mode is for one song
            self.ly.doc = Default::default();
            self.ly_fade_reset();
            self.ly_reload();
            self.ly.off = 0.0;
            self.ly.req = Some(0.0);
            self.ly.center = true;
            self.ly.user_t = -10.0;
        }
        let want = match self.ly.over {
            Some(o) => o,
            // R281: while the .lrc read of a new song is in flight `doc` is empty: keep the pane as it is until the answer is applied
            None if self.ly.style.auto_hide => {
                if LY_RX.lock().unwrap().is_some() {
                    self.ly.shown
                } else {
                    self.ly.path.is_some() && !self.ly.doc.is_empty()
                }
            }
            None => self.ly.pane_lyrics,
        };
        if want != self.ly.shown {
            self.ly.shown = want;
            if want {
                self.ly.center = true;
                self.q_drag = None;
                self.q_rc = None;
            } else {
                self.q_center = true; // back to the playing song
                self.ly.set_open = false;
            }
        }
        if self.ly.shown {
            self.q_view = egui::Rect::NOTHING; // the queue list is not there (J / K, wheel)
        }
    }

    /// The lyrics kept in the app database for `path`. `None` when there are none, or when the `.lrc` file was changed after the
    /// copy was saved (the folder is writable again and the file was replaced by hand): the copy is dropped then.
    fn ly_db_copy(&mut self, path: &str) -> Option<String> {
        let t = db::get_setting(&self.db, &format!("lrc:{path}")).filter(|t| !t.is_empty())?;
        let saved = db::get_setting(&self.db, &format!("lrct:{path}")).and_then(|v| v.trim().parse::<u64>().ok());
        let file_secs = std::fs::metadata(std::path::Path::new(path).with_extension("lrc")).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        if let (Some(saved), Some(file)) = (saved, file_secs) {
            if file > saved {
                self.put(&format!("lrc:{path}"), "");
                self.put(&format!("lrct:{path}"), "");
                return None;
            }
        }
        Some(t)
    }

    /// (Re)reads the .lrc file (new song, or after a scan).
    /// The file is read on a worker thread (`ly_poll` picks the result up), so the UI never waits for the drive.
    fn ly_reload(&mut self) {
        *LY_RX.lock().unwrap() = None;
        // lyrics kept in the app database (the song's folder was read-only) win over the file, unless the file is newer
        if let Some(t) = self.ly.path.clone().and_then(|p| self.ly_db_copy(&p)) {
            let mut d = crate::lyrics::parse(&t);
            if let Some(tl) = self.ly.path.as_deref().and_then(|p| db::get_setting(&self.db, &format!("tlrc:{p}"))).filter(|t| !t.is_empty()) {
                crate::lyrics::attach(&mut d, &tl);
            }
            if let Some(gl) = self.ly.path.as_deref().and_then(|p| db::get_setting(&self.db, &format!("glrc:{p}"))).filter(|t| !t.is_empty()) {
                crate::lyrics::attach_gl(&mut d, &gl);
            }
            self.ly.doc = d;
            self.noto_doc();
            self.ly_fade_reset();
        } else if let Some(p) = self.ly.path.clone() {
            // a translation the song's folder could not take is kept in the app database (`ly_store_tl`)
            let tdb = db::get_setting(&self.db, &format!("tlrc:{p}"));
            let gdb = db::get_setting(&self.db, &format!("glrc:{p}"));
            let (tx, rx) = channel();
            *LY_RX.lock().unwrap() = Some((p.clone(), rx));
            let wake = LY_CTX.get().cloned();
            std::thread::spawn(move || {
                let _ = tx.send((crate::lyrics::read_text(&p, None), crate::lyrics::read_tl(&p, tdb), crate::lyrics::read_gl(&p, gdb)));
                if let Some(c) = wake {
                    rp(&c); // the pane shows the lines at once, no timer in `ly_poll` needed
                }
            });
        } else {
            self.ly.doc = Default::default();
            self.ly_fade_reset();
        }
    }

    /// Once per frame: apply a finished .lrc read.
    fn ly_poll(&mut self, ctx: &egui::Context) {
        LY_CTX.get_or_init(|| ctx.clone());
        let Some((p, rx)) = LY_RX.lock().unwrap().take() else { return };
        match rx.try_recv() {
            Ok((text, tl, gl)) => {
                if self.ly.path.as_deref() == Some(p.as_str()) {
                    let mut d = crate::lyrics::parse(&text);
                    if !tl.is_empty() {
                        crate::lyrics::attach(&mut d, &tl);
                    }
                    if !gl.is_empty() {
                        crate::lyrics::attach_gl(&mut d, &gl);
                    }
                    self.ly.doc = d;
                    self.noto_doc();
                    self.ly_fade_reset();
                    ctx.request_repaint();
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                *LY_RX.lock().unwrap() = Some((p, rx));
                rp_after(ctx, Duration::from_millis(500)); // safety net only: the worker wakes the UI when the read ends
            }
            Err(_) => {}
        }
    }

    fn ly_fade_reset(&mut self) {
        let base = if self.ly.doc.synced.is_empty() { 0.9 } else { 0.26 };
        self.ly.fade = vec![crate::lyrics::Tween::at(base); self.ly.doc.len()];
        self.ly.act = None;
        self.ly.glide = None;
    }

    /// Queue / Lyrics: remembered, except in auto-hide mode where it holds for this song only (HTML setPane).
    fn ly_set_pane(&mut self, lyrics: bool) {
        if self.ly.style.auto_hide {
            self.ly.over = Some(lyrics);
        } else {
            self.ly.pane_lyrics = lyrics;
            self.ly.over = None;
            self.put("pane", if lyrics { "lyrics" } else { "queue" });
        }
        self.ly_sync();
    }

    /// Wheel over a pane pill switches panes: one step per notch, 220 ms apart.
    fn ly_pill_wheel(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        if self.lyp.is_some() || self.lyed.is_some() || self.ly_ask.is_some() {
            return;
        }
        let (hover, now) = ctx.input(|i| (i.pointer.hover_pos(), i.time));
        if !hover.is_some_and(|p| rect.contains(p)) {
            return;
        }
        // the wheel events only: a pasted text must not be copied along
        let events: Vec<egui::Event> = ctx.input(|i| i.events.iter().filter(|e| matches!(e, egui::Event::MouseWheel { .. })).cloned().collect());
        for ev in events {
            let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev else { continue };
            let r = if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
            if modifiers.ctrl || r == 0.0 {
                continue;
            }
            let px = match unit {
                egui::MouseWheelUnit::Point => 1.0,
                egui::MouseWheelUnit::Line => 100.0,
                egui::MouseWheelUnit::Page => 300.0,
            };
            if r.signum() != self.ly.wheel_dir {
                self.ly.wheel_acc = 0.0;
                self.ly.wheel_dir = r.signum();
            }
            self.ly.wheel_acc += r.abs() * px;
            if now < self.ly.wheel_lock || self.ly.wheel_acc < 30.0 {
                continue;
            }
            self.ly.wheel_acc = 0.0;
            self.ly.wheel_lock = now + 0.22;
            let to = !self.ly.shown;
            self.ly_set_pane(to);
        }
    }

    /// #pact: the pill of the pane that is showing, top left of the right pane (white).
    fn ly_pact(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let (icon, word) = if self.ly.shown { ("lyr", "Lyrics") } else { ("queue", "Queue") };
        let size = if self.compact { egui::vec2(36.0, 30.0) } else { egui::vec2(ly_word_w(ui, word), 30.0) };
        let r = egui::Rect::from_min_size(area.min + egui::vec2(14.0, 10.0), size);
        let compact = self.compact;
        ly_pill(ui, "pact", r, compact.then_some(icon), (!compact).then_some(word), egui::Color32::WHITE, egui::Color32::BLACK, word);
        self.ly.pact = r;
        self.ly_pill_wheel(ui.ctx(), r);
    }

    /// #ptabs: the switch to the other pane, left of Theme. Returns its left edge.
    fn ly_switch(&mut self, ctx: &egui::Context, right: f32, ac: egui::Color32) -> f32 {
        let (icon, word) = if self.ly.shown { ("noteC", "Player") } else { ("lyr", "Lyrics") };
        let compact = self.compact;
        let w = if compact {
            32.0
        } else {
            ctx.fonts_mut(|f| f.layout_no_wrap(word.into(), semibold(12.8), egui::Color32::WHITE).size().x.ceil()) + 30.0
        };
        let pos = egui::pos2(right - w, 10.0);
        let area = egui::Area::new(egui::Id::new("pane_switch")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::hover());
            ly_pill(ui, "ptab", r, compact.then_some(icon), (!compact).then_some(word), egui::Color32::from_black_alpha(115), ac, word)
        });
        if area.inner.clicked() {
            let to = !self.ly.shown;
            self.ly_set_pane(to);
        }
        self.ly_pill_wheel(ctx, area.response.rect);
        pos.x
    }

    /// The lyrics text. `area` is the right pane, `a` / `b` its gradient, `tools_right` the right edge of the Aa button.
    #[allow(clippy::too_many_arguments)]
    fn lyrics_pane(&mut self, ui: &mut egui::Ui, area: egui::Rect, a: egui::Color32, b: egui::Color32, ac: egui::Color32, tools_right: f32, phone: bool) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let win = ctx.content_rect();
        let pad = (win.height() * 0.35).round();
        let wrap = (area.width() - 56.0).max(40.0);
        let st = self.ly.style.clone();
        let base = if phone { (win.width() * 0.048).clamp(24.0, 35.2) } else { (win.width() * 0.024).clamp(20.8, 32.0) };
        let full = base * st.size as f32 / 100.0;
        // a song that shows a translation or a word list: smaller lyric lines, the pasted lines bigger (Aa panel sliders)
        let has_tl = !self.ly.doc.synced.is_empty()
            && ((self.ly.tl_on && self.ly.doc.trans.iter().any(|s| !s.is_empty())) || (self.ly.gl_on && self.ly.doc.gloss.iter().any(|s| !s.is_empty())));
        let size = if has_tl { full * st.orig_tl as f32 / 100.0 } else { full };
        let halign = match st.align {
            0 => egui::Align::LEFT,
            2 => egui::Align::RIGHT,
            _ => egui::Align::Center,
        };
        let anchor_x = match st.align {
            0 => area.left() + 28.0,
            2 => area.right() - 28.0,
            _ => area.center().x,
        };
        let synced = !self.ly.doc.synced.is_empty();

        // lay every line out: (galley, top in the content, height)
        let family = egui::FontFamily::Name(st.family().into()); // built once, shared by the three fonts
        let font = egui::FontId::new(size, family.clone());
        let line = |text: &str| {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = wrap;
            job.halign = halign;
            job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color: egui::Color32::WHITE, line_height: Some(size * st.spacing as f32 / 100.0), valign: egui::Align::Center, ..Default::default() });
            ui.painter().layout_job(job)
        };
        let texts: Vec<&str> = if synced {
            self.ly.doc.synced.iter().map(|l| if l.1.is_empty() { "\u{266a}" } else { l.1.as_str() }).collect()
        } else {
            self.ly.doc.plain.iter().map(|l| if l.is_empty() { "\u{a0}" } else { l.as_str() }).collect()
        };
        // translation under each line (small, when the switch is on and `<song>.tl.lrc` has a line for it)
        let tsize = full * st.tl_size as f32 / 100.0;
        let tfont = egui::FontId::new(tsize, family.clone());
        let tline = |text: &str| {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = wrap;
            job.halign = halign;
            job.append(text, 0.0, egui::TextFormat { font_id: tfont.clone(), color: egui::Color32::WHITE, line_height: Some(tsize * st.spacing as f32 / 100.0), valign: egui::Align::Center, ..Default::default() });
            ui.painter().layout_job(job)
        };
        // word list under the translation (smaller, same switch rules with `gl_on` / `doc.gloss`)
        let gsize = tsize * 0.8;
        let gfont = egui::FontId::new(gsize, family);
        let gline = |text: &str| {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = wrap;
            job.halign = halign;
            job.append(text, 0.0, egui::TextFormat { font_id: gfont.clone(), color: egui::Color32::WHITE, line_height: Some(gsize * st.spacing as f32 / 100.0), valign: egui::Align::Center, ..Default::default() });
            ui.painter().layout_job(job)
        };
        let mut ggal: Vec<Option<std::sync::Arc<egui::Galley>>> = vec![];
        let mut tgal: Vec<Option<std::sync::Arc<egui::Galley>>> = vec![];
        let mut y = pad;
        let rows: Vec<_> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let g = line(t);
                let top = y;
                let mut h = g.size().y + 0.7 * size;
                let tg = if self.ly.tl_on && synced { self.ly.doc.trans.get(i).filter(|s| !s.is_empty()).map(|s| tline(s)) } else { None };
                if let Some(tg) = &tg {
                    h += tg.size().y + 0.1 * size;
                }
                let gg = if self.ly.gl_on && synced { self.ly.doc.gloss.get(i).filter(|s| !s.is_empty()).map(|s| gline(s)) } else { None };
                if let Some(gg) = &gg {
                    h += gg.size().y + 0.1 * size;
                }
                tgal.push(tg);
                ggal.push(gg);
                y += h;
                (g, top, h)
            })
            .collect();
        let content_h = y + pad;
        let max_off = (content_h - area.height()).max(0.0);

        if self.ly.view != (area.width(), area.height()) {
            self.ly.view = (area.width(), area.height());
            if now - self.ly.user_t > 3.0 {
                self.ly.center = true;
            }
        }
        // your own wheel / press: no auto-scroll for 3 s
        let (press, ppos) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
        let pressed = press && ppos.is_some_and(|p| area.contains(p) && !self.ly.pact.contains(p) && p.y > area.top() + 44.0 && ctx.layer_id_at(p).map_or(true, |l| l.order != egui::Order::Foreground));
        if pressed || std::mem::take(&mut self.ly.wheeled) {
            self.ly.user_t = now;
            self.ly.glide = None;
        }
        let centred = |i: usize| rows.get(i).map(|r| (r.1 - area.height() / 2.0 + r.2 / 2.0).clamp(0.0, max_off));
        let act = if synced { self.ly.doc.current(self.engine.as_ref().map_or(0.0, |e| e.position())) } else { None };
        if act != self.ly.act {
            self.ly.act = act;
            if let Some(to) = act.and_then(centred) {
                if now - self.ly.user_t > 3.0 && !self.ly.center {
                    self.ly.glide = Some((self.ly.off, to, now));
                }
            }
        }
        let mut req = self.ly.req.take();
        if self.ly.center && !rows.is_empty() {
            self.ly.center = false;
            self.ly.glide = None;
            if let Some(to) = self.ly.act.and_then(centred) {
                req = Some(to);
            }
        }
        if let Some((from, to, t0)) = self.ly.glide {
            let x = ((now - t0) / LY_GLIDE_S).clamp(0.0, 1.0) as f32;
            req = req.or(Some(from + (to - from) * crate::fx::bez(LY_GLIDE, x)));
            if x >= 1.0 {
                self.ly.glide = None;
            } else {
                crate::app::rp(&ctx);
            }
        }

        let mut host = ui.new_child(egui::UiBuilder::new().max_rect(area));
        host.set_clip_rect(area.intersect(ui.clip_rect()));
        host.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let mut seek: Option<f64> = None;
        if rows.is_empty() && LY_RX.lock().unwrap().is_some() {
            // the .lrc is still being read: show nothing instead of "No lyrics"
        } else if rows.is_empty() {
            self.ly_none_msg(&host, area, wrap, pad);
        } else {
            let mut sa = egui::ScrollArea::vertical().id_salt("lyrics_scroll").auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            self.ly_sc.set_edges(rows.iter().map(|r| r.1 - pad), area.width() * 0.25); // left quarter: 1 line per notch
            if let Some(v) = self.ly_sc.pre(&ctx, req) {
                sa = sa.vertical_scroll_offset(v);
            }
            let over = self.ly_sc.over();
            let mut moving = false;
            let out = sa.show_viewport(&mut host, |ui, viewport| {
                ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
                    ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
                    let (content, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), content_h), egui::Sense::hover());
                    for (i, (g, top, h)) in rows.iter().enumerate() {
                        let seen = *top + *h >= viewport.min.y - 4.0 && *top <= viewport.max.y + 4.0;
                        let r = egui::Rect::from_min_size(egui::pos2(content.left() + 28.0, content.top() + top), egui::vec2(wrap, *h));
                        let mut hov = false;
                        if seen && synced {
                            let resp = ui.interact(r, ui.make_persistent_id(("lyl", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            hov = resp.hovered();
                            if resp.clicked() {
                                seek = Some(self.ly.doc.synced[i].0);
                            }
                        }
                        let target = if !synced { 0.9 } else if act == Some(i) { 1.0 } else if hov { 0.6 } else { 0.26 };
                        let Some(f) = self.ly.fade.get_mut(i) else { continue };
                        let (o, m) = f.to(target, now, 0.2, LY_EASE, false);
                        if seen {
                            moving |= m;
                            ui.painter().galley_with_override_text_color(egui::pos2(anchor_x, r.top() + 0.35 * size), g.clone(), egui::Color32::from_white_alpha((o * 255.0).round() as u8));
                            let mut gy = r.top() + 0.35 * size + g.size().y + 0.1 * size;
                            if let Some(Some(tg)) = tgal.get(i) {
                                ui.painter().galley_with_override_text_color(egui::pos2(anchor_x, gy), tg.clone(), egui::Color32::from_white_alpha((o * 190.0).round() as u8));
                                gy += tg.size().y + 0.1 * size;
                            }
                            if let Some(Some(gg)) = ggal.get(i) {
                                ui.painter().galley_with_override_text_color(egui::pos2(anchor_x, gy), gg.clone(), egui::Color32::from_white_alpha((o * 150.0).round() as u8));
                            }
                        }
                    }
                });
            });
            if moving {
                crate::app::rp(&ctx);
            }
            self.ly.off = out.state.offset().y;
            self.ly_sc.post(host.layer_id(), out.inner_rect, out.content_size.y, self.ly.off);

            self.ly_edge_fade(&host, area, a, b);
            self.ly_sc.glow(host.painter(), out.inner_rect, ac);
            if let Some(v) = hsb(&mut host, "lyrics", out.inner_rect, out.content_size.y, self.ly.off, 0.0) {
                self.ly.req = Some(v);
                self.ly.user_t = now;
                self.ly.glide = None;
            }
        }
        if let (Some(t), Some(e)) = (seek, &self.engine) {
            e.seek(t);
            self.seek_to = Some((t, Instant::now()));
            self.ly.user_t = -10.0; // follow the line that was clicked
            ctx.request_repaint();
        }

        self.ly_tools(&ctx, &mut host, tools_right, phone);
        self.ly_panel(&ctx, area, ac);
        if let Some(e) = &mut self.lyed {
            e.area = area;
            e.right = tools_right;
            e.seen = true;
        }
    }

    /// Text in the middle of the lyrics pane when the song has no lyrics.
    fn ly_none_msg(&self, host: &egui::Ui, area: egui::Rect, wrap: f32, pad: f32) {
        let msg = if self.ly.path.is_none() { "Lyrics appear here.\nAdd a .lrc file named like the song." } else { "No lyrics for this track.\nAdd a .lrc file named like the song, tap Find lyrics, or tap Add lyrics." };
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = wrap;
        job.halign = egui::Align::Center;
        job.append(msg, 0.0, egui::TextFormat { font_id: semibold(16.0), color: egui::Color32::WHITE, line_height: Some(24.0), ..Default::default() });
        let g = host.painter().layout_job(job);
        host.painter().galley_with_override_text_color(egui::pos2(area.center().x, area.top() + pad), g, egui::Color32::from_white_alpha(204));
    }

    /// The lines fade out under the buttons at the top and at the bottom of the lyrics pane (CSS mask, 56 px).
    fn ly_edge_fade(&self, host: &egui::Ui, area: egui::Rect, a: egui::Color32, b: egui::Color32) {
        let th = self.th.clone();
        for (edge, inner) in [(area.top(), area.top() + 56.0), (area.bottom(), area.bottom() - 56.0)] {
            let mut mesh = egui::Mesh::default();
            for (yy, solid) in [(edge, true), (inner, false)] {
                for xx in [area.left(), area.right()] {
                    let c = theme::grad_at(area, a, b, &th, egui::pos2(xx, yy));
                    let c = if solid { c } else { egui::Color32::TRANSPARENT };
                    mesh.colored_vertex(egui::pos2(xx, yy), c);
                }
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 3, 2);
            host.painter().add(egui::Shape::mesh(mesh));
        }
    }

    /// Buttons at the top right of the lyrics pane: Edit / Add lyrics, Find lyrics, Aa, LLM copy / paste.
    fn ly_tools(&mut self, ctx: &egui::Context, host: &mut egui::Ui, tools_right: f32, phone: bool) {
        // #lyt: the tools at the top right
        // a round 32 px button like Theme / the pane switch (phone: 36 px like the round Lyrics / Player button), top 10 in the window's button row
        let d = if phone { 36.0 } else { 32.0 };
        let top = ctx.content_rect().top() + 10.0;
        host.set_clip_rect(ctx.content_rect()); // the phone pane is inset 16 px: do not clip the buttons at the pane's edge
        // #lyt: Aa, Find lyrics, Edit / Add lyrics (the last two hidden without a song), right-aligned; compact: icon pills
        let has_song = self.ly.path.is_some();
        let compact = self.compact;
        let edit_label = if self.ly.doc.is_empty() { "Add lyrics" } else { "Edit lyrics" };
        let ew = if compact { 34.0 } else { ly_word_w(&host, edit_label) };
        let fw = if compact { 34.0 } else { ly_word_w(&host, "Find lyrics") };
        let find_right = if has_song { tools_right - ew - 8.0 } else { tools_right };
        let aa_right = if has_song { find_right - fw - 8.0 } else { tools_right };
        if has_song {
            let er = egui::Rect::from_min_size(egui::pos2(tools_right - ew, top), egui::vec2(ew, d));
            if ly_pill(host, "edly", er, compact.then_some("edit"), (!compact).then_some(edit_label), egui::Color32::from_black_alpha(89), egui::Color32::WHITE, edit_label).clicked() {
                self.lyed_open();
            }
            let fr = egui::Rect::from_min_size(egui::pos2(find_right - fw, top), egui::vec2(fw, d));
            if ly_pill(host, "lfetch", fr, compact.then_some("scope"), (!compact).then_some("Find lyrics"), egui::Color32::from_black_alpha(89), egui::Color32::WHITE, "Search lrclib.net and pick the right lyrics before saving").clicked() {
                self.lyp_open();
            }
        }
        let r = egui::Rect::from_min_size(egui::pos2(aa_right - d, top), egui::vec2(d, d));
        if ly_pill(host, "lsb", r, None, Some("Aa"), egui::Color32::from_black_alpha(89), egui::Color32::WHITE, "Lyrics appearance").clicked() {
            self.ly.set_open = !self.ly.set_open;
        }
        self.ly.aa_btn = r;
        // left of Aa: LLM translation + word list. Copy puts the lyrics with a prompt on the clipboard, Paste saves the answer as `<song>.tl.lrc` and `<song>.gl.lrc` (Ctrl+V does the same)
        if has_song && !self.ly.doc.synced.is_empty() {
            let (ct, pt) = ("LLM copy", "LLM paste");
            let (cw, pw) = if compact { (34.0, 34.0) } else { (ly_word_w(&host, ct), ly_word_w(&host, pt)) };
            let pr = egui::Rect::from_min_size(egui::pos2(aa_right - d - 8.0 - pw, top), egui::vec2(pw, d));
            let cr = egui::Rect::from_min_size(egui::pos2(aa_right - d - 8.0 - pw - 8.0 - cw, top), egui::vec2(cw, d));
            if ly_pill(host, "lcopy", cr, compact.then_some("copy"), (!compact).then_some(ct), egui::Color32::from_black_alpha(89), egui::Color32::WHITE, "LLM copy: the lyrics with a prompt for an LLM (English line and word = meaning list for every lyric line). Paste them into the LLM, copy its answer, then click LLM paste (or press Ctrl+V)").clicked() {
                self.ly_tl_copy(&ctx);
            }
            if ly_pill(host, "lpaste", pr, compact.then_some("paste"), (!compact).then_some(pt), egui::Color32::from_black_alpha(89), egui::Color32::WHITE, "LLM paste: save the answer of the LLM from the clipboard as the English line and the word list under each lyric line").clicked() {
                self.ly_tl_paste_ask(&ctx);
            }
        }
    }

    /// Ctrl + Left / Right: the previous / next line of synced lyrics.
    fn ly_step(&mut self, forward: bool) {
        if self.ly.doc.synced.is_empty() {
            return;
        }
        let Some(e) = &self.engine else { return };
        let n = self.ly.doc.synced.len() as isize;
        let i = self.ly.doc.current(e.position()).map_or(-1, |i| i as isize);
        if forward && i >= n - 1 {
            return;
        }
        let to = (i + if forward { 1 } else { -1 }).clamp(0, n - 1) as usize;
        let t = self.ly.doc.synced[to].0;
        e.seek(t);
        self.seek_to = Some((t, Instant::now()));
        self.ly.user_t = -10.0;
    }

    /// #lset: top 54, right 14, 270 wide.
    fn ly_panel(&mut self, ctx: &egui::Context, pane: egui::Rect, ac: egui::Color32) {
        if !self.ly.set_open {
            return;
        }
        let mut st = self.ly.style.clone();
        let outer = 270.0f32.min(pane.width() - 28.0).max(200.0);
        let w = outer - 28.0;
        let pos = egui::pos2(pane.right() - 14.0 - outer, pane.top() + 54.0);
        let area = egui::Area::new(egui::Id::new("lset")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let shadow = egui::epaint::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) };
            egui::Frame::NONE.fill(LY_ASIDE).shadow(shadow).corner_radius(8.0).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 12.0;
                let fonts: Vec<&str> = crate::lyrics::FONTS.iter().map(|f| f.1).collect();
                th_select_w(ui, "Font", &fonts, &mut st.font, w);
                let size = format!("{}%", st.size);
                ly_slider(ui, w, "Size", &size, &mut st.size, 70, 180, 5, ac);
                let spacing = format!("{:.2}", st.spacing as f32 / 100.0);
                ly_slider(ui, w, "Line spacing", &spacing, &mut st.spacing, 100, 200, 5, ac);
                let ot = format!("{}%", st.orig_tl);
                ly_slider(ui, w, "Lyrics size with translation", &ot, &mut st.orig_tl, 50, 100, 5, ac);
                let ts = format!("{}%", st.tl_size);
                ly_slider(ui, w, "Translation size", &ts, &mut st.tl_size, 50, 150, 5, ac);
                let weights: Vec<&str> = crate::lyrics::WEIGHTS.iter().map(|f| f.1).collect();
                th_select_w(ui, "Weight", &weights, &mut st.weight, w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let bw = (w - 12.0) / 3.0;
                    for (i, name) in ["Left", "Center", "Right"].iter().enumerate() {
                        let on = st.align == i as u8;
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(bw, 27.0), egui::Sense::click());
                        let fill = if on { egui::Color32::WHITE } else { TH_CHIP };
                        ui.painter().rect_filled(r, 13.5, fill);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *name, egui::FontId::proportional(12.8), if on { egui::Color32::BLACK } else { egui::Color32::WHITE });
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            st.align = i as u8;
                        }
                    }
                });
                th_check_w(ui, "Auto-hide lyrics when a song has none", &mut st.auto_hide, true, w);
                if th_pill(ui, "Reset", None, false).clicked() {
                    st = crate::lyrics::Style::default();
                }
            });
        });
        let (esc, pressed, p) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed(), i.pointer.interact_pos()));
        if (esc || (pressed && p.is_some_and(|p| !area.response.rect.contains(p) && !self.ly.aa_btn.contains(p)))) && !egui::Popup::is_any_open(ctx) {
            self.ly.set_open = false;
        }
        if st != self.ly.style {
            if st.auto_hide != self.ly.style.auto_hide {
                self.ly.over = None;
            }
            self.put("lyset", &st.to_setting());
            self.ly.style = st;
            self.ly.center = true;
            ctx.request_repaint();
        }
    }
}
