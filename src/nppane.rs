// Moved out of `fn ui` in app.rs in v1.9zs (split): the panel closure body as a method, captured locals passed as arguments.
impl App {
    #[allow(clippy::too_many_arguments)]
    fn np_pane(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, phone: bool, th: &theme::Theme, ac: egui::Color32, np_a: egui::Color32, np_b: egui::Color32, np_alpha: f32, total_w: f32) {
        if np_alpha < 1.0 && !phone {
            ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK); // the page behind the fading player
            ui.multiply_opacity(np_alpha);
        }
        theme::grad(ui.painter(), ui.max_rect(), np_a, np_b, th);
        self.np_rect = ui.max_rect();
        if ui.max_rect().width() < 152.0 {
            self.viz_rect = egui::Rect::NOTHING;
            let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
            self.art_fx.sync(playing); // cover not drawn: keep the icon-pop state current (R244)
            return;
        }
        // phone portrait (HTML 552-565): padding 0 16 6, full-width square cover without rounding or shadow
        let portrait = phone && ctx.content_rect().height() > total_w;
        let np_margin = if portrait { egui::Margin { left: 16, right: 16, top: 0, bottom: 6 } } else { egui::Margin::same(16) };
        contained(ui, np_margin, |ui| {
        let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
        // HTML: column centred, gap 14: cover (--aw = min(560, max(300, 50vh))), title block 51 (title 29 + 2 + sub 20), visualiser clamp(56, 12vh, 96)
        let vh = ctx.content_rect().height();
        let aw = 560.0f32.min(300.0f32.max(vh * 0.5));
        // kept free for the visualiser, so the cover sits where the HTML has it; low CPU mode hides it and gives the height to the cover
        let cvh = if self.low_cpu { 0.0 } else if portrait { (vh * 0.11).clamp(52.0, 96.0) } else { (vh * 0.12).clamp(56.0, 96.0) };
        // a long title wraps like the HTML (#title overflow-wrap:anywhere) and the block under it grows by the extra lines
        let (avail_w, avail_h) = (ui.available_width(), ui.available_height());
        // portrait: full-width cover, but never taller than what leaves room for the (wrapped) title and the whole visualiser above the bar
        let side_for = |extra: f32| if portrait { total_w.min(avail_h - (14.0 + 51.0 + extra + 14.0 + cvh)).max(120.0) } else { aw.min(avail_w).min(avail_h - (14.0 + 51.0 + extra + 14.0 + cvh)).max(120.0) };
        let sub_font = egui::FontId::proportional(16.0);
        // title + artist / album pieces at width `w` (title wraps at w - 38), laid out once per frame at the final width
        let packs = |w: f32| (cur_song.as_ref().map(|s| np_title(ui.painter(), &s.title, w - 38.0)), cur_song.as_ref().map(|s| tag_flow(ui.painter(), s, &sub_font, w)));
        let extra_of = |t: &(Option<(std::sync::Arc<egui::Galley>, f32, f32)>, Option<(Vec<TagPiece>, f32, f32)>)| t.0.as_ref().map_or(0.0, |x| x.2) + t.1.as_ref().map_or(0.0, |x| x.2);
        let (side0, mw, (tpack, sub)) = if portrait {
            let pk = packs(avail_w);
            (side_for(extra_of(&pk)), avail_w, pk) // title block and visualiser width
        } else {
            let w0 = side_for(0.0);
            let pk0 = packs(w0);
            let side0 = side_for(extra_of(&pk0));
            // R287: the pieces made at `w0` are reused when the cover side comes out the same
            let pk = if side0 == w0 { pk0 } else { packs(side0) };
            (side0, side0, pk)
        };
        let textra = tpack.as_ref().map_or(0.0, |t| t.2);
        let sextra = sub.as_ref().map_or(0.0, |t| t.2);
        let rest_h = 14.0 + 51.0 + textra + sextra + 14.0 + cvh;
        let side = side0;
        let group_h = side + rest_h;
        let free = (ui.available_height() - group_h).max(0.0); // portrait: split above the cover and above the visualiser
        let rad = if portrait { 0.0 } else { 8.0 };
        ui.vertical_centered(|ui| {
            ui.add_space(if portrait && !self.low_cpu { 0.0 } else { (free / 2.0).max(0.0) }); // portrait: cover at the very top, the spare height goes above and below the visualiser; low CPU mode (no visualiser): centred like the wide layout
            let np_bg = ui.interact(self.np_rect, ui.make_persistent_id("np_bg"), egui::Sense::click()); // right-click anywhere on the pane (children on top take their own clicks)
            let (rect, resp) = if portrait {
                let (r0, _) = ui.allocate_exact_size(egui::vec2(mw, side), egui::Sense::hover());
                let rr = egui::Rect::from_min_size(egui::pos2(ctx.content_rect().center().x - side / 2.0, r0.top()), egui::vec2(side, side));
                (rr, ui.interact(rr, ui.make_persistent_id("np_cover"), egui::Sense::click()))
            } else {
                ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click())
            };
            if let Some(on) = self.fav_req.take() {
                // favBurst: the big heart is centred on the album art, size clamp(110, art * .5, 240)
                self.fav_fx = Some(crate::fx::FavFx { start: ui.input(|i| i.time), on, center: rect.center(), size: (rect.width() * 0.5).round().clamp(110.0, 240.0) });
                rp(ctx);
            }
            // HTML #art: scale .92 + black .25 while paused (.45 s), .96 while pressed (.12 s), icon pop (#artfx) on every play / pause
            let now_t0 = ui.input(|i| i.time);
            let art_playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
            let art_ended = cur_song.as_ref().zip(self.engine.as_ref()).is_some_and(|(s, e)| s.dur > 0.0 && e.position() >= s.dur as f64 - 0.4);
            let (asc, adim, abusy) = self.art_fx.update(art_playing, resp.is_pointer_button_down_on(), art_ended, now_t0);
            let asc = if portrait { 1.0 } else { asc }; // phone portrait: no transform (HTML 559)
            if abusy {
                rp(ctx);
            }
            let arect = egui::Rect::from_center_size(rect.center(), rect.size() * asc);
            let arad = rad * asc;
            if !portrait {
                ui.painter().add(egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) }.as_shape(arect, arad));
            }
            ui.painter().rect_filled(arect, arad, egui::Color32::from_rgb(40, 40, 40));
            // the big picture loads in the background; the small one (already loaded for the lists) shows meanwhile
            // Cover quality: Auto loads the 1200 px picture once the cover on screen is bigger than the 640 px one (after 0.5 s, so a
            // window drag does not decode on every frame); a 1200 px picture that is already there is kept when the window gets smaller.
            let ask_hi = self.np_ask_hi(ctx, rect, now_t0);
            let tex = match cur_song.as_ref() {
                Some(s) => {
                    let hi = if ask_hi || self.cover_q != 1 { art_hi_of(&self.art, s, ask_hi) } else { None };
                    hi.or_else(|| art_of(&self.art, s, true)).or_else(|| art_of(&self.art, s, false))
                }
                None => None,
            };
            match tex {
                Some(t) => egui::Image::new((t.id(), arect.size())).corner_radius(arad).paint_at(ui, arect),
                None => {
                    ui.painter().text(arect.center(), egui::Align2::CENTER_CENTER, "No cover", egui::FontId::proportional(16.0), MUTED);
                }
            }
            if adim > 0.0 {
                ui.painter().rect_filled(arect, arad, egui::Color32::from_black_alpha((adim * 255.0).round() as u8));
            }
            self.art_fx.draw_flash(ctx, ui.painter(), rect.center(), now_t0);
            if self.kb.as_ref().is_some_and(|k| k.0 == KB_NP) {
                ui.painter().rect_stroke(arect.expand(3.0), arad + 3.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
            }
            let cover_resp = resp.clone();
            if resp.tip("Play / pause").clicked() {
                self.toggle_play();
            }
            ui.add_space(14.0);
            // title and artist line start at the left edge of the cover
            let (tr, _) = ui.allocate_exact_size(egui::vec2(mw, 51.0 + textra + sextra), egui::Sense::hover());
            let p = ui.painter().with_clip_rect(tr);
            let pt = ui.painter().with_clip_rect(egui::Rect::from_min_max(tr.min, egui::pos2(tr.right() - 38.0, tr.bottom())));
            let mut meta_resp: Option<egui::Response> = None;
            match &cur_song {
                Some(s) => {
                    if let Some((g, pitch, _)) = &tpack {
                        pt.galley(egui::pos2(tr.left(), tr.top() + 14.5 - pitch / 2.0), g.clone(), egui::Color32::WHITE);
                    }
                    // heart (HTML #favt 30x30 at the right edge of the cover column): accent when on; svg 19 px, scale animation like favBurst
                    let is_fav = self.favs.contains(&s.path);
                    let hc = egui::pos2(tr.right() - 15.0, tr.top() + 14.5);
                    let hr = egui::Rect::from_center_size(hc, egui::vec2(30.0, 30.0));
                    let tip = if is_fav { "Remove from favourites" } else { "Add to favourites" };
                    let now_t = ui.input(|i| i.time);
                    let hresp = ui.interact(hr, ui.make_persistent_id("favt"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip);
                    if hresp.hovered() {
                        ui.painter().circle_filled(hc, 15.0, egui::Color32::from_white_alpha(22));
                    }
                    let ink = if is_fav { ac } else if hresp.hovered() { egui::Color32::WHITE } else { MUTED };
                    let sc = crate::fx::btn_scale(&self.fav_fx, now_t);
                    if sc != 1.0 {
                        rp(ctx);
                    }
                    if let Some(kind) = (if is_fav { ph::HEART_FILL } else { ph::HEART }).strip_prefix("svg:") {
                        paint_svg(ui.painter(), hc, 19.0 * sc, kind, ink);
                    }
                    let mut toggle = hresp.clicked();
                    // double-click near the song name toggles the favourite (HTML #meta dblclick)
                    let dbl = ui.interact(egui::Rect::from_min_max(tr.min, egui::pos2(tr.right() - 34.0, tr.bottom())), ui.make_persistent_id("meta_dbl"), egui::Sense::click());
                    if dbl.double_clicked() {
                        toggle = true;
                    }
                    meta_resp = Some(dbl.clone());
                    if toggle {
                        let path = s.path.clone();
                        self.toggle_fav(&path);
                    }
                    // artist / album links (HTML #sub): created after the double-click area so they get the click
                    if let Some((pieces, pitch, _)) = &sub {
                        if let Some((t, n)) = tag_flow_draw(ui, "np_tag", pieces, *pitch, egui::pos2(tr.left(), tr.top() + 41.0 + textra), &sub_font, MUTED, tr) {
                            self.open_tag(t, &n, now);
                        }
                    }
                }
                None => {
                    p.text(egui::pos2(tr.left(), tr.top() + 14.0), egui::Align2::LEFT_CENTER, "Nothing playing", bold(20.0), MUTED);
                }
            }
            // #cv visualiser canvas (clamp(56, 12vh, 96)): flat accent line at its middle until the oscilloscope is ported
            ui.add_space(14.0 + if portrait && !self.low_cpu { free / 2.0 } else { 0.0 });
            let (cr, _) = ui.allocate_exact_size(egui::vec2(mw, cvh), egui::Sense::hover());
            self.viz_rect = cr;
            self.np_viz(ui, ctx, cr, ac);
            // right-click on the pane: menu of the playing song (HTML #np contextmenu)
            if let Some(s) = cur_song.as_ref() {
                // R287: the pin / favourite / art lookups run only while a menu is open
                let menu = |ui: &mut egui::Ui| {
                    let pinned = self.pins.contains(&format!("t:{}", s.path));
                    let fav = self.favs.contains(&s.path);
                    let has_art = art_of(&self.art, s, false).is_some();
                    cur_menu(ui, pinned, fav, has_art)
                };
                let mut act: Option<u8> = None;
                np_bg.context_menu(|ui| act = menu(ui));
                cover_resp.context_menu(|ui| act = menu(ui));
                if let Some(m) = &meta_resp {
                    m.context_menu(|ui| act = menu(ui));
                }
                if act.is_some() {
                    let path = s.path.clone();
                    self.cur_menu_act(ctx, act, &path);
                }
            }
        });
        });
    }

    /// Whether the big (1200 px) cover should load now: depends on `cover_q` and the cover size on screen.
    fn np_ask_hi(&mut self, ctx: &egui::Context, rect: egui::Rect, now_t0: f64) -> bool {
        let on_px = rect.width().max(rect.height()) * ctx.pixels_per_point();
        let want_hi = match self.cover_q {
            1 => false,
            2 => true,
            _ => on_px > crate::art::FULL as f32,
        };
        if want_hi {
            let t0 = *self.art_hi_t.get_or_insert(now_t0);
            if self.cover_q == 2 || now_t0 - t0 >= 0.5 {
                true
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(520));
                false
            }
        } else {
            self.art_hi_t = None;
            false
        }
    }

    /// Visualiser under the title: draws the oscilloscope into `cr` and keeps repainting while it moves.
    fn np_viz(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, cr: egui::Rect, ac: egui::Color32) {
        if self.low_cpu {
            self.viz.reset(); // low CPU mode: visualiser hidden (zero height), no wave read, no repaint
            return;
        }
        let playing_now = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let mut wbuf = [0.0f32; crate::viz::WAVE_LEN];
        if let (true, Some(e)) = (playing_now, &self.engine) {
            e.wave(&mut wbuf);
        }
        let now_ms = ui.input(|i| i.time) * 1000.0; // frame time: Viz steps its state only every >= 20 ms like the HTML
        let active = self.viz.draw(ui, cr, playing_now, if playing_now { Some(&wbuf[..]) } else { None }, now_ms, ac);
        if playing_now || active {
            rp_after(ctx, play_frame()); // about 30 fps like the other playback timers; an immediate repaint ran at display rate (R338)
        }
    }
}
