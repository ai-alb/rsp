// Song row drawing and text highlight helpers. Split out of widgets.rs in v1.9zza, no change (same module scope via `include!`).
/// Row title in the current name mode (HTML rowTitle / qTitle).
fn shown_title(s: &Song, file: bool) -> String {
    if file {
        file_stem(&s.path)
    } else {
        s.title.clone()
    }
}

/// Paints the hover background of a list row (the playing row has none of its own, R305).
fn row_bg(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response) {
    if row_hovered(ui, rect, resp) {
        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgb(31, 31, 31));
    }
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
    hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y - 10.0), title, 0, title.len(), terms, egui::FontId::proportional(16.0), tc, mt, clip.width());
    hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y + 10.0), sub, sub_from, sub_hl, terms, egui::FontId::proportional(12.8), weak, ACCENT, clip.width());
}

fn artist_of(s: &Song) -> String {
    if s.artist.is_empty() {
        "Unknown artist".to_string()
    } else {
        s.artist.clone()
    }
}

/// Cover texture of a song (None while loading or when it has none).
fn art_of(cache: &ArtCache, s: &Song, full: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy()).unwrap_or_default(); // R306: borrowed, no String per row per frame
    cache.get(&s.path, &dir, &s.album, s.piclen, full)
}

/// The 1200 px cover of a song; `ask` false = only the texture that is already there (never starts a load).
fn art_hi_of(cache: &ArtCache, s: &Song, ask: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy()).unwrap_or_default(); // R306: borrowed, no String per row per frame
    cache.get_hi(&s.path, &dir, &s.album, s.piclen, ask)
}
