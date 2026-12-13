//! Wheel scrolling of the library list and the queue: port of the HTML engine (rollScroll / springAdv / stepAdv / bounce /
//! edge glow). Wheel events over a list are taken out of the raw input, so egui's own scrolling never sees them.
//! User override of the HTML (it multiplies by 10 only in a narrow strip at the right edge): the distance grows from
//! WMUL at the middle of the pane to ES at the right edge.
use eframe::egui;

const SMT_FAST: f32 = 0.4; // glide time at the accel edge (HTML value)
const SMT_SLOW: f32 = 0.8; // glide time in the normal zone: half the speed per frame at the 30 fps cap, less smear
const HYS: f32 = 1.0;
const WMUL: f32 = 1.5; // distance per wheel pixel, left half of the pane
const MINV: f32 = 110.0;
const ES: f32 = 10.0; // distance per wheel pixel at the right edge
const STEP_ROWS: f32 = 5.0; // list panes, middle of the left half: one wheel notch = this many rows (over the cover: 1 row), landing on a row edge (no long smear at 30 fps)
const STEP_T: f32 = 0.1; // glide time of such a step
const RAMP_FROM: f32 = 0.5; // where the acceleration starts (0 = left edge, 1 = right edge)
const LINE_PX: f32 = 100.0; // one wheel notch (what the browser reports on Windows)

/// 0 in the normal zone, 1 at the right edge.
fn ramp(fx: f32) -> f32 {
    ((fx - RAMP_FROM) / (1.0 - RAMP_FROM)).clamp(0.0, 1.0)
}

fn multiplier(fx: f32, es: f32) -> f32 {
    WMUL + (es - WMUL) * ramp(fx)
}

pub struct Scroller {
    area: egui::Rect,
    layer: Option<egui::LayerId>,
    off: f32, // offset the list really had last frame
    max: f32,
    pending: Vec<(f32, bool)>, // wheel pixels, and whether the target snaps to a row edge
    running: bool,
    first: bool,
    pos: f32,
    sp: f32,
    sv: f32,
    stp: f32,
    tgt: f32,
    tu: f32,
    last: f32,
    moved: f32,
    bounced: bool,
    lv: f32,
    over: f32,
    ov: f32,
    springing: bool,
    spring_first: bool,
    es: f32, // multiplier at the right edge
    ppp: f32, // screen pixels per point, set every frame
    smt: f32, // glide time of the last wheel event
    rows: f32, // row height of a list pane (0 = free glide, no row steps)
    art_end: f32, // right edge of the cover in a row (lyrics: of the 1-line zone), points from the pane's left edge
    edges: Vec<f32>, // lyrics: offset of every line (sorted); empty in the list panes (equal rows) and the editor (free glide)
    acc: f32,  // notches not yet worth a step (touchpad)
    acc_fresh: bool, // acc changed since the last frame
    acc_t: f64,      // time of that frame
}

impl Scroller {
    pub fn new() -> Self {
        Scroller {
            area: egui::Rect::NOTHING,
            layer: None,
            off: 0.0,
            max: 0.0,
            pending: Vec::new(),
            running: false,
            first: false,
            pos: 0.0,
            sp: 0.0,
            sv: 0.0,
            stp: 0.0,
            tgt: 0.0,
            tu: 0.0,
            last: 0.0,
            moved: 0.0,
            bounced: false,
            lv: 0.0,
            over: 0.0,
            ov: 0.0,
            springing: false,
            spring_first: false,
            es: ES,
            ppp: 1.0,
            smt: SMT_SLOW,
            rows: 0.0,
            art_end: 0.0,
            edges: Vec::new(),
            acc: 0.0,
            acc_fresh: false,
            acc_t: 0.0,
        }
    }

    /// Takes a wheel event if it belongs to this list.
    pub fn wheel(&mut self, pos: egui::Pos2, top: Option<egui::LayerId>, unit: egui::MouseWheelUnit, dy: f32) -> bool {
        if dy == 0.0 || self.max <= 1.0 || self.layer.is_none() || top != self.layer || !self.area.contains(pos) {
            return false;
        }
        let px = match unit {
            egui::MouseWheelUnit::Point => 1.0,
            egui::MouseWheelUnit::Line => LINE_PX,
            egui::MouseWheelUnit::Page => self.area.height(),
        };
        let fx = ((pos.x - self.area.left()) / self.area.width().max(1.0)).clamp(0.0, 1.0);
        let over_art = pos.x - self.area.left() < self.art_end;
        if (self.rows > 0.0 || !self.edges.is_empty()) && (over_art || fx <= RAMP_FROM) {
            // left half of a list / lyrics: whole steps, 1 row (line) over the cover, STEP_ROWS from there to the middle
            let rows_per = if over_art { 1.0 } else { STEP_ROWS };
            let n = -match unit {
                egui::MouseWheelUnit::Line => dy,
                egui::MouseWheelUnit::Point => dy / LINE_PX,
                egui::MouseWheelUnit::Page => dy,
            };
            if self.acc * n < 0.0 {
                self.acc = 0.0; // turned round
            }
            self.acc += n;
            self.acc_fresh = true;
            let k = self.acc.trunc();
            if k != 0.0 {
                self.acc -= k;
                self.smt = STEP_T;
                self.pending.push((k * rows_per, true)); // a count of rows / lines
            }
            return true;
        }
        self.smt = SMT_SLOW + (SMT_FAST - SMT_SLOW) * ramp(fx);
        // egui: positive = towards the top; the HTML's deltaY is the other way round
        self.pending.push((-dy * px * multiplier(fx, self.es), false));
        true
    }

    /// Before the list is shown: returns the offset to set, if any. `req` (a jump from elsewhere) wins over the glide.
    pub fn pre(&mut self, ctx: &egui::Context, req: Option<f32>) -> Option<f32> {
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        self.ppp = ctx.pixels_per_point().max(0.5);
        let now = ctx.input(|i| i.time);
        if self.acc_fresh {
            self.acc_fresh = false;
            self.acc_t = now;
        } else if now - self.acc_t > 0.4 {
            self.acc = 0.0; // a leftover half notch must not turn into a step much later
        }
        if req.is_some() {
            self.running = false;
            self.pending.clear();
        }
        for (dy, snap) in std::mem::take(&mut self.pending) {
            self.roll(dy, snap);
        }
        let want = req.or_else(|| if self.running { self.step(dt) } else { None });
        if self.springing {
            let dt = if self.spring_first { 1.0 / 60.0 } else { dt };
            self.spring_first = false;
            self.over = (self.over + self.ov * dt).clamp(-110.0, 110.0);
            self.ov -= (self.ov * 2.0 * 12.5 + self.over * 156.0) * dt;
            if self.over.abs() < 0.3 {
                self.over = 0.0;
                self.ov = 0.0;
                self.springing = false;
            }
        }
        if self.running || self.springing {
            ctx.request_repaint();
        }
        want
    }

    pub fn hide(&mut self) {
        self.layer = None;
    }

    /// After the list is shown.
    pub fn post(&mut self, layer: egui::LayerId, area: egui::Rect, content_h: f32, off: f32) {
        self.layer = Some(layer);
        self.area = area;
        self.max = (content_h - area.height()).max(0.0);
        self.off = off;
    }

    /// Row height of a list pane and where its cover ends: the left half then scrolls in whole steps of rows. Call before `pre`.
    pub fn set_rows(&mut self, h: f32, art_end: f32) {
        self.rows = h.max(0.0);
        self.art_end = art_end;
    }

    /// Lyrics: offset of each line (ascending) and where the 1-line zone ends. The left half then scrolls in whole lines. Call before `pre`.
    pub fn set_edges(&mut self, tops: impl Iterator<Item = f32>, art_end: f32) {
        self.edges.clear();
        self.edges.extend(tops);
        self.art_end = art_end;
    }

    pub fn set_max_accel(&mut self, es: f32) {
        self.es = es;
    }

    /// Overscroll in points; positive = pulled past the bottom (the rows are drawn that much higher).
    pub fn over(&self) -> f32 {
        self.over
    }

    /// Nearest whole screen pixel. Whole points are not whole pixels at 110 / 125 % DPI, and text blurs between pixels.
    fn snap(&self, v: f32) -> f32 {
        (v * self.ppp).round() / self.ppp
    }

    fn bounce(&mut self, add: f32) {
        self.ov = (self.ov + add * 25.0 * (1.0 - self.over.abs() / 110.0).max(0.0)).clamp(-3600.0, 3600.0);
        if !self.springing {
            self.springing = true;
            self.spring_first = true;
        }
    }

    /// Target `n` rows (lines) from the one nearest to the current target: always an edge, or past an end (that bounces).
    fn step_target(&self, n: f32) -> f32 {
        let e = &self.edges;
        if e.is_empty() {
            return ((self.tu / self.rows.max(1.0)).round() + n) * self.rows;
        }
        let last = e.len() - 1;
        let p = e.partition_point(|&t| t < self.tu);
        let i = if p == 0 {
            0
        } else if p > last {
            last
        } else if self.tu - e[p - 1] < e[p] - self.tu {
            p - 1
        } else {
            p
        };
        let avg = if last > 0 { ((e[last] - e[0]) / last as f32).max(1.0) } else { 64.0 };
        let j = i as f32 + n;
        if j < 0.0 {
            e[0] + j * avg
        } else if j > last as f32 {
            e[last] + (j - last as f32) * avg
        } else {
            e[j as usize]
        }
    }

    fn roll(&mut self, dy: f32, to_row: bool) {
        let (off, lim) = (self.off, self.max);
        if self.running && (off - self.last).abs() > 2.0 {
            self.running = false;
        }
        if !self.running {
            self.pos = self.snap(off);
            self.sp = off;
            self.tgt = off;
            self.tu = off;
            self.last = off;
            self.sv = 0.0;
            self.stp = 0.0;
            self.moved = 0.0;
            self.bounced = false;
            self.lv = 0.0;
        }
        let want = if to_row { self.step_target(dy) } else { self.tu + dy };
        self.tgt = want.clamp(0.0, lim);
        let at_end = if want < self.tgt { off <= 0.5 } else { off >= lim - 0.5 };
        if want != self.tgt && at_end {
            self.bounce((want - self.tgt) * 0.8); // already at that end: bounce at once
            self.tu = self.tgt;
        } else {
            self.tu = want.clamp(-3000.0, lim + 3000.0); // unclamped, so a fast glide reaches the end still moving
        }
        if !self.running {
            self.running = true;
            self.first = true;
            self.sv = (self.tgt - self.pos) / self.smt;
        }
    }

    fn step(&mut self, dt: f32) -> Option<f32> {
        if (self.off - self.last).abs() > 2.0 {
            self.running = false; // something else moved the list (scrollbar, jump, new list): let that win
            return None;
        }
        // the wheel event woke the app up: the first step is one normal frame
        let dt = if self.first { dt.min(1.0 / 60.0) } else { dt };
        self.first = false;
        let mx = self.max;
        self.tgt = self.tgt.min(mx);
        if mx == 0.0 {
            self.tu = self.tgt;
        }
        // critically damped spring towards the target
        let w = 2.0 / self.smt;
        let c1 = self.sp - self.tu;
        let c2 = self.sv + w * c1;
        let e = (-w * dt).exp();
        let p0 = self.sp;
        let dir = if self.tu >= p0 { 1.0 } else { -1.0 };
        let mv = MINV * dt;
        self.sv = (c2 - w * (c1 + c2 * dt)) * e;
        self.sp = self.tu + (c1 + c2 * dt) * e;
        if (self.sp - p0) * dir >= 0.0 && (self.sp - p0) * dir < mv {
            self.sp = p0 + dir * mv;
            self.sv = dir * MINV;
        }
        if (self.tu - self.sp) * dir <= 0.0 || ((self.sp - self.tu).abs() < 0.05 && self.sv.abs() < 3.0) {
            self.sp = self.tu;
            self.sv = 0.0;
        }
        if self.sp < 0.0 || self.sp > mx {
            let v = self.sv;
            self.sp = if self.sp < 0.0 { 0.0 } else { mx };
            self.sv = 0.0;
            self.tu = self.sp;
            self.tgt = self.sp;
            self.bounce(if v < 0.0 { -1.0 } else { 1.0 } * (v.abs() * 0.012).max(70.0)); // reached an end still moving
            self.bounced = true;
        }
        // whole-pixel stepper (k and need in screen pixels)
        let p_before = self.pos;
        let mut k = self.stp;
        let need = (self.sp - self.pos) * self.ppp;
        if need - k > HYS {
            k += 1.0;
        } else if need - k < -HYS {
            k -= 1.0;
        }
        if (need - k).abs() > 3.0 {
            k = need.round();
        }
        if self.sp == self.tu && (self.tu - self.pos).abs() * self.ppp <= k.abs().max(1.5) {
            self.pos = self.snap(self.tu);
            k = 0.0;
        } else {
            self.pos = self.snap(self.pos + k / self.ppp); // stays exactly on the pixel grid, no float drift
        }
        self.stp = k;
        let done = self.sp == self.tu && self.pos == self.snap(self.tu);
        if done && self.tgt >= mx {
            self.pos = mx;
        }
        self.pos = self.pos.clamp(0.0, mx);
        self.moved += (self.pos - p_before).abs();
        if dt > 0.0 && self.pos != p_before {
            self.lv = (self.pos - p_before) / dt;
        }
        if done && !self.bounced && mx > 0.0 && self.moved > 2.0 && (self.pos >= mx - 0.5 || self.pos <= 0.5) {
            self.bounced = true;
            let sign = if self.pos <= 0.5 { -1.0 } else { 1.0 };
            self.bounce(sign * (self.lv.abs() * 0.012).max(70.0)); // gliding to either end bounces
        }
        self.last = self.pos;
        self.running = !done;
        Some(self.pos)
    }

    /// Accent glow at the pulled edge: 90 px tall radial gradient (62 % of the width), centred in the pane (user; the HTML follows the pointer).
    pub fn glow(&self, painter: &egui::Painter, area: egui::Rect, accent: egui::Color32) {
        if self.over == 0.0 {
            return;
        }
        let k = (self.over.abs() / 40.0).min(1.0);
        let top = self.over < 0.0;
        let h = 90.0 * (0.55 + 0.45 * k);
        let rx = area.width() * 0.62;
        let c = egui::pos2(area.center().x, if top { area.top() } else { area.bottom() });
        let sy = if top { 1.0 } else { -1.0 };
        let col = |a: f32| egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (a * k * 0.85 * 255.0).round() as u8);
        const SEG: u32 = 32;
        let mut m = egui::Mesh::default();
        m.colored_vertex(c, col(0.6));
        for (r, a) in [(0.48, 0.22), (0.74, 0.0)] {
            for i in 0..=SEG {
                let t = std::f32::consts::PI * i as f32 / SEG as f32;
                m.colored_vertex(c + egui::vec2(t.cos() * rx * r, sy * t.sin() * h * r), col(a));
            }
        }
        let ring = SEG + 1;
        for i in 0..SEG {
            let a = 1 + i;
            let b = a + ring;
            m.add_triangle(0, a, a + 1);
            m.add_triangle(a, b, b + 1);
            m.add_triangle(a, b + 1, a + 1);
        }
        painter.with_clip_rect(area.intersect(painter.clip_rect())).add(egui::Shape::mesh(m));
    }
}
