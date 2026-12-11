//! Visualiser: port of music_player.html `drawWave` (lively oscilloscope with a trailing echo).
//! 160 points eased toward the waveform, auto-gain (rises at once, halves every 1.2 s), soft clip (tanh), taper sin^.25,
//! zero-crossing lock, echo trace, 25 % fill and a 2.2 px main line; pausing eases everything back to a flat accent line.
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

const NP: usize = 160;
pub const WAVE_LEN: usize = 2048; // analyser fftSize; the HTML uses the first half (cnt = 1024) after a rising zero crossing

pub struct Viz {
    pts: [f32; NP],
    pts2: [f32; NP],
    tgt: [f32; NP],
    taper: [f32; NP],
    wpk: f32,
    amp_s: f32,
    last_v: Option<f64>, // time (ms) of the last state step; the HTML's lastV
}

impl Viz {
    pub fn new() -> Viz {
        let mut taper = [0.0f32; NP];
        for (j, t) in taper.iter_mut().enumerate() {
            *t = (std::f32::consts::PI * j as f32 / (NP - 1) as f32).sin().powf(0.25);
        }
        Viz { pts: [0.0; NP], pts2: [0.0; NP], tgt: [0.0; NP], taper, wpk: 24.0, amp_s: 0.0, last_v: None }
    }

    /// One state step (the HTML drawWave maths before drawing): waveform -> 160 targets, auto-gain, eased gain, main and echo easing.
    fn step(&mut self, live: bool, wave: Option<&[f32]>, dt: f32, mid: f32) {
        if let (true, Some(w)) = (live, wave) {
            let byte = |i: usize| (128.0 + 128.0 * w[i]).floor().clamp(0.0, 255.0);
            let cnt = WAVE_LEN >> 1;
            let bin = cnt as f32 / NP as f32;
            let mut s = 0usize;
            for i in 1..cnt {
                if byte(i - 1) < 128.0 && byte(i) >= 128.0 {
                    s = i;
                    break;
                }
            }
            let mut m = 0.0f32;
            for j in 0..NP {
                let a0 = s + (j as f32 * bin).floor() as usize;
                let a1 = (s + ((j + 1) as f32 * bin).floor() as usize).min(WAVE_LEN);
                let mut sum = 0.0f32;
                for k in a0..a1 {
                    sum += byte(k) - 128.0;
                }
                let v = if a1 > a0 { sum / (a1 - a0) as f32 } else { 0.0 };
                self.tgt[j] = v;
                m = m.max(v.abs());
            }
            self.wpk = m.max(self.wpk * 0.5f32.powf(dt / 1200.0)).max(12.0);
        } else {
            self.tgt = [0.0; NP];
        }
        let k_a = 1.0 - (-dt / 300.0).exp();
        let want = mid * 1.3 / self.wpk;
        self.amp_s = if self.amp_s != 0.0 { self.amp_s + (want - self.amp_s) * k_a } else { want };
        let k = 1.0 - (-dt / if live { 36.0 } else { 220.0 }).exp();
        let k2 = 1.0 - (-dt / if live { 150.0 } else { 320.0 }).exp();
        for j in 0..NP {
            self.pts[j] += (self.tgt[j] - self.pts[j]) * k;
            self.pts2[j] += (self.tgt[j] - self.pts2[j]) * k2;
        }
    }

    /// Draws into `rect` (the #cv canvas). `wave` = last WAVE_LEN mono samples (-1..1) while playing. `now_ms` = frame time in ms. Returns true while
    /// the trace is still moving (the caller keeps repainting until it has faded out).
    /// Like the HTML `viz()`, the state only advances when >= 20 ms have passed since the last step (about 33 ms at 60 Hz, dt = the elapsed time, max 80);
    /// frames in between repaint the same state. This matters for the swing: the main trace eases toward a jumpy target, so more and smaller steps
    /// (a 144 Hz screen) would average it out and make the wave much flatter than in the HTML.
    /// Low CPU mode: the resting picture of `draw` (faint line, accent line on top) with no state steps and no repaint.
    pub fn flat(&mut self, ui: &egui::Ui, rect: Rect, ac: Color32) {
        let p = ui.painter_at(rect);
        let my = rect.center().y;
        self.pts = [0.0; NP];
        self.pts2 = [0.0; NP];
        self.last_v = None;
        p.line_segment([Pos2::new(rect.left(), my), Pos2::new(rect.right(), my)], Stroke::new(1.0, Color32::from_white_alpha(31)));
        p.line_segment([Pos2::new(rect.left(), my), Pos2::new(rect.right(), my)], Stroke::new(2.0, ac));
    }

    pub fn draw(&mut self, ui: &egui::Ui, rect: Rect, playing: bool, wave: Option<&[f32]>, now_ms: f64, ac: Color32) -> bool {
        let p = ui.painter_at(rect);
        let mid = rect.height() / 2.0;
        let my = rect.center().y;
        let live = playing && wave.is_some();
        let step_dt = match self.last_v {
            None => Some(16.0f32),
            Some(t) => {
                let e = now_ms - t;
                if e >= 20.0 { Some(e.min(80.0) as f32) } else { None }
            }
        };
        if let Some(dt) = step_dt {
            self.last_v = Some(now_ms);
            self.step(live, wave, dt, mid);
        }
        let mut mx = 0.0f32;
        for j in 0..NP {
            mx = mx.max(self.pts[j].abs()).max(self.pts2[j].abs());
        }
        let (l, r) = (rect.left(), rect.right());
        p.line_segment([Pos2::new(l, my), Pos2::new(r, my)], Stroke::new(1.0, Color32::from_white_alpha(31)));
        if mx * self.amp_s <= 0.5 {
            self.pts = [0.0; NP];
            self.pts2 = [0.0; NP];
            p.line_segment([Pos2::new(l, my), Pos2::new(r, my)], Stroke::new(2.0, ac));
            self.last_v = None; // HTML: lastV = 0 when the loop stops
            return false;
        }
        let lim = mid * 0.95;
        let amp = self.amp_s;
        let w = rect.width();
        let xs = |j: usize| l + j as f32 / (NP - 1) as f32 * w;
        let taper = self.taper;
        let ys = |pp: &[f32; NP], j: usize| my - lim * (pp[j] * amp * taper[j] / lim).tanh();
        // canvas path: moveTo(0,Y0), quadraticCurveTo(X(j),Y(j), mid of j and j+1) for j = 1..NP-2, lineTo(cw, Y(NP-1))
        let trace = |pp: &[f32; NP]| -> Vec<Pos2> {
            let mut v = Vec::with_capacity(NP * 6);
            let mut cur = Pos2::new(xs(0), ys(pp, 0));
            v.push(cur);
            for j in 1..NP - 1 {
                let c = Pos2::new(xs(j), ys(pp, j));
                let e = Pos2::new((xs(j) + xs(j + 1)) / 2.0, (ys(pp, j) + ys(pp, j + 1)) / 2.0);
                for st in 1..=5 {
                    let t = st as f32 / 5.0;
                    let a = (1.0 - t) * (1.0 - t);
                    let b = 2.0 * (1.0 - t) * t;
                    let cc = t * t;
                    v.push(Pos2::new(a * cur.x + b * c.x + cc * e.x, a * cur.y + b * c.y + cc * e.y));
                }
                cur = e;
            }
            v.push(Pos2::new(r, ys(pp, NP - 1)));
            v
        };
        let echo = trace(&self.pts2);
        p.add(Shape::line(echo, Stroke::new(1.5, ac.gamma_multiply(0.35))));
        let main = trace(&self.pts);
        let fill = ac.gamma_multiply(0.25);
        let mut mesh = egui::epaint::Mesh::default();
        for pair in main.windows(2) {
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(pair[0].x, my), fill);
            mesh.colored_vertex(pair[0], fill);
            mesh.colored_vertex(pair[1], fill);
            mesh.colored_vertex(Pos2::new(pair[1].x, my), fill);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        p.add(Shape::mesh(mesh));
        p.add(Shape::line(main, Stroke::new(2.2, ac)));
        true
    }
}
