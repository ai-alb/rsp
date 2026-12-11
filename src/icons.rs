//! The HTML's own icons (24x24 SVG, music_player.html `I` table and spk()), rasterised by tiny-skia and tinted at paint time.
//! currentColor is replaced by white; the tint colour multiplies it, so every icon takes hover / accent / theme colours exactly.
//! The SVG strings are read by `Icon::parse` (only what these strings use: path, circle, clipPath polygon, viewBox, translate, stroke
//! width / cap / join / dasharray), drawn with the same rasteriser resvg used, at the exact pixel size (size x pixels per point, rounded).
use eframe::egui::{self, Color32, Pos2, Rect};

/// Icon names, used as "svg:<name>" strings by the app (same call sites as before).
pub mod ph {
    pub const PLUS: &str = "svg:plus";
    pub const FOLDER: &str = "svg:folder";
    pub const ARROWS_CLOCKWISE: &str = "svg:rescan";
    pub const TRASH: &str = "svg:trash";
    pub const X: &str = "svg:x";
    pub const FOLDER_OPEN: &str = "svg:folder";
    pub const PLAYLIST: &str = "svg:note";
    pub const LIST: &str = "svg:linear";
    pub const TREE_STRUCTURE: &str = "svg:tree";
    pub const MAGNIFYING_GLASS: &str = "svg:scope";
    pub const FUNNEL_SIMPLE: &str = "svg:sort";
    pub const CARET_LEFT: &str = "svg:back";
    pub const CARET_UP: &str = "svg:up";
    pub const CARET_DOWN: &str = "svg:down";
    pub const PLAY: &str = "svg:play";
    pub const SHUFFLE: &str = "svg:shuf";
    pub const SKIP_FORWARD: &str = "svg:next";
    pub const LIST_PLUS: &str = "svg:addpl";
    pub const SPEAKER_X: &str = "svg:spk_x";
    pub const SPEAKER_LOW: &str = "svg:spk_lo";
    pub const SPEAKER_HIGH: &str = "svg:spk_hi";
    pub const DOTS_THREE: &str = "svg:more";
    pub const MINUS: &str = "svg:minus";
    pub const CHECK: &str = "svg:check";
    pub const PIN: &str = "svg:pin";
    pub const HEART: &str = "svg:heart";
    pub const HEART_FILL: &str = "svg:heartf";
    pub const NEWC: &str = "svg:newc";
    pub const DISC: &str = "svg:disc";
    pub const QUEUE: &str = "svg:queue";
    pub const USER: &str = "svg:user";
    pub const TAG: &str = "svg:tag";
    pub const CLOCK: &str = "svg:clock";
    pub const BARS: &str = "svg:bars";
    pub const UNP: &str = "svg:unp";
    pub const CALENDAR: &str = "svg:cal";
    pub const PLIST: &str = "svg:plist";
    pub const EDIT: &str = "svg:edit";
    pub const LRCDL: &str = "svg:lrcdl";
}

fn svg(name: &str) -> Option<&'static str> {
    Some(match name {
        "lrcdl" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M19.35 10.04A7.49 7.49 0 0 0 12 4C9.11 4 6.6 5.64 5.35 8.04A5.994 5.994 0 0 0 0 14c0 3.31 2.69 6 6 6h13c2.76 0 5-2.24 5-5 0-2.64-2.05-4.78-4.65-4.96zM17 13l-5 5-5-5h3V9h4v4h3z"/></svg>"##,
        "copy" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 9h11v11H9zM5 15H4V4h11v1"/></svg>"##,
        "paste" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 5H6v15h12V5h-3M9 3h6v4H9zM12 10v7M9 14l3 3 3-3"/></svg>"##,
        "cal" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 6h16v14H4zM4 10h16M8 3v4M16 3v4"/></svg>"##,
        "play" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M8 5v14l11-7z"/></svg>"##,
        "pause" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M6 5h4v14H6zM14 5h4v14h-4z"/></svg>"##,
        "prev" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M7 6v12M18 6.5v11L9.5 12z"/></svg>"##,
        "next" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M17 6v12M6 6.5v11L14.5 12z"/></svg>"##,
        "shuf" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h2.5C10 7 11 17 15.5 17H20M3 17h2.5C10 17 11 7 15.5 7H20M17.5 4.5 20 7l-2.5 2.5M17.5 14.5 20 17l-2.5 2.5"/></svg>"##,
        "rep" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 11v-.5A3.5 3.5 0 0 1 7.5 7H20M17.5 4.5 20 7l-2.5 2.5M20 13v.5a3.5 3.5 0 0 1-3.5 3.5H4M6.5 14.5 4 17l2.5 2.5"/></svg>"##,
        "note" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="3 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="1.6" d="M9 18V5l12-2v13M12 18a3 3 0 1 1-3-3 3 3 0 0 1 3 3zm12-2a3 3 0 1 1-3-3 3 3 0 0 1 3 3z"/></svg>"##,
        "folder" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>"##,
        "back" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M15 5l-7 7 7 7"/></svg>"##,
        "plus" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M12 5v14M5 12h14"/></svg>"##,
        "file" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="1.8" d="M6 3h8l4 4v14H6zM14 3v4h4"/></svg>"##,
        "lib" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M4 4h2v16H4zM9 4h2v16H9zM14.2 4.6l1.9-.5 3.9 15.3-1.9.5z"/></svg>"##,
        "queue" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M3 6h12M3 11h12M3 16h7M16 14v7l6-3.5z"/></svg>"##,
        "more" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/></svg>"##,
        "addpl" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M3 6h12M3 11h12M3 16h6M17 13v8M13 17h8"/></svg>"##,
        "trash" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg>"##,
        "edit" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 20h4L19 9l-4-4L4 16zM13 7l4 4"/></svg>"##,
        "up" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M6 15l6-6 6 6"/></svg>"##,
        "down" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M6 9l6 6 6-6"/></svg>"##,
        "img" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4"/><circle cx="15.5" cy="9.5" r="1.3"/></svg>"##,
        "minus" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M5 12h14"/></svg>"##,
        "scope" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5 21 21"/></svg>"##,
        "tag" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M3 3h8l10 10-8 8L3 11z"/><circle cx="7.5" cy="7.5" r="1.3"/></svg>"##,
        "sort" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M3 6h18M6 12h12M10 18h4"/></svg>"##,
        "tint" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 7h9M17 7h3M4 17h3M11 17h9M13 4v6M7 14v6"/></svg>"##,
        "grid" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"/></svg>"##,
        "check" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M5 12l5 5 9-10"/></svg>"##,
        "grip" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="9" cy="6" r="1.6"/><circle cx="15" cy="6" r="1.6"/><circle cx="9" cy="12" r="1.6"/><circle cx="15" cy="12" r="1.6"/><circle cx="9" cy="18" r="1.6"/><circle cx="15" cy="18" r="1.6"/></svg>"##,
        "rescan" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M20 11a8 8 0 0 0-14.5-4M4 5v4h4M4 13a8 8 0 0 0 14.5 4M20 19v-4h-4"/></svg>"##,
        "pin" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" d="M9 3h6l-1 6 3 3v2H7v-2l3-3zM12 14v7"/></svg>"##,
        "disc" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="12" cy="12" r="9" fill="none" stroke="#fff" stroke-width="2"/><circle cx="12" cy="12" r="2.5"/></svg>"##,
        "user" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="12" cy="8" r="4" fill="none" stroke="#fff" stroke-width="2"/><path fill="none" stroke="#fff" stroke-width="2" d="M4 21c0-4 4-6 8-6s8 2 8 6"/></svg>"##,
        "clock" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="12" cy="12" r="9" fill="none" stroke="#fff" stroke-width="2"/><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M12 7v5l3 2"/></svg>"##,
        "newc" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 6h16v14H4zM4 10h16M8 3v4M16 3v4M12 13v5M9.5 15.5h5"/></svg>"##,
        "heart" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M12 20s-8-5-8-11a4.5 4.5 0 0 1 8-2.5A4.5 4.5 0 0 1 20 9c0 6-8 11-8 11z"/></svg>"##,
        "heartf" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M12 20s-8-5-8-11a4.5 4.5 0 0 1 8-2.5A4.5 4.5 0 0 1 20 9c0 6-8 11-8 11z"/></svg>"##,
        "heartfl" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><clipPath id="c"><polygon points="0,0 12,0 10.56,7.68 12.24,13.92 11.04,24 0,24"/></clipPath><path clip-path="url(#c)" fill="#fff" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M12 20s-8-5-8-11a4.5 4.5 0 0 1 8-2.5A4.5 4.5 0 0 1 20 9c0 6-8 11-8 11z"/></svg>"##,
        "heartfr" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><clipPath id="c"><polygon points="12.72,0 24,0 24,24 11.76,24 12.96,13.92 11.28,7.68"/></clipPath><path clip-path="url(#c)" fill="#fff" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M12 20s-8-5-8-11a4.5 4.5 0 0 1 8-2.5A4.5 4.5 0 0 1 20 9c0 6-8 11-8 11z"/></svg>"##,
        "bars" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round" d="M5 20v-8M12 20V5M19 20v-5"/></svg>"##,
        "unp" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="12" cy="12" r="9" fill="none" stroke="#fff" stroke-width="2" stroke-dasharray="3.2 3.2"/></svg>"##,
        "linear" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M4 6h16M4 12h16M4 18h16"/></svg>"##,
        "tree" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M5 4v14M5 8h5M5 18h5M10 5h10v6H10zM10 15h10v6H10z"/></svg>"##,
        "lyr" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M6 7h5v5H8.5c0 2 1 3 2.5 3v2c-3 0-5-2-5-5zM14 7h5v5h-2.5c0 2 1 3 2.5 3v2c-3 0-5-2-5-5z"/></svg>"##,
        "selall" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 4h16v16H4zM8 12l3 3 5-6"/></svg>"##,
        "selnone" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 4h16v16H4z"/></svg>"##,
        "plist" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M3 6h13M3 11h13M3 16h7M19 17V8l3-1"/><circle cx="17" cy="18" r="2.2"/></svg>"##,
        "x" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M6 6l12 12M18 6L6 18"/></svg>"##,
        "noteC" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path transform="translate(-3 0)" fill="none" stroke="#fff" stroke-width="1.6" d="M9 18V5l12-2v13M12 18a3 3 0 1 1-3-3 3 3 0 0 1 3 3zm12-2a3 3 0 1 1-3-3 3 3 0 0 1 3 3z"/></svg>"##,
        "spk_x" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 9l5 6M21 9l-5 6"/></svg>"##,
        "spk_hi" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 8a5 5 0 0 1 0 8M19 5a9 9 0 0 1 0 14"/></svg>"##,
        "spk_lo" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 8a5 5 0 0 1 0 8"/></svg>"##,
        _ => return None,
    })
}

/// One drawable element of an icon.
struct Elem {
    path: tiny_skia::Path,
    fill: bool,
    stroke: Option<tiny_skia::Stroke>,
    clip: bool,
}

/// An icon read from its SVG string: elements in 24 x 24 user units, viewBox origin, clip polygon.
struct Icon {
    origin: (f32, f32),
    size: (f32, f32),
    elems: Vec<Elem>,
    clip: Option<tiny_skia::Path>,
}

/// Attributes of one tag: `name="value"` pairs.
fn attrs(tag: &str) -> Vec<(&str, &str)> {
    let mut v = vec![];
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
        let after = &rest[eq + 2..];
        let Some(end) = after.find('"') else { break };
        v.push((key, &after[..end]));
        rest = &after[end + 1..];
    }
    v
}

/// Numbers of an SVG list (path data, points, viewBox). `flag` positions (arc flags) take one digit only ("011" = 0, 1, 1).
struct Nums<'a> {
    s: &'a [u8],
    i: usize,
}

impl Nums<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    /// True when a number starts here (after separators).
    fn more(&mut self) -> bool {
        self.skip();
        self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'-' | b'+' | b'.')
    }
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
    fn num(&mut self) -> Option<f32> {
        self.skip();
        let st = self.i;
        let s = self.s;
        if self.i < s.len() && matches!(s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < s.len() && (s[self.i].is_ascii_digit() || (s[self.i] == b'.' && !dot)) {
            dot |= s[self.i] == b'.';
            self.i += 1;
        }
        if self.i < s.len() && matches!(s[self.i], b'e' | b'E') {
            self.i += 1;
            if self.i < s.len() && matches!(s[self.i], b'-' | b'+') {
                self.i += 1;
            }
            while self.i < s.len() && s[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        std::str::from_utf8(&s[st..self.i]).ok()?.parse().ok()
    }
}

/// SVG elliptical arc (endpoint form, SVG 1.1 F.6.5 / F.6.6) as cubic Beziers of at most 90 degrees each.
#[allow(clippy::too_many_arguments)]
fn arc_to(pb: &mut tiny_skia::PathBuilder, (x1, y1): (f32, f32), rx: f32, ry: f32, rot_deg: f32, large: bool, sweep: bool, (x2, y2): (f32, f32)) {
    if (x1 - x2).abs() < 1e-6 && (y1 - y2).abs() < 1e-6 {
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-6 || ry < 1e-6 {
        pb.line_to(x2, y2);
        return;
    }
    let (sn, cs) = rot_deg.to_radians().sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (x1p, y1p) = (cs * dx + sn * dy, -sn * dx + cs * dy);
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let k = lam.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p).max(0.0);
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let (cxp, cyp) = (co * rx * y1p / ry, -co * ry * x1p / rx);
    let (cx, cy) = (cs * cxp - sn * cyp + (x1 + x2) / 2.0, sn * cxp + cs * cyp + (y1 + y2) / 2.0);
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
    let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let th1 = ang(1.0, 0.0, ux, uy);
    let mut dth = ang(ux, uy, vx, vy);
    if !sweep && dth > 0.0 {
        dth -= std::f32::consts::TAU;
    } else if sweep && dth < 0.0 {
        dth += std::f32::consts::TAU;
    }
    let n = (dth.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dth / n as f32;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    // point and derivative on the ellipse at angle a, rotated and moved to the centre
    let pt = |a: f32| {
        let (s, c) = a.sin_cos();
        let (ex, ey) = (rx * c, ry * s);
        let (dx, dy) = (-rx * s, ry * c);
        ((cs * ex - sn * ey + cx, sn * ex + cs * ey + cy), (cs * dx - sn * dy, sn * dx + cs * dy))
    };
    for k in 0..n {
        let a0 = th1 + step * k as f32;
        let a1 = a0 + step;
        let ((p0x, p0y), (d0x, d0y)) = pt(a0);
        let ((p1x, p1y), (d1x, d1y)) = pt(a1);
        let (ex, ey) = if k + 1 == n { (x2, y2) } else { (p1x, p1y) };
        pb.cubic_to(p0x + t * d0x, p0y + t * d0y, p1x - t * d1x, p1y - t * d1y, ex, ey);
    }
}

/// SVG path data to a tiny-skia path (M L H V C S Q T A Z, absolute and relative). None on a malformed string.
fn path_data(d: &str, dx: f32, dy: f32) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    let mut n = Nums { s: d.as_bytes(), i: 0 };
    let (mut cur, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let mut last_c: Option<(f32, f32)> = None; // last cubic control point (S)
    let mut last_q: Option<(f32, f32)> = None; // last quadratic control point (T)
    let mut cmd = b'M';
    loop {
        n.skip();
        if n.i >= n.s.len() {
            break;
        }
        let c = n.s[n.i];
        if c.is_ascii_alphabetic() {
            cmd = c;
            n.i += 1;
        } else if !n.more() {
            return None;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { cur } else { (0.0, 0.0) };
        let pt = |n: &mut Nums| -> Option<(f32, f32)> { Some((n.num()? + ox, n.num()? + oy)) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = pt(&mut n)?;
                pb.move_to(p.0 + dx, p.1 + dy);
                cur = p;
                start = p;
                cmd = if rel { b'l' } else { b'L' }; // further pairs are line-tos
                last_c = None;
                last_q = None;
            }
            b'L' => {
                let p = pt(&mut n)?;
                pb.line_to(p.0 + dx, p.1 + dy);
                cur = p;
                last_c = None;
                last_q = None;
            }
            b'H' => {
                let x = n.num()? + ox;
                cur.0 = x;
                pb.line_to(cur.0 + dx, cur.1 + dy);
                last_c = None;
                last_q = None;
            }
            b'V' => {
                let y = n.num()? + oy;
                cur.1 = y;
                pb.line_to(cur.0 + dx, cur.1 + dy);
                last_c = None;
                last_q = None;
            }
            b'C' | b'S' => {
                let c1 = if cmd.to_ascii_uppercase() == b'C' {
                    pt(&mut n)?
                } else {
                    last_c.map_or(cur, |l| (2.0 * cur.0 - l.0, 2.0 * cur.1 - l.1))
                };
                let c2 = pt(&mut n)?;
                let p = pt(&mut n)?;
                pb.cubic_to(c1.0 + dx, c1.1 + dy, c2.0 + dx, c2.1 + dy, p.0 + dx, p.1 + dy);
                cur = p;
                last_c = Some(c2);
                last_q = None;
            }
            b'Q' | b'T' => {
                let q = if cmd.to_ascii_uppercase() == b'Q' {
                    pt(&mut n)?
                } else {
                    last_q.map_or(cur, |l| (2.0 * cur.0 - l.0, 2.0 * cur.1 - l.1))
                };
                let p = pt(&mut n)?;
                pb.quad_to(q.0 + dx, q.1 + dy, p.0 + dx, p.1 + dy);
                cur = p;
                last_q = Some(q);
                last_c = None;
            }
            b'A' => {
                let (rx, ry, rot) = (n.num()?, n.num()?, n.num()?);
                let (large, sweep) = (n.flag()?, n.flag()?);
                let p = pt(&mut n)?;
                arc_to(&mut pb, (cur.0 + dx, cur.1 + dy), rx, ry, rot, large, sweep, (p.0 + dx, p.1 + dy));
                cur = p;
                last_c = None;
                last_q = None;
            }
            b'Z' => {
                pb.close();
                cur = start;
                last_c = None;
                last_q = None;
                // a number right after Z would loop forever: only a new command may follow
                n.skip();
                if n.i < n.s.len() && !n.s[n.i].is_ascii_alphabetic() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    pb.finish()
}

/// Circle as SVG / resvg draw it: starts at the right, clockwise on screen (matters for the dashed "unp" ring).
fn circle(cx: f32, cy: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(cx + r, cy);
    arc_to(&mut pb, (cx + r, cy), r, r, 0.0, false, true, (cx, cy + r));
    arc_to(&mut pb, (cx, cy + r), r, r, 0.0, false, true, (cx - r, cy));
    arc_to(&mut pb, (cx - r, cy), r, r, 0.0, false, true, (cx, cy - r));
    arc_to(&mut pb, (cx, cy - r), r, r, 0.0, false, true, (cx + r, cy));
    pb.close();
    pb.finish()
}

impl Icon {
    /// Reads one icon string of the table above. Presentation attributes of `<svg>` are inherited by its elements.
    fn parse(src: &str) -> Option<Icon> {
        let mut ic = Icon { origin: (0.0, 0.0), size: (24.0, 24.0), elems: vec![], clip: None };
        let mut root: Vec<(&str, &str)> = vec![];
        let mut in_clip = false;
        for part in src.split('<').skip(1) {
            let tag = part.split('>').next()?.trim_end_matches('/');
            let name = tag.split_whitespace().next()?;
            let at = attrs(tag);
            let get = |k: &str| at.iter().rev().find(|(x, _)| *x == k).map(|(_, v)| *v).or_else(|| root.iter().find(|(x, _)| *x == k).map(|(_, v)| *v));
            match name {
                "svg" => {
                    if let Some(vb) = at.iter().find(|(k, _)| *k == "viewBox").map(|(_, v)| *v) {
                        let mut n = Nums { s: vb.as_bytes(), i: 0 };
                        ic.origin = (n.num()?, n.num()?);
                        ic.size = (n.num()?, n.num()?);
                    }
                    root = at.into_iter().filter(|(k, _)| *k != "viewBox" && *k != "xmlns").collect();
                }
                "clipPath" => in_clip = true,
                "/clipPath" => in_clip = false,
                "polygon" if in_clip => {
                    let mut n = Nums { s: get("points")?.as_bytes(), i: 0 };
                    let mut pb = tiny_skia::PathBuilder::new();
                    let mut first = true;
                    while n.more() {
                        let (x, y) = (n.num()?, n.num()?);
                        if first {
                            pb.move_to(x, y);
                            first = false;
                        } else {
                            pb.line_to(x, y);
                        }
                    }
                    pb.close();
                    ic.clip = pb.finish();
                }
                "path" | "circle" => {
                    let (mut tx, mut ty) = (0.0, 0.0);
                    if let Some(t) = at.iter().find(|(k, _)| *k == "transform").map(|(_, v)| *v) {
                        let inner = t.strip_prefix("translate(")?.strip_suffix(')')?;
                        let mut n = Nums { s: inner.as_bytes(), i: 0 };
                        tx = n.num()?;
                        ty = if n.more() { n.num()? } else { 0.0 };
                    }
                    let path = if name == "path" {
                        path_data(get("d")?, tx, ty)?
                    } else {
                        let f = |k: &str| at.iter().find(|(x, _)| *x == k).and_then(|(_, v)| v.parse::<f32>().ok());
                        circle(f("cx")? + tx, f("cy")? + ty, f("r")?)?
                    };
                    let fill = get("fill").is_none_or(|v| v != "none"); // SVG default fill: black (drawn white like every colour)
                    let stroke = get("stroke").filter(|v| *v != "none").map(|_| {
                        let mut s = tiny_skia::Stroke { width: get("stroke-width").and_then(|w| w.parse().ok()).unwrap_or(1.0), ..Default::default() };
                        s.line_cap = match get("stroke-linecap") {
                            Some("round") => tiny_skia::LineCap::Round,
                            Some("square") => tiny_skia::LineCap::Square,
                            _ => tiny_skia::LineCap::Butt,
                        };
                        s.line_join = match get("stroke-linejoin") {
                            Some("round") => tiny_skia::LineJoin::Round,
                            Some("bevel") => tiny_skia::LineJoin::Bevel,
                            _ => tiny_skia::LineJoin::Miter,
                        };
                        if let Some(d) = get("stroke-dasharray") {
                            let mut n = Nums { s: d.as_bytes(), i: 0 };
                            let mut v = vec![];
                            while n.more() {
                                if let Some(x) = n.num() {
                                    v.push(x);
                                } else {
                                    break;
                                }
                            }
                            if v.len() % 2 == 1 {
                                v.extend(v.clone()); // SVG: an odd list is repeated
                            }
                            s.dash = tiny_skia::StrokeDash::new(v, 0.0);
                        }
                        s
                    });
                    ic.elems.push(Elem { path, fill, stroke, clip: get("clip-path").is_some() });
                }
                _ => {}
            }
        }
        Some(ic)
    }

    /// White icon, `px` x `px` pixels, premultiplied RGBA.
    fn render(&self, px: u32) -> Option<egui::ColorImage> {
        let mut pm = tiny_skia::Pixmap::new(px, px)?;
        let (sx, sy) = (px as f32 / self.size.0, px as f32 / self.size.1);
        let tf = tiny_skia::Transform::from_row(sx, 0.0, 0.0, sy, -self.origin.0 * sx, -self.origin.1 * sy);
        let mask = self.clip.as_ref().and_then(|c| {
            let mut m = tiny_skia::Mask::new(px, px)?;
            m.fill_path(c, tiny_skia::FillRule::Winding, true, tf);
            Some(m)
        });
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.anti_alias = true;
        for e in &self.elems {
            let m = if e.clip { mask.as_ref() } else { None };
            if e.fill {
                pm.fill_path(&e.path, &paint, tiny_skia::FillRule::Winding, tf, m);
            }
            if let Some(s) = &e.stroke {
                pm.stroke_path(&e.path, &paint, s, tf, m);
            }
        }
        Some(egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pm.data()))
    }
}

/// Texture of icon `name` at `px` pixels, drawn once per (icon, size) and kept (icon names and sizes are a small fixed set;
/// animated sizes add a few; the table is emptied if it ever passes 512 entries). Keyed by the address of the icon's static
/// SVG string: no allocation per paint.
fn tex(ctx: &egui::Context, name: &str, px: u32) -> Option<egui::TextureId> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static TEX: OnceLock<Mutex<HashMap<(usize, u32), Option<egui::TextureHandle>>>> = OnceLock::new();
    let src = svg(name)?;
    let key = (src.as_ptr() as usize, px.clamp(1, 1024));
    let mut m = TEX.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = m.get(&key) {
        return t.as_ref().map(|t| t.id());
    }
    if m.len() >= 512 {
        m.clear();
    }
    let t = Icon::parse(src).and_then(|ic| ic.render(key.1)).map(|img| ctx.load_texture(format!("ic_{name}_{}", key.1), img, egui::TextureOptions::LINEAR));
    let id = t.as_ref().map(|t| t.id());
    m.insert(key, t);
    id
}

/// Pixel size of a `size` point icon on this screen (egui's own rounding for image size hints).
fn px_of(ctx: &egui::Context, size: f32) -> u32 {
    (size * ctx.pixels_per_point()).round().max(1.0) as u32
}

/// Paints icon `name` (without the "svg:" prefix) centred on `c`, `size` px square, tinted `ink`.
pub fn paint(p: &egui::Painter, c: Pos2, size: f32, name: &str, ink: Color32) {
    let ppp = p.ctx().pixels_per_point();
    let Some(t) = tex(p.ctx(), name, px_of(p.ctx(), size)) else { return };
    let rect = Rect::from_center_size(c, egui::vec2(size, size));
    let rect = Rect::from_min_size(egui::pos2((rect.min.x * ppp).round() / ppp, (rect.min.y * ppp).round() / ppp), rect.size());
    p.image(t, rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), ink);
}

/// Icon as a widget: takes `size` x `size` points of layout space.
pub fn show(ui: &mut egui::Ui, name: &str, size: f32, tint: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint(ui.painter(), r.center(), size, name, tint);
    resp
}

/// Texture of icon `name` rendered at `size` points (for meshes that draw it rotated or in pieces).
pub fn texture(ctx: &egui::Context, name: &str, size: f32) -> Option<egui::TextureId> {
    tex(ctx, name, px_of(ctx, size))
}

/// Like `paint`, rotated by `ang` radians around `c` (the spinning rescan icon).
pub fn paint_rot(p: &egui::Painter, c: Pos2, size: f32, name: &str, ink: Color32, ang: f32) {
    let Some(t) = texture(p.ctx(), name, size) else { return };
    let mut m = egui::Mesh::with_texture(t);
    let h = size / 2.0;
    let (s, co) = ang.sin_cos();
    for (x, y, u, v) in [(-h, -h, 0.0, 0.0), (h, -h, 1.0, 0.0), (h, h, 1.0, 1.0), (-h, h, 0.0, 1.0)] {
        m.vertices.push(egui::epaint::Vertex { pos: c + egui::vec2(x * co - y * s, x * s + y * co), uv: egui::pos2(u, v), color: ink });
    }
    m.indices.extend([0, 1, 2, 0, 2, 3]);
    p.add(m);
}

/// Angle of an icon spinning once per second (HTML rspin: 1 s linear infinite).
pub fn spin_angle(ctx: &egui::Context) -> f32 {
    crate::app::rp(ctx);
    (ctx.input(|i| i.time) % 1.0) as f32 * std::f32::consts::TAU
}
