// Romanized names: on / off and the cache (roman.rs holds the table). Offline only. Included in app.rs.

impl App {
    fn rom_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::roman::is_on();
        self.rom_set(ctx, on);
        self.say(if on { "Romanized names, English titles, albums and lyric lines on \u{b7} online (Google / Edge)" } else { "Original names, titles and albums" });
    }

    fn rom_set(&mut self, ctx: &egui::Context, on: bool) {
        crate::roman::set_on(on);
        self.put("rom", if on { "1" } else { "0" });
        self.dirty = true; // the A-Z strip follows the names shown (R116)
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

    fn trans_official_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::official_tags_on();
        crate::trans::set_official_tags(on);
        self.put("offt", if on { "1" } else { "0" });
        self.say(if on { "Official English titles and albums on \u{b7} iTunes first, then the machine translation" } else { "Official English titles and albums off \u{b7} machine translation only" });
        ctx.request_repaint();
    }

    fn trans_lyrics_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::lyrics_on();
        crate::trans::set_lyrics(on);
        self.put("lytr", if on { "1" } else { "0" });
        self.say(if on { "Lyrics: English line under each line on" } else { "Lyrics: English line under each line off" });
        ctx.request_repaint();
    }

    fn trans_ctx_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::context_on();
        crate::trans::set_context(on);
        self.put("transctx", if on { "1" } else { "0" });
        self.say(if on { "Lyrics are translated as a whole song (with context)" } else { "Lyrics are translated line by line" });
        ctx.request_repaint();
    }

    fn trans_netease_toggle(&mut self, ctx: &egui::Context) {
        let on = !crate::trans::netease_on();
        crate::trans::set_netease(on);
        self.put("nete", if on { "1" } else { "0" });
        if !on {
            // the online translator takes over: translate this song's lines again, whatever an older run kept for them
            let lines: Vec<String> = if self.ly.doc.synced.is_empty() { self.ly.doc.plain.clone() } else { self.ly.doc.synced.iter().map(|l| l.1.clone()).collect() };
            let mut keys: Vec<String> = lines.iter().flat_map(|l| [l.clone(), l.trim().to_string()]).collect();
            keys.sort();
            keys.dedup();
            db::trans_del_many(&self.db, &keys);
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            crate::trans::forget(&refs);
        }
        self.say(if on { "Lyrics: NetEase translation is used when a song has one" } else { "Lyrics: NetEase translation is not used, the online translator is" });
        ctx.request_repaint();
    }

    fn trans_clear_cache(&mut self, ctx: &egui::Context) {
        crate::trans::set_on(false);
        self.put("trans", "0");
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

    /// Opens `names.txt` (made with a short help text when missing) in the text editor.
    fn names_edit(&mut self) {
        let p = crate::roman::over_path();
        if !p.exists() {
            let _ = std::fs::write(&p, "# One name per line: original name = English name\n# Example: \u{c544}\u{c774}\u{c720} = IU\n# Used with O on. Save the file, then use Reload name overrides in the menu.\n");
        }
        #[cfg(windows)]
        let _ = std::process::Command::new("notepad").arg(&p).spawn();
        #[cfg(not(windows))]
        let _ = std::process::Command::new("xdg-open").arg(&p).spawn();
        self.say("Name overrides: edit, save, then Reload name overrides");
    }

    fn names_reload(&mut self, ctx: &egui::Context) {
        let n = crate::roman::over_load();
        self.say(&format!("Name overrides loaded: {n}"));
        ctx.request_repaint();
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
