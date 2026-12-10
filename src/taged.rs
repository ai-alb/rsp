// Tag editor, slice 2: the dialog (tagedit.rs does the reading and the safe writing). Included in app.rs.
// One song: the basic fields plus a list of all other tag items (change a value, add a value, remove an item, add an item).
// Many songs (opened with several paths): the basic fields plus every other item found in any of the songs (and "Add item..."); a blank
// field keeps what each song has, "Clear" / x removes the field from every song, text sets that one value on every song.
// Opened by `taged_open(ctx, paths)`; entry points: Now Playing menu, Song details button, queue select mode. After a save `taged_saved`
// rescans the folders of the changed songs.

use lofty::tag::ItemKey;

/// Names of the basic fields, same order as `tagedit::BASIC`.
const TAG_BASIC_NAMES: [&str; 10] = ["Title", "Artist", "Album", "Album artist", "Track", "Track total", "Disc", "Disc total", "Date", "Genre"];

struct TagField {
    key: ItemKey,
    name: &'static str,
    orig: String,      // the song's values joined with "; " ("" = none); in many-songs mode always ""
    text: String,      // what the box shows
    n_orig: usize,     // how many values the song had (a field with several values is written back as ONE value when edited)
    clear: bool,       // many-songs mode: remove this field from every song
    can_en: Option<bool>, // single song: the English button works (worked out once on first draw, `orig` does not change after the load)
}

struct TagExtra {
    key: ItemKey,
    label: String,
    orig: Vec<String>, // empty for an item added in this dialog
    vals: Vec<String>,
    removed: bool,
    songs: usize,      // many-songs mode: in how many of the songs the item exists (0 = added in this dialog); 0 for a single song
}

struct TagDone {
    ok: usize,
    total: usize,
    errs: Vec<String>, // one line per failed song
}

type TagLoad = Result<(crate::tagedit::Info, Vec<(ItemKey, String)>), String>;

struct TagEd {
    paths: Vec<String>,
    title: String,
    loading: Option<Receiver<TagLoad>>,
    load_err: Option<String>,
    basic: Vec<TagField>,
    extras: Vec<TagExtra>,
    binary: Vec<String>,
    tag_type: String,
    addable: Vec<(ItemKey, String)>,
    add_open: bool,
    add_filter: String,
    save: Option<Receiver<TagDone>>,
    msg: Option<String>,
    en_wait: Vec<(usize, Instant)>, // basic fields (index) waiting for their English text (single song, English button)
    paste_wait: Option<Instant>,    // many songs: "Paste from LLM" asked the clipboard, the text arrives as a paste event
}

/// "TrackTitle" -> "Track title".
fn tag_nice(s: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    out
}

fn tag_clean(v: &[String]) -> Vec<String> {
    v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// What the dialog would write. Empty = nothing changed.
fn taged_edit(e: &TagEd) -> crate::tagedit::Edit {
    let single = e.paths.len() == 1;
    let mut set: Vec<(ItemKey, Vec<String>)> = Vec::new();
    for f in &e.basic {
        let t = f.text.trim();
        if single {
            if t != f.orig.trim() {
                set.push((f.key, if t.is_empty() { vec![] } else { vec![t.to_string()] }));
            }
        } else if f.clear {
            set.push((f.key, vec![]));
        } else if !t.is_empty() {
            set.push((f.key, vec![t.to_string()]));
        }
    }
    if single {
        for x in &e.extras {
            if x.removed {
                if !x.orig.is_empty() {
                    set.push((x.key, vec![]));
                }
            } else {
                // both sides trimmed: an item stored with spaces or an empty value is not "changed" by a save the user never touched
                let now = tag_clean(&x.vals);
                if now != tag_clean(&x.orig) {
                    set.push((x.key, now));
                }
            }
        }
    } else {
        for x in &e.extras {
            if x.removed {
                if x.songs > 0 {
                    set.push((x.key, vec![]));
                }
            } else if let Some(v) = tag_clean(&x.vals).into_iter().next() {
                set.push((x.key, vec![v]));
            }
        }
    }
    crate::tagedit::Edit { set }
}

/// `!taged_edit(e).set.is_empty()` without building the edit: the Save button and the close check ask every frame.
fn taged_any(e: &TagEd) -> bool {
    let single = e.paths.len() == 1;
    for f in &e.basic {
        let t = f.text.trim();
        if single {
            if t != f.orig.trim() {
                return true;
            }
        } else if f.clear || !t.is_empty() {
            return true;
        }
    }
    for x in &e.extras {
        if single {
            if x.removed {
                if !x.orig.is_empty() {
                    return true;
                }
            } else {
                let a = x.vals.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
                let b = x.orig.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
                if !a.eq(b) {
                    return true;
                }
            }
        } else if x.removed {
            if x.songs > 0 {
                return true;
            }
        } else if x.vals.iter().any(|s| !s.trim().is_empty()) {
            return true;
        }
    }
    false
}

/// Fills the dialog from what was read (single song).
fn taged_fill(e: &mut TagEd, info: crate::tagedit::Info, addable: Vec<(ItemKey, String)>) {
    let multi = e.paths.len() > 1;
    e.tag_type = info.tag_type.clone();
    if !multi {
        for f in e.basic.iter_mut() {
            if let Some(it) = info.items.iter().find(|i| i.key == f.key) {
                f.orig = it.values.join("; ");
                f.can_en = None;
                f.text = f.orig.clone();
                f.n_orig = it.values.len();
            }
        }
    }
    for it in info.items {
        if !crate::tagedit::BASIC.contains(&it.key) {
            let vals = if multi { vec![String::new()] } else { it.values.clone() };
            let songs = if multi { it.songs } else { 0 };
            e.extras.push(TagExtra { key: it.key, label: tag_nice(&it.label), orig: it.values, vals, removed: false, songs });
        }
    }
    e.binary = info.binary;
    e.addable = addable;
}

/// Takes in the finished read and the finished save.
fn taged_poll(ctx: &egui::Context, e: &mut TagEd) -> Option<TagDone> {
    use std::sync::mpsc::TryRecvError;
    if let Some(rx) = &e.loading {
        match rx.try_recv() {
            Ok(Ok((info, addable))) => {
                e.loading = None;
                taged_fill(e, info, addable);
            }
            Ok(Err(m)) => {
                e.loading = None;
                e.load_err = Some(m);
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                e.loading = None;
                e.load_err = Some("the read stopped unexpectedly".into());
            }
        }
    }
    let mut res = None;
    if let Some(rx) = &e.save {
        match rx.try_recv() {
            Ok(r) => res = Some(r),
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => res = Some(TagDone { ok: 0, total: e.paths.len(), errs: vec!["the save stopped unexpectedly".into()] }),
        }
    }
    if res.is_some() {
        e.save = None;
    }
    res
}

/// Writes the edit into the song(s) in a thread (tagedit.rs: temp copy + check, one song after the other).
fn taged_save(ctx: &egui::Context, e: &mut TagEd) {
    let edit = taged_edit(e);
    if edit.set.is_empty() {
        e.msg = Some("Nothing changed.".into());
        return;
    }
    let paths: Vec<std::path::PathBuf> = e.paths.iter().map(std::path::PathBuf::from).collect();
    let (tx, rx) = channel();
    let c2 = ctx.clone();
    std::thread::spawn(move || {
        let total = paths.len();
        let mut ok = 0;
        let mut errs = Vec::new();
        for (p, r) in crate::tagedit::write_many(&paths, &edit) {
            match r {
                Ok(()) => ok += 1,
                Err(m) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    errs.push(if total == 1 { m } else { format!("{name}: {m}") });
                }
            }
        }
        let _ = tx.send(TagDone { ok, total, errs });
        c2.request_repaint();
    });
    e.save = Some(rx);
    e.msg = None;
}

impl App {
    /// Opens the tag editor for one song (`paths.len() == 1`) or for many songs.
    fn taged_open(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        let Some(first) = paths.first().cloned() else { return };
        let single = paths.len() == 1;
        let title = if single {
            self.songs.iter().chain(self.queue.iter()).find(|s| s.path == first).map(|s| s.title.clone()).unwrap_or_else(|| {
                Path::new(&first).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            })
        } else {
            format!("{} songs", paths.len())
        };
        let basic = crate::tagedit::BASIC
            .iter()
            .zip(TAG_BASIC_NAMES.iter())
            .map(|(k, n)| TagField { key: *k, name: *n, orig: String::new(), text: String::new(), n_orig: 0, clear: false, can_en: None })
            .collect();
        let mut e = TagEd {
            paths,
            title,
            loading: None,
            load_err: None,
            basic,
            extras: Vec::new(),
            binary: Vec::new(),
            tag_type: String::new(),
            addable: Vec::new(),
            add_open: false,
            add_filter: String::new(),
            save: None,
            msg: None,
            en_wait: Vec::new(),
            paste_wait: None,
        };
        if single {
            let (tx, rx) = channel();
            let c2 = ctx.clone();
            std::thread::spawn(move || {
                let p = Path::new(&first);
                let r = crate::tagedit::read(p).and_then(|info| crate::tagedit::addable(p).map(|a| (info, a)));
                let _ = tx.send(r);
                c2.request_repaint();
            });
            e.loading = Some(rx);
        } else {
            // many songs: the items present in any of them (no pictures read), and the keys the first song's tag type can hold
            let (tx, rx) = channel();
            let c2 = ctx.clone();
            let list: Vec<std::path::PathBuf> = e.paths.iter().map(std::path::PathBuf::from).collect();
            std::thread::spawn(move || {
                let items = crate::tagedit::read_union(&list);
                let addable = list.first().and_then(|p| crate::tagedit::addable(p).ok()).unwrap_or_default();
                let info = crate::tagedit::Info { tag_type: String::new(), items, binary: Vec::new() };
                let _ = tx.send(Ok((info, addable)));
                c2.request_repaint();
            });
            e.loading = Some(rx);
        }
        self.taged = Some(e);
    }

    /// Songs were written: rescan their folders (only changed files are read), so lists, player and queue show the new tags.
    fn taged_saved(&mut self, ctx: &egui::Context, paths: &[String]) {
        let mut dirs: Vec<String> = Vec::new();
        for p in paths {
            if let Some(d) = Path::new(p).parent().map(|d| d.to_string_lossy().into_owned()) {
                if !d.is_empty() && !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        if self.scan_rx.is_some() {
            self.say("Tags saved. A scan is running: rescan the folder afterwards to show them everywhere.");
        } else if dirs.is_empty() {
            self.say("Tags saved");
        } else {
            self.start_scan_of(ctx, dirs, false);
            self.say("Tags saved");
        }
    }

    fn taged_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.taged.take() else { return };
        if let Some(done) = taged_poll(ctx, &mut e) {
            if done.ok > 0 {
                self.taged_saved(ctx, &e.paths.clone());
            }
            if done.errs.is_empty() {
                return;
            }
            let first = done.errs[0].clone();
            e.msg = Some(if done.total == 1 {
                format!("Not saved: {first}")
            } else {
                format!("Saved {} of {} songs. {} failed, first problem: {first}", done.ok, done.total, done.errs.len())
            });
        }
        // English button (single song): the translation arrives from the background thread, then fills the box
        let mut k = 0;
        while k < e.en_wait.len() {
            let (idx, t0) = e.en_wait[k];
            let orig = e.basic.get(idx).map(|f| f.orig.clone()).unwrap_or_default();
            if idx == 1 || idx == 3 {
                // Artist / Album artist: your name, the official name (waits for the lookup), else the romanization
                let (en, pend) = crate::roman::english_artist(&orig);
                if pend && t0.elapsed() <= Duration::from_secs(20) {
                    k += 1;
                    continue;
                }
                match en {
                    Some(t) => {
                        if let Some(f) = e.basic.get_mut(idx) {
                            f.text = t;
                        }
                    }
                    None => e.msg = Some("No English name known for this artist.".into()),
                }
                e.en_wait.remove(k);
                continue;
            }
            if let Some(en) = crate::trans::ask(&orig) {
                if let Some(f) = e.basic.get_mut(idx) {
                    f.text = en;
                }
                e.en_wait.remove(k);
            } else if t0.elapsed() > Duration::from_secs(20) {
                e.msg = Some("No English text came back. Offline, or the translator is paused.".into());
                e.en_wait.remove(k);
            } else {
                k += 1;
            }
        }
        if !e.en_wait.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // "Paste from LLM": the clipboard text arrives as a paste event, then the review list opens
        if let Some(t0) = e.paste_wait {
            let got = ctx.input(|i| i.events.iter().find_map(|ev| if let egui::Event::Paste(t) = ev { Some(t.clone()) } else { None }));
            if let Some(text) = got {
                let paths = e.paths.clone();
                match self.tlp_open_llm(ctx, &paths, &text) {
                    Ok(()) => return, // the tag editor closes, the list opens
                    Err(m) => {
                        e.paste_wait = None;
                        e.msg = Some(m);
                    }
                }
            } else if t0.elapsed() > Duration::from_secs(2) {
                e.paste_wait = None;
                e.msg = Some("Nothing to paste. Copy the answer of the LLM first.".into());
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        let single = e.paths.len() == 1;
        let n_songs = e.paths.len();
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(660.0).max(100.0);
        let bh = (screen.height() - 32.0).min(720.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let (mut close, mut do_save, mut back_picker) = (false, false, false);
        let mut open_picker = false;
        let mut open_tlp = false;
        let mut copy_llm = false;
        let mut find_online = false;
        let mut want_paste = false;
        let mut picked: Option<(ItemKey, String)> = None;
        let saving = e.save.is_some();
        let busy = saving || e.loading.is_some();
        let amber = egui::Color32::from_rgb(255, 176, 64);
        let can_edit = e.load_err.is_none() && e.loading.is_none();
        egui::Area::new(egui::Id::new("taged")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            let fl = bx.left() + 18.0;

            // head: title + close
            let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
            let cresp = b.interact(cr, egui::Id::new("taged_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if cresp.hovered() {
                b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
            }
            icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
            if cresp.clicked() {
                close = true;
            }
            let head = if single { format!("Tags of \u{201c}{}\u{201d}", e.title) } else { format!("Tags of {}", e.title) };
            // pills left of the close button, right to left
            let labels: &[&str] = if single { &["Find online", "Paste from LLM", "Copy for LLM"] } else { &["Find online", "English tags...", "Paste from LLM", "Copy for LLM"] };
            let mut x_right = cr.left() - 8.0;
            for lab in labels.iter() {
                let w = lyp_tw(&b, lab, 12.0) + 26.0;
                let er = egui::Rect::from_min_size(egui::pos2(x_right - w, bx.top() + 15.0), egui::vec2(w, 26.0));
                if lyp_pill(&mut b, &format!("taged_hdr_{lab}"), er, lab, false, 12.0, !busy).clicked() {
                    match *lab {
                        "Find online" => find_online = true,
                        "English tags..." => open_tlp = true,
                        "Paste from LLM" => want_paste = true,
                        _ => copy_llm = true,
                    }
                }
                x_right = er.left() - 8.0;
            }
            let enw = cr.left() - (x_right + 8.0) + 8.0;
            let tg = art_line(&b, &head, bold(16.8), egui::Color32::WHITE, bw - 18.0 - 8.0 - 32.0 - 8.0 - enw);
            b.painter().galley(egui::pos2(fl, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);

            // footer: problem text (wrapped, above the buttons) and buttons
            let by = bx.bottom() - 18.0 - 34.0;
            let mut foot_top = by - 12.0;
            if let Some(m) = &e.msg {
                let mg = b.painter().layout(m.clone(), egui::FontId::proportional(12.5), amber, bx.width() - 36.0);
                let mh = mg.size().y;
                b.painter().galley(egui::pos2(fl, by - 8.0 - mh), mg, egui::Color32::WHITE);
                foot_top -= mh + 8.0;
            }
            let cw = lyp_tw(&b, "Close", 13.6) + 42.0;
            let cl = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - cw, by), egui::vec2(cw, 34.0));
            let sl = if saving { "Saving..." } else { "Save tags" };
            let svw = lyp_tw(&b, "Save tags", 13.6) + 42.0;
            let sv = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - svw, by), egui::vec2(svw, 34.0));
            if lyp_pill(&mut b, "taged_close", cl, "Close", false, 13.6, !saving).clicked() {
                close = true;
            }
            let changed = taged_any(&e);
            if lyp_pill(&mut b, "taged_save", sv, sl, true, 13.6, can_edit && changed && !busy).clicked() {
                do_save = true;
            }
            let lw = sv.left() - 12.0 - fl;
            if lw > 80.0 {
                let (txt, col) = if saving {
                    ("Saving into the song(s)...".to_string(), egui::Color32::WHITE)
                } else if e.loading.is_some() {
                    ("Reading the tags...".to_string(), MUTED)
                } else if single {
                    (format!("Tag type: {}. Only changed fields are written.", e.tag_type), MUTED)
                } else {
                    ("Blank = keep each song's value. Clear / x removes the field from every song.".to_string(), MUTED)
                };
                let fg = art_line(&b, &txt, egui::FontId::proportional(12.5), col, lw);
                b.painter().galley(egui::pos2(fl, by + 17.0 - fg.size().y / 2.0), fg, egui::Color32::WHITE);
            }

            // body
            let top = bx.top() + 56.0;
            let gr = egui::Rect::from_min_max(egui::pos2(fl, top), egui::pos2(bx.right() - 18.0, foot_top));
            if gr.height() <= 40.0 {
                return;
            }
            if let Some(m) = &e.load_err {
                let g = b.painter().layout(format!("Cannot read the tags: {m}"), egui::FontId::proportional(13.0), amber, gr.width());
                b.painter().galley(gr.min, g, egui::Color32::WHITE);
                return;
            }
            if e.loading.is_some() {
                return;
            }
            if e.add_open {
                // picker: all keys this file type can hold (except the basic fields and items already listed)
                let fr = egui::Rect::from_min_size(gr.min, egui::vec2(gr.width() - 90.0, 32.0));
                art_field(&mut b, fr, "taged_filter", &mut e.add_filter, "Search item names");
                let br = egui::Rect::from_min_size(egui::pos2(gr.right() - 82.0, gr.top() + 3.0), egui::vec2(82.0, 26.0));
                if lyp_pill(&mut b, "taged_pback", br, "Back", false, 12.0, true).clicked() {
                    back_picker = true;
                }
                let lr = egui::Rect::from_min_max(egui::pos2(gr.left(), gr.top() + 42.0), gr.max);
                let mut lb = b.new_child(egui::UiBuilder::new().max_rect(lr));
                lb.set_clip_rect(lr);
                let q = e.add_filter.trim().to_lowercase();
                let cands: Vec<(ItemKey, String)> = e
                    .addable
                    .iter()
                    .filter(|(k, _)| !crate::tagedit::BASIC.contains(k) && !e.extras.iter().any(|x| x.key == *k))
                    .map(|(k, l)| (*k, tag_nice(l)))
                    .filter(|(_, l)| q.is_empty() || l.to_lowercase().contains(&q))
                    .collect();
                egui::ScrollArea::vertical().id_salt("taged_pick_sc").auto_shrink([false, false]).show(&mut lb, |ui| {
                    let w = ui.available_width();
                    if cands.is_empty() {
                        ui.label(egui::RichText::new("No item names match.").color(MUTED).size(12.5));
                    }
                    for (i, (k, l)) in cands.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 28.0), egui::Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let _ = i;
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 4.0, LYP_HOVER);
                        }
                        ui.painter().text(egui::pos2(r.left() + 10.0, r.center().y), egui::Align2::LEFT_CENTER, l, egui::FontId::proportional(13.0), egui::Color32::WHITE);
                        if resp.clicked() {
                            picked = Some((*k, l.clone()));
                        }
                    }
                });
                return;
            }

            let mut gb = b.new_child(egui::UiBuilder::new().max_rect(gr));
            gb.set_clip_rect(gr);
            let mut toggle_extra: Option<usize> = None;
            let mut add_value: Option<usize> = None;
            let mut want_en: Option<usize> = None;
            egui::ScrollArea::vertical().id_salt("taged_sc").auto_shrink([false, false]).show(&mut gb, |ui| {
                let w = ui.available_width();
                let lab_w = 116.0f32;
                let row_h = 32.0f32;
                let step = row_h + 8.0;
                // total height first, so the content can be placed by hand
                let mut total = e.basic.len() as f32 * step + 46.0;
                for x in &e.extras {
                    total += if x.removed || !single { step } else { x.vals.len().max(1) as f32 * step };
                }
                if single && !e.binary.is_empty() {
                    total += 40.0;
                }
                let (area, _) = ui.allocate_exact_size(egui::vec2(w, total), egui::Sense::hover());
                let mut y = 0.0f32;
                let right_slot = 72.0f32;
                for (i, f) in e.basic.iter_mut().enumerate() {
                    let top = area.top() + y;
                    let g = ui.painter().layout_no_wrap(f.name.to_string(), egui::FontId::proportional(13.0), MUTED);
                    ui.painter().galley(egui::pos2(area.left(), top + row_h / 2.0 - g.size().y / 2.0), g, MUTED);
                    let fx = area.left() + lab_w;
                    let fr = egui::Rect::from_min_size(egui::pos2(fx, top), egui::vec2((w - lab_w - right_slot - if right_slot > 0.0 { 8.0 } else { 0.0 }).max(60.0), row_h));
                    if f.clear {
                        ui.painter().rect_filled(fr, 4.0, LYP_LINE);
                        ui.painter().text(egui::pos2(fr.left() + 12.0, fr.center().y), egui::Align2::LEFT_CENTER, "will be removed from every song", egui::FontId::proportional(13.0), amber);
                    } else {
                        let hint = if single {
                            if f.n_orig > 1 { format!("{} values, joined with ;", f.n_orig) } else { String::new() }
                        } else {
                            "keep".to_string()
                        };
                        art_field(ui, fr, &format!("taged_b{i}"), &mut f.text, &hint);
                    }
                    if !single {
                        let pr = egui::Rect::from_min_size(egui::pos2(area.right() - right_slot, top + 3.0), egui::vec2(right_slot, 26.0));
                        if lyp_pill(ui, &format!("taged_clr{i}"), pr, "Clear", f.clear, 12.0, true).clicked() {
                            f.clear = !f.clear;
                        }
                    } else if i <= 3 {
                        // Title / Artist / Album / Album artist: fill the box with the English text (nothing is written until Save tags)
                        let pr = egui::Rect::from_min_size(egui::pos2(area.right() - right_slot, top + 3.0), egui::vec2(right_slot, 26.0));
                        let can_en = *f.can_en.get_or_insert_with(|| if i == 1 || i == 3 { crate::roman::english_artist(&f.orig).0.is_some() } else { crate::trans::wants(&f.orig) });
                        if lyp_pill(ui, &format!("taged_en{i}"), pr, "English", false, 12.0, can_en).clicked() {
                            want_en = Some(i);
                        }
                    }
                    y += step;
                }
                {
                    // other items (many songs: the ones found in any of the songs)
                    let hy = area.top() + y + 6.0;
                    let g = ui.painter().layout_no_wrap((if single { "Other tag items" } else { "Other tag items in these songs" }).to_string(), bold(14.0), egui::Color32::WHITE);
                    ui.painter().galley(egui::pos2(area.left(), hy + 13.0 - g.size().y / 2.0), g, egui::Color32::WHITE);
                    let al = "Add item...";
                    let aw = lyp_tw(ui, al, 12.0) + 26.0;
                    let ar = egui::Rect::from_min_size(egui::pos2(area.right() - aw, hy), egui::vec2(aw, 26.0));
                    if lyp_pill(ui, "taged_additem", ar, al, false, 12.0, !e.addable.is_empty()).clicked() {
                        open_picker = true;
                    }
                    y += 46.0;
                    for (i, x) in e.extras.iter_mut().enumerate() {
                        let top0 = area.top() + y;
                        let g = ui.painter().layout_job({
                            let mut j = egui::text::LayoutJob::default();
                            j.wrap.max_width = lab_w - 8.0;
                            j.wrap.max_rows = 1;
                            j.wrap.break_anywhere = true;
                            j.wrap.overflow_character = Some('\u{2026}');
                            j.append(&x.label, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: MUTED, ..Default::default() });
                            j
                        });
                        ui.painter().galley(egui::pos2(area.left(), top0 + row_h / 2.0 - g.size().y / 2.0), g, MUTED);
                        let fx = area.left() + lab_w;
                        let fw = (w - lab_w - 72.0 - 8.0).max(60.0);
                        let lines = if x.removed || !single { 1 } else { x.vals.len().max(1) };
                        if x.removed {
                            let fr = egui::Rect::from_min_size(egui::pos2(fx, top0), egui::vec2(fw, row_h));
                            ui.painter().rect_filled(fr, 4.0, LYP_LINE);
                            ui.painter().text(egui::pos2(fr.left() + 12.0, fr.center().y), egui::Align2::LEFT_CENTER, if single { "will be removed" } else { "will be removed from every song" }, egui::FontId::proportional(13.0), amber);
                        } else {
                            if x.vals.is_empty() {
                                x.vals.push(String::new());
                            }
                            let hint = if single || x.songs == 0 { String::new() } else { format!("keep ({} of {} songs)", x.songs, n_songs) };
                            for (j, v) in x.vals.iter_mut().enumerate().take(lines) {
                                let fr = egui::Rect::from_min_size(egui::pos2(fx, top0 + j as f32 * step), egui::vec2(fw, row_h));
                                art_field(ui, fr, &format!("taged_e{i}_{j}"), v, &hint);
                            }
                        }
                        // buttons: x (remove / undo) on the first line, + (one more value) on the last line
                        let xr = egui::Rect::from_min_size(egui::pos2(area.right() - 32.0, top0), egui::vec2(32.0, row_h));
                        let xresp = ui.interact(xr, ui.id().with(("taged_rm", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if xresp.hovered() {
                            ui.painter().circle_filled(xr.center(), 14.0, LYP_HOVER);
                        }
                        icons::paint(ui.painter(), xr.center(), 18.0, if x.removed { "plus" } else { "x" }, if xresp.hovered() { egui::Color32::WHITE } else { MUTED });
                        if xresp.clicked() {
                            toggle_extra = Some(i);
                        }
                        if !x.removed && single {
                            let pr = egui::Rect::from_min_size(egui::pos2(area.right() - 64.0, top0 + (lines - 1) as f32 * step), egui::vec2(32.0, row_h));
                            let presp = ui.interact(pr, ui.id().with(("taged_pl", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if presp.hovered() {
                                ui.painter().circle_filled(pr.center(), 14.0, LYP_HOVER);
                            }
                            icons::paint(ui.painter(), pr.center(), 18.0, "plus", if presp.hovered() { egui::Color32::WHITE } else { MUTED });
                            if presp.clicked() {
                                add_value = Some(i);
                            }
                        }
                        y += lines as f32 * step;
                    }
                    if !e.binary.is_empty() {
                        let t = format!("Not editable here: {}.", e.binary.join(", "));
                        let g = ui.painter().layout(t, egui::FontId::proportional(12.0), MUTED, w);
                        ui.painter().galley(egui::pos2(area.left(), area.top() + y + 4.0), g, MUTED);
                    }
                }
            });
            if let Some(i) = toggle_extra {
                if let Some(x) = e.extras.get_mut(i) {
                    if x.orig.is_empty() && x.songs == 0 && !x.removed {
                        e.extras.remove(i); // an item added here and not saved yet: x drops it
                    } else {
                        x.removed = !x.removed;
                    }
                }
            }
            if let Some(i) = add_value {
                if let Some(x) = e.extras.get_mut(i) {
                    x.vals.push(String::new());
                }
            }
            if let Some(i) = want_en {
                if !e.en_wait.iter().any(|w| w.0 == i) {
                    e.en_wait.push((i, Instant::now()));
                }
            }
        });
        if find_online && !saving {
            let paths = e.paths.clone();
            if single {
                // over the editor: Apply fills its boxes
                let artist = e.basic.get(1).map(|f| f.text.clone()).unwrap_or_default();
                let title = e.basic.get(0).map(|f| f.text.clone()).unwrap_or_default();
                self.tf_open_single(ctx, paths, artist, title);
            } else {
                self.tf_open_many(ctx, paths);
                return; // the tag editor closes, the list opens
            }
        }
        if copy_llm && !saving {
            let paths = e.paths.clone();
            self.tlp_copy_llm(ctx, &paths);
            e.msg = None;
        }
        if want_paste && !saving {
            // the paste must not land in a text box that has focus
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            e.msg = None;
            e.paste_wait = Some(Instant::now());
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ctx.request_repaint();
        }
        if open_tlp && !saving {
            let paths = e.paths.clone();
            self.tlp_open(ctx, paths);
            return; // the tag editor closes, the English list opens
        }
        if open_picker {
            e.add_open = true;
            e.add_filter.clear();
        }
        if back_picker {
            e.add_open = false;
        }
        if let Some((k, l)) = picked {
            e.extras.push(TagExtra { key: k, label: l, orig: Vec::new(), vals: vec![String::new()], removed: false, songs: 0 });
            e.add_open = false;
        }
        if esc_key(ctx, "taged") {
            if e.add_open {
                e.add_open = false;
            } else {
                close = true;
            }
        }
        if do_save && !busy {
            taged_save(ctx, &mut e);
        }
        if close && !saving {
            let sig: String = e.basic.iter().map(|f| format!("{}\u{1}{}\u{2}", f.text, f.clear)).chain(e.extras.iter().map(|x| format!("{}\u{1}{}\u{2}", x.vals.join("\u{3}"), x.removed))).collect();
            if close_ok(ctx, "taged", taged_any(&e), sig) {
                return; // a save in progress cannot be closed away
            }
            self.say("Tags not saved yet. Close again to discard them, or Save tags.");
        }
        self.taged = Some(e);
    }
}
