// Moved out of app.rs in v1.9zr, no change (same module scope via `include!`).
const ACCENT: egui::Color32 = theme::GREEN;
const MUTED: egui::Color32 = theme::MUTED;

/// Opens an image file. HTML: "Open album art in new tab". Windows: the shell's default image app can be broken (error "Package was not
/// found" when the Photos app is gone), so the cover goes to Edge if it is there, else into a small web page (`rsmus_cover.html`,
/// dark background, picture fitted to the window) opened by the default browser = the HTML's new tab. Paint only when no default
/// browser is set.
fn open_image(f: &Path, viewer: &str) {
    // on its own thread: the registry queries below wait for a child process (R209)
    let (f, viewer) = (f.to_path_buf(), viewer.to_string());
    std::thread::spawn(move || open_image_now(&f, &viewer));
}

fn open_image_now(f: &Path, viewer: &str) {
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
        let prog_id = |key: &str| -> Option<String> {
            let o = std::process::Command::new("reg").args(["query", key, "/v", "ProgId"]).creation_flags(NO_WINDOW).output().ok()?;
            if !o.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&o.stdout);
            let line = text.lines().find(|l| l.trim_start().starts_with("ProgId"))?;
            line.split_whitespace().last().map(str::to_string)
        };
        // the page below is opened by whatever owns `.html`: it must be the browser, not an editor (R209).
        // No `.html` choice of the user = the system default, which is a browser. Firefox names the two differently.
        let has_browser = prog_id(r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice").is_some_and(|http| {
            prog_id(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.html\UserChoice")
                .is_none_or(|html| html == http || (http.starts_with("FirefoxURL") && html.starts_with("FirefoxHTML")))
        });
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
    /// Like `tip`, but `text` runs only when the tooltip is drawn (for text that has to be built).
    fn tip_with(self, text: impl FnOnce() -> String) -> Self;
}
impl TipExt for egui::Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self {
        let text = text.into();
        tip_lazy(self, move || text)
    }
    fn tip_with(self, text: impl FnOnce() -> String) -> Self {
        tip_lazy(self, move || text().into())
    }
}

fn tip_lazy(r: egui::Response, text: impl FnOnce() -> egui::WidgetText) -> egui::Response {
    // next to the pointer (right of it, not under the widget: under the play button it covered the song title), 16 px away from the cursor arrow
    let mut t = egui::Tooltip::for_enabled(&r).at_pointer().gap(16.0);
    let fr = egui::Frame::popup(&r.ctx.global_style()).shadow(egui::Shadow { offset: [0, 2], blur: 6, spread: 0, color: egui::Color32::from_black_alpha(90) });
    t.popup = t.popup.align(egui::RectAlign::RIGHT_START).frame(fr);
    // hides as soon as the pointer moves after it appeared (it stays hidden until the pointer leaves the widget)
    let id = r.id.with("tip_st");
    let mut st: (Option<egui::Pos2>, bool) = r.ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let st_old = st;
    if !r.hovered() {
        st = (None, false);
    } else if !st.1 && t.popup.is_open() {
        let pp = r.ctx.input(|i| i.pointer.latest_pos());
        match (st.0, pp) {
            (None, p) => st.0 = p,
            (Some(a), Some(p)) if a.distance(p) > 1.0 => st.1 = true,
            _ => {}
        }
    }
    if st != st_old {
        r.ctx.data_mut(|d| d.insert_temp(id, st)); // not every frame: insert_temp boxes the value (R207)
    }
    if st.1 {
        return r;
    }
    t.show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.add(egui::Label::new(text()));
    });
    r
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

/// Windows system fonts: Segoe UI (the HTML's system-ui font) with its semibold / bold, and CJK / Indic / symbol / emoji fallbacks so titles are not drawn as boxes.
/// egui's own fonts are not compiled in (`default_fonts` off), so every family starts empty.
fn setup_fonts(ctx: &egui::Context) {
    let mut fd = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).unwrap_or_else(|_| "C:\\Windows\\Fonts".into());
    // every file is read on its own thread (cold start: the CJK files are 5-20 MB each, read one after another they added up); the result
    // is the same as reading them in turn
    const WEIGHTS: [(&str, &str); 3] = [("segoe", "segoeui.ttf"), ("segoe-semibold", "seguisb.ttf"), ("segoe-bold", "segoeuib.ttf")];
    // CJK, Indic (Nirmala UI: .ttc on Windows 11, .ttf on Windows 10), symbols, emoji (black outlines); the first file of each entry that exists
    const FALLBACKS: [&[&str]; 8] = [&["msyh.ttc"], &["YuGothR.ttc"], &["malgun.ttf"], &["msjh.ttc"], &["simsun.ttc"], &["Nirmala.ttc", "Nirmala.ttf"], &["seguisym.ttf"], &["seguiemj.ttf"]];
    let (w_bytes, f_bytes, face_bytes, noto_bytes): (Vec<Option<Vec<u8>>>, Vec<Option<Vec<u8>>>, Vec<Option<Vec<u8>>>, Vec<Option<Vec<u8>>>) = std::thread::scope(|sc| {
        let dir = &dir;
        let w: Vec<_> = WEIGHTS.iter().map(|(_, file)| sc.spawn(move || std::fs::read(dir.join(file)).ok())).collect();
        let f: Vec<_> = FALLBACKS.iter().map(|files| sc.spawn(move || files.iter().find_map(|f| std::fs::read(dir.join(f)).ok()))).collect();
        let fc: Vec<_> = crate::lyrics::FACES.iter().map(|(_, files)| sc.spawn(move || files.iter().find_map(|f| std::fs::read(dir.join(f)).ok()))).collect();
        let join = |v: Vec<std::thread::ScopedJoinHandle<Option<Vec<u8>>>>| -> Vec<Option<Vec<u8>>> { v.into_iter().map(|h| h.join().ok().flatten()).collect() };
        // Noto files the user installed in Windows (`noto.rs`): found ones come before the Windows fallbacks
        let nt: Vec<_> = crate::noto::FACES.iter().map(|f| sc.spawn(move || crate::noto::read_installed(f.file))).collect();
        (join(w), join(f), join(fc), join(nt))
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
    let keyed = noto_bytes.into_iter().enumerate().map(|(i, b)| (format!("noto{i}"), b)).chain(f_bytes.into_iter().enumerate().map(|(i, b)| (format!("sys{i}"), b)));
    for (key, bytes) in keyed {
        if let Some(bytes) = bytes {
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
            // egui's bundled fonts are not compiled in: Consolas (already read for the lyrics face) is the monospace font
            if fam == "ly-mono" {
                if let Some(m) = fd.families.get_mut(&egui::FontFamily::Monospace) {
                    m.insert(0, fam.to_string());
                }
            }
        }
        v.extend(base.iter().cloned());
        fd.families.insert(egui::FontFamily::Name(fam.into()), v);
    }
    ctx.set_fonts(fd);
}

fn bold(sz: f32) -> egui::FontId {
    static FAM: std::sync::OnceLock<egui::FontFamily> = std::sync::OnceLock::new(); // one Arc<str>, not one per call (R211)
    egui::FontId::new(sz, FAM.get_or_init(|| egui::FontFamily::Name("bold".into())).clone())
}

/// Reads the next song once, 1.5 s after the current one started and only if no newer request came: the system file cache keeps it,
/// so the real read at the song change takes a few milliseconds (only files up to `RAM_MAX`: bigger ones stream from disk, R210) (a cold read from the music drive took 80-390 ms, once 2.6 s).
/// One long-lived worker (R326): holding Next sends many requests, none starts a thread; the newest path wins.
fn prefetch_file(path: String) {
    use std::sync::mpsc::RecvTimeoutError;
    static TX: std::sync::OnceLock<Option<std::sync::mpsc::Sender<String>>> = std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let run = move || {
            crate::prio::set(crate::prio::Prio::Low);
            while let Ok(mut path) = rx.recv() {
                loop {
                    match rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(newer) => path = newer,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                if let Ok(mut f) = std::fs::File::open(&path) {
                    if f.metadata().map(|m| m.len() <= crate::audio::RAM_MAX).unwrap_or(false) {
                        let _ = std::io::copy(&mut f, &mut std::io::sink());
                    }
                }
            }
        };
        std::thread::Builder::new().name("prefetch".into()).spawn(run).ok().map(|_| tx)
    });
    if let Some(tx) = tx {
        let _ = tx.send(path);
    }
}

fn semibold(sz: f32) -> egui::FontId {
    static FAM: std::sync::OnceLock<egui::FontFamily> = std::sync::OnceLock::new();
    egui::FontId::new(sz, FAM.get_or_init(|| egui::FontFamily::Name("semibold".into())).clone())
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
