//! Wavy seek bar: port of music_player.html `sqDraw` (line ~4596).
//! Wavy while playing, flat when paused or dragged; upright pill handle, 8 px gap, straight remainder with an end dot.
//! Canvas = #sqw (32 px high). The invisible range input spans the whole canvas with a 16 px wide thumb, so value = (x - 8) / (w - 16).
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke};

pub struct SeekWave {
    amp: f32,
    ph: f32,
    last: Option<f64>,
}

impl SeekWave {
    /// Low CPU mode: the wave is flat at once (no ease-down frames).
    pub fn calm(&mut self) {
        self.amp = 0.0;
    }

    pub fn new() -> SeekWave {
        SeekWave { amp: 0.0, ph: 0.0, last: None }
    }

    /// Draws the bar into `rect` (32 px high) and handles the pointer. `frac` = position 0..1.
    /// Returns (picked fraction while the pointer is down, finished: released or clicked, still animating).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &egui::Ui, rect: Rect, frac: f32, enabled: bool, playing: bool, seeking: bool, now_ms: f64, ac: Color32) -> (Option<f32>, bool, bool) {
        let resp = ui.interact(rect, ui.scope_id().with(("bar", "seek")), Sense::drag());
        // sqDraw state
        let dt = self.last.map_or(16.0, |t| (now_ms - t).min(80.0)) as f32;
        self.last = Some(now_ms);
        let run = playing && !seeking;
        let goal = if run { 3.5 } else { 0.0 };
        self.amp += (goal - self.amp) * (1.0 - (-dt / 120.0).exp());
        if (goal - self.amp).abs() < 0.05 {
            self.amp = goal;
        }
        if run {
            self.ph = (self.ph + dt * 0.007) % std::f32::consts::TAU; // wrapped: a large f32 steps too coarsely
        }
        let animating = run || self.amp != goal;
        if !animating {
            self.last = None;
        }

        let (w, mid) = (rect.width(), rect.center().y);
        let l = rect.left();
        let x = 8.0 + frac.clamp(0.0, 1.0) * (w - 16.0);
        let end = w - 2.0;
        let gap = 8.0;
        let p = ui.painter_at(rect);
        let e = x - gap;
        if e > 2.5 {
            let mut pts = Vec::new();
            let mut i = 2.5f32;
            loop {
                let y = mid + (i * std::f32::consts::TAU / 36.0 - self.ph).sin() * self.amp * ((i - 2.5) / 14.0).min(1.0);
                pts.push(Pos2::new(l + i, y));
                if i >= e {
                    break;
                }
                i = (i + 2.0).min(e);
            }
            p.circle_filled(pts[0], 2.5, ac);
            p.circle_filled(pts[pts.len() - 1], 2.5, ac);
            p.add(egui::Shape::line(pts, Stroke::new(5.0, ac)));
        }
        if x + gap < end {
            p.rect_filled(Rect::from_min_max(Pos2::new(l + x + gap - 2.5, mid - 2.5), Pos2::new(l + end + 2.5, mid + 2.5)), 2.5, Color32::from_white_alpha(56));
            p.circle_filled(Pos2::new(l + end, mid), 2.0, ac);
        }
        let ph = if seeking { 32.0 } else { 24.0 };
        p.rect_filled(Rect::from_min_max(Pos2::new(l + x - 2.5, mid - ph / 2.0), Pos2::new(l + x + 2.5, mid + ph / 2.0)), 2.5, Color32::WHITE);

        let mut nv = None;
        if enabled && (resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked()) {
            if let Some(pp) = resp.interact_pointer_pos() {
                nv = Some(((pp.x - l - 8.0) / (w - 16.0).max(1.0)).clamp(0.0, 1.0)); // bar squeezed to nothing: no NaN (R312)
            }
        }
        if enabled {
            resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        (nv, enabled && (resp.drag_stopped() || resp.clicked()), animating)
    }
}
