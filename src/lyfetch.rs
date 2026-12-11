// Bulk lyrics lookup (HTML lyFetchMany / lyMiss / lyConsent) and the menu entry points. Included in app.rs.
// LRCLIB only, synced lyrics only, songs that already have lyrics are skipped, misses are remembered for 14 days.

struct LyItem {
    path: String,
    title: String,
    artist: String,
    dur: f32, // seconds, 0 = unknown (R272)
}

enum LyMsg {
    Hit(String, String, bool), // path, text, true when the worker wrote the .lrc file
    Miss(String),
    Skip, // lyrics appeared meanwhile (saved by the user): nothing looked up or written (R262)
    Err(String),
    Idle, // a worker is finished
}

struct LyJob {
    rx: std::sync::mpsc::Receiver<LyMsg>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    total: usize,
    done: usize,
    found: usize,
    filed: usize,
    consec: u32,
    errs: u32, // lookups that failed (counted in `done`, but not looked up)
    err: Option<String>,
    workers: u8,
    miss: HashMap<String, i64>,
    saved: usize, // `done` when the misses were last stored
}

enum LyAsk {
    Consent(Vec<Arc<Song>>),
    Many(Vec<Arc<Song>>),
    FindMany(Vec<String>, String), // `Find online` for many songs: paths, source name (R87)
    RemoveFolder(String), // Add music menu: the X of a library folder (R144)
    RemoveTl(String), // settings menu: drop the translation and word list of the showing song (R279)
    NotoGet(Vec<usize>), // offer to download the Noto fonts `noto::FACES[i]` (`notoui.rs`)
    NotoDone(String), // fonts saved in this folder: open it, the user installs them
}

fn ly_now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl App {
    /// Menu items "Find lyrics online..." (one song) / "Fetch lyrics from web" (several).
    fn ly_menu_songs(&mut self, ctx: &egui::Context, l: Vec<Arc<Song>>) {
        if l.len() == 1 {
            self.lyp_open_song(l[0].clone());
        } else {
            self.ly_fetch_many(ctx, l);
        }
    }

    fn ly_has(&self, s: &Song) -> bool {
        s.lrc || db::get_setting(&self.db, &format!("lrc:{}", s.path)).is_some_and(|v| !v.trim().is_empty())
    }

    fn ly_miss_load(&self) -> HashMap<String, i64> {
        // v1.7j: misses saved before the CJK match fix are wrong (every CJK song was a miss): forget them once
        if db::get_setting(&self.db, "lrcMissV").as_deref() != Some("2") {
            db::set_setting(&self.db, "lrcMiss", "{}");
            db::set_setting(&self.db, "lrcMissV", "2");
            return HashMap::new();
        }
        db::get_setting(&self.db, "lrcMiss").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    /// HTML lyFetchMany, first half: stop a running job, ask for consent, pick the songs, confirm above 20.
    fn ly_fetch_many(&mut self, ctx: &egui::Context, list: Vec<Arc<Song>>) {
        if let Some(j) = &self.ly_job {
            j.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            self.say("Stopping the lyrics lookup\u{2026}");
            return;
        }
        if list.is_empty() {
            self.say("Add music first");
            return;
        }
        let ok = |k: &str| db::get_setting(&self.db, k).as_deref() == Some("1");
        if !ok("lrcOk") && !ok("lrcOkBulk") {
            self.ly_ask = Some(LyAsk::Consent(list));
            return;
        }
        self.ly_pick_todo(ctx, list);
    }

    fn ly_pick_todo(&mut self, ctx: &egui::Context, list: Vec<Arc<Song>>) {
        let miss = self.ly_miss_load();
        let now = ly_now_ms();
        let mut seen = std::collections::HashSet::new();
        let todo: Vec<Arc<Song>> = list.into_iter().filter(|s| seen.insert(s.path.clone())).filter(|s| !self.ly_has(s) && !miss.get(&s.path).is_some_and(|t| now - t < 14 * 86_400_000)).collect();
        if todo.is_empty() {
            self.say("Nothing to look up: the songs already have lyrics, or were not found online recently");
            return;
        }
        if todo.len() > 20 {
            self.ly_ask = Some(LyAsk::Many(todo));
            return;
        }
        self.ly_start(ctx, todo, miss);
    }

    fn ly_start(&mut self, ctx: &egui::Context, todo: Vec<Arc<Song>>, miss: HashMap<String, i64>) {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let items: Arc<Vec<LyItem>> = Arc::new(
            todo.iter()
                .map(|s| {
                    let stem = std::path::Path::new(&s.path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    LyItem { path: s.path.clone(), title: if s.title.is_empty() { stem } else { s.title.clone() }, artist: s.artist.clone(), dur: s.dur }
                })
                .collect(),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicUsize::new(0));
        for _ in 0..2 {
            let (tx, stop, next, items, ctx) = (tx.clone(), stop.clone(), next.clone(), items.clone(), ctx.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(it) = items.get(i) else { break };
                    // lyrics the user saved after the job started (editor, picker, a copied .lrc) are never replaced (R262)
                    let lrc = std::path::Path::new(&it.path).with_extension("lrc");
                    if lrc.exists() {
                        let _ = tx.send(LyMsg::Skip);
                        crate::app::rp(&ctx);
                        continue;
                    }
                    // R263: a panic in the lookup must not end the worker silently (the job would never finish): it counts as an error for this song
                    let m = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match crate::lysearch::find_synced(&it.title, &it.artist, it.dur) {
                        Ok(Some(_)) if lrc.exists() => LyMsg::Skip,
                        Ok(Some(t)) => {
                            let filed = ly_file_write(&it.path, &t); // file write on the worker (R55)
                            LyMsg::Hit(it.path.clone(), t, filed)
                        }
                        Ok(None) => LyMsg::Miss(it.path.clone()),
                        Err(e) => LyMsg::Err(crate::lysearch::lyerr(&e)),
                    }))
                    .unwrap_or_else(|_| LyMsg::Err("Lyrics lookup failed for one song".to_string()));
                    let _ = tx.send(m);
                    crate::app::rp(&ctx);
                    std::thread::sleep(Duration::from_millis(150)); // be kind to the free service
                }
                let _ = tx.send(LyMsg::Idle);
                crate::app::rp(&ctx);
            });
        }
        self.status = format!("Lyrics: 0 / {} looked up \u{b7} 0 found", todo.len());
        self.ly_job = Some(LyJob { rx, stop, total: todo.len(), done: 0, found: 0, filed: 0, consec: 0, errs: 0, err: None, workers: 2, miss, saved: 0 });
    }

    /// Takes the results of the two workers (called every frame); the last one out writes the summary (HTML flash).
    fn ly_job_poll(&mut self, ctx: &egui::Context) {
        let Some(mut j) = self.ly_job.take() else { return };
        let mut changed = false;
        while let Ok(m) = j.rx.try_recv() {
            match m {
                LyMsg::Skip => {
                    j.done += 1;
                    changed = true;
                }
                LyMsg::Hit(path, _, filed) if !filed && db::get_setting(&self.db, &format!("lrc:{path}")).is_some_and(|v| !v.trim().is_empty()) => {
                    // the folder is read-only and the user saved lyrics in the database meanwhile: keep them (R262)
                    j.done += 1;
                    changed = true;
                }
                LyMsg::Hit(path, text, filed) => {
                    j.consec = 0;
                    j.found += 1;
                    j.done += 1;
                    self.ly_write_done(&path, &text, filed);
                    if filed {
                        j.filed += 1;
                    }
                    changed = true;
                }
                LyMsg::Miss(path) => {
                    j.consec = 0;
                    j.miss.insert(path, ly_now_ms());
                    j.done += 1;
                    changed = true;
                }
                LyMsg::Err(e) => {
                    j.consec += 1;
                    j.errs += 1;
                    if j.consec >= 5 && j.err.is_none() {
                        j.err = Some(e);
                        j.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    j.done += 1;
                    changed = true;
                }
                LyMsg::Idle => j.workers = j.workers.saturating_sub(1),
            }
        }
        // every 100 songs the misses are stored, so an app closed in the middle of a long job keeps them
        if j.workers > 0 && j.done >= j.saved + 100 && j.miss.len() <= 5000 {
            if let Ok(js) = serde_json::to_string(&j.miss) {
                self.put("lrcMiss", &js);
            }
            j.saved = j.done;
        }
        if j.workers > 0 {
            if changed {
                self.status = format!("Lyrics: {} / {} looked up \u{b7} {} found", j.done, j.total, j.found);
            }
            crate::app::rp_after(ctx, Duration::from_millis(250));
            self.ly_job = Some(j);
            return;
        }
        // finished: remember the misses (at most 5000, newest 4000 kept) and say what happened
        if j.miss.len() > 5000 {
            let mut v: Vec<(String, i64)> = j.miss.drain().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            v.truncate(4000);
            j.miss = v.into_iter().collect();
        }
        if let Ok(js) = serde_json::to_string(&j.miss) {
            self.put("lrcMiss", &js);
        }
        let stopped = j.stop.load(std::sync::atomic::Ordering::Relaxed);
        let mut msg = format!("Lyrics: {} found for {} song{}", j.found, j.done, if j.done == 1 { "" } else { "s" });
        if j.filed > 0 {
            msg += &format!(" \u{b7} {} saved as .lrc files", j.filed);
        } else if j.found > 0 {
            msg += " \u{b7} saved in the app database (the .lrc files could not be written, folder read-only?)";
        }
        if j.errs > 0 {
            msg += &format!(" \u{b7} {} failed", j.errs); // R265: failed lookups are not "looked up"
        }
        if let Some(e) = &j.err {
            msg += &format!(" \u{b7} stopped: {e}");
        } else if stopped {
            msg += " \u{b7} stopped";
        }
        self.say(&msg);
    }

    /// Consent (asked once, setting `lrcOkBulk`) and the confirm above 20 songs: the HTML's confirm() boxes.
    fn ly_ask_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ly_ask.take() else { return };
        let text = match &ask {
            LyAsk::Consent(_) => "Look up lyrics on LRCLIB (lrclib.net)?\n\nOnly the artist and title of the songs are sent to that site. Found lyrics are saved as .lrc files next to the songs (when the folder allows writing) or in the app database.".to_string(),
            LyAsk::Many(t) => format!("Look up synced lyrics for {} songs on lrclib.net?\n\nIt runs in the background. Use the + menu item \u{201c}Stop fetching lyrics\u{201d} to stop it.", t.len()),
            LyAsk::FindMany(p, src) => format!("Look up {} songs on {src}?\n\nThe artist and title of every song are sent to that site, one request after another. It can take a while.", p.len()),
            LyAsk::RemoveFolder(f) => format!("Remove this folder from the library?\n\n{f}\n\nIts songs leave the library. The music files stay on disk. Adding the folder again reads it all once more."),
            LyAsk::NotoGet(i) => format!("Download Noto fonts ({:.0} MB)?\n\nA song here has text in an Indian script. Windows draws some of these scripts badly (Malayalam). Noto Sans draws them right.\n\nIt downloads {} font files for Indian scripts, Chinese, Japanese and Korean from raw.githubusercontent.com (GitHub) and saves them in a folder. The app installs nothing. Cancel: never ask again.", crate::noto::mb(i), i.len()),
            LyAsk::NotoDone(_) => "Noto fonts saved.\n\nThe folder opens now. Select all files, right-click, choose Install. Then restart rsmus.".to_string(),
            LyAsk::RemoveTl(p) => format!("Remove the translation of this song?\n\n{}\n\nThe English lines and the word list are deleted. The lyrics stay.", std::path::Path::new(p).file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned())),
        };
        let screen = ctx.content_rect();
        let mut res: Option<bool> = None;
        egui::Area::new(egui::Id::new("lyask_modal")).order(egui::Order::Tooltip).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(90));
            let w = 400.0f32.min(screen.width() - 32.0);
            let mut j = egui::text::LayoutJob::default();
            j.wrap.max_width = w - 40.0;
            j.append(&text, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(14.4), color: egui::Color32::WHITE, line_height: Some(21.0), ..Default::default() });
            let g = ui.painter().layout_job(j);
            let h = 20.0 + g.size().y + 18.0 + 34.0 + 20.0;
            let r = egui::Rect::from_center_size(screen.center(), egui::vec2(w, h));
            ui.painter().add(egui::Shadow { offset: [0, 16], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(128) }.as_shape(r, 8.0));
            ui.painter().rect_filled(r, 8.0, LYP_ASIDE_BG);
            ui.painter().galley(r.min + egui::vec2(20.0, 20.0), g.clone(), egui::Color32::WHITE);
            let by = r.bottom() - 20.0 - 34.0;
            let okw = lyp_tw(ui, "OK", 13.6) + 42.0;
            let ok = egui::Rect::from_min_size(egui::pos2(r.right() - 20.0 - okw, by), egui::vec2(okw, 34.0));
            let cw = lyp_tw(ui, "Cancel", 13.6) + 42.0;
            let no = egui::Rect::from_min_size(egui::pos2(ok.left() - 8.0 - cw, by), egui::vec2(cw, 34.0));
            if lyp_pill(ui, "lyask_ok", ok, "OK", true, 13.6, true).clicked() {
                res = Some(true);
            }
            if lyp_pill(ui, "lyask_no", no, "Cancel", false, 13.6, true).clicked() {
                res = Some(false);
            }
        });
        let (esc, enter) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)));
        if res.is_none() {
            if esc {
                res = Some(false);
            } else if enter {
                res = Some(true);
            }
        }
        match (res, ask) {
            (None, ask) => self.ly_ask = Some(ask),
            (Some(false), LyAsk::NotoGet(_)) => self.put("notoNo", "1"),
            (Some(false), _) => {}
            (Some(true), LyAsk::NotoGet(i)) => self.noto_start(ctx, i),
            (Some(true), LyAsk::NotoDone(p)) => {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{p}\"")).spawn();
                }
                #[cfg(not(windows))]
                let _ = std::process::Command::new("xdg-open").arg(&p).spawn();
            }
            (Some(true), LyAsk::Consent(l)) => {
                self.put("lrcOkBulk", "1");
                self.ly_pick_todo(ctx, l);
            }
            (Some(true), LyAsk::Many(t)) => {
                let miss = self.ly_miss_load();
                self.ly_start(ctx, t, miss);
            }
            (Some(true), LyAsk::FindMany(p, _)) => self.tf_open_many_go(ctx, p),
            (Some(true), LyAsk::RemoveTl(p)) => {
                let tl_gone = self.ly_store_tl(&p, "");
                let gl_gone = self.ly_store_gl(&p, "");
                self.ly_refresh(&p);
                self.say(if tl_gone && gl_gone { "Translation removed" } else { "Could not delete a translation file (read-only folder?)" });
            }
            (Some(true), LyAsk::RemoveFolder(f)) => {
                crate::db::remove_folder(&self.db, &f);
                self.folders = crate::db::folders(&self.db);
                self.reload_songs();
                self.rebuild_view(); // `reload_songs` emptied `rows`; this runs before the list is drawn
            }
        }
    }
}
