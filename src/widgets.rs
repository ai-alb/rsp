// Moved out of app.rs in v1.9zr, no change (same module scope via `include!`).
/// Pane content in a child of fixed size. An egui panel grows to whatever its content allocates, so a row that is a few
/// pixels too wide would widen the pane every frame; here the pane only ever reports its own rect and the content is clipped.
fn contained(ui: &mut egui::Ui, m: egui::Margin, add: impl FnOnce(&mut egui::Ui)) {
    let full = ui.max_rect();
    let inner = egui::Rect::from_min_max(
        full.min + egui::vec2(f32::from(m.left), f32::from(m.top)),
        full.max - egui::vec2(f32::from(m.right), f32::from(m.bottom)),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    child.set_clip_rect(full.intersect(ui.clip_rect()));
    add(&mut child);
    ui.allocate_rect(full, egui::Sense::hover());
}

/// Header rescan button: like `circ`, the icon spins while a scan runs (HTML body.rescanning #rescan svg).
fn circ_spin(ui: &mut egui::Ui, tip: &str, spinning: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(r.center(), 16.0, egui::Color32::from_rgb(31, 31, 31));
    }
    let ink = if hov { egui::Color32::WHITE } else { MUTED };
    if spinning {
        icons::paint_rot(ui.painter(), r.center(), 20.0, "rescan", ink, icons::spin_angle(ui.ctx()));
    } else {
        icons::paint(ui.painter(), r.center(), 20.0, "rescan", ink);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip)
}

/// .circ: 32 px round button with a 20 px icon, hover bg #1f1f1f and white icon.
fn circ(ui: &mut egui::Ui, icon: &str, ink: egui::Color32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(r.center(), 16.0, egui::Color32::from_rgb(31, 31, 31));
    }
    paint_glyph(ui.painter(), r.center(), icon, 20.0, false, if hov { egui::Color32::WHITE } else { ink });
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// .circ toggle (HTML aria-pressed): accent icon with a 4 px dot under it while on.
fn circ_toggle(ui: &mut egui::Ui, icon: &str, on: bool, ac: egui::Color32, tip: &str) -> bool {
    let resp = circ(ui, icon, if on { ac } else { MUTED }, tip);
    if on {
        ui.painter().circle_filled(egui::pos2(resp.rect.center().x, resp.rect.center().y + 14.0), 2.0, ac);
    }
    resp.clicked()
}

/// Segoe UI's line box has more room above the capitals than below: words in pills are lifted to look centred.
const PILL_NUDGE: f32 = -1.5;
/// Room the window buttons take at the top right (3 x 32, gaps 2, right margin 8).
const WIN_BTNS_W: f32 = 108.0;
/// Phone bar: widest a control track gets (the 7-track grid is centred when the window is wider).
const PHONE_TRK_MAX: f32 = 84.0;
/// Height of the strip at the top that moves the window (empty places only).
const TITLE_DRAG_H: f32 = 44.0;

/// Minimise / maximise / close, drawn by the app (the window has no system title bar).
fn window_buttons(ctx: &egui::Context) {
    let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let sr = ctx.content_rect();
    let pos = egui::pos2(sr.right() - 8.0 - 100.0, 10.0);
    egui::Area::new(egui::Id::new("win_buttons")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(100.0, 32.0), egui::Sense::hover());
        for (n, tip) in ["Minimise", if maxed { "Restore" } else { "Maximise" }, "Close"].into_iter().enumerate() {
            let b = egui::Rect::from_min_size(egui::pos2(r.left() + n as f32 * 34.0, r.top()), egui::vec2(32.0, 32.0));
            let resp = ui.interact(b, ui.id().with(n), egui::Sense::click());
            let p = ui.painter();
            let hov = resp.hovered();
            let bg = match (hov, n) {
                (true, 2) => egui::Color32::from_rgb(196, 43, 28),
                (true, _) => egui::Color32::from_white_alpha(30),
                _ => egui::Color32::from_black_alpha(89),
            };
            p.circle_filled(b.center(), 16.0, bg);
            let c = b.center();
            let st = egui::Stroke::new(1.2, egui::Color32::WHITE);
            match n {
                0 => {
                    p.line_segment([c + egui::vec2(-5.0, 0.0), c + egui::vec2(5.0, 0.0)], st);
                }
                1 if maxed => {
                    p.rect_stroke(egui::Rect::from_center_size(c + egui::vec2(-1.0, 1.0), egui::vec2(8.0, 8.0)), 1.0, st, egui::StrokeKind::Middle);
                    p.line_segment([c + egui::vec2(-2.0, -5.0), c + egui::vec2(5.0, -5.0)], st);
                    p.line_segment([c + egui::vec2(5.0, -5.0), c + egui::vec2(5.0, 2.0)], st);
                }
                1 => {
                    p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)), 1.0, st, egui::StrokeKind::Middle);
                }
                _ => {
                    p.line_segment([c + egui::vec2(-4.5, -4.5), c + egui::vec2(4.5, 4.5)], st);
                    p.line_segment([c + egui::vec2(-4.5, 4.5), c + egui::vec2(4.5, -4.5)], st);
                }
            }
            if resp.tip(tip).clicked() {
                ctx.send_viewport_cmd(match n {
                    0 => egui::ViewportCommand::Minimized(true),
                    1 => egui::ViewportCommand::Maximized(!maxed),
                    _ => egui::ViewportCommand::Close,
                });
            }
        }
    });
}

/// Resizing by the window edges (without a system frame the app has to start it).
fn window_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    use egui::CursorIcon as C;
    let (pos, pressed, fixed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed(), i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)));
    let Some(p) = pos else { return };
    if fixed {
        return;
    }
    let r = ctx.content_rect();
    const E: f32 = 4.0;
    const K: f32 = 12.0; // corner reach
    let (l, rt, t, b) = (p.x <= r.left() + E, p.x >= r.right() - E, p.y <= r.top() + E, p.y >= r.bottom() - E);
    if !(l || rt || t || b) {
        return;
    }
    let (nl, nr, nt, nb) = (p.x <= r.left() + K, p.x >= r.right() - K, p.y <= r.top() + K, p.y >= r.bottom() - K);
    let (dir, cur) = if nt && nl {
        (D::NorthWest, C::ResizeNorthWest)
    } else if nt && nr {
        (D::NorthEast, C::ResizeNorthEast)
    } else if nb && nl {
        (D::SouthWest, C::ResizeSouthWest)
    } else if nb && nr {
        (D::SouthEast, C::ResizeSouthEast)
    } else if l {
        (D::West, C::ResizeWest)
    } else if rt {
        (D::East, C::ResizeEast)
    } else if t {
        (D::North, C::ResizeNorth)
    } else {
        (D::South, C::ResizeSouth)
    };
    ctx.set_cursor_icon(cur);
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// Row title in the current name mode (HTML rowTitle / qTitle).
fn shown_title(s: &Song, file: bool) -> String {
    if file {
        file_stem(&s.path)
    } else {
        crate::trans::shown(&s.title).into_owned()
    }
}

/// Paints the hover / playing background of a list row.
fn row_bg(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, playing: bool) {
    let _ = playing;
    if row_hovered(ui, rect, resp) {
        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgb(31, 31, 31));
    }
}

/// True while the pointer is over a list row, also while it is over the row's own "..." button (which sits on top of the row and takes the hover
/// from the row response). Never during a drag (queue reorder, scrollbar).
/// HTML `edgeScroll` (.sb): custom scroll bar. Strip 12 px (top/bottom 4 px inset), thumb 6 px green (9 px, --g2 on hover/drag, .12 s),
/// shown (.15 s fade) while scrolling or the pointer moves over the pane, hidden after 0.6 s; track click centres the thumb, thumb drags.
/// Returns the scroll offset the user asked for (apply it next frame with `vertical_scroll_offset`).
/// Splitter handle like the HTML `.split`: returns (pointer x while dragging, drag ended, double-clicked).
fn split_handle(ui: &mut egui::Ui, id: &'static str, rect: egui::Rect) -> (Option<f32>, bool, bool) {
    let r = ui.interact(rect, egui::Id::new(id), egui::Sense::click_and_drag());
    let on = r.hovered() || r.dragged();
    if on {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let t = ui.ctx().animate_bool_with_time(egui::Id::new((id, "glow")), on, 0.15);
    if t > 0.0 {
        let line = egui::Rect::from_min_max(egui::pos2(rect.center().x - 1.0, rect.top() + 8.0), egui::pos2(rect.center().x + 1.0, rect.bottom() - 8.0));
        ui.painter().rect_filled(line, 1.0, ACCENT.gamma_multiply(t));
    }
    let x = if r.dragged() { r.interact_pointer_pos().map(|p| p.x) } else { None };
    (x, r.drag_stopped(), r.double_clicked())
}

fn hsb(ui: &mut egui::Ui, key: &str, area: egui::Rect, content_h: f32, off: f32, right_gap: f32) -> Option<f32> {
    #[derive(Clone, Copy, Default)]
    struct St {
        t: f64,
        last: f32,
        drag: Option<(f32, f32)>,
    }
    let ch = area.height();
    if content_h <= ch + 1.0 || ch < 60.0 {
        return None;
    }
    let ctx = ui.ctx().clone();
    let id = ui.make_persistent_id(("hsb", key));
    let mut st: St = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let now = ctx.input(|i| i.time);
    let tr_top = area.top() + 4.0;
    let tr_h = ch - 8.0;
    let th_h = (tr_h * ch / content_h).round().max(36.0).min(tr_h);
    let span = (tr_h - th_h).max(1.0);
    let strip = egui::Rect::from_min_size(egui::pos2(area.right() - right_gap - 12.0, tr_top), egui::vec2(12.0, tr_h));
    let host = egui::Rect::from_min_max(area.min, egui::pos2(area.right() + right_gap, area.bottom()));
    let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO && i.pointer.hover_pos().is_some_and(|p| host.contains(p)));
    if (off - st.last).abs() > 0.5 || moved {
        st.t = now;
    }
    st.last = off;
    let on_strip = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| strip.contains(p)));
    let dragging = st.drag.is_some();
    let show = now - st.t < 0.6 || on_strip || dragging;
    let a = ctx.animate_bool_with_time(id.with("a"), show, 0.15);
    let mut want = None;
    if show {
        let r = ui.interact(strip, id.with("i"), egui::Sense::click_and_drag());
        let scroll_max = content_h - ch;
        if r.drag_started() || r.clicked() {
            if let Some(p) = r.interact_pointer_pos() {
                let th_top = tr_top + (span * (off / scroll_max).clamp(0.0, 1.0)).round();
                let mut s0 = off;
                if p.y < th_top || p.y > th_top + th_h {
                    s0 = ((p.y - tr_top - th_h / 2.0).clamp(0.0, span)) / span * scroll_max;
                    want = Some(s0);
                }
                if r.drag_started() {
                    st.drag = Some((p.y, s0));
                }
            }
        }
        if let (Some((y0, s0)), Some(p)) = (st.drag, r.interact_pointer_pos()) {
            if r.dragged() {
                let v = (s0 + (p.y - y0) * scroll_max / span).clamp(0.0, scroll_max);
                want = Some(v);
            }
        }
        if r.drag_stopped() || (!r.dragged() && st.drag.is_some() && !ctx.input(|i| i.pointer.any_down())) {
            st.drag = None;
            st.t = now;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    if a > 0.0 {
        let grow = ctx.animate_bool_with_time(id.with("g"), on_strip || dragging, 0.12);
        let w = 6.0 + 3.0 * grow;
        let gap = 3.0 - grow;
        let base = egui::Color32::from_rgb(30, 215, 96);
        let hot = egui::Color32::from_rgb(59, 228, 119);
        let col = base.lerp_to_gamma(hot, grow).gamma_multiply(a);
        let cur = want.unwrap_or(off);
        let th_top = tr_top + (span * (cur / (content_h - ch)).clamp(0.0, 1.0)).round();
        let tr = egui::Rect::from_min_size(egui::pos2(strip.right() - gap - w, th_top), egui::vec2(w, th_h));
        ui.painter().rect_filled(tr, 3.0, col);
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
    if want.is_some() {
        rp(&ctx);
    }
    want
}

fn row_hovered(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response) -> bool {
    if ui.ctx().dragged_id().is_some() {
        return false;
    }
    resp.hovered() || ui.rect_contains_pointer(rect.intersect(ui.clip_rect()))
}

/// Play / pause overlay on a row cover (HTML .pl: inset 0, rgba(0,0,0,.55), icon 22 white), shown while the row is hovered.
fn row_play_overlay(ui: &egui::Ui, rect: egui::Rect, thumb_x: f32, pause: bool) {
    let tr = egui::Rect::from_min_size(egui::pos2(rect.left() + thumb_x, rect.center().y - 24.0), egui::vec2(48.0, 48.0));
    ui.painter().rect_filled(tr, 4.0, egui::Color32::from_black_alpha(140));
    icons::paint(ui.painter(), tr.center(), 22.0, if pause { "pause" } else { "play" }, egui::Color32::WHITE);
}

/// True when the pointer is over the 48 px cover of a row (HTML `.lt`: the cover button; hover-capable devices only).
fn on_cover(ui: &egui::Ui, rect: egui::Rect, thumb_x: f32) -> bool {
    let tr = egui::Rect::from_min_size(egui::pos2(rect.left() + thumb_x, rect.center().y - 24.0), egui::vec2(48.0, 48.0));
    ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| tr.contains(p))
}

/// Equaliser of the playing row (HTML .eq: 3 bars 3 px wide, gap 2, 16 px high, --g, radius 1, scaleY from the bottom, right edge at the row's padding-right 44).
fn row_eq(ui: &egui::Ui, rect: egui::Rect, eq: &crate::eq::Eq) {
    row_eq_p(ui, rect, eq, 0.0);
}

/// Same, moved left by `extra` (folder rows with the rescan button: padding-right 78 instead of 44).
fn row_eq_p(ui: &egui::Ui, rect: egui::Rect, eq: &crate::eq::Eq, extra: f32) {
    let right = rect.right() - 52.0 - extra;
    let bottom = rect.center().y + 8.0;
    for k in 0..3 {
        let x = right - 13.0 + k as f32 * 5.0;
        let h = 16.0 * eq.scale(k);
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(x, bottom - h), egui::pos2(x + 3.0, bottom)), 1.0, ACCENT);
    }
}

/// "..." button of a library row (HTML .mb: 32 circle, right 6, icon 20, opacity 0 -> 1 on row hover .12 s, stays visible while its menu is open,
/// hover bg #2a2a2a + white). Returns its response; the caller attaches the menu with `Popup::menu`.
fn row_more(ui: &egui::Ui, rect: egui::Rect, id: impl std::hash::Hash + std::fmt::Debug + Copy, row_hov: bool) -> egui::Response {
    let mc = egui::pos2(rect.right() - 22.0, rect.center().y);
    let mr = egui::Rect::from_center_size(mc, egui::vec2(32.0, 32.0));
    let mresp = ui.interact(mr, ui.make_persistent_id(("rmore", id)), egui::Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&mresp));
    let ma = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("rmore_a", id)), row_hov || mresp.hovered() || open, 0.12);
    if ma > 0.0 {
        let hot = mresp.hovered();
        if hot {
            ui.painter().circle_filled(mc, 16.0, egui::Color32::from_rgb(42, 42, 42).gamma_multiply(ma));
        }
        icons::paint(ui.painter(), mc, 20.0, "more", (if hot { egui::Color32::WHITE } else { MUTED }).gamma_multiply(ma));
    }
    mresp
}

/// Rescan button of a folder row (HTML .rb: 32 circle, right 40, icon 18, opacity 0 -> 1 on row hover .12 s, hover bg #2a2a2a + white;
/// always visible and not clickable while a scan runs).
fn row_rb(ui: &egui::Ui, rect: egui::Rect, id: impl std::hash::Hash + std::fmt::Debug + Copy, row_hov: bool, scanning: bool) -> egui::Response {
    let c = egui::pos2(rect.right() - 56.0, rect.center().y);
    let r = egui::Rect::from_center_size(c, egui::vec2(32.0, 32.0));
    let resp = ui.interact(r, ui.make_persistent_id(("rrb", id)), if scanning { egui::Sense::hover() } else { egui::Sense::click() });
    let a = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("rrb_a", id)), row_hov || resp.hovered() || scanning, 0.12);
    if a > 0.0 {
        let hot = resp.hovered() && !scanning;
        if hot {
            ui.painter().circle_filled(c, 16.0, egui::Color32::from_rgb(42, 42, 42).gamma_multiply(a));
        }
        let ink = (if hot { egui::Color32::WHITE } else { MUTED }).gamma_multiply(a);
        if scanning {
            icons::paint_rot(ui.painter(), c, 18.0, "rescan", ink, icons::spin_angle(ui.ctx()));
        } else {
            icons::paint(ui.painter(), c, 18.0, "rescan", ink);
        }
    }
    if scanning { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip("Rescan this folder") }
}

/// HTML hl(): byte ranges of `text` that contain a typed word (case-insensitive, merged so overlaps never nest).
fn hl_ranges(text: &str, terms: &[String]) -> Vec<(usize, usize)> {
    if terms.is_empty() {
        return vec![];
    }
    let lo = text.to_lowercase();
    if lo.len() != text.len() {
        return vec![]; // odd case mapping: skip rather than misplace (like the HTML)
    }
    let mut r: Vec<(usize, usize)> = vec![];
    for w in terms.iter().filter(|w| !w.is_empty()) {
        let mut from = 0;
        while let Some(i) = lo[from..].find(w.as_str()) {
            let a = from + i;
            r.push((a, a + w.len()));
            from = a + w.len();
        }
    }
    r.sort();
    let mut out: Vec<(usize, usize)> = vec![];
    let mut p = 0;
    for (a, b) in r {
        if b <= p {
            continue;
        }
        let x = a.max(p);
        if text.is_char_boundary(x) && text.is_char_boundary(b) {
            out.push((x, b));
        }
        p = b;
    }
    out
}

/// Paints `text` with the typed words (only inside its first `hl_len` bytes) in `mark` colour (HTML `mark{color:var(--g)}`).
/// `pos` = left, vertical centre, like `Painter::text` with LEFT_CENTER. Returns the width of the painted (cut) text.
#[allow(clippy::too_many_arguments)]
fn hl_text(p: &egui::Painter, pos: egui::Pos2, text: &str, hl_from: usize, hl_len: usize, terms: &[String], font: egui::FontId, col: egui::Color32, mark: egui::Color32, max_w: f32) -> f32 {
    let hl_len = hl_len.min(text.len());
    let ranges: Vec<(usize, usize)> = if hl_len > hl_from && text.is_char_boundary(hl_len) && text.is_char_boundary(hl_from) { hl_ranges(&text[hl_from..hl_len], terms).into_iter().map(|(a, b)| (a + hl_from, b + hl_from)).collect() } else { vec![] };
    // one line, cut with an ellipsis at max_w (CSS text-overflow:ellipsis); the typed words keep their colour inside the one layout
    let mut job = egui::text::LayoutJob::default();
    let fmt = |c: egui::Color32| egui::text::TextFormat::simple(font.clone(), c);
    let mut at = 0;
    for (a, b) in ranges {
        if a > at {
            job.append(&text[at..a], 0.0, fmt(col));
        }
        job.append(&text[a..b], 0.0, fmt(mark));
        at = b;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, fmt(col));
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    let g = p.layout_job(job);
    let (w, h) = (g.size().x, g.size().y);
    p.galley(egui::pos2(pos.x, pos.y - h / 2.0), g, col);
    w
}

/// HTML subHTML(): second line of a library song row = artist, then (while searching) the field that matched when it is not
/// shown (album, genre, file name, folder), then " · lyrics". Returns the text and how many bytes are highlightable.
fn song_sub(s: &Song, terms: &[String]) -> (String, usize) {
    let mut out = artist_of(s);
    if !terms.is_empty() {
        let has = |f: &str, w: &str| !f.is_empty() && f.to_lowercase().contains(w);
        let name = std::path::Path::new(&s.path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = std::path::Path::new(&s.path).parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let (ti, ar, al, ge) = (s.title.as_str(), s.artist.as_str(), s.album.as_str(), s.genre.as_str());
        if terms.iter().any(|w| !has(ti, w.as_str()) && !has(ar, w.as_str()) && has(al, w.as_str())) {
            out.push_str(" \u{b7} ");
            out.push_str(al);
        }
        if terms.iter().any(|w| !has(ti, w.as_str()) && !has(ar, w.as_str()) && !has(al, w.as_str()) && has(ge, w.as_str())) {
            out.push_str(" \u{b7} ");
            out.push_str(ge);
        }
        if terms.iter().any(|w| !has(ti, w.as_str()) && has(&name, w.as_str())) && name != ti {
            out.push_str(" \u{b7} ");
            out.push_str(&name);
        }
        if terms.iter().any(|w| !has(ti, w.as_str()) && !has(ar, w.as_str()) && !has(al, w.as_str()) && !has(ge, w.as_str()) && !has(&name, w.as_str()) && has(&dir, w.as_str())) {
            out.push_str(" \u{b7} ");
            out.push_str(&dir);
        }
    }
    let hl_len = out.len();
    if s.lrc {
        out.push_str(" \u{b7} lyrics");
    }
    (out, hl_len)
}

/// Cover (or placeholder / folder icon), title and subtitle of a list row (.row: gap 12, padding-right 44, no length column).
#[allow(clippy::too_many_arguments)]
fn row_draw(ui: &egui::Ui, rect: egui::Rect, thumb_x: f32, text_x: f32, title: &str, sub: &str, playing: bool, folder: bool, art: Option<&egui::TextureHandle>) {
    row_draw_p(ui, rect, thumb_x, text_x, title, sub, playing, folder, art, 44.0, &[], 0, 0);
}

/// `row_draw` with the right padding of the text (44, or 78 on rows with the rescan button).
#[allow(clippy::too_many_arguments)]
fn row_draw_p(ui: &egui::Ui, rect: egui::Rect, thumb_x: f32, text_x: f32, title: &str, sub: &str, playing: bool, folder: bool, art: Option<&egui::TextureHandle>, pad: f32, terms: &[String], sub_from: usize, sub_hl: usize) {
    let th = 48.0;
    let tr = egui::Rect::from_min_size(egui::pos2(rect.left() + thumb_x, rect.center().y - th / 2.0), egui::vec2(th, th));
    ui.painter().rect_filled(tr, 4.0, egui::Color32::from_gray(38));
    if let Some(t) = art {
        egui::Image::new((t.id(), tr.size())).corner_radius(4.0).paint_at(ui, tr);
    } else if folder {
        let g = egui::Color32::from_gray(150);
        ui.painter().rect_filled(egui::Rect::from_min_size(tr.min + egui::vec2(6.0, 8.0), egui::vec2(12.0, 6.0)), 2.0, egui::Color32::from_gray(120));
        ui.painter().rect_filled(egui::Rect::from_min_size(tr.min + egui::vec2(6.0, 12.0), egui::vec2(24.0, 17.0)), 3.0, g);
    }
    let clip = egui::Rect::from_min_max(egui::pos2(rect.left() + text_x, rect.top()), egui::pos2(rect.right() - pad, rect.bottom()));
    let p = ui.painter().with_clip_rect(clip);
    let weak = ui.visuals().weak_text_color();
    let tc = if playing { ACCENT } else { egui::Color32::WHITE };
    // typed words are green (HTML mark{color:var(--g)}); in the playing (green) title they are white (li.on .rt mark)
    let mt = if playing { egui::Color32::WHITE } else { ACCENT };
    let tw = hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y - 10.0), title, 0, title.len(), terms, egui::FontId::proportional(16.0), tc, mt, clip.width());
    // English translation (menu / G): after the title, small and grey, only when there is room for it
    if !folder {
        if let Some(en) = crate::trans::get(title) {
            let x = rect.left() + text_x + tw + 10.0;
            if x + 24.0 < clip.right() {
                let g = lay_ell(&p, &en, &egui::FontId::proportional(13.5), weak, clip.right() - x);
                p.galley(egui::pos2(x, rect.center().y - 10.0 - g.size().y / 2.0), g, weak);
            }
        }
    }
    hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y + 10.0), sub, sub_from, sub_hl, terms, egui::FontId::proportional(12.8), weak, ACCENT, clip.width());
}

/// Row of a song (title / artist).
/// Second line of a song row, like the HTML.
/// HTML artistParts / genreParts: names are separated by ";" or " / ".
fn tag_parts(s: &str) -> Vec<&str> {
    s.split(';').flat_map(|x| x.split(" / ")).map(|x| x.trim()).filter(|x| !x.is_empty()).collect()
}

/// HTML setSub: "Artist, Artist \u{b7} Album", every name is a link (hover: white + underline, tooltip) that opens its page.
/// Returns the clicked (tab, name). Call it after the other widgets of the area so the links get the click.
fn tag_line(ui: &egui::Ui, id: &str, song: &Song, pos: egui::Pos2, font: egui::FontId, ink: egui::Color32, clip: egui::Rect, ell: bool) -> Option<(Tab, String)> {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((crate::roman::show(n).into_owned(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((crate::trans::shown(&song.album).into_owned(), Some((Tab::Albums, song.album.clone()))));
    }
    let mut x = pos.x;
    let mut out = None;
    let p = ui.painter().with_clip_rect(clip);
    for (i, (text, link)) in segs.into_iter().enumerate() {
        let g0 = p.layout_no_wrap(text.clone(), font.clone(), ink);
        let (mut w, h) = (g0.size().x, g0.size().y);
        // HTML #ms: nowrap + text-overflow:ellipsis (the player bar); the Now Playing line is only clipped
        let mut cut = false;
        if ell && x + w > clip.right() + 0.5 {
            if clip.right() - x < 6.0 {
                break;
            }
            w = lay_ell(&p, &text, &font, ink, clip.right() - x).size().x;
            cut = true;
        }
        let rect = egui::Rect::from_min_size(egui::pos2(x, pos.y - h / 2.0), egui::vec2(w, h));
        let mut col = ink;
        let mut under = false;
        if let Some((t, name)) = link {
            let hit = rect.intersect(clip);
            if hit.is_positive() {
                let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    col = egui::Color32::WHITE;
                    under = true;
                }
                if r.clicked() {
                    out = Some((t, name.clone()));
                }
                let _ = r.tip(format!("{}: {}", if t == Tab::Artists { "Artist" } else { "Album" }, name));
            }
        }
        let g = if cut { lay_ell(&p, &text, &font, col, clip.right() - x) } else { p.layout_no_wrap(text, font.clone(), col) };
        p.galley(rect.min, g, col);
        if under {
            p.line_segment([egui::pos2(rect.left(), rect.bottom() - 1.0), egui::pos2(rect.right(), rect.bottom() - 1.0)], egui::Stroke::new(1.0, col));
        }
        x += w;
        if cut {
            break;
        }
    }
    out
}

/// One word (or part of one) of the wrapped artist / album line of Now Playing.
struct TagPiece {
    text: String,
    seg: usize,
    x: f32,
    line: usize,
    w: f32,  // advance width (with a trailing space)
    tw: f32, // width without the trailing space (hit area, underline)
    link: Option<(Tab, String)>,
}

/// Now Playing artist / album line, wrapped at width `w` like the title (words; an over-long word breaks anywhere).
/// Returns the pieces, the line pitch and the height of the lines after the first.
fn tag_flow(p: &egui::Painter, song: &Song, font: &egui::FontId, w: f32) -> (Vec<TagPiece>, f32, f32) {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((crate::roman::show(n).into_owned(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((crate::trans::shown(&song.album).into_owned(), Some((Tab::Albums, song.album.clone()))));
    }
    let w = w.max(40.0);
    let pitch = p.layout_no_wrap("Ag".to_string(), font.clone(), egui::Color32::WHITE).size().y;
    let meas = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE).size().x;
    let (mut x, mut line) = (0.0f32, 0usize);
    let mut out: Vec<TagPiece> = vec![];
    for (si, (text, link)) in segs.into_iter().enumerate() {
        for word in text.split_inclusive(' ') {
            let mut word = word.to_string();
            loop {
                if x == 0.0 {
                    word = word.trim_start_matches(' ').to_string();
                }
                if word.is_empty() {
                    break;
                }
                let tw = meas(word.trim_end_matches(' '));
                if x + tw > w + 0.5 && x > 0.0 {
                    x = 0.0;
                    line += 1;
                    continue;
                }
                if tw > w + 0.5 && word.chars().count() > 1 {
                    // longer than a whole line: cut at the last character that fits
                    let chars: Vec<char> = word.chars().collect();
                    let mut k = chars.len() - 1;
                    while k > 1 && meas(&chars[..k].iter().collect::<String>()) > w {
                        k -= 1;
                    }
                    let head: String = chars[..k].iter().collect();
                    let tail: String = chars[k..].iter().collect();
                    let hw = meas(&head);
                    out.push(TagPiece { text: head, seg: si, x, line, w: hw, tw: hw, link: link.clone() });
                    x = 0.0;
                    line += 1;
                    word = tail;
                    continue;
                }
                let aw = meas(&word);
                out.push(TagPiece { text: word, seg: si, x, line, w: aw, tw, link: link.clone() });
                x += aw;
                break;
            }
        }
    }
    (out, pitch, pitch * line as f32)
}

/// Draws the wrapped line: `origin` = left edge and vertical centre of the first line. Returns the clicked (tab, name).
fn tag_flow_draw(ui: &egui::Ui, id: &str, pieces: &[TagPiece], pitch: f32, origin: egui::Pos2, font: &egui::FontId, ink: egui::Color32, clip: egui::Rect) -> Option<(Tab, String)> {
    let p = ui.painter().with_clip_rect(clip);
    let pu = ui.painter().with_clip_rect(clip.expand2(egui::vec2(0.0, 3.0))); // underline of the last line sits on the clip edge
    let rect_of = |t: &TagPiece, wid: f32| egui::Rect::from_min_size(egui::pos2(origin.x + t.x, origin.y - pitch / 2.0 + pitch * t.line as f32), egui::vec2(wid, pitch));
    // underline / hit width: up to the next word when it is on the same line and in the same link (no gaps between words)
    let span = |i: usize| -> f32 {
        let t = &pieces[i];
        match pieces.get(i + 1) {
            Some(n) if n.seg == t.seg && n.line == t.line => (n.x - t.x).max(t.tw),
            _ => t.tw,
        }
    };
    let mut hot: Option<usize> = None;
    let mut out = None;
    for (i, t) in pieces.iter().enumerate() {
        let Some((tab, name)) = &t.link else { continue };
        let hit = rect_of(t, span(i)).intersect(clip);
        if !hit.is_positive() {
            continue;
        }
        let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.hovered() {
            hot = Some(t.seg);
        }
        if r.clicked() {
            out = Some((*tab, name.clone()));
        }
        let _ = r.tip(format!("{}: {}", if *tab == Tab::Artists { "Artist" } else { "Album" }, name));
    }
    for (i, t) in pieces.iter().enumerate() {
        let on = hot == Some(t.seg);
        let col = if on { egui::Color32::WHITE } else { ink };
        let r = rect_of(t, t.w);
        p.galley(r.min, p.layout_no_wrap(t.text.clone(), font.clone(), col), col);
        if on {
            let y = (r.bottom() - 1.5).round() + 0.5;
            pu.line_segment([egui::pos2(r.left(), y), egui::pos2(r.left() + span(i), y)], egui::Stroke::new(1.0, col));
        }
    }
    out
}

fn artist_of(s: &Song) -> String {
    if s.artist.is_empty() {
        "Unknown artist".to_string()
    } else {
        crate::roman::artist(&s.artist).into_owned()
    }
}

/// Cover texture of a song (None while loading or when it has none).
fn art_of(cache: &ArtCache, s: &Song, full: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    cache.get(&s.path, &dir, &s.album, s.piclen, full)
}

/// The 1200 px cover of a song; `ask` false = only the texture that is already there (never starts a load).
fn art_hi_of(cache: &ArtCache, s: &Song, ask: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    cache.get_hi(&s.path, &dir, &s.album, s.piclen, ask)
}

/// Paints an HTML icon ("svg:<name>") centred on `c`; `sz` is the glyph box (the HTML's svg size).
fn paint_glyph(p: &egui::Painter, c: egui::Pos2, icon: &str, sz: f32, _solid: bool, ink: egui::Color32) {
    if let Some(n) = icon.strip_prefix("svg:") {
        icons::paint(p, c, sz, n, ink);
    }
}

/// Player-bar transport icons: 26 px (shuf, prev, play, pause, next, rep); rep1 = rep plus the small "1".
fn paint_svg(p: &egui::Painter, c: egui::Pos2, size: f32, kind: &str, ink: egui::Color32) {
    if kind == "rep1" {
        icons::paint(p, c, size, "rep", ink);
        p.text(c, egui::Align2::CENTER_CENTER, "1", egui::FontId::new(size * 0.4, egui::FontFamily::Name("bold".into())), ink);
    } else {
        icons::paint(p, c, size, kind, ink);
    }
}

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
    let mut x = rect.left() + 12.0;
    for ch in text.to_uppercase().chars() {
        let g = ui.painter().layout_no_wrap(ch.to_string(), font.clone(), MUTED);
        let (gw, gh) = (g.size().x, g.size().y);
        ui.painter().galley(egui::pos2(x, rect.bottom() - 4.0 - gh), g, MUTED);
        x += gw + 0.8;
    }
}

/// Divider: 1 px #3e3e3e with 4 px above and below.
fn msep(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, egui::Color32::from_rgb(62, 62, 62));
    ui.add_space(4.0);
}

/// Round icon button drawn around centre `c` (does not take layout space).
#[allow(clippy::too_many_arguments)]
fn icon_at(ui: &egui::Ui, c: egui::Pos2, d: f32, icon: &str, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    icon_at_sz(ui, c, d, if d >= 44.0 { 26.0 } else { 20.0 }, icon, solid, fill, ink, tip)
}

/// Same with an explicit icon size (the phone bar uses 22 / 26 / 34 inside 40 / 72 px buttons).
#[allow(clippy::too_many_arguments)]
fn icon_at_sz(ui: &egui::Ui, c: egui::Pos2, d: f32, isz: f32, icon: &str, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    let rect = egui::Rect::from_center_size(c, egui::vec2(d, d));
    let id = ui.scope_id().with(("ib", icon, (c.x * 4.0) as i32, (c.y * 4.0) as i32));
    let resp = ui.interact(rect, id, egui::Sense::click());
    let hov = resp.hovered();
    let r = d / 2.0 + if hov && fill.a() == 255 { 1.5 } else { 0.0 };
    if fill.a() > 0 {
        ui.painter().circle_filled(c, r, fill);
    }
    if hov && fill.a() < 255 {
        ui.painter().circle_filled(c, r, egui::Color32::from_white_alpha(22));
    }
    let ink = if hov && fill.a() == 0 { egui::Color32::WHITE } else { ink };
    if let Some(kind) = icon.strip_prefix("svg:") {
        paint_svg(ui.painter(), c, isz, kind, ink);
    } else {
        paint_glyph(ui.painter(), c, icon, d * 0.6, solid, ink);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// Round icon button that takes layout space.
#[allow(clippy::too_many_arguments)]
fn icon_btn(ui: &mut egui::Ui, icon: &str, d: f32, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
    icon_at(ui, rect.center(), d, icon, solid, fill, ink, tip)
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

/// Thin seek / volume bar. Returns (value picked by the pointer, finished: released or clicked).
fn bar(ui: &egui::Ui, salt: &str, rect: egui::Rect, v: f64, max: f64, enabled: bool, acc: egui::Color32) -> (Option<f64>, bool) {
    let resp = ui.interact(rect.expand2(egui::vec2(0.0, 8.0)), ui.scope_id().with(("bar", salt)), egui::Sense::drag());
    let frac = if max > 0.0 { (v / max).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let cy = rect.center().y;
    let track = egui::Rect::from_min_max(egui::pos2(rect.left(), cy - 2.0), egui::pos2(rect.right(), cy + 2.0));
    let hot = enabled && (resp.hovered() || resp.dragged());
    ui.painter().rect_filled(track, 2.0, egui::Color32::from_gray(77));
    let fx = rect.left() + rect.width() * frac;
    ui.painter().rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(fx, track.max.y)), 2.0, if hot { acc } else { egui::Color32::WHITE });
    if hot {
        ui.painter().circle_filled(egui::pos2(fx, cy), 6.0, egui::Color32::WHITE);
    }
    let mut nv = None;
    // react on press (like the HTML range input), not on release
    if enabled && (resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked()) {
        if let Some(p) = resp.interact_pointer_pos() {
            nv = Some(((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * max);
        }
    }
    (nv, enabled && (resp.drag_stopped() || resp.clicked()))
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

/// Header button of the queue (HTML `.ub`, compact: 32 circle, icon 15, bg rgba(0,0,0,.35)); `c` = centre.
fn q_ub(ui: &mut egui::Ui, id: &str, c: egui::Pos2, icon: &str, tip: &str, enabled: bool) -> egui::Response {
    let r = egui::Rect::from_center_size(c, egui::vec2(32.0, 32.0));
    let resp = ui.interact(r, ui.id().with(id), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    ui.painter().circle_filled(c, 16.0, egui::Color32::from_black_alpha(89));
    if enabled && resp.hovered() {
        ui.painter().circle_stroke(c, 15.5, egui::Stroke::new(1.0, egui::Color32::WHITE));
    }
    icons::paint(ui.painter(), c, 15.0, icon, if enabled { egui::Color32::WHITE } else { egui::Color32::WHITE.gamma_multiply(0.4) });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// Select-mode check box of a queue row (HTML `.ck`: 20 px at left 8, top 22, 2 px #777 border, radius 4; ticked = green with a black tick).
fn q_check(ui: &egui::Ui, row: egui::Rect, on: bool) {
    let b = egui::Rect::from_min_size(egui::pos2(row.left() + 8.0, row.top() + 22.0), egui::vec2(20.0, 20.0));
    let p = ui.painter();
    if on {
        p.rect_filled(b, 4.0, ACCENT);
        let c = b.min + egui::vec2(9.5, 8.0);
        let pts = vec![c + egui::vec2(-5.3, 1.77), c + egui::vec2(-1.77, 5.3), c + egui::vec2(5.3, -1.77)];
        p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, egui::Color32::BLACK)));
    } else {
        p.rect_stroke(b.shrink(1.0), 3.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(119, 119, 119)), egui::StrokeKind::Inside);
    }
}

fn thousands(n: usize) -> String {
    let t = n.to_string();
    let mut o = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

/// HTML fmtLen: "h h MM min" or "m min SS s".
fn fmt_len(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    let (h, m, r) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min {r:02} s")
    }
}

/// Answer of the worker of `queue_drop_deleted`: queued songs whose file is gone.
static QDROP_RX: std::sync::Mutex<Option<std::sync::mpsc::Receiver<std::collections::HashSet<String>>>> = std::sync::Mutex::new(None);

fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
