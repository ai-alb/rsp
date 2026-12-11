//! Album art, loaded lazily and off the UI thread.
//! Order: the art embedded in the song, else a cover file in the song's folder (cover / folder / front / album).
//! Thumbnails (96 px) are cached in the SQLite table `art`; the Now Playing picture is decoded at up to 640 px (1200 px when the cover on screen is bigger, see `get_hi`) and not cached.
use crate::db;
use eframe::egui;
use image::{DynamicImage, GenericImageView};
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::TaggedFileExt;
use lofty::picture::PictureType;
use lofty::probe::Probe;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const THUMB: u32 = 96;
pub const FULL: u32 = 640;
const HIGH: u32 = 1200;
const BIG_KEEP: usize = 32; // at most this many Now Playing textures (640 and 1200 px) are kept; older unused ones are freed (was 8: hovering across a list evicted covers that were then re-read from the HDD)
const COVER_NAMES: [&str; 5] = ["cover", "folder", "front", "album", "albumart"];
const IMG_EXT: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

struct Req {
    key: String,  // key in the UI map ("T..." thumb / "F..." full)
    base: String, // album key used in the database
    path: String, // a song of the album
    pic: i64,     // embedded picture length of that song (see piclen.rs)
    full: bool,
    hi: bool,    // with `full`: the 1200 px version (key "H...") instead of 640 px ("F...")
    warm: bool,  // background warm-up: only fills the database, nothing is shown
    round: usize,  // with `warm`: the warm-up round that queued it (`Shared::warm_gen`); 0 for the others
}

struct Done {
    key: String,
    base: String,
    since: usize, // `Shared::epoch` when the read began
    img: Option<(usize, usize, Vec<u8>)>,
}

#[derive(Default)]
struct Queues {
    stack: Vec<Req>,       // asked for by the UI, newest first
    warm: VecDeque<Req>,   // background warm-up, only when the stack is empty
    hover: Option<Req>,    // the cover of the row under the pointer (full size): one slot, a newer hover replaces the older one
}

#[derive(Default)]
struct Shared {
    q: Mutex<Queues>,
    cv: Condvar,
    left: AtomicUsize, // covers still to make in the warm-up
    warm_gen: AtomicUsize, // raised by every `warm`: a request of an older round no longer counts down `left` (R220)
    hold: AtomicBool, // a forced scan is reading the tags: cover workers wait (only the Now Playing cover is made)
    epoch: AtomicUsize, // raised by `forget` / `clear`: workers drop their folder-cover memory when it changes
    full_busy: AtomicUsize, // Now Playing covers being made right now: other workers start no new disk read meanwhile
    gone: Mutex<HashMap<String, usize>>, // album key -> `epoch` of its last `forget`: an older read is dropped (R221)
}

/// True when `base` was forgotten after a read that began at epoch `since`: its picture is the old one.
fn is_stale(gone: &HashMap<String, usize>, base: &str, since: usize) -> bool {
    gone.get(base).is_some_and(|&at| since < at)
}

/// A job of the thumbnail writer: key and picture bytes (empty = "no cover"); None = delete the stored row.
type ThumbJob = (String, Option<Vec<u8>>);

/// Where a worker stores the thumbnail it made.
struct Store<'a> {
    shared: &'a Shared,
    wtx: &'a Sender<ThumbJob>,
    since: usize,
}

impl Store<'_> {
    fn put(&self, base: &str, data: Vec<u8>) {
        // the send stays under the lock: a `forget` comes either before the check or after the job is in the queue
        let gone = self.shared.gone.lock().unwrap_or_else(|e| e.into_inner());
        if !is_stale(&gone, base, self.since) {
            let _ = self.wtx.send((base.to_string(), Some(data)));
        }
    }
}

enum Slot {
    Pending,
    Missing,
    Ready(egui::TextureHandle),
}

pub struct ArtCache {
    map: RefCell<HashMap<String, (Slot, Cell<u64>)>>,
    shared: Arc<Shared>,
    rx: Receiver<Done>,
    wtx: Sender<ThumbJob>,
    frame: Cell<u64>,
    px32: RefCell<HashMap<String, Vec<u8>>>, // 32x32 RGBA of thumbnails, for the cover colour
}

/// Same cover = same key, like the HTML (`albumArt`): folder + album tag + length of the embedded picture, so two songs of
/// one album with different pictures get their own cover. `pic` 0 = no embedded picture (the folder cover is used),
/// -1 = unknown. A song without an album tag gets its own key.
pub fn base_key(path: &str, dir: &str, album: &str, pic: i64) -> String {
    if album.is_empty() {
        path.to_string()
    } else if pic > 0 {
        format!("{dir}\0{album}\0{pic}")
    } else if pic == 0 {
        format!("{dir}\0{album}")
    } else {
        format!("{dir}\0{album}\0u")
    }
}

/// `format!("{pre}{base_key(..)}")` written into a reused buffer: the per-frame lookup of a cover needs no new String.
fn key_into(buf: &mut String, pre: char, path: &str, dir: &str, album: &str, pic: i64) {
    use std::fmt::Write;
    buf.clear();
    buf.push(pre);
    if album.is_empty() {
        buf.push_str(path);
    } else if pic > 0 {
        let _ = write!(buf, "{dir}\0{album}\0{pic}");
    } else if pic == 0 {
        let _ = write!(buf, "{dir}\0{album}");
    } else {
        let _ = write!(buf, "{dir}\0{album}\0u");
    }
}

thread_local! {
    static KEY_BUF: RefCell<String> = const { RefCell::new(String::new()) };
}

impl ArtCache {
    pub fn new(ctx: &egui::Context) -> ArtCache {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = channel::<Done>();
        // reading covers waits on the disk, so use more threads than cores (like the thumbpack CLI)
        let workers = (std::thread::available_parallelism().map_or(4, |n| n.get()) * 2).clamp(8, 24);
        // one writer thread stores thumbnails in batches (one transaction per batch)
        let (wtx, wrx) = channel::<ThumbJob>();
        let _ = std::thread::Builder::new().name("art-write".into()).spawn(move || writer(wrx));
        for n in 0..workers {
            let shared = shared.clone();
            let tx = tx.clone();
            let wtx = wtx.clone();
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new().name(format!("art-{n}")).spawn(move || worker(shared, tx, wtx, ctx));
        }
        ArtCache { map: RefCell::new(HashMap::new()), shared, rx, wtx, frame: Cell::new(0), px32: RefCell::new(HashMap::new()) }
    }

    /// Called once per frame: turns finished images into textures and forgets old ones when there are many.
    pub fn poll(&self, ctx: &egui::Context) {
        self.frame.set(self.frame.get() + 1);
        let mut got = false;
        while let Ok(d) = self.rx.try_recv() {
            if is_stale(&self.shared.gone.lock().unwrap_or_else(|e| e.into_inner()), &d.base, d.since) {
                continue; // `forget` removed the slot; a newer request brings the new picture
            }
            got = true;
            let slot = match d.img {
                Some((w, h, px)) => {
                    if d.key.starts_with('T') {
                        let mut m = self.px32.borrow_mut();
                        if m.len() > 4000 {
                            m.clear();
                        }
                        m.insert(d.key.clone(), small32(w, h, &px));
                    }
                    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], &px);
                    let tex = ctx.load_texture(format!("art{}", d.key.len()), ci, egui::TextureOptions::LINEAR);
                    Slot::Ready(tex)
                }
                None => Slot::Missing,
            };
            self.map.borrow_mut().insert(d.key, (slot, Cell::new(self.frame.get())));
        }
        if got {
            // the big Now Playing textures are few: keep the newest BIG_KEEP, free older ones that were not drawn lately
            let mut m = self.map.borrow_mut();
            let now = self.frame.get();
            let mut big: Vec<(u64, String)> = m.iter().filter(|(k, (s, _))| (k.starts_with('F') || k.starts_with('H')) && matches!(s, Slot::Ready(_))).map(|(k, (_, l))| (l.get(), k.clone())).collect();
            if big.len() > BIG_KEEP {
                big.sort();
                let n = big.len() - BIG_KEEP;
                for (l, k) in big.into_iter().take(n) {
                    if l + 5 < now {
                        m.remove(&k);
                    }
                }
            }
            drop(m);
            crate::app::rp(ctx);
        }
        let mut m = self.map.borrow_mut();
        // R224: every 30th frame only (`Missing` / `Pending` slots stay in the map, so the walk below can find nothing to free)
        if m.len() > 900 && self.frame.get() % 30 == 0 {
            let now = self.frame.get();
            let mut ready: Vec<(u64, String)> = m.iter().filter(|(_, (s, l))| matches!(s, Slot::Ready(_)) && l.get() + 5 < now).map(|(k, (_, l))| (l.get(), k.clone())).collect();
            ready.sort();
            for (_, k) in ready.into_iter().take(400) {
                m.remove(&k);
            }
        }
    }

    /// The texture for a song's cover, or None while it is loading / when there is none (a request is queued the first time).
    pub fn get(&self, path: &str, dir: &str, album: &str, pic: i64, full: bool) -> Option<egui::TextureHandle> {
        self.get_k(path, dir, album, pic, full, false, true)
    }

    /// The 1200 px Now Playing cover. `ask` false = only look (a texture that is already there), never queue a request.
    pub fn get_hi(&self, path: &str, dir: &str, album: &str, pic: i64, ask: bool) -> Option<egui::TextureHandle> {
        self.get_k(path, dir, album, pic, true, true, ask)
    }

    #[allow(clippy::too_many_arguments)]
    fn get_k(&self, path: &str, dir: &str, album: &str, pic: i64, full: bool, hi: bool, ask: bool) -> Option<egui::TextureHandle> {
        let pre = if hi { 'H' } else if full { 'F' } else { 'T' };
        // look-up with a reused key buffer: allocation only on a miss
        let seen = KEY_BUF.with(|kb| {
            let mut kb = kb.borrow_mut();
            key_into(&mut kb, pre, path, dir, album, pic);
            let m = self.map.borrow();
            let (slot, last) = m.get(kb.as_str())?;
            last.set(self.frame.get());
            Some(match slot {
                Slot::Ready(t) => (Some(t.clone()), false),
                Slot::Pending => (None, full && !hi),
                Slot::Missing => (None, false),
            })
        });
        if let Some((tex, wanted)) = seen {
            if wanted {
                self.promote(&format!("{pre}{}", base_key(path, dir, album, pic))); // a hover request still waiting: it is wanted now, ahead of everything else
            }
            return tex;
        }
        if !ask {
            return None;
        }
        let base = base_key(path, dir, album, pic);
        let key = format!("{pre}{base}");
        let mut m = self.map.borrow_mut();
        m.insert(key.clone(), (Slot::Pending, Cell::new(self.frame.get())));
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.stack.push(Req { key, base, path: path.to_string(), pic, full, hi, warm: false, round: 0 });
        if q.stack.len() > 80 {
            // scrolled far away: forget the oldest requests so they can be asked for again later
            for r in q.stack.drain(..20) {
                m.remove(&r.key);
            }
        }
        drop(q);
        self.shared.cv.notify_one();
        None
    }

    /// Hover preload: starts making the 640 px cover of a song the pointer rests on (or the keyboard focus is on), so a double click
    /// finds it ready. One slot: a newer hover replaces an older one that has not been taken yet. Does nothing when it is already there.
    pub fn hover(&self, path: &str, dir: &str, album: &str, pic: i64) {
        let base = base_key(path, dir, album, pic);
        let key = format!("F{base}");
        let mut m = self.map.borrow_mut();
        if let Some((_, last)) = m.get(&key) {
            last.set(self.frame.get());
            return;
        }
        m.insert(key.clone(), (Slot::Pending, Cell::new(self.frame.get())));
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = q.hover.replace(Req { key, base, path: path.to_string(), pic, full: true, hi: false, warm: false, round: 0 }) {
            m.remove(&old.key); // never taken: free its key so it can be asked for again
        }
        drop(q);
        self.shared.cv.notify_one();
    }

    /// True when the 640 px cover of a song is finished (made, or known to have none).
    pub fn settled(&self, path: &str, dir: &str, album: &str, pic: i64) -> bool {
        let key = format!("F{}", base_key(path, dir, album, pic));
        matches!(self.map.borrow().get(&key), Some((Slot::Ready(_) | Slot::Missing, _)))
    }

    /// Moves a waiting hover request (same key) onto the stack, where a full cover goes before everything else.
    fn promote(&self, key: &str) {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        if q.hover.as_ref().is_some_and(|r| r.key == key) {
            if let Some(r) = q.hover.take() {
                q.stack.push(r);
                drop(q);
                self.shared.cv.notify_one();
            }
        }
    }

    /// 32x32 pixels of a song's thumbnail: Some(Some(px)) ready, Some(None) the song has no cover, None still loading.
    pub fn pixels32(&self, path: &str, dir: &str, album: &str, pic: i64) -> Option<Option<Vec<u8>>> {
        KEY_BUF.with(|kb| {
            let mut kb = kb.borrow_mut();
            key_into(&mut kb, 'T', path, dir, album, pic);
            if let Some(p) = self.px32.borrow().get(kb.as_str()) {
                return Some(Some(p.clone()));
            }
            let missing = matches!(self.map.borrow().get(kb.as_str()), Some((Slot::Missing, _)));
            if missing { Some(None) } else { None }
        })
    }

    /// Background warm-up: makes the thumbnails of all albums that are not stored yet (items = album key, a song of it).
    /// Covers the UI asks for meanwhile are made first.
    pub fn warm(&self, items: Vec<(String, String, i64)>) {
        let shared = self.shared.clone();
        let _ = std::thread::Builder::new().name("art-warm".into()).spawn(move || {
            let have: HashSet<String> = db::open().ok().map(|c| db::art_keys(&c)).unwrap_or_default();
            let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
            let round = shared.warm_gen.fetch_add(1, Ordering::Relaxed) + 1;
            let todo: Vec<Req> = items
                .into_iter()
                .filter(|(b, _, _)| !have.contains(b))
                .map(|(base, path, pic)| Req { key: String::new(), base, path, pic, full: false, hi: false, warm: true, round })
                .collect();
            q.warm.clear();
            shared.left.store(todo.len(), Ordering::Relaxed);
            q.warm.extend(todo);
            drop(q);
            shared.cv.notify_all();
        });
    }

    /// Covers the warm-up still has to make.
    pub fn warm_left(&self) -> usize {
        self.shared.left.load(Ordering::Relaxed)
    }

    /// While on, the cover workers wait (except for the Now Playing cover): a forced scan reads the tags of all files
    /// first, so the cold disk is not shared with the cover warm-up and the list thumbnails.
    pub fn hold(&self, on: bool) {
        self.shared.hold.store(on, Ordering::Relaxed);
        if !on {
            self.shared.cv.notify_all();
        }
    }

    /// Forget the pictures of one album key (`base_key`): after a cover was written into a song, the next draw loads it again.
    pub fn forget(&self, base: &str) {
        let at = self.shared.epoch.fetch_add(1, Ordering::Relaxed) + 1;
        self.shared.gone.lock().unwrap_or_else(|e| e.into_inner()).insert(base.to_string(), at);
        self.map.borrow_mut().retain(|k, _| k.get(1..) != Some(base));
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        if q.hover.as_ref().is_some_and(|r| r.base == base) {
            q.hover = None;
        }
        self.px32.borrow_mut().remove(&format!("T{base}"));
    }

    /// Deletes the stored thumbnail of `base` after the writes already queued: call after `forget`, so none of them brings it back.
    pub fn forget_thumb(&self, base: &str) {
        let _ = self.wtx.send((base.to_string(), None));
    }

    /// Forget everything (after a database rebuild).
    pub fn clear(&self) {
        self.shared.epoch.fetch_add(1, Ordering::Relaxed);
        self.map.borrow_mut().retain(|_, (s, _)| matches!(s, Slot::Pending));
    }
}

fn msg() -> &'static Mutex<Option<String>> {
    static M: std::sync::OnceLock<Mutex<Option<String>>> = std::sync::OnceLock::new();
    M.get_or_init(|| Mutex::new(None))
}

/// A problem of the background thumbnail writer, once.
pub fn take_msg() -> Option<String> {
    msg().lock().ok().and_then(|mut m| m.take())
}

/// Stores thumbnails: takes everything that is waiting (up to 64) and writes it in one transaction.
fn writer(rx: Receiver<ThumbJob>) {
    crate::prio::set(crate::prio::Prio::Low);
    let mut conn = match db::open() {
        Ok(c) => c,
        Err(e) => {
            // nothing can be stored: tell the user once (shown by `take_msg`), the senders see a closed channel
            if let Ok(mut m) = msg().lock() {
                *m = Some(format!("Cover thumbnails cannot be saved (database: {e}). Covers are read again at every start."));
            }
            return;
        }
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    while let Ok(first) = rx.recv() {
        let mut batch: Vec<(String, Vec<u8>)> = Vec::new();
        let mut del = None;
        let mut next = Some(first);
        while let Some((key, data)) = next {
            let Some(data) = data else {
                del = Some(key); // the puts before it are stored first
                break;
            };
            batch.push((key, data));
            next = if batch.len() < 64 { rx.try_recv().ok() } else { None };
        }
        if !batch.is_empty() {
            let _ = db::art_put_many(&mut conn, &batch); // warm-up: the covers come again next time
        }
        if let Some(key) = del {
            db::art_del(&conn, &key);
        }
    }
}

/// Marks a Now Playing cover as being made (`full_busy`, incremented when the request was taken); on drop the mark is removed and waiting workers go on.
struct Busy(Arc<Shared>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.full_busy.fetch_sub(1, Ordering::Relaxed);
        self.0.cv.notify_all();
    }
}

fn worker(shared: Arc<Shared>, tx: std::sync::mpsc::Sender<Done>, wtx: Sender<ThumbJob>, ctx: egui::Context) {
    crate::prio::set(crate::prio::Prio::Low);
    let conn = db::open().ok();
    if let Some(c) = &conn {
        let _ = c.busy_timeout(std::time::Duration::from_secs(5));
    }
    let mut covers: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let mut epoch = 0usize;
    loop {
        let req = {
            let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if shared.hold.load(Ordering::Relaxed) {
                    // forced scan running: the disk belongs to the scan; only the Now Playing cover is made
                    if let Some(i) = q.stack.iter().rposition(|r| r.full) {
                        shared.full_busy.fetch_add(1, Ordering::Relaxed);
                        break q.stack.remove(i);
                    }
                    q = shared.cv.wait_timeout(q, std::time::Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                    continue;
                }
                // The Now Playing cover goes before list thumbnails, even newer ones: on a hard disk it must not queue behind them.
                if let Some(i) = q.stack.iter().rposition(|r| r.full) {
                    shared.full_busy.fetch_add(1, Ordering::Relaxed);
                    break q.stack.remove(i);
                }
                // Hover preload: after the Now Playing cover, before thumbnails. Only when no full cover is being read (so at most one hover
                // read runs at a time and it never competes with the Now Playing read); it counts as busy like a Now Playing read.
                if shared.full_busy.load(Ordering::Relaxed) == 0 {
                    if let Some(r) = q.hover.take() {
                        shared.full_busy.fetch_add(1, Ordering::Relaxed);
                        break r;
                    }
                }
                if shared.full_busy.load(Ordering::Relaxed) > 0 {
                    // a worker is reading the Now Playing cover: no new thumbnail or warm-up read until it is done
                    q = shared.cv.wait_timeout(q, std::time::Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
                    continue;
                }
                if let Some(r) = q.stack.pop() {
                    break r; // newest first: what is on screen now
                }
                if let Some(r) = q.warm.pop_front() {
                    break r;
                }
                q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let g = shared.epoch.load(Ordering::Relaxed);
        if g != epoch {
            covers.clear(); // a cover file added or changed later is found again
            epoch = g;
        }
        let store = Store { shared: &shared, wtx: &wtx, since: g };
        if req.warm {
            let _ = load_safe(conn.as_ref(), &store, &mut covers, &req);
            // a request of an older round (its queue was replaced by a newer `warm`) must not count down the new round's total
            if req.round == shared.warm_gen.load(Ordering::Relaxed) {
                let _ = shared.left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| Some(v.saturating_sub(1)));
            }
            continue;
        }
        let _busy = if req.full { Some(Busy(shared.clone())) } else { None }; // counted at pop time; released when this pass ends, even on a panic
        let img = load_safe(conn.as_ref(), &store, &mut covers, &req);
        let _ = tx.send(Done { key: req.key, base: req.base, since: g, img });
        crate::app::rp(&ctx);
    }
}

/// `load` that cannot take the worker down: a panic on a bad image gives "no image" and the request is answered as usual.
fn load_safe(conn: Option<&rusqlite::Connection>, store: &Store<'_>, covers: &mut HashMap<PathBuf, Option<PathBuf>>, req: &Req) -> Option<(usize, usize, Vec<u8>)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(conn, store, covers, req))).unwrap_or(None)
}

pub(crate) fn find_cover(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else { continue };
        let ext = p.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !IMG_EXT.contains(&ext.as_str()) {
            continue;
        }
        if let Some(rank) = COVER_NAMES.iter().position(|n| *n == stem) {
            if best.as_ref().map_or(true, |b| rank < b.0) {
                best = Some((rank, p));
            }
        }
    }
    best.map(|b| b.1)
}

/// The original cover of a song (cover file in its folder, else the embedded picture), for "Open album art".
pub fn cover_bytes(path: &str) -> Option<Vec<u8>> {
    if let Some(b) = embedded(path) {
        return Some(b);
    }
    let dir = Path::new(path).parent()?;
    find_cover(dir).and_then(|f| std::fs::read(f).ok())
}

fn embedded(path: &str) -> Option<Vec<u8>> {
    // R226: audio properties are not needed here, skip them (one less read per file in the warm-up)
    let opts = ParseOptions::new().read_cover_art(true).read_properties(false).parsing_mode(ParsingMode::Relaxed);
    let tf = Probe::open(path).ok()?.options(opts).read().ok()?;
    let tag = tf.primary_tag().or_else(|| tf.first_tag())?;
    let pics = tag.pictures();
    let pic = pics.iter().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pics.first())?;
    Some(pic.data().to_vec())
}

/// Thumbnail (96 px JPEG, the bytes stored in the `art` table) from the raw payload of an ID3 APIC / PIC frame: the image
/// starts after the encoding, mime type, picture type and description, so look for the JPEG / PNG signature near the start.
/// Same steps as `load` (decode at 2x, centre square, resize, JPEG quality 82). None = no usable picture (the warm-up decides then).
pub fn thumb_from_id3_frame(frame: &[u8]) -> Option<Vec<u8>> {
    let start = image_start(frame)?;
    let img = decode(&frame[start..], THUMB * 2).map(square)?;
    let rgb = shrink(img, THUMB);
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 82).encode(rgb.as_raw(), rgb.width() as u16, rgb.height() as u16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(out)
}

/// Where the image starts inside the payload of an ID3 picture frame (JPEG or PNG signature near the start).
fn image_start(frame: &[u8]) -> Option<usize> {
    let head = &frame[..frame.len().min(4096)];
    let jpg = head.windows(3).position(|w| w == &[0xFFu8, 0xD8, 0xFF][..]);
    let png = head.windows(8).position(|w| w == &[0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..]);
    match (jpg, png) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// The embedded picture of an MP3 read straight from its position (`piclen`: only the tag header is parsed, then one read of exactly the
/// picture bytes) instead of parsing the whole file with lofty. None = not an ID3 picture frame or unusable: the caller falls back to `embedded`.
fn embedded_fast(path: &str) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let r = crate::piclen::read_tags(Path::new(path)).ok()?.pic?;
    if !matches!(r.kind, crate::piclen::Kind::Apic | crate::piclen::Kind::Pic2) || r.len == 0 || r.len > 16 << 20 {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(SeekFrom::Start(r.off)).ok()?;
    let mut v = Vec::with_capacity(r.len as usize);
    f.take(r.len).read_to_end(&mut v).ok()?;
    if v.len() as u64 != r.len {
        return None;
    }
    let start = image_start(&v)?;
    v.drain(..start);
    Some(v)
}

/// Decodes a cover. JPEGs are decoded already shrunk (1/2, 1/4 or 1/8 size, never below `side`), which is several times faster.
fn decode(bytes: &[u8], side: u32) -> Option<DynamicImage> {
    if is_jpeg(bytes) {
        return jpeg(bytes, Some(side)).ok();
    }
    decode_limited(bytes).ok()
}

/// Largest picture side, and most memory a decode may need (bytes), shared by `jpeg` and `decode_limited`.
const MAX_SIDE: u32 = 8000;
const MAX_ALLOC: u64 = 384 << 20;

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8])
}

/// The one JPEG decoder in the exe: `jpeg-decoder`, which can decode at 1/2, 1/4 or 1/8 size (the fast thumbnail path; `zune-jpeg`,
/// the decoder of `image`, cannot, so `image` is built without JPEG). `side`: decode shrunk, never below `side` px; None = full size.
/// R223: the decoder sizes its buffers from the frame header, so the header is checked first. 12-bit JPEGs (`L16`) are refused.
fn jpeg(bytes: &[u8], side: Option<u32>) -> Result<DynamicImage, String> {
    use jpeg_decoder::PixelFormat;
    let mut d = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    d.read_info().map_err(|e| e.to_string())?;
    let i = d.info().ok_or_else(|| "no JPEG header".to_string())?;
    let (w, h) = (i.width as u32, i.height as u32);
    if w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 * i.pixel_format.pixel_bytes() as u64 * 2 > MAX_ALLOC {
        return Err(format!("picture too large ({w} x {h} px)"));
    }
    let (w, h) = match side {
        Some(s) => {
            let s = s.min(u16::MAX as u32) as u16;
            d.scale(s, s).map_err(|e| e.to_string())?
        }
        None => (i.width, i.height),
    };
    let px = d.decode().map_err(|e| e.to_string())?;
    let (w, h) = (w as u32, h as u32);
    let short = || "JPEG pixel data shorter than its size".to_string();
    match d.info().map(|i| i.pixel_format) {
        Some(PixelFormat::RGB24) => image::RgbImage::from_raw(w, h, px).map(DynamicImage::ImageRgb8).ok_or_else(short),
        Some(PixelFormat::L8) => image::GrayImage::from_raw(w, h, px).map(DynamicImage::ImageLuma8).ok_or_else(short),
        Some(PixelFormat::CMYK32) => image::RgbImage::from_raw(w, h, cmyk_to_rgb(&px)).map(DynamicImage::ImageRgb8).ok_or_else(short),
        _ => Err("12-bit JPEG is not supported".into()),
    }
}

/// CMYK as `jpeg-decoder` gives it (inverted, Adobe style) to RGB: the conversion `image` 0.24 used with this decoder
/// (image-0.24.9 src/codecs/jpeg/decoder.rs `cmyk_to_rgb`).
fn cmyk_to_rgb(px: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(px.len() / 4 * 3);
    for p in px.chunks_exact(4) {
        let k = 255 - p[3] as u16;
        for c in &p[..3] {
            out.push(((255 - *c as u16) * k / 255) as u8);
        }
    }
    out
}

/// A picture of any supported type with limits: over 8000 px a side, or over 384 MiB to decode, is refused
/// (a cover made to eat memory; the crate default is no size limit and 512 MiB). JPEG goes through `jpeg`.
pub fn decode_limited(bytes: &[u8]) -> Result<DynamicImage, String> {
    if is_jpeg(bytes) {
        return jpeg(bytes, None);
    }
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(MAX_SIDE);
    lim.max_image_height = Some(MAX_SIDE);
    lim.max_alloc = Some(MAX_ALLOC);
    r.limits(lim);
    r.decode().map_err(|e| e.to_string())
}

/// Pixel size from the picture header (JPEG, PNG, WebP); no pixels are decoded.
pub fn dims(bytes: &[u8]) -> Result<(u32, u32), String> {
    if is_jpeg(bytes) {
        let mut d = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        d.read_info().map_err(|e| e.to_string())?;
        return d.info().map(|i| (i.width as u32, i.height as u32)).ok_or_else(|| "no JPEG header".into());
    }
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?.into_dimensions().map_err(|e| e.to_string())
}

/// EXIF orientation of a picture (JPEG, WebP), `NoTransforms` when there is none or it cannot be read. Reads the header only (R185).
pub fn orientation_of(bytes: &[u8]) -> image::metadata::Orientation {
    use image::ImageDecoder;
    let none = image::metadata::Orientation::NoTransforms;
    if is_jpeg(bytes) {
        let mut d = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        if d.read_info().is_err() {
            return none;
        }
        return d.exif_data().and_then(image::metadata::Orientation::from_exif_chunk).unwrap_or(none);
    }
    let Ok(r) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else { return none };
    let Ok(mut d) = r.into_decoder() else { return none };
    d.orientation().unwrap_or(none)
}

fn square(img: DynamicImage) -> DynamicImage {
    let (w, h) = img.dimensions();
    let side = w.min(h);
    if w == h {
        img
    } else {
        img.crop_imm((w - side) / 2, (h - side) / 2, side, side)
    }
}

fn rgba(img: &DynamicImage) -> (usize, usize, Vec<u8>) {
    let r = img.to_rgba8();
    (r.width() as usize, r.height() as usize, r.into_raw())
}

fn load(conn: Option<&rusqlite::Connection>, store: &Store<'_>, covers: &mut HashMap<PathBuf, Option<PathBuf>>, req: &Req) -> Option<(usize, usize, Vec<u8>)> {
    if !req.full && !req.warm {
        if let Some(c) = conn {
            if let Some(b) = db::art_get(c, &req.base) {
                if b.is_empty() {
                    return None; // known: this album has no cover
                }
                if let Ok(img) = decode_limited(&b) {
                    return Some(rgba(&img));
                }
            }
        }
    }
    // HTML artOf: the song's own embedded picture first, the folder cover only when there is none
    let mut bytes = None;
    let mut read_failed = false;
    if req.pic != 0 {
        bytes = embedded_fast(&req.path);
        if bytes.is_none() {
            bytes = embedded(&req.path);
        }
    }
    if bytes.is_none() {
        let dir = Path::new(&req.path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let file = covers.entry(dir).or_insert_with_key(|d| find_cover(d)).clone();
        if let Some(f) = file {
            // R225: a folder cover over `MAX_SOURCE` is not read (up to 24 workers could each hold a whole scan): counts as no cover
            let too_big = std::fs::metadata(&f).is_ok_and(|m| m.len() > crate::artedit::MAX_SOURCE as u64);
            if !too_big {
                match std::fs::read(&f) {
                    Ok(b) => bytes = Some(b),
                    Err(_) => read_failed = true,
                }
            }
        }
    }
    if bytes.is_none() && req.pic == 0 {
        bytes = embedded(&req.path); // the fast tag reader may have missed a picture
    }
    // "No cover" is stored for good: only after a clean read. Song file or cover file not readable now (drive unplugged, disk asleep,
    // file locked) = try again later.
    if bytes.is_none() && !read_failed && std::fs::File::open(&req.path).is_err() {
        read_failed = true;
    }
    let side = if req.full { if req.hi { HIGH } else { FULL } } else { THUMB };
    let img = bytes.and_then(|b| decode(&b, if req.full { side } else { side * 2 })).map(square);
    let Some(img) = img else {
        if !req.full && !read_failed {
            store.put(&req.base, Vec::new());
        }
        return None;
    };
    let rgb = shrink(img, side);
    if !req.full {
        let mut out = Vec::new();
        let ok = jpeg_encoder::Encoder::new(&mut out, 82).encode(rgb.as_raw(), rgb.width() as u16, rgb.height() as u16, jpeg_encoder::ColorType::Rgb).is_ok();
        if ok {
            store.put(&req.base, out); // stored by the writer thread
        }
    }
    let img = DynamicImage::ImageRgb8(rgb);
    Some(rgba(&img))
}

/// Square image -> `side` x `side` RGB (SIMD Catmull-Rom resize; smaller images are left as they are).
fn shrink(img: DynamicImage, side: u32) -> image::RgbImage {
    use fast_image_resize::images::{Image, ImageRef};
    use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    let rgb = img.into_rgb8();
    let (w, h) = rgb.dimensions();
    if w <= side || h == 0 {
        return rgb;
    }
    let Ok(src) = ImageRef::new(w, h, rgb.as_raw(), PixelType::U8x3) else { return rgb };
    let mut dst = Image::new(side, side, PixelType::U8x3);
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));
    if Resizer::new().resize(&src, &mut dst, &opts).is_err() {
        return rgb;
    }
    image::RgbImage::from_raw(side, side, dst.into_vec()).unwrap_or(rgb)
}

/// Area-average of an RGBA image down to 32x32.
fn small32(w: usize, h: usize, px: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        let (y0, y1) = (y * h / 32, ((y + 1) * h / 32).max(y * h / 32 + 1).min(h));
        for x in 0..32usize {
            let (x0, x1) = (x * w / 32, ((x + 1) * w / 32).max(x * w / 32 + 1).min(w));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = (yy * w + xx) * 4;
                    r += px[i] as u32;
                    g += px[i + 1] as u32;
                    b += px[i + 2] as u32;
                    a += px[i + 3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let o = (y * 32 + x) * 4;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    out
}
