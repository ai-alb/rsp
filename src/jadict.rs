//! The Japanese dictionary (IPADIC, pre-built by the Lindera project) for kanji readings. Not part of the exe: the user
//! downloads it once from the menu (about 10 MB, 47 MB unpacked) into `%APPDATA%\rsmus\lindera-ipadic`.
//! The archive is checked against the SHA-256 that lindera-ipadic 7.3.0 pins for it before anything is unpacked.
use eframe::egui;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const URL: &str = "https://github.com/lindera/lindera/releases/download/v7.3.0/lindera-ipadic-7.3.0.zip";
const SHA256: &str = "fdf5e04c40be2d49d98610d875ac575fac21ffc67463a8bf808ec717d72d6451";
const DIR: &str = "lindera-ipadic"; // folder inside the archive and in the data folder
pub const SIZE_MB: u32 = 10;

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

pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed)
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
            say("Japanese dictionary could not be read: download it again from the menu".into());
        }
        BUSY.store(false, Ordering::Relaxed);
        ctx.request_repaint();
    });
}

/// Downloads, checks and unpacks the dictionary, then loads it.
pub fn download_bg(ctx: &egui::Context) {
    if BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        say(format!("Downloading the Japanese dictionary ({SIZE_MB} MB)\u{2026}"));
        ctx.request_repaint();
        let r = fetch().and_then(|data| unpack(&data));
        match r {
            Ok(()) => {
                if crate::japanese::load(&dir()) {
                    say("Japanese dictionary ready: kanji are romanized now".into());
                } else {
                    say("Japanese dictionary downloaded but could not be read".into());
                }
            }
            Err(e) => say(format!("Japanese dictionary download failed: {e}")),
        }
        BUSY.store(false, Ordering::Relaxed);
        ctx.request_repaint();
    });
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).tls_config(tls).build();
    ureq::Agent::new_with_config(cfg)
}

fn fetch() -> Result<Vec<u8>, String> {
    let mut resp = agent().get(URL).call().map_err(|e| format!("unreachable ({e})"))?;
    let data = resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(|e| format!("read error ({e})"))?;
    let sum: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if sum != SHA256 {
        return Err("the file is not the expected one (checksum differs)".into());
    }
    Ok(data)
}

/// Unpacks into a temporary folder next to the final one, then swaps it in.
fn unpack(data: &[u8]) -> Result<(), String> {
    let base = crate::db::data_dir();
    let tmp = base.join(format!("{DIR}.part"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("cannot create {} ({e})", tmp.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| format!("bad archive ({e})"))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| format!("bad archive ({e})"))?;
        if f.is_dir() {
            continue;
        }
        // only plain file names directly inside the dictionary folder
        let Some(name) = f.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_owned())) else { continue };
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf).map_err(|e| format!("bad archive ({e})"))?;
        std::fs::write(tmp.join(&name), &buf).map_err(|e| format!("cannot write ({e})"))?;
    }
    if !tmp.join("dict.words").is_file() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("archive has no dictionary".into());
    }
    let fin = dir();
    let _ = std::fs::remove_dir_all(&fin);
    std::fs::rename(&tmp, &fin).map_err(|e| format!("cannot move the folder into place ({e})"))
}
