// Player bars (desktop and phone), phone overlay (methods of `App`, moved out of app.rs in v1.9zk, no change).
impl App {
    /// Play state of the player bar: playing, length of the current song, position to show (a seek in progress or just made
    /// holds the bar at the target for a moment). Shared by `bar_panel` and `bar_panel_phone` (R138).
    fn bar_times(&self, cur_song: &Option<Arc<Song>>) -> (bool, f64, f64) {
        let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let dur = cur_song.as_ref().map_or(0.0, |s| if s.dur > 0.0 { s.dur as f64 } else { self.engine.as_ref().and_then(|e| e.duration(&s.path)).unwrap_or(0.0) });
        let pos = self.engine.as_ref().map_or(0.0, |e| e.position());
        let pos = if dur > 0.0 { pos.min(dur) } else { pos }; // R235: length unknown (raw AAC, odd VBR): show the elapsed time, do not clamp it to 0
        let held = self.seek_to.filter(|(t, at)| at.elapsed() < Duration::from_millis(1200) && (pos - t).abs() > 1.5).map(|(t, _)| t);
        (playing, dur, self.seeking.or(held).unwrap_or(pos))
    }

    /// The wavy seek bar in `sr`: draws it and handles dragging (seeks when the drag ends). Shared by both bars (R138).
    fn bar_seek(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, sr: egui::Rect, shown: f64, dur: f64, playing: bool, now: f64, ac: egui::Color32) {
        let frac = if dur > 0.0 { (shown / dur) as f32 } else { 0.0 };
        self.seek_rect = sr;
        if self.low_cpu {
            self.sqw.calm(); // low CPU mode: straight bar
        }
        let (nv, done, wavy) = self.sqw.ui(ui, sr, frac, dur > 0.0, playing && !self.low_cpu, self.seeking.is_some(), now * 1000.0, ac);
        if wavy {
            rp_after(ctx, play_frame()); // the wave phase is time-based: 30 fps is enough, an immediate repaint ran at display rate (R338)
        }
        if let Some(v) = nv {
            self.seeking = Some(v as f64 * dur);
        }
        if done {
            if let (Some(e), Some(t)) = (&self.engine, self.seeking.take()) {
                e.seek(t);
                self.seek_to = Some((t, Instant::now()));
            }
        }
    }

    fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.put("shuffle", if self.shuffle { "1" } else { "0" });
    }

    fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        self.put("repeat", match self.repeat { Repeat::Off => "off", Repeat::All => "all", Repeat::One => "one" });
    }

    /// Phone player bar (HTML max-width 859: 169 px = padding 14/20/18, seek 40, times 15, controls row 72).
    fn bar_panel_phone(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32) {
        egui::Panel::bottom("player").exact_size(169.0).frame(egui::Frame::NONE).show(ui, |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, egui::Color32::from_gray(18)); // var(--panel)
            self.bar_rect = full;
            let top = full.top();
            let none = egui::Color32::TRANSPARENT;
            let ink = MUTED;
            let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
            let (playing, dur, shown) = self.bar_times(&cur_song);

            // seek canvas #sqw: full width inside the 20 px padding, 40 px high; times under it (12.8 px)
            let sr = egui::Rect::from_min_max(egui::pos2(full.left() + 20.0, top + 14.0), egui::pos2(full.right() - 20.0, top + 54.0));
            self.bar_seek(ui, ctx, sr, shown, dur, playing, now, ac);
            let ty = top + 63.5;
            ui.painter().text(egui::pos2(sr.left(), ty), egui::Align2::LEFT_CENTER, fmt_time(shown), egui::FontId::proportional(12.8), MUTED);
            ui.painter().text(egui::pos2(sr.right(), ty), egui::Align2::RIGHT_CENTER, fmt_time(dur), egui::FontId::proportional(12.8), MUTED);

            // controls: grid 1fr 1fr 1fr 72px 1fr 1fr 1fr, the Library button (52) is the last track
            let x0 = full.left() + 20.0;
            let inner = full.width() - 40.0;
            let mut trk = ((inner - 72.0) / 6.0).max(0.0);
            let mut lw = trk;
            if trk < 52.0 {
                lw = 52.0;
                trk = ((inner - 72.0 - 52.0) / 5.0).max(0.0);
            } else if trk > PHONE_TRK_MAX {
                // wide phone layout (e.g. a 1080 px portrait monitor): keep the buttons close together, centred
                trk = PHONE_TRK_MAX;
                lw = PHONE_TRK_MAX;
            }
            let x0 = x0 + (inner - (trk * 5.0 + lw + 72.0)) / 2.0;
            let cy = top + 115.0;
            let cx = [x0 + trk * 0.5, x0 + trk * 1.5, x0 + trk * 2.5, x0 + trk * 3.0 + 36.0, x0 + trk * 3.0 + 72.0 + trk * 0.5, x0 + trk * 3.0 + 72.0 + trk * 1.5, x0 + trk * 3.0 + 72.0 + trk * 2.0 + lw * 0.5];
            let at = |i: usize| egui::pos2(cx[i], cy);

            let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
            let vb = icon_at_sz(ui, at(0), 40.0, 22.0, vicon, false, none, if self.mv_open { egui::Color32::WHITE } else { ink }, "Volume");
            self.mvb_rect = egui::Rect::from_center_size(at(0), egui::vec2(40.0, 40.0));
            if vb.clicked() {
                self.mv_open = !self.mv_open;
            }
            if icon_at_sz(ui, at(1), 40.0, 22.0, "svg:shuf", false, none, if self.shuffle { ac } else { ink }, "Shuffle").clicked() {
                self.toggle_shuffle();
            }
            if icon_at_sz(ui, at(2), 40.0, 26.0, "svg:prev", true, none, ink, "Previous").clicked() {
                self.prev();
            }
            let (pfs, pfb) = self.play_fx.update(playing, ui.input(|i| i.time));
            if pfb {
                rp(ui.ctx());
            }
            if icon_at_sz(ui, at(3), 72.0 * pfs, 34.0 * pfs, if playing { "svg:pause" } else { "svg:play" }, true, egui::Color32::WHITE, egui::Color32::BLACK, "Play / pause").clicked() {
                self.toggle_play();
            }
            if icon_at_sz(ui, at(4), 40.0, 26.0, "svg:next", true, none, ink, "Next").clicked() {
                self.next(false);
            }
            let (ricon, rink) = match self.repeat {
                Repeat::Off => ("svg:rep", ink),
                Repeat::All => ("svg:rep", ac),
                Repeat::One => ("svg:rep1", ac),
            };
            if icon_at_sz(ui, at(5), 40.0, 22.0, ricon, false, none, rink, "Repeat").clicked() {
                self.cycle_repeat();
            }
            if self.shuffle {
                ui.painter().circle_filled(egui::pos2(cx[1], cy + 18.0), 2.0, ac);
            }
            if self.repeat != Repeat::Off {
                ui.painter().circle_filled(egui::pos2(cx[5], cy + 18.0), 2.0, ac);
            }
            // Library button (Player button while the library shows)
            let in_list = self.pview == 0;
            if icon_at_sz(ui, at(6), 52.0, 24.0, if in_list { "svg:noteC" } else { "svg:lib" }, false, none, ink, if in_list { "Player" } else { "Library" }).clicked() {
                self.pview = if in_list { 1 } else { 0 };
            }
        });
    }

    /// Phone only: round 36 px navigation buttons (#mqueue) and the volume pop-up (#mvp).
    fn phone_overlay(&mut self, ctx: &egui::Context, ac: egui::Color32) {
        let sr = ctx.content_rect();
        // Queue (player view) / Player (queue view): top left, 14 / 10
        if self.pview != 0 {
            let to_player = self.pview == 2;
            let area = egui::Area::new(egui::Id::new("m_queue")).order(egui::Order::Foreground).fixed_pos(egui::pos2(sr.left() + 14.0, 10.0)).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_black_alpha(115));
                if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_white_alpha(22));
                }
                icons::paint(ui.painter(), r.center(), 18.0, if to_player { "noteC" } else { "queue" }, egui::Color32::WHITE);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if to_player { "Player" } else { "Queue" })
            });
            if area.inner.clicked() {
                self.pview = if to_player { 1 } else { 2 };
                if !to_player {
                    self.ly_set_pane(false);
                }
            }
        }
        // Lyrics (player view) / Player (lyrics view): top right, left of the window buttons (HTML #mlyr)
        if self.pview == 1 || (self.pview == 2 && self.ly.shown) {
            let to_player = self.pview == 2;
            let area = egui::Area::new(egui::Id::new("m_lyr")).order(egui::Order::Foreground).fixed_pos(egui::pos2(sr.right() - WIN_BTNS_W - 8.0 - 36.0, 10.0)).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_black_alpha(115));
                if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_white_alpha(22));
                }
                icons::paint(ui.painter(), r.center(), 18.0, if to_player { "noteC" } else { "lyr" }, egui::Color32::WHITE);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if to_player { "Player" } else { "Lyrics" })
            });
            if area.inner.clicked() {
                if to_player {
                    self.pview = 1;
                } else {
                    self.pview = 2;
                    self.ly_set_pane(true);
                }
            }
        }
        // volume pop-up: left/right 16, max 460, 10 px above the bar, padding 10 16, radius 32, #282828
        if self.mv_open {
            let w = (sr.width() - 32.0).clamp(160.0, 460.0);
            let h = 60.0;
            let pos = egui::pos2(sr.center().x - w / 2.0, self.bar_rect.top() - 10.0 - h);
            let area = egui::Area::new(egui::Id::new("mvp")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                ui.painter().add(egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(140) }.as_shape(rect, 32.0));
                ui.painter().rect_filled(rect, 32.0, egui::Color32::from_gray(40));
                let mc = egui::pos2(rect.left() + 16.0 + 20.0, rect.center().y);
                let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
                let mut vol_new: Option<f32> = None;
                if icon_at_sz(ui, mc, 40.0, 20.0, vicon, false, egui::Color32::TRANSPARENT, MUTED, if self.volume > 0.0 { "Mute" } else { "Unmute" }).clicked() {
                    if self.volume > 0.0 {
                        self.vol_before = self.volume;
                        vol_new = Some(0.0);
                    } else {
                        vol_new = Some(self.vol_before.max(0.1));
                    }
                }
                let nw = 36.0;
                ui.painter().text(egui::pos2(rect.right() - 16.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{}%", (self.volume * 100.0).round() as i32), bold(13.6), egui::Color32::WHITE);
                let (sx0, sx1) = (mc.x + 20.0 + 12.0, rect.right() - 16.0 - nw - 12.0);
                let hit = egui::Rect::from_min_max(egui::pos2(sx0 - 3.0, rect.center().y - 20.0), egui::pos2(sx1 + 3.0, rect.center().y + 20.0));
                let resp = ui.interact(hit, egui::Id::new("mvol"), egui::Sense::click_and_drag());
                if resp.dragged() || resp.drag_started() || resp.clicked() {
                    if let Some(pp) = resp.interact_pointer_pos() {
                        vol_new = Some(((pp.x - sx0 - 3.0) / (sx1 - sx0 - 6.0)).clamp(0.0, 1.0));
                    }
                }
                if let Some(v) = vol_new {
                    self.volume = v;
                    if v > 0.0 {
                        self.vol_before = v;
                    }
                    if let Some(e) = &self.engine {
                        e.set_volume(v);
                    }
                    self.put_volume(v);
                }
                // track 16 px, accent fill, rest #4d4d4d; thumb 6 x 36 with a 4 px ring in the pop-up colour
                let track = egui::Rect::from_center_size(egui::pos2((sx0 + sx1) / 2.0, rect.center().y), egui::vec2(sx1 - sx0, 16.0));
                ui.painter().rect_filled(track, 8.0, egui::Color32::from_gray(77));
                let tx = sx0 + 3.0 + (sx1 - sx0 - 6.0) * self.volume.clamp(0.0, 1.0);
                let fill = egui::Rect::from_min_max(track.min, egui::pos2(tx, track.max.y));
                ui.painter().rect_filled(fill, 8.0, ac);
                let thumb = egui::Rect::from_center_size(egui::pos2(tx, rect.center().y), egui::vec2(6.0, 36.0));
                ui.painter().rect_filled(thumb.expand(4.0), 7.0, egui::Color32::from_gray(40));
                ui.painter().rect_filled(thumb, 3.0, egui::Color32::WHITE);
                rect
            });
            let r = area.inner;
            let (pressed, pp) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
            if pressed {
                if let Some(pp) = pp {
                    if !r.contains(pp) && !self.mvb_rect.contains(pp) {
                        self.mv_open = false;
                    }
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.mv_open = false;
            }
        }
    }

    /// Desktop player bar (94 px).
    fn bar_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32, bar_col: egui::Color32) {
        egui::Panel::bottom("player").exact_size(94.0).frame(egui::Frame::NONE).show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, bar_col);
            let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
            let full = ui.max_rect();
            self.bar_rect = full;
            let (playing, dur, shown) = self.bar_times(&cur_song);
            self.bar_left(ui, ctx, now, full, &cur_song);
            self.bar_centre(ui, ctx, now, ac, full, playing, dur, shown);
            self.bar_right(ui, ctx, now, ac, full, &cur_song);
        });
    }

    /// Left third of the bottom bar: cover, title, artist / album links, right-click menu.
    fn bar_left(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, full: egui::Rect, cur_song: &Option<Arc<Song>>) {
        let top = full.top();
        let weak = MUTED;
        let lr = egui::Rect::from_min_size(egui::pos2(full.left() + 12.0, top + 19.0), egui::vec2(56.0, 56.0));
        ui.painter().rect_filled(lr, 4.0, egui::Color32::from_gray(38));
        if let Some(s) = cur_song {
            if let Some(t) = art_of(&self.art, s, false) {
                egui::Image::new((t.id(), lr.size())).corner_radius(4.0).paint_at(ui, lr);
            }
        }
        let tx = lr.right() + 12.0;
        // HTML #bar grid 1fr 2fr 1fr, padding 12, gap 12: the title may use the left column only, then it ends with an ellipsis
        let fr = (full.width() - 48.0) / 4.0;
        let clip = egui::Rect::from_min_max(egui::pos2(tx, top), egui::pos2((full.left() + 12.0 + fr).max(tx + 40.0), top + 94.0));
        let p = ui.painter().with_clip_rect(clip);
        match cur_song {
            Some(s) => {
                let g = lay_ell(&p, &s.title, &semibold(16.0), egui::Color32::WHITE, clip.width());
                p.galley(egui::pos2(tx, lr.center().y - 7.5 - g.size().y / 2.0), g, egui::Color32::WHITE);
            }
            None => {
                p.text(egui::pos2(tx, lr.center().y), egui::Align2::LEFT_CENTER, "Nothing playing", egui::FontId::proportional(14.0), weak);
            }
        }

        // right-click on the song in the bar: the same menu (HTML #mini contextmenu)
        if let Some(s) = cur_song.as_ref() {
            let mr = egui::Rect::from_min_max(lr.min, egui::pos2(clip.right(), lr.bottom()));
            let mini = ui.interact(mr, ui.make_persistent_id("mini_ctx"), egui::Sense::click());
            let mut act: Option<u8> = None;
            // R236: the pin / favourite / art lookups run only while the menu is open
            mini.context_menu(|ui| {
                let pinned = self.pins.contains(&format!("t:{}", s.path));
                let fav = self.favs.contains(&s.path);
                let has_art = art_of(&self.art, s, false).is_some();
                act = cur_menu(ui, pinned, fav, has_art);
            });
            if act.is_some() {
                let path = s.path.clone();
                self.cur_menu_act(ctx, act, &path);
            }
            // artist / album links (HTML #ms): after the song's hit area so they get the click
            if let Some((t, n)) = tag_line(ui, "ms_tag", s, egui::pos2(tx, lr.center().y + 10.0), egui::FontId::proportional(12.8), weak, clip, true) {
                self.open_tag(t, &n, now);
            }
        }
    }

    /// Middle third of the bottom bar: transport buttons, times and seek bar.
    fn bar_centre(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32, full: egui::Rect, playing: bool, dur: f64, shown: f64) {
        let (cx, top) = (full.center().x, full.top());
        let none = egui::Color32::TRANSPARENT;
        let ink = MUTED;
        let weak = MUTED;
        let by = top + 34.0; // HTML: 44 buttons at y12, play 48 at y10 -> centre 34
        if icon_at(ui, egui::pos2(cx - 126.0, by), 44.0, "svg:shuf", false, none, if self.shuffle { ac } else { ink }, "Shuffle").clicked() {
            self.toggle_shuffle();
        }
        if icon_at(ui, egui::pos2(cx - 64.0, by), 44.0, "svg:prev", true, none, ink, "Previous (P)").clicked() {
            self.prev();
        }
        let (pfs, pfb) = self.play_fx.update(playing, ui.input(|i| i.time));
        if pfb {
            rp(ui.ctx());
        }
        if icon_at_sz(ui, egui::pos2(cx, by), 48.0 * pfs, 26.0 * pfs, if playing { "svg:pause" } else { "svg:play" }, true, egui::Color32::WHITE, egui::Color32::BLACK, "Play / pause (Space)").clicked() {
            self.toggle_play();
        }
        if icon_at(ui, egui::pos2(cx + 64.0, by), 44.0, "svg:next", true, none, ink, "Next (N)").clicked() {
            self.next(false);
        }
        let (ricon, rink, rtip) = match self.repeat {
            Repeat::Off => ("svg:rep", ink, "Repeat: off"),
            Repeat::All => ("svg:rep", ac, "Repeat: all"),
            Repeat::One => ("svg:rep1", ac, "Repeat: one"),
        };
        if icon_at(ui, egui::pos2(cx + 126.0, by), 44.0, ricon, false, none, rink, rtip).clicked() {
            self.cycle_repeat();
        }
        if self.shuffle {
            ui.painter().circle_filled(egui::pos2(cx - 126.0, by + 19.0), 2.0, ac);
        }
        if self.repeat != Repeat::Off {
            ui.painter().circle_filled(egui::pos2(cx + 126.0, by + 19.0), 2.0, ac);
        }
        let half = (full.width() * 0.25 - 12.0).clamp(110.0, 300.0);
        let sy = top + 74.0; // HTML #sqw y58..90
        let sr = egui::Rect::from_min_max(egui::pos2(cx - half + 34.0, sy - 16.0), egui::pos2(cx + half - 34.0, sy + 16.0)); // #sqw 32 px high
        ui.painter().text(egui::pos2(cx - half, sy), egui::Align2::LEFT_CENTER, fmt_time(shown), egui::FontId::proportional(12.0), weak);
        ui.painter().text(egui::pos2(cx + half, sy), egui::Align2::RIGHT_CENTER, fmt_time(dur), egui::FontId::proportional(12.0), weak);
        self.bar_seek(ui, ctx, sr, shown, dur, playing, now, ac);
    }

    /// Right third of the bottom bar: volume, mute, show in queue / Directory, add to playlist.
    fn bar_right(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32, full: egui::Rect, cur_song: &Option<Arc<Song>>) {
        let top = full.top();
        let none = egui::Color32::TRANSPARENT;
        let ink = MUTED;
        let fr = (full.width() - 48.0) / 4.0;
        let right = full.right() - 12.0;
        let hot = ctx.animate_bool_with_time(egui::Id::new("volp_hot"), now < self.vhud_t + 0.9, 0.15); // #volp.hot: green while it changes (.15 s)
        let volp_col = egui::Color32::from_rgb(
            (MUTED.r() as f32 + (ACCENT.r() as f32 - MUTED.r() as f32) * hot) as u8,
            (MUTED.g() as f32 + (ACCENT.g() as f32 - MUTED.g() as f32) * hot) as u8,
            (MUTED.b() as f32 + (ACCENT.b() as f32 - MUTED.b() as f32) * hot) as u8,
        );
        ui.painter().text(egui::pos2(right, top + 47.0), egui::Align2::RIGHT_CENTER, format!("{}%", (self.volume * 100.0).round() as i32), bold(12.8), volp_col);
        let sw = (fr - 235.5).clamp(40.0, 110.0); // HTML #vol: flex 1, max 110; the three buttons on its left (Show in queue, Show in Directory tab, Add to playlist) take the space first
        let vr = egui::Rect::from_min_max(egui::pos2(right - 37.5 - sw, top + 39.0), egui::pos2(right - 37.5, top + 55.0));
        let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
        if icon_at(ui, egui::pos2(vr.left() - 21.0, top + 47.0), 44.0, vicon, false, none, ink, "Mute").clicked() {
            if self.volume > 0.0 {
                self.vol_before = self.volume;
                self.volume = 0.0;
            } else {
                self.volume = self.vol_before.max(0.1);
            }
            if let Some(e) = &self.engine {
                e.set_volume(self.volume);
            }
            self.put_volume(self.volume);
        }
        // HTML #addpl (44 px button, gap 8, left of the speaker) and, to its left, "Show in Directory tab" (the exe's own button)
        let (pl_c, dir_c, q_c) = (egui::pos2(vr.left() - 64.0, top + 47.0), egui::pos2(vr.left() - 116.0, top + 47.0), egui::pos2(vr.left() - 168.0, top + 47.0));
        if icon_at(ui, q_c, 44.0, ph::QUEUE, false, none, ink, "Show in queue").clicked() {
            self.show_in_queue();
        }
        if icon_at(ui, dir_c, 44.0, ph::FOLDER, false, none, ink, "Show in Directory tab").clicked() {
            match cur_song {
                Some(s) => {
                    let path = s.path.clone();
                    self.loc_action(ctx, 1, &path);
                }
                None => self.say("Play a song first"),
            }
        }
        if icon_at(ui, pl_c, 44.0, ph::LIST_PLUS, false, none, ink, "Add to playlist").clicked() {
            match cur_song {
                Some(s) => self.pl_open_up(vec![s.clone()], egui::pos2(pl_c.x + 22.0, pl_c.y - 22.0 - 4.0)),
                None => self.say("Play a song first"),
            }
        }
        let (vv, _) = bar(ui, "vol", vr, self.volume as f64, 1.0, true, ac);
        if let Some(v) = vv {
            self.volume = v as f32;
            if let Some(e) = &self.engine {
                e.set_volume(self.volume);
            }
            self.put_volume(self.volume);
            self.vhud_t = now; // the pop-up also shows while the slider is dragged
        }
    }
}
