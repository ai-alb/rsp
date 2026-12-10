//! Small motion ports from the HTML: volume wheel (volWheel 4337), volume pop-up (#vhud / showVol 4327),
//! favourite animations (favBurst 3078). CSS timing functions are solved by bisection.
use eframe::egui::{self, epaint::Mesh, Color32, Id, LayerId, Order, Pos2, Rect, Shape, Vec2};

const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];
const EASE_OUT: [f32; 4] = [0.0, 0.0, 0.58, 1.0];

/// CSS cubic-bezier(x1, y1, x2, y2): solve x(t) = x, return y(t).
pub fn bez(e: [f32; 4], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..28 {
        let t = (lo + hi) / 2.0;
        let bx = 3.0 * (1.0 - t) * (1.0 - t) * t * e[0] + 3.0 * (1.0 - t) * t * t * e[2] + t * t * t;
        if bx < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) / 2.0;
    3.0 * (1.0 - t) * (1.0 - t) * t * e[1] + 3.0 * (1.0 - t) * t * t * e[3] + t * t * t
}

fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}

/// Segment index and local progress for Web Animations keyframes (offsets, easing of the segment that starts at a keyframe).
fn seg(p: f32, offs: &[f32], eases: &[Option<[f32; 4]>]) -> (usize, f32) {
    let n = offs.len();
    let mut i = 0;
    while i + 2 < n && p >= offs[i + 1] {
        i += 1;
    }
    let span = offs[i + 1] - offs[i];
    let u = if span > 0.0 { (p - offs[i]) / span } else { 1.0 };
    let u = match eases[i] {
        Some(e) => bez(e, u),
        None => u,
    };
    (i, u)
}

// ---------------------------------------------------------------- volume wheel

/// HTML volWheel: every wheel event is normalised to px (100 = one notch, 1 % of the volume); speed = px in the last 200 ms; past ~7 notches/s the step grows (x25 cap).
pub struct VolWheel {
    h: Vec<(f64, f32)>,
    dir: f32,
}

impl VolWheel {
    pub fn new() -> Self {
        VolWheel { h: vec![], dir: 0.0 }
    }

    /// `raw` > 0 = scrolled down (quieter). Returns the volume change (0..1 scale).
    pub fn step(&mut self, raw: f32, now_ms: f64) -> f32 {
        let dir = raw.signum();
        if raw == 0.0 {
            return 0.0;
        }
        if dir != self.dir {
            self.h.clear();
            self.dir = dir;
        }
        self.h.push((now_ms, raw.abs()));
        while !self.h.is_empty() && now_ms - self.h[0].0 > 200.0 {
            self.h.remove(0);
        }
        let sum: f32 = self.h.iter().map(|x| x.1).sum();
        let speed = sum / 200.0 * 10.0; // notches per second
        let mult = 1.0 + 24.0f32.min(((speed - 7.0).max(0.0) / 3.5).powf(1.6));
        -raw / 100.0 * 0.01 * mult
    }
}

// ---------------------------------------------------------------- volume pop-up

/// #vhud: pill (rgba(40,40,40,.95), padding 16 28, gap 16, speaker 34, bar 190x7, text bold 1.2rem), fades .15 s, rises 8 px.
/// `anchor` = the visualiser rect (the pop-up is centred just below it), `win` = the window.
pub fn vhud(ctx: &egui::Context, show: bool, vol: f32, icon: &str, anchor: Rect, win: Rect) {
    let a = ctx.animate_bool_with_time(Id::new("vhud_fade"), show, 0.15);
    if a <= 0.001 {
        return;
    }
    let a = bez(EASE, a);
    let pc = (vol * 100.0).round() as i32;
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("vhud")));
    let font = egui::FontId::new(19.2, egui::FontFamily::Name("bold".into()));
    let ch = painter.layout_no_wrap("0".into(), font.clone(), Color32::WHITE).size().x;
    let txt = painter.layout_no_wrap(format!("{pc}%"), font, Color32::WHITE.gamma_multiply(a));
    let tw = txt.size().x.max(3.6 * ch);
    let (w, h) = (28.0 + 34.0 + 16.0 + 190.0 + 16.0 + tw + 28.0, 66.0);
    let cx = if anchor.width() > 0.0 { anchor.center().x } else { win.center().x };
    let top = if anchor.width() > 0.0 { (anchor.bottom() + 14.0).min(win.bottom() - 120.0 - h) } else { win.bottom() - 100.0 - h };
    let r = Rect::from_min_size(Pos2::new(cx - w / 2.0, top + 8.0 * (1.0 - a)), Vec2::new(w, h));
    painter.add(egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(140).gamma_multiply(a) }.as_shape(r, 33.0));
    painter.rect_filled(r, 33.0, Color32::from_rgba_unmultiplied(40, 40, 40, 242).gamma_multiply(a));
    crate::icons::paint(&painter, Pos2::new(r.left() + 28.0 + 17.0, r.center().y), 34.0, icon, Color32::WHITE.gamma_multiply(a));
    let bx = r.left() + 28.0 + 34.0 + 16.0;
    let bar = Rect::from_min_size(Pos2::new(bx, r.center().y - 3.5), Vec2::new(190.0, 7.0));
    painter.rect_filled(bar, 3.5, Color32::from_rgb(77, 77, 77).gamma_multiply(a));
    let fill = Rect::from_min_size(bar.min, Vec2::new(190.0 * vol.clamp(0.0, 1.0), 7.0));
    painter.rect_filled(fill, 0.0, crate::theme::GREEN.gamma_multiply(a));
    painter.galley(Pos2::new(r.right() - 28.0 - txt.size().x, r.center().y - txt.size().y / 2.0), txt, Color32::WHITE);
}

// ---------------------------------------------------------------- favourite animations

#[derive(Clone, Copy)]
pub struct FavFx {
    pub start: f64, // seconds (egui input time)
    pub on: bool,
    pub center: Pos2, // centre of the album art
    pub size: f32,    // clamp(110, art width * .5, 240)
}

/// Scale of the small heart button while it animates (favBurst: svg.animate): on 540 ms, off 380 ms, cubic-bezier(.2,.9,.3,1.2).
pub fn btn_scale(fx: &Option<FavFx>, now: f64) -> f32 {
    let Some(f) = fx else { return 1.0 };
    let t = ((now - f.start) * 1000.0) as f32;
    let dur = if f.on { 540.0 } else { 380.0 };
    if t >= dur {
        return 1.0;
    }
    let p = bez([0.2, 0.9, 0.3, 1.2], t / dur); // y may overshoot 1; bez() clamps x only
    if f.on {
        let (i, u) = seg(p, &[0.0, 0.4, 0.7, 1.0], &[None, None, None]);
        let v = [0.5, 1.5, 0.9, 1.0];
        lerp(v[i], v[i + 1], u)
    } else {
        let (i, u) = seg(p, &[0.0, 0.45, 1.0], &[None, None]);
        let v = [1.3, 0.7, 1.0];
        lerp(v[i], v[i + 1], u)
    }
}

/// One textured quad (the heart SVG rendered by resvg, so its outline is exactly the HTML icon, anti-aliased).
fn quad(mesh: &mut Mesh, p: [Pos2; 4], uv: [Pos2; 4], col: Color32) {
    let base = mesh.vertices.len() as u32;
    for k in 0..4 {
        mesh.vertices.push(egui::epaint::Vertex { pos: p[k], uv: uv[k], color: col });
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

/// favBurst: `on` = big see-through heart pops over the album art, `off` = the heart breaks in two and falls away.
/// Returns false once finished. The heart is the `heartf` icon as a texture (the earlier hand-built polygon was concave and
/// egui fills only convex polygons, which gave the strange shapes).
pub fn draw_fav(ctx: &egui::Context, fx: &FavFx, now: f64) -> bool {
    let t = ((now - fx.start) * 1000.0) as f32;
    let dur = if fx.on { 950.0 } else { 1000.0 };
    if t >= dur {
        return false;
    }
    crate::app::rp(ctx);
    // one fixed raster size (a little above the largest scale), so the texture is not rebuilt every frame
    let Some(tex) = crate::icons::texture(ctx, "heartf", (fx.size * 1.4).ceil()) else { return true };
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("fav_fx")));
    let alpha = |a: f32| Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0).round() as u8);
    let uv_of = |x: f32, y: f32| Pos2::new(x, y); // box fractions 0..1
    if fx.on {
        let p = bez([0.2, 0.8, 0.3, 1.0], t / dur);
        let (i, w) = seg(p, &[0.0, 0.28, 0.42, 0.7, 1.0], &[None, Some(EASE_OUT), None, None]);
        let s = lerp([0.2, 1.18, 0.97, 1.0, 1.3][i], [0.2, 1.18, 0.97, 1.0, 1.3][i + 1], w);
        let r = lerp([-12.0, 4.0, 0.0, 0.0, 0.0][i], [-12.0, 4.0, 0.0, 0.0, 0.0][i + 1], w).to_radians();
        let a = lerp([0.0, 0.9, 0.88, 0.85, 0.0][i], [0.0, 0.9, 0.88, 0.85, 0.0][i + 1], w);
        let (sn, cs) = r.sin_cos();
        let half = fx.size / 2.0;
        // drop-shadow(0 6px 18px rgba(0,0,0,.35)) as three soft, slightly larger copies shifted down
        for grow in [12.0f32, 7.0, 2.0] {
            let h = half + grow;
            let mut m = Mesh::with_texture(tex);
            let corners = [(-h, -h), (h, -h), (h, h), (-h, h)];
            let pts = corners.map(|(x, y)| Pos2::new(fx.center.x + s * (x * cs - y * sn), fx.center.y + 6.0 + s * (x * sn + y * cs)));
            quad(&mut m, pts, [uv_of(0.0, 0.0), uv_of(1.0, 0.0), uv_of(1.0, 1.0), uv_of(0.0, 1.0)], Color32::from_black_alpha((a * 0.12 * 255.0) as u8));
            painter.add(Shape::mesh(m));
        }
        let mut m = Mesh::with_texture(tex);
        let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
        let pts = corners.map(|(x, y)| Pos2::new(fx.center.x + s * (x * cs - y * sn), fx.center.y + s * (x * sn + y * cs)));
        quad(&mut m, pts, [uv_of(0.0, 0.0), uv_of(1.0, 0.0), uv_of(1.0, 1.0), uv_of(0.0, 1.0)], alpha(a));
        painter.add(Shape::mesh(m));
    } else {
        let p = bez(EASE_OUT, t / dur);
        let (i, w) = seg(p, &[0.0, 0.2, 0.4, 1.0], &[None, Some(EASE_OUT), None]);
        let s = lerp([0.4, 1.08, 1.0, 0.95][i], [0.4, 1.08, 1.0, 0.95][i + 1], w);
        let a = lerp([0.0, 0.9, 0.9, 0.0][i], [0.0, 0.9, 0.9, 0.0][i + 1], w);
        let pc = bez([0.5, 0.0, 0.9, 0.6], t / dur);
        let (j, v) = seg(pc, &[0.0, 0.38, 1.0], &[None, None]);
        let col = alpha(a);
        // the two halves are the heart SVG cut by the HTML clip-path polygons INSIDE the SVG (heartfl / heartfr), so the crack edge is anti-aliased like in the browser
        let (Some(tl), Some(tr)) = (crate::icons::texture(ctx, "heartfl", (fx.size * 1.4).ceil()), crate::icons::texture(ctx, "heartfr", (fx.size * 1.4).ceil())) else { return true };
        for left in [true, false] {
            let sg = if left { -1.0 } else { 1.0 };
            let tx = sg * lerp([1.5, 1.5, 28.0][j], [1.5, 1.5, 28.0][j + 1], v) / 100.0 * fx.size;
            let ty = lerp([0.0, 0.0, 45.0][j], [0.0, 0.0, 45.0][j + 1], v) / 100.0 * fx.size;
            let rot = (sg * lerp([2.0, 2.0, 26.0][j], [2.0, 2.0, 26.0][j + 1], v)).to_radians();
            let (sn, cs) = rot.sin_cos();
            let mut mesh = Mesh::with_texture(if left { tl } else { tr });
            let h = fx.size / 2.0;
            let mut pts = [Pos2::ZERO; 4];
            for (n, (x, y)) in [(-h, -h), (h, -h), (h, h), (-h, h)].into_iter().enumerate() {
                let (x, y) = (x * cs - y * sn + tx, x * sn + y * cs + ty);
                pts[n] = Pos2::new(fx.center.x + s * x, fx.center.y + s * y);
            }
            quad(&mut mesh, pts, [uv_of(0.0, 0.0), uv_of(1.0, 0.0), uv_of(1.0, 1.0), uv_of(0.0, 1.0)], col);
            painter.add(Shape::mesh(mesh));
        }
    }
    true
}

// ---------------------------------------------------------------- cover play / pause effect

const EASE_Q: [f32; 4] = [0.22, 1.0, 0.36, 1.0];

/// One CSS transition: restarts from the value it has reached when the target changes.
#[derive(Clone, Copy)]
struct Tw {
    from: f32,
    to: f32,
    t0: f64,
    dur: f64,
    e: [f32; 4],
}

impl Tw {
    fn at(v: f32, e: [f32; 4]) -> Self {
        Tw { from: v, to: v, t0: 0.0, dur: 0.45, e }
    }
    fn val(&self, now: f64) -> f32 {
        let u = ((now - self.t0) / self.dur).clamp(0.0, 1.0) as f32;
        lerp(self.from, self.to, bez(self.e, u))
    }
    fn go(&mut self, to: f32, now: f64, dur: f64) {
        if (to - self.to).abs() > 1e-6 {
            let cur = self.val(now);
            *self = Tw { from: cur, to, t0: now, dur, e: self.e };
        }
    }
    fn busy(&self, now: f64) -> bool {
        now - self.t0 < self.dur
    }
}

/// Bar play / pause button: smaller while paused, normal while playing (user request, not in the HTML). Same easing and duration as the cover.
pub const BTN_PAUSED_SCALE: f32 = 0.92;

pub struct BtnFx {
    scale: Tw,
}

impl BtnFx {
    pub fn new() -> Self {
        BtnFx { scale: Tw::at(BTN_PAUSED_SCALE, EASE_Q) }
    }
    /// Returns (scale, animating).
    pub fn update(&mut self, playing: bool, now: f64) -> (f32, bool) {
        self.scale.go(if playing { 1.0 } else { BTN_PAUSED_SCALE }, now, 0.45);
        (self.scale.val(now), self.scale.busy(now))
    }
}

/// HTML #art / #art::after / #artfx (CSS 305-316, artFx 4339): while paused the cover is scaled .92 and dimmed by a black layer
/// (.25); both change in .45 s (transform cubic-bezier(.22,1,.36,1), overlay ease); pressing the cover scales it to .96 in .12 s;
/// every play / pause starts the 600 ms icon pop in an 84 px circle (opacity 0 -> 1 -> 0, scale .6 -> 1 -> 1.25).
pub struct ArtFx {
    scale: Tw,
    dim: Tw,
    prev: bool,
    flash: Option<(f64, bool)>, // (start, icon is "play")
}

impl ArtFx {
    pub fn new() -> Self {
        ArtFx { scale: Tw::at(0.92, EASE_Q), dim: Tw::at(0.25, EASE), prev: false, flash: None }
    }

    /// Pane not drawn this frame: follow play / pause without an icon pop, so none starts when the pane comes back (R244).
    pub fn sync(&mut self, playing: bool) {
        self.prev = playing;
    }

    /// Returns (cover scale, black overlay opacity, animating).
    pub fn update(&mut self, playing: bool, pressed: bool, ended: bool, now: f64) -> (f32, f32, bool) {
        if playing != self.prev {
            self.prev = playing;
            // HTML artFx returns early when the song has ended
            if playing || !ended {
                self.flash = Some((now, playing));
            }
        }
        let (target, dur) = if pressed { (0.96, 0.12) } else if playing { (1.0, 0.45) } else { (0.92, 0.45) };
        self.scale.go(target, now, dur);
        self.dim.go(if playing { 0.0 } else { 0.25 }, now, 0.45);
        let busy = self.scale.busy(now) || self.dim.busy(now) || self.flash.is_some();
        (self.scale.val(now), self.dim.val(now), busy)
    }

    /// The icon pop, centred on the (unscaled) cover.
    pub fn draw_flash(&mut self, ctx: &egui::Context, painter: &egui::Painter, center: Pos2, now: f64) {
        let Some((t0, is_play)) = self.flash else { return };
        let t = ((now - t0) * 1000.0) as f32;
        if t >= 600.0 {
            self.flash = None;
            return;
        }
        crate::app::rp(ctx);
        let p = bez(EASE_Q, t / 600.0);
        let (i, u) = seg(p, &[0.0, 0.3, 1.0], &[None, None]);
        let op = lerp([0.0, 1.0, 0.0][i], [0.0, 1.0, 0.0][i + 1], u);
        let s = lerp([0.6, 1.0, 1.25][i], [0.6, 1.0, 1.25][i + 1], u);
        painter.circle_filled(center, 42.0 * s, Color32::from_black_alpha(153).gamma_multiply(op));
        if let Some(tex) = crate::icons::texture(ctx, if is_play { "play" } else { "pause" }, 64.0) {
            let r = Rect::from_center_size(center, Vec2::splat(40.0 * s));
            painter.image(tex, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(op));
        }
    }
}
