use crate::art::ArtCache;
use crate::audio::Engine;
use crate::db::{self, Song};
use crate::keymap::{self, Act, Bind, Keymap};
use crate::qdrag::QueueDrag;
use crate::qsort::{self, QSort};
use crate::scan;
use crate::tabwheel::TabWheel;
use crate::theme;
use eframe::egui;
use crate::icons::{self, ph};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Songs,
    Dir,
    Pinned,
    RecentAdd,
    RecentPlay,
    Favs,
    MostPlayed,
    Unplayed,
    Albums,
    Artists,
    Genres,
    Years,
    Playlists,
}

impl Tab {
    fn key(self) -> &'static str {
        match self {
            Tab::Songs => "songs",
            Tab::Dir => "dir",
            Tab::Pinned => "pinned",
            Tab::RecentAdd => "recentadd",
            Tab::RecentPlay => "recentplay",
            Tab::Favs => "favs",
            Tab::MostPlayed => "mostplayed",
            Tab::Unplayed => "unplayed",
            Tab::Albums => "albums",
            Tab::Artists => "artists",
            Tab::Genres => "genres",
            Tab::Years => "years",
            Tab::Playlists => "playlists",
        }
    }
    /// HTML SMART labels (the lists under More).
    fn label(self) -> &'static str {
        match self {
            Tab::RecentAdd => "Recently added",
            Tab::RecentPlay => "Recently played",
            Tab::Favs => "Favourites",
            Tab::MostPlayed => "Most played",
            Tab::Unplayed => "Not played",
            Tab::Pinned => "Pinned",
            Tab::Dir => "Directory",
            Tab::Songs => "Songs",
            Tab::Albums => "Albums",
            Tab::Artists => "Artists",
            Tab::Genres => "Genres",
            Tab::Years => "Years",
            Tab::Playlists => "Playlists",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Tab::RecentAdd => ph::NEWC,
            Tab::RecentPlay => ph::CLOCK,
            Tab::Favs => ph::HEART,
            Tab::MostPlayed => ph::BARS,
            Tab::Unplayed => ph::UNP,
            Tab::Pinned => ph::PIN,
            Tab::Dir => ph::FOLDER,
            Tab::Songs => ph::PLAYLIST,
            Tab::Albums => ph::DISC,
            Tab::Artists => ph::USER,
            Tab::Genres => ph::TAG,
            Tab::Years => ph::CALENDAR,
            Tab::Playlists => ph::PLIST,
        }
    }
    /// Albums / Artists / Genres: a list of groups, opening one shows its songs.
    fn grouped(self) -> bool {
        matches!(self, Tab::Albums | Tab::Artists | Tab::Genres | Tab::Years | Tab::Playlists)
    }
    /// Shown under the More pill (HTML: Albums, Artists, Genres are collapsed under More).
    fn in_more(self) -> bool {
        self.smart() || (self.grouped() && self != Tab::Playlists) // Playlists has its own chip right of More
    }
    fn smart(self) -> bool {
        matches!(self, Tab::RecentAdd | Tab::RecentPlay | Tab::Favs | Tab::MostPlayed | Tab::Unplayed)
    }
    fn empty_msg(self) -> &'static str {
        match self {
            Tab::Pinned => "Nothing pinned yet.\nUse the ... menu (or right-click) on a song or folder and choose Pin.",
            Tab::RecentAdd => "No songs yet.",
            Tab::RecentPlay => "Nothing played yet.\nSongs you listen to show up here, newest first.",
            Tab::Favs => "No favourites yet.\nUse the heart next to the title, or the ... menu of a song.",
            Tab::MostPlayed => "No play counts yet.\nA song counts as played after 30 seconds.",
            Tab::Unplayed => "Every song has been played.",
            Tab::Albums => "No albums yet.",
            Tab::Artists => "No artists yet.",
            Tab::Genres => "No genres yet.\nGenres come from the genre tag of your songs.",
            Tab::Years => "No years yet.\nYears come from the year tag of your songs (re-read after an update: wait for the scan to finish).",
            Tab::Playlists => "No playlists yet.\nUse the ... menu (or right-click) on a song, folder or the queue and choose Add to playlist,\nor press + (New playlist) next to the search box.",
            _ => "",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DirMode {
    Linear,
    Tree,
}

/// What the pointer or the keyboard focus rests on (hover preload of the cover, see `hover_preload`).
enum HovTarget {
    Row(usize),        // a library row (a song, or a folder / group: the song that would play first)
    Song(Arc<Song>),   // a queue row
}

/// One row of the library list: a song (index into `songs`) or a folder of the Directory tab.
enum Row {
    Song(usize),
    Folder(FolderRow),
    Head { title: &'static str, n: usize, all: Option<Tab> }, // Full search section heading
}

/// Totals of the songs under a folder (HTML folder sort keys: count, modified = newest file, added = first added, size and plays = sums, last played = latest).
#[derive(Clone, Copy, Default)]
struct Agg {
    n: usize,
    modified: i64,
    added: i64,
    size: u64,
    plays: u64,
    last: i64,
}

/// Songs of the row whose menu is open: row (tab, grouped, path, recursive), library size, time of the last frame that used it, songs.
struct MenuLs {
    key: (Tab, bool, String, bool, usize),
    seen: f64,
    songs: Arc<Vec<Arc<Song>>>,
}

#[derive(Clone)]
struct FolderRow {
    agg: Agg,
    art_song: Option<usize>,
    name: String,
    sub: String,
    path: String,
    recursive: bool,
}

fn plural(n: usize) -> String {
    format!("{n} song{}", if n == 1 { "" } else { "s" })
}

fn dir_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

fn file_stem(path: &str) -> String {
    Path::new(path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Right-button drag over the queue (HTML `rc`): selects the rows it passes over.
struct QRc {
    j0: usize,
    x0: f32,
    y0: f32,
    go: bool,
    j1: Option<usize>,
    base: std::collections::HashSet<String>,
    mode: bool,
}

/// What `App::build_lib` makes from the song table.
struct LibBuilt {
    songs: Vec<Arc<Song>>,
    hay: Vec<String>,
    title_ord: Vec<usize>,
    sdir: Vec<String>,
    new_added: Vec<(String, i64)>,
    art_items: Vec<(String, String, i64)>,
}

/// A library reload running on a worker thread, with the scan follow-up that waits for it.
struct LibJob {
    rx: Receiver<LibBuilt>,
    was: Vec<String>,
    known: std::collections::HashSet<String>,
}

pub struct App {
    art: ArtCache,
    db: Connection,
    engine: Option<Engine>,
    engine_err: String,
    engine_lost: Option<(f64, bool)>, // output device failed: position and playing state to resume with on the new Engine
    engine_retry: Instant,
    engine_probe: Option<std::sync::mpsc::Receiver<bool>>, // worker asking whether an output device exists (enumeration can block)
    folders: Vec<String>,
    songs: Vec<Arc<Song>>,
    hay: Vec<String>, // lowercase search text per song
    title_ord: Arc<Vec<usize>>, // song indices in Title order, built once per `reload_songs`
    grp: std::sync::Mutex<Vec<(Tab, Arc<Vec<(String, FolderRow)>>)>>, // group rows per tab with their lower case text, cleared by `reload_songs`
    menu_ls: std::sync::Mutex<Option<MenuLs>>, // songs behind the folder / group row menu that is open (see `menu_songs`)
    sdir: Vec<String>, // parent folder of every song
    view: Vec<usize>, // indices into songs after filter + sort
    rows: Vec<Row>,   // what the library list shows (songs, or folders + songs in the Directory tab)
    row_songs: usize,
    row_folders: usize,
    tab: Tab,
    dir_mode: DirMode,
    lin_path: Option<String>,  // Directory > Linear: the opened folder
    group: Option<String>,     // Albums / Artists / Genres: the opened group (name)
    show_path: Option<String>, // Show in Directory tab: song to scroll to once the folder list is built
    hl: Option<(String, f64)>, // row flash after Show in Directory (path, start time)
    q_hl: Option<f64>, // flash of the playing queue row after Show in queue (start time)
    show_q: bool,      // Show in queue clicked: starts the flash next frame
    lib_view_h: f32,           // library list height of the last frame
    tree_path: Option<String>, // Directory > Tree: the folder being browsed (None = the library folders)
    nav_gen: u32,              // changes on every navigation so the list starts at the top
    search: String,
    sorts: [(QSort, bool); 3], // (field, descending) for: 0 Songs tab, 1 inside a folder / tree, 2 Directory folder list (HTML sortS)
    added: HashMap<String, i64>, // path -> first seen (ms), HTML "Date added"
    dirty: bool,
    queue: Vec<Arc<Song>>,
    cur: Option<usize>,
    pre_sent: Option<Option<String>>, // next song named to the engine for the playing one (None = nothing sent yet)
    pre_prev: Option<String>,         // previous song whose cover was preloaded (after the next song's cover was done)
    hov_cand: Option<HovTarget>,      // row under the pointer / keyboard focus, set while drawing, used by `hover_preload` next frame
    hov_id: Option<String>,           // identity of that row, and since when the pointer has rested on it (`hov_since`)
    hov_since: f64,
    hov_sent: Option<String>,         // the row whose cover was already asked for
    shuf_next: Option<String>,        // shuffle: the song already picked to come next
    shuffle: bool,
    repeat: Repeat,
    volume: f32,
    vol_before: f32,
    seeking: Option<f64>,
    scan_rx: Option<Receiver<scan::Msg>>,
    lib_job: Option<LibJob>, // library reload after a scan, running on a worker thread (R98)
    status: String,
    rng: u64,
    q_drag: Option<QueueDrag>,
    q_view: egui::Rect, // queue list rect of the last frame (drag autoscroll)
    flash: Option<(Instant, String)>, // short status message, cleared after `flash_ms` (3.5 s like the HTML; 2 s for the scan result)
    flash_ms: u64,
    tab_wheel: TabWheel,
    q_search: String,
    q_hits: Arc<Vec<usize>>,   // queue rows that match q_search, best first
    q_hits_key: (String, u64), // what q_hits was made from
    q_sort: Option<QSort>,     // last chosen queue sort (check mark)
    q_sort_desc: bool,
    q_prev: Option<usize>,
    pins: std::collections::HashSet<String>,
    favs: std::collections::HashSet<String>,
    stats: HashMap<String, (u32, i64)>,
    cnt_done: bool,
    listened: f64, // seconds of the loaded song played without a jump (a seek is not listening), for the play count
    stat_pos: f64,
    stat_at: Option<Instant>, // wall clock of the previous `stats_tick` step
    last_set: bool,
    q_center: bool,
    hist: Vec<String>,
    q_off: f32,
    q_view_h: f32,
    pane_sw: Option<f32>, // saved library width (HTML localStorage 'panes'.sw)
    pane_np: Option<f32>, // saved QUEUE width (user override of the HTML: the queue keeps its width when the window grows; the player takes the rest)
    win_seen: (f32, f32, bool), // window size (w, h, maximized) now / as saved; saved 0.6 s after the last change
    win_saved: (f32, f32, bool),
    win_changed: f64,
    volw: crate::fx::VolWheel, // wheel volume (HTML volWheel)
    vhud_t: f64,               // egui time of the last volume change (pop-up shows for 0.9 s)
    fav_req: Option<bool>,     // favourite toggled on the playing song: start the animation (true = added)
    fav_fx: Option<crate::fx::FavFx>,
    play_fx: crate::fx::BtnFx, // bar play / pause button size
    art_fx: crate::fx::ArtFx, // cover play / pause effect (scale + dim + icon pop)
    viewer: String,           // program that opens "Open album art" (setting `viewer_path`; empty = Edge / browser / Paint)
    zoom: f32,                // text size / UI zoom (setting `zoom`, steps in zoom.rs `ZSTEPS`)
    cover_q: u8,              // Now Playing cover quality: 0 Auto (1200 px when the cover on screen is bigger than 640 px), 1 always 640 px, 2 always 1200 px (setting `cover_q`)
    art_hi_t: Option<f64>,    // since when the cover on screen is bigger than 640 px (Auto waits 0.5 s before it loads the 1200 px one)
    bar_rect: egui::Rect,  // player bar, seek bar, player pane, visualiser (last frame): wheel areas and pop-up anchor
    seek_rect: egui::Rect,
    np_rect: egui::Rect,
    viz_rect: egui::Rect,
    q_req: Option<f32>,
    lib_req: Option<f32>,
    lib_sc: crate::scroll::Scroller, // wheel glide + bounce
    q_sc: crate::scroll::Scroller,
    ly: crate::lyrics::State,        // right pane: lyrics (HTML #lyr, #lset)
    lyp: Option<LyPick>,             // Find lyrics dialog (HTML #lyp)
    lyed: Option<LyEd>,              // lyrics editor (HTML #ed)
    ly_job: Option<LyJob>,           // bulk lyrics lookup (HTML lyJob)
    details: Option<Details>,        // Song details dialog (Now Playing menu)
    arted: Option<ArtEd>,            // album art editor dialog
    taged: Option<TagEd>,            // tag editor dialog
    tf: Option<TagFind>,             // "Find tags online" dialog (tag editor)
    tlp: Option<TlPick>,             // "English tags" list: approve translated titles / albums, then write them
    ly_ask: Option<LyAsk>,           // its consent / confirm box
    ly_sc: crate::scroll::Scroller,
    ed_sc: crate::scroll::Scroller, // wheel engine of the lyrics editor box (HTML wheelHandler(edt))
    q_sel_mode: bool,                         // queue select mode (HTML qSelMode)
    q_sel: std::collections::HashSet<String>, // ticked songs (paths)
    q_sel_last: Option<usize>,                // last ticked row (Shift+click range)
    q_rc: Option<QRc>,                        // right-button drag in progress
    q_rc_until: f64,                          // no context menu until this time (right after a right-button drag)
    pos_saved: Instant,
    tint: theme::TintAnim,
    th: theme::Theme,
    th_open: bool,
    pview: u8,      // phone layout (window < 860 px): 0 library, 1 player, 2 queue (HTML data-view list / np / lyr)
    want_np: bool,  // a song was started from the library: the phone shows the player (HTML playFrom)
    view_init: bool,
    wd_cand: Option<egui::Pos2>, // winmove.rs: a left press that may become a window drag
    wd_stage: u8,                // winmove.rs: 0 idle, 1 un-maximising, 2 resized (then StartDrag)
    wd_frames: u8,
    wd_to: egui::Pos2,           // winmove.rs: where the phone-size window goes
    wd_rel: egui::Vec2,          // winmove.rs: pointer offset inside the phone-size window
    mv_pos: Option<egui::Pos2>,  // movemute: window position in the previous frame
    is_phone: bool, // small layout in use this frame (width < 860 px or the three panes do not fit; keys.rs reads it)
    was_phone: Option<bool>, // layout of the previous frame: crossing the 860 px line resets the view (user 2026-12-06)
    full_search: bool,
    full_songs: Vec<usize>,                              // every song Full search matched (the list shows 10)
    full_kind: std::collections::HashMap<usize, Tab>,    // Full search rows that are albums / artists / genres
    help_open: bool,
    keymap: Keymap,                          // keyboard shortcuts (setting `keys`, changed in the ? list)
    kb_cap: Option<(Act, usize)>,            // ? list: the key chip waiting for a new key
    kb_conf: Option<(Act, usize, Bind, Act)>, // ? list: the new key is used by another action (target, slot, key, current owner)
    kb_msg: String,                          // ? list: note under the title (reserved key)
    kb: Option<(u8, usize, String)>, // keyboard focus: pane, row, list it belongs to
    back_focus: Option<String>,
    az_first: [i32; 27],             // A-Z strip: first row of each letter (-1 = none)
    az_on: bool,
    az_cur: usize,
    az_until: f64,
    az_bub_until: f64,
    az_drag: bool,
    az_last_off: f32,      // folder / group just left with Back or H: gets the focus again
    navh: Vec<NavState>,             // library places for Backspace / ;
    navi: usize,
    focus_search: bool,
    lib_off: f32,                    // library list: scroll offset and rect (last frame)
    lib_list: egui::Rect,
    compact: bool,           // HTML body.compact: symbols only (default); false = words
    name_file: Option<bool>, // HTML nameMode: None = file names in the Directory, tag titles elsewhere
    mv_open: bool,  // phone volume pop-up (#mvp)
    mvb_rect: egui::Rect,
    th_btn: egui::Rect,
    viz: crate::viz::Viz,
    eq: crate::eq::Eq,              // playing-row bars (HTML eqFrame)
    sqw: crate::seekwave::SeekWave, // wavy seek bar (HTML sqDraw)
    tint_key: String,
    tint_ready: bool,
    seek_to: Option<(f64, Instant)>, // last seek: the bar keeps showing the target until playback has reached it
    playlists: Vec<Playlist>,
    pl_pop: Option<PlPop>,
    pl_sort: (u8, bool), // playlist list sort: 0 created / 1 name / 2 song count, descending (setting plsort)
}

include!("appstyle.rs");
include!("widgets.rs");
include!("appnew.rs");
include!("libpane.rs");
include!("qpane.rs");
include!("nppane.rs");

include!("keys.rs");
include!("zoom.rs");
include!("details.rs");
include!("arted.rs");
include!("taged.rs");
include!("tlpick.rs");
include!("tagfind.rs");
include!("romui.rs");
include!("winmove.rs");
include!("movemute.rs");
include!("full.rs");
include!("thpanel.rs");
include!("azstrip.rs");
include!("playlist.rs");
include!("lyview.rs");
include!("lypick.rs");
include!("lyedit.rs");
include!("lyfetch.rs");
include!("libload.rs");
include!("view.rs");
include!("transport.rs");
include!("queue.rs");
include!("bars.rs");

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // wheel over a list goes to our scroll engine (HTML wheelScroll), egui never sees it
        let mut pos = ctx.input(|i| i.pointer.latest_pos());
        raw.events.retain(|ev| match ev {
            egui::Event::PointerMoved(p) => {
                pos = Some(*p);
                true
            }
            egui::Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.ctrl => {
                let Some(p) = pos else { return true };
                let top = ctx.layer_id_at(p);
                if self.lyp.is_some() || self.ly_ask.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some() || self.tf.is_some() {
                    return true;
                }
                if self.ed_sc.wheel(p, top, *unit, delta.y) {
                    return false;
                }
                if !self.ly.pact.contains(p) && self.ly_sc.wheel(p, top, *unit, delta.y) {
                    self.ly.wheeled = true;
                    return false;
                }
                !(self.lib_sc.wheel(p, top, *unit, delta.y) || self.q_sc.wheel(p, top, *unit, delta.y))
            }
            _ => true,
        });
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.move_tick(ctx);
        self.art.poll(ctx);
        if self.art.warm_left() > 0 {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // scan messages
        let mut done = false;
        if let Some(rx) = &self.scan_rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    scan::Msg::Status(s) => self.status = s,
                    scan::Msg::Done { added, removed, note } => {
                        let msg = if note.is_empty() {
                            format!("Scan finished: {added} added or updated, {removed} removed")
                        } else {
                            format!("Scan finished: {added} added or updated, {removed} removed ({note})")
                        };
                        self.status = msg.clone();
                        self.flash = Some((Instant::now(), msg)); // user: gone after 2 s
                        self.flash_ms = 2000;
                        done = true;
                    }
                }
            }
        }
        self.ly_job_poll(ctx);
        self.ly_poll(ctx);
        self.queue_drop_poll(ctx);
        self.lib_poll(ctx);
        if done {
            self.scan_rx = None;
            self.art.hold(false);
            // queue songs that were in the library before this scan: the ones whose file is gone leave the queue too
            let was: Vec<String> = {
                let queued: std::collections::HashSet<&str> = self.queue.iter().map(|q| q.path.as_str()).collect();
                self.songs.iter().filter(|s| queued.contains(s.path.as_str())).map(|s| s.path.clone()).collect()
            };
            let known: std::collections::HashSet<String> = self.songs.iter().map(|s| s.path.clone()).collect();
            self.reload_songs_bg(ctx, was, known);
        }
        if let Some(m) = crate::jadict::take_msg() {
            if crate::japanese::has_dictionary() {
                crate::roman::clear(); // kanji names are worked out again with the dictionary
            }
            self.say(&m);
        }
        if let Some(m) = crate::art::take_msg() {
            self.say(&m);
        }
        let fresh = crate::trans::take_fresh();
        if !fresh.is_empty() {
            db::trans_put_many(&self.db, &fresh);
        }
        let off = crate::trans::take_fresh_official();
        if !off.is_empty() {
            db::off_put_many(&self.db, &off);
        }
        if let Some(m) = crate::trans::take_msg() {
            self.say(&m);
        }
        let fresh = crate::official::take_fresh();
        if !fresh.is_empty() {
            db::official_put_many(&self.db, &fresh);
        }
        if let Some(m) = crate::official::take_msg() {
            self.say(&m);
        }
        // playback events
        if let Some(e) = &self.engine {
            if let Some(err) = e.take_error() {
                self.status = err;
            }
        }
        // output device unplugged or changed: drop the dead Engine, open a new one on the default device, resume the song
        if let Some(e) = &self.engine {
            if e.is_dead() && self.engine_lost.is_none() {
                self.engine_lost = Some((e.position(), e.is_playing()));
                self.engine = None;
                self.pre_sent = None;
                self.status = "Audio device lost, reconnecting...".into();
                self.engine_retry = Instant::now().checked_sub(Duration::from_secs(5)).unwrap_or_else(Instant::now);
            }
        }
        if self.engine_lost.is_some() {
            // a running device check answers within milliseconds: read it quickly. Only a failed check waits 2 s for the next one
            let wait = if self.engine_probe.is_some() { Duration::from_millis(30) } else { Duration::from_secs(2) };
            if self.engine_retry.elapsed() >= wait {
                self.engine_retry = Instant::now();
                self.rebuild_engine();
            }
            if self.engine_lost.is_some() {
                let wait = if self.engine_probe.is_some() { Duration::from_millis(30) } else { Duration::from_secs(2) };
                ctx.request_repaint_after(wait);
            }
        }
        if let Some(p) = self.engine.as_ref().and_then(|e| e.take_advanced()) {
            self.advanced(&p.to_string_lossy());
        }
        if self.engine.as_ref().is_some_and(|e| e.take_finished()) {
            self.next(true);
        }
        self.preload_tick();
        let hc = self.hov_cand.take();
        self.hover_preload(&ctx, ctx.input(|i| i.time), hc);
        if self.engine.as_ref().is_some_and(|e| e.is_playing()) {
            rp_after(&ctx, Duration::from_millis(16));
            if self.pos_saved.elapsed() > Duration::from_secs(5) {
                self.pos_saved = Instant::now();
                self.save_pos();
            }
        }
        self.stats_tick();
        if let Some((t, msg)) = &self.flash {
            let left = Duration::from_millis(self.flash_ms).saturating_sub(t.elapsed());
            if left.is_zero() {
                if self.status == *msg {
                    self.status.clear();
                }
                self.flash = None;
                rp(&ctx);
            } else {
                ctx.request_repaint_after(left);
            }
        }
        // mouse side buttons (HTML 3164: back = Previous, forward = Next, acts on release)
        if ctx.input(|i| i.pointer.button_released(egui::PointerButton::Extra1)) {
            self.prev();
        }
        if ctx.input(|i| i.pointer.button_released(egui::PointerButton::Extra2)) {
            self.next(false);
        }
        self.kb_keys(ctx);
        // keys (not while typing in a box)
        if !ctx.egui_wants_keyboard_input() && !self.help_open && self.lyp.is_none() && self.ly_ask.is_none() && self.details.is_none() && self.arted.is_none() && self.taged.is_none() && self.tlp.is_none() && self.tf.is_none() {
            let pk = self.keymap.pressed(ctx);
            if Keymap::is(pk, Act::Play) {
                self.toggle_play();
            }
            if Keymap::is(pk, Act::Next) {
                self.next(false);
            }
            if Keymap::is(pk, Act::Prev) {
                self.prev();
            }
            if Keymap::is(pk, Act::Compact) {
                self.toggle_compact();
            }
            if Keymap::is(pk, Act::Names) {
                self.toggle_name_mode();
            }
            if Keymap::is(pk, Act::Roman) {
                self.rom_toggle(ctx);
            }
            if Keymap::is(pk, Act::Trans) {
                self.trans_toggle(ctx);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let zctx = ui.ctx().clone();
        self.zoom_keys(&zctx);
        zctx.data_mut(|d| d.insert_temp(egui::Id::new("ly_shown"), if self.is_phone { self.pview == 2 && self.ly.shown } else { self.ly.shown })); // true = the menu offers "Show queue" (phone: only while its lyrics view is open)
        // a list that is not drawn this frame must not keep taking wheel events
        self.lib_sc.hide();
        self.q_sc.hide();
        self.ly_sc.hide();
        self.ed_sc.hide();
        self.ly.pact = egui::Rect::NOTHING;
        // 40x at the right edge for the all-songs list (user), 10x elsewhere
        self.lib_sc.set_max_accel(if self.tab == Tab::Songs { 40.0 } else { 10.0 });
        if self.dirty {
            self.rebuild_view();
        }
        self.nav_note();
        if let Some(p) = self.back_focus.take() {
            // Back / H: the folder just left gets the focus (the HTML only restores the scroll; user wants the focus on it)
            if let Some(i) = self.rows.iter().position(|r| matches!(r, Row::Folder(f) if f.path == p)) {
                let top = i as f32 * 64.0;
                let off = self.lib_req.unwrap_or(self.lib_off);
                if top < off {
                    self.lib_req = Some(top);
                } else if top + 64.0 > off + self.lib_view_h {
                    self.lib_req = Some(top + 64.0 - self.lib_view_h);
                }
                self.kb = Some((KB_LIB, i, self.kb_key(KB_LIB)));
            }
        }
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        {
            let sr = ctx.content_rect();
            let strip = egui::Rect::from_min_size(sr.min, egui::vec2(sr.width(), TITLE_DRAG_H));
            let r = ui.interact(strip, egui::Id::new("title_drag"), egui::Sense::click_and_drag());
            if r.double_clicked() {
                let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
            } else if r.drag_started_by(egui::PointerButton::Primary) {
                start_drag(&ctx);
            }
        }
        self.window_drag_anywhere(&ctx);
        if let Some(p) = self.show_path.take() {
            if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(si) if self.songs[*si].path == p)) {
                self.lib_req = Some((ri as f32 * 64.0 - (self.lib_view_h - 64.0) / 2.0).max(0.0));
                self.hl = Some((p, now));
            }
        }
        if self.hl.as_ref().is_some_and(|h| now - h.1 > 2.2) {
            self.hl = None;
        }
        if self.hl.is_some() {
            rp(&ctx);
        }
        if std::mem::take(&mut self.show_q) {
            self.q_hl = Some(now);
        }
        if self.q_hl.is_some_and(|t| now - t > 2.2) {
            self.q_hl = None;
        }
        if self.q_hl.is_some() {
            rp(&ctx);
        }
        // HTML max-width:859px = phone layout: one view at a time (library / player / queue), no splitters, no Theme button
        let total_w = ctx.content_rect().width();
        // User decision 2026-12-06 (replaces the edge auto-hide): the three panes are used only when they can exist properly. Below
        // 860 px, or when library + queue (their saved widths) would leave the player less than PHONE_MIN_PLAYER px, the small layout is used.
        const PHONE_MIN_PLAYER: f32 = 400.0;
        let phone = {
            let lib_saved = self.pane_sw.unwrap_or(360.0).clamp(240.0, (total_w - 120.0).max(240.0));
            let rest = total_w - lib_saved;
            let qmin = 320.0f32.min(rest * 0.6);
            let pmin = 200.0f32.min(rest * 0.4);
            let q_def = (rest * 0.34).clamp(560.0, 620.0).min((rest - 260.0).max(qmin));
            let q_saved = self.pane_np.unwrap_or(q_def).clamp(qmin, (rest - pmin).max(qmin));
            total_w < 860.0 || total_w - lib_saved - q_saved < PHONE_MIN_PLAYER
        };
        self.is_phone = phone;
        // crossing the line: to the small layout always show Now Playing, back to the normal layout always the three panes (lyrics off)
        if self.was_phone.is_some_and(|w| w != phone) {
            if phone {
                self.pview = 1;
            } else {
                self.ly.pane_lyrics = false;
                self.ly.over = None;
            }
        }
        self.was_phone = Some(phone);
        if phone {
            if !self.view_init && !self.queue.is_empty() {
                self.pview = 1; // a restored song shows the player (HTML 4419)
            }
            if self.want_np {
                self.pview = 1; // started from the library: show the player (HTML playFrom)
            }
            self.th_open = false;
        } else {
            self.mv_open = false;
        }
        self.want_np = false;
        if !self.queue.is_empty() {
            self.view_init = true;
        }
        self.ly_sync();
        self.update_tint(&ctx, now);
        let tint = self.tint.now(now);
        if self.tint.animating(now) {
            rp(&ctx);
        }
        let ac = self.tint.ac;
        // playing-row equaliser: ~30 fps while playing, ease-down after pause
        {
            let pl = self.engine.as_ref().is_some_and(|e| e.is_playing());
            if self.eq.update(now * 1000.0, pl, self.engine.as_ref()) {
                rp_after(&ctx, Duration::from_millis(16));
            }
        }
        let th = self.th.clone();
        let amt = |i: usize| th.tt[i];
        let (lib_a, lib_b) = (theme::pane(&th, tint.np1, amt(theme::T_LI)), theme::pane(&th, tint.np2, amt(theme::T_LI)));
        let (np_a, np_b) = (theme::pane(&th, tint.np1, amt(theme::T_NP)), theme::pane(&th, tint.np2, amt(theme::T_NP)));
        let (q_a, q_b) = (theme::pane(&th, tint.np1, amt(theme::T_LY)), theme::pane(&th, tint.np2, amt(theme::T_LY)));
        let bar_col = theme::pane(&th, tint.np2, amt(theme::T_BAR));
        let mut tools_gap = WIN_BTNS_W + 8.0 + 36.0 + 8.0; // lyrics tools: distance from the window's right edge
        // #thb (compact): 32 circle, fixed top 10 / right 14, sliders symbol 16, rgba(0,0,0,.45); white with a black symbol while open
        if !phone {
            let sr = ctx.content_rect();
            let words = !self.compact;
            let tw = if words { ctx.fonts_mut(|f| f.layout_no_wrap("Theme".into(), egui::FontId::proportional(14.0), egui::Color32::WHITE).size().x.ceil()) } else { 0.0 };
            let bw = if words { 12.0 + 16.0 + 6.0 + tw + 12.0 } else { 32.0 };
            let pos = egui::pos2(sr.right() - WIN_BTNS_W - 8.0 - bw, 10.0);
            let on = self.th_open;
            let area = egui::Area::new(egui::Id::new("theme_pill")).order(egui::Order::Foreground).fixed_pos(pos).show(&ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(bw, 32.0), egui::Sense::click());
                let (fill, ink) = if on { (egui::Color32::WHITE, egui::Color32::BLACK) } else { (egui::Color32::from_black_alpha(115), egui::Color32::WHITE) };
                ui.painter().rect_filled(r, 16.0, fill);
                if resp.hovered() {
                    ui.painter().rect_stroke(r, 16.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Inside);
                }
                let ic_x = if words { r.left() + 20.0 } else { r.center().x };
                icons::paint(ui.painter(), egui::pos2(ic_x, r.center().y), 16.0, "tint", ink);
                if words {
                    ui.painter().text(egui::pos2(r.left() + 34.0, r.center().y + PILL_NUDGE), egui::Align2::LEFT_CENTER, "Theme", egui::FontId::proportional(14.0), ink);
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip("Theme: tint, colours, gradient")
            });
            self.th_btn = area.response.rect;
            if area.inner.clicked() {
                self.th_open = !self.th_open;
            }
            let left = self.ly_switch(&ctx, pos.x - 8.0, ac);
            tools_gap = sr.right() - left + 8.0;
        }
        self.theme_panel(&ctx, q_a, q_b, ac);
        self.pl_popup(&ctx);
        self.lyed_ui(&ctx);
        self.lyp_dialog(&ctx);
        self.ly_ask_ui(&ctx);
        self.details_ui(&ctx);
        self.arted_ui(&ctx);
        self.tf_ui(&ctx); // before the tag editor: it sits on top of it and takes the Escape key first
        self.taged_ui(&ctx);
        self.tlp_ui(&ctx);
        window_buttons(&ctx);
        self.help_panel(&ctx);
        window_resize(&ctx);

        // ---- left: Your Library
        // HTML panes: library width `sw` (default 360, min 240) and player width `np`; the queue is the rest, so a
        // window resize only changes the queue (the saved widths are re-clamped every frame, never overwritten).
        // User override: no upper limit for the library, it only has to leave a strip of the window for the splitter.
        let lib_max = (total_w - 120.0).max(240.0);
        let lib_w0 = if phone { total_w } else { self.pane_sw.unwrap_or(360.0).clamp(240.0, lib_max) };
        let mut lib_rect = egui::Rect::NOTHING;
        if phone {
            self.bar_panel_phone(ui, &ctx, now, ac); // the phone bar spans the whole width, so it comes before the panes
        }
        if !phone || self.pview == 0 {
        egui::Panel::left("library").resizable(false).exact_size(lib_w0.max(240.0)).frame(egui::Frame::NONE).show(ui, |ui| self.lib_pane(ui, &ctx, now, phone, &th, ac, lib_a, lib_b, &mut lib_rect));
        }

        if !phone {
            self.bar_panel(ui, &ctx, now, ac, bar_col);
        }

        // ---- right: Queue
        // HTML: player = max(260, rest - clamp(560, 34%, 620)) until dragged; the queue gets what is left (min 320,
        // the player keeps >= 200; in a very narrow rest both shrink in proportion)
        let rest = ui.available_width();
        // Lyrics on a wide window: the player steps aside, the right pane takes its width (HTML body.lyfull: .38 s, player fades .28 s)
        let ly_full = self.ly.shown && !phone;
        let jump = now < 0.7; // no animation while starting
        let (full_t, full_moving) = self.ly.full.to(if ly_full { 1.0 } else { 0.0 }, now, 0.38, [0.4, 0.0, 0.2, 1.0], jump);
        let (np_alpha, np_fading) = self.ly.np_alpha.to(if ly_full { 0.0 } else { 1.0 }, now, 0.28, [0.25, 0.1, 0.25, 1.0], jump);
        if full_moving || np_fading {
            rp(&ctx);
        }
        if !phone || self.pview == 2 {
        let qmin = 320.0f32.min(rest * 0.6);
        let pmin = 200.0f32.min(rest * 0.4);
        let q_def = (rest * 0.34).clamp(560.0, 620.0).min((rest - 260.0).max(qmin));
        let q_hi = (rest - pmin).max(qmin);
        let q_w0 = if phone { rest } else { self.pane_np.unwrap_or(q_def).clamp(qmin, q_hi) };
        let mut q_rect = egui::Rect::NOTHING;
        let q_w0 = if phone { q_w0 } else { q_w0 + (ui.available_width() - q_w0).max(0.0) * full_t };
        {
        egui::Panel::right("queue").resizable(false).exact_size(q_w0).frame(egui::Frame::NONE).show(ui, |ui| self.queue_pane(ui, &ctx, now, phone, &th, ac, np_a, np_b, q_a, q_b, tools_gap, &mut q_rect));
        }

        // splitters (HTML .split: 10 px grab area, 2 px green line on hover/drag fading in .15 s, double-click resets)
        if !phone {
        let (full_top, full_bot) = (ui.max_rect().top(), ui.max_rect().bottom());
        let sp1 = egui::Rect::from_min_max(egui::pos2(lib_rect.right() - 5.0, full_top), egui::pos2(lib_rect.right() + 5.0, full_bot));
        let (x1, end1, dbl1) = split_handle(ui, "sp1", sp1);
        if let Some(x) = x1 {
            self.pane_sw = Some(x.round().clamp(240.0, lib_max));
        }
        if dbl1 {
            self.pane_sw = None;
            self.put("pane_sw", "");
        } else if end1 {
            if let Some(v) = self.pane_sw {
                self.put("pane_sw", &v.to_string());
            }
        }
        let sp2 = egui::Rect::from_min_max(egui::pos2(q_rect.left() - 5.0, q_rect.top()), egui::pos2(q_rect.left() + 5.0, q_rect.bottom()));
        let (x2, end2, dbl2) = if full_t > 0.0 { (None, false, false) } else { split_handle(ui, "sp2", sp2) };
        if let Some(x) = x2 {
            self.pane_np = Some((q_rect.right() - x).round().clamp(qmin, q_hi));
        }
        if dbl2 {
            self.pane_np = None;
            self.put("pane_qw", "");
        } else if end2 {
            if let Some(v) = self.pane_np {
                self.put("pane_qw", &v.to_string());
            }
        }
        }
        }

        // ---- centre: Now Playing (phone: only in the player view)
        if phone && self.pview != 1 {
            self.np_rect = egui::Rect::NOTHING;
            self.fav_req = None; // no heart burst later, when the player view opens
        }
        let np_gone = !phone && (full_t >= 0.999 || ui.available_width() < 1.0);
        if np_gone {
            self.np_rect = egui::Rect::NOTHING;
            self.viz_rect = egui::Rect::NOTHING;
            if let Some(on) = self.fav_req.take() {
                // no album art on screen: the big heart goes to the middle of the window
                self.fav_fx = Some(crate::fx::FavFx { start: now, on, center: ctx.content_rect().center(), size: 160.0 });
                rp(&ctx);
            }
        }
        if (!phone || self.pview == 1) && !np_gone {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.np_pane(ui, &ctx, now, phone, &th, ac, np_a, np_b, np_alpha, total_w));
        }
        if phone {
            self.phone_overlay(&ctx, ac);
        }
        // ---- remember the window size / maximised state (saved 0.6 s after the last change)
        {
            let (ir, mx, mn) = ctx.input(|i| {
                let v = i.viewport();
                (v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false))
            });
            if let (Some(r), false) = (ir, mn) {
                if r.width() >= 300.0 && r.height() >= 200.0 {
                    let cur = if mx { (self.win_saved.0, self.win_saved.1, true) } else { ((r.width() * self.zoom).round(), (r.height() * self.zoom).round(), false) }; // logical pixels, as main.rs reads them
                    let t = ctx.input(|i| i.time);
                    if cur != self.win_seen {
                        self.win_seen = cur;
                        self.win_changed = t;
                    }
                    if self.win_seen != self.win_saved {
                        if t - self.win_changed > 0.6 {
                            self.win_saved = self.win_seen;
                            self.put("win", &format!("{},{},{}", cur.0, cur.1, if cur.2 { 1 } else { 0 }));
                        } else {
                            ctx.request_repaint_after(Duration::from_millis(700));
                        }
                    }
                }
            }
        }

        // ---- wheel over the player bar (not the seek bar) and the player pane changes the volume (HTML volWheel); pop-up #vhud
        let (events, now_s, hover) = ui.input(|i| (i.events.clone(), i.time, i.pointer.hover_pos()));
        // not while a dialog (shortcuts list, lyrics pick / edit / ask) is open: its wheel belongs to the dialog
        let modal = self.help_open || self.lyp.is_some() || self.lyed.is_some() || self.ly_ask.is_some() || self.details.is_some() || self.arted.is_some() || self.taged.is_some() || self.tlp.is_some() || self.tf.is_some();
        if let Some(pp) = hover.filter(|_| !modal) {
            if (self.bar_rect.contains(pp) && !self.seek_rect.contains(pp)) || self.np_rect.contains(pp) {
                for ev in events {
                    let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev else { continue };
                    if delta.y == 0.0 {
                        continue;
                    }
                    let px = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => 100.0,
                        egui::MouseWheelUnit::Page => 400.0,
                    };
                    // egui: up = positive; HTML raw: down = positive. Wheel = 1 % per notch; Ctrl = 5 % per notch, no speed-up (user)
                    let dv = if modifiers.ctrl { delta.y * px / 100.0 * 0.05 } else { self.volw.step(-delta.y * px, now_s * 1000.0) };
                    let v = (self.volume + dv).clamp(0.0, 1.0);
                    self.volume = v;
                    if v > 0.0 {
                        self.vol_before = v;
                    }
                    if let Some(e) = &self.engine {
                        e.set_volume(v);
                    }
                    self.put_volume(v);
                    self.vhud_t = now_s;
                }
            }
        }
        {
            let show = now_s < self.vhud_t + 0.9;
            let icon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume <= 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
            crate::fx::vhud(&ctx, show, self.volume, icon.strip_prefix("svg:").unwrap_or(icon), self.viz_rect, ctx.content_rect());
            if show || now_s < self.vhud_t + 1.2 {
                rp(&ctx);
            }
        }
        if let Some(f) = self.fav_fx {
            if !crate::fx::draw_fav(&ctx, &f, now_s) && now_s - f.start > 1.1 {
                self.fav_fx = None;
            }
        }
    }
}
