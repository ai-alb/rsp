// Switches of the online lyrics translation (trans.rs) and the cache. Included in app.rs.

impl App {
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
        db::trans_clear(&self.db);
        crate::trans::clear();
        self.say("Translation cache cleared");
        ctx.request_repaint();
    }
}
