// Free helpers of the album art editor (thumbnail workers, search, poll, save, file pick, text field). Moved out of arted.rs in v2.4, no change
// (same module scope via `include!`).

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

/// Paints the scrolling grid of found covers into `gr`; a click selects one.
fn art_grid(b: &mut egui::Ui, gr: egui::Rect, e: &mut ArtEd) {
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
