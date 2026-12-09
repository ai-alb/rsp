// Temporary diagnostic (v1.7t, user 2026-12-09): frame times while the window is moved, to find why a move looks choppy at 144 Hz.
// While the window position changes, one line per frame is kept in memory; when the move stops they are appended to `move.log` in the data folder.
// Remove after the cause is found.
static UI_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Measures how long `ui` takes (stored when it ends).
struct UiTime(Instant);

impl Drop for UiTime {
    fn drop(&mut self) {
        UI_US.store(self.0.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}

impl App {
    fn move_log(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = self.mv_last.map_or(0.0, |t| now.duration_since(t).as_secs_f64() * 1000.0);
        self.mv_last = Some(now);
        let pos = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
        let moving = pos.is_some() && self.mv_pos.is_some() && pos != self.mv_pos;
        self.mv_pos = pos;
        if moving {
            if self.mv_buf.len() < 3000 {
                let ui_ms = UI_US.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0;
                self.mv_buf.push(format!("dt {dt:.1} ms, previous ui {ui_ms:.1} ms, playing {}", self.engine.as_ref().is_some_and(|e| e.is_playing())));
            }
            ctx.request_repaint_after(Duration::from_millis(250)); // a frame after the move ends writes the file
        } else if !self.mv_buf.is_empty() {
            use std::io::Write;
            let mut text = format!("--- move, {} frames\n", self.mv_buf.len());
            for l in self.mv_buf.drain(..) {
                text.push_str(&l);
                text.push('\n');
            }
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(db::data_dir().join("move.log")) {
                let _ = f.write_all(text.as_bytes());
            }
        }
    }
}
