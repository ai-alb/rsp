// Romanized names: on / off, the background job, the cache and the key dialog (roman.rs does the work). Included in app.rs.

struct RomDlg {
    key: String,
    region: String,
}

impl App {
    fn rom_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::roman::is_on();
        self.rom_set(ctx, on);
        self.say(if on { "Romanized names on" } else { "Romanized names off" });
    }

    fn rom_set(&mut self, ctx: &egui::Context, on: bool) {
        crate::roman::set_on(on);
        self.put("rom", if on { "1" } else { "0" });
        self.rom_rx = None;
        self.nm_rx = None;
        if on {
            self.rom_run(ctx);
        }
        ctx.request_repaint();
    }

    /// Artist names first (MusicBrainz, NetEase: no key), then the rest through Azure when a key is set. One job at a time.
    fn rom_run(&mut self, ctx: &egui::Context) {
        if !crate::roman::is_on() || self.rom_rx.is_some() || self.nm_rx.is_some() {
            return;
        }
        let mut skip = db::miss_load(&self.db);
        skip.extend(self.nm_tried.iter().cloned());
        let names = crate::roman::artist_names(&self.songs, &skip);
        if !names.is_empty() {
            self.rom_left = names.len();
            self.nm_tried.extend(names.iter().cloned());
            let ctx = ctx.clone();
            self.nm_rx = Some(crate::names::start(names, move || ctx.request_repaint()));
            return;
        }
        let key = db::get_setting(&self.db, "rom_key").unwrap_or_default();
        if key.is_empty() {
            return;
        }
        let items = crate::roman::pending(&self.songs);
        if items.is_empty() {
            return;
        }
        self.rom_left = items.len();
        let region = db::get_setting(&self.db, "rom_region").unwrap_or_default();
        let ctx = ctx.clone();
        self.rom_rx = Some(crate::roman::start(items, key, region, move || ctx.request_repaint()));
    }

    fn rom_poll(&mut self, ctx: &egui::Context) {
        let mut got: Vec<(String, String)> = vec![];
        let mut end: Option<Result<(), String>> = None;
        let mut miss: Vec<String> = vec![];
        let mut nm_end = false;
        if let Some(rx) = &self.nm_rx {
            loop {
                match rx.try_recv() {
                    Ok(crate::names::Msg::Done(v)) => got.extend(v),
                    Ok(crate::names::Msg::Miss(v)) => miss.extend(v),
                    Ok(crate::names::Msg::Finished) => nm_end = true,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        nm_end = true;
                        break;
                    }
                }
            }
        }
        if !miss.is_empty() {
            db::miss_put_many(&self.db, &miss);
            self.rom_left = self.rom_left.saturating_sub(miss.len());
            self.status = format!("Looking up names: {} left", self.rom_left);
        }
        if let Some(rx) = &self.rom_rx {
            loop {
                match rx.try_recv() {
                    Ok(crate::roman::Msg::Done(v)) => got.extend(v),
                    Ok(crate::roman::Msg::Finished(r)) => end = Some(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if end.is_none() {
                            end = Some(Err("the job stopped".to_string()));
                        }
                        break;
                    }
                }
            }
        }
        if !got.is_empty() {
            db::roman_put_many(&self.db, &got);
            self.rom_left = self.rom_left.saturating_sub(got.len());
            self.status = if self.nm_rx.is_some() { format!("Looking up names: {} left", self.rom_left) } else { format!("Romanizing: {} left", self.rom_left) };
            crate::roman::insert(got);
        }
        if nm_end {
            // the name lookup is over: the Azure job (when a key is set) goes on with what is left
            self.nm_rx = None;
            self.status = "Name lookup finished, see names.log".to_string();
            self.rom_run(ctx);
        }
        if let Some(r) = end {
            self.rom_rx = None;
            match r {
                Ok(()) => self.say("Romanization finished"),
                Err(e) => {
                    self.say(&format!("Romanization stopped: {e}"));
                    self.flash_ms = 8000;
                }
            }
        }
    }

    /// Drops cached names that no song in the library uses any more.
    fn rom_prune(&mut self) {
        if self.songs.is_empty() {
            return;
        }
        let used = crate::roman::used(&self.songs);
        let cached = db::roman_load(&self.db);
        let gone: Vec<String> = cached.keys().filter(|k| !used.contains(k.as_str())).cloned().collect();
        if !gone.is_empty() {
            db::roman_del_many(&self.db, &gone);
        }
    }

    fn rom_clear_cache(&mut self, ctx: &egui::Context) {
        self.rom_set(ctx, false);
        db::roman_clear(&self.db);
        crate::roman::clear();
        self.say("Translation cache cleared, romanized names off");
    }

    fn rom_dlg_open(&mut self) {
        self.rom_dlg = Some(RomDlg { key: db::get_setting(&self.db, "rom_key").unwrap_or_default(), region: db::get_setting(&self.db, "rom_region").unwrap_or_default() });
    }

    fn rom_dlg_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.rom_dlg.take() else { return };
        let mut keep = true;
        let mut save = false;
        let m = egui::Modal::new(egui::Id::new("rom_dlg")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("Azure Translator key");
            ui.label("Used to romanize titles and artist names. They are sent to Microsoft. The key is stored on this PC only.");
            ui.add_space(10.0);
            ui.label("Key");
            ui.add(egui::TextEdit::singleline(&mut d.key).password(true).desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.label("Region, e.g. eastus (leave blank for a global resource)");
            ui.add(egui::TextEdit::singleline(&mut d.region).desired_width(f32::INFINITY));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if m.should_close() {
            keep = false;
        }
        if save {
            let key = d.key.trim().to_string();
            self.put("rom_key", &key);
            self.put("rom_region", &d.region.trim().to_lowercase());
            if !key.is_empty() {
                self.rom_set(ctx, true);
            }
        } else if keep {
            self.rom_dlg = Some(d);
        }
    }
}
