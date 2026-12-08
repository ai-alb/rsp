// Romanized names: on / off and the cache (roman.rs holds the table). Offline only. Included in app.rs.

impl App {
    fn rom_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::roman::is_on();
        self.rom_set(ctx, on);
        let hint = on && !crate::jadict::installed() && self.songs.iter().any(|s| crate::japanese::has(&s.title) || crate::japanese::has(&s.artist));
        self.say(if hint { "Romanized names on \u{b7} kanji need the Japanese dictionary (menu)" } else if on { "Romanized names on" } else { "Romanized names off" });
    }

    fn rom_set(&mut self, ctx: &egui::Context, on: bool) {
        crate::roman::set_on(on);
        self.put("rom", if on { "1" } else { "0" });
        ctx.request_repaint();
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
        self.say("Name cache cleared, romanized names off");
    }
}
