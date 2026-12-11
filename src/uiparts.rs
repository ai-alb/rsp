// Moved out of `fn ui` in app.rs in v4.9 (split): self-contained blocks as methods. Same lines, no behaviour change meant.
impl App {
    fn back_focus_apply(&mut self) {
        if let Some(p) = self.back_focus.take() {
            // Back / H: the folder just left gets the focus (the HTML only restores the scroll; user wants the focus on it)
            if let Some(i) = self.rows.iter().position(|r| matches!(r, Row::Folder(f) if f.path == p)) {
                let top = i as f32 * LIST_ROW_H;
                let off = self.lib_req.unwrap_or(self.lib_off);
                if top < off {
                    self.lib_req = Some(top);
                } else if top + LIST_ROW_H > off + self.lib_view_h {
                    self.lib_req = Some(top + LIST_ROW_H - self.lib_view_h);
                }
                self.kb = Some((KB_LIB, i, self.kb_key(KB_LIB)));
            }
        }
    }

    // Title strip: double-click maximises, drag moves the window.
    fn title_drag(&self, ui: &egui::Ui, ctx: &egui::Context) {
        let sr = ctx.content_rect();
        let strip = egui::Rect::from_min_size(sr.min, egui::vec2(sr.width(), TITLE_DRAG_H));
        let r = ui.interact(strip, egui::Id::new("title_drag"), egui::Sense::click_and_drag());
        if r.double_clicked() {
            let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            start_drag(&ctx);
        }
    }

    fn hl_tick(&mut self, ctx: &egui::Context, now: f64) {
        if let Some(p) = self.show_path.take() {
            if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(si) if self.songs[*si].path == p)) {
                self.lib_req = Some((ri as f32 * LIST_ROW_H - (self.lib_view_h - LIST_ROW_H) / 2.0).max(0.0));
                self.hl = Some((p, now));
            }
        }
        if self.hl.as_ref().is_some_and(|h| now - h.1 > 2.2) {
            self.hl = None;
        }
        if self.hl.is_some() {
            rp(&ctx);
        }
        if std::mem::take(&mut self.show_q) {
            self.q_hl = Some(now);
        }
        if self.q_hl.is_some_and(|t| now - t > 2.2) {
            self.q_hl = None;
        }
        if self.q_hl.is_some() {
            rp(&ctx);
        }
    }

    fn phone_mode(&mut self, total_w: f32) -> bool {
        // User decision 2026-12-06 (replaces the edge auto-hide): the three panes are used only when they can exist properly. Below
        // 860 px, or when library + queue (their saved widths) would leave the player less than PHONE_MIN_PLAYER px, the small layout is used.
        const PHONE_MIN_PLAYER: f32 = 400.0;
        let phone = {
            let lib_saved = self.pane_sw.unwrap_or(360.0).clamp(240.0, (total_w - 120.0).max(240.0));
            let rest = total_w - lib_saved;
            let qmin = 320.0f32.min(rest * 0.6);
            let pmin = 200.0f32.min(rest * 0.4);
            let q_def = (rest * 0.34).clamp(560.0, 620.0).min((rest - 260.0).max(qmin));
            let q_saved = self.pane_np.unwrap_or(q_def).clamp(qmin, (rest - pmin).max(qmin));
            total_w < 860.0 || total_w - lib_saved - q_saved < PHONE_MIN_PLAYER
        };
        self.is_phone = phone;
        // crossing the line: to the small layout always show Now Playing, back to the normal layout always the three panes (lyrics off)
        if self.was_phone.is_some_and(|w| w != phone) {
            if phone {
                self.pview = 1;
            } else {
                self.ly.pane_lyrics = false;
                self.ly.over = None;
            }
        }
        self.was_phone = Some(phone);
        if phone {
            if !self.view_init && !self.queue.is_empty() {
                self.pview = 1; // a restored song shows the player (HTML 4419)
            }
            if self.want_np {
                self.pview = 1; // started from the library: show the player (HTML playFrom)
            }
            self.th_open = false;
        } else {
            self.mv_open = false;
        }
        self.want_np = false;
        if !self.queue.is_empty() {
            self.view_init = true;
        }
        phone
    }

    fn theme_pill(&mut self, ctx: &egui::Context, ac: egui::Color32) -> f32 {
        let sr = ctx.content_rect();
        let words = !self.compact;
        let tw = if words { ctx.fonts_mut(|f| f.layout_no_wrap("Theme".into(), egui::FontId::proportional(14.0), egui::Color32::WHITE).size().x.ceil()) } else { 0.0 };
        let bw = if words { 12.0 + 16.0 + 6.0 + tw + 12.0 } else { 32.0 };
        let pos = egui::pos2(sr.right() - WIN_BTNS_W - 8.0 - bw, 10.0);
        let on = self.th_open;
        let area = egui::Area::new(egui::Id::new("theme_pill")).order(egui::Order::Foreground).fixed_pos(pos).show(&ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(bw, 32.0), egui::Sense::click());
            let (fill, ink) = if on { (egui::Color32::WHITE, egui::Color32::BLACK) } else { (egui::Color32::from_black_alpha(115), egui::Color32::WHITE) };
            ui.painter().rect_filled(r, 16.0, fill);
            if resp.hovered() {
                ui.painter().rect_stroke(r, 16.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Inside);
            }
            let ic_x = if words { r.left() + 20.0 } else { r.center().x };
            icons::paint(ui.painter(), egui::pos2(ic_x, r.center().y), 16.0, "tint", ink);
            if words {
                ui.painter().text(egui::pos2(r.left() + 34.0, r.center().y + PILL_NUDGE), egui::Align2::LEFT_CENTER, "Theme", egui::FontId::proportional(14.0), ink);
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip("Theme: tint, colours, gradient")
        });
        self.th_btn = area.response.rect;
        if area.inner.clicked() {
            self.th_open = !self.th_open;
        }
        let left = self.ly_switch(&ctx, pos.x - 8.0, ac);
        sr.right() - left + 8.0
    }

    #[allow(clippy::too_many_arguments)]
    fn splitters(&mut self, ui: &mut egui::Ui, lib_rect: egui::Rect, q_rect: egui::Rect, full_t: f32, lib_max: f32, qmin: f32, q_hi: f32) {
        let (full_top, full_bot) = (ui.max_rect().top(), ui.max_rect().bottom());
        let sp1 = egui::Rect::from_min_max(egui::pos2(lib_rect.right() - 5.0, full_top), egui::pos2(lib_rect.right() + 5.0, full_bot));
        let (x1, end1, dbl1) = split_handle(ui, "sp1", sp1);
        if let Some(x) = x1 {
            self.pane_sw = Some(x.round().clamp(240.0, lib_max));
        }
        if dbl1 {
            self.pane_sw = None;
            self.put("pane_sw", "");
        } else if end1 {
            if let Some(v) = self.pane_sw {
                self.put("pane_sw", &v.to_string());
            }
        }
        let sp2 = egui::Rect::from_min_max(egui::pos2(q_rect.left() - 5.0, q_rect.top()), egui::pos2(q_rect.left() + 5.0, q_rect.bottom()));
        let (x2, end2, dbl2) = if full_t > 0.0 { (None, false, false) } else { split_handle(ui, "sp2", sp2) };
        if let Some(x) = x2 {
            self.pane_np = Some((q_rect.right() - x).round().clamp(qmin, q_hi));
        }
        if dbl2 {
            self.pane_np = None;
            self.put("pane_qw", "");
        } else if end2 {
            if let Some(v) = self.pane_np {
                self.put("pane_qw", &v.to_string());
            }
        }
    }

    fn win_remember(&mut self, ctx: &egui::Context) {
        let (ir, mx, mn) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false))
        });
        if let (Some(r), false) = (ir, mn) {
            if r.width() >= 300.0 && r.height() >= 200.0 {
                let cur = if mx { (self.win_saved.0, self.win_saved.1, true) } else { ((r.width() * self.zoom).round(), (r.height() * self.zoom).round(), false) }; // logical pixels, as main.rs reads them
                let t = ctx.input(|i| i.time);
                if cur != self.win_seen {
                    self.win_seen = cur;
                    self.win_changed = t;
                }
                if self.win_seen != self.win_saved {
                    if t - self.win_changed > 0.6 {
                        self.win_saved = self.win_seen;
                        self.put("win", &format!("{},{},{}", cur.0, cur.1, if cur.2 { 1 } else { 0 }));
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(700));
                    }
                }
            }
        }
    }

    fn vol_wheel(&mut self, ui: &egui::Ui, ctx: &egui::Context) {
        let (now_s, hover) = ui.input(|i| (i.time, i.pointer.hover_pos()));
        // not while a dialog (shortcuts list, lyrics pick / edit / ask) is open: its wheel belongs to the dialog
        let modal = self.help_open || self.lyp.is_some() || self.lyed.is_some() || self.ly_ask.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some() || self.tf.is_some();
        if let Some(pp) = hover.filter(|_| !modal) {
            if (self.bar_rect.contains(pp) && !self.seek_rect.contains(pp)) || self.np_rect.contains(pp) {
                // the wheel events only, and only over these areas: no copy of every event (a pasted text too) in every frame
                let events: Vec<egui::Event> = ui.input(|i| i.events.iter().filter(|e| matches!(e, egui::Event::MouseWheel { .. })).cloned().collect());
                for ev in events {
                    let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev else { continue };
                    if delta.y == 0.0 {
                        continue;
                    }
                    let px = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => 100.0,
                        egui::MouseWheelUnit::Page => 400.0,
                    };
                    // egui: up = positive; HTML raw: down = positive. Wheel = 1 % per notch; Ctrl = 5 % per notch, no speed-up (user)
                    let dv = if modifiers.ctrl { delta.y * px / 100.0 * 0.05 } else { self.volw.step(-delta.y * px, now_s * 1000.0) };
                    let v = (self.volume + dv).clamp(0.0, 1.0);
                    self.volume = v;
                    if v > 0.0 {
                        self.vol_before = v;
                    }
                    if let Some(e) = &self.engine {
                        e.set_volume(v);
                    }
                    self.put_volume(v);
                    self.vhud_t = now_s;
                }
            }
        }
        {
            let show = now_s < self.vhud_t + 0.9;
            let icon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume <= 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
            crate::fx::vhud(&ctx, show, self.volume, icon.strip_prefix("svg:").unwrap_or(icon), self.viz_rect, ctx.content_rect());
            if show || now_s < self.vhud_t + 1.2 {
                rp(&ctx);
            }
        }
        if let Some(f) = self.fav_fx {
            if !crate::fx::draw_fav(&ctx, &f, now_s) && now_s - f.start > 1.1 {
                self.fav_fx = None;
            }
        }
    }
}
