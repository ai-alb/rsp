// Noto fonts offer (v5.79). Included in app.rs. `noto.rs` has the file list, the check and the download.
impl App {
    /// A song (its tags or its lyrics) has an Indian script without its Noto font: show the offer, once per run. Never again after Cancel.
    fn noto_ask(&mut self) {
        if self.noto_asked || self.noto_rx.is_some() || self.ly_ask.is_some() || db::get_setting(&self.db, "notoNo").is_some() {
            return;
        }
        let miss = crate::noto::missing();
        if !miss.is_empty() {
            self.noto_asked = true;
            self.ly_ask = Some(LyAsk::NotoGet(miss));
        }
    }

    /// The lyrics of the showing song were read: look at their text.
    fn noto_doc(&mut self) {
        let d = &self.ly.doc;
        if crate::noto::needed(d.synced.iter().map(|(_, t)| t.as_str()).chain(d.plain.iter().map(String::as_str))) {
            self.noto_ask();
        }
    }

    /// "Download Noto fonts" in the + menu: downloads every face Windows lacks, no question (also after Cancel in the offer).
    fn noto_menu(&mut self, ctx: &egui::Context) {
        if self.noto_rx.is_some() {
            self.say("Noto fonts are downloading");
            return;
        }
        let miss = crate::noto::missing();
        if miss.is_empty() {
            self.say("All Noto fonts are installed in Windows");
            return;
        }
        self.noto_asked = true; // no offer box while this download runs
        self.noto_start(ctx, miss);
    }

    /// OK in the offer: the download runs on a worker thread, `noto_poll` picks the answer up.
    fn noto_start(&mut self, ctx: &egui::Context, idx: Vec<usize>) {
        let (tx, rx) = channel();
        self.noto_rx = Some(rx);
        self.say(&format!("Downloading Noto fonts ({:.0} MB)...", crate::noto::mb(&idx)));
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::noto::download(&idx));
            c.request_repaint();
        });
    }

    /// Once per frame: the download ended. Done: the box that opens the folder. Failed: a message.
    fn noto_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.noto_rx.take() else { return };
        match rx.try_recv() {
            Ok(Ok(dir)) => self.ly_ask = Some(LyAsk::NotoDone(dir.display().to_string())),
            Ok(Err(e)) => self.say(&format!("Noto download failed: {e}")),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.noto_rx = Some(rx);
                rp_after(ctx, Duration::from_millis(500)); // safety net only: the worker wakes the UI when it ends
            }
            Err(_) => self.say("Noto download failed"),
        }
    }
}
