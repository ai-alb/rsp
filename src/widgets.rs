// Moved out of app.rs in v1.9zr; round buttons, window buttons, scrollbars, icons, bars, number formats. Row, tag-line and menu helpers moved to rows.rs, tagline.rs, menus.rs in v1.9zza, no change (same module scope via `include!`).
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
