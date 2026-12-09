//! The Japanese dictionary (IPADIC, pre-built by the Lindera project) for kanji readings. Not part of the exe and no longer
//! downloaded by the app: a dictionary that is already in `%APPDATA%\rsmus\lindera-ipadic` is still loaded at start.
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const DIR: &str = "lindera-ipadic"; // folder in the data folder

static BUSY: AtomicBool = AtomicBool::new(false);

fn msg() -> &'static Mutex<Option<String>> {
    static M: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn say(s: String) {
    if let Ok(mut m) = msg().lock() {
        *m = Some(s);
    }
}

/// A status message from the worker, once.
pub fn take_msg() -> Option<String> {
    msg().lock().ok().and_then(|mut m| m.take())
}

pub fn dir() -> PathBuf {
    crate::db::data_dir().join(DIR)
}

pub fn installed() -> bool {
    dir().join("dict.words").is_file()
}

/// Loads an installed dictionary in the background. `done` runs after a successful load.
pub fn load_bg(ctx: &egui::Context) {
    if !installed() || crate::japanese::has_dictionary() || BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if crate::japanese::load(&dir()) {
            say("Japanese dictionary loaded".into());
        } else {
            say("Japanese dictionary could not be read".into());
        }
        BUSY.store(false, Ordering::Relaxed);
        ctx.request_repaint();
    });
}
