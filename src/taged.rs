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

/// Raises the flag when dropped: the editor's background reading ends with the editor.
struct StopOnDrop(Arc<std::sync::atomic::AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

struct TagEd {
    stop: StopOnDrop,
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
    pick: Option<TagPick>,
    save: Option<Receiver<(TagDone, Vec<String>)>>, // result + the paths written
    done: Vec<String>,    // songs already written with the edit of `done_sig` (a retry after a partly failed save skips them)
    done_sig: String,
    msg: Option<String>,
    paste_wait: Option<Instant>,    // "LLM paste" asked the clipboard, the text arrives as a paste event
    llm_note: String,               // "LLM paste" write: lines of the answer that were skipped ("" = none), told after the write
}

include!("tagfns.rs");

/// The rows of the "Add item..." picker, with what they were built from.
struct TagPick {
    q: String,
    listed: Vec<ItemKey>,
    addable: usize,
    rows: Vec<(ItemKey, String)>,
}

/// What was clicked in the tag editor this frame, applied after the draw.
#[derive(Default)]
struct TagOut {
    close: bool,
    do_save: bool,
    open_picker: bool,
    back_picker: bool,
    copy_llm: bool,
    find_online: bool,
    want_paste: bool,
    picked: Option<(ItemKey, String)>,
}

const TAGED_LAB_W: f32 = 116.0;
const TAGED_ROW_H: f32 = 32.0;
const TAGED_STEP: f32 = TAGED_ROW_H + 8.0;

/// Title, close button and the pills left of it.
fn taged_head(b: &mut egui::Ui, e: &TagEd, bx: egui::Rect, busy: bool, o: &mut TagOut) {
    let single = e.paths.len() == 1;
    let bw = bx.width();
    let fl = bx.left() + 18.0;
    // head: title + close
    let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
    let cresp = b.interact(cr, egui::Id::new("taged_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if cresp.hovered() {
        b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
    }
    icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
    if cresp.clicked() {
        o.close = true;
    }
    let head = if single { format!("Tags of \u{201c}{}\u{201d}", e.title) } else { format!("Tags of {}", e.title) };
    // pills left of the close button, right to left
    let labels: &[&str] = &["Find online", "LLM paste", "LLM copy"];
    let mut x_right = cr.left() - 8.0;
    for lab in labels.iter() {
        let w = lyp_tw(&b, lab, 12.0) + 26.0;
        let er = egui::Rect::from_min_size(egui::pos2(x_right - w, bx.top() + 15.0), egui::vec2(w, 26.0));
        if lyp_pill(b, &format!("taged_hdr_{lab}"), er, lab, false, 12.0, !busy).clicked() {
            match *lab {
                "Find online" => o.find_online = true,
                "LLM paste" => o.want_paste = true,
                _ => o.copy_llm = true,
            }
        }
        x_right = er.left() - 8.0;
    }
    let enw = cr.left() - (x_right + 8.0) + 8.0;
    let tg = art_line(&b, &head, bold(16.8), egui::Color32::WHITE, bw - 18.0 - 8.0 - 32.0 - 8.0 - enw);
    b.painter().galley(egui::pos2(fl, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);
}

/// Problem text, buttons and the hint line. Returns the bottom edge of the room left for the body.
fn taged_foot(b: &mut egui::Ui, e: &TagEd, bx: egui::Rect, o: &mut TagOut) -> f32 {
    let single = e.paths.len() == 1;
    let saving = e.save.is_some();
    let busy = saving || e.loading.is_some();
    let can_edit = e.load_err.is_none() && e.loading.is_none();
    let amber = egui::Color32::from_rgb(255, 176, 64);
    let fl = bx.left() + 18.0;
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
    if lyp_pill(b, "taged_close", cl, "Close", false, 13.6, !saving).clicked() {
        o.close = true;
    }
    let changed = taged_any(e);
    if lyp_pill(b, "taged_save", sv, sl, true, 13.6, can_edit && changed && !busy).clicked() {
        o.do_save = true;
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
    foot_top
}

/// "Add item...": all keys this file type can hold (except the basic fields and items already listed).
fn taged_picker(b: &mut egui::Ui, e: &mut TagEd, gr: egui::Rect, o: &mut TagOut) {
    // picker: all keys this file type can hold (except the basic fields and items already listed)
    let fr = egui::Rect::from_min_size(gr.min, egui::vec2(gr.width() - 90.0, 32.0));
    art_field(b, fr, "taged_filter", &mut e.add_filter, "Search item names");
    let br = egui::Rect::from_min_size(egui::pos2(gr.right() - 82.0, gr.top() + 3.0), egui::vec2(82.0, 26.0));
    if lyp_pill(b, "taged_pback", br, "Back", false, 12.0, true).clicked() {
        o.back_picker = true;
    }
    let lr = egui::Rect::from_min_max(egui::pos2(gr.left(), gr.top() + 42.0), gr.max);
    let mut lb = b.new_child(egui::UiBuilder::new().max_rect(lr));
    lb.set_clip_rect(lr);
    let q = e.add_filter.trim().to_lowercase();
    let fresh = e.pick.as_ref().is_some_and(|p| p.q == q && p.addable == e.addable.len() && p.listed.iter().eq(e.extras.iter().map(|x| &x.key)));
    if !fresh {
        let rows = e
            .addable
            .iter()
            .filter(|(k, _)| !crate::tagedit::BASIC.contains(k) && !e.extras.iter().any(|x| x.key == *k))
            .map(|(k, l)| (*k, tag_nice(l)))
            .filter(|(_, l)| q.is_empty() || l.to_lowercase().contains(&q))
            .collect();
        e.pick = Some(TagPick { q, listed: e.extras.iter().map(|x| x.key).collect(), addable: e.addable.len(), rows });
    }
    let Some(p) = &e.pick else { return };
    let cands = &p.rows;
    egui::ScrollArea::vertical().id_salt("taged_pick_sc").auto_shrink([false, false]).show(&mut lb, |ui| {
        let w = ui.available_width();
        if cands.is_empty() {
            ui.label(egui::RichText::new("No item names match.").color(MUTED).size(12.5));
        }
        for (k, l) in cands {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 28.0), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(r, 4.0, LYP_HOVER);
            }
            ui.painter().text(egui::pos2(r.left() + 10.0, r.center().y), egui::Align2::LEFT_CENTER, l, egui::FontId::proportional(13.0), egui::Color32::WHITE);
            if resp.clicked() {
                o.picked = Some((*k, l.clone()));
            }
        }
    });
}

/// The basic fields. Returns the height used.
fn taged_basic(ui: &mut egui::Ui, e: &mut TagEd, area: egui::Rect, w: f32) -> f32 {
    let single = e.paths.len() == 1;
    let amber = egui::Color32::from_rgb(255, 176, 64);
    let (lab_w, row_h, step) = (TAGED_LAB_W, TAGED_ROW_H, TAGED_STEP);
    let mut y = 0.0f32;
    let right_slot = if single { 0.0f32 } else { 72.0f32 }; // the Clear pill (many songs)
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
        }
        y += step;
    }
    y
}

/// The other tag items, from height `y` on. Returns the row to remove / restore and the row that gets one more value.
fn taged_extras(ui: &mut egui::Ui, e: &mut TagEd, area: egui::Rect, w: f32, mut y: f32, o: &mut TagOut) -> (Option<usize>, Option<usize>) {
    let single = e.paths.len() == 1;
    let n_songs = e.paths.len();
    let amber = egui::Color32::from_rgb(255, 176, 64);
    let (lab_w, row_h, step) = (TAGED_LAB_W, TAGED_ROW_H, TAGED_STEP);
    let (mut toggle, mut add) = (None, None);
    // other items (many songs: the ones found in any of the songs)
    let hy = area.top() + y + 6.0;
    let g = ui.painter().layout_no_wrap((if single { "Other tag items" } else { "Other tag items in these songs" }).to_string(), bold(14.0), egui::Color32::WHITE);
    ui.painter().galley(egui::pos2(area.left(), hy + 13.0 - g.size().y / 2.0), g, egui::Color32::WHITE);
    let al = "Add item...";
    let aw = lyp_tw(ui, al, 12.0) + 26.0;
    let ar = egui::Rect::from_min_size(egui::pos2(area.right() - aw, hy), egui::vec2(aw, 26.0));
    if lyp_pill(ui, "taged_additem", ar, al, false, 12.0, !e.addable.is_empty()).clicked() {
        o.open_picker = true;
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
            toggle = Some(i);
        }
        if !x.removed && single {
            let pr = egui::Rect::from_min_size(egui::pos2(area.right() - 64.0, top0 + (lines - 1) as f32 * step), egui::vec2(32.0, row_h));
            let presp = ui.interact(pr, ui.id().with(("taged_pl", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if presp.hovered() {
                ui.painter().circle_filled(pr.center(), 14.0, LYP_HOVER);
            }
            icons::paint(ui.painter(), pr.center(), 18.0, "plus", if presp.hovered() { egui::Color32::WHITE } else { MUTED });
            if presp.clicked() {
                add = Some(i);
            }
        }
        y += lines as f32 * step;
    }
    if !e.binary.is_empty() {
        let t = format!("Not editable here: {}.", e.binary.join(", "));
        let g = ui.painter().layout(t, egui::FontId::proportional(12.0), MUTED, w);
        ui.painter().galley(egui::pos2(area.left(), area.top() + y + 4.0), g, MUTED);
    }
    (toggle, add)
}

/// The scrolling list of fields.
fn taged_rows(b: &mut egui::Ui, e: &mut TagEd, gr: egui::Rect, o: &mut TagOut) {
    let single = e.paths.len() == 1;
    let mut gb = b.new_child(egui::UiBuilder::new().max_rect(gr));
    gb.set_clip_rect(gr);
    let mut toggle_extra: Option<usize> = None;
    let mut add_value: Option<usize> = None;
    egui::ScrollArea::vertical().id_salt("taged_sc").auto_shrink([false, false]).show(&mut gb, |ui| {
        let w = ui.available_width();
        // total height first, so the content can be placed by hand
        let mut total = e.basic.len() as f32 * TAGED_STEP + 46.0;
        for x in &e.extras {
            total += if x.removed || !single { TAGED_STEP } else { x.vals.len().max(1) as f32 * TAGED_STEP };
        }
        if single && !e.binary.is_empty() {
            total += 40.0;
        }
        let (area, _) = ui.allocate_exact_size(egui::vec2(w, total), egui::Sense::hover());
        let y = taged_basic(ui, e, area, w);
        (toggle_extra, add_value) = taged_extras(ui, e, area, w, y, o);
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
            .map(|(k, n)| TagField { key: *k, name: *n, orig: String::new(), text: String::new(), n_orig: 0, clear: false })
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
            pick: None,
            save: None,
            done: Vec::new(),
            done_sig: String::new(),
            msg: None,
            paste_wait: None,
            llm_note: String::new(),
            stop: StopOnDrop(Default::default()),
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
            let stop = e.stop.0.clone();
            std::thread::spawn(move || {
                let items = crate::tagedit::read_union(&list, &stop);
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
    /// `note` is added to the message (for example lines of an LLM answer that were skipped).
    fn taged_saved(&mut self, ctx: &egui::Context, paths: &[String], note: &str) {
        let mut dirs: Vec<String> = Vec::new();
        for p in paths {
            if let Some(d) = Path::new(p).parent().map(|d| d.to_string_lossy().into_owned()) {
                if !d.is_empty() && !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        if self.rescan_dirs(ctx, dirs) {
            self.say(&format!("Tags saved{note}"));
        } else {
            self.say(&format!("Tags saved{note}. They show everywhere after the running scan."));
        }
    }

    /// "LLM paste": the clipboard text arrives as a paste event, then the changed fields are written (`tlp_write_llm`).
    fn taged_paste(&mut self, ctx: &egui::Context, e: &mut TagEd) {
        if let Some(t0) = e.paste_wait {
            let got = ctx.input(|i| i.events.iter().find_map(|ev| if let egui::Event::Paste(t) = ev { Some(t.clone()) } else { None }));
            if got.is_some() && taged_any(e) {
                e.paste_wait = None;
                e.msg = Some("Save or discard the typed tags first, then use LLM paste.".to_string()); // the editor closes after the write (R337)
            } else if let Some(text) = got {
                e.paste_wait = None;
                if let Err(m) = self.tlp_write_llm(ctx, e, &text) {
                    e.msg = Some(m);
                }
            } else if t0.elapsed() > Duration::from_secs(2) {
                e.paste_wait = None;
                e.msg = Some("Nothing to paste. Copy the answer of the LLM first.".into());
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    /// Applies the clicks and keys of this frame. False = the editor is gone.
    fn taged_act(&mut self, ctx: &egui::Context, e: &mut TagEd, mut o: TagOut) -> bool {
        let single = e.paths.len() == 1;
        let saving = e.save.is_some();
        let busy = saving || e.loading.is_some();
        if o.find_online && !saving {
            let paths = e.paths.clone();
            if single {
                // over the editor: Apply fills its boxes
                let artist = e.basic.get(1).map(|f| f.text.clone()).unwrap_or_default();
                let title = e.basic.get(0).map(|f| f.text.clone()).unwrap_or_default();
                self.tf_open_single(ctx, paths, artist, title);
            } else if taged_any(e) {
                e.msg = Some("Save or discard the typed tags first, then use Find online.".to_string()); // the list replaces this editor (R337)
            } else {
                self.tf_open_many(ctx, paths);
                return false; // the tag editor closes, the list opens
            }
        }
        if o.copy_llm && !saving {
            let paths = e.paths.clone();
            self.tlp_copy_llm(ctx, &paths);
            e.msg = None;
        }
        if o.want_paste && !saving {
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
        if o.open_picker {
            e.add_open = true;
            e.add_filter.clear();
        }
        if o.back_picker {
            e.add_open = false;
        }
        if let Some((k, l)) = o.picked {
            e.extras.push(TagExtra { key: k, label: l, orig: Vec::new(), vals: vec![String::new()], removed: false, songs: 0 });
            e.add_open = false;
        }
        if esc_key(ctx, "taged") {
            if e.add_open {
                e.add_open = false;
            } else {
                o.close = true;
            }
        }
        if o.do_save && !busy {
            taged_save(ctx, e);
        }
        if o.close && !saving {
            if close_ok(ctx, "taged", taged_any(e), taged_sig(e)) {
                return false; // a save in progress cannot be closed away
            }
            self.say("Tags not saved yet. Close again to discard them, or Save tags.");
        }
        true
    }

    fn taged_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.taged.take() else { return };
        if let Some((done, written)) = taged_poll(ctx, &mut e) {
            let note = std::mem::take(&mut e.llm_note);
            if done.ok > 0 {
                self.taged_saved(ctx, &e.paths.clone(), &note);
            }
            if done.errs.is_empty() {
                return;
            }
            e.done.extend(written); // R348: the next Save does not rewrite these
            let first = done.errs[0].clone();
            e.msg = Some(if done.total == 1 {
                format!("Not saved: {first}{note}")
            } else {
                format!("Saved {} of {} songs. {} failed, first problem: {first}{note}", done.ok, done.total, done.errs.len())
            });
        }
        self.taged_paste(ctx, &mut e);
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(660.0).max(100.0);
        let bh = (screen.height() - 32.0).min(720.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let mut o = TagOut::default();
        let busy = e.save.is_some() || e.loading.is_some();
        egui::Area::new(egui::Id::new("taged")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            taged_head(&mut b, &e, bx, busy, &mut o);
            let foot_top = taged_foot(&mut b, &e, bx, &mut o);

            // body
            let gr = egui::Rect::from_min_max(egui::pos2(bx.left() + 18.0, bx.top() + 56.0), egui::pos2(bx.right() - 18.0, foot_top));
            if gr.height() <= 40.0 {
                return;
            }
            if let Some(m) = &e.load_err {
                let amber = egui::Color32::from_rgb(255, 176, 64);
                let g = b.painter().layout(format!("Cannot read the tags: {m}"), egui::FontId::proportional(13.0), amber, gr.width());
                b.painter().galley(gr.min, g, egui::Color32::WHITE);
                return;
            }
            if e.loading.is_some() {
                return;
            }
            if e.add_open {
                taged_picker(&mut b, &mut e, gr, &mut o);
            } else {
                taged_rows(&mut b, &mut e, gr, &mut o);
            }
        });
        if self.taged_act(ctx, &mut e, o) {
            self.taged = Some(e);
        }
    }
}
