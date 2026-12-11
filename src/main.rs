#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]
// egui 0.38 deprecates Id::new (the app needs stable, hash-based ids, so Id::unique is wrong) and a few scroll-area / Ui accessors
#![allow(deprecated)]

mod lyrics;
mod lysearch;
mod mxm2;
mod prio;
mod qdrag;
mod qsort;
mod analyse;
mod app;
mod art;
mod artedit;
mod artsearch;
mod tagedit;
mod tagsearch;
mod audio;
mod db;
mod direct;
mod direct_flac;
mod direct_m4a;
mod direct_opus;
mod eq;
mod fx;
mod icons;
mod piclen;
mod resamp;
mod keymap;
mod scan;
mod scroll;
mod seekwave;
mod tabwheel;
mod tagread;
mod theme;
mod viz;

/// Largest window side in physical pixels (the GPU device allows textures up to 8192).
const MAX_PX: f32 = 8000.0;
/// Smallest window (inner size, points). Width 360: the phone bar still fits (seek 20 + controls 40 px buttons on 39 px tracks).
/// Height 700: the cover shrinks to the height that is left (`side_for` in app.rs), so the layout still works.
pub const MIN_W: f32 = 360.0;
pub const MIN_H: f32 = 700.0;
/// Phone-size window, computed from the cover: full-width cover (`PHONE_COVER`) + `PHONE_REST` below it = title block with a two-line
/// title (14 + 51 + 29) + gap 14 + visualiser 96 + bottom bar 169 + margin 6, so the wave never reaches the title or the bar.
pub const PHONE_COVER: f32 = 510.0;
pub const PHONE_REST: f32 = 379.0;

/// Size of the phone-size window (points): height = cover + `PHONE_REST`, capped to the monitor minus ~90 points for title bar / taskbar
/// (1080p at 125 % Windows scaling is 864 points); a cover that no longer fits shrinks and the WIDTH follows it (no side margins).
pub fn phone_size(ctx: &eframe::egui::Context) -> eframe::egui::Vec2 {
    let cap = ctx.input(|i| i.viewport().monitor_size).map_or(f32::MAX, |s| s.y - 90.0);
    let h = (PHONE_COVER + PHONE_REST).min(cap).max(MIN_H);
    eframe::egui::vec2((h - PHONE_REST).clamp(MIN_W, PHONE_COVER), h)
}

/// Window / taskbar icon: green circle with a black play triangle (the exe file icon is embedded by build.rs).
fn window_icon() -> eframe::egui::IconData {
    match image::load_from_memory(include_bytes!("../assets/rsmus_win.png")) {
        Ok(im) => {
            let im = im.to_rgba8();
            eframe::egui::IconData { width: im.width(), height: im.height(), rgba: im.into_raw() }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}

fn main() -> eframe::Result {
    // without a console the app would just vanish when the library cannot be opened: say why
    let db0 = match db::open() {
        Ok(d) => d,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("rsmus")
                .set_description(format!("The library database cannot be opened.\n\n{e}\n\nClose other copies of rsmus and check that %APPDATA%\\rsmus can be written."))
                .show();
            return Ok(());
        }
    };
    let mut size = [1100.0, 700.0];
    let mut zoom = 1.0f32;
    let mut maximized = false;
    // R284: one connection for both settings reads (it is closed before the window opens)
    if let Some(v) = db::get_setting(&db0, "win") {
        let p: Vec<&str> = v.split(',').collect();
        if let (Some(w), Some(h)) = (p.first().and_then(|x| x.parse::<f32>().ok()), p.get(1).and_then(|x| x.parse::<f32>().ok())) {
            if w >= 300.0 && h >= 200.0 {
                // never start larger than one 4K monitor (the saved size once spanned 3 monitors: 5334x1958)
                size = [w.min(3840.0), h.min(2160.0)];
            }
        }
        maximized = p.get(2) == Some(&"1");
    }
    // the saved text size scales the minimum window (points x zoom = logical pixels)
    if let Some(z) = db::get_setting(&db0, "zoom").and_then(|v| v.parse::<f32>().ok()) {
        zoom = z.clamp(0.8, 1.5);
    }
    drop(db0);
    size = [size[0].max(MIN_W * zoom), size[1].max(MIN_H * zoom)];
    let vb = eframe::egui::ViewportBuilder::default()
        .with_title("rsmus")
        .with_icon(window_icon())
        .with_decorations(false)
        .with_resizable(true)
        .with_inner_size(size)
        .with_maximized(maximized)
        .with_min_inner_size([MIN_W * zoom, MIN_H * zoom])
        .with_max_inner_size([MAX_PX, MAX_PX]);
    let mut wgpu_cfg = eframe::egui_wgpu::WgpuConfiguration::default();
    // DX12 is the default on Windows (the Vulkan swapchain re-creation leaked commit memory while resizing); WGPU_BACKEND still overrides
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_cfg.wgpu_setup {
        if eframe::wgpu::Backends::from_env().is_none() {
            c.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
    }
    let opts = eframe::NativeOptions { viewport: vb, wgpu_options: wgpu_cfg, ..Default::default() };
    let res = eframe::run_native("rsmus", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))));
    // no console: without a message the app would just vanish when the window or the graphics device cannot be created
    if let Err(e) = &res {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("rsmus")
            .set_description(format!("The window cannot be opened.\n\n{e}\n\nUpdate the graphics driver, or set WGPU_BACKEND=vulkan and start again."))
            .show();
    }
    res
}
