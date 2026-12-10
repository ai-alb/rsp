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

const ACCENT: egui::Color32 = theme::GREEN;
const MUTED: egui::Color32 = theme::MUTED;

/// Opens an image file. HTML: "Open album art in new tab". Windows: the shell's default image app can be broken (error "Package was not
/// found" when the Photos app is gone), so the cover goes to Edge if it is there, else into a small web page (`rsmus_cover.html`,
/// dark background, picture fitted to the window) opened by the default browser = the HTML's new tab. Paint only when no default
/// browser is set.
fn open_image(f: &Path, viewer: &str) {
    // the viewer the user chose (setting `viewer_path`, e.g. JPEGView.exe) comes first
    if !viewer.is_empty() && Path::new(viewer).is_file() && std::process::Command::new(viewer).arg(f).spawn().is_ok() {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
        for base in [pf86, pf] {
            let edge = Path::new(&base).join("Microsoft").join("Edge").join("Application").join("msedge.exe");
            if edge.exists() && std::process::Command::new(&edge).arg(f).spawn().is_ok() {
                return;
            }
        }
        let has_browser = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice", "/v", "ProgId"])
            .creation_flags(NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if has_browser {
            if let (Some(dir), Some(name)) = (f.parent(), f.file_name().and_then(|n| n.to_str())) {
                let page = format!(
                    "<!doctype html><meta charset=utf-8><title>Album art</title><body style=\"margin:0;background:#121212;height:100vh;display:flex;align-items:center;justify-content:center\"><img src=\"{name}\" style=\"max-width:100vw;max-height:100vh;object-fit:contain\">"
                );
                let hf = dir.join("rsmus_cover.html");
                if std::fs::write(&hf, page).is_ok() {
                    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", hf.display())).spawn();
                    return;
                }
            }
        }
        if std::process::Command::new("mspaint.exe").arg(f).spawn().is_ok() {
            return;
        }
        let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", f.display())).spawn();
    }
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(f).spawn();
}

/// Tooltip with a small soft shadow (the menu shadow 0 16px 32px is meant for big panels and drew a dark band under a one-line tooltip).
trait TipExt {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self;
}
impl TipExt for egui::Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self {
        let text = text.into();
        // next to the pointer (right of it, not under the widget: under the play button it covered the song title), 16 px away from the cursor arrow
        let mut t = egui::Tooltip::for_enabled(&self).at_pointer().gap(16.0);
        let fr = egui::Frame::popup(&self.ctx.global_style()).shadow(egui::Shadow { offset: [0, 2], blur: 6, spread: 0, color: egui::Color32::from_black_alpha(90) });
        t.popup = t.popup.align(egui::RectAlign::RIGHT_START).frame(fr);
        // hides as soon as the pointer moves after it appeared (it stays hidden until the pointer leaves the widget)
        let id = self.id.with("tip_st");
        let mut st: (Option<egui::Pos2>, bool) = self.ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        if !self.hovered() {
            st = (None, false);
        } else if !st.1 && t.popup.is_open() {
            let pp = self.ctx.input(|i| i.pointer.latest_pos());
            match (st.0, pp) {
                (None, p) => st.0 = p,
                (Some(a), Some(p)) if a.distance(p) > 1.0 => st.1 = true,
                _ => {}
            }
        }
        self.ctx.data_mut(|d| d.insert_temp(id, st));
        if st.1 {
            return self;
        }
        t.show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(egui::Label::new(text));
        });
        self
    }
}

fn setup_style(ctx: &egui::Context) {
    use egui::{Color32, CornerRadius, Stroke};
    let rgb = Color32::from_rgb;
    let mut v = egui::Visuals::dark();
    let none = Color32::TRANSPARENT;
    v.panel_fill = rgb(18, 18, 18);
    v.window_fill = rgb(40, 40, 40); // menus and dialogs: #282828
    v.window_stroke = Stroke::NONE;
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(6);
    let shadow = egui::Shadow { offset: [0, 16], blur: 32, spread: 0, color: Color32::from_black_alpha(128) };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.extreme_bg_color = rgb(42, 42, 42); // text boxes: #2a2a2a
    v.faint_bg_color = rgb(24, 24, 24);
    v.override_text_color = Some(Color32::WHITE);
    v.weak_text_color = Some(MUTED);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    for (w, weak, fill) in [
        (&mut v.widgets.inactive, none, rgb(42, 42, 42)),
        (&mut v.widgets.hovered, rgb(62, 62, 62), rgb(62, 62, 62)),
        (&mut v.widgets.active, rgb(74, 74, 74), rgb(74, 74, 74)),
        (&mut v.widgets.open, rgb(62, 62, 62), rgb(62, 62, 62)),
    ] {
        w.weak_bg_fill = weak;
        w.bg_fill = fill;
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = CornerRadius::same(4);
        w.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|st| {
        use egui::{FontFamily, FontId, TextStyle};
        st.text_styles.insert(TextStyle::Body, FontId::new(14.4, FontFamily::Proportional));
        st.text_styles.insert(TextStyle::Button, FontId::new(14.4, FontFamily::Proportional));
        st.text_styles.insert(TextStyle::Small, FontId::new(11.5, FontFamily::Proportional));
        st.text_styles.insert(TextStyle::Heading, FontId::new(20.0, FontFamily::Name("bold".into())));
        st.spacing.button_padding = egui::vec2(12.0, 9.0);
        st.spacing.menu_margin = egui::Margin::same(4);
        st.spacing.interact_size.y = 20.0;
        st.spacing.scroll.bar_width = 6.0;
        st.spacing.scroll.floating = true;
    });
}

/// Windows system fonts: Segoe UI (the HTML's system-ui font) with its semibold / bold, and CJK fallbacks so Chinese / Japanese / Korean titles are not drawn as boxes.
fn setup_fonts(ctx: &egui::Context) {
    let mut fd = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).unwrap_or_else(|_| "C:\\Windows\\Fonts".into());
    // every file is read on its own thread (cold start: the CJK files are 5-20 MB each, read one after another they added up); the result
    // is the same as reading them in turn
    const WEIGHTS: [(&str, &str); 3] = [("segoe", "segoeui.ttf"), ("segoe-semibold", "seguisb.ttf"), ("segoe-bold", "segoeuib.ttf")];
    const FALLBACKS: [&str; 6] = ["msyh.ttc", "YuGothR.ttc", "malgun.ttf", "msjh.ttc", "simsun.ttc", "seguisym.ttf"];
    let (w_bytes, f_bytes, face_bytes): (Vec<Option<Vec<u8>>>, Vec<Option<Vec<u8>>>, Vec<Option<Vec<u8>>>) = std::thread::scope(|sc| {
        let dir = &dir;
        let w: Vec<_> = WEIGHTS.iter().map(|(_, file)| sc.spawn(move || std::fs::read(dir.join(file)).ok())).collect();
        let f: Vec<_> = FALLBACKS.iter().map(|name| sc.spawn(move || std::fs::read(dir.join(name)).ok())).collect();
        let fc: Vec<_> = crate::lyrics::FACES.iter().map(|(_, files)| sc.spawn(move || files.iter().find_map(|f| std::fs::read(dir.join(f)).ok()))).collect();
        let join = |v: Vec<std::thread::ScopedJoinHandle<Option<Vec<u8>>>>| -> Vec<Option<Vec<u8>>> { v.into_iter().map(|h| h.join().ok().flatten()).collect() };
        (join(w), join(f), join(fc))
    });
    let mut weights: Vec<(&str, &str)> = vec![];
    for ((key, file), bytes) in WEIGHTS.into_iter().zip(w_bytes) {
        if let Some(bytes) = bytes {
            fd.font_data.insert(key.to_string(), Arc::new(egui::FontData::from_owned(bytes)));
            weights.push((key, file));
        }
    }
    let has = |k: &str| weights.iter().any(|(x, _)| *x == k);
    if has("segoe") {
        if let Some(v) = fd.families.get_mut(&egui::FontFamily::Proportional) {
            v.insert(0, "segoe".to_string());
        }
    }
    let mut fallbacks: Vec<String> = vec![];
    for (i, bytes) in f_bytes.into_iter().enumerate() {
        if let Some(bytes) = bytes {
            let key = format!("sys{i}");
            fd.font_data.insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(v) = fd.families.get_mut(&fam) {
                    v.push(key.clone());
                }
            }
            fallbacks.push(key);
        }
    }
    // weights: same fallbacks as the normal family, own face first
    let base: Vec<String> = fd.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for (fam, face) in [("semibold", "segoe-semibold"), ("bold", "segoe-bold")] {
        let mut v: Vec<String> = vec![];
        if has(face) {
            v.push(face.to_string());
        }
        v.extend(base.iter().cloned());
        fd.families.insert(egui::FontFamily::Name(fam.into()), v);
    }
    // the faces of the lyrics "Aa" panel (the first file that exists; else the normal font)
    for ((fam, _), bytes) in crate::lyrics::FACES.into_iter().zip(face_bytes) {
        let mut v: Vec<String> = vec![];
        if let Some(bytes) = bytes {
            fd.font_data.insert(fam.to_string(), Arc::new(egui::FontData::from_owned(bytes)));
            v.push(fam.to_string());
        }
        v.extend(base.iter().cloned());
        fd.families.insert(egui::FontFamily::Name(fam.into()), v);
    }
    ctx.set_fonts(fd);
}

fn bold(sz: f32) -> egui::FontId {
    egui::FontId::new(sz, egui::FontFamily::Name("bold".into()))
}

static PRE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Reads the next song once, 1.5 s after the current one started and only if no newer request came: the system file cache keeps it,
/// so the real read at the song change takes a few milliseconds (a cold read from the music drive took 80-390 ms, once 2.6 s).
fn prefetch_file(path: String) {
    use std::sync::atomic::Ordering::SeqCst;
    let g = PRE_GEN.fetch_add(1, SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        if PRE_GEN.load(SeqCst) != g {
            return;
        }
        crate::prio::set(crate::prio::Prio::Low);
        if let Ok(mut f) = std::fs::File::open(&path) {
            if f.metadata().map(|m| m.len() <= 300 * 1024 * 1024).unwrap_or(false) {
                let _ = std::io::copy(&mut f, &mut std::io::sink());
            }
        }
    });
}

fn semibold(sz: f32) -> egui::FontId {
    egui::FontId::new(sz, egui::FontFamily::Name("semibold".into()))
}

/// One-line text cut with an ellipsis at `max_w` (CSS `white-space:nowrap; overflow:hidden; text-overflow:ellipsis`).
fn lay_ell(p: &egui::Painter, text: &str, font: &egui::FontId, col: egui::Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font.clone(), col);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    p.layout_job(job)
}

/// Now Playing title like the HTML #title (1.5rem, 800, wraps): laid out at width `w`; returns the galley, the line pitch and the
/// height of the lines after the first.
fn np_title(p: &egui::Painter, title: &str, w: f32) -> (std::sync::Arc<egui::Galley>, f32, f32) {
    let g = p.layout(title.to_string(), bold(24.0), egui::Color32::WHITE, w.max(40.0));
    let n = g.rows.len().max(1) as f32;
    let pitch = g.size().y / n;
    (g, pitch, pitch * (n - 1.0))
}

/// Pane content in a child of fixed size. An egui panel grows to whatever its content allocates, so a row that is a few
/// pixels too wide would widen the pane every frame; here the pane only ever reports its own rect and the content is clipped.
fn contained(ui: &mut egui::Ui, m: egui::Margin, add: impl FnOnce(&mut egui::Ui)) {
    let full = ui.max_rect();
    let inner = egui::Rect::from_min_max(
        full.min + egui::vec2(f32::from(m.left), f32::from(m.top)),
        full.max - egui::vec2(f32::from(m.right), f32::from(m.bottom)),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    child.set_clip_rect(full.intersect(ui.clip_rect()));
    add(&mut child);
    ui.allocate_rect(full, egui::Sense::hover());
}

/// Header rescan button: like `circ`, the icon spins while a scan runs (HTML body.rescanning #rescan svg).
fn circ_spin(ui: &mut egui::Ui, tip: &str, spinning: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(r.center(), 16.0, egui::Color32::from_rgb(31, 31, 31));
    }
    let ink = if hov { egui::Color32::WHITE } else { MUTED };
    if spinning {
        icons::paint_rot(ui.painter(), r.center(), 20.0, "rescan", ink, icons::spin_angle(ui.ctx()));
    } else {
        icons::paint(ui.painter(), r.center(), 20.0, "rescan", ink);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip)
}

/// .circ: 32 px round button with a 20 px icon, hover bg #1f1f1f and white icon.
fn circ(ui: &mut egui::Ui, icon: &str, ink: egui::Color32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(r.center(), 16.0, egui::Color32::from_rgb(31, 31, 31));
    }
    paint_glyph(ui.painter(), r.center(), icon, 20.0, false, if hov { egui::Color32::WHITE } else { ink });
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// .circ toggle (HTML aria-pressed): accent icon with a 4 px dot under it while on.
fn circ_toggle(ui: &mut egui::Ui, icon: &str, on: bool, ac: egui::Color32, tip: &str) -> bool {
    let resp = circ(ui, icon, if on { ac } else { MUTED }, tip);
    if on {
        ui.painter().circle_filled(egui::pos2(resp.rect.center().x, resp.rect.center().y + 14.0), 2.0, ac);
    }
    resp.clicked()
}

/// Segoe UI's line box has more room above the capitals than below: words in pills are lifted to look centred.
const PILL_NUDGE: f32 = -1.5;
/// Room the window buttons take at the top right (3 x 32, gaps 2, right margin 8).
const WIN_BTNS_W: f32 = 108.0;
/// Phone bar: widest a control track gets (the 7-track grid is centred when the window is wider).
const PHONE_TRK_MAX: f32 = 84.0;
/// Height of the strip at the top that moves the window (empty places only).
const TITLE_DRAG_H: f32 = 44.0;

/// Minimise / maximise / close, drawn by the app (the window has no system title bar).
fn window_buttons(ctx: &egui::Context) {
    let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let sr = ctx.content_rect();
    let pos = egui::pos2(sr.right() - 8.0 - 100.0, 10.0);
    egui::Area::new(egui::Id::new("win_buttons")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(100.0, 32.0), egui::Sense::hover());
        for (n, tip) in ["Minimise", if maxed { "Restore" } else { "Maximise" }, "Close"].into_iter().enumerate() {
            let b = egui::Rect::from_min_size(egui::pos2(r.left() + n as f32 * 34.0, r.top()), egui::vec2(32.0, 32.0));
            let resp = ui.interact(b, ui.id().with(n), egui::Sense::click());
            let p = ui.painter();
            let hov = resp.hovered();
            let bg = match (hov, n) {
                (true, 2) => egui::Color32::from_rgb(196, 43, 28),
                (true, _) => egui::Color32::from_white_alpha(30),
                _ => egui::Color32::from_black_alpha(89),
            };
            p.circle_filled(b.center(), 16.0, bg);
            let c = b.center();
            let st = egui::Stroke::new(1.2, egui::Color32::WHITE);
            match n {
                0 => {
                    p.line_segment([c + egui::vec2(-5.0, 0.0), c + egui::vec2(5.0, 0.0)], st);
                }
                1 if maxed => {
                    p.rect_stroke(egui::Rect::from_center_size(c + egui::vec2(-1.0, 1.0), egui::vec2(8.0, 8.0)), 1.0, st, egui::StrokeKind::Middle);
                    p.line_segment([c + egui::vec2(-2.0, -5.0), c + egui::vec2(5.0, -5.0)], st);
                    p.line_segment([c + egui::vec2(5.0, -5.0), c + egui::vec2(5.0, 2.0)], st);
                }
                1 => {
                    p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)), 1.0, st, egui::StrokeKind::Middle);
                }
                _ => {
                    p.line_segment([c + egui::vec2(-4.5, -4.5), c + egui::vec2(4.5, 4.5)], st);
                    p.line_segment([c + egui::vec2(-4.5, 4.5), c + egui::vec2(4.5, -4.5)], st);
                }
            }
            if resp.tip(tip).clicked() {
                ctx.send_viewport_cmd(match n {
                    0 => egui::ViewportCommand::Minimized(true),
                    1 => egui::ViewportCommand::Maximized(!maxed),
                    _ => egui::ViewportCommand::Close,
                });
            }
        }
    });
}

/// Resizing by the window edges (without a system frame the app has to start it).
fn window_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    use egui::CursorIcon as C;
    let (pos, pressed, fixed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed(), i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)));
    let Some(p) = pos else { return };
    if fixed {
        return;
    }
    let r = ctx.content_rect();
    const E: f32 = 4.0;
    const K: f32 = 12.0; // corner reach
    let (l, rt, t, b) = (p.x <= r.left() + E, p.x >= r.right() - E, p.y <= r.top() + E, p.y >= r.bottom() - E);
    if !(l || rt || t || b) {
        return;
    }
    let (nl, nr, nt, nb) = (p.x <= r.left() + K, p.x >= r.right() - K, p.y <= r.top() + K, p.y >= r.bottom() - K);
    let (dir, cur) = if nt && nl {
        (D::NorthWest, C::ResizeNorthWest)
    } else if nt && nr {
        (D::NorthEast, C::ResizeNorthEast)
    } else if nb && nl {
        (D::SouthWest, C::ResizeSouthWest)
    } else if nb && nr {
        (D::SouthEast, C::ResizeSouthEast)
    } else if l {
        (D::West, C::ResizeWest)
    } else if rt {
        (D::East, C::ResizeEast)
    } else if t {
        (D::North, C::ResizeNorth)
    } else {
        (D::South, C::ResizeSouth)
    };
    ctx.set_cursor_icon(cur);
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// Row title in the current name mode (HTML rowTitle / qTitle).
fn shown_title(s: &Song, file: bool) -> String {
    if file {
        file_stem(&s.path)
    } else {
        crate::trans::shown(&s.title).into_owned()
    }
}

/// Paints the hover / playing background of a list row.
fn row_bg(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, playing: bool) {
    let _ = playing;
    if row_hovered(ui, rect, resp) {
        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgb(31, 31, 31));
    }
}

/// True while the pointer is over a list row, also while it is over the row's own "..." button (which sits on top of the row and takes the hover
/// from the row response). Never during a drag (queue reorder, scrollbar).
/// HTML `edgeScroll` (.sb): custom scroll bar. Strip 12 px (top/bottom 4 px inset), thumb 6 px green (9 px, --g2 on hover/drag, .12 s),
/// shown (.15 s fade) while scrolling or the pointer moves over the pane, hidden after 0.6 s; track click centres the thumb, thumb drags.
/// Returns the scroll offset the user asked for (apply it next frame with `vertical_scroll_offset`).
/// Splitter handle like the HTML `.split`: returns (pointer x while dragging, drag ended, double-clicked).
fn split_handle(ui: &mut egui::Ui, id: &'static str, rect: egui::Rect) -> (Option<f32>, bool, bool) {
    let r = ui.interact(rect, egui::Id::new(id), egui::Sense::click_and_drag());
    let on = r.hovered() || r.dragged();
    if on {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let t = ui.ctx().animate_bool_with_time(egui::Id::new((id, "glow")), on, 0.15);
    if t > 0.0 {
        let line = egui::Rect::from_min_max(egui::pos2(rect.center().x - 1.0, rect.top() + 8.0), egui::pos2(rect.center().x + 1.0, rect.bottom() - 8.0));
        ui.painter().rect_filled(line, 1.0, ACCENT.gamma_multiply(t));
    }
    let x = if r.dragged() { r.interact_pointer_pos().map(|p| p.x) } else { None };
    (x, r.drag_stopped(), r.double_clicked())
}

fn hsb(ui: &mut egui::Ui, key: &str, area: egui::Rect, content_h: f32, off: f32, right_gap: f32) -> Option<f32> {
    #[derive(Clone, Copy, Default)]
    struct St {
        t: f64,
        last: f32,
        drag: Option<(f32, f32)>,
    }
    let ch = area.height();
    if content_h <= ch + 1.0 || ch < 60.0 {
        return None;
    }
    let ctx = ui.ctx().clone();
    let id = ui.make_persistent_id(("hsb", key));
    let mut st: St = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let now = ctx.input(|i| i.time);
    let tr_top = area.top() + 4.0;
    let tr_h = ch - 8.0;
    let th_h = (tr_h * ch / content_h).round().max(36.0).min(tr_h);
    let span = (tr_h - th_h).max(1.0);
    let strip = egui::Rect::from_min_size(egui::pos2(area.right() - right_gap - 12.0, tr_top), egui::vec2(12.0, tr_h));
    let host = egui::Rect::from_min_max(area.min, egui::pos2(area.right() + right_gap, area.bottom()));
    let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO && i.pointer.hover_pos().is_some_and(|p| host.contains(p)));
    if (off - st.last).abs() > 0.5 || moved {
        st.t = now;
    }
    st.last = off;
    let on_strip = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| strip.contains(p)));
    let dragging = st.drag.is_some();
    let show = now - st.t < 0.6 || on_strip || dragging;
    let a = ctx.animate_bool_with_time(id.with("a"), show, 0.15);
    let mut want = None;
    if show {
        let r = ui.interact(strip, id.with("i"), egui::Sense::click_and_drag());
        let scroll_max = content_h - ch;
        if r.drag_started() || r.clicked() {
            if let Some(p) = r.interact_pointer_pos() {
                let th_top = tr_top + (span * (off / scroll_max).clamp(0.0, 1.0)).round();
                let mut s0 = off;
                if p.y < th_top || p.y > th_top + th_h {
                    s0 = ((p.y - tr_top - th_h / 2.0).clamp(0.0, span)) / span * scroll_max;
                    want = Some(s0);
                }
                if r.drag_started() {
                    st.drag = Some((p.y, s0));
                }
            }
        }
        if let (Some((y0, s0)), Some(p)) = (st.drag, r.interact_pointer_pos()) {
            if r.dragged() {
                let v = (s0 + (p.y - y0) * scroll_max / span).clamp(0.0, scroll_max);
                want = Some(v);
            }
        }
        if r.drag_stopped() || (!r.dragged() && st.drag.is_some() && !ctx.input(|i| i.pointer.any_down())) {
            st.drag = None;
            st.t = now;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    if a > 0.0 {
        let grow = ctx.animate_bool_with_time(id.with("g"), on_strip || dragging, 0.12);
        let w = 6.0 + 3.0 * grow;
        let gap = 3.0 - grow;
        let base = egui::Color32::from_rgb(30, 215, 96);
        let hot = egui::Color32::from_rgb(59, 228, 119);
        let col = base.lerp_to_gamma(hot, grow).gamma_multiply(a);
        let cur = want.unwrap_or(off);
        let th_top = tr_top + (span * (cur / (content_h - ch)).clamp(0.0, 1.0)).round();
        let tr = egui::Rect::from_min_size(egui::pos2(strip.right() - gap - w, th_top), egui::vec2(w, th_h));
        ui.painter().rect_filled(tr, 3.0, col);
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
    if want.is_some() {
        rp(&ctx);
    }
    want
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
    let tw = hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y - 10.0), title, 0, title.len(), terms, egui::FontId::proportional(16.0), tc, mt, clip.width());
    // English translation (menu / G): after the title, small and grey, only when there is room for it
    if !folder {
        if let Some(en) = crate::trans::get(title) {
            let x = rect.left() + text_x + tw + 10.0;
            if x + 24.0 < clip.right() {
                let g = lay_ell(&p, &en, &egui::FontId::proportional(13.5), weak, clip.right() - x);
                p.galley(egui::pos2(x, rect.center().y - 10.0 - g.size().y / 2.0), g, weak);
            }
        }
    }
    hl_text(&p, egui::pos2(rect.left() + text_x, rect.center().y + 10.0), sub, sub_from, sub_hl, terms, egui::FontId::proportional(12.8), weak, ACCENT, clip.width());
}

/// Row of a song (title / artist).
/// Second line of a song row, like the HTML.
/// HTML artistParts / genreParts: names are separated by ";" or " / ".
fn tag_parts(s: &str) -> Vec<&str> {
    s.split(';').flat_map(|x| x.split(" / ")).map(|x| x.trim()).filter(|x| !x.is_empty()).collect()
}

/// HTML setSub: "Artist, Artist \u{b7} Album", every name is a link (hover: white + underline, tooltip) that opens its page.
/// Returns the clicked (tab, name). Call it after the other widgets of the area so the links get the click.
fn tag_line(ui: &egui::Ui, id: &str, song: &Song, pos: egui::Pos2, font: egui::FontId, ink: egui::Color32, clip: egui::Rect, ell: bool) -> Option<(Tab, String)> {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((crate::roman::show(n).into_owned(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((crate::trans::shown(&song.album).into_owned(), Some((Tab::Albums, song.album.clone()))));
    }
    let mut x = pos.x;
    let mut out = None;
    let p = ui.painter().with_clip_rect(clip);
    for (i, (text, link)) in segs.into_iter().enumerate() {
        let g0 = p.layout_no_wrap(text.clone(), font.clone(), ink);
        let (mut w, h) = (g0.size().x, g0.size().y);
        // HTML #ms: nowrap + text-overflow:ellipsis (the player bar); the Now Playing line is only clipped
        let mut cut = false;
        if ell && x + w > clip.right() + 0.5 {
            if clip.right() - x < 6.0 {
                break;
            }
            w = lay_ell(&p, &text, &font, ink, clip.right() - x).size().x;
            cut = true;
        }
        let rect = egui::Rect::from_min_size(egui::pos2(x, pos.y - h / 2.0), egui::vec2(w, h));
        let mut col = ink;
        let mut under = false;
        if let Some((t, name)) = link {
            let hit = rect.intersect(clip);
            if hit.is_positive() {
                let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    col = egui::Color32::WHITE;
                    under = true;
                }
                if r.clicked() {
                    out = Some((t, name.clone()));
                }
                let _ = r.tip(format!("{}: {}", if t == Tab::Artists { "Artist" } else { "Album" }, name));
            }
        }
        let g = if cut { lay_ell(&p, &text, &font, col, clip.right() - x) } else { p.layout_no_wrap(text, font.clone(), col) };
        p.galley(rect.min, g, col);
        if under {
            p.line_segment([egui::pos2(rect.left(), rect.bottom() - 1.0), egui::pos2(rect.right(), rect.bottom() - 1.0)], egui::Stroke::new(1.0, col));
        }
        x += w;
        if cut {
            break;
        }
    }
    out
}

/// One word (or part of one) of the wrapped artist / album line of Now Playing.
struct TagPiece {
    text: String,
    seg: usize,
    x: f32,
    line: usize,
    w: f32,  // advance width (with a trailing space)
    tw: f32, // width without the trailing space (hit area, underline)
    link: Option<(Tab, String)>,
}

/// Now Playing artist / album line, wrapped at width `w` like the title (words; an over-long word breaks anywhere).
/// Returns the pieces, the line pitch and the height of the lines after the first.
fn tag_flow(p: &egui::Painter, song: &Song, font: &egui::FontId, w: f32) -> (Vec<TagPiece>, f32, f32) {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((crate::roman::show(n).into_owned(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((crate::trans::shown(&song.album).into_owned(), Some((Tab::Albums, song.album.clone()))));
    }
    let w = w.max(40.0);
    let pitch = p.layout_no_wrap("Ag".to_string(), font.clone(), egui::Color32::WHITE).size().y;
    let meas = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE).size().x;
    let (mut x, mut line) = (0.0f32, 0usize);
    let mut out: Vec<TagPiece> = vec![];
    for (si, (text, link)) in segs.into_iter().enumerate() {
        for word in text.split_inclusive(' ') {
            let mut word = word.to_string();
            loop {
                if x == 0.0 {
                    word = word.trim_start_matches(' ').to_string();
                }
                if word.is_empty() {
                    break;
                }
                let tw = meas(word.trim_end_matches(' '));
                if x + tw > w + 0.5 && x > 0.0 {
                    x = 0.0;
                    line += 1;
                    continue;
                }
                if tw > w + 0.5 && word.chars().count() > 1 {
                    // longer than a whole line: cut at the last character that fits
                    let chars: Vec<char> = word.chars().collect();
                    let mut k = chars.len() - 1;
                    while k > 1 && meas(&chars[..k].iter().collect::<String>()) > w {
                        k -= 1;
                    }
                    let head: String = chars[..k].iter().collect();
                    let tail: String = chars[k..].iter().collect();
                    let hw = meas(&head);
                    out.push(TagPiece { text: head, seg: si, x, line, w: hw, tw: hw, link: link.clone() });
                    x = 0.0;
                    line += 1;
                    word = tail;
                    continue;
                }
                let aw = meas(&word);
                out.push(TagPiece { text: word, seg: si, x, line, w: aw, tw, link: link.clone() });
                x += aw;
                break;
            }
        }
    }
    (out, pitch, pitch * line as f32)
}

/// Draws the wrapped line: `origin` = left edge and vertical centre of the first line. Returns the clicked (tab, name).
fn tag_flow_draw(ui: &egui::Ui, id: &str, pieces: &[TagPiece], pitch: f32, origin: egui::Pos2, font: &egui::FontId, ink: egui::Color32, clip: egui::Rect) -> Option<(Tab, String)> {
    let p = ui.painter().with_clip_rect(clip);
    let pu = ui.painter().with_clip_rect(clip.expand2(egui::vec2(0.0, 3.0))); // underline of the last line sits on the clip edge
    let rect_of = |t: &TagPiece, wid: f32| egui::Rect::from_min_size(egui::pos2(origin.x + t.x, origin.y - pitch / 2.0 + pitch * t.line as f32), egui::vec2(wid, pitch));
    // underline / hit width: up to the next word when it is on the same line and in the same link (no gaps between words)
    let span = |i: usize| -> f32 {
        let t = &pieces[i];
        match pieces.get(i + 1) {
            Some(n) if n.seg == t.seg && n.line == t.line => (n.x - t.x).max(t.tw),
            _ => t.tw,
        }
    };
    let mut hot: Option<usize> = None;
    let mut out = None;
    for (i, t) in pieces.iter().enumerate() {
        let Some((tab, name)) = &t.link else { continue };
        let hit = rect_of(t, span(i)).intersect(clip);
        if !hit.is_positive() {
            continue;
        }
        let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.hovered() {
            hot = Some(t.seg);
        }
        if r.clicked() {
            out = Some((*tab, name.clone()));
        }
        let _ = r.tip(format!("{}: {}", if *tab == Tab::Artists { "Artist" } else { "Album" }, name));
    }
    for (i, t) in pieces.iter().enumerate() {
        let on = hot == Some(t.seg);
        let col = if on { egui::Color32::WHITE } else { ink };
        let r = rect_of(t, t.w);
        p.galley(r.min, p.layout_no_wrap(t.text.clone(), font.clone(), col), col);
        if on {
            let y = (r.bottom() - 1.5).round() + 0.5;
            pu.line_segment([egui::pos2(r.left(), y), egui::pos2(r.left() + span(i), y)], egui::Stroke::new(1.0, col));
        }
    }
    out
}

fn artist_of(s: &Song) -> String {
    if s.artist.is_empty() {
        "Unknown artist".to_string()
    } else {
        crate::roman::artist(&s.artist).into_owned()
    }
}

/// Cover texture of a song (None while loading or when it has none).
fn art_of(cache: &ArtCache, s: &Song, full: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    cache.get(&s.path, &dir, &s.album, s.piclen, full)
}

/// The 1200 px cover of a song; `ask` false = only the texture that is already there (never starts a load).
fn art_hi_of(cache: &ArtCache, s: &Song, ask: bool) -> Option<egui::TextureHandle> {
    let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    cache.get_hi(&s.path, &dir, &s.album, s.piclen, ask)
}

/// Paints an HTML icon ("svg:<name>") centred on `c`; `sz` is the glyph box (the HTML's svg size).
fn paint_glyph(p: &egui::Painter, c: egui::Pos2, icon: &str, sz: f32, _solid: bool, ink: egui::Color32) {
    if let Some(n) = icon.strip_prefix("svg:") {
        icons::paint(p, c, sz, n, ink);
    }
}

/// Player-bar transport icons: 26 px (shuf, prev, play, pause, next, rep); rep1 = rep plus the small "1".
fn paint_svg(p: &egui::Painter, c: egui::Pos2, size: f32, kind: &str, ink: egui::Color32) {
    if kind == "rep1" {
        icons::paint(p, c, size, "rep", ink);
        p.text(c, egui::Align2::CENTER_CENTER, "1", egui::FontId::new(size * 0.4, egui::FontFamily::Name("bold".into())), ink);
    } else {
        icons::paint(p, c, size, kind, ink);
    }
}

// ---- HTML-style menus (#menu: bg #282828, radius 6, padding 4; item 10x12, radius 3, gap 12, .9rem, hover #3e3e3e) ----
fn menu_style(ui: &mut egui::Ui, min_w: f32) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    // popups hand out the whole window width as "available": fix the width, the HTML box shrinks to its content (min 190)
    ui.set_width(min_w);
}

/// Menu row: optional 18 px icon (#b3b3b3), label, green check mark on the right when `checked`, optional trailing icon button.
fn mitem_x(ui: &mut egui::Ui, icon: Option<&str>, label: &str, checked: bool, trail: Option<&str>) -> (egui::Response, bool) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let cy = rect.center().y;
    if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, egui::Color32::from_rgb(62, 62, 62));
    }
    let mut tx = rect.left() + 12.0;
    if let Some(ic) = icon {
        paint_glyph(ui.painter(), egui::pos2(tx + 9.0, cy), ic, 18.0, false, if checked { ACCENT } else { MUTED });
        tx += 30.0;
    }
    let right_pad = if trail.is_some() { 44.0 } else if checked { 36.0 } else { 12.0 };
    let clip = egui::Rect::from_min_max(egui::pos2(tx, rect.top()), egui::pos2(rect.right() - right_pad, rect.bottom()));
    let lc = if checked { ACCENT } else { egui::Color32::WHITE };
    let lg = lay_ell(ui.painter(), label, &egui::FontId::proportional(14.4), lc, clip.width());
    ui.painter().galley(egui::pos2(tx, cy - lg.size().y / 2.0), lg, lc);
    if checked {
        paint_glyph(ui.painter(), egui::pos2(rect.right() - 22.0, cy), ph::CHECK, 16.0, false, ACCENT);
    }
    let mut x_hit = false;
    if let Some(t) = trail {
        let r = egui::Rect::from_center_size(egui::pos2(rect.right() - 24.0, cy), egui::vec2(28.0, 28.0));
        let tr = ui.interact(r, resp.id.with("trail"), egui::Sense::click());
        if tr.hovered() {
            ui.painter().circle_filled(r.center(), 14.0, egui::Color32::from_rgb(74, 74, 74));
        }
        paint_glyph(ui.painter(), r.center(), t, 16.0, false, if tr.hovered() { egui::Color32::WHITE } else { MUTED });
        x_hit = tr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), x_hit)
}

fn mitem(ui: &mut egui::Ui, icon: Option<&str>, label: &str, checked: bool) -> egui::Response {
    mitem_x(ui, icon, label, checked, None).0
}

/// Section label: .72rem uppercase, letter-spacing .07em, #b3b3b3, padding 8 12 4.
fn mhead(ui: &mut egui::Ui, text: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::hover());
    let font = egui::FontId::new(11.5, egui::FontFamily::Name("semibold".into()));
    let mut x = rect.left() + 12.0;
    for ch in text.to_uppercase().chars() {
        let g = ui.painter().layout_no_wrap(ch.to_string(), font.clone(), MUTED);
        let (gw, gh) = (g.size().x, g.size().y);
        ui.painter().galley(egui::pos2(x, rect.bottom() - 4.0 - gh), g, MUTED);
        x += gw + 0.8;
    }
}

/// Divider: 1 px #3e3e3e with 4 px above and below.
fn msep(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, egui::Color32::from_rgb(62, 62, 62));
    ui.add_space(4.0);
}

/// Round icon button drawn around centre `c` (does not take layout space).
#[allow(clippy::too_many_arguments)]
fn icon_at(ui: &egui::Ui, c: egui::Pos2, d: f32, icon: &str, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    icon_at_sz(ui, c, d, if d >= 44.0 { 26.0 } else { 20.0 }, icon, solid, fill, ink, tip)
}

/// Same with an explicit icon size (the phone bar uses 22 / 26 / 34 inside 40 / 72 px buttons).
#[allow(clippy::too_many_arguments)]
fn icon_at_sz(ui: &egui::Ui, c: egui::Pos2, d: f32, isz: f32, icon: &str, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    let rect = egui::Rect::from_center_size(c, egui::vec2(d, d));
    let id = ui.scope_id().with(("ib", icon, (c.x * 4.0) as i32, (c.y * 4.0) as i32));
    let resp = ui.interact(rect, id, egui::Sense::click());
    let hov = resp.hovered();
    let r = d / 2.0 + if hov && fill.a() == 255 { 1.5 } else { 0.0 };
    if fill.a() > 0 {
        ui.painter().circle_filled(c, r, fill);
    }
    if hov && fill.a() < 255 {
        ui.painter().circle_filled(c, r, egui::Color32::from_white_alpha(22));
    }
    let ink = if hov && fill.a() == 0 { egui::Color32::WHITE } else { ink };
    if let Some(kind) = icon.strip_prefix("svg:") {
        paint_svg(ui.painter(), c, isz, kind, ink);
    } else {
        paint_glyph(ui.painter(), c, icon, d * 0.6, solid, ink);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// Round icon button that takes layout space.
#[allow(clippy::too_many_arguments)]
fn icon_btn(ui: &mut egui::Ui, icon: &str, d: f32, solid: bool, fill: egui::Color32, ink: egui::Color32, tip: &str) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
    icon_at(ui, rect.center(), d, icon, solid, fill, ink, tip)
}

/// Pill with an icon (library tabs). `primary` = the white selected look, otherwise a green icon.
fn chip(ui: &mut egui::Ui, icon: &str, on: bool, primary: bool, tip: &str, words: bool) -> bool {
    let w = if words { word_w(ui, tip) + 24.0 } else { 40.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with(("chip", icon)), egui::Sense::click());
    let (bg, ink) = if on && primary {
        (egui::Color32::WHITE, egui::Color32::BLACK)
    } else if on {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), ACCENT)
    } else {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), egui::Color32::WHITE)
    };
    ui.painter().rect_filled(rect, 16.0, bg);
    if words {
        ui.painter().text(rect.center() + egui::vec2(0.0, PILL_NUDGE), egui::Align2::CENTER_CENTER, tip, egui::FontId::proportional(14.0), ink);
    } else {
        paint_glyph(ui.painter(), rect.center(), icon, 18.0, false, ink);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip).clicked()
}

fn word_w(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0), egui::Color32::WHITE).size().x.ceil()
}

/// HTML #morebtn in compact mode: an icon (dots, or the chosen list's) and a chevron, no words; 62 x 32.
/// White while one of its lists is open; the chevron points up while the menu is open.
fn more_chip(ui: &mut egui::Ui, on: bool, label: &str, icon: &str, words: bool) -> egui::Response {
    let w = if words { word_w(ui, label) + 12.0 + 6.0 + 14.0 + 12.0 } else { 62.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with("morechip"), egui::Sense::click());
    let (bg, ink) = if on {
        (egui::Color32::WHITE, egui::Color32::BLACK)
    } else {
        (egui::Color32::from_gray(if resp.hovered() { 51 } else { 42 }), egui::Color32::WHITE)
    };
    ui.painter().rect_filled(rect, 16.0, bg);
    if words {
        ui.painter().text(egui::pos2(rect.left() + 12.0, rect.center().y + PILL_NUDGE), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), ink);
    } else {
        paint_glyph(ui.painter(), egui::pos2(rect.left() + 22.0, rect.center().y), icon, 18.0, false, ink);
    }
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let chev = if words { rect.right() - 19.0 } else { rect.left() + 42.0 };
    paint_glyph(ui.painter(), egui::pos2(chev, rect.center().y), if open { ph::CARET_UP } else { "svg:down" }, 14.0, false, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(label)
}

/// Thin seek / volume bar. Returns (value picked by the pointer, finished: released or clicked).
fn bar(ui: &egui::Ui, salt: &str, rect: egui::Rect, v: f64, max: f64, enabled: bool, acc: egui::Color32) -> (Option<f64>, bool) {
    let resp = ui.interact(rect.expand2(egui::vec2(0.0, 8.0)), ui.scope_id().with(("bar", salt)), egui::Sense::drag());
    let frac = if max > 0.0 { (v / max).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let cy = rect.center().y;
    let track = egui::Rect::from_min_max(egui::pos2(rect.left(), cy - 2.0), egui::pos2(rect.right(), cy + 2.0));
    let hot = enabled && (resp.hovered() || resp.dragged());
    ui.painter().rect_filled(track, 2.0, egui::Color32::from_gray(77));
    let fx = rect.left() + rect.width() * frac;
    ui.painter().rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(fx, track.max.y)), 2.0, if hot { acc } else { egui::Color32::WHITE });
    if hot {
        ui.painter().circle_filled(egui::pos2(fx, cy), 6.0, egui::Color32::WHITE);
    }
    let mut nv = None;
    // react on press (like the HTML range input), not on release
    if enabled && (resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked()) {
        if let Some(p) = resp.interact_pointer_pos() {
            nv = Some(((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * max);
        }
    }
    (nv, enabled && (resp.drag_stopped() || resp.clicked()))
}

/// Menu of the playing song (HTML cmMode 'cur': right-click on the Now Playing pane / the song in the player bar).
/// Returns the chosen action: 0 pin / unpin, 1 favourite, 3 open album art, 4 open file location, 5 open album art with a program chosen now, 6 song details, 7 show lyrics / queue, 8 change album art, 9 edit tags.
fn cur_menu(ui: &mut egui::Ui, pinned: bool, fav: bool, has_art: bool) -> Option<u8> {
    menu_style(ui, 210.0);
    let mut act = None;
    if mitem(ui, Some(ph::PIN), if pinned { "Unpin song" } else { "Pin song" }, false).clicked() {
        act = Some(0);
        ui.close();
    }
    if mitem(ui, Some(if fav { ph::HEART_FILL } else { ph::HEART }), if fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
        act = Some(1);
        ui.close();
    }
    let ly_on = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("ly_shown"))).unwrap_or(false);
    if mitem(ui, Some(if ly_on { ph::QUEUE } else { "svg:lyr" }), if ly_on { "Show queue" } else { "Show lyrics" }, false).clicked() {
        act = Some(7);
        ui.close();
    }
    msep(ui);
    if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
        act = Some(4);
        ui.close();
    }
    if has_art && mitem(ui, Some("svg:img"), "Open album art", false).clicked() {
        act = Some(3);
        ui.close();
    }
    if has_art && mitem(ui, Some("svg:img"), "Open album art with...", false).tip("Choose the program for this time only").clicked() {
        act = Some(5);
        ui.close();
    }
    if mitem(ui, Some("svg:img"), "Change album art...", false).clicked() {
        act = Some(8);
        ui.close();
    }
    if mitem(ui, Some("svg:edit"), "Edit tags...", false).clicked() {
        act = Some(9);
        ui.close();
    }
    msep(ui);
    if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
        act = Some(6);
        ui.close();
    }
    act
}

/// Header button of the queue (HTML `.ub`, compact: 32 circle, icon 15, bg rgba(0,0,0,.35)); `c` = centre.
fn q_ub(ui: &mut egui::Ui, id: &str, c: egui::Pos2, icon: &str, tip: &str, enabled: bool) -> egui::Response {
    let r = egui::Rect::from_center_size(c, egui::vec2(32.0, 32.0));
    let resp = ui.interact(r, ui.id().with(id), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    ui.painter().circle_filled(c, 16.0, egui::Color32::from_black_alpha(89));
    if enabled && resp.hovered() {
        ui.painter().circle_stroke(c, 15.5, egui::Stroke::new(1.0, egui::Color32::WHITE));
    }
    icons::paint(ui.painter(), c, 15.0, icon, if enabled { egui::Color32::WHITE } else { egui::Color32::WHITE.gamma_multiply(0.4) });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    if tip.is_empty() {
        resp
    } else {
        resp.tip(tip)
    }
}

/// Select-mode check box of a queue row (HTML `.ck`: 20 px at left 8, top 22, 2 px #777 border, radius 4; ticked = green with a black tick).
fn q_check(ui: &egui::Ui, row: egui::Rect, on: bool) {
    let b = egui::Rect::from_min_size(egui::pos2(row.left() + 8.0, row.top() + 22.0), egui::vec2(20.0, 20.0));
    let p = ui.painter();
    if on {
        p.rect_filled(b, 4.0, ACCENT);
        let c = b.min + egui::vec2(9.5, 8.0);
        let pts = vec![c + egui::vec2(-5.3, 1.77), c + egui::vec2(-1.77, 5.3), c + egui::vec2(5.3, -1.77)];
        p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, egui::Color32::BLACK)));
    } else {
        p.rect_stroke(b.shrink(1.0), 3.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(119, 119, 119)), egui::StrokeKind::Inside);
    }
}

fn thousands(n: usize) -> String {
    let t = n.to_string();
    let mut o = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

/// HTML fmtLen: "h h MM min" or "m min SS s".
fn fmt_len(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    let (h, m, r) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min {r:02} s")
    }
}

/// Answer of the worker of `queue_drop_deleted`: queued songs whose file is gone.
static QDROP_RX: std::sync::Mutex<Option<std::sync::mpsc::Receiver<std::collections::HashSet<String>>>> = std::sync::Mutex::new(None);

fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        let db = db::open().expect("cannot open the library database");
        let (engine, engine_err) = match Engine::new() {
            Ok(e) => (Some(e), String::new()),
            Err(e) => (None, e),
        };
        let volume = db::get_setting(&db, "volume").and_then(|v| v.parse().ok()).unwrap_or(0.8f32);
        if let Some(e) = &engine {
            e.set_volume(volume);
        }
        let shuffle = db::get_setting(&db, "shuffle").as_deref() == Some("1");
        let viewer = db::get_setting(&db, "viewer_path").unwrap_or_default();
        let keymap = Keymap::load(&db::get_setting(&db, "keys").unwrap_or_default());
        let cover_q: u8 = match db::get_setting(&db, "cover_q").as_deref() {
            Some("640") => 1,
            Some("1200") => 2,
            _ => 0,
        };
        let repeat = match db::get_setting(&db, "repeat").as_deref() {
            Some("all") => Repeat::All,
            Some("one") => Repeat::One,
            _ => Repeat::Off,
        };
        let zoom = zoom_load(&db);
        cc.egui_ctx.set_zoom_factor(zoom);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false); // own Ctrl + / - / 0 (saved, keeps the minimum window size)
        setup_style(&cc.egui_ctx);
        setup_fonts(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let tab = Tab::Dir; // the app always opens on the Directory tab (user request); the last tab is no longer restored
        let pins = db::load_pins(&db);
        let favs = db::load_favs(&db);
        let stats = db::load_stats(&db);
        let dir_mode = if db::get_setting(&db, "dirmode").as_deref() == Some("tree") { DirMode::Tree } else { DirMode::Linear };
        let th = db::get_setting(&db, "theme").map(|v| theme::Theme::parse(&v)).unwrap_or_default();
        let pane_sw: Option<f32> = db::get_setting(&db, "pane_sw").and_then(|v| v.parse().ok());
        let pane_np: Option<f32> = db::get_setting(&db, "pane_qw").and_then(|v| v.parse().ok());
        let win0: (f32, f32, bool) = db::get_setting(&db, "win")
            .and_then(|v| {
                let p: Vec<&str> = v.split(',').collect();
                Some((p.first()?.parse().ok()?, p.get(1)?.parse().ok()?, p.get(2)? == &"1"))
            })
            .unwrap_or((0.0, 0.0, false));
        let sorts0 = Self::parse_sorts(db::get_setting(&db, "sorts").as_deref());
        let added0 = db::load_added(&db);
        let playlists0: Vec<Playlist> = db::load_playlists(&db).into_iter().map(|(id, name, keys)| Playlist { id, name, keys }).collect();
        let plsort0: (u8, bool) = db::get_setting(&db, "plsort")
            .and_then(|v| {
                let mut it = v.split(',');
                Some((it.next()?.parse().ok()?, it.next()? == "1"))
            })
            .unwrap_or((0, false));
        let mut app = App {
            art: ArtCache::new(&cc.egui_ctx),
            folders: db::folders(&db),
            db,
            engine,
            engine_err,
            engine_lost: None,
            engine_retry: Instant::now(),
            engine_probe: None,
            songs: vec![],
            hay: vec![],
            title_ord: Arc::new(vec![]),
            grp: std::sync::Mutex::new(vec![]),
            menu_ls: std::sync::Mutex::new(None),
            sdir: vec![],
            view: vec![],
            rows: vec![],
            row_songs: 0,
            row_folders: 0,
            tab,
            dir_mode,
            lin_path: None,
            group: None,
            show_path: None,
            hl: None,
            q_hl: None,
            show_q: false,
            lib_view_h: 600.0,
            tree_path: None,
            nav_gen: 0,
            search: String::new(),
            sorts: sorts0,
            added: added0,
            dirty: true,
            queue: vec![],
            cur: None,
            shuffle,
            repeat,
            volume,
            vol_before: if volume > 0.0 { volume } else { 0.8 },
            seeking: None,
            scan_rx: None,
            lib_job: None,
            status: String::new(),
            q_drag: None,
            q_view: egui::Rect::NOTHING,
            flash: None,
            flash_ms: 3500,
            tab_wheel: TabWheel::default(),
            q_search: String::new(),
            q_hits: Arc::new(vec![]),
            q_hits_key: (String::new(), 0),
            q_sort: None,
            q_sort_desc: false,
            q_prev: None,
            pins,
            favs,
            stats,
            pre_sent: None,
            pre_prev: None,
            hov_cand: None,
            hov_id: None,
            hov_since: 0.0,
            hov_sent: None,
            shuf_next: None,
            cnt_done: false,
            listened: 0.0,
            stat_pos: 0.0,
            stat_at: None,
            last_set: false,
            q_center: true,
            hist: vec![],
            q_off: 0.0,
            q_view_h: 0.0,
            pane_sw,
            pane_np,
            win_seen: win0,
            win_saved: win0,
            win_changed: 0.0,
            volw: crate::fx::VolWheel::new(),
            vhud_t: -10.0,
            fav_req: None,
            fav_fx: None,
            play_fx: crate::fx::BtnFx::new(),
            art_fx: crate::fx::ArtFx::new(),
            zoom,
            cover_q,
            viewer,
            art_hi_t: None,
            bar_rect: egui::Rect::NOTHING,
            seek_rect: egui::Rect::NOTHING,
            np_rect: egui::Rect::NOTHING,
            viz_rect: egui::Rect::NOTHING,
            q_req: None,
            lib_req: None,
            lib_sc: crate::scroll::Scroller::new(),
            q_sc: crate::scroll::Scroller::new(),
            ly: crate::lyrics::State::new(false, Default::default()),
            lyp: None,
            lyed: None,
            ly_job: None,
            details: None,
            arted: None,
            taged: None,
            tf: None,
            tlp: None,
            ly_ask: None,
            ly_sc: crate::scroll::Scroller::new(),
            ed_sc: crate::scroll::Scroller::new(),
            q_sel_mode: false,
            q_sel: std::collections::HashSet::new(),
            q_sel_last: None,
            q_rc: None,
            q_rc_until: 0.0,
            pos_saved: Instant::now(),
            tint: theme::TintAnim::new(),
            th,
            th_open: false,
            pview: 0,
            want_np: false,
            view_init: false,
            wd_cand: None,
            wd_stage: 0,
            wd_frames: 0,
            wd_to: egui::Pos2::ZERO,
            wd_rel: egui::Vec2::ZERO,
            mv_pos: None,
            is_phone: false,
            was_phone: None,
            full_search: false,
            full_songs: Vec::new(),
            full_kind: Default::default(),
            help_open: false,
            keymap,
            kb_cap: None,
            kb_conf: None,
            kb_msg: String::new(),
            kb: None,
            back_focus: None,
            az_first: [-1; 27],
            az_on: false,
            az_cur: 27,
            az_until: 0.0,
            az_bub_until: 0.0,
            az_drag: false,
            az_last_off: 0.0,
            navh: Vec::new(),
            navi: 0,
            focus_search: false,
            lib_off: 0.0,
            lib_list: egui::Rect::NOTHING,
            compact: true,
            name_file: None,
            mv_open: false,
            mvb_rect: egui::Rect::NOTHING,
            th_btn: egui::Rect::NOTHING,
            viz: crate::viz::Viz::new(),
            eq: crate::eq::Eq::new(),
            sqw: crate::seekwave::SeekWave::new(),
            tint_key: String::new(),
            tint_ready: false,
            seek_to: None,
            playlists: playlists0,
            pl_pop: None,
            pl_sort: plsort0,
            rng: 0x9E3779B97F4A7C15 ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64),
        };
        app.compact = db::get_setting(&app.db, "compact").as_deref() != Some("0");
        app.name_file = db::get_setting(&app.db, "nm").map(|v| v == "file");
        let style = db::get_setting(&app.db, "lyset").map(|v| crate::lyrics::Style::parse(&v)).unwrap_or_default();
        app.ly = crate::lyrics::State::new(db::get_setting(&app.db, "pane").as_deref() == Some("lyrics"), style);
        db::roman_clear(&app.db); // names looked up online by v1.5x builds: no longer used
        crate::roman::set_on(db::get_setting(&app.db, "rom").as_deref() != Some("0"));
        crate::trans::set_on(db::get_setting(&app.db, "trans").as_deref() != Some("0"));
        crate::trans::set_context(db::get_setting(&app.db, "transctx").as_deref() != Some("0"));
        crate::trans::set_netease(db::get_setting(&app.db, "nete").as_deref() != Some("0"));
        crate::trans::set_lyrics(db::get_setting(&app.db, "lytr").as_deref() != Some("0"));
        crate::trans::set_official_tags(db::get_setting(&app.db, "offt").as_deref() != Some("0"));
        crate::trans::seed(db::trans_load(&app.db));
        crate::trans::seed_official(db::off_load(&app.db));
        {
            let c = cc.egui_ctx.clone();
            crate::trans::set_repaint(Box::new(move || rp(&c))); // a finished translation needs a redraw
        }
        crate::roman::over_load();
        crate::official::set_on(db::get_setting(&app.db, "official").as_deref() != Some("0"));
        crate::official::seed(db::official_load(&app.db));
        {
            let c = cc.egui_ctx.clone();
            crate::official::set_repaint(Box::new(move || rp(&c))); // a finished lookup needs a redraw
        }
        crate::jadict::load_bg(&cc.egui_ctx);
        app.reload_songs();
        app.restore_queue();
        if !app.folders.is_empty() {
            app.start_scan(&cc.egui_ctx, false);
        }
        app
    }

    /// Picks the cover colour of the playing song and starts the .8 s colour fade (setTint in the HTML).
    fn update_tint(&mut self, ctx: &egui::Context, now: f64) {
        let song = self.cur.and_then(|i| self.queue.get(i)).cloned();
        let key = match &song {
            Some(s) => {
                let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                crate::art::base_key(&s.path, &dir, &s.album, s.piclen)
            }
            None => String::new(),
        };
        if key != self.tint_key {
            self.tint_key = key;
            self.tint_ready = false;
        }
        if self.tint_ready {
            return;
        }
        match &song {
            None => {
                let (t, ac) = theme::fallback(&self.th);
                self.tint.set(t, ac, now);
                self.tint_ready = true;
            }
            Some(s) => {
                let _ = art_of(&self.art, s, false); // makes sure the cover is being loaded
                let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                match self.art.pixels32(&s.path, &dir, &s.album, s.piclen) {
                    Some(Some(px)) => {
                        let (c1, c2) = theme::pick(&self.th, &px);
                        let (t, ac) = theme::make(&self.th, c1, c2);
                        self.tint.set(t, ac, now);
                        self.tint_ready = true;
                    }
                    Some(None) => {
                        let (t, ac) = theme::fallback(&self.th);
                        self.tint.set(t, ac, now);
                        self.tint_ready = true;
                    }
                    None => ctx.request_repaint_after(Duration::from_millis(60)),
                }
            }
        }
    }

    fn reload_songs(&mut self) {
        let b = Self::build_lib(&self.db, &self.stats, &self.added);
        self.apply_lib(b);
        // a background reload still waiting is out of date now: this one replaces it, its scan follow-up runs here
        if let Some(j) = self.lib_job.take() {
            self.scan_follow_up(j.was, j.known);
        }
    }

    /// The part of a library reload that does not touch `self`: reads the song table and builds everything derived from it.
    /// Runs on the UI thread (`reload_songs`) or on a worker thread with its own connection (`reload_songs_bg`, R98).
    fn build_lib(c: &Connection, stats: &HashMap<String, (u32, i64)>, added: &HashMap<String, i64>) -> LibBuilt {
        let songs: Vec<Arc<Song>> = db::all_songs(c).into_iter().map(Arc::new).collect();
        {
            use crate::trans::Lib;
            // `set_artists` keeps only texts the lookup wants, from songs with an artist: copy only those, not every song's strings
            let mut names: Vec<(String, Lib)> = Vec::new();
            for s in songs.iter().filter(|s| !s.artist.trim().is_empty()) {
                let lib = |album: bool| Lib { artist: s.artist.clone(), album, album_tag: s.album.clone(), year: s.year.clone(), track: if album { 0 } else { s.track }, secs: if album { 0 } else { s.dur.round() as u32 } };
                if crate::trans::wants(&s.title) {
                    names.push((s.title.clone(), lib(false)));
                }
                if crate::trans::wants(&s.album) {
                    names.push((s.album.clone(), lib(true)));
                }
            }
            crate::trans::set_artists(&names);
        }
        let hay: Vec<String> = songs.iter().map(|s| format!("{} {} {} {}", s.title, s.artist, s.album, s.path).to_lowercase()).collect();
        // Title order and group rows depend only on the songs: built here, not on every search key
        let title_ord = qsort::order(&songs, QSort::Title, false, stats, added);
        crate::roman::set_japanese(&songs);
        let sdir: Vec<String> = songs.iter().map(|s| Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        // HTML "Date added": songs seen for the first time get the current time; on the very first run (empty table) the
        // existing library is seeded with each file's modified time so the order means something.
        let first_run = added.is_empty();
        let now = Self::now_ms();
        let new_added: Vec<(String, i64)> = songs.iter().filter(|s| !added.contains_key(&s.path)).map(|s| (s.path.clone(), if first_run && s.mtime > 0 { s.mtime } else { now })).collect();
        if !new_added.is_empty() {
            db::put_added_many(c, &new_added);
        }
        let mut seen = std::collections::HashSet::new();
        let art_items: Vec<(String, String, i64)> = songs
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let b = crate::art::base_key(&s.path, &sdir[i], &s.album, s.piclen);
                // unknown picture length (key ends in \0u): loaded on demand only; the next scan may still fill it in
                (!b.ends_with("\0u") && seen.insert(b.clone())).then(|| (b, s.path.clone(), s.piclen))
            })
            .collect();
        LibBuilt { songs, hay, title_ord, sdir, new_added, art_items }
    }

    /// The part of a library reload that changes `self`: cheap, always on the UI thread.
    fn apply_lib(&mut self, b: LibBuilt) {
        self.songs = b.songs;
        // the queue keeps its own Arc<Song> copies (restored at start, before the scan filled in piclen etc.): point them at the fresh rows
        {
            let by_path: HashMap<&str, &Arc<Song>> = self.songs.iter().map(|s| (s.path.as_str(), s)).collect();
            let fresh: Vec<Arc<Song>> = self.queue.iter().map(|q| by_path.get(q.path.as_str()).map_or_else(|| q.clone(), |s| (*s).clone())).collect();
            self.queue = fresh;
        }
        self.hay = b.hay;
        self.title_ord = Arc::new(b.title_ord);
        self.grp.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.menu_ls.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.sdir = b.sdir;
        self.added.extend(b.new_added);
        self.art.warm(b.art_items);
        // `rows` and `view` hold indices into the old `songs`: drop them now, `rebuild_view` refills them before the next draw
        self.rows.clear();
        self.view.clear();
        self.dirty = true;
    }

    /// Library reload after a scan without a pause on big libraries (R98): the build runs on a worker thread, the result is
    /// applied by `lib_poll`. `after` (queue and lyrics follow-up of the scan) runs once the new rows are in.
    fn reload_songs_bg(&mut self, ctx: &egui::Context, was: Vec<String>, known: std::collections::HashSet<String>) {
        let (tx, rx) = channel();
        let (stats, added) = (self.stats.clone(), self.added.clone());
        let ctx2 = ctx.clone();
        let spawned = std::thread::Builder::new().name("lib-build".into()).spawn(move || {
            let Ok(c) = db::open() else { return }; // sender dropped: `lib_poll` reloads on the UI thread
            let b = Self::build_lib(&c, &stats, &added);
            let _ = tx.send(b);
            ctx2.request_repaint();
        });
        if spawned.is_err() {
            self.reload_songs();
            self.scan_follow_up(was, known);
            return;
        }
        // a job still waiting is replaced: the new one reads the table after the newer scan
        self.lib_job = Some(LibJob { rx, was, known });
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    /// Takes in a finished `reload_songs_bg`. A worker that died without an answer is made up for on the UI thread.
    fn lib_poll(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.lib_job else { return };
        match job.rx.try_recv() {
            Ok(b) => {
                if let Some(j) = self.lib_job.take() {
                    self.apply_lib(b);
                    self.scan_follow_up(j.was, j.known);
                }
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
            Err(TryRecvError::Disconnected) => {
                if let Some(j) = self.lib_job.take() {
                    self.reload_songs();
                    self.scan_follow_up(j.was, j.known);
                }
            }
        }
    }

    /// What follows a library reload after a scan.
    fn scan_follow_up(&mut self, was: Vec<String>, known: std::collections::HashSet<String>) {
        self.queue_drop_deleted(was);
        self.queue_add_new(&known);
        self.ly_reload(); // a .lrc file may have appeared or changed
        self.rom_prune();
    }

    fn start_scan(&mut self, ctx: &egui::Context, force: bool) {
        let folders = self.folders.clone();
        self.start_scan_of(ctx, folders, force);
    }

    /// Scans only `folders` (the HTML "Rescan folder": a root or any folder below it); songs outside them are left alone.
    fn start_scan_of(&mut self, ctx: &egui::Context, folders: Vec<String>, force: bool) {
        if self.scan_rx.is_some() || folders.is_empty() {
            return;
        }
        if force {
            self.art.clear();
            self.art.hold(true); // released when the scan is done (`scan::Msg::Done`)
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        // forward messages and wake the UI
        let (tx2, rx2) = channel::<scan::Msg>();
        std::thread::spawn(move || {
            for m in rx2 {
                let _ = tx.send(m);
                rp(&ctx);
            }
        });
        std::thread::spawn(move || {
            // whatever happens inside the scan, the UI must get `Done` (else the status sticks on `Scanning...` and no new scan can start)
            let tx3 = tx2.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan::run(folders, force, tx2))).is_err() {
                let _ = tx3.send(scan::Msg::Status("scan stopped by an internal error".into()));
                let _ = tx3.send(scan::Msg::Done { added: 0, removed: 0, note: "scan failed".into() });
            }
        });
        self.scan_rx = Some(rx);
        self.status = if force { "Rebuilding...".into() } else { "Scanning...".into() };
    }

    fn rebuild_view(&mut self) {
        let q = self.search.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        let mut v: Vec<usize> = (0..self.songs.len()).filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).collect();
        if self.tab == Tab::Songs {
            let (by, desc) = self.sorts[0];
            let sub: Vec<Arc<Song>> = v.iter().map(|&i| self.songs[i].clone()).collect();
            let ord = qsort::order(&sub, by, desc, &self.stats, &self.added);
            v = ord.into_iter().map(|k| v[k]).collect();
        }
        self.view = v;
        self.full_kind.clear();
        self.rows = match self.tab {
            _ if self.full_search && !terms.is_empty() => self.build_full_rows(&q),
            Tab::Songs => self.view.iter().map(|&i| Row::Song(i)).collect(),
            Tab::Dir => self.build_dir_rows(&terms),
            Tab::Pinned => self.build_pinned_rows(&terms),
            Tab::Playlists => self.build_playlist_rows(&terms),
            t if t.grouped() => self.build_group_rows(t, &terms),
            t => self.smart_rows(t, &terms),
        };
        if self.tab == Tab::Pinned && !(self.full_search && !terms.is_empty()) {
            // pinned playlist / artist / album / genre rows behave like the rows of those tabs (section by the heading above)
            let mut sec: Option<Tab> = None;
            let mut kinds: Vec<(usize, Tab)> = vec![];
            for (i, r) in self.rows.iter().enumerate() {
                match r {
                    Row::Head { title, .. } => {
                        sec = match *title {
                            "Playlists" => Some(Tab::Playlists),
                            "Artists" => Some(Tab::Artists),
                            "Albums" => Some(Tab::Albums),
                            "Genres" => Some(Tab::Genres),
                            _ => None,
                        }
                    }
                    Row::Folder(_) => {
                        if let Some(t) = sec {
                            kinds.push((i, t));
                        }
                    }
                    _ => {}
                }
            }
            for (i, t) in kinds {
                self.full_kind.insert(i, t);
            }
        }
        self.row_songs = self.rows.iter().filter(|r| matches!(r, Row::Song(_))).count();
        self.row_folders = self.rows.iter().filter(|r| matches!(r, Row::Folder(_))).count();
        self.dirty = false;
        self.az_build();
    }

    /// Tree: the folder being browsed. With a single library folder the tree starts inside it.
    fn tree_eff(&self) -> Option<String> {
        match (&self.tree_path, self.folders.len()) {
            (Some(p), _) => Some(p.clone()),
            (None, 1) => Some(self.folders[0].clone()),
            _ => None,
        }
    }

    fn is_root(&self, p: &str) -> bool {
        self.folders.iter().any(|r| Path::new(r) == Path::new(p))
    }

    fn cur_dir(&self) -> Option<String> {
        match self.dir_mode {
            DirMode::Linear => self.lin_path.clone(),
            DirMode::Tree => self.tree_eff(),
        }
    }

    fn can_go_back(&self) -> bool {
        match self.dir_mode {
            DirMode::Linear => self.lin_path.is_some(),
            DirMode::Tree => self.tree_eff().is_some_and(|p| !(self.is_root(&p) && self.folders.len() == 1)),
        }
    }

    fn navigate(&mut self, p: Option<String>) {
        match self.dir_mode {
            DirMode::Linear => self.lin_path = p,
            DirMode::Tree => self.tree_path = p,
        }
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
    }

    fn go_back(&mut self) {
        self.back_focus = if self.tab.grouped() {
            self.group.clone()
        } else if self.dir_mode == DirMode::Linear {
            self.lin_path.clone()
        } else {
            self.tree_eff()
        };
        self.go_up();
        self.restore_back_scroll();
    }

    fn go_up(&mut self) {
        if self.tab.grouped() {
            self.group = None;
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.dirty = true;
            return;
        }
        match self.dir_mode {
            DirMode::Linear => self.navigate(None),
            DirMode::Tree => {
                if let Some(p) = self.tree_eff() {
                    let par = if self.is_root(&p) { None } else { Path::new(&p).parent().map(|x| x.to_string_lossy().into_owned()) };
                    self.navigate(par);
                }
            }
        }
    }

    /// Directory tab: folders (with their song counts) first, then the songs of the opened folder by file name.
    fn build_dir_rows(&self, terms: &[&str]) -> Vec<Row> {
        let name_ok = |s: &str| {
            let l = s.to_lowercase();
            terms.iter().all(|t| l.contains(t))
        };
        let mut folders: Vec<FolderRow> = vec![];
        let mut songs: Vec<usize> = vec![];
        match self.dir_mode {
            DirMode::Linear => match &self.lin_path {
                None => {
                    let mut m: HashMap<&str, (Agg, usize)> = HashMap::new();
                    for (i, d) in self.sdir.iter().enumerate() {
                        let e = m.entry(d.as_str()).or_insert((Agg::default(), i));
                        self.agg_add(&mut e.0, i);
                    }
                    for (d, (ag, first)) in m {
                        let n = ag.n;
                        let p = Path::new(d);
                        let name = dir_name(p);
                        let parent = p.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                        if name_ok(&format!("{name} {parent}")) {
                            folders.push(FolderRow { agg: ag, art_song: Some(first), sub: format!("{} - {}", plural(n), parent), name, path: d.to_string(), recursive: false });
                        }
                    }
                }
                Some(p) => songs = (0..self.songs.len()).filter(|&i| self.sdir[i] == *p).collect(),
            },
            DirMode::Tree => match self.tree_eff() {
                None => {
                    for root in &self.folders {
                        let inside: Vec<usize> = (0..self.sdir.len()).filter(|&i| Path::new(self.sdir[i].as_str()).starts_with(root)).collect();
                        let n = inside.len();
                        let name = dir_name(Path::new(root));
                        if name_ok(&name) {
                            let mut ag = Agg::default();
                            for &i in &inside {
                                self.agg_add(&mut ag, i);
                            }
                            folders.push(FolderRow { agg: ag, art_song: inside.first().copied(), sub: plural(n), name, path: root.clone(), recursive: true });
                        }
                    }
                }
                Some(p) => {
                    let pp = Path::new(&p);
                    let mut m: HashMap<String, (Agg, usize)> = HashMap::new();
                    for (i, d) in self.sdir.iter().enumerate() {
                        let dp = Path::new(d.as_str());
                        if dp == pp {
                            songs.push(i);
                        } else if let Ok(rel) = dp.strip_prefix(pp) {
                            if let Some(c) = rel.components().next() {
                                let e = m.entry(c.as_os_str().to_string_lossy().into_owned()).or_insert((Agg::default(), i));
                                self.agg_add(&mut e.0, i);
                            }
                        }
                    }
                    for (name, (ag, first)) in m {
                        let n = ag.n;
                        if name_ok(&name) {
                            folders.push(FolderRow { agg: ag, art_song: Some(first), sub: plural(n), path: pp.join(&name).to_string_lossy().into_owned(), name, recursive: true });
                        }
                    }
                }
            },
        }
        let tree = self.dir_mode == DirMode::Tree;
        let (fk, fd) = if tree || self.lin_path.is_some() { self.sorts[1] } else { self.sorts[2] };
        let folders = self.sort_folder_rows(folders, fk, fd, tree);
        songs.retain(|&i| terms.iter().all(|t| self.hay[i].contains(t)));
        let (sk, sd) = self.sorts[1];
        let sub: Vec<Arc<Song>> = songs.iter().map(|&i| self.songs[i].clone()).collect();
        let ord = qsort::order(&sub, sk, sd, &self.stats, &self.added);
        let songs: Vec<usize> = ord.into_iter().map(|k| songs[k]).collect();
        folders.into_iter().map(Row::Folder).chain(songs.into_iter().map(Row::Song)).collect()
    }

    fn agg_add(&self, a: &mut Agg, i: usize) {
        let s = &self.songs[i];
        let added = self.added.get(&s.path).copied().unwrap_or(0);
        let (n, last) = self.stats.get(&s.path).copied().unwrap_or((0, 0));
        if a.n == 0 || (added != 0 && (a.added == 0 || added < a.added)) {
            a.added = added;
        }
        a.n += 1;
        a.modified = a.modified.max(s.mtime);
        a.size += s.size;
        a.plays += u64::from(n);
        a.last = a.last.max(last);
    }

    /// HTML folder sort: numeric keys compare value (x direction) then name; `sub` (tree) = other keys sort by name ascending.
    fn sort_folder_rows(&self, v: Vec<FolderRow>, by: QSort, desc: bool, sub: bool) -> Vec<FolderRow> {
        use std::cmp::Ordering;
        let numeric = matches!(by, QSort::Count | QSort::Modified | QSort::Added | QSort::Size | QSort::Plays | QSort::LastPlayed);
        let keys: Vec<(String, String, i64)> = v
            .iter()
            .map(|f| {
                let nv = match by {
                    QSort::Count => f.agg.n as i64,
                    QSort::Modified => f.agg.modified,
                    QSort::Added => f.agg.added,
                    QSort::Size => f.agg.size as i64,
                    QSort::Plays => f.agg.plays as i64,
                    QSort::LastPlayed => f.agg.last,
                    _ => 0,
                };
                (qsort::skey(&f.name), qsort::skey(&f.path), nv)
            })
            .collect();
        let flip = |o: Ordering| if desc { o.reverse() } else { o };
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|&a, &b| {
            let (x, y) = (&keys[a], &keys[b]);
            if numeric {
                flip(x.2.cmp(&y.2)).then_with(|| x.0.cmp(&y.0))
            } else if sub {
                x.0.cmp(&y.0)
            } else if by == QSort::Path {
                flip(x.1.cmp(&y.1)).then_with(|| x.0.cmp(&y.0))
            } else {
                flip(x.0.cmp(&y.0))
            }
        });
        let mut slots: Vec<Option<FolderRow>> = v.into_iter().map(Some).collect();
        idx.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    fn parse_sorts(v: Option<&str>) -> [(QSort, bool); 3] {
        // user default for every library list: Date modified, newest first (a saved choice overrides it)
        let mut out = [(QSort::Modified, true); 3];
        if let Some(v) = v {
            for (i, part) in v.split('|').take(3).enumerate() {
                if let Some((k, d)) = part.split_once(',') {
                    if let Some(q) = QSort::from_key(k) {
                        out[i] = (q, d == "1");
                    }
                }
            }
        }
        out
    }

    fn save_sorts(&self) {
        let s: Vec<String> = self.sorts.iter().map(|(k, d)| format!("{},{}", k.key(), u8::from(*d))).collect();
        self.put("sorts", &s.join("|"));
    }

    /// Which sort list the library funnel edits (HTML sortTab): 0 Songs, 1 inside a folder / tree, 2 Directory folder list.
    fn sort_ctx(&self) -> Option<usize> {
        match self.tab {
            Tab::Songs => Some(0),
            Tab::Dir => Some(if self.dir_mode == DirMode::Tree || self.lin_path.is_some() { 1 } else { 2 }),
            _ => None,
        }
    }

    /// Songs of a folder (and of its sub-folders when `recursive`), in folder then file-name order.
    fn folder_songs(&self, path: &str, recursive: bool) -> Vec<Arc<Song>> {
        let pp = Path::new(path);
        let mut v: Vec<usize> = (0..self.songs.len())
            .filter(|&i| if recursive { Path::new(self.sdir[i].as_str()).starts_with(pp) } else { self.sdir[i] == path })
            .collect();
        v.sort_by_cached_key(|&i| (self.sdir[i].to_lowercase(), file_stem(&self.songs[i].path).to_lowercase()));
        v.into_iter().map(|i| self.songs[i].clone()).collect()
    }


    fn now_ms() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }

    fn set_tab(&mut self, t: Tab) {
        if self.tab != t {
            self.tab = t;
            self.group = None;
            self.dirty = true;
            self.nav_gen = self.nav_gen.wrapping_add(1);
            self.put("tab", t.key());
        }
    }

    fn toggle_pin(&mut self, key: &str) {
        let on = !self.pins.contains(key);
        if on {
            self.pins.insert(key.to_string());
        } else {
            self.pins.remove(key);
        }
        db::set_pin(&self.db, key, on);
        if self.tab == Tab::Pinned {
            self.dirty = true;
        }
        self.status = if on { "Pinned".into() } else { "Unpinned".into() };
    }

    fn toggle_fav(&mut self, path: &str) {
        let on = !self.favs.contains(path);
        if on {
            self.favs.insert(path.to_string());
        } else {
            self.favs.remove(path);
        }
        db::set_fav(&self.db, path, on);
        if self.cur.and_then(|i| self.queue.get(i)).is_some_and(|s| s.path == path) {
            self.fav_req = Some(on); // HTML: favBurst only when it is the playing song
        }
        if self.tab == Tab::Favs {
            self.dirty = true;
        }
        self.status = if on { "Added to favourites".into() } else { "Removed from favourites".into() };
    }

    /// HTML playStart / playTick: last played is set when a song starts, the play count goes up after min(30 s, half the song).
    fn stats_tick(&mut self) {
        let Some(path) = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone()) else { return };
        let Some(e) = &self.engine else { return };
        let dur = self.cur.and_then(|c| self.queue.get(c)).map_or(0.0, |s| if s.dur > 0.0 { s.dur as f64 } else { e.duration(&s.path).unwrap_or(0.0) });
        if !e.is_playing() {
            return;
        }
        let pos = e.position();
        if !self.last_set {
            self.last_set = true;
            let n = self.stats.get(&path).map_or(0, |x| x.0);
            let now = Self::now_ms();
            self.stats.insert(path.clone(), (n, now));
            db::put_stat(&self.db, &path, n, now);
        }
        // listened time: a step that matches the wall clock is playing, any other step (either way) is a seek and does not count
        // (a step is playing when it matches the wall clock: a long gap between frames, minimized window or UI stall, still counts)
        let at = Instant::now();
        let wall = self.stat_at.map_or(0.0, |t| at.duration_since(t).as_secs_f64());
        self.stat_at = Some(at);
        let step = pos - self.stat_pos;
        if step >= 0.0 && (step - wall).abs() < 1.5 {
            self.listened += step;
        }
        self.stat_pos = pos;
        if !self.cnt_done && self.listened >= 30.0f64.min((if dur > 0.0 { dur } else { 60.0 }) * 0.5) {
            self.cnt_done = true;
            let n = self.stats.get(&path).map_or(0, |x| x.0) + 1;
            let now = Self::now_ms();
            self.stats.insert(path.clone(), (n, now));
            db::put_stat(&self.db, &path, n, now);
        }
    }

    /// More menu lists (HTML SMART): recently added / played, favourites, most played, not played.
    /// The group a song belongs to in an Albums / Artists / Genres tab ("" = none).
    fn group_of(t: Tab, s: &Song) -> &str {
        match t {
            Tab::Albums => s.album.as_str(),
            Tab::Artists => s.artist.as_str(),
            Tab::Years => s.year.as_str(),
            _ => s.genre.as_str(),
        }
    }

    /// True if the song belongs to the group `key` of tab `t` (artists and genres match every name of a multi-name tag).
    fn in_group(t: Tab, s: &Song, key: &str) -> bool {
        let raw = Self::group_of(t, s);
        if raw == key {
            return true;
        }
        if matches!(t, Tab::Albums) && !key.is_empty() {
            return raw.eq_ignore_ascii_case(key) || (!raw.is_ascii() && raw.to_lowercase() == key.to_lowercase());
        }
        if matches!(t, Tab::Artists | Tab::Genres) && !key.is_empty() {
            let k = key.to_lowercase();
            return tag_parts(raw).iter().any(|x| x.to_lowercase() == k);
        }
        false
    }

    /// HTML openCollection: jump to the artist / album page of a tag (links under the cover and in the player bar).
    fn open_tag(&mut self, t: Tab, name: &str, _now: f64) {
        if name.is_empty() {
            return;
        }
        self.search.clear();
        if self.tab != t {
            self.set_tab(t);
        }
        self.group = Some(name.to_string());
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.dirty = true;
        self.pview = 0;
        self.kb = None;
    }

    fn group_label(t: Tab, key: &str) -> String {
        if !key.is_empty() {
            return key.to_string();
        }
        match t {
            Tab::Albums => "Unknown album".into(),
            Tab::Artists => "Unknown artist".into(),
            Tab::Years => "No year".into(),
            _ => "No genre".into(),
        }
    }

    /// Songs behind a folder / group / playlist row, for the menu of that row. The menu code runs at every frame while the menu is open, and
    /// the list costs a pass over the whole library: it is made once and reused while frames follow each other within half a second.
    /// (A gap longer than that, or another row, or a reload of the library: made again, so edits made meanwhile are seen.)
    fn menu_songs(&self, now: f64, tab: Tab, grouped: bool, path: &str, recursive: bool) -> Arc<Vec<Arc<Song>>> {
        let key = (tab, grouped, path.to_string(), recursive, self.songs.len());
        let mut g = self.menu_ls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = g.as_mut() {
            if m.key == key && now - m.seen < 0.5 {
                m.seen = now;
                return m.songs.clone();
            }
        }
        let songs = Arc::new(if grouped { self.group_songs(tab, path) } else { self.folder_songs(path, recursive) });
        *g = Some(MenuLs { key, seen: now, songs: songs.clone() });
        songs
    }

    /// Songs of one group, in the order the HTML shows them (album: track order; artist: album then track; genre: artist, album, track).
    fn group_songs(&self, t: Tab, key: &str) -> Vec<Arc<Song>> {
        if t == Tab::Playlists {
            return self.pl_songs(key);
        }
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        let mut v: Vec<usize> = (0..s.len()).filter(|&i| Self::in_group(t, &s[i], key)).collect();
        match t {
            Tab::Albums => v.sort_by_cached_key(|&i| (s[i].track, lc(&s[i].title))),
            Tab::Artists => v.sort_by_cached_key(|&i| (lc(&s[i].album), s[i].track, lc(&s[i].title))),
            _ => v.sort_by_cached_key(|&i| (lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title))),
        }
        v.into_iter().map(|i| s[i].clone()).collect()
    }

    /// Albums / Artists / Genres: the list of groups, or the songs of the opened group.
    fn build_group_rows(&self, t: Tab, terms: &[&str]) -> Vec<Row> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        if let Some(key) = &self.group {
            let mut v: Vec<usize> = (0..s.len()).filter(|&i| Self::in_group(t, &s[i], key.as_str())).collect();
            match t {
                Tab::Albums => v.sort_by_cached_key(|&i| (s[i].track, lc(&s[i].title))),
                Tab::Artists => v.sort_by_cached_key(|&i| (lc(&s[i].album), s[i].track, lc(&s[i].title))),
                _ => v.sort_by_cached_key(|&i| (lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title))),
            }
            return v.into_iter().filter(|&i| terms.iter().all(|x| self.hay[i].contains(x))).map(Row::Song).collect();
        }
        let table = self.group_table(t);
        table.iter().filter(|(l, _)| terms.iter().all(|x| l.contains(x))).map(|(_, f)| Row::Folder(f.clone())).collect()
    }

    /// Every group row of tab `t` with its lower case `name sub` text. Built once per library (`grp`, cleared in `reload_songs`).
    fn group_table(&self, t: Tab) -> Arc<Vec<(String, FolderRow)>> {
        if let Some((_, r)) = self.grp.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == t) {
            return r.clone();
        }
        let r = Arc::new(self.group_table_build(t));
        self.grp.lock().unwrap_or_else(|e| e.into_inner()).push((t, r.clone()));
        r
    }

    fn group_table_build(&self, t: Tab) -> Vec<(String, FolderRow)> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        // key -> (songs, first song index). Like the HTML the songs are taken in the current sort order: the group's cover is
        // the first song that has a picture (`best`), its artist the first non-empty artist tag (`fa`).
        // v0.11e: always Title order (the HTML default; the exe's own default sort is Date modified), so the album row shows
        // the same cover / artist as the HTML
        // v0.11g: names are grouped without regard to case like the HTML (key = lower case, shown name = first song's tag)
        let ci = matches!(t, Tab::Albums | Tab::Artists | Tab::Genres);
        let mut m: HashMap<String, (usize, usize)> = HashMap::new();
        let mut disp: HashMap<String, &str> = HashMap::new();
        let mut best: HashMap<String, usize> = HashMap::new();
        let mut fa: HashMap<String, usize> = HashMap::new();
        for &i in self.title_ord.iter() {
            let x = &s[i];
            let ks: Vec<&str> = if t == Tab::Artists || t == Tab::Genres {
                // HTML artistParts / genreParts: a song counts for every name in its tag
                let ps = tag_parts(if t == Tab::Artists { x.artist.as_str() } else { x.genre.as_str() });
                if ps.is_empty() && t == Tab::Artists {
                    vec![""]
                } else {
                    ps
                }
            } else if (t == Tab::Genres && x.genre.is_empty()) || (t == Tab::Years && x.year.is_empty()) {
                vec![]
            } else {
                vec![Self::group_of(t, x)]
            };
            for k in ks {
                let lk = if ci { k.to_lowercase() } else { k.to_string() };
                disp.entry(lk.clone()).or_insert(k);
                m.entry(lk.clone()).or_insert((0, i)).0 += 1;
                if x.piclen != 0 {
                    best.entry(lk.clone()).or_insert(i);
                }
                if !x.artist.is_empty() {
                    fa.entry(lk).or_insert(i);
                }
            }
        }
        let mut groups: Vec<(String, &str, (usize, usize))> = m.into_iter().map(|(lk, v)| {
            let k = disp[&lk];
            (lk, k, v)
        }).collect();
        if t == Tab::Years {
            groups.sort_by_cached_key(|(_, k, _)| std::cmp::Reverse(k.parse::<u32>().unwrap_or(0))); // newest year first
        } else {
            groups.sort_by_cached_key(|(_, k, _)| (k.is_empty(), lc(k)));
        }
        groups
            .into_iter()
            .map(|(lk, k, (n, first))| {
                let name = Self::group_label(t, k);
                let sub = match t {
                    Tab::Albums => {
                        let a = fa.get(&lk).and_then(|&i| tag_parts(s[i].artist.as_str()).into_iter().next()).unwrap_or("");
                        if a.is_empty() { plural(n) } else { format!("{} \u{b7} {}", a, plural(n)) }
                    }
                    _ => plural(n),
                };
                let l = lc(&format!("{name} {sub}"));
                (l, FolderRow { agg: Agg::default(), art_song: Some(best.get(&lk).copied().unwrap_or(first)), name, sub, path: k.to_string(), recursive: false })
            })
            .collect()
    }

    fn smart_rows(&self, t: Tab, terms: &[&str]) -> Vec<Row> {
        let s = &self.songs;
        let lc = |x: &str| x.to_lowercase();
        let n_of = |i: usize| self.stats.get(&s[i].path).map_or(0, |x| x.0);
        let last_of = |i: usize| self.stats.get(&s[i].path).map_or(0, |x| x.1);
        let mut v: Vec<usize> = (0..s.len()).collect();
        match t {
            Tab::RecentAdd => {
                v.sort_by_cached_key(|&i| (std::cmp::Reverse(s[i].mtime), lc(&s[i].artist), lc(&s[i].album), s[i].track, lc(&s[i].title)));
                v.truncate(200);
            }
            Tab::RecentPlay => {
                v.retain(|&i| last_of(i) > 0);
                v.sort_by_key(|&i| std::cmp::Reverse(last_of(i)));
                v.truncate(200);
            }
            Tab::Favs => {
                v.retain(|&i| self.favs.contains(&s[i].path));
                v.sort_by_cached_key(|&i| lc(&s[i].title));
            }
            Tab::MostPlayed => {
                v.retain(|&i| n_of(i) > 0);
                v.sort_by_key(|&i| (std::cmp::Reverse(n_of(i)), std::cmp::Reverse(last_of(i))));
                v.truncate(200);
            }
            _ => {
                v.retain(|&i| n_of(i) == 0);
                v.sort_by_cached_key(|&i| lc(&s[i].title));
            }
        }
        v.into_iter().filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).map(Row::Song).collect()
    }

    /// Pinned tab: pinned folders first, then pinned songs.
    fn build_pinned_rows(&self, terms: &[&str]) -> Vec<Row> {
        // HTML pinnedItems: sections Playlists (pin key `p:<name>`), Folders (`d:`), Artists / Albums / Genres (`g:<kind>:<key>`), Songs (`t:`)
        let mut rows: Vec<Row> = vec![];
        let add = |rows: &mut Vec<Row>, title: &'static str, items: Vec<Row>| {
            if !items.is_empty() {
                rows.push(Row::Head { title, n: items.len(), all: None });
                rows.extend(items);
            }
        };
        let pls: Vec<Row> = self.pl_rows(terms).into_iter().filter(|r| matches!(r, Row::Folder(f) if self.pins.contains(&format!("p:{}", self.pl_name_of(&f.path))))).collect();
        add(&mut rows, "Playlists", pls);
        let mut dirs: Vec<&str> = self.pins.iter().filter_map(|k| k.strip_prefix("d:")).collect();
        dirs.sort_by_key(|d| d.to_lowercase());
        let mut drows: Vec<Row> = vec![];
        for d in dirs {
            let name = dir_name(Path::new(d));
            let l = name.to_lowercase();
            if !terms.iter().all(|t| l.contains(t)) {
                continue;
            }
            let pp = Path::new(d);
            let inside: Vec<usize> = (0..self.songs.len()).filter(|&i| Path::new(self.sdir[i].as_str()).starts_with(pp)).collect();
            if inside.is_empty() {
                continue;
            }
            drows.push(Row::Folder(FolderRow { agg: Agg::default(), art_song: inside.first().copied(), name, sub: plural(inside.len()), path: d.to_string(), recursive: true }));
        }
        add(&mut rows, "Folders", drows);
        for (kind, tab, title) in [("artist", Tab::Artists, "Artists"), ("album", Tab::Albums, "Albums"), ("genre", Tab::Genres, "Genres")] {
            let pre = format!("g:{kind}:");
            if !self.pins.iter().any(|k| k.starts_with(&pre)) {
                continue;
            }
            let g: Vec<Row> = self.build_group_rows(tab, terms).into_iter().filter(|r| matches!(r, Row::Folder(f) if self.pins.contains(&format!("{pre}{}", f.path.to_lowercase())))).collect();
            add(&mut rows, title, g);
        }
        let mut songs: Vec<usize> = (0..self.songs.len()).filter(|&i| self.pins.contains(&format!("t:{}", self.songs[i].path))).filter(|&i| terms.iter().all(|t| self.hay[i].contains(t))).collect();
        songs.sort_by_cached_key(|&i| self.songs[i].title.to_lowercase());
        add(&mut rows, "Songs", songs.into_iter().map(Row::Song).collect());
        rows
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    /// Opens a new audio Engine after the old one died (`engine_lost` holds where to resume). Keeps `engine_lost` when no device is there yet.
    fn rebuild_engine(&mut self) {
        let Some((pos, playing)) = self.engine_lost else { return };
        // device enumeration can block: a worker checks first, Engine::new runs here only when a device is there
        let found = match self.engine_probe.as_ref().map(|r| r.try_recv()) {
            Some(Ok(b)) => Some(b),
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            Some(Err(_)) | None => None,
        };
        self.engine_probe = None;
        if found != Some(true) {
            if found == Some(false) {
                self.engine_err = "no audio output device".into();
            }
            let (tx, rx) = std::sync::mpsc::channel();
            if std::thread::Builder::new().name("audio-probe".into()).spawn(move || {
                let _ = tx.send(Engine::device_ok());
            }).is_ok() {
                self.engine_probe = Some(rx);
            }
            return;
        }
        match Engine::new() {
            Ok(e) => {
                e.set_volume(self.volume);
                if let Some(s) = self.cur.and_then(|i| self.queue.get(i)) {
                    e.load(&s.path, pos, playing);
                }
                self.engine = Some(e);
                self.engine_err.clear();
                self.engine_lost = None;
                self.status = "Audio device reconnected".into();
            }
            Err(err) => {
                self.engine_err = err;
            }
        }
    }

    fn play_index(&mut self, i: usize) {
        self.play_index_ex(i, true);
    }

    fn play_index_ex(&mut self, i: usize, play: bool) {
        if let (Some(e), Some(s)) = (&self.engine, self.queue.get(i)) {
            e.load(&s.path, 0.0, play);
            self.now_playing(i);
        }
    }

    /// Everything a song change does apart from the audio.
    fn now_playing(&mut self, i: usize) {
        if let Some(s) = self.queue.get(i) {
            // HTML pushHist: the song we leave goes on the history (Previous walks back through it)
            if let Some(old) = self.cur.and_then(|c| self.queue.get(c)) {
                if old.path != s.path {
                    self.hist.push(old.path.clone());
                    if self.hist.len() > 200 {
                        self.hist.remove(0);
                    }
                }
            }
            self.cur = Some(i);
            self.pre_sent = None;
            self.shuf_next = None;
            // the big cover is asked for now, not at the first draw (which may come late), and the next file is read ahead
            let _ = art_of(&self.art, s, true);
            let n = self.queue.len();
            let nx = if self.shuffle || n < 2 { None } else if i + 1 < n { Some(i + 1) } else if self.repeat == Repeat::All { Some(0) } else { None };
            if let Some(nx) = nx {
                prefetch_file(self.queue[nx].path.clone());
            }
            self.cnt_done = false;
            self.listened = 0.0;
            self.stat_pos = 0.0;
            self.stat_at = None;
            self.last_set = false;
            self.seeking = None;
            self.save_cur();
            self.put("queue_pos", "0");
        }
    }

    /// The queue becomes the songs of the list (folder rows skipped) and playback starts at row `ri`.
    fn play_from_rows(&mut self, ri: usize) {
        let mut q = vec![];
        let mut start = 0;
        if self.full_on() {
            if let Some(Row::Song(si)) = self.rows.get(ri) {
                start = self.full_songs.iter().position(|i| i == si).unwrap_or(0);
            }
            q = self.full_songs.iter().map(|&i| self.songs[i].clone()).collect();
        } else {
            for (i, r) in self.rows.iter().enumerate() {
                if let Row::Song(si) = r {
                    if i == ri {
                        start = q.len();
                    }
                    q.push(self.songs[*si].clone());
                }
            }
        }
        self.queue = q;
        self.q_sel_last = None;
        self.save_queue();
        self.want_np = true;
        self.play_index(start);
    }

    fn play_list(&mut self, list: Vec<Arc<Song>>) {
        if list.is_empty() {
            return;
        }
        self.queue = list;
        self.q_sel_last = None;
        self.save_queue();
        self.want_np = true;
        self.play_index(0);
    }

    /// HTML playNext: a song is never in the queue twice (copies are lifted and put right after the playing song);
    /// the playing song itself stays where it is; with an empty queue the songs just start playing.
    fn queue_play_next_many(&mut self, list: Vec<Arc<Song>>) {
        let cur_path = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone());
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let list: Vec<Arc<Song>> = list.into_iter().filter(|s| Some(&s.path) != cur_path.as_ref() && seen.insert(s.path.clone())).collect();
        if list.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            self.play_list(list);
            return;
        }
        let old_cur = self.cur;
        let mut kept: Vec<Arc<Song>> = vec![];
        let mut new_cur = None;
        for (i, s) in self.queue.iter().enumerate() {
            if seen.contains(&s.path) {
                continue;
            }
            if Some(i) == old_cur {
                new_cur = Some(kept.len());
            }
            kept.push(s.clone());
        }
        self.queue = kept;
        self.q_sel_last = None;
        self.cur = new_cur;
        let mut at = self.cur.map_or(0, |c| c + 1).min(self.queue.len());
        let n = list.len();
        for s in list {
            self.queue.insert(at, s);
            at += 1;
        }
        self.status = if n == 1 { "Playing next".into() } else { format!("{n} songs play next") };
        self.save_queue();
    }

    /// HTML addToQueue: songs that are already in the queue are skipped; with an empty queue they start playing.
    fn queue_add_many(&mut self, list: Vec<Arc<Song>>) {
        let mut have: std::collections::HashSet<String> = self.queue.iter().map(|s| s.path.clone()).collect();
        let add: Vec<Arc<Song>> = list.into_iter().filter(|s| have.insert(s.path.clone())).collect();
        if add.is_empty() {
            self.status = "Already in the queue".into();
            return;
        }
        if self.queue.is_empty() {
            self.play_list(add);
            return;
        }
        let n = add.len();
        self.queue.extend(add);
        self.status = if n == 1 { "Added to the queue".into() } else { format!("Added {n} songs to the queue") };
        self.save_queue();
    }

    /// Songs whose path was not in the library before the scan (`known`) go into the queue ABOVE the playing song.
    /// Not on the first scan (empty library), not with an empty queue, songs already queued are skipped.
    /// Nothing playing: appended at the end.
    fn queue_add_new(&mut self, known: &std::collections::HashSet<String>) {
        if known.is_empty() || self.queue.is_empty() {
            return;
        }
        let mut have: std::collections::HashSet<String> = self.queue.iter().map(|s| s.path.clone()).collect();
        let add: Vec<Arc<Song>> = self.songs.iter().filter(|s| !known.contains(&s.path) && have.insert(s.path.clone())).cloned().collect();
        if add.is_empty() {
            return;
        }
        let n = add.len();
        match self.cur.filter(|&c| c < self.queue.len()) {
            Some(c) => {
                // insert at the playing song's index: the new songs sit right above it, the playing song moves down by n
                let tail = self.queue.split_off(c);
                self.queue.extend(add);
                self.queue.extend(tail);
                self.cur = Some(c + n);
            }
            None => self.queue.extend(add),
        }
        self.status = if n == 1 { "Added 1 new song to the queue".into() } else { format!("Added {n} new songs to the queue") };
        self.save_queue();
    }

    /// Show in queue (player bar button left of Show in Directory tab): queue pane on (phone: queue view), queue search cleared,
    /// playing song scrolled to the middle and its row flashed (same flash as Show in Directory).
    fn show_in_queue(&mut self) {
        if self.cur.and_then(|i| self.queue.get(i)).is_none() {
            self.say("Play a song first");
            return;
        }
        self.q_search.clear();
        if self.is_phone {
            self.pview = 2;
        }
        self.ly_set_pane(false);
        self.q_center = true;
        self.show_q = true;
    }

    /// Open file location / open folder(s) / Show in Directory tab (HTML 3987: clear the search, Linear mode, open the song's folder,
    /// scroll the song to the middle and flash its row).
    fn loc_action(&mut self, ctx: &egui::Context, kind: u8, path: &str) {
        match kind {
            3 => {
                // Open file location: Explorer with the file selected (other systems: the folder)
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn();
                }
                #[cfg(not(windows))]
                if let Some(d) = Path::new(path).parent() {
                    let _ = std::process::Command::new("xdg-open").arg(d).spawn();
                }
            }
            6 => {
                // several folders (album / artist / genre / playlist): open each, at most 5 windows
                let ds: Vec<&str> = path.split('\n').filter(|d| !d.is_empty()).collect();
                for d in ds.iter().take(5) {
                    self.loc_action(ctx, 4, d);
                }
                if ds.len() > 5 {
                    self.status = format!("Opened 5 of {} folders", ds.len());
                }
            }
            4 => {
                // Open folder in the file manager
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{path}\"")).spawn();
                }
                #[cfg(not(windows))]
                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
            }
            _ => {
                let Some(i) = self.songs.iter().position(|s| s.path == path) else { return };
                let dir = self.sdir[i].clone();
                self.search.clear();
                self.set_tab(Tab::Dir);
                self.dir_mode = DirMode::Linear;
                self.put("dirmode", "linear");
                self.navigate(Some(dir));
                self.show_path = Some(path.to_string());
            }
        }
    }

    /// Reorder the queue; the playing song stays the playing song and is brought back into view.
    fn queue_sort(&mut self) {
        let Some(by) = self.q_sort else { return };
        let order = qsort::order(&self.queue, by, self.q_sort_desc, &self.stats, &self.added);
        self.cur = self.cur.and_then(|c| order.iter().position(|&i| i == c));
        self.queue = order.into_iter().map(|i| self.queue[i].clone()).collect();
        self.q_sel_last = None;
        self.q_drag = None;
        self.q_prev = None; // centre the playing song again
        self.save_queue();
    }

    fn save_queue(&self) {
        let paths: Vec<&str> = self.queue.iter().map(|s| s.path.as_str()).collect();
        self.put("queue", &paths.join("\n"));
        self.save_cur();
    }

    fn save_cur(&self) {
        let p = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.as_str()).unwrap_or("");
        self.put("queue_cur", p);
    }

    fn save_pos(&self) {
        if let (Some(e), Some(_)) = (&self.engine, self.cur) {
            self.put("queue_pos", &e.position().to_string());
        }
    }

    /// Brings back the queue, the current song and its position (paused) from the last run.
    fn restore_queue(&mut self) {
        let Some(saved) = db::get_setting(&self.db, "queue") else { return };
        let by_path: HashMap<&str, &Arc<Song>> = self.songs.iter().map(|s| (s.path.as_str(), s)).collect();
        let q: Vec<Arc<Song>> = saved.split('\n').filter_map(|p| by_path.get(p).map(|s| (*s).clone())).collect();
        let cur_path = db::get_setting(&self.db, "queue_cur").unwrap_or_default();
        let pos: f64 = db::get_setting(&self.db, "queue_pos").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        self.queue = q;
        if let Some(i) = self.queue.iter().position(|s| s.path == cur_path) {
            if let Some(e) = &self.engine {
                e.load(&cur_path, pos, false);
                self.cur = Some(i);
            }
        }
    }

    fn add_folder_dialog(&mut self, ctx: &egui::Context) {
        let mut dlg = rfd::FileDialog::new();
        // open where the last folder was picked
        let start = db::get_setting(&self.db, "last_dir").or_else(|| self.folders.last().cloned());
        if let Some(d) = start.filter(|d| std::path::Path::new(d).is_dir()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_folder() {
            let p = p.to_string_lossy().into_owned();
            self.put("last_dir", &p);
            db::add_folder(&self.db, &p);
            self.folders = db::folders(&self.db);
            self.start_scan(ctx, false);
        }
    }

    /// Asks for the program that opens "Open album art" (e.g. JPEGView.exe); Cancel keeps the old one.
    fn pick_viewer(&mut self) {
        let mut dlg = rfd::FileDialog::new().add_filter("Program", &["exe"]);
        if let Some(d) = Path::new(&self.viewer).parent().filter(|d| d.is_dir()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_file() {
            self.viewer = p.to_string_lossy().into_owned();
            self.put("viewer_path", &self.viewer);
            self.say(&format!("Album art opens in {}", p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        }
    }

    fn queue_play_next(&mut self, s: Arc<Song>) {
        self.queue_play_next_many(vec![s]);
    }

    fn queue_move(&mut self, from: usize, to: usize) {
        if from >= self.queue.len() || to >= self.queue.len() || from == to {
            return;
        }
        let item = self.queue.remove(from);
        self.queue.insert(to, item);
        self.q_sel_last = None;
        if let Some(c) = self.cur {
            self.cur = Some(if c == from {
                to
            } else {
                let mut c2 = c;
                if from < c2 {
                    c2 -= 1;
                }
                if to <= c2 {
                    c2 += 1;
                }
                c2
            });
        }
        // the playing row only changed place: keep the scroll position (HTML moveQueueItem)
        if self.q_prev.is_some() {
            self.q_prev = self.cur;
        }
        let msg = format!("Moved to position {}", to + 1);
        self.status = msg.clone();
        self.flash = Some((Instant::now(), msg));
        self.flash_ms = 3500;
        self.save_queue();
    }

    /// Removing the playing song moves on to the next one, keeping play / pause as it was.
    fn queue_remove(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        let was_cur = self.cur == Some(i);
        let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
        self.queue.remove(i);
        self.q_sel_last = None;
        if let Some(c) = self.cur {
            if i < c {
                self.cur = Some(c - 1);
            }
        }
        if was_cur {
            if self.queue.is_empty() {
                if let Some(e) = &self.engine {
                    e.stop();
                }
                self.cur = None;
            } else {
                let ni = i.min(self.queue.len() - 1);
                self.play_index_ex(ni, playing);
            }
        }
        self.save_queue();
    }

    /// `was` = queued songs the library had before a scan. Drops those the scan removed because the file is deleted, the playing
    /// one too (playback moves on to the next song). Everything under a music folder that cannot be reached (unplugged drive) stays.
    /// The file checks run on a worker (R96): each music folder is looked at once, an unplugged network drive never freezes the UI.
    /// `queue_drop_poll` applies the answer.
    fn queue_drop_deleted(&mut self, was: Vec<String>) {
        let cand: Vec<String> = {
            let now: std::collections::HashSet<&str> = self.songs.iter().map(|s| s.path.as_str()).collect();
            was.into_iter().filter(|p| !now.contains(p.as_str())).collect()
        };
        if cand.is_empty() {
            return;
        }
        let folders = self.folders.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        *QDROP_RX.lock().unwrap() = Some(rx); // a newer scan replaces an answer that is still pending
        std::thread::spawn(move || {
            let roots: Vec<(&String, bool)> = folders.iter().map(|f| (f, Path::new(f).is_dir())).collect();
            let gone: std::collections::HashSet<String> = cand
                .into_iter()
                .filter(|p| !Path::new(p).exists())
                .filter(|p| roots.iter().any(|(f, ok)| *ok && Path::new(p).starts_with(f)))
                .collect();
            let _ = tx.send(gone);
        });
    }

    /// Once per frame: takes the answer of `queue_drop_deleted` and removes those songs from the queue.
    fn queue_drop_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = QDROP_RX.lock().unwrap().take() else { return };
        match rx.try_recv() {
            Ok(gone) => self.queue_remove_set(&gone),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                *QDROP_RX.lock().unwrap() = Some(rx);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Err(_) => {}
        }
    }

    /// Runs the choice of `cur_menu` for the song at `path`.
    fn cur_menu_act(&mut self, ctx: &egui::Context, act: Option<u8>, path: &str) {
        match act {
            Some(0) => self.toggle_pin(&format!("t:{path}")),
            Some(1) => self.toggle_fav(path),
            Some(4) => self.loc_action(ctx, 3, path),
            Some(6) => self.details_open(path),
            Some(8) => self.art_open(ctx, path),
            Some(9) => self.taged_open(ctx, vec![path.to_string()]),
            Some(7) => {
                // same as the W key: lyrics pane on / off (phone: open the right pane view)
                let lyrics = if self.is_phone { !(self.pview == 2 && self.ly.shown) } else { !self.ly.shown };
                if self.is_phone {
                    self.pview = 2;
                }
                self.ly_set_pane(lyrics);
            }
            Some(a @ (3 | 5)) => match crate::art::cover_bytes(path) {
                // HTML: the album art opens in a new tab; here it opens in the default image viewer
                Some(b) => {
                    let ext = if b.starts_with(&[0x89, 0x50]) { "png" } else if b.starts_with(b"GIF") { "gif" } else if b.starts_with(b"RIFF") { "webp" } else { "jpg" };
                    for old in ["png", "gif", "webp", "jpg"].iter().filter(|e| **e != ext) {
                        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("rsmus_cover.{old}"))); // one cover file at most is left in the temp folder
                    }
                    let f = std::env::temp_dir().join(format!("rsmus_cover.{ext}"));
                    if std::fs::write(&f, &b).is_ok() {
                        if a == 5 {
                            // "Open album art with...": a program chosen now, for this time only (the saved viewer stays)
                            if let Some(v) = rfd::FileDialog::new().add_filter("Program", &["exe"]).pick_file() {
                                let _ = std::process::Command::new(v).arg(&f).spawn();
                            }
                        } else {
                            open_image(&f, &self.viewer);
                        }
                    }
                }
                None => self.say("This song has no album art"),
            },
            _ => {}
        }
    }

    /// HTML qSelSet: enter / leave select mode (leaving clears the ticks).
    fn q_sel_set(&mut self, on: bool) {
        self.q_sel_mode = on;
        if !on {
            self.q_sel.clear();
            self.q_sel_last = None;
        }
    }

    /// HTML qToggle: tick / untick row `j`; with `range` every row between the last ticked row and `j` gets the new state.
    fn q_toggle(&mut self, j: usize, range: bool) {
        let Some(t) = self.queue.get(j).cloned() else { return };
        if range {
            if let Some(l) = self.q_sel_last.filter(|l| *l < self.queue.len()) {
                let on = !self.q_sel.contains(&t.path);
                for k in l.min(j)..=l.max(j) {
                    let pk = self.queue[k].path.clone();
                    if on {
                        self.q_sel.insert(pk);
                    } else {
                        self.q_sel.remove(&pk);
                    }
                }
                self.q_sel_last = Some(j);
                return;
            }
        }
        if !self.q_sel.remove(&t.path) {
            self.q_sel.insert(t.path.clone());
        }
        self.q_sel_last = Some(j);
    }

    /// HTML removeManyFromQueue: if the playing song goes, the next song that stays takes over (else the one before it).
    fn queue_remove_set(&mut self, set: &std::collections::HashSet<String>) {
        if set.is_empty() || self.queue.is_empty() {
            return;
        }
        let n0 = self.queue.len();
        let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
        let cur_path = self.cur.and_then(|c| self.queue.get(c)).map(|s| s.path.clone());
        let cur_gone = cur_path.as_ref().is_some_and(|p| set.contains(p));
        let mut succ: Option<String> = None;
        if cur_gone {
            let c = self.cur.unwrap_or(0);
            succ = self.queue.iter().skip(c + 1).find(|s| !set.contains(&s.path)).map(|s| s.path.clone());
            if succ.is_none() {
                succ = self.queue.iter().take(c).rev().find(|s| !set.contains(&s.path)).map(|s| s.path.clone());
            }
        }
        self.queue.retain(|s| !set.contains(&s.path));
        self.q_sel_last = None;
        self.hist.retain(|p| !set.contains(p));
        self.q_sel.retain(|p| !set.contains(p));
        let removed = n0 - self.queue.len();
        if cur_gone {
            self.cur = None;
            match succ.and_then(|sp| self.queue.iter().position(|s| s.path == sp)) {
                Some(k) => self.play_index_ex(k, playing),
                None => {
                    if let Some(e) = &self.engine {
                        e.stop();
                    }
                }
            }
        } else {
            self.cur = cur_path.and_then(|p| self.queue.iter().position(|s| s.path == p));
        }
        self.say(&format!("Removed {} song{} from the queue", thousands(removed), if removed == 1 { "" } else { "s" }));
        self.save_queue();
    }

    /// Clear queue keeps the playing song.
    fn queue_clear(&mut self) {
        let keep = self.cur.and_then(|c| self.queue.get(c)).cloned();
        self.queue.clear();
        self.q_sel_last = None;
        self.cur = None;
        if let Some(k) = keep {
            self.queue.push(k);
            self.cur = Some(0);
        }
        self.save_queue();
    }

    /// Shuffle: a random other row, picked once and kept until the song changes (the preload needs it early).
    fn shuffle_pick(&mut self, c: usize) -> usize {
        let n = self.queue.len();
        let kept = self.shuf_next.as_ref().and_then(|p| self.queue.iter().position(|s| &s.path == p)).filter(|&i| i != c);
        if let Some(i) = kept {
            return i;
        }
        let mut r = (self.rand() % n as u64) as usize;
        if r == c {
            r = (r + 1) % n;
        }
        self.shuf_next = Some(self.queue[r].path.clone());
        r
    }

    /// The row that follows when the playing song ends by itself (None = playback stops there).
    fn auto_next(&mut self) -> Option<usize> {
        let n = self.queue.len();
        let c = self.cur.filter(|&c| c < n)?;
        if self.repeat == Repeat::One {
            Some(c)
        } else if self.shuffle && n > 1 {
            Some(self.shuffle_pick(c))
        } else if c + 1 < n {
            Some(c + 1)
        } else if self.repeat == Repeat::All {
            Some(0)
        } else {
            None
        }
    }

    /// The engine went on into the preloaded song by itself: show it.
    fn advanced(&mut self, path: &str) {
        let expect = self.auto_next().filter(|&i| self.queue[i].path == path);
        match expect.or_else(|| self.queue.iter().position(|s| s.path == path)) {
            Some(i) => self.now_playing(i),
            None => self.next(true), // it left the queue at the last moment
        }
    }

    /// Names the next song to the engine once the playing one is 2 s in, and again whenever it changes (queue edit, shuffle, repeat).
    fn preload_tick(&mut self) {
        if self.cur.is_none() {
            self.pre_sent = None;
            return;
        }
        if self.pre_sent.is_none() && !self.engine.as_ref().is_some_and(|e| e.is_playing() && e.position() >= 2.0) {
            return;
        }
        let next = self.auto_next();
        let want = next.map(|i| self.queue[i].path.clone());
        if self.pre_sent.as_ref() != Some(&want) {
            if let Some(e) = &self.engine {
                e.preload(want.as_deref());
            }
            // the cover of the next song is made now (also with shuffle), so it is ready when the song starts:
            // a first play used to show the blurry 96 px thumbnail until the big picture was read and decoded
            if let Some(i) = next {
                let _ = art_of(&self.art, &self.queue[i], true);
            }
            self.pre_sent = Some(want);
        }
        // the previous song's cover too, once the next song's is done (Prev after a short play)
        if let (Some(i), Some(c)) = (next, self.cur) {
            if c > 0 && self.pre_prev.as_deref() != Some(self.queue[c - 1].path.as_str()) {
                let (n, p) = (&self.queue[i], &self.queue[c - 1]);
                let dir_of = |s: &Arc<Song>| Path::new(&s.path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                if self.art.settled(&n.path, &dir_of(n), &n.album, n.piclen) {
                    self.art.hover(&p.path, &dir_of(p), &p.album, p.piclen);
                    self.pre_prev = Some(p.path.clone());
                }
            }
        }
    }

    /// Hover preload: a double click is nearly always preceded by the pointer resting on the row, long enough to read the cover.
    /// The cover (640 px) is asked for after the pointer has rested on one row for `HOVER_DWELL` s, so scrolling under a parked pointer
    /// asks for nothing. A folder / group row asks for the song that would play first. The keyboard-focused row counts like a hovered one.
    fn hover_preload(&mut self, ctx: &egui::Context, now: f64, t: Option<HovTarget>) {
        const HOVER_DWELL: f64 = 0.15;
        let id = match &t {
            None => None,
            Some(HovTarget::Song(s)) => Some(s.path.clone()),
            Some(HovTarget::Row(ri)) => match self.rows.get(*ri) {
                Some(Row::Song(si)) => self.songs.get(*si).map(|s| s.path.clone()),
                Some(Row::Folder(f)) => Some(format!("\0{}", f.path)),
                _ => None,
            },
        };
        if id != self.hov_id {
            self.hov_id = id.clone();
            self.hov_since = now;
        }
        let Some(id) = id else { return };
        if self.hov_sent.as_deref() == Some(id.as_str()) {
            return;
        }
        let wait = HOVER_DWELL - (now - self.hov_since);
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_millis((wait * 1000.0) as u64 + 10));
            return;
        }
        let song: Option<Arc<Song>> = match t {
            Some(HovTarget::Song(s)) => Some(s),
            Some(HovTarget::Row(ri)) => match &self.rows[ri] {
                Row::Song(si) => Some(self.songs[*si].clone()),
                Row::Folder(f) => {
                    let rk = if self.full_on() || self.tab == Tab::Pinned { self.full_kind.get(&ri).copied() } else { self.tab.grouped().then_some(self.tab) };
                    let list = match rk {
                        Some(k) => self.group_songs(k, &f.path),
                        None => self.folder_songs(&f.path, f.recursive),
                    };
                    list.first().cloned()
                }
                _ => None,
            },
            None => None,
        };
        self.hov_sent = Some(id);
        if let Some(s) = song {
            let dir = Path::new(&s.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            self.art.hover(&s.path, &dir, &s.album, s.piclen);
        }
    }

    /// HTML `next(auto)`: a song that ends by itself on the last row stops (the song stays selected, paused at its start);
    /// the Next button / mouse forward button wraps to the first song.
    fn next(&mut self, auto: bool) {
        let n = self.queue.len();
        let Some(c) = self.cur else { return };
        if n == 0 {
            return;
        }
        if auto && self.repeat == Repeat::One {
            return self.play_index(c);
        }
        let nx = if self.shuffle && n > 1 {
            Some(self.shuffle_pick(c))
        } else if c + 1 < n {
            Some(c + 1)
        } else if self.repeat == Repeat::All || !auto {
            Some(0)
        } else {
            None
        };
        match nx {
            Some(i) => self.play_index(i),
            None => self.play_index_ex(c, false),
        }
    }

    /// HTML `prev()`: past 3 s restart; else back through the history (songs still in the queue); else the row above, wrapping to the last.
    fn prev(&mut self) {
        let Some(c) = self.cur else { return };
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        if self.engine.as_ref().is_some_and(|e| e.position() > 3.0) {
            return self.play_index(c);
        }
        let cur_path = self.queue[c].path.clone();
        let mut target = None;
        while let Some(h) = self.hist.pop() {
            if h != cur_path {
                if let Some(i) = self.queue.iter().position(|s| s.path == h) {
                    target = Some(i);
                    break;
                }
            }
        }
        let i = target.unwrap_or((c + n - 1) % n);
        self.play_index(i);
        if self.hist.last() == Some(&cur_path) {
            self.hist.pop(); // going back must not put the song we left on the history
        }
    }

    fn toggle_play(&mut self) {
        if let Some(e) = &self.engine {
            if self.cur.is_some() {
                e.set_playing(!e.is_playing());
            } else if let Some(ri) = self.rows.iter().position(|r| matches!(r, Row::Song(_))) {
                self.play_from_rows(ri);
            }
        }
    }

    /// Phone player bar (HTML max-width 859: 169 px = padding 14/20/18, seek 40, times 15, controls row 72).
    fn bar_panel_phone(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32) {
        egui::Panel::bottom("player").exact_size(169.0).frame(egui::Frame::NONE).show(ui, |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, egui::Color32::from_gray(18)); // var(--panel)
            self.bar_rect = full;
            let top = full.top();
            let none = egui::Color32::TRANSPARENT;
            let ink = MUTED;
            let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
            let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
            let dur = cur_song.as_ref().map_or(0.0, |s| if s.dur > 0.0 { s.dur as f64 } else { self.engine.as_ref().and_then(|e| e.duration(&s.path)).unwrap_or(0.0) });
            let pos = self.engine.as_ref().map_or(0.0, |e| e.position()).min(dur.max(0.0));
            let held = self.seek_to.filter(|(t, at)| at.elapsed() < Duration::from_millis(1200) && (pos - t).abs() > 1.5).map(|(t, _)| t);
            let shown = self.seeking.or(held).unwrap_or(pos);

            // seek canvas #sqw: full width inside the 20 px padding, 40 px high; times under it (12.8 px)
            let sr = egui::Rect::from_min_max(egui::pos2(full.left() + 20.0, top + 14.0), egui::pos2(full.right() - 20.0, top + 54.0));
            self.seek_rect = sr;
            let frac = if dur > 0.0 { (shown / dur) as f32 } else { 0.0 };
            let (nv, done, wavy) = self.sqw.ui(ui, sr, frac, dur > 0.0, playing, self.seeking.is_some(), now * 1000.0, ac);
            if wavy {
                rp(&ctx);
            }
            if let Some(v) = nv {
                self.seeking = Some(v as f64 * dur);
            }
            if done {
                if let (Some(e), Some(t)) = (&self.engine, self.seeking.take()) {
                    e.seek(t);
                    self.seek_to = Some((t, Instant::now()));
                }
            }
            let ty = top + 63.5;
            ui.painter().text(egui::pos2(sr.left(), ty), egui::Align2::LEFT_CENTER, fmt_time(shown), egui::FontId::proportional(12.8), MUTED);
            ui.painter().text(egui::pos2(sr.right(), ty), egui::Align2::RIGHT_CENTER, fmt_time(dur), egui::FontId::proportional(12.8), MUTED);

            // controls: grid 1fr 1fr 1fr 72px 1fr 1fr 1fr, the Library button (52) is the last track
            let x0 = full.left() + 20.0;
            let inner = full.width() - 40.0;
            let mut trk = ((inner - 72.0) / 6.0).max(0.0);
            let mut lw = trk;
            if trk < 52.0 {
                lw = 52.0;
                trk = ((inner - 72.0 - 52.0) / 5.0).max(0.0);
            } else if trk > PHONE_TRK_MAX {
                // wide phone layout (e.g. a 1080 px portrait monitor): keep the buttons close together, centred
                trk = PHONE_TRK_MAX;
                lw = PHONE_TRK_MAX;
            }
            let x0 = x0 + (inner - (trk * 5.0 + lw + 72.0)) / 2.0;
            let cy = top + 115.0;
            let cx = [x0 + trk * 0.5, x0 + trk * 1.5, x0 + trk * 2.5, x0 + trk * 3.0 + 36.0, x0 + trk * 3.0 + 72.0 + trk * 0.5, x0 + trk * 3.0 + 72.0 + trk * 1.5, x0 + trk * 3.0 + 72.0 + trk * 2.0 + lw * 0.5];
            let at = |i: usize| egui::pos2(cx[i], cy);

            let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
            let vb = icon_at_sz(ui, at(0), 40.0, 22.0, vicon, false, none, if self.mv_open { egui::Color32::WHITE } else { ink }, "Volume");
            self.mvb_rect = egui::Rect::from_center_size(at(0), egui::vec2(40.0, 40.0));
            if vb.clicked() {
                self.mv_open = !self.mv_open;
            }
            if icon_at_sz(ui, at(1), 40.0, 22.0, "svg:shuf", false, none, if self.shuffle { ac } else { ink }, "Shuffle").clicked() {
                self.shuffle = !self.shuffle;
                self.put("shuffle", if self.shuffle { "1" } else { "0" });
            }
            if icon_at_sz(ui, at(2), 40.0, 26.0, "svg:prev", true, none, ink, "Previous").clicked() {
                self.prev();
            }
            let (pfs, pfb) = self.play_fx.update(playing, ui.input(|i| i.time));
            if pfb {
                rp(ui.ctx());
            }
            if icon_at_sz(ui, at(3), 72.0 * pfs, 34.0 * pfs, if playing { "svg:pause" } else { "svg:play" }, true, egui::Color32::WHITE, egui::Color32::BLACK, "Play / pause").clicked() {
                self.toggle_play();
            }
            if icon_at_sz(ui, at(4), 40.0, 26.0, "svg:next", true, none, ink, "Next").clicked() {
                self.next(false);
            }
            let (ricon, rink) = match self.repeat {
                Repeat::Off => ("svg:rep", ink),
                Repeat::All => ("svg:rep", ac),
                Repeat::One => ("svg:rep1", ac),
            };
            if icon_at_sz(ui, at(5), 40.0, 22.0, ricon, false, none, rink, "Repeat").clicked() {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.put("repeat", match self.repeat { Repeat::Off => "off", Repeat::All => "all", Repeat::One => "one" });
            }
            if self.shuffle {
                ui.painter().circle_filled(egui::pos2(cx[1], cy + 18.0), 2.0, ac);
            }
            if self.repeat != Repeat::Off {
                ui.painter().circle_filled(egui::pos2(cx[5], cy + 18.0), 2.0, ac);
            }
            // Library button (Player button while the library shows)
            let in_list = self.pview == 0;
            if icon_at_sz(ui, at(6), 52.0, 24.0, if in_list { "svg:noteC" } else { "svg:lib" }, false, none, ink, if in_list { "Player" } else { "Library" }).clicked() {
                self.pview = if in_list { 1 } else { 0 };
            }
        });
    }

    /// Phone only: round 36 px navigation buttons (#mqueue) and the volume pop-up (#mvp).
    fn phone_overlay(&mut self, ctx: &egui::Context, ac: egui::Color32) {
        let sr = ctx.content_rect();
        // Queue (player view) / Player (queue view): top left, 14 / 10
        if self.pview != 0 {
            let to_player = self.pview == 2;
            let area = egui::Area::new(egui::Id::new("m_queue")).order(egui::Order::Foreground).fixed_pos(egui::pos2(sr.left() + 14.0, 10.0)).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_black_alpha(115));
                if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_white_alpha(22));
                }
                icons::paint(ui.painter(), r.center(), 18.0, if to_player { "noteC" } else { "queue" }, egui::Color32::WHITE);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if to_player { "Player" } else { "Queue" })
            });
            if area.inner.clicked() {
                self.pview = if to_player { 1 } else { 2 };
                if !to_player {
                    self.ly_set_pane(false);
                }
            }
        }
        // Lyrics (player view) / Player (lyrics view): top right, left of the window buttons (HTML #mlyr)
        if self.pview == 1 || (self.pview == 2 && self.ly.shown) {
            let to_player = self.pview == 2;
            let area = egui::Area::new(egui::Id::new("m_lyr")).order(egui::Order::Foreground).fixed_pos(egui::pos2(sr.right() - WIN_BTNS_W - 8.0 - 36.0, 10.0)).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_black_alpha(115));
                if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 18.0, egui::Color32::from_white_alpha(22));
                }
                icons::paint(ui.painter(), r.center(), 18.0, if to_player { "noteC" } else { "lyr" }, egui::Color32::WHITE);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if to_player { "Player" } else { "Lyrics" })
            });
            if area.inner.clicked() {
                if to_player {
                    self.pview = 1;
                } else {
                    self.pview = 2;
                    self.ly_set_pane(true);
                }
            }
        }
        // volume pop-up: left/right 16, max 460, 10 px above the bar, padding 10 16, radius 32, #282828
        if self.mv_open {
            let w = (sr.width() - 32.0).clamp(160.0, 460.0);
            let h = 60.0;
            let pos = egui::pos2(sr.center().x - w / 2.0, self.bar_rect.top() - 10.0 - h);
            let area = egui::Area::new(egui::Id::new("mvp")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                ui.painter().add(egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(140) }.as_shape(rect, 32.0));
                ui.painter().rect_filled(rect, 32.0, egui::Color32::from_gray(40));
                let mc = egui::pos2(rect.left() + 16.0 + 20.0, rect.center().y);
                let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
                let mut vol_new: Option<f32> = None;
                if icon_at_sz(ui, mc, 40.0, 20.0, vicon, false, egui::Color32::TRANSPARENT, MUTED, if self.volume > 0.0 { "Mute" } else { "Unmute" }).clicked() {
                    if self.volume > 0.0 {
                        self.vol_before = self.volume;
                        vol_new = Some(0.0);
                    } else {
                        vol_new = Some(self.vol_before.max(0.1));
                    }
                }
                let nw = 36.0;
                ui.painter().text(egui::pos2(rect.right() - 16.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{}%", (self.volume * 100.0).round() as i32), bold(13.6), egui::Color32::WHITE);
                let (sx0, sx1) = (mc.x + 20.0 + 12.0, rect.right() - 16.0 - nw - 12.0);
                let hit = egui::Rect::from_min_max(egui::pos2(sx0 - 3.0, rect.center().y - 20.0), egui::pos2(sx1 + 3.0, rect.center().y + 20.0));
                let resp = ui.interact(hit, egui::Id::new("mvol"), egui::Sense::click_and_drag());
                if resp.dragged() || resp.drag_started() || resp.clicked() {
                    if let Some(pp) = resp.interact_pointer_pos() {
                        vol_new = Some(((pp.x - sx0 - 3.0) / (sx1 - sx0 - 6.0)).clamp(0.0, 1.0));
                    }
                }
                if let Some(v) = vol_new {
                    self.volume = v;
                    if v > 0.0 {
                        self.vol_before = v;
                    }
                    if let Some(e) = &self.engine {
                        e.set_volume(v);
                    }
                    self.put_volume(v);
                }
                // track 16 px, accent fill, rest #4d4d4d; thumb 6 x 36 with a 4 px ring in the pop-up colour
                let track = egui::Rect::from_center_size(egui::pos2((sx0 + sx1) / 2.0, rect.center().y), egui::vec2(sx1 - sx0, 16.0));
                ui.painter().rect_filled(track, 8.0, egui::Color32::from_gray(77));
                let tx = sx0 + 3.0 + (sx1 - sx0 - 6.0) * self.volume.clamp(0.0, 1.0);
                let fill = egui::Rect::from_min_max(track.min, egui::pos2(tx, track.max.y));
                ui.painter().rect_filled(fill, 8.0, ac);
                let thumb = egui::Rect::from_center_size(egui::pos2(tx, rect.center().y), egui::vec2(6.0, 36.0));
                ui.painter().rect_filled(thumb.expand(4.0), 7.0, egui::Color32::from_gray(40));
                ui.painter().rect_filled(thumb, 3.0, egui::Color32::WHITE);
                rect
            });
            let r = area.inner;
            let (pressed, pp) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
            if pressed {
                if let Some(pp) = pp {
                    if !r.contains(pp) && !self.mvb_rect.contains(pp) {
                        self.mv_open = false;
                    }
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.mv_open = false;
            }
        }
    }

    /// Desktop player bar (94 px).
    fn bar_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64, ac: egui::Color32, bar_col: egui::Color32) {
        egui::Panel::bottom("player").exact_size(94.0).frame(egui::Frame::NONE).show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, bar_col);
            let cur_song = self.cur.and_then(|i| self.queue.get(i)).cloned();
            let full = ui.max_rect();
            self.bar_rect = full;
            let (cx, top) = (full.center().x, full.top());
            let none = egui::Color32::TRANSPARENT;
            let ink = MUTED;
            let weak = MUTED;
            let playing = self.engine.as_ref().is_some_and(|e| e.is_playing());
            let dur = cur_song.as_ref().map_or(0.0, |s| if s.dur > 0.0 { s.dur as f64 } else { self.engine.as_ref().and_then(|e| e.duration(&s.path)).unwrap_or(0.0) });
            let pos = self.engine.as_ref().map_or(0.0, |e| e.position()).min(dur.max(0.0));
            let held = self.seek_to.filter(|(t, at)| at.elapsed() < Duration::from_millis(1200) && (pos - t).abs() > 1.5).map(|(t, _)| t);
            let shown = self.seeking.or(held).unwrap_or(pos);

            // left: cover and titles
            let lr = egui::Rect::from_min_size(egui::pos2(full.left() + 12.0, top + 19.0), egui::vec2(56.0, 56.0));
            ui.painter().rect_filled(lr, 4.0, egui::Color32::from_gray(38));
            if let Some(s) = &cur_song {
                if let Some(t) = art_of(&self.art, s, false) {
                    egui::Image::new((t.id(), lr.size())).corner_radius(4.0).paint_at(ui, lr);
                }
            }
            let tx = lr.right() + 12.0;
            // HTML #bar grid 1fr 2fr 1fr, padding 12, gap 12: the title may use the left column only, then it ends with an ellipsis
            let fr = (full.width() - 48.0) / 4.0;
            let clip = egui::Rect::from_min_max(egui::pos2(tx, top), egui::pos2((full.left() + 12.0 + fr).max(tx + 40.0), top + 94.0));
            let p = ui.painter().with_clip_rect(clip);
            match &cur_song {
                Some(s) => {
                    let g = lay_ell(&p, &crate::trans::shown(&s.title), &semibold(16.0), egui::Color32::WHITE, clip.width());
                    p.galley(egui::pos2(tx, lr.center().y - 7.5 - g.size().y / 2.0), g, egui::Color32::WHITE);
                }
                None => {
                    p.text(egui::pos2(tx, lr.center().y), egui::Align2::LEFT_CENTER, "Nothing playing", egui::FontId::proportional(14.0), weak);
                }
            }

            // right-click on the song in the bar: the same menu (HTML #mini contextmenu)
            if let Some(s) = cur_song.as_ref() {
                let mr = egui::Rect::from_min_max(lr.min, egui::pos2(clip.right(), lr.bottom()));
                let mini = ui.interact(mr, ui.make_persistent_id("mini_ctx"), egui::Sense::click());
                let pinned = self.pins.contains(&format!("t:{}", s.path));
                let fav = self.favs.contains(&s.path);
                let has_art = art_of(&self.art, s, false).is_some();
                let mut act: Option<u8> = None;
                mini.context_menu(|ui| act = cur_menu(ui, pinned, fav, has_art));
                if act.is_some() {
                    let path = s.path.clone();
                    self.cur_menu_act(ctx, act, &path);
                }
                // artist / album links (HTML #ms): after the song's hit area so they get the click
                if let Some((t, n)) = tag_line(ui, "ms_tag", s, egui::pos2(tx, lr.center().y + 10.0), egui::FontId::proportional(12.8), weak, clip, true) {
                    self.open_tag(t, &n, now);
                }
            }

            // centre: transport buttons and seek bar
            let by = top + 34.0; // HTML: 44 buttons at y12, play 48 at y10 -> centre 34
            if icon_at(ui, egui::pos2(cx - 126.0, by), 44.0, "svg:shuf", false, none, if self.shuffle { ac } else { ink }, "Shuffle").clicked() {
                self.shuffle = !self.shuffle;
                self.put("shuffle", if self.shuffle { "1" } else { "0" });
            }
            if icon_at(ui, egui::pos2(cx - 64.0, by), 44.0, "svg:prev", true, none, ink, "Previous (P)").clicked() {
                self.prev();
            }
            let (pfs, pfb) = self.play_fx.update(playing, ui.input(|i| i.time));
            if pfb {
                rp(ui.ctx());
            }
            if icon_at_sz(ui, egui::pos2(cx, by), 48.0 * pfs, 26.0 * pfs, if playing { "svg:pause" } else { "svg:play" }, true, egui::Color32::WHITE, egui::Color32::BLACK, "Play / pause (Space)").clicked() {
                self.toggle_play();
            }
            if icon_at(ui, egui::pos2(cx + 64.0, by), 44.0, "svg:next", true, none, ink, "Next (N)").clicked() {
                self.next(false);
            }
            let (ricon, rink, rtip) = match self.repeat {
                Repeat::Off => ("svg:rep", ink, "Repeat: off"),
                Repeat::All => ("svg:rep", ac, "Repeat: all"),
                Repeat::One => ("svg:rep1", ac, "Repeat: one"),
            };
            if icon_at(ui, egui::pos2(cx + 126.0, by), 44.0, ricon, false, none, rink, rtip).clicked() {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.put("repeat", match self.repeat { Repeat::Off => "off", Repeat::All => "all", Repeat::One => "one" });
            }
            if self.shuffle {
                ui.painter().circle_filled(egui::pos2(cx - 126.0, by + 19.0), 2.0, ac);
            }
            if self.repeat != Repeat::Off {
                ui.painter().circle_filled(egui::pos2(cx + 126.0, by + 19.0), 2.0, ac);
            }
            let half = (full.width() * 0.25 - 12.0).clamp(110.0, 300.0);
            let sy = top + 74.0; // HTML #sqw y58..90
            let sr = egui::Rect::from_min_max(egui::pos2(cx - half + 34.0, sy - 16.0), egui::pos2(cx + half - 34.0, sy + 16.0)); // #sqw 32 px high
            ui.painter().text(egui::pos2(cx - half, sy), egui::Align2::LEFT_CENTER, fmt_time(shown), egui::FontId::proportional(12.0), weak);
            ui.painter().text(egui::pos2(cx + half, sy), egui::Align2::RIGHT_CENTER, fmt_time(dur), egui::FontId::proportional(12.0), weak);
            let frac = if dur > 0.0 { (shown / dur) as f32 } else { 0.0 };
            self.seek_rect = sr;
            let (nv, done, wavy) = self.sqw.ui(ui, sr, frac, dur > 0.0, playing, self.seeking.is_some(), now * 1000.0, ac);
            if wavy {
                rp(&ctx);
            }
            if let Some(v) = nv {
                self.seeking = Some(v as f64 * dur);
            }
            if done {
                if let (Some(e), Some(t)) = (&self.engine, self.seeking.take()) {
                    e.seek(t);
                    self.seek_to = Some((t, Instant::now()));
                }
            }

            // right: volume
            let right = full.right() - 12.0;
            let hot = ctx.animate_bool_with_time(egui::Id::new("volp_hot"), now < self.vhud_t + 0.9, 0.15); // #volp.hot: green while it changes (.15 s)
            let volp_col = egui::Color32::from_rgb(
                (MUTED.r() as f32 + (ACCENT.r() as f32 - MUTED.r() as f32) * hot) as u8,
                (MUTED.g() as f32 + (ACCENT.g() as f32 - MUTED.g() as f32) * hot) as u8,
                (MUTED.b() as f32 + (ACCENT.b() as f32 - MUTED.b() as f32) * hot) as u8,
            );
            ui.painter().text(egui::pos2(right, top + 47.0), egui::Align2::RIGHT_CENTER, format!("{}%", (self.volume * 100.0).round() as i32), bold(12.8), volp_col);
            let sw = (fr - 235.5).clamp(40.0, 110.0); // HTML #vol: flex 1, max 110; the three buttons on its left (Show in queue, Show in Directory tab, Add to playlist) take the space first
            let vr = egui::Rect::from_min_max(egui::pos2(right - 37.5 - sw, top + 39.0), egui::pos2(right - 37.5, top + 55.0));
            let vicon = if self.volume <= 0.001 { ph::SPEAKER_X } else if self.volume < 0.5 { ph::SPEAKER_LOW } else { ph::SPEAKER_HIGH };
            if icon_at(ui, egui::pos2(vr.left() - 21.0, top + 47.0), 44.0, vicon, false, none, ink, "Mute").clicked() {
                if self.volume > 0.0 {
                    self.vol_before = self.volume;
                    self.volume = 0.0;
                } else {
                    self.volume = self.vol_before.max(0.1);
                }
                if let Some(e) = &self.engine {
                    e.set_volume(self.volume);
                }
                self.put_volume(self.volume);
            }
            // HTML #addpl (44 px button, gap 8, left of the speaker) and, to its left, "Show in Directory tab" (the exe's own button)
            let (pl_c, dir_c, q_c) = (egui::pos2(vr.left() - 64.0, top + 47.0), egui::pos2(vr.left() - 116.0, top + 47.0), egui::pos2(vr.left() - 168.0, top + 47.0));
            if icon_at(ui, q_c, 44.0, ph::QUEUE, false, none, ink, "Show in queue").clicked() {
                self.show_in_queue();
            }
            if icon_at(ui, dir_c, 44.0, ph::FOLDER, false, none, ink, "Show in Directory tab").clicked() {
                match &cur_song {
                    Some(s) => {
                        let path = s.path.clone();
                        self.loc_action(ctx, 1, &path);
                    }
                    None => self.say("Play a song first"),
                }
            }
            if icon_at(ui, pl_c, 44.0, ph::LIST_PLUS, false, none, ink, "Add to playlist").clicked() {
                match &cur_song {
                    Some(s) => self.pl_open_up(vec![s.clone()], egui::pos2(pl_c.x + 22.0, pl_c.y - 22.0 - 4.0)),
                    None => self.say("Play a song first"),
                }
            }
            let (vv, _) = bar(ui, "vol", vr, self.volume as f64, 1.0, true, ac);
            if let Some(v) = vv {
                self.volume = v as f32;
                if let Some(e) = &self.engine {
                    e.set_volume(self.volume);
                }
                self.put_volume(self.volume);
                self.vhud_t = now; // the pop-up also shows while the slider is dragged
            }
        });
    }

    fn say(&mut self, msg: &str) {
        self.status = msg.to_string();
        self.flash = Some((Instant::now(), msg.to_string()));
        self.flash_ms = 3500;
    }

    fn toggle_compact(&mut self) {
        self.compact = !self.compact;
        self.put("compact", if self.compact { "1" } else { "0" });
        self.say(if self.compact { "Compact mode: symbols" } else { "Normal mode: words" });
    }

    /// HTML effName(): file names in the Directory until the toggle is used.
    fn eff_file(&self) -> bool {
        self.name_file.unwrap_or(self.tab == Tab::Dir)
    }

    fn toggle_name_mode(&mut self) {
        let f = !self.eff_file();
        self.name_file = Some(f);
        self.put("nm", if f { "file" } else { "tag" });
        self.say(if f { "Showing file names everywhere" } else { "Showing tag titles everywhere" });
    }

    fn put(&self, k: &str, v: &str) {
        db::set_setting(&self.db, k, v);
    }

    /// Saves the volume only when it differs from the last saved value (R136): a held press or a drag without movement writes nothing.
    fn put_volume(&self, v: f32) {
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);
        if LAST.swap(v.to_bits(), std::sync::atomic::Ordering::Relaxed) != v.to_bits() {
            self.put("volume", &v.to_string());
        }
    }
}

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
            if self.engine_retry.elapsed() >= Duration::from_secs(2) {
                self.engine_retry = Instant::now();
                self.rebuild_engine();
            }
            if self.engine_lost.is_some() {
                ctx.request_repaint_after(Duration::from_secs(2));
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
