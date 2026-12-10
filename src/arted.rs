// Album art editor, slice 3: the dialog. Searches the web (artsearch.rs), shows the covers as a grid, lets the user pick one or choose an
// image file, and saves the pick into the playing song (artedit.rs: 1200 px cap, temp copy + check). Included in app.rs.
// Opened by the Now Playing menu entry "Change album art..." (`art_open`) or from the queue select mode for many songs (`art_open_many`:
// the one chosen cover is saved into every selected song); after a save `art_saved_many` refreshes the cover caches.

use crate::artsearch::{ArtCand, Msg};

type ArtThumb = (usize, usize, usize, Option<Vec<u8>>); // item index, width, height, RGBA of the grid picture; None = the width / height are the size of the full picture

struct ArtItem {
    c: ArtCand,
    local: Option<Arc<Vec<u8>>>, // a picture chosen from disk
    dim: Option<(u32, u32)>,     // pixel size of the picture that Save would use
    tex: Option<egui::TextureHandle>,
}

/// Result of a finished save: the songs that got the cover, one line per song that failed.
struct ArtDone {
    ok: Vec<String>,
    errs: Vec<String>,
    cancelled: bool, // the user pressed Cancel: the songs not reached stay unchanged
}

/// A picture chosen from disk, read and decoded by a worker: name, bytes, size, grid picture (width, height, RGBA).
type ArtFile = Result<(String, Vec<u8>, u32, u32, usize, usize, Vec<u8>), String>;

type ArtJob = (usize, String, Vec<String>); // item index, grid picture url, full picture urls

/// Grid pictures are fetched by at most `ART_WORKERS` threads. A new search stops the old pool: its jobs are dropped (R120).
const ART_WORKERS: usize = 4;

struct ArtPool {
    q: std::sync::Mutex<(std::collections::VecDeque<ArtJob>, usize)>, // jobs waiting, workers running
    stop: std::sync::atomic::AtomicBool,
}

struct ArtEd {
    paths: Vec<String>, // the song(s) the cover is saved into; the first one is also the "current cover" and the search default
    title: String,
    artist: String, // the two search fields
    album: String,
    cur: Option<egui::TextureHandle>,
    cur_info: String,
    items: Vec<ArtItem>,
    sel: Option<usize>,
    srx: Option<Receiver<Msg>>,
    pending: usize, // sources that have not answered yet
    fails: Vec<String>,
    on: [bool; 4], // which sources are searched (same order as artsearch::SOURCES), remembered in setting `art_src`
    trx: Option<Receiver<ArtThumb>>,
    ttx: Option<std::sync::mpsc::Sender<ArtThumb>>,
    save: Option<Receiver<Result<ArtDone, String>>>,
    prog: Option<(Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicBool>)>, // running save: songs done, cancel flag
    pool: Option<Arc<ArtPool>>, // workers of the current search
    frx: Option<Receiver<ArtFile>>, // a picture chosen from disk, being read
    msg: Option<String>, // problem shown in the footer
}

/// Small RGBA picture for the grid (longest side 240).
fn art_rgba(img: &image::DynamicImage) -> (usize, usize, Vec<u8>) {
    let t = img.thumbnail(240, 240).to_rgba8();
    (t.width() as usize, t.height() as usize, t.into_raw())
}

fn art_spawn_thumb(pool: &Arc<ArtPool>, tx: std::sync::mpsc::Sender<ArtThumb>, ctx: egui::Context, idx: usize, url: String, full: Vec<String>) {
    use std::sync::atomic::Ordering;
    let start = {
        let Ok(mut g) = pool.q.lock() else { return };
        g.0.push_back((idx, url, full));
        if g.1 < ART_WORKERS {
            g.1 += 1;
            true
        } else {
            false
        }
    };
    if !start {
        return;
    }
    let pool = pool.clone();
    std::thread::spawn(move || loop {
        let (idx, url, full) = {
            let Ok(mut g) = pool.q.lock() else { return };
            if pool.stop.load(Ordering::Relaxed) {
                g.0.clear();
            }
            match g.0.pop_front() {
                Some(j) => j,
                None => {
                    g.1 -= 1; // under the lock: a job pushed now starts a new worker
                    return;
                }
            }
        };
        let mut gone = false;
        if let Ok(b) = crate::artsearch::fetch(&url) {
            if let Ok(img) = image::load_from_memory(&b) {
                let (w, h, px) = art_rgba(&img);
                gone |= tx.send((idx, w, h, Some(px))).is_err();
                ctx.request_repaint();
            }
        }
        if let Some((w, h)) = crate::artsearch::probe_size(&full) {
            gone |= tx.send((idx, w as usize, h as usize, None)).is_err();
            ctx.request_repaint();
        }
        if gone {
            pool.stop.store(true, Ordering::Relaxed); // the dialog is gone: drop the rest
        }
    });
}

fn art_line(ui: &egui::Ui, text: &str, font: egui::FontId, color: egui::Color32, w: f32) -> Arc<egui::Galley> {
    let mut j = egui::text::LayoutJob::default();
    j.wrap.max_width = w;
    j.wrap.max_rows = 1;
    j.wrap.break_anywhere = true;
    j.wrap.overflow_character = Some('\u{2026}');
    j.append(text, 0.0, egui::TextFormat { font_id: font, color, ..Default::default() });
    ui.painter().layout_job(j)
}

/// Names of the sources that are switched on.
fn art_on_names(on: &[bool; 4]) -> Vec<&'static str> {
    crate::artsearch::SOURCES.iter().zip(on.iter()).filter(|(_, o)| **o).map(|(n, _)| *n).collect()
}

/// Reads setting `art_src` (comma separated names). Missing or empty = all sources.
fn art_on_parse(s: Option<String>) -> [bool; 4] {
    let mut on = [false; 4];
    if let Some(s) = s {
        for (i, n) in crate::artsearch::SOURCES.iter().enumerate() {
            on[i] = s.split(',').any(|x| x == *n);
        }
    }
    if !on.iter().any(|o| *o) {
        on = [true; 4];
    }
    on
}

/// Starts a new search with the two fields. A new search replaces the channels, so late answers of the old one are dropped.
fn art_search(ctx: &egui::Context, e: &mut ArtEd) {
    e.items.retain(|i| i.local.is_some()); // chosen files stay
    e.sel = None;
    e.fails.clear();
    e.msg = None;
    e.srx = None;
    e.trx = None;
    e.ttx = None;
    if let Some(p) = e.pool.take() {
        p.stop.store(true, std::sync::atomic::Ordering::Relaxed); // old searches stop fetching pictures
    }
    e.pending = 0;
    if e.artist.trim().is_empty() && e.album.trim().is_empty() {
        e.msg = Some("Type an artist and an album to search.".into());
        return;
    }
    let (tx, rx) = channel();
    let (ttx, trx) = channel();
    let c2 = ctx.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || c2.request_repaint());
    let names = art_on_names(&e.on);
    crate::artsearch::search(&e.artist, &e.album, &names, tx, wake);
    e.srx = Some(rx);
    e.trx = Some(trx);
    e.ttx = Some(ttx);
    e.pool = Some(Arc::new(ArtPool { q: Default::default(), stop: Default::default() }));
    e.pending = names.len();
}

/// Takes in what the background threads delivered. Returns the result of a finished save.
fn art_poll(ctx: &egui::Context, e: &mut ArtEd) -> Option<Result<ArtDone, String>> {
    use std::sync::mpsc::TryRecvError;
    let mut found: Vec<ArtCand> = Vec::new();
    let mut done = false;
    if let Some(rx) = &e.srx {
        loop {
            match rx.try_recv() {
                Ok(Msg::Found(v)) => {
                    e.pending = e.pending.saturating_sub(1);
                    found.extend(v);
                }
                Ok(Msg::Failed(src, err)) => {
                    e.pending = e.pending.saturating_sub(1);
                    e.fails.push(format!("{src} ({err})"));
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    break;
                }
                Err(TryRecvError::Disconnected) => {
                    e.pending = 0;
                    done = true;
                    break;
                }
            }
        }
    }
    if done {
        e.srx = None;
    }
    for c in found {
        let idx = e.items.len();
        if let (Some(tx), Some(pool)) = (&e.ttx, &e.pool) {
            let u = if !c.thumb.is_empty() { c.thumb.clone() } else { c.full.first().cloned().unwrap_or_default() };
            if !u.is_empty() {
                art_spawn_thumb(pool, tx.clone(), ctx.clone(), idx, u, c.full.clone());
            }
        }
        e.items.push(ArtItem { c, local: None, dim: None, tex: None });
    }
    if let Some(rx) = &e.trx {
        while let Ok((i, w, h, px)) = rx.try_recv() {
            if let Some(it) = e.items.get_mut(i) {
                match px {
                    Some(px) => it.tex = Some(ctx.load_texture(format!("arted_t{i}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR)),
                    None => it.dim = Some((w as u32, h as u32)),
                }
            }
        }
    }
    if let Some(rx) = &e.frx {
        match rx.try_recv() {
            Ok(r) => {
                e.frx = None;
                match r {
                    Ok((name, bytes, w, h, tw, th, px)) => {
                        let tex = ctx.load_texture("arted_file", egui::ColorImage::from_rgba_unmultiplied([tw, th], &px), egui::TextureOptions::LINEAR);
                        e.items.push(ArtItem { c: ArtCand { src: "File", album: name, ..Default::default() }, local: Some(Arc::new(bytes)), dim: Some((w, h)), tex: Some(tex) });
                        e.sel = Some(e.items.len() - 1);
                        e.msg = None;
                    }
                    Err(m) => e.msg = Some(m),
                }
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                e.frx = None;
                e.msg = Some("Reading the picture stopped unexpectedly".into());
            }
        }
    }
    let mut res = None;
    if let Some(rx) = &e.save {
        match rx.try_recv() {
            Ok(r) => res = Some(r),
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => res = Some(Err("the save stopped unexpectedly".into())),
        }
    }
    if res.is_some() {
        e.save = None;
        e.prog = None;
    }
    res
}

/// Downloads (or takes) the picked cover, caps it at 1200 px and writes it into the song, all in a thread.
fn art_save(ctx: &egui::Context, e: &mut ArtEd) {
    let Some(it) = e.sel.and_then(|i| e.items.get(i)) else { return };
    let (full, local, paths, c2) = (it.c.full.clone(), it.local.clone(), e.paths.clone(), ctx.clone());
    let (tx, rx) = channel();
    let prog = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (prog2, cancel2) = (prog.clone(), cancel.clone());
    std::thread::spawn(move || {
        use std::sync::atomic::Ordering;
        let r = (|| -> Result<ArtDone, String> {
            let bytes = match local {
                Some(b) => (*b).clone(),
                None => crate::artsearch::fetch_first(&full)?,
            };
            let prep = crate::artedit::prepare(&bytes)?;
            // the picture is fetched and prepared once; every song is written one after the other, a failed song stays unchanged
            let mut done = ArtDone { ok: Vec::new(), errs: Vec::new(), cancelled: false };
            for p in &paths {
                if cancel2.load(Ordering::Relaxed) {
                    done.cancelled = true;
                    break;
                }
                match crate::artedit::embed(Path::new(p), &prep) {
                    Ok(()) => done.ok.push(p.clone()),
                    Err(m) => {
                        let name = Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        done.errs.push(if paths.len() == 1 { m } else { format!("{name}: {m}") });
                    }
                }
                prog2.fetch_add(1, Ordering::Relaxed);
            }
            Ok(done)
        })();
        let _ = tx.send(r);
        c2.request_repaint();
    });
    e.save = Some(rx);
    e.prog = Some((prog, cancel));
    e.msg = None;
}

/// "Choose image file": the fallback when the web has nothing. The picture becomes one more card and is selected.
fn art_choose_file(ctx: &egui::Context, e: &mut ArtEd) {
    let Some(f) = rfd::FileDialog::new().add_filter("Picture", &["jpg", "jpeg", "png", "webp"]).pick_file() else { return };
    // read + decode in a worker: a big picture or a network share must not stall the window (R121)
    let (tx, rx) = channel();
    let c2 = ctx.clone();
    std::thread::spawn(move || {
        let r = (|| -> ArtFile {
            let bytes = std::fs::read(&f).map_err(|err| format!("Cannot read the file ({err})"))?;
            if bytes.len() > crate::artedit::MAX_SOURCE {
                return Err("That picture is too large (over 40 MB).".into());
            }
            let Ok(img) = image::load_from_memory(&bytes) else {
                return Err("That file is not a picture the player can read (jpg, png, webp).".into());
            };
            let (w, h) = (img.width(), img.height());
            let (tw, th, px) = art_rgba(&img);
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            Ok((name, bytes, w, h, tw, th, px))
        })();
        let _ = tx.send(r);
        c2.request_repaint();
    });
    e.frx = Some(rx);
    e.msg = None;
}

/// Text field in the dialog's style (same as the lyrics search). Returns true when Enter was pressed in it.
fn art_field(b: &mut egui::Ui, rect: egui::Rect, id: &str, text: &mut String, hint: &str) -> bool {
    let fid = egui::Id::new(id);
    let focused = b.ctx().memory(|m| m.has_focus(fid));
    b.painter().rect_filled(rect, 4.0, LYP_LINE);
    if focused {
        b.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    }
    let inner = egui::Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.top()), egui::pos2(rect.right() - 12.0, rect.bottom()));
    let mut tc = b.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let te = egui::TextEdit::singleline(text)
        .id(fid)
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new(hint).color(MUTED))
        .desired_width(f32::INFINITY)
        .font(egui::FontId::proportional(13.6))
        .text_color(egui::Color32::WHITE)
        .show(&mut tc);
    te.response.lost_focus() && b.ctx().input(|i| i.key_pressed(egui::Key::Enter))
}

impl App {
    /// Opens the album art editor for the song at `path` (Now Playing menu).
    fn art_open(&mut self, ctx: &egui::Context, path: &str) {
        self.art_open_many(ctx, vec![path.to_string()]);
    }

    /// Opens the album art editor for one song or for many (queue select mode): the chosen cover goes into every one of them.
    fn art_open_many(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        let Some(path) = paths.first().cloned() else { return };
        let path = path.as_str();
        let Some(s) = self.songs.iter().chain(self.queue.iter()).find(|s| s.path == path).cloned() else { return };
        let (cur, cur_info) = match crate::art::cover_bytes(path).and_then(|b| image::load_from_memory(&b).ok()) {
            Some(img) => {
                let (w, h) = (img.width(), img.height());
                let (tw, th, px) = art_rgba(&img);
                (Some(ctx.load_texture("arted_cur", egui::ColorImage::from_rgba_unmultiplied([tw, th], &px), egui::TextureOptions::LINEAR)), format!("{w} \u{d7} {h}"))
            }
            None => (None, "none".to_string()),
        };
        let title = if paths.len() > 1 { format!("{} songs", paths.len()) } else { s.title.clone() };
        let mut e = ArtEd {
            paths,
            title,
            artist: s.artist.clone(),
            album: s.album.clone(),
            cur,
            cur_info,
            items: Vec::new(),
            sel: None,
            srx: None,
            pending: 0,
            fails: Vec::new(),
            on: art_on_parse(db::get_setting(&self.db, "art_src")),
            trx: None,
            ttx: None,
            save: None,
            prog: None,
            pool: None,
            frx: None,
            msg: None,
        };
        art_search(ctx, &mut e);
        self.arted = Some(e);
    }

    /// A cover was written into the song at `path`: forget its cached pictures and rescan its folder (only the changed file is read),
    /// so the new picture shows in the lists, the player and the queue. A song without album tag has one key = its path: its stored thumbnail goes too.
    fn art_saved_many(&mut self, ctx: &egui::Context, paths: &[String]) {
        let mut dirs: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        // one pass over library + queue instead of one scan per saved path
        let want: std::collections::HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
        let mut found = vec![None; paths.len()];
        for s in self.songs.iter().chain(self.queue.iter()) {
            if let Some(&i) = want.get(s.path.as_str()) {
                if found[i].is_none() {
                    found[i] = Some(s.clone());
                }
            }
        }
        for (path, hit) in paths.iter().zip(found) {
            let dir = Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(s) = hit {
                let base = crate::art::base_key(path, &dir, &s.album, s.piclen);
                self.art.forget(&base);
                if s.album.is_empty() {
                    db::art_del(&self.db, &base);
                }
            }
            if !dir.is_empty() && seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }
        if self.scan_rx.is_some() {
            self.say("Album art saved. A scan is running: rescan the folder afterwards to show it everywhere.");
        } else if dirs.is_empty() {
            self.say("Album art saved");
        } else {
            self.start_scan_of(ctx, dirs, false);
            self.say("Album art saved");
        }
    }

    fn arted_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.arted.take() else { return };
        match art_poll(ctx, &mut e) {
            Some(Ok(d)) => {
                if !d.ok.is_empty() {
                    self.art_saved_many(ctx, &d.ok);
                }
                let total = e.paths.len();
                if d.cancelled {
                    e.msg = Some(format!("Cancelled: saved {} of {total} songs{}.", d.ok.len(), if d.errs.is_empty() { String::new() } else { format!(", {} failed, first problem: {}", d.errs.len(), d.errs[0]) }));
                } else {
                    if d.errs.is_empty() {
                        return;
                    }
                    let first = d.errs[0].clone();
                    e.msg = Some(if total == 1 { first } else { format!("Saved {} of {total} songs. {} failed, first problem: {first}", d.ok.len(), d.errs.len()) });
                }
            }
            Some(Err(m)) => e.msg = Some(m),
            None => {}
        }
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(780.0).max(100.0);
        let bh = (screen.height() - 32.0).min(640.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let (mut close, mut do_search, mut do_save, mut do_file) = (false, false, false, false);
        let mut src_click: Option<usize> = None; // 0 = All, 1.. = one source
        let saving = e.save.is_some();
        let mut cancel_req = false;
        let busy_file = e.frx.is_some();
        let amber = egui::Color32::from_rgb(255, 176, 64);
        egui::Area::new(egui::Id::new("arted")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

            // head: title + close
            let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
            let cresp = b.interact(cr, egui::Id::new("arted_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if cresp.hovered() {
                b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
            }
            icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
            if cresp.clicked() {
                close = true;
            }
            let many = e.paths.len() > 1;
            let head = if many { format!("Album art for {}", e.title) } else { format!("Album art for \u{201c}{}\u{201d}", e.title) };
            let tg = art_line(&b, &head, bold(16.8), egui::Color32::WHITE, bw - 18.0 - 8.0 - 32.0 - 8.0);
            b.painter().galley(egui::pos2(bx.left() + 18.0, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);

            // search row: artist, album, Search
            let sy = bx.top() + 48.0 + 6.0;
            let sw = lyp_tw(&b, "Search", 12.8) + 30.0;
            let fl = bx.left() + 18.0;
            let fw = bx.width() - 36.0 - sw - 8.0 - 8.0;
            let aw = (fw * 0.42).floor();
            let ar = egui::Rect::from_min_size(egui::pos2(fl, sy), egui::vec2(aw, 32.0));
            let br = egui::Rect::from_min_size(egui::pos2(fl + aw + 8.0, sy), egui::vec2(fw - aw, 32.0));
            let e1 = art_field(&mut b, ar, "arted_artist", &mut e.artist, "Artist");
            let e2 = art_field(&mut b, br, "arted_album", &mut e.album, "Album");
            let sr = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - sw, sy), egui::vec2(sw, 32.0));
            if lyp_pill(&mut b, "arted_go", sr, "Search", false, 12.8, true).clicked() || e1 || e2 {
                do_search = true;
            }

            // sources: All + one chip each, white = searched
            let chy = sy + 32.0 + 8.0;
            let all_on = e.on.iter().all(|o| *o);
            let mut chx = fl;
            for k in 0..=crate::artsearch::SOURCES.len() {
                let name = if k == 0 { "All" } else { crate::artsearch::SOURCES[k - 1] };
                let lit = if k == 0 { all_on } else { e.on[k - 1] };
                let cwid = lyp_tw(&b, name, 12.0) + 26.0;
                let cr2 = egui::Rect::from_min_size(egui::pos2(chx, chy), egui::vec2(cwid, 26.0));
                if lyp_pill(&mut b, &format!("arted_src{k}"), cr2, name, lit, 12.0, !saving).clicked() {
                    src_click = Some(k);
                }
                chx += cwid + 6.0;
            }

            // current cover
            let cy = chy + 26.0 + 12.0;
            let cbox = egui::Rect::from_min_size(egui::pos2(fl, cy), egui::vec2(64.0, 64.0));
            b.painter().rect_filled(cbox, 4.0, LYP_LINE);
            if let Some(t) = &e.cur {
                let s = t.size_vec2();
                let k = (64.0 / s.x).min(64.0 / s.y);
                b.painter().image(t.id(), egui::Rect::from_center_size(cbox.center(), s * k), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            let tx = cbox.right() + 14.0;
            let tw = bx.right() - 18.0 - tx;
            let g1 = art_line(&b, if many { "Current cover (first song)" } else { "Current cover" }, semibold(13.6), egui::Color32::WHITE, tw);
            b.painter().galley(egui::pos2(tx, cy + 8.0), g1, egui::Color32::WHITE);
            let g2 = art_line(&b, &format!("{} px", e.cur_info.replace(" px", "")), egui::FontId::proportional(12.5), MUTED, tw);
            b.painter().galley(egui::pos2(tx, cy + 28.0), g2, egui::Color32::WHITE);
            let g3 = art_line(&b, if many { "The chosen cover replaces the cover of every selected song. Saved into the tags, longest side 1200 px." } else { "The chosen cover replaces it. Saved into the song's tags, longest side 1200 px." }, egui::FontId::proportional(12.5), MUTED, tw);
            b.painter().galley(egui::pos2(tx, cy + 44.0), g3, egui::Color32::WHITE);

            // status line
            let web = e.items.iter().filter(|i| i.local.is_none()).count();
            let mut status = if e.pending > 0 {
                format!("Searching... {} of {} sources still working, {web} covers so far.", e.pending, art_on_names(&e.on).len())
            } else if e.srx.is_none() && web == 0 && e.msg.is_none() {
                "Nothing found. Change the artist or album and press Search, or choose an image file.".to_string()
            } else {
                format!("{web} covers found.")
            };
            if !e.fails.is_empty() && e.pending == 0 {
                status.push_str(&format!(" Not available: {}.", e.fails.join(", ")));
            }
            let sy2 = cy + 64.0 + 12.0;
            let sg = b.painter().layout(status, egui::FontId::proportional(12.5), MUTED, bx.width() - 36.0);
            let mut sh = sg.size().y;
            b.painter().galley(egui::pos2(fl, sy2), sg, egui::Color32::WHITE);
            // a long problem text does not fit the one-line footer: show it in full here (wrapped), the footer points to it
            let long_msg = e.msg.as_ref().filter(|m| m.chars().count() > 48).cloned();
            if let Some(m) = &long_msg {
                let mg = b.painter().layout(m.clone(), egui::FontId::proportional(12.5), amber, bx.width() - 36.0);
                let mh = mg.size().y;
                b.painter().galley(egui::pos2(fl, sy2 + sh + 4.0), mg, egui::Color32::WHITE);
                sh += 4.0 + mh;
            }

            // footer buttons (right to left: Close, Save, Choose)
            let by = bx.bottom() - 18.0 - 34.0;
            let cl_label = if saving && many { "Cancel" } else { "Close" };
            let cw = lyp_tw(&b, cl_label, 13.6) + 42.0;
            let cl = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - cw, by), egui::vec2(cw, 34.0));
            let sl = if saving { "Saving..." } else { "Save cover" };
            let svw = lyp_tw(&b, "Save cover", 13.6) + 42.0;
            let sv = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - svw, by), egui::vec2(svw, 34.0));
            let chl = "Choose image file...";
            let chw = lyp_tw(&b, chl, 13.6) + 42.0;
            let ch = egui::Rect::from_min_size(egui::pos2(sv.left() - 8.0 - chw, by), egui::vec2(chw, 34.0));
            if lyp_pill(&mut b, "arted_close", cl, cl_label, false, 13.6, !saving || many).clicked() {
                if saving {
                    cancel_req = true; // many songs: stop after the song being written
                } else {
                    close = true;
                }
            }
            if lyp_pill(&mut b, "arted_save", sv, sl, true, 13.6, e.sel.is_some() && !saving).clicked() {
                do_save = true;
            }
            if lyp_pill(&mut b, "arted_file", ch, chl, false, 13.6, !saving && !busy_file).clicked() {
                do_file = true;
            }
            // footer text: problem, saving, or what is selected
            let lw = ch.left() - 12.0 - fl;
            if lw > 80.0 {
                let (txt, col) = if saving {
                    (if many { format!("Saving into the songs... {} of {}", e.prog.as_ref().map_or(0, |p| p.0.load(std::sync::atomic::Ordering::Relaxed)), e.paths.len()) } else { "Saving into the song...".to_string() }, egui::Color32::WHITE)
                } else if long_msg.is_some() {
                    ("Problem: full text above the covers.".to_string(), amber)
                } else if let Some(m) = &e.msg {
                    (m.clone(), amber)
                } else if let Some(it) = e.sel.and_then(|i| e.items.get(i)) {
                    (format!("Selected: {} \u{b7} {}", it.c.src, it.c.album), MUTED)
                } else {
                    ("Pick a cover below.".to_string(), MUTED)
                };
                let fg = art_line(&b, &txt, egui::FontId::proportional(12.5), col, lw);
                b.painter().galley(egui::pos2(fl, by + 17.0 - fg.size().y / 2.0), fg, egui::Color32::WHITE);
            }

            // grid of covers
            let gy = sy2 + sh + 10.0;
            let gr = egui::Rect::from_min_max(egui::pos2(fl, gy), egui::pos2(bx.right() - 18.0, by - 12.0));
            if gr.height() > 40.0 {
                let mut gb = b.new_child(egui::UiBuilder::new().max_rect(gr));
                gb.set_clip_rect(gr);
                egui::ScrollArea::vertical().id_salt("arted_sc").auto_shrink([false, false]).show(&mut gb, |ui| {
                    let w = ui.available_width();
                    let gap = 12.0f32;
                    let cols = (((w + gap) / (140.0 + gap)).floor() as usize).max(1);
                    let cw = ((w - gap * (cols - 1) as f32) / cols as f32).floor().max(60.0);
                    let chh = cw + 38.0;
                    let rows = (e.items.len() + cols - 1) / cols;
                    let (area, _) = ui.allocate_exact_size(egui::vec2(w, rows as f32 * (chh + gap)), egui::Sense::hover());
                    for (i, it) in e.items.iter().enumerate() {
                        let (r, c) = (i / cols, i % cols);
                        let rect = egui::Rect::from_min_size(area.min + egui::vec2(c as f32 * (cw + gap), r as f32 * (chh + gap)), egui::vec2(cw, chh));
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let resp = ui.interact(rect, ui.id().with(("art_card", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let thumb = egui::Rect::from_min_size(rect.min, egui::vec2(cw, cw));
                        ui.painter().rect_filled(thumb, 6.0, LYP_LINE);
                        match &it.tex {
                            Some(t) => {
                                let s = t.size_vec2();
                                let k = (cw / s.x).min(cw / s.y);
                                ui.painter().image(t.id(), egui::Rect::from_center_size(thumb.center(), s * k), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                            }
                            None => {
                                ui.painter().text(thumb.center(), egui::Align2::CENTER_CENTER, "...", egui::FontId::proportional(14.0), MUTED);
                            }
                        }
                        if resp.hovered() {
                            ui.painter().rect_filled(thumb, 6.0, egui::Color32::from_black_alpha(40));
                        }
                        if let Some((pw, ph)) = it.dim {
                            let g = ui.painter().layout_no_wrap(format!("{pw} \u{d7} {ph}"), egui::FontId::proportional(11.0), egui::Color32::WHITE);
                            let pill = egui::Rect::from_min_size(egui::pos2(thumb.right() - g.size().x - 14.0, thumb.bottom() - g.size().y - 10.0), g.size() + egui::vec2(10.0, 4.0));
                            ui.painter().rect_filled(pill, 4.0, egui::Color32::from_black_alpha(170));
                            ui.painter().galley(pill.min + egui::vec2(5.0, 2.0), g, egui::Color32::WHITE);
                        }
                        if e.sel == Some(i) {
                            ui.painter().rect_stroke(thumb, 6.0, egui::Stroke::new(3.0, ACCENT), egui::StrokeKind::Inside);
                        }
                        let t1 = if it.c.album.is_empty() { "(no title)" } else { it.c.album.as_str() };
                        let l1 = art_line(ui, t1, egui::FontId::proportional(12.5), egui::Color32::WHITE, cw);
                        ui.painter().galley(egui::pos2(rect.left(), thumb.bottom() + 4.0), l1, egui::Color32::WHITE);
                        let mut parts: Vec<&str> = vec![it.c.src];
                        if !it.c.artist.is_empty() {
                            parts.push(&it.c.artist);
                        }
                        if !it.c.info.is_empty() {
                            parts.push(&it.c.info);
                        }
                        let l2 = art_line(ui, &parts.join(" \u{b7} "), egui::FontId::proportional(11.5), MUTED, cw);
                        ui.painter().galley(egui::pos2(rect.left(), thumb.bottom() + 21.0), l2, egui::Color32::WHITE);
                        if resp.clicked() {
                            e.sel = Some(i);
                        }
                    }
                });
            }
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            close = true;
        }
        if let Some(k) = src_click {
            if k == 0 {
                e.on = [true; 4];
            } else if e.on.iter().all(|o| *o) {
                e.on = [false; 4]; // all on, one clicked: only that one
                e.on[k - 1] = true;
            } else {
                e.on[k - 1] = !e.on[k - 1];
                if !e.on.iter().any(|o| *o) {
                    e.on = [true; 4];
                }
            }
            db::set_setting(&self.db, "art_src", &art_on_names(&e.on).join(","));
            do_search = true;
        }
        if cancel_req {
            if let Some((_, c)) = &e.prog {
                c.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if do_file {
            art_choose_file(ctx, &mut e);
        }
        if do_search && !saving {
            art_search(ctx, &mut e);
        }
        if do_save && !saving {
            art_save(ctx, &mut e);
        }
        if close && !saving {
            return; // a save in progress cannot be closed away
        }
        self.arted = Some(e);
    }
}