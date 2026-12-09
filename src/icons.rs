//! The HTML's own icons (24x24 SVG, music_player.html `I` table and spk()), rasterised by resvg and tinted at paint time.
//! currentColor is replaced by white; the tint colour multiplies it, so every icon takes hover / accent / theme colours exactly.
use eframe::egui::{self, Color32, Pos2, Rect};

/// Icon names, used as "svg:<name>" strings by the app (same call sites as before).
pub mod ph {
    #[allow(dead_code)]
    pub const BOOKS: &str = "svg:lib";
    pub const PLUS: &str = "svg:plus";
    pub const FOLDER: &str = "svg:folder";
    pub const ARROWS_CLOCKWISE: &str = "svg:rescan";
    pub const TRASH: &str = "svg:trash";
    pub const X: &str = "svg:x";
    #[allow(dead_code)]
    pub const TIMER: &str = "svg:clock";
    pub const FOLDER_OPEN: &str = "svg:folder";
    #[allow(dead_code)]
    pub const COPY: &str = "svg:file";
    pub const PLAYLIST: &str = "svg:note";
    pub const LIST: &str = "svg:linear";
    pub const TREE_STRUCTURE: &str = "svg:tree";
    pub const MAGNIFYING_GLASS: &str = "svg:scope";
    pub const FUNNEL_SIMPLE: &str = "svg:sort";
    #[allow(dead_code)]
    pub const ARROW_UP: &str = "svg:up";
    #[allow(dead_code)]
    pub const ARROW_DOWN: &str = "svg:down";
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
        "roman" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M2 20L7 7l5 13M4 15.5h6M13 6h9M17.5 3.5V6M20 6c-1 4-3.5 6.5-6.5 8M15.5 9c1.5 2.5 3.5 4 6.5 5"/></svg>"##,
        "lrcdl" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M19.35 10.04A7.49 7.49 0 0 0 12 4C9.11 4 6.6 5.64 5.35 8.04A5.994 5.994 0 0 0 0 14c0 3.31 2.69 6 6 6h13c2.76 0 5-2.24 5-5 0-2.64-2.05-4.78-4.65-4.96zM17 13l-5 5-5-5h3V9h4v4h3z"/></svg>"##,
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
        "check" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M5 12l5 5 9-10"/></svg>"##,
        "grip" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><circle cx="9" cy="6" r="1.6"/><circle cx="15" cy="6" r="1.6"/><circle cx="9" cy="12" r="1.6"/><circle cx="15" cy="12" r="1.6"/><circle cx="9" cy="18" r="1.6"/><circle cx="15" cy="18" r="1.6"/></svg>"##,
        "rescan" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M20 11a8 8 0 0 0-14.5-4M4 5v4h4M4 13a8 8 0 0 0 14.5 4M20 19v-4h-4"/></svg>"##,
        "pin" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" d="M9 3h6l-1 6 3 3v2H7v-2l3-3zM12 14v7"/></svg>"##,
        "pinf" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" stroke="#fff" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" d="M9 3h6l-1 6 3 3v2H7v-2l3-3zM12 14v7"/></svg>"##,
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
        "grid" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"/></svg>"##,
        "plist" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M3 6h13M3 11h13M3 16h7M19 17V8l3-1"/><circle cx="17" cy="18" r="2.2"/></svg>"##,
        "x" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="none" stroke="#fff" stroke-width="2" d="M6 6l12 12M18 6L6 18"/></svg>"##,
        "noteC" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path transform="translate(-3 0)" fill="none" stroke="#fff" stroke-width="1.6" d="M9 18V5l12-2v13M12 18a3 3 0 1 1-3-3 3 3 0 0 1 3 3zm12-2a3 3 0 1 1-3-3 3 3 0 0 1 3 3z"/></svg>"##,
        "spk_x" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 9l5 6M21 9l-5 6"/></svg>"##,
        "spk_hi" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 8a5 5 0 0 1 0 8M19 5a9 9 0 0 1 0 14"/></svg>"##,
        "spk_lo" => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path fill="#fff" d="M3 9v6h4l5 4V5L7 9z"/><path fill="none" stroke="#fff" stroke-width="2" d="M16 8a5 5 0 0 1 0 8"/></svg>"##,
        _ => return None,
    })
}

/// Image URI of icon `name`, built once per name (icon names are a fixed set, so the table stays small).
fn uri(name: &str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static URIS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut m = URIS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(u) = m.get(name) {
        return u;
    }
    let u: &'static str = Box::leak(format!("bytes://ic_{name}.svg").into_boxed_str());
    m.insert(name.to_string(), u);
    u
}

/// Paints icon `name` (without the "svg:" prefix) centred on `c`, `size` px square, tinted `ink`.
pub fn paint(p: &egui::Painter, c: Pos2, size: f32, name: &str, ink: Color32) {
    let Some(s) = svg(name) else { return };
    let ppp = p.ctx().pixels_per_point();
    let rect = Rect::from_center_size(c, egui::vec2(size, size));
    let rect = Rect::from_min_size(egui::pos2((rect.min.x * ppp).round() / ppp, (rect.min.y * ppp).round() / ppp), rect.size());
    let img = egui::Image::from_bytes(uri(name), s.as_bytes()).fit_to_exact_size(rect.size());
    match img.load_for_size(p.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            p.image(texture.id, rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), ink);
        }
        Ok(_) => crate::app::rp(p.ctx()),
        Err(_) => {}
    }
}

/// Icon as a widget image (menu buttons etc.).
pub fn image(name: &str, size: f32, tint: Color32) -> egui::Image<'static> {
    let s: &'static str = svg(name).unwrap_or("");
    egui::Image::from_bytes(uri(name), s.as_bytes()).fit_to_exact_size(egui::vec2(size, size)).tint(tint)
}

/// Texture of icon `name` rendered at `size` px (for meshes that draw it rotated or in pieces).
pub fn texture(ctx: &egui::Context, name: &str, size: f32) -> Option<egui::TextureId> {
    let s = svg(name)?;
    let sz = egui::vec2(size, size);
    let img = egui::Image::from_bytes(uri(name), s.as_bytes()).fit_to_exact_size(sz);
    match img.load_for_size(ctx, sz) {
        Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.id),
        Ok(_) => {
            crate::app::rp(ctx);
            None
        }
        Err(_) => None,
    }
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
