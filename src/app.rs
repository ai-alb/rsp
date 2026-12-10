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
        egui::Panel::left("library").resizable(false).exact_size(lib_w0.max(240.0)).frame(egui::Frame::NONE).show(ui, |ui| {
            lib_rect = ui.max_rect();
            theme::grad(ui.painter(), ui.max_rect(), lib_a, lib_b, &th);
            // #list has padding 0 8; header, tabs and search start at 16 (an extra 8 at the start of each of those rows)
            contained(ui, egui::Margin::symmetric(8, 0), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(12.0);
            let idle = self.scan_rx.is_none() && !self.folders.is_empty();
            let none = egui::Color32::TRANSPARENT;
            let ink = MUTED;
            let mut remove: Option<String> = None;
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add(icons::image("lib", 24.0, MUTED));
                ui.label(egui::RichText::new("Your Library").family(egui::FontFamily::Name("bold".into())).size(16.0).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if phone {
                        ui.add_space(WIN_BTNS_W + 10.0); // clear gap to the window buttons
                    }
                    let add_btn = circ(ui, ph::PLUS, MUTED, "Add music");
                    egui::Popup::menu(&add_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        menu_style(ui, 250.0);
                        if mitem(ui, Some(ph::FOLDER), "Add folder", false).clicked() {
                            self.add_folder_dialog(&ctx);
                        }
                        if mitem(ui, Some(ph::ARROWS_CLOCKWISE), "Rescan library", false).tip("Read new and changed files").clicked() && idle {
                            self.start_scan(&ctx, false);
                        }
                        if mitem(ui, Some(ph::LRCDL), if self.ly_job.is_some() { "Stop fetching lyrics" } else { "Fetch missing lyrics from web" }, false).tip("Look up synced lyrics on lrclib.net for songs that have none").clicked() {
                            let all = self.songs.clone();
                            self.ly_fetch_many(&ctx, all);
                        }
                        let cq = match self.cover_q {
                            1 => "640 px",
                            2 => "1200 px",
                            _ => "Auto",
                        };
                        if mitem(ui, Some("svg:img"), &format!("Cover quality: {cq}"), false).tip("Now Playing cover: Auto = 1200 px when the cover on screen is bigger than 640 px, then 640 px only, then always 1200 px").clicked() {
                            self.cover_q = (self.cover_q + 1) % 3;
                            self.put("cover_q", match self.cover_q { 1 => "640", 2 => "1200", _ => "auto" });
                            self.art_hi_t = None;
                        }
                        let zt = format!("Text size: {} %", (self.zoom * 100.0).round());
                        if mitem(ui, Some("svg:img"), &zt, false).tip("Click: next size, after the largest back to 80 %. Also Ctrl + / Ctrl - and Ctrl 0 (100 %)").clicked() {
                            let i = ZSTEPS.iter().position(|s| (*s - self.zoom).abs() < 0.001).unwrap_or(2);
                            self.zoom_set(&ctx, ZSTEPS[(i + 1) % ZSTEPS.len()]);
                        }
                        let vn = Path::new(&self.viewer).file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|_| !self.viewer.is_empty());
                        if mitem(ui, Some("svg:img"), &format!("Image viewer: {}", vn.as_deref().unwrap_or("not set")), false).tip("Program that opens \"Open album art\" (e.g. JPEGView.exe). Not set = Edge / browser / Paint").clicked() {
                            self.pick_viewer();
                        }
                        if mitem(ui, Some(ph::EDIT), "Keyboard shortcuts", false).tip("Show the shortcuts and change them (also: ?)").clicked() {
                            self.help_open = true;
                            ui.close();
                        }
                        if mitem(ui, Some(ph::TRASH), "Clear name cache", false).tip("Forget all romanized names and official artist names, and turn romanized names off").clicked() {
                            self.rom_clear_cache(&ctx);
                            ui.close();
                        }
                        if mitem(ui, Some("svg:img"), "Official artist names", crate::official::is_on()).tip("Look up the official English name of Korean, Chinese and Japanese artists on MusicBrainz and show it with romanized names (O). Online: the names are sent to musicbrainz.org, one per second. Results are kept in the database. Names MusicBrainz does not know keep the romanization").clicked() {
                            self.official_toggle(&ctx);
                        }
                        if mitem(ui, Some("svg:img"), "Edit name overrides", false).tip("Open names.txt in the text editor: one line per artist, original name = English name. Your names win over official names and romanization (needs O on)").clicked() {
                            self.names_edit();
                            ui.close();
                        }
                        if mitem(ui, Some("svg:img"), "Reload name overrides", false).tip("Read names.txt again after saving it").clicked() {
                            self.names_reload(&ctx);
                            ui.close();
                        }
                        if mitem(ui, Some("svg:img"), "English titles and albums", crate::trans::is_on()).tip("Show an English translation after Korean, Chinese and Japanese titles and albums (G). Online: the texts are sent to Microsoft Edge translate (or Google). Results are kept in the database").clicked() {
                            self.trans_toggle(&ctx);
                        }
                        if mitem(ui, Some("svg:img"), "Official English titles and albums (web)", crate::trans::official_tags_on()).tip("On: an English title or album is looked up on the web first: iTunes, then MusicBrainz, NetEase, Deezer (the sources of Find tags online). The first source with an English answer wins. Nothing found: the machine translation. Slow (a few seconds per text), in the background. Files are not changed: write them in the English tags list after you check them. Already translated texts stay: use Clear translation cache to look them up again").clicked() {
                            self.trans_official_toggle(&ctx);
                        }
                        if mitem(ui, Some("svg:img"), "Lyrics: English translation", crate::trans::lyrics_on()).tip("Show a small English line under each lyric line that has Korean, Chinese or Japanese text. Works with O and G off. Online: the lines are sent to Microsoft Edge translate (or Google)").clicked() {
                            self.trans_lyrics_toggle(&ctx);
                        }
                        if mitem(ui, Some("svg:img"), "Lyrics: translate the whole song (context)", crate::trans::context_on()).tip("On: all lines of a song go to the translator as one text, so it sees the context (better for dropped subjects and repeated phrases). If the line count of the answer does not match, the song is translated line by line. Off: line by line, only the lines with Korean, Chinese or Japanese text. Needs O on").clicked() {
                            self.trans_ctx_toggle(&ctx);
                        }
                        if mitem(ui, Some("svg:img"), "Lyrics: use NetEase translation", crate::trans::netease_on()).tip("On: when a song has a NetEase human translation (found with the lyrics, shown with a Translation mark in the lyrics picker), it is shown under the lines, in English. Off: every line is translated by the online translator instead").clicked() {
                            self.trans_netease_toggle(&ctx);
                        }
                        if mitem(ui, Some(ph::TRASH), "Clear translation cache", false).tip("Forget all translated titles and albums and turn them off").clicked() {
                            self.trans_clear_cache(&ctx);
                            ui.close();
                        }
                        if mitem(ui, Some(ph::TRASH), "Rebuild database", false).tip("Forget all stored tags and covers and read every file again").clicked() && idle {
                            self.start_scan(&ctx, true);
                        }
                        msep(ui);
                        mhead(ui, "Library folders");
                        if self.folders.is_empty() {
                            mitem(ui, None, "No folders yet", false);
                        }
                        for f in &self.folders {
                            let (_, x) = mitem_x(ui, Some(ph::FOLDER), f, false, Some(ph::X));
                            if x {
                                remove = Some(f.clone());
                            }
                        }
                    });
                    if circ_spin(ui, "Rescan", self.scan_rx.is_some()).clicked() && idle {
                        self.start_scan(&ctx, false);
                    }
                    // HTML #namebtn and #cmpb (right to left here: grid, tag, +)
                    let f = self.eff_file();
                    let tip = if f { "Showing file names \u{2013} click to show tag titles (A)" } else { "Showing tag titles \u{2013} click to show file names (A)" };
                    if circ_toggle(ui, if f { "svg:file" } else { "svg:tag" }, f, ac, tip) {
                        self.toggle_name_mode();
                    }
                    let on = crate::roman::is_on();
                    let tip = if on { "Romanized artist names, English titles, albums and lyric lines are on \u{2013} click to show the original text (O)" } else { "Original text \u{2013} click to show Korean, Chinese and Japanese artist names romanized, and titles, albums and lyric lines in English (O). Online for titles, albums and lyrics: the text is sent to Microsoft or Google" };
                    if circ_toggle(ui, "svg:roman", on, ac, tip) {
                        self.rom_toggle(&ctx);
                    }
                    let tip = if self.compact { "Compact mode is on: click for normal mode (C)" } else { "Normal mode: click for compact mode, symbols only (C)" };
                    if circ_toggle(ui, "svg:grid", self.compact, ac, tip) {
                        self.toggle_compact();
                    }
                });
            });
            if !self.engine_err.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, format!("Audio unavailable: {}", self.engine_err));
            }
            ui.add_space(12.0);
            let tab_row = ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut pick: Option<Tab> = None;
                let words = !self.compact;
                let more_on = self.tab.in_more();
                let more_label = if more_on { self.tab.label() } else { "More" };
                // HTML fitTabs: tabs that do not fit go into the More menu; the current one, Linear / Tree and More stay,
                // and the tabs nearest to the current one stay longest. User order: Songs sits left of Directory.
                const ROW: [(Tab, &str); 4] = [(Tab::Songs, "Songs"), (Tab::Dir, "Directory"), (Tab::Pinned, "Pinned"), (Tab::Playlists, "Playlists")];
                // place of each chip in the row (More sits between Pinned and Playlists); Playlists is hidden without playlists
                const POS: [isize; 4] = [0, 1, 2, 4];
                let pl_vis = !self.playlists.is_empty() || self.tab == Tab::Playlists;
                let mut shown = [false; 4];
                {
                    let avail = ui.available_width() - 8.0;
                    let w: Vec<f32> = ROW.iter().map(|(_, l)| if words { word_w(ui, l) + 24.0 } else { 40.0 }).collect();
                    let mut tot = if words { word_w(ui, more_label) + 44.0 } else { 62.0 };
                    if self.tab == Tab::Dir {
                        tot += 2.0 * (8.0 + if words { 0.0 } else { 40.0 });
                        if words {
                            tot += word_w(ui, "Linear") + word_w(ui, "Tree") + 48.0;
                        }
                    }
                    let act = ROW.iter().position(|(t, _)| *t == self.tab);
                    if let Some(i) = act {
                        shown[i] = true;
                        tot += w[i] + 8.0;
                    }
                    let ai = act.map_or(3, |i| POS[i]);
                    let mut rest: Vec<usize> = (0..4).filter(|i| Some(*i) != act && (*i < 3 || pl_vis)).collect();
                    rest.sort_by_key(|i| (POS[*i] - ai).abs());
                    for i in rest {
                        if tot + 8.0 + w[i] <= avail {
                            tot += 8.0 + w[i];
                            shown[i] = true;
                        }
                    }
                }
                if shown[0] && chip(ui, ph::PLAYLIST, self.tab == Tab::Songs, true, "Songs", words) {
                    pick = Some(Tab::Songs);
                }
                if shown[1] && chip(ui, ph::FOLDER, self.tab == Tab::Dir, true, "Directory", words) && self.tab != Tab::Dir {
                    self.tab = Tab::Dir;
                    self.dirty = true;
                    self.nav_gen = self.nav_gen.wrapping_add(1);
                    self.put("tab", "dir");
                }
                if self.tab == Tab::Dir {
                    for (m, icon, tip, key) in [(DirMode::Linear, ph::LIST, "Linear", "linear"), (DirMode::Tree, ph::TREE_STRUCTURE, "Tree", "tree")] {
                        if chip(ui, icon, self.dir_mode == m, false, tip, words) && self.dir_mode != m {
                            self.dir_mode = m;
                            self.dirty = true;
                            self.nav_gen = self.nav_gen.wrapping_add(1);
                            self.put("dirmode", key);
                        }
                    }
                }
                if shown[2] && chip(ui, ph::PIN, self.tab == Tab::Pinned, true, "Pinned", words) {
                    pick = Some(Tab::Pinned);
                }
                // More (HTML #morebtn): the lists under it; shows the chosen list's name while one is open
                let more = more_chip(ui, more_on, more_label, if more_on { self.tab.icon() } else { ph::DOTS_THREE }, words);
                egui::Popup::menu(&more).align(egui::RectAlign::BOTTOM_START).gap(6.0).show(|ui| {
                    menu_style(ui, 190.0);
                    for (i, (t, l)) in ROW.iter().enumerate() {
                        if !shown[i] && (i < 3 || pl_vis) && mitem(ui, Some(t.icon()), l, false).clicked() {
                            pick = Some(*t);
                            ui.close();
                        }
                    }
                    for (n, t) in [Tab::Albums, Tab::Artists, Tab::Genres, Tab::Years, Tab::RecentAdd, Tab::RecentPlay, Tab::Favs, Tab::MostPlayed, Tab::Unplayed].into_iter().enumerate() {
                        if n == 4 {
                            msep(ui);
                        }
                        if mitem(ui, Some(t.icon()), t.label(), self.tab == t).clicked() {
                            pick = Some(t);
                            ui.close();
                        }
                    }
                });
                // Playlists chip (right of More): hidden while there are no playlists, unless it is the open tab
                if pl_vis && shown[3] && chip(ui, ph::PLIST, self.tab == Tab::Playlists, true, "Playlists", words) {
                    pick = Some(Tab::Playlists);
                }
                if let Some(t) = pick {
                    self.set_tab(t);
                }
            });
            // wheel over the tab row (48 px high) switches tab, cyclic, in the HTML's tab order; the search box is cleared (setTabNow)
            let r = tab_row.response.rect;
            let hit = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), (r.top() - 8.0)..=(r.bottom() + 8.0));
            if ui.rect_contains_pointer(hit) {
                let (events, now_ms) = ui.input(|i| (i.events.clone(), i.time * 1000.0));
                for ev in events {
                    let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev else { continue };
                    if modifiers.ctrl {
                        continue;
                    }
                    let d = if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
                    let px = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => 100.0,
                        egui::MouseWheelUnit::Page => 300.0,
                    };
                    let steps = self.tab_wheel.step(-d * px, now_ms);
                    if steps != 0 {
                        const ORDER: [Tab; 13] = TAB_ORDER;
                        let at = ORDER.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
                        let next = ORDER[(at + steps).rem_euclid(ORDER.len() as isize) as usize];
                        if !self.search.is_empty() {
                            self.search.clear();
                            self.dirty = true;
                        }
                        self.set_tab(next);
                    }
                }
            }
            ui.add_space(12.0);
            // #sw: padding 4 16 8, gap 6; the box takes what the 32 px circles leave
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                let sort_ci = if self.full_on() { None } else { self.sort_ctx() };
                let pl_list = self.tab == Tab::Playlists && self.group.is_none() && !self.full_on();
                let buttons = 1.0 + if sort_ci.is_some() { 1.0 } else { 0.0 } + if self.search.is_empty() { 0.0 } else { 1.0 } + if pl_list { 2.0 } else { 0.0 };
                let w = (ui.available_width() - 8.0 - buttons * (32.0 + 6.0)).max(60.0); // HTML #sw: right padding 16
                let r = ui.add(egui::TextEdit::singleline(&mut self.search).id_salt("lib_search").hint_text(match self.tab {
                    _ if self.full_search => "Search songs, albums, artists, genres, folders".to_string(),
                    Tab::Songs => "Search songs".to_string(),
                    Tab::Dir => "Search this folder".to_string(),
                    Tab::Pinned => "Search pinned items".to_string(),
                    t => format!("Search {}", t.label().to_lowercase()),
                }).font(egui::FontId::proportional(13.6)).desired_width(w).margin(egui::Margin::symmetric(12, 8)));
                if r.changed() {
                    self.dirty = true;
                    self.kb = None;
                }
                if std::mem::take(&mut self.focus_search) {
                    r.request_focus();
                }
                if !self.search.is_empty() && circ(ui, ph::X, MUTED, "Clear search").clicked() {
                    self.search.clear();
                    self.dirty = true;
                }
                // HTML #scope: Full search on / off
                if circ_toggle(ui, ph::MAGNIFYING_GLASS, self.full_search, ac, "Full search: everything (Alt+F)") {
                    self.toggle_full();
                }
                if let Some(ci) = sort_ci {
                    let sort_btn = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort");
                    // HTML #smenu: stays open while you pick (checked item green + tick, "Descending" check item, no Ascending item)
                    egui::Popup::menu(&sort_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        menu_style(ui, 190.0);
                        mhead(ui, "Sort by");
                        let list: &[(QSort, &str)] = match ci {
                            0 => &qsort::SORTS,
                            1 => &qsort::INFOLDER,
                            _ => &qsort::FOLDERS,
                        };
                        let mut changed = false;
                        for (k, n) in list {
                            if mitem(ui, None, n, self.sorts[ci].0 == *k).clicked() {
                                if self.sorts[ci].0 != *k {
                                    self.sorts[ci].1 = *k == QSort::Modified; // Date modified starts newest first, the others ascending
                                }
                                self.sorts[ci].0 = *k;
                                changed = true;
                            }
                        }
                        msep(ui);
                        if mitem(ui, None, "Descending", self.sorts[ci].1).clicked() {
                            self.sorts[ci].1 = !self.sorts[ci].1;
                            changed = true;
                        }
                        if changed {
                            self.save_sorts();
                            self.dirty = true;
                            self.lib_req = Some(0.0);
                        }
                    });
                }
                if pl_list {
                    // playlist list: sort menu (created / name / song count) and New playlist
                    let sb = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort");
                    egui::Popup::menu(&sb).align(egui::RectAlign::BOTTOM_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        menu_style(ui, 190.0);
                        mhead(ui, "Sort by");
                        let mut changed = false;
                        for (k, nm) in [(0u8, "Date created"), (1, "Name"), (2, "Song count")] {
                            if mitem(ui, None, nm, self.pl_sort.0 == k).clicked() {
                                if self.pl_sort.0 != k {
                                    self.pl_sort.1 = k == 2;
                                }
                                self.pl_sort.0 = k;
                                changed = true;
                            }
                        }
                        msep(ui);
                        if mitem(ui, None, "Descending", self.pl_sort.1).clicked() {
                            self.pl_sort.1 = !self.pl_sort.1;
                            changed = true;
                        }
                        if changed {
                            self.pl_sort_save();
                            self.dirty = true;
                            self.lib_req = Some(0.0);
                        }
                    });
                    let nb = circ(ui, ph::PLUS, MUTED, "New playlist");
                    if nb.clicked() {
                        self.pl_new_dialog(nb.rect.left_bottom() + egui::vec2(0.0, 6.0));
                    }
                }
            });
            ui.add_space(8.0);
            // .stat: padding 0 16 6, .78rem, green
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                let line = |t: String| egui::RichText::new(t).size(12.5).color(ACCENT);
                if self.full_on() {
                    if self.rows.is_empty() {
                        ui.label(line("No results".to_string()));
                    }
                } else if self.tab.grouped() && self.group.is_none() {
                    ui.label(line(format!("{} {}", self.row_folders, self.tab.label().to_lowercase())));
                } else if matches!(self.tab, Tab::Dir | Tab::Pinned) && self.row_folders > 0 {
                    ui.label(line(format!("{} folders, {}", self.row_folders, plural(self.row_songs))));
                } else {
                    ui.label(line(plural(self.row_songs)));
                }
                ui.label(line(self.status.clone()));
                let left = self.art.warm_left();
                if left > 0 {
                    ui.label(line(format!("Covers: {left} left")));
                }
            });
            ui.add_space(6.0);
            // Directory: inside a folder show back, cover, name, shuffle and play
            let mut pl_out: Vec<(u8, egui::Pos2, String)> = vec![]; // playlist menu rows (pl_menu)
            let mut pl_adds: Vec<(Vec<Arc<Song>>, egui::Pos2, bool)> = vec![]; // "Add to playlist..." picks
            let mut pl_ops: Vec<(u8, i64, String)> = vec![]; // 0 move up, 1 move down, 2 remove (song rows inside a playlist)
            let pl_open_id: Option<i64> = if self.tab == Tab::Playlists { self.group.as_deref().and_then(|k| k.parse().ok()) } else { None };
            let mut go_back = false;
            let mut play_all = false;
            let mut shuf_all = false;
            if !self.full_on() && ((self.tab == Tab::Dir && self.can_go_back()) || (self.tab.grouped() && self.group.is_some())) {
                let name = if self.tab == Tab::Playlists { self.pl_name_of(self.group.as_deref().unwrap_or("")) } else if self.tab.grouped() { Self::group_label(self.tab, self.group.as_deref().unwrap_or("")) } else { self.cur_dir().map(|p| dir_name(Path::new(&p))).unwrap_or_default() };
                let sub = if self.row_folders > 0 { format!("{} folders, {}", self.row_folders, plural(self.row_songs)) } else { plural(self.row_songs) };
                let art = self
                    .rows
                    .iter()
                    .find_map(|r| match r {
                        Row::Song(i) => Some(*i),
                        Row::Folder(f) => f.art_song,
                        Row::Head { .. } => None,
                    })
                    .and_then(|i| art_of(&self.art, &self.songs[i], false));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.set_min_height(56.0); // the row is as tall as the cover from the start, so the back button centres on it
                    if icon_btn(ui, ph::CARET_LEFT, 30.0, false, none, ink, "Back").clicked() {
                        go_back = true;
                    }
                    let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 4.0, egui::Color32::from_gray(38));
                    if let Some(t) = &art {
                        egui::Image::new((t.id(), r.size())).corner_radius(4.0).paint_at(ui, r);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(&name).strong().size(15.0));
                        ui.label(egui::RichText::new(sub).size(12.5).weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, ph::PLAY, 46.0, true, ACCENT, egui::Color32::BLACK, "Play").clicked() && self.row_songs > 0 {
                            play_all = true;
                        }
                        if icon_btn(ui, ph::SHUFFLE, 34.0, false, none, ink, "Shuffle play").clicked() && self.row_songs > 0 {
                            shuf_all = true;
                        }
                        if pl_open_id.is_some() {
                            let mb = icon_btn(ui, ph::DOTS_THREE, 34.0, false, none, ink, "More");
                            egui::Popup::menu(&mb).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                                menu_style(ui, 210.0);
                                if let Some(k) = self.group.clone() {
                                    pl_menu(ui, &k, self.pins.contains(&format!("p:{}", self.pl_name_of(&k))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &k, false).len(), &mut pl_out);
                                }
                            });
                        }
                    });
                });
            }
            if let Some(f) = remove {
                self.ly_ask = Some(LyAsk::RemoveFolder(f)); // asks first (R144), `ly_ask_ui` does the removal
            }
            ui.add_space(6.0);

            let cur_path = self.cur.and_then(|i| self.queue.get(i)).map(|s| s.path.clone());
            let row_h = 64.0;
            let n = self.rows.len();
            let in_dir = self.tab == Tab::Dir;
            let lib_file = self.eff_file();
            let grouped_tab = self.tab.grouped();
            let tab_now = self.tab;
            let audio_on = self.engine.as_ref().is_some_and(|e| e.is_playing());
            let cur_dir = cur_path.as_deref().and_then(|p| Path::new(p).parent()).map(|p| p.to_string_lossy().into_owned());
            let mut play: Option<usize> = None;
            let mut hov_ri: Option<usize> = None; // row under the pointer (cover preload)
            let mut see: Option<Tab> = None;
            let full = self.full_on();
            let mut nav: Option<String> = None;
            let mut open_group: Option<(Tab, String)> = None;
            let mut det_req: Option<String> = None; // "Song details" menu item: path of the song
            let mut ly_req: Vec<Vec<Arc<Song>>> = vec![]; // lyrics menu items: one song = Find lyrics online, several = Fetch lyrics from web
            let mut locs: Vec<(u8, String)> = vec![]; // 6 = open several folders, 1 = show in Directory tab, 3 = open file location, 4 = open folder
            let mut tog_play = false; // cover button of the playing song / folder: play / pause
            let mut rescans: Vec<String> = vec![]; // folders to rescan (row button / menu)
            let idle_scan = self.scan_rx.is_none();
            let mut toggles: Vec<(u8, String)> = vec![]; // 0 = pin / unpin key, 1 = favourite / unfavourite path
            let mut acts: Vec<(u8, Vec<Arc<Song>>)> = vec![]; // 0 = play next, 1 = add to queue, 2 = play now
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut lib_sa = egui::ScrollArea::vertical().id_salt(("lib_scroll", self.nav_gen)).auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            let lib_req = self.lib_req.take();
            if let Some(y) = self.lib_sc.pre(&ctx, lib_req) {
                lib_sa = lib_sa.vertical_scroll_offset(y);
            }
            let over = self.lib_sc.over();
            let kb_l = self.kb_row(KB_LIB);
            let az_pad = if self.az_on { AZ_PAD } else { 0.0 };
            let lib_out = lib_sa.show_rows(ui, row_h, n, |ui, range| {
                // overscroll: the rows move, the clip stays (it is moved along with the shapes, so shift it first)
                ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
                ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
                if az_pad > 0.0 {
                    ui.set_max_width(ui.available_width() - az_pad); // #lw.hasidx #list{padding-right:26px}
                }

                let hterms: Vec<String> = self.search.trim().to_lowercase().split_whitespace().map(String::from).collect();
                for ri in range {
                    match &self.rows[ri] {
                        Row::Song(si) => {
                            let s = self.songs[*si].clone();
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                            let playing = cur_path.as_deref() == Some(s.path.as_str());
                            row_bg(ui, rect, &resp, playing);
                            if kb_l == Some(ri) {
                                kb_ring(ui, rect);
                            }
                            if let Some((hp, ht)) = &self.hl {
                                if *hp == s.path {
                                    let e = (now - ht) as f32;
                                    let a = if e < 1.32 { 1.0 } else { (1.0 - (e - 1.32) / 0.88).max(0.0) };
                                    ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgba_unmultiplied(29, 185, 84, (0.28 * 255.0 * a) as u8));
                                }
                            }
                            let hov = row_hovered(ui, rect, &resp);
                            if hov {
                                hov_ri = Some(ri);
                            }
                            let art = art_of(&self.art, &s, false);
                            let (sub_txt, sub_hl) = song_sub(&s, &hterms);
                            row_draw_p(ui, rect, 8.0, 68.0, &shown_title(&s, lib_file), &sub_txt, playing, false, art.as_ref(), 44.0, &hterms, 0, sub_hl);
                            if hov {
                                row_play_overlay(ui, rect, 8.0, playing && audio_on);
                            }
                            if playing {
                                row_eq(ui, rect, &self.eq);
                            }
                            let mresp = row_more(ui, rect, ("l", ri), hov);
                            // HTML list.onclick: the cover button of the current song = play / pause (never restarts); other covers play
                            let cov = on_cover(ui, rect, 8.0);
                            if resp.clicked() && cov && playing && !mresp.hovered() {
                                tog_play = true;
                            } else if (resp.double_clicked() || (resp.clicked() && cov)) && !mresp.hovered() && !(cov && playing) {
                                play = Some(ri);
                            }
                            let mut menu = |ui: &mut egui::Ui| {
                                menu_style(ui, 210.0);
                                if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                    acts.push((0, vec![s.clone()]));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                                    acts.push((1, vec![s.clone()]));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                    pl_adds.push((vec![s.clone()], menu_at(ui), false));
                                    ui.close();
                                }
                                msep(ui);
                                let pk = format!("t:{}", s.path);
                                if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                    toggles.push((0, pk));
                                    ui.close();
                                }
                                let is_fav = self.favs.contains(&s.path);
                                if mitem(ui, Some(if is_fav { ph::HEART_FILL } else { ph::HEART }), if is_fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
                                    toggles.push((1, s.path.clone()));
                                    ui.close();
                                }
                                msep(ui);
                                if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
                                    locs.push((3, s.path.clone()));
                                    ui.close();
                                }
                                if !in_dir || self.lin_path.as_deref() != Some(self.sdir[*si].as_str()) || self.dir_mode != DirMode::Linear {
                                    if mitem(ui, Some(ph::QUEUE), "Show in Directory tab", false).clicked() {
                                        locs.push((1, s.path.clone()));
                                        ui.close();
                                    }
                                }
                                if let Some(pid) = pl_open_id {
                                    // HTML: Move up / Move down only while the search box is empty
                                    let free = self.search.trim().is_empty();
                                    msep(ui);
                                    if free && ri > 0 && mitem(ui, Some(ph::CARET_UP), "Move up", false).clicked() {
                                        pl_ops.push((0, pid, s.path.clone()));
                                        ui.close();
                                    }
                                    if free && ri + 1 < n && mitem(ui, Some(ph::CARET_DOWN), "Move down", false).clicked() {
                                        pl_ops.push((1, pid, s.path.clone()));
                                        ui.close();
                                    }
                                    if mitem(ui, Some(ph::MINUS), "Remove from this playlist", false).clicked() {
                                        pl_ops.push((2, pid, s.path.clone()));
                                        ui.close();
                                    }
                                }
                                msep(ui);
                                if mitem(ui, Some(ph::LRCDL), "Find lyrics online\u{2026}", false).clicked() {
                                    ly_req.push(vec![s.clone()]);
                                    ui.close();
                                }
                                if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
                                    det_req = Some(s.path.clone());
                                    ui.close();
                                }
                            };
                            resp.context_menu(|ui| menu(ui));
                            egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                        }
                        Row::Head { title, n, all } => {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::hover());
                            let p = ui.painter();
                            // first heading (user: no gap above it): centred in its row instead of sitting at the bottom
                            let bot = if ri == 0 { rect.center().y + 14.0 } else { rect.bottom() };
                            let t = p.text(egui::pos2(rect.left() + 8.0, bot - 6.0), egui::Align2::LEFT_BOTTOM, *title, bold(19.2), egui::Color32::WHITE);
                            p.text(egui::pos2(t.right() + 8.0, bot - 8.0), egui::Align2::LEFT_BOTTOM, thousands(*n), egui::FontId::proportional(12.5), MUTED);
                            if let Some(tab) = all {
                                let b = egui::Rect::from_min_size(egui::pos2(rect.right() - 84.0, bot - 34.0), egui::vec2(76.0, 28.0));
                                let r = ui.interact(b, ui.id().with(("seeall", ri)), egui::Sense::click());
                                ui.painter().rect_filled(b, 14.0, egui::Color32::from_gray(if r.hovered() { 51 } else { 42 }));
                                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, "See all", semibold(12.5), egui::Color32::WHITE);
                                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    see = Some(*tab);
                                }
                            }
                        }
                        Row::Folder(f) => {
                            // the tab this row is a group of (an album / artist / genre list, or a Full search hit)
                            let rk = if full || self.tab == Tab::Pinned { self.full_kind.get(&ri).copied() } else { grouped_tab.then_some(tab_now) };
                            let grouped_tab = rk.is_some();
                            let tab_now = rk.unwrap_or(tab_now);
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                            row_bg(ui, rect, &resp, false);
                            if kb_l == Some(ri) {
                                kb_ring(ui, rect);
                            }
                            let hov = row_hovered(ui, rect, &resp);
                            if hov {
                                hov_ri = Some(ri);
                            }
                            // HTML markPlaying: folder rows (linear: its own folder, tree: also sub-folders) are `on`; album / artist / genre group rows never are
                            let on = if grouped_tab { false } else { cur_dir.as_deref().is_some_and(|d| if f.recursive { Path::new(d).starts_with(Path::new(&f.path)) } else { d == f.path }) };
                            let art = f.art_song.and_then(|i| art_of(&self.art, &self.songs[i], false));
                            // HTML rbBtn: every folder row (not album / artist / genre groups) has a rescan button, padding-right 78
                            let has_rb = !grouped_tab;
                            let pad = if has_rb { 78.0 } else { 44.0 };
                            // romanized names: the artist rows and the artist shown under an album
                            let name = if grouped_tab && tab_now == Tab::Artists {
                                crate::roman::show(&f.name).into_owned()
                            } else if grouped_tab && tab_now == Tab::Albums {
                                crate::trans::shown(&f.name).into_owned()
                            } else {
                                f.name.clone()
                            };
                            let sub = match f.sub.split_once(" \u{b7} ") {
                                Some((a, rest)) if grouped_tab && tab_now == Tab::Albums => format!("{} \u{b7} {rest}", crate::roman::show(a)),
                                _ => f.sub.clone(),
                            };
                            // HTML groupRow: the name and the album's artist are highlighted, the song count is not
                            let sub_hl = if grouped_tab && tab_now == Tab::Albums { sub.find(" \u{b7} ").unwrap_or(0) } else { 0 };
                            // HTML folder row: "N songs · hl(parent)": the parent folder's name is highlighted too
                            let (sub_from, sub_hl) = if !grouped_tab { sub.find(" - ").map_or((0, 0), |i| (i + 3, sub.len())) } else { (0, sub_hl) };
                            row_draw_p(ui, rect, 8.0, 68.0, &name, &sub, on, true, art.as_ref(), pad, &hterms, sub_from, sub_hl);
                            if hov {
                                row_play_overlay(ui, rect, 8.0, on && audio_on);
                            }
                            if on {
                                row_eq_p(ui, rect, &self.eq, pad - 44.0);
                            }
                            let mresp = row_more(ui, rect, ("l", ri), hov);
                            let rbresp = has_rb.then(|| row_rb(ui, rect, ("l", ri), hov, !idle_scan));
                            if let Some(rb) = &rbresp {
                                if rb.clicked() {
                                    rescans.push(f.path.clone());
                                }
                            }
                            let rb_hot = rbresp.as_ref().is_some_and(|r| r.hovered());
                            if resp.clicked() && !mresp.hovered() && !rb_hot {
                                if on && on_cover(ui, rect, 8.0) {
                                    tog_play = true; // folder that holds the current song: cover = play / pause
                                } else if on_cover(ui, rect, 8.0) {
                                    // HTML: the play button on a folder / group cover plays all its songs
                                    acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                } else if grouped_tab {
                                    open_group = Some((tab_now, f.path.clone()));
                                } else {
                                    nav = Some(f.path.clone());
                                }
                            }
                            let mut menu = |ui: &mut egui::Ui| {
                                menu_style(ui, 210.0);
                                if tab_now == Tab::Playlists && grouped_tab {
                                    pl_menu(ui, &f.path, self.pins.contains(&format!("p:{}", self.pl_name_of(&f.path))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &f.path, false).len(), &mut pl_out);
                                    return;
                                }
                                if mitem(ui, Some(ph::PLAY), "Play", false).clicked() {
                                    acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                    acts.push((0, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                                    acts.push((1, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                    pl_adds.push((if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }, menu_at(ui), false));
                                    ui.close();
                                }
                                if grouped_tab {
                                    let gk = match tab_now {
                                        Tab::Albums => Some("album"),
                                        Tab::Artists => Some("artist"),
                                        Tab::Genres => Some("genre"),
                                        _ => None,
                                    };
                                    if let Some(gk) = gk {
                                        let pk = format!("g:{gk}:{}", f.path.to_lowercase());
                                        if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                            toggles.push((0, pk));
                                            ui.close();
                                        }
                                        msep(ui);
                                        let group_dirs = |gs: Vec<Arc<Song>>| {
                                            let mut ds: Vec<String> = vec![];
                                            for s in gs {
                                                if let Some(d) = Path::new(&s.path).parent().map(|d| d.to_string_lossy().into_owned()) {
                                                    if !ds.contains(&d) {
                                                        ds.push(d);
                                                    }
                                                }
                                            }
                                            ds
                                        };
                                        if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
                                            let ds = group_dirs(self.group_songs(tab_now, &f.path));
                                            if !ds.is_empty() {
                                                locs.push((6, ds.join("\n")));
                                            }
                                            ui.close();
                                        }
                                    }
                                }
                                if !grouped_tab {
                                    msep(ui);
                                    let pk = format!("d:{}", f.path);
                                    if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                        toggles.push((0, pk));
                                        ui.close();
                                    }
                                    if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
                                        locs.push((4, f.path.clone()));
                                        ui.close();
                                    }
                                    msep(ui);
                                    if mitem(ui, Some(ph::ARROWS_CLOCKWISE), "Rescan folder", false).clicked() {
                                        rescans.push(f.path.clone());
                                        ui.close();
                                    }
                                }
                                let ls = self.menu_songs(ui.input(|i| i.time), tab_now, grouped_tab, &f.path, f.recursive);
                                if !ls.is_empty() {
                                    msep(ui);
                                    if mitem(ui, Some(ph::LRCDL), if ls.len() == 1 { "Find lyrics online\u{2026}" } else { "Fetch lyrics from web" }, false).clicked() {
                                        ly_req.push(ls.to_vec());
                                        ui.close();
                                    }
                                }
                            };
                            resp.context_menu(|ui| menu(ui));
                            egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                        }
                    }
                }
                });
            });
            self.lib_view_h = lib_out.inner_rect.height();
            self.lib_off = lib_out.state.offset().y;
            self.lib_list = lib_out.inner_rect;
            for (k, p) in locs {
                self.loc_action(&ctx, k, &p);
            }
            for l in ly_req {
                self.ly_menu_songs(&ctx, l);
            }
            if let Some(p) = det_req {
                self.details_open(&p);
            }
            self.pl_menu_run(&ctx, std::mem::take(&mut pl_out));
            for (k, id, p) in pl_ops {
                match k {
                    0 => self.pl_move(id, &p, -1),
                    1 => self.pl_move(id, &p, 1),
                    _ => self.pl_remove(id, &p),
                }
            }
            for (l, at, qs) in pl_adds {
                self.pl_open(l, at, qs);
            }
            if let Some(d) = rescans.into_iter().next() {
                self.start_scan_of(&ctx, vec![d], false);
            }
            self.lib_sc.post(ui.layer_id(), lib_out.inner_rect, lib_out.content_size.y, lib_out.state.offset().y);
            self.lib_sc.glow(ui.painter(), lib_out.inner_rect, ac);
            if let Some(y) = hsb(ui, "lib", lib_out.inner_rect, lib_out.content_size.y, lib_out.state.offset().y, 0.0) {
                self.lib_req = Some(y);
            }
            self.az_ui(ui, lib_out.inner_rect, lib_out.state.offset().y);
            for (k, v) in toggles {
                if k == 0 {
                    self.toggle_pin(&v);
                } else {
                    self.toggle_fav(&v);
                }
            }
            if n == 0 && self.scan_rx.is_none() && (self.tab == Tab::Pinned || self.tab.smart() || (self.tab.grouped() && self.group.is_none())) {
                ui.add_space(16.0);
                for l in self.tab.empty_msg().lines() {
                    ui.label(egui::RichText::new(l).size(13.6).color(MUTED));
                }
            } else if n == 0 && self.scan_rx.is_none() {
                ui.weak(if self.songs.is_empty() {
                    "No songs yet."
                } else if self.search.trim().is_empty() {
                    "Nothing in this folder."
                } else {
                    "Nothing matches the search."
                });
            }
            for (kind, list) in acts {
                match kind {
                    0 => self.queue_play_next_many(list),
                    1 => self.queue_add_many(list),
                    _ => self.play_list(list),
                }
            }
            if tog_play {
                self.toggle_play();
            }
            if let Some(ri) = hov_ri.or(kb_l) {
                self.hov_cand = Some(HovTarget::Row(ri));
            }
            if let Some(ri) = play {
                self.play_from_rows(ri);
            }
            if shuf_all {
                let idxs: Vec<usize> = self.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Song(_))).map(|(i, _)| i).collect();
                if !idxs.is_empty() {
                    self.shuffle = true;
                    self.put("shuffle", "1");
                    let k = (self.rand() % idxs.len() as u64) as usize;
                    self.play_from_rows(idxs[k]);
                }
            }
            if go_back {
                self.go_back();
            }
            if play_all {
                if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(_))) {
                    self.play_from_rows(ri);
                }
            }
            if let Some(t) = see {
                self.see_all(t);
            }
            if let Some((t, g)) = open_group {
                if full {
                    self.search.clear();
                    self.set_tab(t);
                }
                self.group = Some(g);
                self.nav_gen = self.nav_gen.wrapping_add(1);
                self.dirty = true;
            }
            if let Some(p) = nav {
                if full {
                    self.search.clear();
                    self.dir_mode = DirMode::Linear;
                }
                if self.tab != Tab::Dir {
                    self.set_tab(Tab::Dir); // a pinned folder opens in the Directory tab
                }
                self.navigate(Some(p));
            }
            });
        });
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
        egui::Panel::right("queue").resizable(false).exact_size(q_w0).frame(egui::Frame::NONE).show(ui, |ui| {
            q_rect = ui.max_rect();
            // phone: the pane is inset 16 px on the player-gradient background (HTML #now padding 16, #lyc)
            let q_area = if phone {
                theme::grad(ui.painter(), ui.max_rect(), np_a, np_b, &th);
                ui.max_rect().shrink(16.0)
            } else {
                ui.max_rect()
            };
            theme::grad(ui.painter(), q_area, q_a, q_b, &th);
            if self.ly.shown {
                let tools_right = if phone { ctx.content_rect().right() } else { q_area.right() } - tools_gap; // phone: the pane is inset
                self.lyrics_pane(ui, q_area, q_a, q_b, ac, tools_right, phone);
                if !phone {
                    self.ly_pact(ui, q_area);
                }
                // right-click anywhere on the lyrics goes straight to the player (phone: the player view; wide: leave the lyrics pane)
                let ly_bg = ui.interact(q_area, ui.make_persistent_id("ly_bg"), egui::Sense::hover());
                if ly_bg.contains_pointer() && self.lyed.is_none() && ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary)) {
                    if phone {
                        self.pview = 1;
                    } else {
                        self.ly_set_pane(false);
                    }
                }
                ui.allocate_rect(q_rect, egui::Sense::hover());
                return;
            }
            let q_margin = if phone { egui::Margin { left: 28, right: 28, top: 16, bottom: 16 } } else { egui::Margin::symmetric(12, 0) };
            contained(ui, q_margin, |ui| {
            // #uh: padding 46 2 6 8, a 32 px row (title, then 32 px circle buttons under the Theme button), gap 4, centred totals
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            ui.add_space(if phone { 0.0 } else { 46.0 });
            let mut clear = false;
            let n = self.queue.len();
            let head = if self.q_sel_mode {
                let k = self.q_sel.len();
                if k > 0 { format!("{} SELECTED", thousands(k)) } else { "SELECT SONGS".to_string() }
            } else if n == 0 { "QUEUE".to_string() } else { format!("QUEUE \u{b7} {} SONG{}{}", thousands(n), if n == 1 { "" } else { "S" }, if self.shuffle { " \u{b7} SHUFFLE ON" } else { "" }) };
            let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
            let (left_x, right_x) = (row.left() + 8.0 + if phone { 38.0 } else { 0.0 }, if phone { (row.right() - 2.0).min(ui.ctx().content_rect().right() - WIN_BTNS_W - 10.0) } else { row.right() - 2.0 }); // phone: 46 px left padding clears the round Player button; the header buttons stop left of the window buttons
            let nb = if self.q_sel_mode { 6.0 } else if n > 0 { 2.0 } else { 0.0 }; // header buttons
            let hp = ui.painter().with_clip_rect(egui::Rect::from_min_max(egui::pos2(left_x, row.top()), egui::pos2(right_x - nb * 40.0, row.bottom())));
            let mut pl_q: Vec<(Vec<Arc<Song>>, egui::Pos2, bool)> = vec![]; // queue "Add to playlist..." picks (songs, place, leave select mode)
            let mut rm_set: Option<std::collections::HashSet<String>> = None;
            let mut sel_on = false;
            let mut x = left_x;
            for ch in head.chars() {
                let g = hp.text(egui::pos2(x, row.center().y), egui::Align2::LEFT_CENTER, ch.to_string(), egui::FontId::proportional(12.0), MUTED);
                x += g.width() + 12.0 * 0.07;
            }
            if self.q_sel_mode {
                // select mode (HTML paintUh): All / None, Playlist, Remove, Done
                let k = self.q_sel.len();
                let all = n > 0 && k == n;
                let cy = if phone { ui.ctx().content_rect().top() + 26.0 } else { row.center().y }; // phone: the buttons share the row of the window buttons (centre y 26)
                if q_ub(ui, "q_done", egui::pos2(right_x - 16.0, cy), "check", "Done", true).clicked() {
                    self.q_sel_set(false);
                }
                if q_ub(ui, "q_rm", egui::pos2(right_x - 56.0, cy), "trash", "Remove the selected songs from the queue (D)", k > 0).clicked() {
                    rm_set = Some(self.q_sel.clone());
                }
                if q_ub(ui, "q_pl", egui::pos2(right_x - 96.0, cy), "addpl", "Add the selected songs to a playlist", k > 0).clicked() {
                    let l: Vec<Arc<Song>> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).cloned().collect();
                    pl_q.push((l, egui::pos2(right_x - 150.0, row.bottom() + 6.0), true));
                }
                if q_ub(ui, "q_tags", egui::pos2(right_x - 176.0, cy), "edit", "Edit the tags of the selected songs", k > 0).clicked() {
                    let mut seen = std::collections::HashSet::new();
                    let paths: Vec<String> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path) && seen.insert(s.path.clone())).map(|s| s.path.clone()).collect();
                    let c2 = ui.ctx().clone();
                    self.taged_open(&c2, paths);
                }
                if q_ub(ui, "q_art", egui::pos2(right_x - 216.0, cy), "img", "Set the album art of the selected songs", k > 0).clicked() {
                    let mut seen = std::collections::HashSet::new();
                    let paths: Vec<String> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path) && seen.insert(s.path.clone())).map(|s| s.path.clone()).collect();
                    let c2 = ui.ctx().clone();
                    self.art_open_many(&c2, paths);
                }
                if q_ub(ui, "q_all", egui::pos2(right_x - 136.0, cy), if all { "selnone" } else { "selall" }, if all { "Select none" } else { "Select all" }, true).clicked() {
                    if all {
                        self.q_sel.clear();
                    } else {
                        for s in &self.queue {
                            self.q_sel.insert(s.path.clone());
                        }
                    }
                    self.q_sel_last = None;
                }
            } else if n > 0 {
                let cy = if phone { ui.ctx().content_rect().top() + 26.0 } else { row.center().y }; // phone: the buttons share the row of the window buttons (centre y 26)
                if q_ub(ui, "q_sel", egui::pos2(right_x - 56.0, cy), "check", "Select songs", true).clicked() {
                    sel_on = true;
                }
                let mresp = q_ub(ui, "q_more", egui::pos2(right_x - 16.0, cy), "more", "", true);
                egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
                    menu_style(ui, 270.0);
                    if mitem(ui, Some(ph::LIST_PLUS), "Add whole queue to playlist\u{2026}", false).clicked() {
                        pl_q.push((self.queue.clone(), menu_at(ui), false));
                        ui.close();
                    }
                    if mitem(ui, Some(ph::CHECK), "Select songs", false).clicked() {
                        sel_on = true;
                        ui.close();
                    }
                    msep(ui);
                    if mitem(ui, Some(ph::TRASH), "Clear queue (keep playing song)", false).clicked() {
                        clear = true;
                        ui.close();
                    }
                });
            }
            if sel_on {
                self.q_sel_set(true);
            }
            if n > 0 && !self.q_sel_mode {
                // lengths that are not known yet count as 0 and add a "+"
                let dur_of = |s: &Arc<Song>| (s.dur as f64).max(0.0);
                let plus = if self.queue.iter().any(|s| s.dur as f64 <= 0.0) { "+" } else { "" };
                let total: f64 = self.queue.iter().map(dur_of).sum();
                let left = match self.cur {
                    Some(c) => {
                        let after: f64 = self.queue.iter().skip(c + 1).map(dur_of).sum();
                        let played = self.engine.as_ref().map_or(0.0, |e| e.position());
                        after + self.queue.get(c).map_or(0.0, |s| (dur_of(s) - played).max(0.0))
                    }
                    None => total,
                };
                ui.add_space(4.0);
                let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 17.0), egui::Sense::hover());
                let mid = egui::pos2((line.left() + 8.0 + line.right() - 2.0) / 2.0, line.center().y);
                ui.painter().text(mid, egui::Align2::CENTER_CENTER, format!("{}{plus} total \u{b7} {}{plus} left", fmt_len(total), fmt_len(left)), egui::FontId::proportional(12.5), egui::Color32::from_gray(208));
            }
            // search + sort (user's addition; styled like the library's #sw row: box, 32 px circles, gap 6)
            let mut q_changed = false;
            let mut resort = false;
            if n > 0 {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let buttons = if self.q_search.is_empty() { 1.0 } else { 2.0 };
                    let w = (ui.available_width() - 2.0 - buttons * (32.0 + 6.0)).max(60.0); // sort circle lines up with the "..." circle above
                    let r = ui.add(egui::TextEdit::singleline(&mut self.q_search).id_salt("queue_search").hint_text("Search queue").font(egui::FontId::proportional(13.6)).desired_width(w).margin(egui::Margin::symmetric(12, 8)));
                    q_changed = r.changed();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) && !self.q_search.is_empty() {
                        self.q_search.clear();
                        q_changed = true;
                    }
                    if !self.q_search.is_empty() && circ(ui, ph::X, MUTED, "Clear search").clicked() {
                        self.q_search.clear();
                        q_changed = true;
                    }
                    let sort_btn = circ(ui, ph::FUNNEL_SIMPLE, MUTED, "Sort queue");
                    egui::Popup::menu(&sort_btn).align(egui::RectAlign::BOTTOM_END).gap(6.0).show(|ui| {
                        menu_style(ui, 190.0);
                        mhead(ui, "Sort by");
                        for (by, name) in qsort::SORTS {
                            if mitem(ui, None, name, self.q_sort == Some(by)).clicked() {
                                // a new field starts ascending, Date modified newest first
                                if self.q_sort != Some(by) {
                                    self.q_sort_desc = by == QSort::Modified;
                                }
                                self.q_sort = Some(by);
                                resort = true;
                                ui.close();
                            }
                        }
                        msep(ui);
                        if mitem(ui, None, "Descending", self.q_sort_desc).clicked() {
                            self.q_sort_desc = !self.q_sort_desc;
                            resort = true;
                            ui.close();
                        }
                    });
                });
            } else {
                self.q_search.clear();
            }
            if resort {
                self.queue_sort();
            }
            ui.add_space(6.0);

            let row_h = 64.0;
            let qn = self.queue.len();
            // while searching, the list shows the matches only (no dragging); the cache is redone when the text or the queue changes
            let filtering = !self.q_search.trim().is_empty();
            if filtering {
                let sig = self.queue.iter().fold(qn as u64, |h, s| h.wrapping_mul(1099511628211) ^ Arc::as_ptr(s) as u64);
                if self.q_hits_key.1 != sig || self.q_hits_key.0 != self.q_search {
                    self.q_hits = Arc::new(qsort::search(&self.queue, &self.q_search));
                    self.q_hits_key = (self.q_search.clone(), sig);
                }
                self.q_drag = None;
            }
            let hits = filtering.then(|| Arc::clone(&self.q_hits));
            let rows = hits.as_ref().map_or(qn, |h| h.len());
            if q_changed && !filtering {
                self.q_center = true; // back to the playing song
            }
            let mut q_play = None;
            let mut q_cover_tog = false;
            let mut q_remove = None;
            let mut q_move: Option<(usize, usize)> = None;
            let mut q_next = None;
            let mut q_det: Option<String> = None; // "Song details" menu item: path of the song
            let mut q_ly: Vec<Arc<Song>> = vec![];
            let mut q_locs: Vec<(u8, String)> = vec![]; // 1 = show in Directory tab, 2 = add to queue, 3 = open file location
            let mut q_tog: Vec<(u8, String)> = vec![];
            ui.spacing_mut().item_spacing.y = 0.0;
            let now = ui.input(|i| i.time);
            // drag-to-reorder (HTML qd): driven by the raw pointer, so it goes on when the grip row scrolls out of view
            let mut scroll_by = None;
            if self.q_drag.as_ref().is_some_and(|d| d.n != qn) {
                self.q_drag = None;
            }
            if let Some(d) = self.q_drag.as_mut() {
                let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
                if !d.settling() {
                    if let Some(p) = pos {
                        d.pointer(p.y, self.q_view.top(), self.q_off);
                    }
                    let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                    if esc || !down {
                        if d.go {
                            d.release(!esc, now);
                        } else {
                            self.q_drag = None; // a press without movement
                        }
                    }
                }
                if let Some(d) = self.q_drag.as_ref() {
                    let v = d.autoscroll(self.q_view.top(), self.q_view.bottom());
                    if v != 0.0 {
                        let max_off = (qn as f32 * row_h - self.q_view.height()).max(0.0);
                        scroll_by = Some((self.q_off + v).clamp(0.0, max_off));
                    }
                    rp(ui.ctx());
                }
            }
            // the glide is over: move the song now, before the list is drawn, so no frame shows the old order
            if let Some(m) = self.q_drag.as_ref().and_then(|d| d.finished(now)) {
                self.q_drag = None;
                if let Some((f, t)) = m {
                    self.queue_move(f, t);
                }
            }
            // select mode: songs that left the queue are no longer ticked; an empty queue ends the mode
            if qn == 0 && self.q_sel_mode {
                self.q_sel_set(false);
            }
            if !self.q_sel.is_empty() {
                let present = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).count();
                if present != self.q_sel.len() {
                    let have: std::collections::HashSet<&String> = self.queue.iter().map(|s| &s.path).collect();
                    self.q_sel.retain(|p| have.contains(p));
                }
            }
            // right-button drag (HTML rc): selects the rows it passes over, the list scrolls near its edges; a plain right-click still opens the menu
            if filtering || self.q_drag.is_some() {
                self.q_rc = None;
            }
            if let Some(mut rc) = self.q_rc.take() {
                let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.button_down(egui::PointerButton::Secondary)));
                if let Some(p) = pos.filter(|_| down) {
                    if !rc.go && ((p.y - rc.y0).abs() >= 5.0 || (p.x - rc.x0).abs() >= 5.0) {
                        rc.go = true;
                        self.q_sel_mode = true;
                        rc.base = self.q_sel.clone();
                        rc.mode = self.queue.get(rc.j0).is_some_and(|s| !self.q_sel.contains(&s.path));
                    }
                    if rc.go {
                        let j = (((p.y - self.q_view.top() + self.q_off) / row_h).floor().max(0.0) as usize).min(qn.saturating_sub(1));
                        if rc.j1 != Some(j) {
                            rc.j1 = Some(j);
                            self.q_sel = rc.base.clone();
                            for k in rc.j0.min(j)..=rc.j0.max(j) {
                                if let Some(sk) = self.queue.get(k) {
                                    if rc.mode {
                                        self.q_sel.insert(sk.path.clone());
                                    } else {
                                        self.q_sel.remove(&sk.path);
                                    }
                                }
                            }
                            self.q_sel_last = Some(j);
                        }
                        let z = 48.0;
                        let (top, bot) = (self.q_view.top(), self.q_view.bottom());
                        let v = if p.y < top + z { -((top + z - p.y) / z * 16.0).ceil() } else if p.y > bot - z { ((p.y - (bot - z)) / z * 16.0).ceil() } else { 0.0 };
                        if v != 0.0 {
                            let max_off = (qn as f32 * row_h - self.q_view.height()).max(0.0);
                            scroll_by = Some((self.q_off + v).clamp(0.0, max_off));
                        }
                    }
                }
                if down {
                    self.q_rc = Some(rc);
                    rp(ui.ctx());
                } else if rc.go {
                    self.q_rc_until = now + 0.6; // the release must not open the context menu
                }
            }
            let rc_block = self.q_rc.as_ref().is_some_and(|r| r.go) || now < self.q_rc_until;
            let sel_mode = self.q_sel_mode;
            let (tx, txt) = if sel_mode { (40.0f32, 100.0f32) } else { (24.0f32, 84.0f32) }; // HTML #upn.selmode li .row padding-left 40
            let mut q_toggle: Option<(usize, bool)> = None;
            let mut q_selhere: Option<usize> = None;
            let mut q_multi: Option<u8> = None;
            let mut rc_press: Option<(usize, egui::Pos2)> = None;
            let audio_on = self.engine.as_ref().is_some_and(|e| e.is_playing());
            let q_file = self.name_file == Some(true);
            // centre the playing song: nothing to do near the top (offset stays 0), in the middle of the view once past the middle,
            // and the natural end of the list near the bottom (clamped); runs at start and whenever the playing row changes
            let mut q_want = self.q_req.take();
            if let Some(c) = self.cur.filter(|_| qn > 0 && !filtering) {
                if self.q_prev != Some(c) {
                    self.q_center = true;
                    self.q_prev = Some(c);
                }
                if self.q_center && self.q_view_h > 0.0 && self.q_drag.is_none() {
                    let max_off = (qn as f32 * row_h - self.q_view_h).max(0.0);
                    q_want = Some((c as f32 * row_h - (self.q_view_h - row_h) / 2.0).clamp(0.0, max_off));
                    self.q_center = false;
                } else if self.q_center {
                    rp(ui.ctx());
                }
            } else if !filtering {
                self.q_prev = None;
            }
            if q_changed && filtering {
                q_want = Some(0.0);
            }
            if scroll_by.is_some() {
                q_want = scroll_by;
            }
            let mut q_sa = egui::ScrollArea::vertical().id_salt("queue_scroll").auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            if let Some(y) = self.q_sc.pre(ui.ctx(), q_want) {
                q_sa = q_sa.vertical_scroll_offset(y);
            }
            // a press on a grip is picked up here and becomes a drag after the list is drawn
            let mut q_press: Option<(usize, f32)> = None;
            let over = self.q_sc.over();
            let kb_q = self.kb_row(KB_QUEUE);
            let mut hov_q: Option<Arc<Song>> = None; // queue row under the pointer (cover preload)
            let q_out = q_sa.show_viewport(ui, |ui, viewport| {
                ui.with_visual_transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, -over)), |ui| {
                ui.set_clip_rect(ui.clip_rect().translate(egui::vec2(0.0, over)));
                // all rows keep their place in the content; only those near the view are drawn (HTML BUF), as dragged rows move out of their slot
                let (content, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), rows as f32 * row_h), egui::Sense::hover());
                let first = ((viewport.min.y / row_h).floor().max(0.0) as usize).saturating_sub(2);
                let last = ((viewport.max.y / row_h).ceil().max(0.0) as usize + 2).min(rows);
                let row_rect = |i: usize| egui::Rect::from_min_size(egui::pos2(content.left(), content.top() + i as f32 * row_h), egui::vec2(content.width(), row_h));
                if let Some(d) = self.q_drag.as_mut() {
                    d.update(content.top());
                }
                let drag_j = self.q_drag.as_ref().filter(|d| d.go).map(|d| d.j);
                for slot in first..last {
                    let i = hits.as_ref().map_or(slot, |h| h[slot]);
                    if drag_j == Some(i) {
                        continue; // drawn last, on top
                    }
                    let s = self.queue[i].clone();
                    let rect = row_rect(slot);
                    let resp = ui.interact(rect, ui.make_persistent_id(("qrow", i)), egui::Sense::click());
                    let playing = self.cur == Some(i);
                    let sel_row = sel_mode && self.q_sel.contains(&s.path);
                    if !filtering && resp.contains_pointer() && ui.input(|inp| inp.pointer.button_pressed(egui::PointerButton::Secondary)) {
                        if let Some(p) = ui.input(|inp| inp.pointer.interact_pos()) {
                            rc_press = Some((i, p));
                        }
                    }
                    let off = self.q_drag.as_mut().map_or(0.0, |d| d.offset(i, now));
                    let vrect = rect.translate(egui::vec2(0.0, off));
                    {
                        let hov_row = drag_j.is_none() && row_hovered(ui, rect, &resp);
                        if drag_j.is_none() {
                            if sel_row {
                                ui.painter().rect_filled(vrect, 4.0, egui::Color32::from_white_alpha(20)); // #upn li.sel
                            } else {
                                row_bg(ui, vrect, &resp, playing);
                                if playing {
                                    if let Some(ht) = self.q_hl {
                                        let e = (now - ht) as f32;
                                        let a = if e < 1.32 { 1.0 } else { (1.0 - (e - 1.32) / 0.88).max(0.0) };
                                        ui.painter().rect_filled(vrect, 4.0, egui::Color32::from_rgba_unmultiplied(29, 185, 84, (0.28 * 255.0 * a) as u8));
                                    }
                                }
                            }
                            if kb_q == Some(slot) {
                                kb_ring(ui, vrect);
                            }
                        }
                        let art = art_of(&self.art, &s, false);
                        row_draw(ui, vrect, tx, txt, &shown_title(&s, q_file), &artist_of(&s), playing, false, art.as_ref());
                        if sel_mode {
                            q_check(ui, vrect, sel_row);
                        }
                        if hov_row {
                            hov_q = Some(s.clone());
                            row_play_overlay(ui, vrect, tx, playing && audio_on);
                        }
                        if playing {
                            row_eq(ui, vrect, &self.eq);
                        }
                        // grip (HTML: left 2, 20 wide, opacity 0 -> 1 on hover, .12 s)
                        let grip = egui::Rect::from_min_size(rect.min, egui::vec2(22.0, row_h));
                        if !filtering && !sel_mode {
                            let gr = ui.interact(grip, ui.make_persistent_id(("qgrip", i)), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                            let ga = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("qgrip_a", i)), hov_row || (drag_j.is_none() && gr.hovered()), 0.12);
                            if ga > 0.0 {
                                icons::paint(ui.painter(), egui::pos2(vrect.left() + 12.0, vrect.center().y), 16.0, "grip", MUTED.gamma_multiply(ga));
                            }
                            if gr.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                                if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                                    q_press = Some((i, p.y));
                                }
                            }
                        }
                        // "..." (HTML .mb: 32 circle, right 6, top 16, fades in on hover .12 s, hover bg #2a2a2a)
                        let mc = egui::pos2(vrect.right() - 22.0, vrect.center().y);
                        let mr = egui::Rect::from_center_size(mc, egui::vec2(32.0, 32.0));
                        let mresp = ui.interact(mr, ui.make_persistent_id(("qmore", i)), egui::Sense::click());
                        let ma = ui.ctx().animate_bool_with_time(ui.make_persistent_id(("qmore_a", i)), drag_j.is_none() && (hov_row || mresp.hovered()), 0.12);
                        if ma > 0.0 {
                            if mresp.hovered() {
                                ui.painter().circle_filled(mc, 16.0, egui::Color32::from_rgb(42, 42, 42).gamma_multiply(ma));
                            }
                            icons::paint(ui.painter(), mc, 20.0, "more", (if mresp.hovered() { egui::Color32::WHITE } else { MUTED }).gamma_multiply(ma));
                        }
                        // HTML upn.onclick: cover of the current song = play / pause; clicking any other song plays it
                        let cov = on_cover(ui, vrect, tx);
                        if sel_mode {
                            if resp.clicked() && !mresp.hovered() {
                                q_toggle = Some((i, ui.input(|inp| inp.modifiers.shift)));
                            }
                        } else if resp.clicked() && cov && playing && !mresp.hovered() {
                            q_cover_tog = true;
                        } else if (resp.double_clicked() || (resp.clicked() && cov)) && !mresp.hovered() && !(cov && playing) {
                            q_play = Some(i);
                        }
                        let mut menu = |ui: &mut egui::Ui| {
                            menu_style(ui, 210.0);
                            if self.q_sel_mode && self.q_sel.contains(&s.path) {
                                // a ticked row: the menu is for all ticked songs (HTML qselm)
                                let k = self.q_sel.len();
                                mhead(ui, &format!("{} song{} selected", thousands(k), if k == 1 { "" } else { "s" }));
                                if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                    q_multi = Some(0);
                                    ui.close();
                                }
                                if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                    let l: Vec<Arc<Song>> = self.queue.iter().filter(|x| self.q_sel.contains(&x.path)).cloned().collect();
                                    pl_q.push((l, menu_at(ui), true));
                                    ui.close();
                                }
                                msep(ui);
                                if mitem(ui, Some(ph::MINUS), "Remove from queue", false).clicked() {
                                    q_multi = Some(1);
                                    ui.close();
                                }
                                return;
                            }
                            if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                                q_next = Some(i);
                                ui.close();
                            }
                            if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                                q_locs.push((2, s.path.clone()));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                                pl_q.push((vec![s.clone()], menu_at(ui), false));
                                ui.close();
                            }
                            let pk = format!("t:{}", s.path);
                            if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                q_tog.push((0, pk));
                                ui.close();
                            }
                            let is_fav = self.favs.contains(&s.path);
                            if mitem(ui, Some(if is_fav { ph::HEART_FILL } else { ph::HEART }), if is_fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
                                q_tog.push((1, s.path.clone()));
                                ui.close();
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
                                q_locs.push((3, s.path.clone()));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::QUEUE), "Show in Directory tab", false).clicked() {
                                q_locs.push((1, s.path.clone()));
                                ui.close();
                            }
                            if !filtering && (i > 0 || i + 1 < qn) {
                                msep(ui);
                            }
                            if !filtering && i > 0 && mitem(ui, Some(ph::CARET_UP), "Move up", false).clicked() {
                                q_move = Some((i, i - 1));
                                ui.close();
                            }
                            if !filtering && i + 1 < qn && mitem(ui, Some(ph::CARET_DOWN), "Move down", false).clicked() {
                                q_move = Some((i, i + 1));
                                ui.close();
                            }
                            if !self.q_sel_mode && mitem(ui, Some(ph::CHECK), "Select", false).clicked() {
                                q_selhere = Some(i);
                                ui.close();
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::MINUS), "Remove from queue", false).clicked() {
                                q_remove = Some(i);
                                ui.close();
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::LRCDL), "Find lyrics online\u{2026}", false).clicked() {
                                q_ly.push(s.clone());
                                ui.close();
                            }
                            if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
                                q_det = Some(s.path.clone());
                                ui.close();
                            }
                        };
                        if !rc_block {
                            resp.context_menu(|ui| menu(ui));
                        }
                        egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                    }
                }
                // the dragged row on top: #2c2c2c, radius 6, shadow 0 8px 24px rgba(0,0,0,.55), scale 1.02
                if let Some(j) = drag_j {
                    let s = self.queue[j].clone();
                    let (off, scale) = self.q_drag.as_mut().map_or((0.0, 1.0), |d| (d.offset(j, now), d.scale(now)));
                    let r = row_rect(j).translate(egui::vec2(0.0, off));
                    let tf = egui::emath::TSTransform::new(r.center().to_vec2() * (1.0 - scale), scale);
                    let playing = self.cur == Some(j);
                    ui.with_visual_transform(tf, |ui| {
                        let pt = ui.painter();
                        pt.add(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: egui::Color32::from_black_alpha(140) }.as_shape(r, 6.0));
                        pt.rect_filled(r, 6.0, egui::Color32::from_rgb(44, 44, 44));
                        let art = art_of(&self.art, &s, false);
                        row_draw(ui, r, 24.0, 84.0, &shown_title(&s, q_file), &artist_of(&s), playing, false, art.as_ref());
                        if playing {
                            row_eq(ui, r, &self.eq);
                        }
                        icons::paint(ui.painter(), egui::pos2(r.left() + 12.0, r.center().y), 16.0, "grip", MUTED);
                    });
                }
                });
            });
            if let Some((i, p)) = rc_press {
                if self.q_rc.is_none() && self.q_drag.is_none() && !rc_block {
                    self.q_rc = Some(QRc { j0: i, x0: p.x, y0: p.y, go: false, j1: None, base: std::collections::HashSet::new(), mode: true });
                    rp(ui.ctx());
                }
            }
            if let Some((i, y)) = q_press {
                if self.q_drag.is_none() {
                    self.q_drag = Some(QueueDrag::new(i, qn, row_h, y));
                    rp(ui.ctx());
                }
            }
            if self.q_drag.as_ref().is_some_and(|d| d.go) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            self.q_view = q_out.inner_rect;
            self.q_off = q_out.state.offset().y;
            self.q_view_h = q_out.inner_rect.height();
            self.q_sc.post(ui.layer_id(), q_out.inner_rect, q_out.content_size.y, self.q_off);
            self.q_sc.glow(ui.painter(), q_out.inner_rect, ac);
            if let Some(y) = hsb(ui, "queue", q_out.inner_rect, q_out.content_size.y, q_out.state.offset().y, 4.0) {
                self.q_req = Some(y);
            }
            if filtering && rows == 0 {
                ui.weak("No songs match your search.");
            }
            if qn == 0 {
                ui.weak("The queue is empty. Double-click a song in the library, or right-click > Add to queue.");
            }
            for (k, v) in q_tog {
                if k == 0 {
                    self.toggle_pin(&v);
                } else {
                    self.toggle_fav(&v);
                }
            }
            for l in q_ly {
                self.ly_menu_songs(&ctx, vec![l]);
            }
            if let Some(p) = q_det {
                self.details_open(&p);
            }
            for (k, p) in q_locs {
                if k == 2 {
                    if let Some(s) = self.queue.iter().find(|s| s.path == p).cloned() {
                        self.queue_add_many(vec![s]);
                    }
                } else {
                    self.loc_action(&ctx, k, &p);
                }
            }
            if let Some((j, range)) = q_toggle {
                self.q_toggle(j, range);
            }
            if let Some(i) = q_selhere {
                self.q_sel_mode = true;
                if let Some(sk) = self.queue.get(i) {
                    self.q_sel.insert(sk.path.clone());
                }
                self.q_sel_last = Some(i);
            }
            if let Some(s) = hov_q {
                self.hov_cand = Some(HovTarget::Song(s));
            } else if self.hov_cand.is_none() {
                if let Some(s) = kb_q.and_then(|r| self.q_song_at(r)).and_then(|i| self.queue.get(i).cloned()) {
                    self.hov_cand = Some(HovTarget::Song(s));
                }
            }
            match q_multi {
                Some(0) => {
                    let list: Vec<Arc<Song>> = self.queue.iter().filter(|s| self.q_sel.contains(&s.path)).cloned().collect();
                    self.queue_play_next_many(list);
                }
                Some(1) => rm_set = Some(self.q_sel.clone()),
                _ => {}
            }
            if let Some(set) = rm_set.take() {
                self.queue_remove_set(&set);
            }
            for (l, at, qs) in pl_q {
                self.pl_open(l, at, qs);
            }
            if let Some((f, t)) = q_move {
                self.queue_move(f, t);
            }
            if let Some(i) = q_next {
                if let Some(s) = self.queue.get(i).cloned() {
                    self.queue_play_next(s);
                }
            }
            if let Some(i) = q_remove {
                self.queue_remove(i);
            } else if let Some(i) = q_play {
                self.play_index(i);
            }
            if q_cover_tog {
                self.toggle_play();
            }
            if clear {
                self.queue_clear();
            }
            });
            if !phone {
                self.ly_pact(ui, q_area);
            }
        });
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
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if np_alpha < 1.0 && !phone {
                ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK); // the page behind the fading player
                ui.multiply_opacity(np_alpha);
            }
            theme::grad(ui.painter(), ui.max_rect(), np_a, np_b, &th);
            self.np_rect = ui.max_rect();
            if ui.max_rect().width() < 152.0 {
                self.viz_rect = egui::Rect::NOTHING;
                return;
            }
            // phone portrait (HTML 552-565): padding 0 16 6, full-width square cover without rounding or shadow
            let portrait = phone && ctx.content_rect().height() > total_w;
            let np_margin = if portrait { egui::Margin { left: 16, right: 16, top: 0, bottom: 6 } } else { egui::Margin::same(16) };
            contained(ui, np_margin, |ui| {
            let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
            // HTML: column centred, gap 14: cover (--aw = min(560, max(300, 50vh))), title block 51 (title 29 + 2 + sub 20), visualiser clamp(56, 12vh, 96)
            let vh = ctx.content_rect().height();
            let aw = 560.0f32.min(300.0f32.max(vh * 0.5));
            let cvh = if portrait { (vh * 0.11).clamp(52.0, 96.0) } else { (vh * 0.12).clamp(56.0, 96.0) }; // kept free for the visualiser, so the cover sits where the HTML has it
            // a long title wraps like the HTML (#title overflow-wrap:anywhere) and the block under it grows by the extra lines
            let (avail_w, avail_h) = (ui.available_width(), ui.available_height());
            // portrait: full-width cover, but never taller than what leaves room for the (wrapped) title and the whole visualiser above the bar
            let side_for = |extra: f32| if portrait { total_w.min(avail_h - (14.0 + 51.0 + extra + 14.0 + cvh)).max(120.0) } else { aw.min(avail_w).min(avail_h - (14.0 + 51.0 + extra + 14.0 + cvh)).max(120.0) };
            let sub_font = egui::FontId::proportional(16.0);
            // title + artist / album pieces at width `w` (title wraps at w - 38), laid out once per frame at the final width
            let packs = |w: f32| (cur_song.as_ref().map(|s| np_title(ui.painter(), &crate::trans::shown(&s.title), w - 38.0)), cur_song.as_ref().map(|s| tag_flow(ui.painter(), s, &sub_font, w)));
            let extra_of = |t: &(Option<(std::sync::Arc<egui::Galley>, f32, f32)>, Option<(Vec<TagPiece>, f32, f32)>)| t.0.as_ref().map_or(0.0, |x| x.2) + t.1.as_ref().map_or(0.0, |x| x.2);
            let (side0, mw, (tpack, sub)) = if portrait {
                let pk = packs(avail_w);
                (side_for(extra_of(&pk)), avail_w, pk) // title block and visualiser width
            } else {
                let w0 = side_for(0.0);
                let side0 = side_for(extra_of(&packs(w0)));
                (side0, side0, packs(side0))
            };
            let textra = tpack.as_ref().map_or(0.0, |t| t.2);
            let sextra = sub.as_ref().map_or(0.0, |t| t.2);
            let rest_h = 14.0 + 51.0 + textra + sextra + 14.0 + cvh;
            let side = side0;
            let group_h = side + rest_h;
            let free = (ui.available_height() - group_h).max(0.0); // portrait: split above the cover and above the visualiser
            let rad = if portrait { 0.0 } else { 8.0 };
            ui.vertical_centered(|ui| {
                ui.add_space(if portrait { 0.0 } else { (free / 2.0).max(0.0) }); // portrait: cover at the very top, the spare height goes above and below the visualiser
                let np_bg = ui.interact(self.np_rect, ui.make_persistent_id("np_bg"), egui::Sense::click()); // right-click anywhere on the pane (children on top take their own clicks)
                let (rect, resp) = if portrait {
                    let (r0, _) = ui.allocate_exact_size(egui::vec2(mw, side), egui::Sense::hover());
                    let rr = egui::Rect::from_min_size(egui::pos2(ctx.content_rect().center().x - side / 2.0, r0.top()), egui::vec2(side, side));
                    (rr, ui.interact(rr, ui.make_persistent_id("np_cover"), egui::Sense::click()))
                } else {
                    ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click())
                };
                if let Some(on) = self.fav_req.take() {
                    // favBurst: the big heart is centred on the album art, size clamp(110, art * .5, 240)
                    self.fav_fx = Some(crate::fx::FavFx { start: ui.input(|i| i.time), on, center: rect.center(), size: (rect.width() * 0.5).round().clamp(110.0, 240.0) });
                    rp(&ctx);
                }
                // HTML #art: scale .92 + black .25 while paused (.45 s), .96 while pressed (.12 s), icon pop (#artfx) on every play / pause
                let now_t0 = ui.input(|i| i.time);
                let art_playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
                let art_ended = cur_song.as_ref().zip(self.engine.as_ref()).is_some_and(|(s, e)| s.dur > 0.0 && e.position() >= s.dur as f64 - 0.4);
                let (asc, adim, abusy) = self.art_fx.update(art_playing, resp.is_pointer_button_down_on(), art_ended, now_t0);
                let asc = if portrait { 1.0 } else { asc }; // phone portrait: no transform (HTML 559)
                if abusy {
                    rp(&ctx);
                }
                let arect = egui::Rect::from_center_size(rect.center(), rect.size() * asc);
                let arad = rad * asc;
                if !portrait {
                    ui.painter().add(egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) }.as_shape(arect, arad));
                }
                ui.painter().rect_filled(arect, arad, egui::Color32::from_rgb(40, 40, 40));
                // the big picture loads in the background; the small one (already loaded for the lists) shows meanwhile
                // Cover quality: Auto loads the 1200 px picture once the cover on screen is bigger than the 640 px one (after 0.5 s, so a
                // window drag does not decode on every frame); a 1200 px picture that is already there is kept when the window gets smaller.
                let on_px = rect.width().max(rect.height()) * ctx.pixels_per_point();
                let want_hi = match self.cover_q {
                    1 => false,
                    2 => true,
                    _ => on_px > crate::art::FULL as f32,
                };
                let ask_hi = if want_hi {
                    let t0 = *self.art_hi_t.get_or_insert(now_t0);
                    if self.cover_q == 2 || now_t0 - t0 >= 0.5 {
                        true
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(520));
                        false
                    }
                } else {
                    self.art_hi_t = None;
                    false
                };
                let tex = match cur_song.as_ref() {
                    Some(s) => {
                        let hi = if ask_hi || self.cover_q != 1 { art_hi_of(&self.art, s, ask_hi) } else { None };
                        hi.or_else(|| art_of(&self.art, s, true)).or_else(|| art_of(&self.art, s, false))
                    }
                    None => None,
                };
                match tex {
                    Some(t) => egui::Image::new((t.id(), arect.size())).corner_radius(arad).paint_at(ui, arect),
                    None => {
                        ui.painter().text(arect.center(), egui::Align2::CENTER_CENTER, "No cover", egui::FontId::proportional(16.0), MUTED);
                    }
                }
                if adim > 0.0 {
                    ui.painter().rect_filled(arect, arad, egui::Color32::from_black_alpha((adim * 255.0).round() as u8));
                }
                self.art_fx.draw_flash(&ctx, ui.painter(), rect.center(), now_t0);
                if self.kb.as_ref().is_some_and(|k| k.0 == KB_NP) {
                    ui.painter().rect_stroke(arect.expand(3.0), arad + 3.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
                }
                let cover_resp = resp.clone();
                if resp.tip("Play / pause").clicked() {
                    self.toggle_play();
                }
                ui.add_space(14.0);
                // title and artist line start at the left edge of the cover
                let (tr, _) = ui.allocate_exact_size(egui::vec2(mw, 51.0 + textra + sextra), egui::Sense::hover());
                let p = ui.painter().with_clip_rect(tr);
                let pt = ui.painter().with_clip_rect(egui::Rect::from_min_max(tr.min, egui::pos2(tr.right() - 38.0, tr.bottom())));
                let mut meta_resp: Option<egui::Response> = None;
                match &cur_song {
                    Some(s) => {
                        if let Some((g, pitch, _)) = &tpack {
                            pt.galley(egui::pos2(tr.left(), tr.top() + 14.5 - pitch / 2.0), g.clone(), egui::Color32::WHITE);
                        }
                        // heart (HTML #favt 30x30 at the right edge of the cover column): accent when on; svg 19 px, scale animation like favBurst
                        let is_fav = self.favs.contains(&s.path);
                        let hc = egui::pos2(tr.right() - 15.0, tr.top() + 14.5);
                        let hr = egui::Rect::from_center_size(hc, egui::vec2(30.0, 30.0));
                        let tip = if is_fav { "Remove from favourites" } else { "Add to favourites" };
                        let now_t = ui.input(|i| i.time);
                        let hresp = ui.interact(hr, ui.make_persistent_id("favt"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip);
                        if hresp.hovered() {
                            ui.painter().circle_filled(hc, 15.0, egui::Color32::from_white_alpha(22));
                        }
                        let ink = if is_fav { ac } else if hresp.hovered() { egui::Color32::WHITE } else { MUTED };
                        let sc = crate::fx::btn_scale(&self.fav_fx, now_t);
                        if sc != 1.0 {
                            rp(&ctx);
                        }
                        if let Some(kind) = (if is_fav { ph::HEART_FILL } else { ph::HEART }).strip_prefix("svg:") {
                            paint_svg(ui.painter(), hc, 19.0 * sc, kind, ink);
                        }
                        let mut toggle = hresp.clicked();
                        // double-click near the song name toggles the favourite (HTML #meta dblclick)
                        let dbl = ui.interact(egui::Rect::from_min_max(tr.min, egui::pos2(tr.right() - 34.0, tr.bottom())), ui.make_persistent_id("meta_dbl"), egui::Sense::click());
                        if dbl.double_clicked() {
                            toggle = true;
                        }
                        meta_resp = Some(dbl.clone());
                        if toggle {
                            let path = s.path.clone();
                            self.toggle_fav(&path);
                        }
                        // artist / album links (HTML #sub): created after the double-click area so they get the click
                        if let Some((pieces, pitch, _)) = &sub {
                            if let Some((t, n)) = tag_flow_draw(ui, "np_tag", pieces, *pitch, egui::pos2(tr.left(), tr.top() + 41.0 + textra), &sub_font, MUTED, tr) {
                                self.open_tag(t, &n, now);
                            }
                        }
                    }
                    None => {
                        p.text(egui::pos2(tr.left(), tr.top() + 14.0), egui::Align2::LEFT_CENTER, "Nothing playing", bold(20.0), MUTED);
                    }
                }
                // #cv visualiser canvas (clamp(56, 12vh, 96)): flat accent line at its middle until the oscilloscope is ported
                ui.add_space(14.0 + if portrait { free / 2.0 } else { 0.0 });
                let (cr, _) = ui.allocate_exact_size(egui::vec2(mw, cvh), egui::Sense::hover());
                self.viz_rect = cr;
                let playing_now = self.engine.as_ref().is_some_and(|e| e.is_playing());
                let mut wbuf = [0.0f32; crate::viz::WAVE_LEN];
                if let (true, Some(e)) = (playing_now, &self.engine) {
                    e.wave(&mut wbuf);
                }
                let now_ms = ui.input(|i| i.time) * 1000.0; // frame time: Viz steps its state only every >= 20 ms like the HTML
                let active = self.viz.draw(ui, cr, playing_now, if playing_now { Some(&wbuf[..]) } else { None }, now_ms, ac);
                if playing_now || active {
                    rp(&ctx);
                }
                // right-click on the pane: menu of the playing song (HTML #np contextmenu)
                if let Some(s) = cur_song.as_ref() {
                    let pinned = self.pins.contains(&format!("t:{}", s.path));
                    let fav = self.favs.contains(&s.path);
                    let has_art = art_of(&self.art, s, false).is_some();
                    let mut act: Option<u8> = None;
                    np_bg.context_menu(|ui| act = cur_menu(ui, pinned, fav, has_art));
                    cover_resp.context_menu(|ui| act = cur_menu(ui, pinned, fav, has_art));
                    if let Some(m) = &meta_resp {
                        m.context_menu(|ui| act = cur_menu(ui, pinned, fav, has_art));
                    }
                    if act.is_some() {
                        let path = s.path.clone();
                        self.cur_menu_act(&ctx, act, &path);
                    }
                }
            });
            });
        });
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
