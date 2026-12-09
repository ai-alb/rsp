// Romanized names: on / off and the cache (roman.rs holds the table). Offline only. Included in app.rs.

impl App {
    fn rom_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::roman::is_on();
        self.rom_set(ctx, on);
        let hint = on && !crate::jadict::installed() && self.songs.iter().any(|s| crate::japanese::has(&s.artist));
        self.say(if hint { "Romanized names on \u{b7} kanji need the Japanese dictionary (menu)" } else if on { "Romanized names on" } else { "Romanized names off" });
    }

    fn rom_set(&mut self, ctx: &egui::Context, on: bool) {
        crate::roman::set_on(on);
        self.put("rom", if on { "1" } else { "0" });
        ctx.request_repaint();
    }

    fn official_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::official::is_on();
        crate::official::set_on(on);
        self.put("official", if on { "1" } else { "0" });
        self.say(if on && !crate::roman::is_on() {
            "Official artist names on \u{b7} online (MusicBrainz) \u{b7} shown with romanized names (O)"
        } else if on {
            "Official artist names on \u{b7} online (MusicBrainz)"
        } else {
            "Official artist names off"
        });
        ctx.request_repaint();
    }

    fn trans_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::is_on();
        crate::trans::set_on(on);
        self.put("trans", if on { "1" } else { "0" });
        self.say(if on { "English titles and albums on \u{b7} online (Google / Edge)" } else { "English titles and albums off" });
        ctx.request_repaint();
    }

    fn trans_replace_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::replace_on();
        crate::trans::set_replace(on);
        self.put("transrep", if on { "1" } else { "0" });
        if on && !crate::trans::is_on() {
            crate::trans::set_on(true);
            self.put("trans", "1");
        }
        self.say(if on { "English replaces titles and albums \u{b7} online (Google / Edge) \u{b7} tags in the files unchanged" } else { "Original titles and albums shown" });
        ctx.request_repaint();
    }

    fn trans_clear_cache(&mut self, ctx: &egui::Context) {
        crate::trans::set_on(false);
        crate::trans::set_replace(false);
        self.put("trans", "0");
        self.put("transrep", "0");
        db::trans_clear(&self.db);
        crate::trans::clear();
        self.say("Translation cache cleared, English titles off");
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
        db::official_clear(&self.db);
        crate::roman::clear();
        crate::official::clear();
        self.say("Name cache cleared, romanized names off");
    }
}
