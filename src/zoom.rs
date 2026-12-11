// Text size (whole-UI zoom, setting `zoom`): Ctrl + / Ctrl - / Ctrl 0 and the + menu item. Included in app.rs.
// The window keeps its pixel size when the zoom changes, but grows (not maximised) when the new minimum (MIN_W x MIN_H points = x zoom px)
// is larger; the minimum is re-sent so the layout never gets smaller than the phone layout needs. The saved window size is stored in logical pixels (points x zoom), see `win`.

const ZSTEPS: [f32; 3] = [1.0, 1.1, 1.25]; // index 0 = 100 %

/// The saved zoom, snapped to a step.
fn zoom_load(db: &rusqlite::Connection) -> f32 {
    let z: f32 = db::get_setting(db, "zoom").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    ZSTEPS.iter().copied().min_by(|a, b| (a - z).abs().total_cmp(&(b - z).abs())).unwrap_or(1.0)
}

impl App {
    /// Apply and save a zoom value (also the minimum window size in points).
    fn zoom_set(&mut self, ctx: &egui::Context, z: f32) {
        let old = self.zoom;
        let (cur, maxed) = ctx.input(|i| (i.viewport().inner_rect.map(|r| r.size()), i.viewport().maximized.unwrap_or(false)));
        self.zoom = z;
        ctx.set_zoom_factor(z);
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(crate::MIN_W, crate::MIN_H)));
        // a minimum alone does not resize a window that is already smaller: grow it to the new minimum (points at the new zoom)
        if let (Some(s), false) = (cur, maxed) {
            let (w, h) = (s.x * old / z, s.y * old / z);
            if w < crate::MIN_W - 0.5 || h < crate::MIN_H - 0.5 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w.max(crate::MIN_W), h.max(crate::MIN_H))));
            }
        }
        self.put("zoom", &format!("{z}"));
        self.say(&format!("Text size {} %", (z * 100.0).round()));
    }

    /// dir > 0 larger, dir < 0 smaller, 0 = 100 %.
    fn zoom_step(&mut self, ctx: &egui::Context, dir: i32) {
        let i = ZSTEPS.iter().position(|s| (*s - self.zoom).abs() < 0.001).unwrap_or(0) as i32;
        let n = if dir == 0 { 0 } else { (i + dir.signum()).clamp(0, ZSTEPS.len() as i32 - 1) };
        let z = ZSTEPS[n as usize];
        if (z - self.zoom).abs() > 0.001 {
            self.zoom_set(ctx, z);
        } else if dir == 0 {
            self.say("Text size 100 %");
        }
    }

    /// Ctrl + / Ctrl - / Ctrl 0 (egui's own, unsaved zoom keys are switched off in `App::new`).
    fn zoom_keys(&mut self, ctx: &egui::Context) {
        let m = egui::Modifiers::COMMAND;
        let (up, down, reset) = ctx.input_mut(|i| {
            (
                i.consume_key(m, egui::Key::Plus) || i.consume_key(m, egui::Key::Equals),
                i.consume_key(m, egui::Key::Minus),
                i.consume_key(m, egui::Key::Num0),
            )
        });
        if up {
            self.zoom_step(ctx, 1);
        } else if down {
            self.zoom_step(ctx, -1);
        } else if reset {
            self.zoom_step(ctx, 0);
        }
    }
}
