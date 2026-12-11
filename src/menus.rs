// HTML-style menu items, chips and the current-song menu. Split out of widgets.rs in v1.9zza, no change (same module scope via `include!`).
// ---- HTML-style menus (#menu: bg #282828, radius 6, padding 4; item 10x12, radius 3, gap 12, .9rem, hover #3e3e3e) ----
fn menu_style(ui: &mut egui::Ui, min_w: f32) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    // popups hand out the whole window width as "available": fix the width, the HTML box shrinks to its content (min 190)
    ui.set_width(min_w);
}

/// Menu row: optional 18 px icon (#b3b3b3), label, green check mark on the right when `checked`, optional trailing icon button.
fn mitem_x(ui: &mut egui::Ui, icon: Option<&str>, label: &str, checked: bool, trail: Option<&str>) -> (egui::Response, bool) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let cy = rect.center().y;
    if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, egui::Color32::from_rgb(62, 62, 62));
    }
    let mut tx = rect.left() + 12.0;
    if let Some(ic) = icon {
        paint_glyph(ui.painter(), egui::pos2(tx + 9.0, cy), ic, 18.0, false, if checked { ACCENT } else { MUTED });
        tx += 30.0;
    }
    let right_pad = if trail.is_some() { 44.0 } else if checked { 36.0 } else { 12.0 };
    let clip = egui::Rect::from_min_max(egui::pos2(tx, rect.top()), egui::pos2(rect.right() - right_pad, rect.bottom()));
    let lc = if checked { ACCENT } else { egui::Color32::WHITE };
    let lg = lay_ell(ui.painter(), label, &egui::FontId::proportional(14.4), lc, clip.width());
    ui.painter().galley(egui::pos2(tx, cy - lg.size().y / 2.0), lg, lc);
    if checked {
        paint_glyph(ui.painter(), egui::pos2(rect.right() - 22.0, cy), ph::CHECK, 16.0, false, ACCENT);
    }
    let mut x_hit = false;
    if let Some(t) = trail {
        let r = egui::Rect::from_center_size(egui::pos2(rect.right() - 24.0, cy), egui::vec2(28.0, 28.0));
        let tr = ui.interact(r, resp.id.with("trail"), egui::Sense::click());
        if tr.hovered() {
            ui.painter().circle_filled(r.center(), 14.0, egui::Color32::from_rgb(74, 74, 74));
        }
        paint_glyph(ui.painter(), r.center(), t, 16.0, false, if tr.hovered() { egui::Color32::WHITE } else { MUTED });
        x_hit = tr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), x_hit)
}

fn mitem(ui: &mut egui::Ui, icon: Option<&str>, label: &str, checked: bool) -> egui::Response {
    mitem_x(ui, icon, label, checked, None).0
}

/// Section label: .72rem uppercase, letter-spacing .07em, #b3b3b3, padding 8 12 4.
fn mhead(ui: &mut egui::Ui, text: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::hover());
    let font = egui::FontId::new(11.5, egui::FontFamily::Name("semibold".into()));
    // R285: one galley for the whole header (letter spacing .8), not one per letter every frame
    let mut job = egui::text::LayoutJob::default();
    job.append(&text.to_uppercase(), 0.0, egui::TextFormat { font_id: font, color: MUTED, extra_letter_spacing: 0.8, ..Default::default() });
    let g = ui.painter().layout_job(job);
    let gh = g.size().y;
    ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.bottom() - 4.0 - gh), g, MUTED);
}

/// Divider: 1 px #3e3e3e with 4 px above and below.
fn msep(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, egui::Color32::from_rgb(62, 62, 62));
    ui.add_space(4.0);
}

/// Pill with an icon (library tabs). `primary` = the white selected look, otherwise a green icon.
fn chip(ui: &mut egui::Ui, icon: &str, on: bool, primary: bool, tip: &str, words: bool) -> bool {
    let w = if words { word_w(ui, tip) + 24.0 } else { 40.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with(("chip", icon)), egui::Sense::click());
    let (bg, ink) = if on && primary {
        (egui::Color32::WHITE, egui::Color32::BLACK)
    } else if on {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), ACCENT)
    } else {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), egui::Color32::WHITE)
    };
    ui.painter().rect_filled(rect, 16.0, bg);
    if words {
        ui.painter().text(rect.center() + egui::vec2(0.0, PILL_NUDGE), egui::Align2::CENTER_CENTER, tip, egui::FontId::proportional(14.0), ink);
    } else {
        paint_glyph(ui.painter(), rect.center(), icon, 18.0, false, ink);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip).clicked()
}

fn word_w(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0), egui::Color32::WHITE).size().x.ceil()
}

/// HTML #morebtn in compact mode: an icon (dots, or the chosen list's) and a chevron, no words; 62 x 32.
/// White while one of its lists is open; the chevron points up while the menu is open.
fn more_chip(ui: &mut egui::Ui, on: bool, label: &str, icon: &str, words: bool) -> egui::Response {
    let w = if words { word_w(ui, label) + 12.0 + 6.0 + 14.0 + 12.0 } else { 62.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with("morechip"), egui::Sense::click());
    let (bg, ink) = if on {
        (egui::Color32::WHITE, egui::Color32::BLACK)
    } else {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), egui::Color32::WHITE)
    };
    ui.painter().rect_filled(rect, 16.0, bg);
    if words {
        ui.painter().text(egui::pos2(rect.left() + 12.0, rect.center().y + PILL_NUDGE), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), ink);
    } else {
        paint_glyph(ui.painter(), egui::pos2(rect.left() + 22.0, rect.center().y), icon, 18.0, false, ink);
    }
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let chev = if words { rect.right() - 19.0 } else { rect.left() + 42.0 };
    paint_glyph(ui.painter(), egui::pos2(chev, rect.center().y), if open { ph::CARET_UP } else { "svg:down" }, 14.0, false, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(label)
}

/// Menu of the playing song (HTML cmMode 'cur': right-click on the Now Playing pane / the song in the player bar).
/// Returns the chosen action: 0 pin / unpin, 1 favourite, 3 open album art, 4 open file location, 5 open album art with a program chosen now, 6 song details, 7 show lyrics / queue, 8 change album art, 9 edit tags.
fn cur_menu(ui: &mut egui::Ui, pinned: bool, fav: bool, has_art: bool) -> Option<u8> {
    menu_style(ui, 210.0);
    let mut act = None;
    if mitem(ui, Some(ph::PIN), if pinned { "Unpin song" } else { "Pin song" }, false).clicked() {
        act = Some(0);
        ui.close();
    }
    if mitem(ui, Some(if fav { ph::HEART_FILL } else { ph::HEART }), if fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
        act = Some(1);
        ui.close();
    }
    let ly_on = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("ly_shown"))).unwrap_or(false);
    if mitem(ui, Some(if ly_on { ph::QUEUE } else { "svg:lyr" }), if ly_on { "Show queue" } else { "Show lyrics" }, false).clicked() {
        act = Some(7);
        ui.close();
    }
    msep(ui);
    if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
        act = Some(4);
        ui.close();
    }
    if has_art && mitem(ui, Some("svg:img"), "Open album art", false).clicked() {
        act = Some(3);
        ui.close();
    }
    if has_art && mitem(ui, Some("svg:img"), "Open album art with...", false).tip("Choose the program for this time only").clicked() {
        act = Some(5);
        ui.close();
    }
    if mitem(ui, Some("svg:img"), "Change album art...", false).clicked() {
        act = Some(8);
        ui.close();
    }
    if mitem(ui, Some("svg:edit"), "Edit tags...", false).clicked() {
        act = Some(9);
        ui.close();
    }
    msep(ui);
    if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
        act = Some(6);
        ui.close();
    }
    act
}
