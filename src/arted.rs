// Album art editor, slice 3: the dialog. Searches the web (artsearch.rs), shows the covers as a grid, lets the user pick one or choose an
// image file, and saves the pick into the playing song (artedit.rs: 1200 px cap, temp copy + check). Included in app.rs.
// Opened by the Now Playing menu entry "Change album art..." (`art_open`) or from the queue select mode for many songs (`art_open_many`:
// the one chosen cover is saved into every selected song); after a save `art_saved_many` refreshes the cover caches.

use crate::artsearch::{ArtCand, Msg};

type ArtThumb = (usize, usize, usize, Option<Vec<u8>>); // item index, width, height, RGBA of the grid picture; None = the width / height are the size of the full picture, 0 x 0 = no preview

struct ArtItem {
    c: ArtCand,
    local: Option<Arc<Vec<u8>>>, // a picture chosen from disk
    dim: Option<String>,         // pill text: pixel size of the picture that Save would use
    tex: Option<egui::TextureHandle>,
    bad: bool,                   // the grid picture could not be fetched or read
    sub: String,                 // second line of the card, built once (R218)
}

/// Second line of a card: source, artist, extra info.
fn art_sub(c: &ArtCand) -> String {
    [c.src, c.artist.as_str(), c.info.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" \u{b7} ")
}

/// Pill text with the pixel size of a picture.
fn art_dim(w: u32, h: u32) -> String {
    format!("{w} \u{d7} {h}")
}

/// The song's current cover, read and decoded by a worker (R212): size, grid picture (width, height, RGBA). None = no cover.
type ArtCur = Option<(u32, u32, usize, usize, Vec<u8>)>;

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
    crx: Option<Receiver<ArtCur>>, // the current cover, being read
    items: Vec<ArtItem>,
    sel: Option<usize>,
    srx: Option<Receiver<Msg>>,
    pending: usize, // sources that have not answered yet
    fails: Vec<String>,
    on: [bool; NSRC], // which sources are searched (same order as artsearch::SOURCES), remembered in setting `art_src`
    trx: Option<Receiver<ArtThumb>>,
    ttx: Option<std::sync::mpsc::Sender<ArtThumb>>,
    save: Option<Receiver<Result<ArtDone, String>>>,
    prog: Option<(Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicBool>)>, // running save: songs done, cancel flag
    pool: Option<Arc<ArtPool>>, // workers of the current search
    frx: Option<Receiver<ArtFile>>, // a picture chosen from disk, being read
    msg: Option<String>, // problem shown in the footer
}

include!("artfns.rs");

impl App {
    /// Opens the album art editor for the song at `path` (Now Playing menu).
    fn art_open(&mut self, ctx: &egui::Context, path: &str) {
        self.art_open_many(ctx, vec![path.to_string()]);
    }

    /// Opens the album art editor for one song or for many (queue select mode): the chosen cover goes into every one of them.
    fn art_open_many(&mut self, ctx: &egui::Context, paths: Vec<String>) {
        let Some(path) = paths.first().cloned() else { return };
        let path = path.as_str();
        let Some(s) = self.songs.iter().chain(self.queue.iter()).find(|s| s.path == path).cloned() else {
            self.say("Song not in the library any more"); // R213
            return;
        };
        // a big embedded cover takes a while to decode: not on the UI thread (R212)
        let (ctx2, file) = (ctx.clone(), path.to_string());
        let (ctx_tx, crx) = channel::<ArtCur>();
        std::thread::spawn(move || {
            let cur = crate::art::cover_bytes(&file).and_then(|b| crate::art::decode_limited(&b).ok()).map(|img| {
                let (tw, th, px) = art_rgba(&img);
                (img.width(), img.height(), tw, th, px)
            });
            let _ = ctx_tx.send(cur);
            ctx2.request_repaint();
        });
        let title = if paths.len() > 1 { format!("{} songs", paths.len()) } else { s.title.clone() };
        let mut e = ArtEd {
            paths,
            title,
            artist: s.artist.clone(),
            album: s.album.clone(),
            cur: None,
            cur_info: String::new(),
            crx: Some(crx),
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
                    self.art.forget_thumb(&base);
                }
            }
            if !dir.is_empty() && seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }
        if self.rescan_dirs(ctx, dirs) {
            self.say("Album art saved");
        } else {
            self.say("Album art saved. It shows everywhere after the running scan.");
        }
    }

    /// Applies the answer of a finished save to the dialog. False: all songs saved, the dialog is gone.
    fn art_poll_apply(&mut self, ctx: &egui::Context, e: &mut ArtEd) -> bool {
        match art_poll(ctx, e) {
            Some(Ok(d)) => {
                if !d.ok.is_empty() {
                    self.art_saved_many(ctx, &d.ok);
                }
                let total = e.paths.len();
                if d.cancelled {
                    e.msg = Some(format!("Cancelled: saved {} of {total} songs{}.", d.ok.len(), if d.errs.is_empty() { String::new() } else { format!(", {} failed, first problem: {}", d.errs.len(), d.errs[0]) }));
                } else {
                    if d.errs.is_empty() {
                        return false;
                    }
                    let first = d.errs[0].clone();
                    e.msg = Some(if total == 1 { first } else { format!("Saved {} of {total} songs. {} failed, first problem: {first}", d.ok.len(), d.errs.len()) });
                }
            }
            Some(Err(m)) => e.msg = Some(m),
            None => {}
        }
        true
    }

    fn arted_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.arted.take() else { return };
        if !self.art_poll_apply(ctx, &mut e) {
            return;
        }
        let screen = ctx.content_rect();
        let bw = (screen.width() - 32.0).min(780.0).max(100.0);
        let bh = (screen.height() - 32.0).min(640.0).max(100.0);
        let bx = egui::Rect::from_center_size(screen.center(), egui::vec2(bw, bh));
        let mut acts = ArtActs::default();
        let saving = e.save.is_some();
        let busy_file = e.frx.is_some();
        egui::Area::new(egui::Id::new("arted")).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(153));
            ui.painter().add(egui::Shadow { offset: [0, 24], blur: 64, spread: 0, color: egui::Color32::from_black_alpha(153) }.as_shape(bx, 10.0));
            ui.painter().rect_filled(bx, 10.0, LYP_BG);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(bx));
            b.set_clip_rect(bx);
            b.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

            let many = e.paths.len() > 1;
            arted_head(&b, bx, bw, &e, many, &mut acts);
            let cy = arted_search(&mut b, bx, &mut e, saving, &mut acts);
            arted_cover(&b, bx, &e, many, cy);
            let (below, long_msg) = arted_status(&b, bx, &e, cy);
            let by = arted_footer(&mut b, bx, &e, many, saving, busy_file, &long_msg, &mut acts);

            // grid of covers
            let fl = bx.left() + 18.0;
            let gy = below + 10.0;
            let gr = egui::Rect::from_min_max(egui::pos2(fl, gy), egui::pos2(bx.right() - 18.0, by - 12.0));
            if gr.height() > 40.0 {
                art_grid(&mut b, gr, &mut e);
            }
        });
        if esc_key(ctx, "arted") {
            // not while CJK typing is composing (R266)
            acts.close = true;
        }
        if let Some(k) = acts.src_click {
            if k == 0 {
                e.on = [true; NSRC];
            } else if e.on.iter().all(|o| *o) {
                e.on = [false; NSRC]; // all on, one clicked: only that one
                e.on[k - 1] = true;
            } else {
                e.on[k - 1] = !e.on[k - 1];
                if !e.on.iter().any(|o| *o) {
                    e.on = [true; NSRC];
                }
            }
            db::set_setting(&self.db, "art_src", &art_on_names(&e.on).join(","));
            acts.do_search = true;
        }
        if acts.cancel_req {
            if let Some((_, c)) = &e.prog {
                c.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if acts.do_file {
            art_choose_file(ctx, &mut e);
        }
        if acts.do_search && !saving {
            art_search(ctx, &mut e);
        }
        if acts.do_save && !saving {
            art_save(ctx, &mut e);
        }
        if acts.close && !saving {
            return; // a save in progress cannot be closed away
        }
        self.arted = Some(e);
    }
}