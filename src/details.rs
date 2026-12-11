// Song details dialog (Now Playing menu "Song details"): tags (read with lofty, so wav / aac show their real tags), file, audio, extras.
// Included in app.rs. Quality section (slice 2): background analysis (analyse.rs), spectrogram, verdict; only the verdict is cached (db `quality`).

struct Details {
    secs: Vec<(String, Vec<(String, String)>)>, // section title -> (label, value) rows
    path: String,
    size: u64,
    mtime: i64,
    dur: f32,              // seconds, for the progress
    declared: Option<u32>, // bitrate in the file header, kbps
    q: Quality,
    scroll: f32, // content offset in points (the dialog is taller than the window)
    load: Option<Receiver<DetBuilt>>, // file reads of `det_build`, running on a worker
}

/// Files longer than this are not analysed on their own, the user presses Analyse.
const DET_AUTO_MAX_SECS: f32 = 900.0;
const DET_SPEC_H: f32 = 140.0;

#[derive(Default)]
struct Quality {
    verdict: Option<(String, String, bool)>, // headline, detail, flag
    cached: bool,                            // verdict came from the db, no spectrogram
    tex: Option<egui::TextureHandle>,
    edge: Option<f32>,
    nyq: f32,
    run: Option<QRun>,
    err: Option<String>,
    start: bool, // start the analysis in the next details_ui frame
}

struct QRun {
    cancel: Arc<std::sync::atomic::AtomicBool>,
    progress: Arc<std::sync::atomic::AtomicU32>,
    rx: Receiver<Result<Option<crate::analyse::Report>, String>>,
}

fn q_cancel(q: &Quality) {
    if let Some(r) = &q.run {
        r.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn q_start(ctx: &egui::Context, d: &mut Details) {
    q_cancel(&d.q); // R239: a run still going is stopped, not left decoding the whole song with its result dropped
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let progress = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (tx, rx) = channel();
    let (path, secs, c, pg, ctx2) = (d.path.clone(), d.dur, cancel.clone(), progress.clone(), ctx.clone());
    std::thread::spawn(move || {
        crate::prio::set(crate::prio::Prio::Low);
        let r = crate::analyse::analyse(std::path::Path::new(&path), secs, &c, &pg);
        let _ = tx.send(r);
        ctx2.request_repaint();
    });
    d.q.err = None;
    d.q.run = Some(QRun { cancel, progress, rx });
}

/// Spek-like colour ramp: black, purple, red, orange, pale yellow.
fn det_heat(v: u8) -> [u8; 3] {
    const STOPS: [(f32, [f32; 3]); 5] = [(0.0, [0.0, 0.0, 0.0]), (0.25, [40.0, 0.0, 90.0]), (0.5, [170.0, 20.0, 90.0]), (0.75, [240.0, 140.0, 20.0]), (1.0, [255.0, 255.0, 200.0])];
    let t = v as f32 / 255.0;
    for i in 1..STOPS.len() {
        if t <= STOPS[i].0 {
            let (a, b) = (STOPS[i - 1], STOPS[i]);
            let k = (t - a.0) / (b.0 - a.0);
            return [0, 1, 2].map(|c| (a.1[c] + (b.1[c] - a.1[c]) * k) as u8);
        }
    }
    [255, 255, 200]
}

fn det_spec_image(rep: &crate::analyse::Report) -> egui::ColorImage {
    let mut px: Vec<u8> = Vec::with_capacity(rep.spec.len() * 4);
    for &v in &rep.spec {
        let c = det_heat(v);
        px.extend_from_slice(&[c[0], c[1], c[2], 255]);
    }
    egui::ColorImage::from_rgba_unmultiplied([rep.cols, crate::analyse::ROWS], &px)
}

/// `ms` since 1970 as "YYYY-MM-DD HH:MM" in the Windows time zone (daylight saving of that date). None when Windows refuses the value.
#[cfg(windows)]
fn det_date_local(ms: i64) -> Option<String> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME counts 100 ns steps since 1601-01-01
    let t = u64::try_from(ms).ok()?.checked_add(11_644_473_600_000)?.checked_mul(10_000)?;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    // SAFETY: SYSTEMTIME is plain integers (zero is valid); all pointers are live locals; a null zone is the current system zone
    let (ok, l) = unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut loc: SYSTEMTIME = std::mem::zeroed();
        let ok = FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut loc) != 0;
        (ok, loc)
    };
    ok.then(|| format!("{:04}-{:02}-{:02} {:02}:{:02}", l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute))
}

/// "YYYY-MM-DD HH:MM" local time from milliseconds since 1970; "-" for 0. Marked "UTC" when no local time is available.
fn det_date(ms: i64) -> String {
    if ms <= 0 {
        return "-".into();
    }
    #[cfg(windows)]
    {
        if let Some(s) = det_date_local(ms) {
            return s;
        }
    }
    let secs = ms / 1000;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

fn det_size(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.2} MB", b as f64 / 1048576.0)
    } else {
        format!("{:.1} KB", b as f64 / 1024.0)
    }
}

/// (resolution, real image type) read from the picture bytes; "?" when the header cannot be parsed.
fn det_img_info(data: &[u8]) -> (String, String) {
    let rd = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok();
    let kind = rd.as_ref().and_then(|r| r.format()).map(|f| format!("{f:?}").to_uppercase());
    let dim = crate::art::dims(data).ok(); // JPEG header via jpeg-decoder (image has no JPEG decoder)
    (dim.map_or("?".to_string(), |(w, h)| format!("{w} x {h} px")), kind.unwrap_or_else(|| "?".into()))
}

/// One Album art row value: "1200 x 1200 px, JPEG, 245.3 KB". `tagged` = mime type written in the tag; shown when it disagrees with the real type.
fn det_art_line(data: &[u8], tagged: Option<&str>, extra: &str) -> String {
    let (res, kind) = det_img_info(data);
    let mut k = kind.clone();
    if let Some(m) = tagged {
        let m_up = m.to_uppercase();
        if kind != "?" && !m_up.contains(&kind) && !(kind == "JPEG" && m_up.contains("JPG")) {
            k = format!("{kind} (tag says {m})");
        }
    }
    let mut out = format!("{res}, {k}, {}", det_size(data.len() as u64));
    if !extra.is_empty() {
        out.push_str(", ");
        out.push_str(extra);
    }
    out
}

/// Tag formats found in the file, with the ID3 version: "ID3v2.3 + ID3v1.1", "Vorbis comments", "MP4 ilst".
fn det_tag_format(path: &str, kinds: &[lofty::tag::TagType]) -> String {
    use lofty::tag::TagType as T;
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok();
    let mut names: Vec<String> = Vec::new();
    for k in kinds {
        let n = match k {
            T::Id3v2 => {
                let mut h = [0u8; 10];
                let ok = f.as_mut().is_some_and(|f| f.seek(SeekFrom::Start(0)).is_ok() && f.read_exact(&mut h).is_ok());
                if ok && &h[..3] == b"ID3" {
                    if h[4] != 0 { format!("ID3v2.{}.{}", h[3], h[4]) } else { format!("ID3v2.{}", h[3]) }
                } else {
                    "ID3v2".to_string()
                }
            }
            T::Id3v1 => {
                let mut t = [0u8; 128];
                let ok = f.as_mut().is_some_and(|f| f.seek(SeekFrom::End(-128)).is_ok() && f.read_exact(&mut t).is_ok());
                if ok && &t[..3] == b"TAG" && t[125] == 0 && t[126] != 0 { "ID3v1.1".to_string() } else { "ID3v1".to_string() }
            }
            T::Mp4Ilst => "MP4 ilst".to_string(),
            T::VorbisComments => "Vorbis comments".to_string(),
            T::RiffInfo => "RIFF INFO".to_string(),
            other => format!("{other:?}").to_uppercase(),
        };
        names.push(n);
    }
    if names.is_empty() { "none".to_string() } else { names.join(" + ") }
}

/// Everything `details_open` shows that needs a file read: lofty parse with cover art, folder cover file, picture sizes.
/// Runs on a worker thread (R74): a network share or a sleeping disk never stalls the UI.
fn det_build(s: &Song, path: &str, plays: u32, last: i64, added: i64) -> DetBuilt {
    use lofty::config::{ParseOptions, ParsingMode};
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::{Accessor, ItemKey};
    let mut declared: Option<u32> = None;
    let mut dur_s = s.dur;
    let p = std::path::Path::new(path);
    let nz = |v: Option<String>| v.map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| "-".into());
    let mut tags: Vec<(String, String)> = Vec::new();
    let mut audio: Vec<(String, String)> = Vec::new();
    let mut art: Vec<(String, String)> = Vec::new();
    let mut has_embedded = false;
    let mut codec = p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let opts = ParseOptions::new().read_cover_art(true).parsing_mode(ParsingMode::Relaxed);
    let rep = crate::tagread::repairs(path); // same repaired legacy-charset text as the library shows (R179)
    match lofty::probe::Probe::open(path).ok().and_then(|pr| pr.options(opts).read().ok()) {
        Some(tf) => {
            codec = format!("{:?}", tf.file_type());
            let kinds: Vec<lofty::tag::TagType> = tf.tags().iter().map(|t| t.tag_type()).collect();
            tags.push(("Tag format".into(), det_tag_format(path, &kinds)));
            let pics: Vec<&lofty::picture::Picture> = tf.tags().iter().flat_map(|t| t.pictures().iter()).collect();
            has_embedded = !pics.is_empty();
            for (i, pic) in pics.iter().take(4).enumerate() {
                let lab = if i == 0 { "Embedded".to_string() } else { format!("Embedded {}", i + 1) };
                art.push((lab, det_art_line(pic.data(), pic.mime_type().map(|m| m.as_str()), &format!("{:?}", pic.pic_type()))));
            }
            if pics.len() > 4 {
                art.push(("More".into(), format!("{} more embedded pictures", pics.len() - 4)));
            }
            if let Some(t) = tf.primary_tag().or_else(|| tf.first_tag()) {
                let n = |v: Option<u32>| v.filter(|x| *x > 0).map(|x| x.to_string());
                tags.push(("Title".into(), nz(t.title().map(|x| crate::tagread::fixed(&rep, &x)))));
                tags.push(("Artist".into(), nz(t.artist().map(|x| crate::tagread::fixed(&rep, &x)))));
                tags.push(("Album".into(), nz(t.album().map(|x| crate::tagread::fixed(&rep, &x)))));
                tags.push(("Album artist".into(), nz(t.get_string(ItemKey::AlbumArtist).map(|x| crate::tagread::fixed(&rep, x)))));
                tags.push(("Track".into(), nz(n(t.track()))));
                tags.push(("Disc".into(), nz(n(t.disk()))));
                tags.push(("Year".into(), nz(n(t.date().map(|d| d.year as u32)))));
                tags.push(("Genre".into(), nz(t.genre().map(|x| crate::tagread::fixed(&rep, &x)))));
            } else {
                tags.push(("Tags".into(), "none found in the file".into()));
            }
            let pr = tf.properties();
            let dur = pr.duration().as_secs_f64();
            if dur > 0.0 {
                dur_s = dur as f32;
            }
            declared = pr.audio_bitrate().or(pr.overall_bitrate());
            audio.push(("Duration".into(), if dur > 0.0 { fmt_time(dur) } else { "-".into() }));
            audio.push(("Sample rate".into(), pr.sample_rate().map_or("-".into(), |v| format!("{v} Hz"))));
            audio.push(("Channels".into(), pr.channels().map_or("-".into(), |v| v.to_string())));
            audio.push(("Bit depth".into(), pr.bit_depth().map_or("-".into(), |v| format!("{v} bit"))));
            audio.push(("Declared bitrate".into(), pr.audio_bitrate().or(pr.overall_bitrate()).map_or("-".into(), |v| format!("{v} kbps"))));
            if dur > 0.0 && s.size > 0 {
                audio.push(("True average".into(), format!("{:.0} kbps (file size / duration)", s.size as f64 * 8.0 / dur / 1000.0)));
            }
        }
        None => {
            tags.push(("Tags".into(), "the file could not be read".into()));
            audio.push(("Duration".into(), if s.dur > 0.0 { fmt_time(s.dur as f64) } else { "-".into() }));
        }
    }
    let folder_cover = p.parent().and_then(crate::art::find_cover);
    if let Some(cf) = &folder_cover {
        let name = cf.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        // size cap (R74): a huge or odd file is not read whole
        let big = std::fs::metadata(cf).map_or(false, |m| m.len() > 32 * 1024 * 1024);
        let line = if big {
            format!("{name}: larger than 32 MB, not read")
        } else {
            match std::fs::read(cf) {
                Ok(b) => format!("{name}: {}", det_art_line(&b, None, "")),
                Err(_) => format!("{name}: could not be read"),
            }
        };
        art.push(("Folder file".into(), line));
    }
    // same order as art.rs: the song's own embedded picture first, the folder cover only when there is none
    let used = if has_embedded { "embedded picture" } else if folder_cover.is_some() { "folder file" } else { "none" };
    art.insert(0, ("Shown in player".into(), used.into()));
    let file = vec![
        ("Name".to_string(), p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()),
        ("Folder".to_string(), p.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()),
        ("Size".to_string(), det_size(s.size)),
        ("Format".to_string(), codec),
        ("Modified".to_string(), det_date(s.mtime)),
    ];
    let extras = vec![
        ("Embedded cover".to_string(), if s.piclen > 0 { "yes".to_string() } else if s.piclen == 0 { "no".to_string() } else { "unknown".to_string() }),
        ("Lyrics (.lrc)".to_string(), if s.lrc { "found".to_string() } else { "none".to_string() }),
        ("Play count".to_string(), plays.to_string()),
        ("Last played".to_string(), det_date(last)),
        ("Added".to_string(), det_date(added)),
    ];
    DetBuilt {
    secs: vec![("Tags".into(), tags), ("Album art".into(), art), ("File".into(), file), ("Audio".into(), audio), ("Extras".into(), extras)],
    dur: dur_s,
    declared,
    }
}

struct DetBuilt {
    secs: Vec<(String, Vec<(String, String)>)>,
    dur: f32,
    declared: Option<u32>,
}

impl App {
    fn details_open(&mut self, path: &str) {
        let Some(s) = self.songs.iter().chain(self.queue.iter()).find(|s| s.path == path).cloned() else { return };
        if let Some(old) = &self.details {
            q_cancel(&old.q);
        }
        let (plays, last) = self.stats.get(path).copied().unwrap_or((0, 0));
        let added = self.added.get(path).copied().unwrap_or(0);
        // file reads run on a worker: the dialog opens at once and fills in when the thread is done
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let (s, path) = (s.clone(), path.to_string());
            std::thread::spawn(move || {
                let _ = tx.send(det_build(&s, &path, plays, last, added));
            });
        }
        let mut q = Quality::default();
        if let Some(v) = db::quality_get(&self.db, path, s.size, s.mtime) {
            q.verdict = Some(v);
            q.cached = true;
        }
        self.details = Some(Details {
            scroll: 0.0,
            secs: vec![("Tags".into(), vec![("Tags".into(), "reading the file...".into())])],
            path: path.to_string(),
            size: s.size,
            mtime: s.mtime,
            dur: s.dur,
            declared: None,
            q,
            load: Some(rx),
        });
    }

    /// Once per frame: the answer of the file reader and of the quality analysis.
    fn det_poll(&self, ctx: &egui::Context, d: &mut Details) {
        if let Some(rx) = &d.load {
            match rx.try_recv() {
                Ok(b) => {
                    d.secs = b.secs;
                    d.dur = b.dur;
                    d.declared = b.declared;
                    d.load = None;
                    // same rule as before: analyse by itself when there is no cached verdict and the file is not long
                    if d.q.verdict.is_none() && d.q.run.is_none() && d.dur <= DET_AUTO_MAX_SECS {
                        d.q.start = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(30)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    d.secs = vec![("Tags".into(), vec![("Tags".into(), "the file could not be read".into())])];
                    d.load = None;
                }
            }
        }
        if d.q.start {
            d.q.start = false;
            q_start(ctx, d);
        }
        let mut got: Option<Result<Option<crate::analyse::Report>, String>> = None;
        if let Some(run) = &d.q.run {
            match run.rx.try_recv() {
                Ok(r) => got = Some(r),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => got = Some(Err("the analysis stopped unexpectedly".into())),
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        if let Some(r) = got {
            d.q.run = None;
            match r {
                Ok(Some(rep)) => {
                    let v = crate::analyse::verdict(&rep, d.declared);
                    db::quality_put(&self.db, &d.path, d.size, d.mtime, &v.headline, &v.detail, v.flag);
                    d.q.tex = Some(ctx.load_texture("det_spec", det_spec_image(&rep), egui::TextureOptions::LINEAR));
                    d.q.edge = rep.edge;
                    d.q.nyq = rep.rate as f32 / 2.0;
                    d.q.verdict = Some((v.headline, v.detail, v.flag));
                    d.q.cached = false;
                }
                Ok(None) => {} // stopped by the user
                Err(e) => d.q.err = Some(e),
            }
        }
    }

    fn details_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.details.take() else { return };
        self.det_poll(ctx, &mut d);
        let screen = ctx.content_rect();
        let w = 520.0f32.min(screen.width() - 32.0);
        let f_lab = egui::FontId::proportional(13.6);
        let f_val = egui::FontId::proportional(14.4);
        let lab_w = 128.0;
        let mut close = false;
        let mut copy = false;
        let mut an_click = false;
        let mut tag_click = false;
        egui::Area::new(egui::Id::new("details_modal")).order(egui::Order::Tooltip).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            let backdrop_click = ui.allocate_rect(screen, egui::Sense::click_and_drag()).clicked(); // closes only outside the dialog (below)
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(90));
            let mut items: Vec<(bool, std::sync::Arc<egui::Galley>, Option<std::sync::Arc<egui::Galley>>, f32)> = Vec::new();
            let mut total = 0.0;
            for (title, rows) in &d.secs {
                let g = ui.painter().layout_no_wrap(title.to_uppercase(), semibold(12.5), egui::Color32::from_gray(150));
                total += 26.0;
                items.push((true, g, None, 26.0));
                for (l, v) in rows {
                    let gl = ui.painter().layout_no_wrap(l.clone(), f_lab.clone(), egui::Color32::from_gray(150));
                    let gv = ui.painter().layout(v.clone(), f_val.clone(), egui::Color32::WHITE, w - 40.0 - lab_w);
                    let h = gv.size().y.max(gl.size().y) + 6.0;
                    total += h;
                    items.push((false, gl, Some(gv), h));
                }
            }
            // Quality section (first): verdict, spectrogram, progress / message
            let qw = w - 40.0;
            let prog = d.q.run.as_ref().map_or(0, |r| r.progress.load(std::sync::atomic::Ordering::Relaxed));
            let amber = egui::Color32::from_rgb(255, 176, 64);
            let qv = d.q.verdict.as_ref().map(|(hd, dt, flag)| {
                let dt = if d.q.cached && d.q.tex.is_none() { format!("{dt}\nFrom an earlier analysis; press Analyse again for the spectrogram.") } else { dt.clone() };
                (
                    ui.painter().layout(hd.clone(), semibold(15.0), if *flag { amber } else { egui::Color32::WHITE }, qw),
                    ui.painter().layout(dt, f_lab.clone(), egui::Color32::from_gray(170), qw),
                )
            });
            let qmsg: Option<String> = if d.q.run.is_some() {
                Some(format!("Analysing... {prog} %"))
            } else if let Some(e) = &d.q.err {
                Some(format!("Analysis failed: {e}"))
            } else if d.q.verdict.is_none() {
                Some("Not analysed yet. Press Analyse.".to_string())
            } else {
                None
            };
            let qg = qmsg.as_ref().map(|m| ui.painter().layout(m.clone(), f_lab.clone(), egui::Color32::from_gray(150), qw));
            let mut qh = 26.0;
            if let Some((a, b)) = &qv {
                qh += a.size().y + 4.0 + b.size().y + 8.0;
            }
            if let Some(g) = &qg {
                qh += g.size().y + 6.0 + if d.q.run.is_some() { 10.0 } else { 0.0 };
            }
            if d.q.tex.is_some() {
                qh += DET_SPEC_H + 14.0 + 10.0;
            }
            total += qh;
            let h = (20.0 + total + 12.0 + 34.0 + 20.0).min(screen.height() - 24.0);
            let r = egui::Rect::from_center_size(screen.center(), egui::vec2(w, h));
            if backdrop_click && ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| !r.contains(q)) {
                close = true;
            }
            ui.painter().add(egui::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) }.as_shape(r, 8.0));
            ui.painter().rect_filled(r, 8.0, LYP_ASIDE_BG);
            let body_bottom = r.bottom() - 20.0 - 34.0 - 8.0;
            let vis = body_bottom - r.top();
            let max_scroll = (20.0 + total + 4.0 - vis).max(0.0);
            det_scroll(ui, &mut d.scroll, r, body_bottom, vis, max_scroll);
            d.scroll = d.scroll.clamp(0.0, max_scroll);
            let p = ui.painter().with_clip_rect(egui::Rect::from_min_max(r.min, egui::pos2(r.right(), body_bottom)));
            let mut y = r.top() + 20.0 - d.scroll;
            p.galley(egui::pos2(r.left() + 20.0, y + 8.0), ui.painter().layout_no_wrap("QUALITY".to_string(), semibold(12.5), egui::Color32::from_gray(150)), egui::Color32::WHITE);
            y += 26.0;
            if let Some((a, b)) = &qv {
                p.galley(egui::pos2(r.left() + 20.0, y), a.clone(), egui::Color32::WHITE);
                y += a.size().y + 4.0;
                p.galley(egui::pos2(r.left() + 20.0, y), b.clone(), egui::Color32::WHITE);
                y += b.size().y + 8.0;
            }
            if let Some(g) = &qg {
                p.galley(egui::pos2(r.left() + 20.0, y), g.clone(), egui::Color32::WHITE);
                y += g.size().y + 6.0;
                if d.q.run.is_some() {
                    let bar = egui::Rect::from_min_size(egui::pos2(r.left() + 20.0, y), egui::vec2(qw, 4.0));
                    p.rect_filled(bar, 2.0, egui::Color32::from_gray(70));
                    p.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(qw * prog.min(100) as f32 / 100.0, 4.0)), 2.0, ACCENT);
                    y += 10.0;
                }
            }
            if let Some(tex) = &d.q.tex {
                det_spec(ui, &p, &d, tex, r.left() + 20.0, y, qw);
                y += DET_SPEC_H + 14.0 + 10.0;
            }
            for (title, g1, g2, ih) in &items {
                if *title {
                    p.galley(egui::pos2(r.left() + 20.0, y + 8.0), g1.clone(), egui::Color32::WHITE);
                } else {
                    p.galley(egui::pos2(r.left() + 20.0, y), g1.clone(), egui::Color32::WHITE);
                    if let Some(g2) = g2 {
                        p.galley(egui::pos2(r.left() + 20.0 + lab_w, y), g2.clone(), egui::Color32::WHITE);
                    }
                }
                y += ih;
            }
            let (b_close, b_copy, b_an, b_tag) = det_btns(ui, &d, r);
            close |= b_close;
            copy |= b_copy;
            an_click |= b_an;
            tag_click |= b_tag;
        });
        if tag_click {
            q_cancel(&d.q);
            let p = d.path.clone();
            self.taged_open(ctx, vec![p]);
            return; // the details dialog closes, the tag editor opens
        }
        if an_click {
            if d.q.run.is_some() {
                q_cancel(&d.q);
                d.q.run = None;
            } else {
                q_start(ctx, &mut d);
            }
        }
        if copy {
            let t = det_text(&d);
            ctx.copy_text(t);
            self.say("Details copied");
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            close = true;
        }
        if close {
            q_cancel(&d.q);
        } else {
            self.details = Some(d);
        }
    }
}

/// Scroll bar of the details dialog: wheel, keys, drag / click on the thumb. Keeps `scroll` inside 0..=max_scroll.
fn det_scroll(ui: &mut egui::Ui, scroll: &mut f32, r: egui::Rect, body_bottom: f32, vis: f32, max_scroll: f32) {
    if max_scroll > 0.0 {
        let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|pp| r.contains(pp));
        let (wheel, step) = ui.input(|i| {
            let mut st = 0.0f32;
            if i.key_pressed(egui::Key::ArrowDown) { st += 40.0; }
            if i.key_pressed(egui::Key::ArrowUp) { st -= 40.0; }
            if i.key_pressed(egui::Key::PageDown) { st += vis * 0.9; }
            if i.key_pressed(egui::Key::PageUp) { st -= vis * 0.9; }
            if i.key_pressed(egui::Key::Home) { st -= 1.0e6; }
            if i.key_pressed(egui::Key::End) { st += 1.0e6; }
            (if over { i.smooth_scroll_delta.y } else { 0.0 }, st)
        });
        *scroll -= wheel;
        *scroll += step;
        // thumb: drag it, or click the track
        let track = egui::Rect::from_min_max(egui::pos2(r.right() - 10.0, r.top() + 10.0), egui::pos2(r.right() - 2.0, body_bottom - 4.0));
        let th = (track.height() * vis / (vis + max_scroll)).max(24.0).min(track.height());
        let ty = track.top() + (track.height() - th) * ((*scroll).clamp(0.0, max_scroll) / max_scroll);
        let thumb = egui::Rect::from_min_size(egui::pos2(track.left(), ty), egui::vec2(track.width(), th));
        let tr = ui.interact(track, egui::Id::new("det_thumb"), egui::Sense::click_and_drag());
        if tr.dragged() || tr.clicked() {
            if let Some(pp) = tr.interact_pointer_pos() {
                let f = ((pp.y - track.top() - th / 2.0) / (track.height() - th).max(1.0)).clamp(0.0, 1.0);
                *scroll = f * max_scroll;
            }
        }
        let hot = tr.hovered() || tr.dragged();
        ui.painter().rect_filled(thumb, 4.0, egui::Color32::from_white_alpha(if hot { 120 } else { 60 }));
    }
}

/// Spectrogram picture with the kHz marks, the cut-off line and the time axis, left edge `x`, top `y`, width `qw`.
fn det_spec(ui: &egui::Ui, p: &egui::Painter, d: &Details, tex: &egui::TextureHandle, x: f32, y: f32, qw: f32) {
    let sr = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(qw, DET_SPEC_H));
    p.image(tex.id(), sr, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    if d.q.nyq > 0.0 {
        let at = |hz: f32| sr.bottom() - hz / d.q.nyq * DET_SPEC_H;
        let mut k = 5000.0f32;
        while k < d.q.nyq {
            let yy = at(k);
            p.line_segment([egui::pos2(sr.left(), yy), egui::pos2(sr.left() + 6.0, yy)], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(160)));
            p.galley(egui::pos2(sr.left() + 9.0, yy - 7.0), ui.painter().layout_no_wrap(format!("{} kHz", (k / 1000.0) as u32), egui::FontId::proportional(11.0), egui::Color32::from_white_alpha(190)), egui::Color32::WHITE);
            k += 5000.0;
        }
        if let Some(e) = d.q.edge {
            let yy = at(e);
            p.line_segment([egui::pos2(sr.left(), yy), egui::pos2(sr.right(), yy)], egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 80, 80, 200)));
        }
    }
    // time axis under the spectrogram (the picture covers the whole song)
    if d.dur > 0.0 && d.dur.is_finite() {
        // step grows in whole hours past the table, so a corrupt huge duration still gives at most ~8 ticks
        let step = [10.0f32, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0].into_iter().find(|s| d.dur / s <= 7.0).unwrap_or_else(|| (d.dur / 7.0 / 3600.0).ceil().max(1.0) * 3600.0);
        let mut t = 0.0f32;
        while t <= d.dur {
            let x = sr.left() + t / d.dur * qw;
            let g = ui.painter().layout_no_wrap(fmt_time(t as f64), egui::FontId::proportional(11.0), egui::Color32::from_gray(150));
            let gx = (x - g.size().x / 2.0).clamp(sr.left(), sr.right() - g.size().x);
            p.line_segment([egui::pos2(x, sr.bottom()), egui::pos2(x, sr.bottom() + 3.0)], egui::Stroke::new(1.0, egui::Color32::from_gray(120)));
            p.galley(egui::pos2(gx, sr.bottom() + 3.0), g, egui::Color32::WHITE);
            t += step;
        }
    }
}

/// Button row of the details dialog. Returns (close, copy, analyse / stop, edit tags) clicks.
fn det_btns(ui: &mut egui::Ui, d: &Details, r: egui::Rect) -> (bool, bool, bool, bool) {
    let (mut close, mut copy, mut an_click, mut tag_click) = (false, false, false, false);
    let by = r.bottom() - 20.0 - 34.0;
    let cw = lyp_tw(ui, "Close", 13.6) + 42.0;
    let cl = egui::Rect::from_min_size(egui::pos2(r.right() - 20.0 - cw, by), egui::vec2(cw, 34.0));
    let kw = lyp_tw(ui, "Copy details", 13.6) + 42.0;
    let ko = egui::Rect::from_min_size(egui::pos2(cl.left() - 8.0 - kw, by), egui::vec2(kw, 34.0));
    if lyp_pill(ui, "det_close", cl, "Close", true, 13.6, true).clicked() {
        close = true;
    }
    if lyp_pill(ui, "det_copy", ko, "Copy details", false, 13.6, true).clicked() {
        copy = true;
    }
    let el = "Edit tags";
    let ew = lyp_tw(ui, el, 13.6) + 42.0;
    let eo = egui::Rect::from_min_size(egui::pos2(ko.left() - 8.0 - ew, by), egui::vec2(ew, 34.0));
    if lyp_pill(ui, "det_tags", eo, el, false, 13.6, true).clicked() {
        tag_click = true;
    }
    // Stop while running; Analyse (again) when there is no fresh spectrogram
    let an_label = if d.q.run.is_some() { Some("Stop") } else if d.load.is_some() || d.q.tex.is_some() { None } else if d.q.verdict.is_some() { Some("Analyse again") } else { Some("Analyse") };
    if let Some(lb) = an_label {
        let aw = lyp_tw(ui, lb, 13.6) + 42.0;
        let ao = egui::Rect::from_min_size(egui::pos2(eo.left() - 8.0 - aw, by), egui::vec2(aw, 34.0));
        if lyp_pill(ui, "det_an", ao, lb, false, 13.6, true).clicked() {
            an_click = true;
        }
    }
    (close, copy, an_click, tag_click)
}

/// The text of the `Copy details` button.
fn det_text(d: &Details) -> String {
    let mut t = String::new();
    for (title, rows) in &d.secs {
        t.push_str(&format!("[{title}]\n"));
        for (l, v) in rows {
            t.push_str(&format!("{l}: {v}\n"));
        }
    }
    if let Some((hd, dt, _)) = &d.q.verdict {
        t.push_str(&format!("[Quality]\n{hd}\n{dt}\n"));
    }
    t
}
