//! Cover colour and pane tint, ported from music_player.html (pickSwatch / setNpColor / setAccent).
//! Full Theme settings (THD in the HTML): algorithm, fixed colour, two-colour, saturation, brightness, bottom fade,
//! direction, accent, shade colour and the cover amount per pane. Stored as one settings string.
use eframe::egui::{self, Color32};

pub const GREEN: Color32 = Color32::from_rgb(30, 215, 96);
pub const MUTED: Color32 = Color32::from_rgb(179, 179, 179);


pub type Rgb = [f32; 3];

#[derive(Clone, Copy)]
pub struct Tint {
    pub np1: Rgb,
    pub np2: Rgb,
}

pub fn rgb_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let mut h = if mx == r {
        ((g - b) / d) % 6.0
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h = (h * 60.0 + 360.0) % 360.0;
    (h, s, l)
}

pub fn hsl_rgb(h: f32, s: f32, l: f32) -> Rgb {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (-1.0f32).max((k - 3.0).min(9.0 - k).min(1.0))
    };
    [f(0.0) * 255.0, f(8.0) * 255.0, f(4.0) * 255.0]
}

fn lum(r: f32, g: f32, b: f32) -> f32 {
    let f = |v: f32| {
        let v = v / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

pub const ALGOS: [(&str, &str); 8] = [
    ("vibrant", "Vibrant (Android Palette)"),
    ("muted", "Muted"),
    ("dark", "Dark vibrant"),
    ("light", "Light vibrant"),
    ("dominant", "Dominant (most common)"),
    ("average", "Average of the cover"),
    ("grey", "Grey from cover brightness"),
    ("fixed", "Fixed colour"),
];
pub const DIRS: [(&str, &str); 5] = [
    ("180deg", "Top to bottom"),
    ("0deg", "Bottom to top"),
    ("135deg", "Diagonal"),
    ("90deg", "Left to right"),
    ("flat", "Flat (no gradient)"),
];

/// THD of the HTML. `tt` = cover amount in % for [Now Playing, Lyrics/Queue, Library, Bottom bar].
#[derive(Clone, PartialEq)]
pub struct Theme {
    pub algo: usize,
    pub fixed: [u8; 3],
    pub two: bool,
    pub sat: i32,
    pub br: i32,
    pub fade: i32,
    pub dir: usize,
    pub acc_cover: bool,
    pub shade: [u8; 3],
    pub tt: [i32; 4],
}

pub const T_NP: usize = 0;
pub const T_LY: usize = 1;
pub const T_LI: usize = 2;
pub const T_BAR: usize = 3;

impl Default for Theme {
    fn default() -> Theme {
        Theme { algo: 0, fixed: [0x5b, 0x6e, 0xe1], two: true, sat: 100, br: 100, fade: 45, dir: 0, acc_cover: true, shade: [0, 0, 0], tt: [50, 35, 25, 90] }
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
fn unhex(s: &str) -> Option<[u8; 3]> {
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}
fn clamp_to(v: i32, mn: i32, mx: i32, st: i32) -> i32 {
    (mn + ((v - mn) as f32 / st as f32).round() as i32 * st).clamp(mn, mx)
}

impl Theme {
    pub fn to_string(&self) -> String {
        format!(
            "algo={};fixed={};two={};sat={};br={};fade={};dir={};acc={};shade={};np={};ly={};li={};bar={}",
            ALGOS[self.algo].0, hex(self.fixed), self.two as u8, self.sat, self.br, self.fade, DIRS[self.dir].0,
            if self.acc_cover { "cover" } else { "green" }, hex(self.shade), self.tt[0], self.tt[1], self.tt[2], self.tt[3]
        )
    }
    /// The HTML theme.json (THD): { t, algo, fixed, two, sat, br, fade, dir, acc, shade, tt: { np, ly, li, bar } }.
    pub fn to_json(&self) -> String {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        format!(
            "{{\n  \"t\": {},\n  \"algo\": \"{}\",\n  \"fixed\": \"#{}\",\n  \"two\": {},\n  \"sat\": {},\n  \"br\": {},\n  \"fade\": {},\n  \"dir\": \"{}\",\n  \"acc\": \"{}\",\n  \"shade\": \"#{}\",\n  \"tt\": {{\n    \"np\": {},\n    \"ly\": {},\n    \"li\": {},\n    \"bar\": {}\n  }}\n}}\n",
            t, ALGOS[self.algo].0, hex(self.fixed), self.two, self.sat, self.br, self.fade, DIRS[self.dir].0,
            if self.acc_cover { "cover" } else { "green" }, hex(self.shade), self.tt[0], self.tt[1], self.tt[2], self.tt[3]
        )
    }
    /// Reads a theme.json (HTML export); None when it is not a theme file (the HTML needs an object with `tt`).
    pub fn from_json(s: &str) -> Option<Theme> {
        let val = |key: &str| -> Option<String> {
            let k = format!("\"{}\"", key);
            let i = s.find(&k)? + k.len();
            let rest = s[i..].trim_start().strip_prefix(':')?.trim_start();
            let end = rest.find(|c| c == ',' || c == '}' || c == '\n').unwrap_or(rest.len());
            Some(rest[..end].trim().trim_matches('"').trim_start_matches('#').to_string())
        };
        if !s.contains("\"tt\"") {
            return None;
        }
        let mut kv = String::new();
        for (j, k) in [("algo", "algo"), ("fixed", "fixed"), ("shade", "shade"), ("sat", "sat"), ("br", "br"), ("fade", "fade"), ("dir", "dir"), ("acc", "acc"), ("np", "np"), ("ly", "ly"), ("li", "li"), ("bar", "bar")] {
            if let Some(v) = val(j) {
                kv += &format!("{k}={v};");
            }
        }
        if let Some(v) = val("two") {
            kv += &format!("two={};", (v == "true") as u8);
        }
        Some(Theme::parse(&kv))
    }
    /// Reads a stored string; unknown or damaged values keep the default (like `take()` in the HTML).
    pub fn parse(s: &str) -> Theme {
        let mut t = Theme::default();
        for kv in s.split(';') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            let n = v.parse::<i32>().ok();
            match k {
                "algo" => {
                    if let Some(i) = ALGOS.iter().position(|a| a.0 == v) {
                        t.algo = i
                    }
                }
                "dir" => {
                    if let Some(i) = DIRS.iter().position(|a| a.0 == v) {
                        t.dir = i
                    }
                }
                "fixed" => {
                    if let Some(c) = unhex(v) {
                        t.fixed = c
                    }
                }
                "shade" => {
                    if let Some(c) = unhex(v) {
                        t.shade = c
                    }
                }
                "two" => t.two = v == "1",
                "acc" => t.acc_cover = v != "green",
                "sat" => {
                    if let Some(n) = n {
                        t.sat = clamp_to(n, 0, 150, 5)
                    }
                }
                "br" => {
                    if let Some(n) = n {
                        t.br = clamp_to(n, 50, 150, 5)
                    }
                }
                "fade" => {
                    if let Some(n) = n {
                        t.fade = clamp_to(n, 10, 100, 5)
                    }
                }
                "np" | "ly" | "li" | "bar" => {
                    if let Some(n) = n {
                        let i = ["np", "ly", "li", "bar"].iter().position(|x| *x == k).unwrap();
                        t.tt[i] = n.clamp(0, 100)
                    }
                }
                _ => {}
            }
        }
        t
    }
    pub fn flat(&self) -> bool {
        DIRS[self.dir].0 == "flat"
    }
}

struct Pal {
    ts: f32,
    tl: f32,
    bs: (f32, f32),
    bl: (f32, f32),
    sl: (f32, f32),
}
const PAL_VIBRANT: Pal = Pal { ts: 1.0, tl: 0.5, bs: (0.35, 1.0), bl: (0.15, 0.85), sl: (0.2, 0.8) };
const PAL_MUTED: Pal = Pal { ts: 0.3, tl: 0.5, bs: (0.08, 0.5), bl: (0.15, 0.85), sl: (0.2, 0.8) };
const PAL_DARK: Pal = Pal { ts: 1.0, tl: 0.26, bs: (0.35, 1.0), bl: (0.05, 0.5), sl: (0.05, 0.45) };
const PAL_LIGHT: Pal = Pal { ts: 1.0, tl: 0.74, bs: (0.35, 1.0), bl: (0.5, 0.95), sl: (0.55, 0.95) };

/// pickSwatch: Palette-style pick on 32x32 RGBA pixels: (main colour, optional second colour).
fn pick_swatch(px: &[u8], pal: &Pal) -> (Rgb, Option<Rgb>) {
    let (ts, tl) = (pal.ts, pal.tl);
    let (bs, bl, sl) = (pal.bs, pal.bl, pal.sl);
    let mut n = vec![0f32; 4096];
    let mut r = vec![0f32; 4096];
    let mut g = vec![0f32; 4096];
    let mut b = vec![0f32; 4096];
    let mut tot = 0f32;
    for c in px.chunks_exact(4) {
        if c[3] < 128 {
            continue;
        }
        let k = ((c[0] >> 4) as usize) << 8 | ((c[1] >> 4) as usize) << 4 | (c[2] >> 4) as usize;
        n[k] += 1.0;
        r[k] += c[0] as f32;
        g[k] += c[1] as f32;
        b[k] += c[2] as f32;
        tot += 1.0;
    }
    if tot == 0.0 {
        return ([70.0; 3], None);
    }
    let (mut max_n, mut dom) = (0f32, 0usize);
    let (mut sn, mut sr, mut sg, mut sb) = ([0f32; 12], [0f32; 12], [0f32; 12], [0f32; 12]);
    for k in 0..4096 {
        if n[k] == 0.0 {
            continue;
        }
        if n[k] > max_n {
            max_n = n[k];
            dom = k;
        }
        let (rr, gg, bb) = (r[k] / n[k], g[k] / n[k], b[k] / n[k]);
        let (h, s, l) = rgb_hsl(rr, gg, bb);
        if s < bs.0 || s > bs.1 || l < bl.0 || l > bl.1 {
            continue;
        }
        let c = ((h / 30.0) as usize).min(11);
        sn[c] += n[k];
        sr[c] += r[k];
        sg[c] += g[k];
        sb[c] += b[k];
    }
    let max_s = sn.iter().cloned().fold(0.0, f32::max);
    let sec = |c: usize| [sr[c] / sn[c], sg[c] / sn[c], sb[c] / sn[c]];
    let score = |c: usize, s: f32, l: f32| 0.24 * (1.0 - (s - ts).abs()) + 0.52 * (1.0 - (l - tl).abs()) + 0.24 * (sn[c] / max_s);
    let mut best: Option<usize> = None;
    let mut best_sc = 0f32;
    for c in 0..12 {
        if sn[c] == 0.0 {
            continue;
        }
        let m = sec(c);
        let (_, s, l) = rgb_hsl(m[0], m[1], m[2]);
        if l < sl.0 || l > sl.1 {
            continue;
        }
        let sc = score(c, s, l);
        if sc > best_sc {
            best_sc = sc;
            best = Some(c);
        }
    }
    let best = match best {
        Some(b) if sn[b] / tot >= 0.08 => b,
        _ => return ([r[dom] / n[dom], g[dom] / n[dom], b[dom] / n[dom]], None),
    };
    let c1 = sec(best);
    let h1 = rgb_hsl(c1[0], c1[1], c1[2]).0;
    let mut b2: Option<usize> = None;
    let mut s2 = 0f32;
    for c in 0..12 {
        if c == best || sn[c] == 0.0 || sn[c] / tot < 0.05 {
            continue;
        }
        let m = sec(c);
        let (h, s, l) = rgb_hsl(m[0], m[1], m[2]);
        if l < sl.0 || l > sl.1 {
            continue;
        }
        let mut dh = (h - h1).abs();
        if dh > 180.0 {
            dh = 360.0 - dh;
        }
        if dh < 45.0 {
            continue;
        }
        let sc = score(c, s, l);
        if sc > s2 {
            s2 = sc;
            b2 = Some(c);
        }
    }
    (c1, b2.map(sec))
}

/// pickDominant: most common colour; second = most common bucket >= 45 deg away in hue.
fn pick_dominant(px: &[u8]) -> (Rgb, Option<Rgb>) {
    let mut n = vec![0f32; 4096];
    let mut r = vec![0f32; 4096];
    let mut g = vec![0f32; 4096];
    let mut b = vec![0f32; 4096];
    let (mut tot, mut dom) = (0f32, None::<usize>);
    for c in px.chunks_exact(4) {
        if c[3] < 128 {
            continue;
        }
        let k = ((c[0] >> 4) as usize) << 8 | ((c[1] >> 4) as usize) << 4 | (c[2] >> 4) as usize;
        n[k] += 1.0;
        r[k] += c[0] as f32;
        g[k] += c[1] as f32;
        b[k] += c[2] as f32;
        tot += 1.0;
        if dom.map_or(true, |d| n[k] > n[d]) {
            dom = Some(k);
        }
    }
    let Some(dom) = dom else { return ([70.0; 3], None) };
    let c1 = [r[dom] / n[dom], g[dom] / n[dom], b[dom] / n[dom]];
    let h1 = rgb_hsl(c1[0], c1[1], c1[2]).0;
    let mut b2: Option<usize> = None;
    for k in 0..4096 {
        if k == dom || n[k] / tot < 0.05 || b2.map_or(false, |x| n[k] <= n[x]) {
            continue;
        }
        let (h, s, _) = rgb_hsl(r[k] / n[k], g[k] / n[k], b[k] / n[k]);
        let mut dh = (h - h1).abs();
        if dh > 180.0 {
            dh = 360.0 - dh;
        }
        if s < 0.2 || dh < 45.0 {
            continue;
        }
        b2 = Some(k);
    }
    (c1, b2.map(|x| [r[x] / n[x], g[x] / n[x], b[x] / n[x]]))
}

fn pick_average(px: &[u8]) -> Rgb {
    let (mut r, mut g, mut b, mut n) = (0f32, 0f32, 0f32, 0f32);
    for c in px.chunks_exact(4) {
        if c[3] < 128 {
            continue;
        }
        r += c[0] as f32;
        g += c[1] as f32;
        b += c[2] as f32;
        n += 1.0;
    }
    if n == 0.0 {
        [70.0; 3]
    } else {
        [r / n, g / n, b / n]
    }
}

/// swatchFor: the cover colour(s) by the algorithm chosen in the Theme panel.
pub fn pick(th: &Theme, px: &[u8]) -> (Rgb, Option<Rgb>) {
    match ALGOS[th.algo].0 {
        "fixed" => (th.fixed.map(|v| v as f32), None),
        "dominant" => pick_dominant(px),
        "average" => (pick_average(px), None),
        "grey" => {
            let a = pick_average(px);
            let y = (255.0 * lum(a[0], a[1], a[2]).powf(1.0 / 2.4)).round();
            ([y; 3], None)
        }
        "muted" => pick_swatch(px, &PAL_MUTED),
        "dark" => pick_swatch(px, &PAL_DARK),
        "light" => pick_swatch(px, &PAL_LIGHT),
        _ => pick_swatch(px, &PAL_VIBRANT),
    }
}

/// fallbackSw: colour when there is no cover.
pub fn fallback_rgb(th: &Theme) -> Rgb {
    if ALGOS[th.algo].0 == "fixed" {
        th.fixed.map(|v| v as f32)
    } else {
        [70.0; 3]
    }
}

/// setNpColor + setAccent: pane colours and accent from the picked cover colour(s).
pub fn make(th: &Theme, c1: Rgb, c2: Option<Rgb>) -> (Tint, Color32) {
    let c2 = if th.two { c2 } else { None };
    let flat = th.flat();
    let k = th.sat as f32 / 100.0;
    let cap = if k > 1.0 { 0.95f32 } else { 0.8f32 };
    let (h, s, l) = rgb_hsl(c1[0], c1[1], c1[2]);
    let sat = (s * k).min(cap) * 100.0;
    let sat = sat.round();
    let mut ll = (l.max(0.24).min(0.55) * th.br as f32 / 100.0).min(0.75);
    let np = th.tt[T_NP] as f32;
    while ll > 0.2 {
        let t = hsl_rgb(h, sat / 100.0, ll * 0.67);
        if lum(t[0] * np / 100.0, t[1] * np / 100.0, t[2] * np / 100.0) > 0.1 {
            ll -= 0.01;
        } else {
            break;
        }
    }
    let l100 = ll * 100.0;
    let (h2, s2) = match c2 {
        Some(c) => {
            let x = rgb_hsl(c[0], c[1], c[2]);
            (x.0, x.1)
        }
        None => (h, s),
    };
    let sat2 = ((s2 * k).min(cap) * 100.0).round();
    let l1 = (l100 * 10.0).round() / 10.0;
    let l2 = (l100 * th.fade as f32 / 100.0 * 10.0).round() / 10.0;
    let np1 = hsl_rgb(h.round(), sat / 100.0, l1 / 100.0);
    let np2 = if flat { np1 } else { hsl_rgb(h2.round(), sat2 / 100.0, l2 / 100.0) };
    let ac = if !th.acc_cover || s < 0.2 {
        GREEN
    } else {
        let a = hsl_rgb(h, s.max(0.7).min(0.95), 0.62);
        Color32::from_rgb(a[0].round() as u8, a[1].round() as u8, a[2].round() as u8)
    };
    (Tint { np1, np2 }, ac)
}

pub fn fallback(th: &Theme) -> (Tint, Color32) {
    make(th, fallback_rgb(th), None)
}

/// `color-mix(in srgb, c amt%, shade)`: `amt` percent of the cover colour, the rest the shade colour.
pub fn pane(th: &Theme, c: Rgb, amt: i32) -> Color32 {
    let k = amt as f32 / 100.0;
    let mix = |i: usize| (c[i] * k + th.shade[i] as f32 * (1.0 - k)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(0), mix(1), mix(2))
}

/// CSS `ease` = cubic-bezier(.25,.1,.25,1)
fn ease(x: f32) -> f32 {
    let bez = |a: f32, b: f32, t: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..24 {
        let m = (lo + hi) / 2.0;
        if bez(0.25, 0.25, m) < x {
            lo = m;
        } else {
            hi = m;
        }
    }
    bez(0.1, 1.0, (lo + hi) / 2.0)
}

const DUR: f64 = 0.8;

pub struct TintAnim {
    from: Tint,
    to: Tint,
    t0: f64,
    pub ac: Color32,
}

impl TintAnim {
    pub fn new() -> TintAnim {
        let (t, ac) = fallback(&Theme::default());
        TintAnim { from: t, to: t, t0: -10.0, ac }
    }
    pub fn now(&self, time: f64) -> Tint {
        let x = ((time - self.t0) / DUR).clamp(0.0, 1.0) as f32;
        if x >= 1.0 {
            return self.to;
        }
        let e = ease(x);
        let mix = |a: Rgb, b: Rgb| [a[0] + (b[0] - a[0]) * e, a[1] + (b[1] - a[1]) * e, a[2] + (b[2] - a[2]) * e];
        Tint { np1: mix(self.from.np1, self.to.np1), np2: mix(self.from.np2, self.to.np2) }
    }
    pub fn animating(&self, time: f64) -> bool {
        time - self.t0 < DUR
    }
    pub fn set(&mut self, to: Tint, ac: Color32, time: f64) {
        self.from = self.now(time);
        self.to = to;
        self.t0 = time;
        self.ac = ac;
    }
}

/// CSS linear-gradient(angle, a, b) over a rectangle; the colour is linear in position, so per-corner colours are exact.
pub fn grad(p: &egui::Painter, r: egui::Rect, a: Color32, b: Color32, th: &Theme) {
    p.add(grad_shape(r, a, b, th));
}

/// Colour of that gradient at a point.
pub fn grad_at(r: egui::Rect, a: Color32, b: Color32, th: &Theme, pt: egui::Pos2) -> Color32 {
    let deg: f32 = if th.flat() { 180.0 } else { DIRS[th.dir].0.trim_end_matches("deg").parse().unwrap_or(180.0) };
    let rad = deg.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let len = (r.width() * dx).abs() + (r.height() * dy).abs();
    let c = r.center();
    let lerp = |t: f32| {
        let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
    };
    let t = if len > 0.0 { ((pt.x - c.x) * dx + (pt.y - c.y) * dy) / len + 0.5 } else { 0.0 };
    lerp(t.clamp(0.0, 1.0))
}

/// Same as `grad`, but returns the shape (so it can fill a placeholder that was reserved earlier).
pub fn grad_shape(r: egui::Rect, a: Color32, b: Color32, th: &Theme) -> egui::Shape {
    let at = |pt: egui::Pos2| grad_at(r, a, b, th, pt);
    let mut m = egui::epaint::Mesh::default();
    let uv = egui::epaint::WHITE_UV;
    for pt in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
        m.vertices.push(egui::epaint::Vertex { pos: pt, uv, color: at(pt) });
    }
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    egui::Shape::mesh(m)
}
