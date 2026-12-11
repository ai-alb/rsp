// "Find tags online": song tags from MusicBrainz / NetEase / iTunes / Deezer, the source is chosen by the user. Opened from the tag
// editor. One song: a list of candidates over the open editor; Apply fills the boxes of the editor (nothing is written before
// "Save tags"). Many songs: every song is searched by artist + title in the background, a review list like "English tags" fills
// up, only checked songs are written. Included in app.rs.

const TF_NAMES: [&str; 5] = ["Title", "Artist", "Album", "Year", "Track"];
/// Index of each of these fields in `tagedit::BASIC` (and in the basic fields of the tag editor).
const TF_BASIC: [usize; 5] = [0, 1, 2, 8, 4];

fn tf_key(k: usize) -> ItemKey {
    crate::tagedit::BASIC[TF_BASIC[k]]
}

type TfAnswer = (usize, Result<Vec<crate::tagsearch::TagCand>, String>);

struct TfWork {
    rx: Receiver<TfAnswer>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    done: usize,
    total: usize,
    fails: usize,
    first_err: Option<String>,
}

impl Drop for TfWork {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

struct TfRow {
    path: String,
    name: String,
    cur: [String; 5],
    new: [String; 5], // title, artist, album, year, track found online (editable)
    on: bool,
    weak: bool, // not a sure match (other title, artist or album): starts unchecked, shown with a ?
}

struct TagFind {
    single: bool,
    paths: Vec<String>,
    cur: Vec<Option<[String; 5]>>, // many songs: title, artist, album, year, track of every song
    prov: usize,
    artist: String, // one song: the search boxes
    title: String,
    cands: Vec<crate::tagsearch::TagCand>,
    sel: usize,
    rx1: Option<Receiver<Result<Vec<crate::tagsearch::TagCand>, String>>>,
    err: Option<String>,
    use_f: [bool; 5],
    rows: Vec<TfRow>,
    work: Option<TfWork>,
    save: Option<Receiver<(TagDone, Vec<String>)>>, // result, and the paths that were written
    msg: Option<String>,
    touched: bool, // many songs: the user checked, unchecked or typed in the review list
}

fn tf_norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The best of the found songs for a song of the library, and whether it is a sure match (same title, same artist, same album or no album tag).
fn tf_best(c: &[crate::tagsearch::TagCand], artist: &str, title: &str, album: &str) -> Option<(crate::tagsearch::TagCand, bool)> {
    let (nt, na, nb) = (tf_norm(title), tf_norm(artist), tf_norm(album));
    let artist_ok = |x: &crate::tagsearch::TagCand| {
        let ca = tf_norm(&x.artist);
        if ca.is_empty() || na.is_empty() {
            return false;
        }
        if ca == na {
            return true;
        }
        // one name inside the other (`Artist` / `Artist feat. X`): only when the shorter one is long enough not to sit inside an
        // unrelated name by chance (`IU` in `Liu ...`, `Eve` in `Steven ...`) (R315). Bytes: a CJK name of 2 characters passes
        let (short, long) = if ca.len() <= na.len() { (&ca, &na) } else { (&na, &ca) };
        short.len() >= 4 && long.contains(short.as_str())
    };
    let strong: Vec<&crate::tagsearch::TagCand> = c.iter().filter(|x| !nt.is_empty() && tf_norm(&x.title) == nt && artist_ok(*x)).collect();
    if let Some(x) = strong.iter().find(|x| !nb.is_empty() && tf_norm(&x.album) == nb) {
        return Some(((*x).clone(), true));
    }
    // same title and artist, but another album (single, compilation): album, year and track may belong to another release, so the
    // row starts unchecked. A song with no album tag has nothing to disagree with.
    if let Some(x) = strong.first() {
        return Some(((*x).clone(), nb.is_empty()));
    }
    c.first().map(|x| (x.clone(), false))
}

/// Which fields of a row are shown and written: switched on, found, and different from the tag now.
fn tf_shown(r: &TfRow, use_f: &[bool; 5]) -> [bool; 5] {
    let mut o = [false; 5];
    for k in 0..5 {
        let n = r.new[k].trim();
        o[k] = use_f[k] && !n.is_empty() && n != r.cur[k].trim();
    }
    o
}

fn tf_edit(r: &TfRow, use_f: &[bool; 5]) -> Vec<(ItemKey, Vec<String>)> {
    let sh = tf_shown(r, use_f);
    (0..5).filter(|k| sh[*k]).map(|k| (tf_key(k), vec![r.new[k].trim().to_string()])).collect()
}

/// One song: starts the search of the boxes in a thread.
fn tf_search1(p: &mut TagFind, ctx: &egui::Context) {
    let (tx, rx) = channel();
    let src = crate::tagsearch::SOURCES[p.prov];
    let (a, t) = (p.artist.clone(), p.title.clone());
    let c2 = ctx.clone();
    std::thread::spawn(move || {
        let r = crate::tagsearch::search(src, &a, &t);
        let _ = tx.send(r);
        c2.request_repaint();
    });
    p.rx1 = Some(rx);
    p.cands.clear();
    p.sel = 0;
    p.err = None;
}

/// Many songs: (re)starts the background search of every song. An older run is stopped (`TfWork` drop).
fn tf_start_many(p: &mut TagFind, ctx: &egui::Context) {
    p.work = None;
    p.rows.clear();
    p.msg = None;
    let jobs: Vec<(String, String)> = p.cur.iter().map(|c| c.as_ref().map(|c| (c[1].clone(), c[0].clone())).unwrap_or_default()).collect();
    let total = jobs.len();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = channel();
    let src = crate::tagsearch::SOURCES[p.prov];
    let (s2, c2) = (stop.clone(), ctx.clone());
    std::thread::spawn(move || {
        for (i, (a, t)) in jobs.into_iter().enumerate() {
            if s2.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let asked = !a.trim().is_empty() || !t.trim().is_empty(); // `search` makes no request for two empty boxes (R336)
            let r = crate::tagsearch::search(src, &a, &t);
            if tx.send((i, r)).is_err() {
                break;
            }
            c2.request_repaint();
            // pause per source: MusicBrainz is paced inside `mb_get`, iTunes allows about 20 requests a minute
            let pause = match src {
                "MusicBrainz" => 0,
                "iTunes" => 3100,
                _ => 250,
            };
            if pause > 0 && asked {
                std::thread::sleep(Duration::from_millis(pause));
            }
        }
    });
    p.work = Some(TfWork { rx, stop, done: 0, total, fails: 0, first_err: None });
}

fn tf_new(single: bool, paths: Vec<String>, cur: Vec<Option<[String; 5]>>, prov: usize, artist: String, title: String) -> TagFind {
    TagFind {
        single,
        paths,
        cur,
        prov,
        artist,
        title,
        cands: Vec::new(),
        sel: 0,
        rx1: None,
        err: None,
        use_f: [true; 5],
        rows: Vec::new(),
        work: None,
        save: None,
        msg: None,
        touched: false,
    }
}

/// What the window asked for while it was drawn (acted on after the draw, see `tf_act`).
struct TfOut {
    close: bool,
    apply: bool,
    write: bool,
    toggle_all: bool,
    search: bool,
    touched: bool,
    prov: Option<usize>,
}

impl App {
    fn tf_prov(&self) -> usize {
        let s = db::get_setting(&self.db, "tag_src").unwrap_or_default();
        crate::tagsearch::SOURCES.iter().position(|n| *n == s).unwrap_or(0)
    }

    /// Title, artist, album, year and track of each path (None = the song is not in the library or the queue).
    fn tf_current(&self, paths: &[String]) -> Vec<Option<[String; 5]>> {
        let want: std::collections::HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
        let mut cur: Vec<Option<[String; 5]>> = vec![None; paths.len()];
        for s in self.songs.iter().chain(self.queue.iter()) {
            if let Some(&i) = want.get(s.path.as_str()) {
                if cur[i].is_none() {
                    let track = if s.track > 0 { s.track.to_string() } else { String::new() };
                    cur[i] = Some([s.title.clone(), s.artist.clone(), s.album.clone(), s.year.clone(), track]);
                }
            }
        }
        cur
    }

    /// One song, opened over the tag editor: the boxes start with the artist and title of the editor.
    fn tf_open_single(&mut self, ctx: &egui::Context, paths: Vec<String>, artist: String, title: String) {
        let prov = self.tf_prov();
        let mut p = tf_new(true, paths, Vec::new(), prov, artist, title);
        tf_search1(&mut p, ctx);
        self.tf = Some(p);
    }

    /// Many songs: searches all of them with the chosen source.
    fn tf_open_many(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        if paths.len() > 20 {
            // R87: artist and title of every song go to the online source: ask once per start
            let src = crate::tagsearch::SOURCES.get(self.tf_prov()).map_or("the online source", |n| *n).to_string();
            self.ly_ask = Some(LyAsk::FindMany(paths, src));
            return;
        }
        self.tf_open_many_go(ctx, paths);
    }

    /// `tf_open_many` after the question (or when the list is short).
    fn tf_open_many_go(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        let cur = self.tf_current(&paths);
        let prov = self.tf_prov();
        let mut p = tf_new(false, paths, cur, prov, String::new(), String::new());
        tf_start_many(&mut p, ctx);
        self.tf = Some(p);
    }

    /// Answers that arrived (one-song search, many-song search, finished write). False = the window is done.
    fn tf_poll(&mut self, ctx: &egui::Context, p: &mut TagFind) -> bool {
        // one song: the answer of the search
        let res = p.rx1.as_ref().map(|rx| rx.try_recv());
        match res {
            Some(Ok(r)) => {
                p.rx1 = None;
                match r {
                    Ok(c) => {
                        if c.is_empty() {
                            p.err = Some("Nothing found. Change the artist or the title, or try another source.".to_string());
                        }
                        p.cands = c;
                    }
                    Err(e) => p.err = Some(e),
                }
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => ctx.request_repaint_after(Duration::from_millis(100)),
            Some(Err(_)) => {
                p.rx1 = None;
                p.err = Some("The search stopped unexpectedly".to_string());
            }
            None => {}
        }
        // many songs: answers that arrived
        if let Some(w) = p.work.as_mut() {
            loop {
                let (i, r) = match w.rx.try_recv() {
                    Ok(a) => a,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        // the thread ended early (panic): say so and stop waiting
                        if w.done < w.total {
                            w.done = w.total;
                            p.msg = Some("The search stopped unexpectedly".to_string());
                        }
                        break;
                    }
                };
                w.done += 1;
                match r {
                    Ok(list) => {
                        let Some(cur) = p.cur.get(i).and_then(|c| c.as_ref()) else { continue };
                        let Some((b, strong)) = tf_best(&list, &cur[1], &cur[0], &cur[2]) else { continue };
                        let new = [b.title, b.artist, b.album, b.year, b.track];
                        if (0..5).any(|k| !new[k].trim().is_empty() && new[k].trim() != cur[k].trim()) {
                            let path = p.paths[i].clone();
                            let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            p.rows.push(TfRow { path, name, cur: cur.clone(), new, on: strong, weak: !strong });
                        }
                    }
                    Err(e) => {
                        w.fails += 1;
                        if w.first_err.is_none() {
                            w.first_err = Some(e);
                        }
                    }
                }
            }
            if w.done < w.total {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        // a write that finished
        let res = p.save.as_ref().map(|rx| rx.try_recv());
        match res {
            Some(Ok((done, written))) => {
                p.save = None;
                let use_f = p.use_f;
                if done.ok > 0 {
                    let paths: Vec<String> = p.rows.iter().filter(|r| r.on && tf_shown(r, &use_f).iter().any(|x| *x)).map(|r| r.path.clone()).collect();
                    self.taged_saved(ctx, &paths, "");
                }
                if done.errs.is_empty() {
                    return false;
                }
                p.rows.retain(|r| !written.contains(&r.path)); // a second Write must not rewrite them
                p.msg = Some(format!("Saved {} of {} songs. {} failed, first problem: {}", done.ok, done.total, done.errs.len(), done.errs[0]));
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => ctx.request_repaint_after(Duration::from_millis(100)),
            Some(Err(_)) => {
                p.save = None;
                p.msg = Some("The write stopped unexpectedly".to_string());
            }
            None => {}
        }
        true
    }

    fn tf_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.tf.take() else { return };
        if !self.tf_poll(ctx, &mut p) {
            return;
        }

        let use_f = p.use_f;
        let saving = p.save.is_some();
        let searching = p.rx1.is_some();
        let n_write = p.rows.iter().filter(|r| r.on && tf_shown(r, &use_f).iter().any(|x| *x)).count();
        let heights: Vec<f32> = p
            .rows
            .iter()
            .map(|r| {
                let n = tf_shown(r, &use_f).iter().filter(|x| **x).count();
                if n == 0 { 0.0 } else { n as f32 * 40.0 + 8.0 }
            })
            .collect();
        let n_rows = heights.iter().filter(|h| **h > 0.0).count();
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(820.0).max(100.0);
        let bh = (screen.height() - 32.0).min(720.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let (mut close, mut do_apply, mut do_write, mut toggle_all, mut do_search) = (false, false, false, false, false);
        let mut touched = false;
        let mut new_prov: Option<usize> = None;
        let amber = egui::Color32::from_rgb(255, 176, 64);
        egui::Area::new(egui::Id::new("tagfind")).order(egui::Order::Tooltip).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            let fl = bx.left() + 18.0;

            // head
            let cr = egui::Rect::from_min_size(egui::pos2(bx.right() - 40.0, bx.top() + 12.0), egui::vec2(32.0, 32.0));
            let cresp = b.interact(cr, egui::Id::new("tf_x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if cresp.hovered() {
                b.painter().circle_filled(cr.center(), 16.0, LYP_HOVER);
            }
            icons::paint(b.painter(), cr.center(), 20.0, "x", if cresp.hovered() { egui::Color32::WHITE } else { MUTED });
            if cresp.clicked() {
                close = true;
            }
            let head = if p.single { "Find tags online".to_string() } else { format!("Find tags online for {} songs", p.paths.len()) };
            let tg = art_line(&b, &head, bold(16.8), egui::Color32::WHITE, bw - 18.0 - 8.0 - 32.0 - 8.0);
            b.painter().galley(egui::pos2(fl, bx.top() + 28.0 - tg.size().y / 2.0), tg, egui::Color32::WHITE);

            // source (one at a time)
            let mut y = bx.top() + 56.0;
            let mut px = fl;
            for (k, name) in crate::tagsearch::SOURCES.iter().enumerate() {
                let w = lyp_tw(&b, name, 12.0) + 26.0;
                let r = egui::Rect::from_min_size(egui::pos2(px, y), egui::vec2(w, 26.0));
                if lyp_pill(&mut b, &format!("tf_src{k}"), r, name, p.prov == k, 12.0, !saving).clicked() && p.prov != k {
                    new_prov = Some(k);
                }
                px += w + 8.0;
            }
            y += 34.0;
            // one song: the search boxes
            if p.single {
                let sw = lyp_tw(&b, "Search", 13.6) + 42.0;
                let fw = ((bx.width() - 36.0 - sw - 16.0) / 2.0).max(60.0);
                let ar = egui::Rect::from_min_size(egui::pos2(fl, y), egui::vec2(fw, 32.0));
                let tr = egui::Rect::from_min_size(egui::pos2(fl + fw + 8.0, y), egui::vec2(fw, 32.0));
                let sr = egui::Rect::from_min_size(egui::pos2(tr.right() + 8.0, y), egui::vec2(sw, 32.0));
                let e1 = art_field(&mut b, ar, "tf_artist", &mut p.artist, "Artist");
                let e2 = art_field(&mut b, tr, "tf_title", &mut p.title, "Title");
                if lyp_pill(&mut b, "tf_go", sr, "Search", true, 13.6, !searching).clicked() || e1 || e2 {
                    do_search = true;
                }
                y += 40.0;
            } else {
                let st = match &p.work {
                    Some(w) if w.done < w.total => format!("Searching {} of {} songs. {} to review so far", w.done, w.total, n_rows),
                    Some(w) => {
                        let bad = if w.fails > 0 { format!(". {} searches failed, first problem: {}", w.fails, w.first_err.clone().unwrap_or_default()) } else { String::new() };
                        format!("Done. {} of {} songs have different tags online{bad}", n_rows, w.total)
                    }
                    None => String::new(),
                };
                let sg = art_line(&b, &st, egui::FontId::proportional(12.5), if p.work.as_ref().is_some_and(|w| w.fails > 0) { amber } else { MUTED }, bx.width() - 36.0);
                b.painter().galley(egui::pos2(fl, y + 13.0 - sg.size().y / 2.0), sg, egui::Color32::WHITE);
                y += 30.0;
            }
            // which fields are used
            let lg = art_line(&b, "Use:", egui::FontId::proportional(12.5), MUTED, 60.0);
            b.painter().galley(egui::pos2(fl, y + 13.0 - lg.size().y / 2.0), lg, egui::Color32::WHITE);
            let mut px = fl + 44.0;
            for k in 0..5 {
                let w = lyp_tw(&b, TF_NAMES[k], 12.0) + 26.0;
                let r = egui::Rect::from_min_size(egui::pos2(px, y), egui::vec2(w, 26.0));
                if lyp_pill(&mut b, &format!("tf_use{k}"), r, TF_NAMES[k], p.use_f[k], 12.0, !saving).clicked() {
                    p.use_f[k] = !p.use_f[k];
                }
                px += w + 8.0;
            }
            let privacy = format!("Artist and title are sent to {}.", crate::tagsearch::SOURCES[p.prov]);
            let pw = bx.right() - 18.0 - px;
            if pw > 120.0 {
                let pg = art_line(&b, &privacy, egui::FontId::proportional(12.5), MUTED, pw);
                b.painter().galley(egui::pos2(bx.right() - 18.0 - pg.size().x, y + 13.0 - pg.size().y / 2.0), pg, egui::Color32::WHITE);
            }
            y += 34.0;

            // footer
            let by = bx.bottom() - 18.0 - 34.0;
            let mut foot_top = by - 12.0;
            let note = p.msg.clone().or_else(|| if p.single { p.err.clone() } else { None });
            if let Some(m) = &note {
                let mg = b.painter().layout(m.clone(), egui::FontId::proportional(12.5), amber, bx.width() - 36.0);
                let mh = mg.size().y;
                b.painter().galley(egui::pos2(fl, by - 8.0 - mh), mg, egui::Color32::WHITE);
                foot_top -= mh + 8.0;
            }
            let cw = lyp_tw(&b, "Close", 13.6) + 42.0;
            let cl = egui::Rect::from_min_size(egui::pos2(bx.right() - 18.0 - cw, by), egui::vec2(cw, 34.0));
            if lyp_pill(&mut b, "tf_close", cl, "Close", false, 13.6, !saving).clicked() {
                close = true;
            }
            if p.single {
                let aw = lyp_tw(&b, "Apply", 13.6) + 42.0;
                let ar = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - aw, by), egui::vec2(aw, 34.0));
                if lyp_pill(&mut b, "tf_apply", ar, "Apply", true, 13.6, !p.cands.is_empty()).clicked() {
                    do_apply = true;
                }
                let lw = ar.left() - 12.0 - fl;
                if lw > 80.0 {
                    let fg = art_line(&b, "Click a song, then Apply. The boxes of the tag editor are filled; nothing is written before Save tags.", egui::FontId::proportional(12.5), MUTED, lw);
                    b.painter().galley(egui::pos2(fl, by + 17.0 - fg.size().y / 2.0), fg, egui::Color32::WHITE);
                }
            } else {
                let wl = if saving { "Writing...".to_string() } else { format!("Write {n_write} song{}", if n_write == 1 { "" } else { "s" }) };
                let ww = lyp_tw(&b, &wl, 13.6).max(lyp_tw(&b, "Write 000 songs", 13.6)) + 42.0;
                let wr = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - ww, by), egui::vec2(ww, 34.0));
                let tw = lyp_tw(&b, "Check all / none", 13.6) + 42.0;
                let tr = egui::Rect::from_min_size(egui::pos2(wr.left() - 8.0 - tw, by), egui::vec2(tw, 34.0));
                if lyp_pill(&mut b, "tf_write", wr, &wl, true, 13.6, n_write > 0 && !saving).clicked() {
                    do_write = true;
                }
                if lyp_pill(&mut b, "tf_all", tr, "Check all / none", false, 13.6, !saving).clicked() {
                    toggle_all = true;
                }
                let lw = tr.left() - 12.0 - fl;
                if lw > 80.0 {
                    let fg = art_line(&b, "Left: tag now. Right: found online, you can edit it. ? = not the same song, starts unchecked.", egui::FontId::proportional(12.5), MUTED, lw);
                    b.painter().galley(egui::pos2(fl, by + 17.0 - fg.size().y / 2.0), fg, egui::Color32::WHITE);
                }
            }

            // body
            let gr = egui::Rect::from_min_max(egui::pos2(fl, y), egui::pos2(bx.right() - 18.0, foot_top));
            if gr.height() <= 40.0 {
                return;
            }
            let mut gb = b.new_child(egui::UiBuilder::new().max_rect(gr));
            gb.set_clip_rect(gr);
            if p.single {
                tf_list_one(&mut p, &mut gb, searching, &mut do_apply);
            } else {
                tf_list_many(&mut p, &mut gb, &heights, use_f, &mut touched);
            }
        });

        let o = TfOut { close, apply: do_apply, write: do_write, toggle_all, search: do_search, touched, prov: new_prov };
        self.tf_act(ctx, p, o, use_f, saving);
    }

    /// What the clicks of this frame ask for: source change, search, apply, check all, write, close.
    fn tf_act(&mut self, ctx: &egui::Context, mut p: TagFind, o: TfOut, use_f: [bool; 5], saving: bool) {
        let TfOut { mut close, apply: do_apply, write: do_write, toggle_all, search: do_search, touched, prov: new_prov } = o;
        if let Some(k) = new_prov {
            p.prov = k;
            self.put("tag_src", crate::tagsearch::SOURCES[k]);
            if p.single {
                tf_search1(&mut p, ctx);
            } else {
                tf_start_many(&mut p, ctx);
            }
        }
        if do_search && p.single && p.rx1.is_none() {
            tf_search1(&mut p, ctx);
        }
        if do_apply && p.single {
            if let Some(c) = p.cands.get(p.sel).cloned() {
                let vals = [c.title, c.artist, c.album, c.year, c.track];
                match self.taged.as_mut() {
                    Some(e) => {
                        let mut n = 0;
                        for k in 0..5 {
                            let v = vals[k].trim();
                            if use_f[k] && !v.is_empty() {
                                if let Some(f) = e.basic.get_mut(TF_BASIC[k]) {
                                    f.text = v.to_string();
                                    n += 1;
                                }
                            }
                        }
                        e.msg = Some(format!("Filled {n} box{} from {}. Check them, then Save tags.", if n == 1 { "" } else { "es" }, crate::tagsearch::SOURCES[p.prov]));
                    }
                    None => self.say("The tag editor is closed"),
                }
                return;
            }
        }
        if touched || toggle_all {
            p.touched = true;
        }
        if toggle_all {
            let any_off = p.rows.iter().any(|r| !r.on);
            for r in p.rows.iter_mut() {
                r.on = any_off;
            }
        }
        if do_write && !p.single && p.save.is_none() {
            let jobs: Vec<(std::path::PathBuf, crate::tagedit::Edit)> =
                p.rows.iter().filter(|r| r.on).map(|r| (std::path::PathBuf::from(&r.path), crate::tagedit::Edit { set: tf_edit(r, &use_f) })).filter(|(_, e)| !e.set.is_empty()).collect();
            let names: Vec<String> = p.rows.iter().filter(|r| r.on && tf_shown(r, &use_f).iter().any(|x| *x)).map(|r| r.name.clone()).collect();
            if !jobs.is_empty() {
                let (tx, rx) = channel();
                let c2 = ctx.clone();
                std::thread::spawn(move || {
                    let total = jobs.len();
                    let mut written = Vec::new();
                    let mut errs = Vec::new();
                    for (i, (path, edit)) in jobs.iter().enumerate() {
                        match crate::tagedit::write(path, edit) {
                            Ok(()) => written.push(path.to_string_lossy().into_owned()),
                            Err(m) => errs.push(format!("{}: {m}", names.get(i).cloned().unwrap_or_default())),
                        }
                    }
                    let _ = tx.send((TagDone { ok: written.len(), total, errs }, written));
                    c2.request_repaint();
                });
                p.save = Some(rx);
                p.msg = None;
            }
        }
        if esc_key(ctx, "tf") {
            close = true;
        }
        if close && !saving {
            let sig: String = p.rows.iter().map(|r| format!("{}{}\u{2}", r.on, r.new.join("\u{1}"))).collect();
            if close_ok(ctx, "tf", !p.single && p.touched && p.rows.iter().any(|r| r.on), sig) {
                return;
            }
            self.say("Checks and edits not written yet. Close again to discard them, or Write.");
        }
        self.tf = Some(p);
    }
}

/// Find tags online, one song: the list of found songs (click selects, double-click applies).
fn tf_list_one(p: &mut TagFind, gb: &mut egui::Ui, searching: bool, do_apply: &mut bool) {
        let rh = 46.0f32;
        let total = p.cands.len() as f32 * rh;
        egui::ScrollArea::vertical().id_salt("tf_sc1").auto_shrink([false, false]).show(gb, |ui| {
            let w = ui.available_width();
            let (area, _) = ui.allocate_exact_size(egui::vec2(w, total.max(1.0)), egui::Sense::hover());
            if searching {
                let g = art_line(ui, "Searching...", egui::FontId::proportional(13.0), MUTED, w);
                ui.painter().galley(egui::pos2(area.left() + 4.0, area.top() + 10.0), g, egui::Color32::WHITE);
            }
            for (i, c) in p.cands.iter().enumerate() {
                let top = area.top() + i as f32 * rh;
                let rr = egui::Rect::from_min_size(egui::pos2(area.left(), top), egui::vec2(w, rh - 4.0));
                let resp = ui.interact(rr, ui.make_persistent_id(("tf_c", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if i == p.sel {
                    ui.painter().rect_filled(rr, 6.0, LYP_LINE);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rr, 6.0, LYP_HOVER);
                }
                if resp.clicked() {
                    p.sel = i;
                }
                if resp.double_clicked() {
                    p.sel = i;
                    *do_apply = true;
                }
                let l1 = if c.artist.is_empty() { c.title.clone() } else { format!("{} \u{2014} {}", c.artist, c.title) };
                let mut parts: Vec<String> = Vec::new();
                if !c.album.is_empty() {
                    parts.push(c.album.clone());
                }
                if !c.year.is_empty() {
                    parts.push(c.year.clone());
                }
                if !c.track.is_empty() {
                    parts.push(format!("track {}", c.track));
                }
                let g1 = art_line(ui, &l1, egui::FontId::proportional(13.6), egui::Color32::WHITE, w - 24.0);
                ui.painter().galley(egui::pos2(rr.left() + 12.0, rr.top() + 6.0), g1, egui::Color32::WHITE);
                let g2 = art_line(ui, &parts.join("  \u{b7}  "), egui::FontId::proportional(12.0), MUTED, w - 24.0);
                ui.painter().galley(egui::pos2(rr.left() + 12.0, rr.top() + 25.0), g2, egui::Color32::WHITE);
            }
        });
}

/// Find tags online, many songs: one block per song with its check box and the editable found values.
fn tf_list_many(p: &mut TagFind, gb: &mut egui::Ui, heights: &[f32], use_f: [bool; 5], touched: &mut bool) {
        let total: f32 = heights.iter().sum();
        egui::ScrollArea::vertical().id_salt("tf_sc").auto_shrink([false, false]).show_viewport(gb, |ui, viewport| {
            let w = ui.available_width();
            let (area, _) = ui.allocate_exact_size(egui::vec2(w, total.max(1.0)), egui::Sense::hover());
            let ow = ((w - 36.0) * 0.40).max(60.0);
            let mut y = 0.0f32;
            for (i, r) in p.rows.iter_mut().enumerate() {
                let h = heights[i];
                if h <= 0.0 {
                    continue;
                }
                if y + h < viewport.min.y - 4.0 || y > viewport.max.y + 4.0 {
                    y += h;
                    continue;
                }
                let top = area.top() + y;
                let cb = egui::Rect::from_min_size(egui::pos2(area.left(), top + 6.0), egui::vec2(24.0, 24.0));
                if ui.put(cb, egui::Checkbox::without_text(&mut r.on)).changed() {
                    *touched = true;
                }
                let sh = tf_shown(r, &use_f);
                let mut line = 0.0f32;
                for k in 0..5 {
                    if !sh[k] {
                        continue;
                    }
                    let ry = top + 4.0 + line * 40.0;
                    let cur = if r.cur[k].trim().is_empty() { "-" } else { r.cur[k].trim() };
                    let mark = if r.weak && line == 0.0 { "? " } else { "" };
                    let g = art_line(ui, &format!("{mark}{}: {cur}", TF_NAMES[k]), egui::FontId::proportional(13.0), MUTED, ow);
                    ui.painter().galley(egui::pos2(area.left() + 32.0, ry + 16.0 - g.size().y / 2.0), g, egui::Color32::WHITE);
                    let fr = egui::Rect::from_min_size(egui::pos2(area.left() + 32.0 + ow + 8.0, ry), egui::vec2((w - 32.0 - ow - 8.0).max(60.0), 32.0));
                    let before = r.new[k].clone();
                    art_field(ui, fr, &format!("tf_f{i}_{k}"), &mut r.new[k], "");
                    if r.new[k] != before {
                        *touched = true;
                    }
                    line += 1.0;
                }
                ui.painter().hline(area.left()..=area.right(), top + h - 2.0, egui::Stroke::new(1.0, LYP_LINE));
                y += h;
            }
        });
}
