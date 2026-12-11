//! Queue drag-to-reorder, port of qdDrop / qdLayout / qdLoop / qdEnd (music_player.html 3659-3697).
//! Positions are in list content coordinates (0 = top of the first row), like the HTML's scroller.

use std::collections::HashMap;

/// CSS `transform .1s ease-out` while dragging, `.14s ease-out` for the final glide.
const SLIDE: f64 = 0.1;
const GLIDE: f64 = 0.14;
/// The queue is changed this long after the release (HTML setTimeout 150).
const COMMIT: f64 = 0.15;
/// Autoscroll zone at the top / bottom edge, and its speed (px per second at the edge, 60 Hz feel of the HTML: 24 px x 60).
/// Per second, not per frame: the same on every screen and at any frame rate (R342).
const ZONE: f32 = 48.0;
const SPEED: f32 = 1440.0;

#[derive(Clone, Copy)]
struct Anim {
    from: f32,
    to: f32,
    t0: f64,
    dur: f64,
}

impl Anim {
    fn at(&self, now: f64) -> f32 {
        let x = ((now - self.t0) / self.dur).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * ease_out(x)
    }
}

/// CSS `ease-out` = cubic-bezier(0, 0, .58, 1). Solved by bisection once into a table, then read with linear interpolation.
fn ease_out(x: f32) -> f32 {
    const N: usize = 128;
    static TABLE: std::sync::OnceLock<[f32; N + 1]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut out = [0.0f32; N + 1];
        for (i, slot) in out.iter_mut().enumerate() {
            let x = i as f32 / N as f32;
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..24 {
                let t = (lo + hi) / 2.0;
                let bx = 3.0 * (1.0 - t) * t * t * 0.58 + t * t * t;
                if bx < x {
                    lo = t;
                } else {
                    hi = t;
                }
            }
            let t = (lo + hi) / 2.0;
            *slot = 3.0 * (1.0 - t) * t * t + t * t * t;
        }
        out
    });
    let p = x.clamp(0.0, 1.0) * N as f32;
    let i = (p as usize).min(N - 1);
    let f = p - i as f32;
    table[i] + (table[i + 1] - table[i]) * f
}

struct Settle {
    t0: f64,
    to: usize,
    commit: bool,
}

pub struct QueueDrag {
    /// row being dragged
    pub j: usize,
    /// queue length at the start (the drag is dropped if the queue changes)
    pub n: usize,
    row_h: f32,
    /// last pointer y on screen, and y at the press
    pub y: f32,
    y0: f32,
    /// pointer offset inside the dragged row
    grab: f32,
    /// moved 5 px: it is a drag, not a press
    pub go: bool,
    /// content y of the dragged row's top
    top: f32,
    /// slot the row would land in
    to: usize,
    anims: HashMap<usize, Anim>,
    settle: Option<Settle>,
}

impl QueueDrag {
    pub fn new(j: usize, n: usize, row_h: f32, y: f32) -> Self {
        Self { j, n, row_h, y, y0: y, grab: 0.0, go: false, top: j as f32 * row_h, to: j, anims: HashMap::new(), settle: None }
    }

    pub fn settling(&self) -> bool {
        self.settle.is_some()
    }

    /// Pointer moved. `view_top` / `scroll` are those of the list, used to fix the grab offset when the drag starts.
    pub fn pointer(&mut self, y: f32, view_top: f32, scroll: f32) {
        self.y = y;
        if !self.go && (y - self.y0).abs() >= 5.0 {
            self.grab = (self.y0 - view_top + scroll) - self.j as f32 * self.row_h;
            self.go = true;
        }
    }

    /// Pixels to scroll this frame (negative = up) while the pointer is near or beyond an edge. `dt` = seconds since the last frame.
    pub fn autoscroll(&self, view_top: f32, view_bottom: f32, dt: f32) -> f32 {
        if !self.go || self.settling() {
            return 0.0;
        }
        // R292: in a very short list the two zones must not overlap, or the lower one is never reached
        let zone = ZONE.min((view_bottom - view_top) / 3.0);
        if zone <= 0.0 {
            return 0.0;
        }
        if self.y < view_top + zone {
            -((view_top + zone - self.y) / zone * SPEED * dt).ceil()
        } else if self.y > view_bottom - zone {
            ((self.y - (view_bottom - zone)) / zone * SPEED * dt).ceil()
        } else {
            0.0
        }
    }

    /// New dragged position from the pointer (call with the screen y of the list content's top).
    pub fn update(&mut self, content_top: f32) {
        if !self.go || self.settling() {
            return;
        }
        let last = self.n.saturating_sub(1);
        self.top = (self.y - content_top - self.grab).clamp(0.0, last as f32 * self.row_h);
        self.to = (((self.top + self.row_h / 2.0) / self.row_h).floor().max(0.0) as usize).min(last);
    }

    /// Where row `k` (not the dragged one) belongs right now: it moves continuously as the dragged row passes.
    fn push(&self, k: usize) -> f32 {
        let (rh, kf) = (self.row_h, k as f32);
        if k > self.j {
            -rh * ((self.top + rh - kf * rh) / rh).clamp(0.0, 1.0)
        } else {
            rh * (((kf + 1.0) * rh - self.top) / rh).clamp(0.0, 1.0)
        }
    }

    /// Vertical offset of row `k` this frame.
    pub fn offset(&mut self, k: usize, now: f64) -> f32 {
        if !self.go {
            return 0.0;
        }
        if k == self.j && self.settle.is_none() {
            return self.top - self.j as f32 * self.row_h; // follows the pointer, no transition
        }
        let target = match &self.settle {
            None => self.push(k),
            Some(s) => {
                let (j, to) = (self.j, s.to);
                if k == j {
                    (to as f32 - j as f32) * self.row_h
                } else if to > j && k > j && k <= to {
                    -self.row_h
                } else if to < j && k >= to && k < j {
                    self.row_h
                } else {
                    0.0
                }
            }
        };
        let dur = if self.settle.is_some() { GLIDE } else { SLIDE };
        // a row not seen before (just scrolled into view) is placed directly
        let a = self.anims.entry(k).or_insert(Anim { from: target, to: target, t0: now, dur });
        if (a.to - target).abs() > 0.01 || a.dur != dur {
            *a = Anim { from: a.at(now), to: target, t0: now, dur };
        }
        a.at(now)
    }

    /// Scale of the dragged row: 1.02 while held, back to 1 during the glide.
    pub fn scale(&self, now: f64) -> f32 {
        match &self.settle {
            None => 1.02,
            Some(s) => 1.02 - 0.02 * ease_out(((now - s.t0) / GLIDE).clamp(0.0, 1.0) as f32),
        }
    }

    /// Released (`commit`) or cancelled: start the glide into the final places.
    pub fn release(&mut self, commit: bool, now: f64) {
        if self.settle.is_some() || !self.go {
            return;
        }
        let commit = commit && self.to != self.j;
        let to = if commit { self.to } else { self.j };
        // the dragged row glides from where it is now
        let cur = self.top - self.j as f32 * self.row_h;
        self.anims.insert(self.j, Anim { from: cur, to: cur, t0: now, dur: SLIDE });
        self.settle = Some(Settle { t0: now, to, commit });
    }

    /// `Some` when the glide is over: `Some((from, to))` to move the song, `None` inside to leave the queue as it was.
    pub fn finished(&self, now: f64) -> Option<Option<(usize, usize)>> {
        let s = self.settle.as_ref()?;
        (now - s.t0 >= COMMIT).then(|| s.commit.then_some((self.j, s.to)))
    }
}
