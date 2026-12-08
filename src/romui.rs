// Human English names: on / off, the background lookup and the cache (roman.rs holds the table, names.rs does the lookups). Included in app.rs.

impl App {
    fn rom_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::roman::is_on();
        self.rom_set(ctx, on);
        self.say(if on { "English names on" } else { "English names off" });
    }

    fn rom_set(&mut self, ctx: &egui::Context, on: bool) {
        crate::roman::set_on(on);
        self.put("rom", if on { "1" } else { "0" });
        self.nm_rx = None;
        if on {
            self.rom_run(ctx);
        }
        ctx.request_repaint();
    }

    /// Looks up artist names (no key). One job at a time.
    fn rom_run(&mut self, ctx: &egui::Context) {
        if !crate::roman::is_on() || self.nm_rx.is_some() {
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
        // then the titles, from the chosen source
        let titles = crate::roman::titles(&self.songs, &skip);
        if titles.is_empty() {
            return;
        }
        self.rom_left = titles.len();
        self.nm_tried.extend(titles.iter().map(|t| t.0.clone()));
        let prov = self.rom_prov();
        let ctx = ctx.clone();
        self.nm_rx = Some(crate::names::start_titles(titles, prov, move || ctx.request_repaint()));
    }

    fn rom_prov(&self) -> crate::names::Prov {
        crate::names::Prov::load(&db::get_setting(&self.db, "rom_prov").unwrap_or_default())
    }

    /// Shift+O: next source for English titles. Misses are forgotten so the new source gets a try.
    fn rom_prov_cycle(&mut self, ctx: &egui::Context) {
        let p = self.rom_prov().next();
        self.put("rom_prov", p.id());
        self.nm_rx = None;
        self.nm_tried.clear();
        db::miss_clear(&self.db);
        self.say(&format!("English names from: {}", p.label()));
        self.flash_ms = 3000;
        if crate::roman::is_on() {
            self.rom_run(ctx);
        }
        ctx.request_repaint();
    }

    fn rom_poll(&mut self, ctx: &egui::Context) {
        let mut got: Vec<(String, String)> = vec![];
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
        if !got.is_empty() {
            db::roman_put_many(&self.db, &got);
            self.rom_left = self.rom_left.saturating_sub(got.len());
            self.status = format!("Looking up names: {} left", self.rom_left);
            crate::roman::insert(got);
        }
        if nm_end {
            self.nm_rx = None;
            self.status = "Name lookup finished, see names.log".to_string();
            self.rom_run(ctx); // artists done: the titles follow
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
        self.say("Name cache cleared, English names off");
    }
}
