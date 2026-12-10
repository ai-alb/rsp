// Moved out of `lib_pane` in v2.9 (split): the library row loop as a method. Read-only inputs in `LibRowCx`, collected clicks and requests in `LibRowOut`.
struct LibRowCx {
    cur_path: Option<String>,
    cur_dir: Option<String>,
    row_h: f32,
    n: usize,
    in_dir: bool,
    lib_file: bool,
    grouped_tab: bool,
    tab_now: Tab,
    audio_on: bool,
    full: bool,
    idle_scan: bool,
    kb_l: Option<usize>,
    pl_open_id: Option<i64>,
    now: f64,
}

#[derive(Default)]
struct LibRowOut {
    pl_out: Vec<(u8, egui::Pos2, String)>,
    pl_adds: Vec<(Vec<Arc<Song>>, egui::Pos2, bool)>,
    pl_ops: Vec<(u8, i64, String)>,
    play: Option<usize>,
    hov_ri: Option<usize>,
    see: Option<Tab>,
    nav: Option<String>,
    open_group: Option<(Tab, String)>,
    det_req: Option<String>,
    ly_req: Vec<Vec<Arc<Song>>>,
    locs: Vec<(u8, String)>,
    tog_play: bool,
    rescans: Vec<String>,
    toggles: Vec<(u8, String)>,
    acts: Vec<(u8, Vec<Arc<Song>>)>,
}

impl App {
    fn lib_rows(&self, ui: &mut egui::Ui, range: std::ops::Range<usize>, cx: &LibRowCx, o: &mut LibRowOut) {
        let cur_path = &cx.cur_path;
        let cur_dir = &cx.cur_dir;
        let row_h = cx.row_h;
        let n = cx.n;
        let in_dir = cx.in_dir;
        let lib_file = cx.lib_file;
        let grouped_tab = cx.grouped_tab;
        let tab_now = cx.tab_now;
        let audio_on = cx.audio_on;
        let full = cx.full;
        let idle_scan = cx.idle_scan;
        let kb_l = cx.kb_l;
        let pl_open_id = cx.pl_open_id;
        let now = cx.now;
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
                        o.hov_ri = Some(ri);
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
                        o.tog_play = true;
                    } else if (resp.double_clicked() || (resp.clicked() && cov)) && !mresp.hovered() && !(cov && playing) {
                        o.play = Some(ri);
                    }
                    let mut menu = |ui: &mut egui::Ui| {
                        menu_style(ui, 210.0);
                        if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                            o.acts.push((0, vec![s.clone()]));
                            ui.close();
                        }
                        if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                            o.acts.push((1, vec![s.clone()]));
                            ui.close();
                        }
                        if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                            o.pl_adds.push((vec![s.clone()], menu_at(ui), false));
                            ui.close();
                        }
                        msep(ui);
                        let pk = format!("t:{}", s.path);
                        if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                            o.toggles.push((0, pk));
                            ui.close();
                        }
                        let is_fav = self.favs.contains(&s.path);
                        if mitem(ui, Some(if is_fav { ph::HEART_FILL } else { ph::HEART }), if is_fav { "Remove from favourites" } else { "Add to favourites" }, false).clicked() {
                            o.toggles.push((1, s.path.clone()));
                            ui.close();
                        }
                        msep(ui);
                        if mitem(ui, Some(ph::FOLDER_OPEN), "Open file location", false).clicked() {
                            o.locs.push((3, s.path.clone()));
                            ui.close();
                        }
                        if !in_dir || self.lin_path.as_deref() != Some(self.sdir[*si].as_str()) || self.dir_mode != DirMode::Linear {
                            if mitem(ui, Some(ph::QUEUE), "Show in Directory tab", false).clicked() {
                                o.locs.push((1, s.path.clone()));
                                ui.close();
                            }
                        }
                        if let Some(pid) = pl_open_id {
                            // HTML: Move up / Move down only while the search box is empty
                            let free = self.search.trim().is_empty();
                            msep(ui);
                            if free && ri > 0 && mitem(ui, Some(ph::CARET_UP), "Move up", false).clicked() {
                                o.pl_ops.push((0, pid, s.path.clone()));
                                ui.close();
                            }
                            if free && ri + 1 < n && mitem(ui, Some(ph::CARET_DOWN), "Move down", false).clicked() {
                                o.pl_ops.push((1, pid, s.path.clone()));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::MINUS), "Remove from this playlist", false).clicked() {
                                o.pl_ops.push((2, pid, s.path.clone()));
                                ui.close();
                            }
                        }
                        msep(ui);
                        if mitem(ui, Some(ph::LRCDL), "Find lyrics online\u{2026}", false).clicked() {
                            o.ly_req.push(vec![s.clone()]);
                            ui.close();
                        }
                        if mitem(ui, Some("svg:img"), "Song details", false).clicked() {
                            o.det_req = Some(s.path.clone());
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
                            o.see = Some(*tab);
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
                        o.hov_ri = Some(ri);
                    }
                    // HTML markPlaying: folder rows (linear: its own folder, tree: also sub-folders) are `on`; album / artist / genre group rows never are
                    let on = if grouped_tab { false } else { cur_dir.as_deref().is_some_and(|d| if f.recursive { Path::new(d).starts_with(Path::new(&f.path)) } else { d == f.path }) };
                    let art = f.art_song.and_then(|i| art_of(&self.art, &self.songs[i], false));
                    // HTML rbBtn: every folder row (not album / artist / genre groups) has a rescan button, padding-right 78
                    let has_rb = !grouped_tab;
                    let pad = if has_rb { 78.0 } else { 44.0 };
                    let name = f.name.clone();
                    let sub = f.sub.clone();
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
                            o.rescans.push(f.path.clone());
                        }
                    }
                    let rb_hot = rbresp.as_ref().is_some_and(|r| r.hovered());
                    if resp.clicked() && !mresp.hovered() && !rb_hot {
                        if on && on_cover(ui, rect, 8.0) {
                            o.tog_play = true; // folder that holds the current song: cover = play / pause
                        } else if on_cover(ui, rect, 8.0) {
                            // HTML: the play button on a folder / group cover plays all its songs
                            o.acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                        } else if grouped_tab {
                            o.open_group = Some((tab_now, f.path.clone()));
                        } else {
                            o.nav = Some(f.path.clone());
                        }
                    }
                    let mut menu = |ui: &mut egui::Ui| {
                        menu_style(ui, 210.0);
                        if tab_now == Tab::Playlists && grouped_tab {
                            pl_menu(ui, &f.path, self.pins.contains(&format!("p:{}", self.pl_name_of(&f.path))), self.menu_songs(ui.input(|i| i.time), Tab::Playlists, true, &f.path, false).len(), &mut o.pl_out);
                            return;
                        }
                        if mitem(ui, Some(ph::PLAY), "Play", false).clicked() {
                            o.acts.push((2, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                            ui.close();
                        }
                        if mitem(ui, Some(ph::SKIP_FORWARD), "Play next", false).clicked() {
                            o.acts.push((0, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                            ui.close();
                        }
                        if mitem(ui, Some(ph::QUEUE), "Add to queue", false).clicked() {
                            o.acts.push((1, if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }));
                            ui.close();
                        }
                        if mitem(ui, Some(ph::LIST_PLUS), "Add to playlist\u{2026}", false).clicked() {
                            o.pl_adds.push((if grouped_tab { self.group_songs(tab_now, &f.path) } else { self.folder_songs(&f.path, f.recursive) }, menu_at(ui), false));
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
                                    o.toggles.push((0, pk));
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
                                        o.locs.push((6, ds.join("\n")));
                                    }
                                    ui.close();
                                }
                            }
                        }
                        if !grouped_tab {
                            msep(ui);
                            let pk = format!("d:{}", f.path);
                            if mitem(ui, Some(ph::PIN), if self.pins.contains(&pk) { "Unpin" } else { "Pin" }, false).clicked() {
                                o.toggles.push((0, pk));
                                ui.close();
                            }
                            if mitem(ui, Some(ph::FOLDER_OPEN), "Open folder", false).clicked() {
                                o.locs.push((4, f.path.clone()));
                                ui.close();
                            }
                            msep(ui);
                            if mitem(ui, Some(ph::ARROWS_CLOCKWISE), "Rescan folder", false).clicked() {
                                o.rescans.push(f.path.clone());
                                ui.close();
                            }
                        }
                        let ls = self.menu_songs(ui.input(|i| i.time), tab_now, grouped_tab, &f.path, f.recursive);
                        if !ls.is_empty() {
                            msep(ui);
                            if mitem(ui, Some(ph::LRCDL), if ls.len() == 1 { "Find lyrics online\u{2026}" } else { "Fetch lyrics from web" }, false).clicked() {
                                o.ly_req.push(ls.to_vec());
                                ui.close();
                            }
                        }
                    };
                    resp.context_menu(|ui| menu(ui));
                    egui::Popup::menu(&mresp).align(egui::RectAlign::BOTTOM_END).gap(3.0).show(|ui| menu(ui));
                }
            }
        }
    }
}
