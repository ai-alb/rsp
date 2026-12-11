const LYP_BG: egui::Color32 = egui::Color32::from_rgb(24, 24, 24); // #181818
const LYP_LINE: egui::Color32 = egui::Color32::from_rgb(42, 42, 42); // #2a2a2a
const LYP_HOVER: egui::Color32 = egui::Color32::from_rgb(31, 31, 31); // --hover
const LYP_WARN: egui::Color32 = egui::Color32::from_rgb(240, 180, 41); // #f0b429

enum LyBody {
    Searching,
    Msg(String),
    List,
}

enum LyModal {
    Consent,
    Plain,
}

enum LyAct {
    Search(String),
    Pick(usize),
    Save,
    Close,
    Toggle,
    ModalOk,
    ModalNo,
}

struct LyPick {
    path: String,
    title: String,
    artist: String,
    album: String,
    dur: u32,
    q: String,
    body: LyBody,
    cands: Vec<crate::lysearch::Cand>,
    sel: usize,
    note: String,
    rx: Option<std::sync::mpsc::Receiver<Result<crate::lysearch::Found, String>>>,
    again: Option<String>, // Search pressed while one runs: started when that one ends (one search thread at a time)
    preview: crate::lyrics::Doc,
    act: Option<usize>,
    fade: Vec<[crate::lyrics::Tween; 2]>, // opacity, green amount (.15 s)
    glide: Option<(f32, f32, f64)>,
    req: Option<f32>,
    user_t: f64,
    off: f32,
    to_sel: bool,
    modal: Option<LyModal>,
    synced: Arc<std::sync::atomic::AtomicU8>, // 0 = not known yet, 1 = no synced lyrics on disk / db, 2 = has; filled by a worker at open
    has_tl: Arc<std::sync::atomic::AtomicBool>, // a saved translation or word list exists; same worker as `synced`
    has_file: bool, // song has lyrics (scan flag or database copy), read once at open: no disk call per frame
}

/// Starts (or restarts) the search on a thread; `free` empty = by the song's tags.
fn lyp_start(p: &mut LyPick, free: &str) {
    if p.rx.is_some() {
        p.again = Some(free.to_string());
        return;
    }
    p.again = None;
    let (tx, rx) = std::sync::mpsc::channel();
    let q = crate::lysearch::query_of(&p.title, &p.artist);
    let (album, dur, free) = (p.album.clone(), p.dur, free.to_string());
    std::thread::spawn(move || {
        let _ = tx.send(crate::lysearch::search(&q, &album, dur, &free));
    });
    p.rx = Some(rx);
    p.body = LyBody::Searching;
    p.cands.clear();
    p.note.clear();
    lyp_preview(p);
}

/// HTML lypShow: what the selected match looks like as lines.
fn lyp_preview(p: &mut LyPick) {
    p.preview = crate::lyrics::Doc::default();
    p.act = None;
    p.glide = None;
    p.req = Some(0.0);
    p.off = 0.0;
    if let Some(c) = p.cands.get(p.sel) {
        let (syn, pl) = (c.synced.trim(), c.plain.trim());
        let lines = |t: &str| t.lines().map(|l| if l.is_empty() { " ".to_string() } else { l.to_string() }).collect::<Vec<_>>();
        if !syn.is_empty() {
            let d = crate::lyrics::parse(syn);
            if d.synced.is_empty() {
                p.preview.plain = lines(if pl.is_empty() { syn } else { pl });
            } else {
                p.preview = d;
            }
        } else if !pl.is_empty() {
            p.preview.plain = lines(pl);
        }
    }
    let base = if p.preview.synced.is_empty() { 0.85 } else { 0.45 };
    p.fade = vec![[crate::lyrics::Tween::at(base), crate::lyrics::Tween::at(0.0)]; p.preview.len()];
}

fn lyp_tw(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), semibold(size), egui::Color32::WHITE).size().x
}

/// .pill (outline, white border on hover, 1.03 / .97 scale) or .pill.pri (white); `enabled` false = opacity .4, no clicks.
fn lyp_pill(ui: &mut egui::Ui, id: &str, rect: egui::Rect, text: &str, pri: bool, size: f32, enabled: bool) -> egui::Response {
    let resp = ui.interact(rect, ui.make_persistent_id(id), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled {
        resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let target = if enabled && resp.is_pointer_button_down_on() { 0.97 } else if enabled && resp.hovered() { 1.03 } else { 1.0 };
    let k = ui.ctx().animate_value_with_time(resp.id.with("s"), target, 0.12);
    let r = egui::Rect::from_center_size(rect.center(), rect.size() * k);
    let hot = enabled && resp.hovered();
    let a = if enabled { 1.0 } else { 0.4 };
    let p = ui.painter();
    if pri {
        p.rect_filled(r, r.height() / 2.0, egui::Color32::WHITE.gamma_multiply(a));
    } else {
        let line = if hot { egui::Color32::WHITE } else { egui::Color32::from_gray(106) };
        p.rect_stroke(r, r.height() / 2.0, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
    }
    let ink = if pri { egui::Color32::BLACK } else { egui::Color32::WHITE }.gamma_multiply(a);
    p.text(r.center() + egui::vec2(0.0, PILL_NUDGE), egui::Align2::CENTER_CENTER, text, semibold(size), ink);
    resp
}

/// One match (HTML lypRender li): "artist - title", then tag, source, album, length and the length difference.
fn lyp_item(ui: &mut egui::Ui, c: &crate::lysearch::Cand, sel: bool, dur: u32, to_sel: bool) -> egui::Response {
    let w = ui.available_width();
    let f1 = egui::FontId::proportional(14.72);
    let f2 = egui::FontId::proportional(12.16);
    let ft = bold(10.88);
    let nz = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
    let mut j1 = egui::text::LayoutJob::default();
    j1.wrap.max_width = w - 20.0;
    j1.wrap.max_rows = 1;
    j1.wrap.break_anywhere = true;
    j1.wrap.overflow_character = Some('\u{2026}');
    j1.append(&format!("{} \u{2014} {}", nz(&c.artist), nz(&c.track)), 0.0, egui::TextFormat { font_id: f1, color: egui::Color32::WHITE, ..Default::default() });
    let g1 = ui.painter().layout_job(j1);
    let tag_h = ui.painter().layout_no_wrap("Synced".into(), ft.clone(), egui::Color32::WHITE).size().y + 2.0;
    let h = 9.0 + g1.size().y + 3.0 + tag_h + 9.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if to_sel && sel {
        ui.scroll_to_rect(rect, None);
    }
    let d = if dur > 0 && c.dur > 0.0 { (c.dur - f64::from(dur)).round() as i64 } else { 0 };
    let far = dur > 0 && c.dur > 0.0 && d.abs() > 10;
    let hov = resp.hovered();
    let k = if far && !hov && !sel { 0.55 } else { 1.0 };
    let p = ui.painter().with_clip_rect(rect);
    if sel {
        p.rect_filled(rect, 6.0, LYP_LINE);
    } else if hov {
        p.rect_filled(rect, 6.0, LYP_HOVER);
    }
    p.galley_with_override_text_color(egui::pos2(rect.left() + 10.0, rect.top() + 9.0), g1.clone(), egui::Color32::WHITE.gamma_multiply(k));
    let y2 = rect.top() + 9.0 + g1.size().y + 3.0;
    let mut x = rect.left() + 10.0;
    let kind = c.kind();
    let (tbg, tfg) = if kind == "Synced" { (egui::Color32::from_rgba_unmultiplied(30, 215, 96, 46), ACCENT) } else { (LYP_LINE, MUTED) };
    let tg = p.layout_no_wrap(kind.to_string(), ft.clone(), tfg.gamma_multiply(k));
    let tr = egui::Rect::from_min_size(egui::pos2(x, y2), egui::vec2(tg.size().x + 14.0, tag_h));
    p.rect_filled(tr, tag_h / 2.0, tbg.gamma_multiply(k));
    p.galley(egui::pos2(tr.left() + 7.0, tr.center().y - tg.size().y / 2.0), tg, tfg.gamma_multiply(k));
    x = tr.right() + 7.0;
    let mut s = format!("{} \u{b7} ", c.src);
    if !c.album.is_empty() {
        s.push_str(&format!("{} \u{b7} ", c.album));
    }
    s.push_str(&fmt_time(c.dur));
    let seg = |x: &mut f32, text: &str, col: egui::Color32, font: egui::FontId| {
        let g = p.layout_no_wrap(text.to_string(), font, col.gamma_multiply(k));
        let at = egui::pos2(*x, y2 + (tag_h - g.size().y) / 2.0);
        *x += g.size().x;
        p.galley(at, g, col.gamma_multiply(k));
    };
    seg(&mut x, &s, MUTED, f2.clone());
    if dur > 0 && c.dur > 0.0 && d.abs() <= 3 {
        x += 4.0;
        let cy = y2 + tag_h / 2.0;
        let st = egui::Stroke::new(1.5, ACCENT.gamma_multiply(k));
        p.line_segment([egui::pos2(x, cy), egui::pos2(x + 3.0, cy + 3.5)], st);
        p.line_segment([egui::pos2(x + 3.0, cy + 3.5), egui::pos2(x + 8.5, cy - 3.5)], st);
        x += 12.0;
        seg(&mut x, "length", ACCENT, bold(12.16));
    } else if d != 0 {
        let col = if d.abs() > 5 { LYP_WARN } else { MUTED };
        seg(&mut x, &format!(" ({}{} s)", if d > 0 { "+" } else { "\u{2212}" }, d.abs()), col, f2);
    }
    resp
}

/// The picked candidate as the dialog draws it: kind, whether it has lyrics, instrumental flag.
#[derive(Clone, Copy)]
struct LySel {
    kind: &'static str,
    has_text: bool,
    instr: bool,
}

