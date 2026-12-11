// Theme panel (HTML #thp). Included in app.rs.
// Measured in the HTML: 310 wide, top 52, right 14, padding 14, radius 8, grid gap 12, text 13.6, header 16 bold,
// section label 11.52 uppercase (+.07em) over a 1 px #3a3a3a line with 4 px padding, label row 16 + gap 6 + range 4,
// select 34 high (chip bg, radius 4), seg buttons 27 high, colour swatch 44 x 26. Background = the Lyrics/Queue pane gradient.

const TH_W: f32 = 282.0; // content width (310 - 2 x 14)
const TH_CHIP: egui::Color32 = egui::Color32::from_rgb(42, 42, 42);
const TH_G: egui::Color32 = egui::Color32::from_rgb(30, 215, 96); // --g (checkbox accent-color)

fn th_text(ui: &egui::Ui, at: egui::Pos2, al: egui::Align2, s: &str, f: egui::FontId, c: egui::Color32) -> egui::Rect {
    ui.painter().text(at, al, s, f, c)
}

/// .ths: line, then the uppercase label; `small` is the lower-case note after it (wraps like the HTML).
fn th_sec(ui: &mut egui::Ui, text: &str, small: &str) {
    ui.add_space(0.0);
    let (_, r) = ui.allocate_space(egui::vec2(TH_W, 1.0));
    ui.painter().rect_filled(r, 0.0, egui::Color32::from_rgb(58, 58, 58));
    ui.add_space(4.0);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = TH_W;
    job.append(&text.to_uppercase(), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.52), color: MUTED, extra_letter_spacing: 0.8, ..Default::default() });
    if !small.is_empty() {
        job.append(&format!(" {small}"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(9.6), color: MUTED, ..Default::default() });
    }
    ui.add(egui::Label::new(job));
}

/// Label row (muted) with the value (white) at the right, then a 4 px range with an always-visible thumb.
fn th_slider(ui: &mut egui::Ui, label: &str, v: &mut i32, lo: i32, hi: i32, st: i32, on: bool, ac: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(TH_W, 26.0), egui::Sense::hover());
    let dim = if on { 1.0 } else { 0.4 };
    th_text(ui, rect.left_top() + egui::vec2(0.0, 8.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.6), MUTED.gamma_multiply(dim));
    th_text(ui, rect.right_top() + egui::vec2(0.0, 8.0), egui::Align2::RIGHT_CENTER, &format!("{}%", v), egui::FontId::proportional(13.6), egui::Color32::WHITE.gamma_multiply(dim));
    let track = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - 4.0), egui::vec2(TH_W, 4.0));
    let hit = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + 14.0), rect.right_bottom() + egui::vec2(0.0, 6.0));
    let resp = ui.interact(hit, ui.make_persistent_id(("ths", label)), if on { egui::Sense::click_and_drag() } else { egui::Sense::hover() });
    let inner_l = track.left() + 6.0;
    let inner_w = track.width() - 12.0;
    if on && (resp.dragged() || resp.is_pointer_button_down_on()) {
        if let Some(p) = resp.interact_pointer_pos() {
            let f = ((p.x - inner_l) / inner_w).clamp(0.0, 1.0);
            let raw = lo as f32 + f * (hi - lo) as f32;
            *v = ((((raw - lo as f32) / st as f32).round() as i32) * st + lo).clamp(lo, hi);
        }
    }
    let f = (*v - lo) as f32 / (hi - lo) as f32;
    let x = inner_l + inner_w * f;
    let p = ui.painter();
    p.rect_filled(track, 2.0, egui::Color32::from_white_alpha(56).gamma_multiply(dim));
    p.rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(x, track.max.y)), 2.0, ac.gamma_multiply(dim));
    p.circle_filled(egui::pos2(x, track.center().y), 6.0, egui::Color32::WHITE.gamma_multiply(dim));
    if on {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

/// <select>: chip box, 34 high, radius 4, 13.6 white text, chevron at the right; the list is the dark menu.
fn th_select(ui: &mut egui::Ui, label: &str, items: &[&str], sel: &mut usize) {
    th_select_w(ui, label, items, sel, TH_W);
}

fn th_select_w(ui: &mut egui::Ui, label: &str, items: &[&str], sel: &mut usize, w: f32) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0; // label to box
        let (lr, _) = ui.allocate_exact_size(egui::vec2(w, 16.0), egui::Sense::hover());
        th_text(ui, lr.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.6), MUTED);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::click());
        let fill = if resp.hovered() { egui::Color32::from_rgb(52, 52, 52) } else { TH_CHIP };
        ui.painter().rect_filled(rect, 4.0, fill);
        th_text(ui, rect.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, items[(*sel).min(items.len() - 1)], egui::FontId::proportional(13.6), egui::Color32::WHITE);
        paint_glyph(ui.painter(), egui::pos2(rect.right() - 16.0, rect.center().y), ph::CARET_DOWN, 14.0, false, egui::Color32::WHITE);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::menu(&resp).align(egui::RectAlign::BOTTOM_START).gap(2.0).show(|ui| {
            menu_style(ui, w);
            for (i, it) in items.iter().enumerate() {
                if mitem(ui, None, it, i == *sel).clicked() {
                    *sel = i;
                    ui.close();
                }
            }
        });
    });
}

/// <input type=checkbox> (accent-color --g, 16 px) with its wrapping text (white).
fn th_check(ui: &mut egui::Ui, text: &str, v: &mut bool, on: bool) {
    th_check_w(ui, text, v, on, TH_W);
}

fn th_check_w(ui: &mut egui::Ui, text: &str, v: &mut bool, on: bool, w: f32) {
    let gal = ui.painter().layout(text.to_string(), egui::FontId::proportional(13.6), egui::Color32::WHITE, w - 24.0);
    let h = gal.size().y.max(16.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), if on { egui::Sense::click() } else { egui::Sense::hover() });
    if on && resp.clicked() {
        *v = !*v;
    }
    let dim = if on { 1.0 } else { 0.4 };
    let line_h = gal.size().y / gal.rows.len().max(1) as f32;
    let b = egui::Rect::from_min_size(rect.left_top() + egui::vec2(0.0, ((line_h - 16.0) / 2.0).max(0.0)), egui::vec2(16.0, 16.0));
    if *v {
        ui.painter().rect_filled(b, 3.0, TH_G.gamma_multiply(dim));
        paint_glyph(ui.painter(), b.center(), ph::CHECK, 14.0, false, egui::Color32::BLACK.gamma_multiply(dim));
    } else {
        ui.painter().rect_stroke(b, 3.0, egui::Stroke::new(1.5, egui::Color32::from_gray(150).gamma_multiply(dim)), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.left_top() + egui::vec2(24.0, 0.0), gal, egui::Color32::WHITE.gamma_multiply(dim));
    if on {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

/// Colour row: muted label on the left, 44 x 26 swatch on the right.
fn th_colour(ui: &mut egui::Ui, label: &str, c: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        ui.set_height(26.0);
        ui.spacing_mut().interact_size = egui::vec2(44.0, 26.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(egui::RichText::new(label).size(13.6).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.color_edit_button_srgb(c);
        });
    });
}

/// .pill / .seg button: returns the click.
fn th_pill(ui: &mut egui::Ui, text: &str, w: Option<f32>, chip: bool) -> egui::Response {
    let f = semibold(12.8);
    let g = ui.painter().layout_no_wrap(text.to_string(), f.clone(), egui::Color32::WHITE);
    let size = egui::vec2(w.unwrap_or(g.size().x + 26.0), if chip { 27.0 } else { 25.0 });
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if chip {
        ui.painter().rect_filled(rect, 999.0, if resp.hovered() { egui::Color32::from_rgb(58, 58, 58) } else { TH_CHIP });
    } else {
        ui.painter().rect_stroke(rect, 999.0, egui::Stroke::new(1.0, if resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_rgb(106, 106, 106) }), egui::StrokeKind::Inside);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, if chip { egui::FontId::proportional(12.8) } else { f }, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    /// Theme panel (#thp): every change is stored and re-picks the cover colour.
    fn theme_panel(&mut self, ctx: &egui::Context, bg_a: egui::Color32, bg_b: egui::Color32, ac: egui::Color32) {
        if !self.th_open {
            return;
        }
        let white = egui::Color32::WHITE;
        let mut t = self.th.clone();
        let sr = ctx.content_rect();
        let flat = t.flat();
        let mut act = 0; // 1 export, 2 import
        let area = egui::Area::new(egui::Id::new("theme_panel")).order(egui::Order::Foreground).fixed_pos(egui::pos2(sr.right() - 14.0 - 310.0, 52.0)).show(ctx, |ui| {
            let shadow = egui::epaint::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) };
            egui::Frame::NONE.fill(egui::Color32::TRANSPARENT).shadow(shadow).corner_radius(8.0).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                ui.set_width(TH_W);
                let bg_slot = ui.painter().add(egui::Shape::Noop);
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.visuals_mut().selection.bg_fill = ac;
                // HTML max-height calc(100vh - 70px): the panel takes that height whenever the content is taller
                let max_h = (sr.height() - 70.0 - 28.0).max(120.0);
                egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(max_h).min_scrolled_height(max_h).show(ui, |ui| {
                    ui.set_width(TH_W);
                    ui.horizontal(|ui| {
                        ui.set_height(25.0);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(120.0, 25.0), egui::Sense::hover());
                        th_text(ui, r.left_center(), egui::Align2::LEFT_CENTER, "Theme", bold(16.0), white);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if th_pill(ui, "Reset", None, false).clicked() {
                                t = theme::Theme::default();
                            }
                        });
                    });
                    th_sec(ui, "Cover colour amount", "(the rest is the shade colour)");
                    let mut all = (t.tt.iter().sum::<i32>() as f32 / 4.0).round() as i32;
                    let all0 = all;
                    th_slider(ui, "All panes", &mut all, 0, 100, 1, true, ac);
                    if all != all0 {
                        t.tt = [all; 4];
                    }
                    for (i, name) in ["Now Playing", "Lyrics / Queue", "Library", "Bottom bar"].iter().enumerate() {
                        th_slider(ui, name, &mut t.tt[i], 0, 100, 1, true, ac);
                    }
                    th_colour(ui, "Shade colour", &mut t.shade);
                    th_sec(ui, "Colour from the cover", "");
                    let names: Vec<&str> = theme::ALGOS.iter().map(|a| a.1).collect();
                    th_select(ui, "Algorithm", &names, &mut t.algo);
                    if theme::ALGOS[t.algo].0 == "fixed" {
                        th_colour(ui, "Fixed colour", &mut t.fixed);
                    }
                    th_check(ui, "Two-colour gradient (second cover colour at the bottom)", &mut t.two, !flat);
                    th_slider(ui, "Saturation", &mut t.sat, 0, 150, 5, true, ac);
                    th_slider(ui, "Brightness", &mut t.br, 50, 150, 5, true, ac);
                    th_slider(ui, "Bottom fade", &mut t.fade, 10, 100, 5, !flat, ac);
                    let dirs: Vec<&str> = theme::DIRS.iter().map(|a| a.1).collect();
                    th_select(ui, "Gradient direction", &dirs, &mut t.dir);
                    let mut acc = if t.acc_cover { 0 } else { 1 };
                    th_select(ui, "Accent colour", &["Follows the cover", "Spotify green"], &mut acc);
                    t.acc_cover = acc == 0;
                    th_sec(ui, "Theme file", "");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if th_pill(ui, "Export", Some(138.0), true).clicked() {
                            act = 1;
                        }
                        if th_pill(ui, "Import", Some(138.0), true).clicked() {
                            act = 2;
                        }
                    });
                    ui.add(egui::Label::new(egui::RichText::new("Saved automatically on this computer.").size(11.3).color(MUTED)));
                });
                let r = ui.min_rect().expand2(egui::vec2(14.0, 14.0));
                ui.painter().set(bg_slot, theme::grad_shape(r, bg_a, bg_b, &self.th));
            });
        });
        // close: Escape, or a press outside the panel and its button
        let (esc, pressed, pos) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed(), i.pointer.interact_pos()));
        if esc || (pressed && pos.map_or(false, |p| !area.response.rect.contains(p) && !self.th_btn.contains(p))) {
            if !egui::Popup::is_any_open(ctx) {
                self.th_open = false;
            }
        }
        if act == 1 {
            let json = t.to_json();
            let ask = || rfd::FileDialog::new().set_file_name("theme.json").add_filter("Theme file", &["json"]).save_file();
            self.dialog_open(ctx, ask, move |app, _, p| match std::fs::write(&p, json) {
                Ok(()) => app.say("Theme exported"),
                Err(e) => app.say(&format!("Could not save the theme file: {e}")),
            });
        } else if act == 2 {
            let ask = || rfd::FileDialog::new().add_filter("Theme file", &["json"]).pick_file();
            self.dialog_open(ctx, ask, |app, ctx, p| match std::fs::read_to_string(&p).ok().and_then(|s| theme::Theme::from_json(&s)) {
                Some(n) => {
                    app.th_set(ctx, n);
                    app.say("Theme imported");
                }
                None => app.say("That file is not a theme file"),
            });
        }
        self.th_set(ctx, t);
    }

    /// Takes `t` as the theme (saved, cover colour picked again) when it differs from the one in use.
    fn th_set(&mut self, ctx: &egui::Context, t: theme::Theme) {
        if t != self.th {
            self.put("theme", &t.to_string());
            self.th = t;
            self.tint_ready = false; // re-pick the cover colour with the new settings
            ctx.request_repaint();
        }
    }
}
