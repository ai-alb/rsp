//! Audio engine: a decoder thread (symphonia + pure-Rust Opus) fills a ring buffer of stereo frames at the device sample rate;
//! the cpal output callback drains it. Seek / load flush the ring via a handshake so the callback stays lock-free.
//! Seamless next song: the UI names it ahead (`preload`), the decoder opens it and at the end of the current song goes straight on
//! into it, with no flush. `Timeline::bound` marks the frame where it starts; the UI picks that up with `take_advanced`.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::sample::Sample as _;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;
use symphonia_opus::OpusDecoder;

type Frame = [f32; 2];

/// Duration (seconds) the container states, per path, for the last songs the decoder opened (newest last, max 64).
/// The UI uses it for a song whose scanned duration is 0.
static DURS: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());

enum Cmd {
    Load { path: PathBuf, start: f64 },
    Seek(f64),
    Stop,
    Preload(Option<PathBuf>),
}

/// Where the current song (the one the UI shows) sits among the frames played since the last flush. Never locked by the callback.
#[derive(Default)]
struct Timeline {
    start: u64,                    // frame where the current song starts
    base: f64,                     // its position (seconds) at that frame
    done: u64,                     // load / seek / stop commands the decoder has carried out
    bound: Option<(u64, PathBuf)>, // the decoder went on into this song at this frame; cleared when the UI takes it over
}

#[derive(Default)]
struct Shared {
    playing: AtomicBool,
    volume: AtomicU32,   // f32 bits
    consumed: AtomicU64, // frames played since the last flush
    tl: Mutex<Timeline>,
    sent: AtomicU64, // load / seek / stop commands sent by the UI
    flush_req: AtomicBool,
    eof: AtomicBool,      // decoder pushed everything
    finished: AtomicBool, // ring drained after eof (set once)
    rate: AtomicU32,
    err: Mutex<Option<String>>,
    dead: AtomicBool, // the output stream reported an error (device unplugged / changed): the UI builds a new Engine
    wave: Vec<AtomicU32>, // last WMASK+1 mono output samples (f32 bits), for the visualiser
    wpos: AtomicUsize,    // total samples written to `wave`
}

const WMASK: usize = 4095;

impl Shared {
    fn tl(&self) -> std::sync::MutexGuard<'_, Timeline> {
        self.tl.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Engine {
    tx: Sender<Cmd>,
    sh: Arc<Shared>,
    _stream: cpal::Stream,
}

impl Engine {
    /// True when a default output device with a usable config exists. Device enumeration can block, so call it off the UI thread.
    pub fn device_ok() -> bool {
        cpal::default_host().default_output_device().is_some_and(|d| d.default_output_config().is_ok())
    }

    pub fn new() -> Result<Engine, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no audio output device")?;
        let cfg = device.default_output_config().map_err(|e| e.to_string())?;
        let fmt = cfg.sample_format();
        let config: cpal::StreamConfig = cfg.into();
        let rate = config.sample_rate as u32;
        let mut shd = Shared::default();
        shd.wave = (0..=WMASK).map(|_| AtomicU32::new(0)).collect();
        let sh = Arc::new(shd);
        sh.volume.store(1.0f32.to_bits(), Relaxed);
        sh.rate.store(rate, Relaxed);
        let (prod, cons) = rtrb::RingBuffer::<Frame>::new(rate as usize * 6); // 6 s: rides out disk / scheduling stalls of the decoder thread
        let stream = match fmt {
            cpal::SampleFormat::F32 => build::<f32>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::U16 => build::<u16>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::I32 => build::<i32>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::I8 => build::<i8>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::U8 => build::<u8>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::I24 => build::<cpal::I24>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::U24 => build::<cpal::U24>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::U32 => build::<u32>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::I64 => build::<i64>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::U64 => build::<u64>(&device, config, cons, sh.clone()),
            cpal::SampleFormat::F64 => build::<f64>(&device, config, cons, sh.clone()),
            other => Err(format!("unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let sh2 = sh.clone();
        std::thread::Builder::new().name("decoder".into()).spawn(move || decoder_thread(rx, prod, sh2, rate)).map_err(|e| e.to_string())?;
        Ok(Engine { tx, sh, _stream: stream })
    }

    pub fn load(&self, path: &str, start: f64, play: bool) {
        self.sh.playing.store(play, Relaxed);
        self.sh.sent.fetch_add(1, AcqRel);
        let _ = self.tx.send(Cmd::Load { path: PathBuf::from(path), start });
    }
    pub fn seek(&self, secs: f64) {
        self.sh.sent.fetch_add(1, AcqRel);
        let _ = self.tx.send(Cmd::Seek(secs));
    }
    pub fn stop(&self) {
        self.sh.playing.store(false, Relaxed);
        self.sh.sent.fetch_add(1, AcqRel);
        let _ = self.tx.send(Cmd::Stop);
    }
    /// The song to go on into when the current one ends (None = stop there). A load drops it.
    pub fn preload(&self, path: Option<&str>) {
        let _ = self.tx.send(Cmd::Preload(path.map(PathBuf::from)));
    }
    /// Once, when playback has moved on into the preloaded song: its path.
    pub fn take_advanced(&self) -> Option<PathBuf> {
        let mut tl = self.sh.tl();
        if tl.done != self.sh.sent.load(Acquire) {
            return None; // a load / seek / stop is on its way: it decides which song plays
        }
        let at = tl.bound.as_ref().map(|b| b.0)?;
        if self.sh.consumed.load(Relaxed) < at {
            return None;
        }
        tl.start = at;
        tl.base = 0.0;
        tl.bound.take().map(|b| b.1)
    }
    pub fn set_playing(&self, p: bool) {
        self.sh.playing.store(p, Relaxed);
    }
    /// Output sample rate in Hz (the rate of the samples returned by `wave`).
    pub fn sample_rate(&self) -> f32 {
        self.sh.rate.load(Relaxed).max(1) as f32
    }
    pub fn is_playing(&self) -> bool {
        self.sh.playing.load(Relaxed)
    }
    pub fn set_volume(&self, v: f32) {
        self.sh.volume.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
    }
    /// Copies the most recent `out.len()` mono output samples (after volume), oldest first (visualiser = the HTML analyser).
    pub fn wave(&self, out: &mut [f32]) {
        let n = out.len();
        let end = self.sh.wpos.load(Acquire);
        for (i, o) in out.iter_mut().enumerate() {
            let idx = end.wrapping_sub(n).wrapping_add(i) & WMASK;
            *o = f32::from_bits(self.sh.wave[idx].load(Relaxed));
        }
    }
    /// Duration of `path` as the decoder read it from the container, if it opened the file.
    pub fn duration(&self, path: &str) -> Option<f64> {
        DURS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k == path).map(|(_, d)| *d)
    }
    pub fn position(&self) -> f64 {
        let rate = self.sh.rate.load(Relaxed).max(1) as f64;
        let tl = self.sh.tl();
        let mut at = self.sh.consumed.load(Relaxed);
        if let Some((b, _)) = &tl.bound {
            at = at.min(*b); // the old song stays at its end until `take_advanced`
        }
        tl.base + at.saturating_sub(tl.start) as f64 / rate
    }
    /// True once when the current song has played to its end.
    pub fn take_finished(&self) -> bool {
        self.sh.finished.swap(false, AcqRel)
    }
    /// True once the output stream has failed; this Engine is then useless.
    pub fn is_dead(&self) -> bool {
        self.sh.dead.load(Acquire)
    }
    pub fn take_error(&self) -> Option<String> {
        self.sh.err.lock().ok().and_then(|mut e| e.take())
    }
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, mut cons: rtrb::Consumer<Frame>, sh: Arc<Shared>) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = config.channels as usize;
    let sh_err = sh.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                if sh.flush_req.load(Acquire) {
                    while cons.pop().is_ok() {}
                    sh.consumed.store(0, Relaxed);
                    sh.flush_req.store(false, Release);
                }
                let playing = sh.playing.load(Relaxed);
                let vol = f32::from_bits(sh.volume.load(Relaxed));
                let mut n = 0u64;
                let mut wp = sh.wpos.load(Relaxed);
                for frame in data.chunks_mut(ch) {
                    let f = if playing { cons.pop().ok() } else { None };
                    let (l, r) = match f {
                        Some(f) => {
                            n += 1;
                            let (l, r) = (f[0] * vol, f[1] * vol);
                            sh.wave[wp & WMASK].store(((l + r) * 0.5).to_bits(), Relaxed);
                            wp = wp.wrapping_add(1);
                            (l, r)
                        }
                        None => (0.0, 0.0),
                    };
                    for (i, s) in frame.iter_mut().enumerate() {
                        // R202: front left / right only; centre, LFE and surround channels of a 5.1 / 7.1 device stay silent
                        *s = T::from_sample(if ch == 1 { (l + r) * 0.5 } else if i == 0 { l } else if i == 1 { r } else { 0.0 });
                    }
                }
                sh.wpos.store(wp, Release);
                if n > 0 {
                    sh.consumed.fetch_add(n, Relaxed);
                }
                if playing && n < (data.len() / ch) as u64 && cons.is_empty() {
                    if sh.eof.swap(false, AcqRel) {
                        sh.finished.store(true, Release);
                    }
                }
            },
            move |e| {
                eprintln!("audio stream error: {e}");
                if let Ok(mut g) = sh_err.err.lock() {
                    *g = Some(format!("Audio device error: {e}"));
                }
                sh_err.dead.store(true, Release);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

struct Active {
    fmt: Box<dyn FormatReader>,
    dec: Box<dyn AudioDecoder>,
    track_id: u32,
    tb: Option<symphonia::core::units::TimeBase>,
    rs: Option<crate::resamp::Resampler>, // None until the first packet tells the file's rate (high-quality sinc, or pass-through at the output rate)
    buf: Vec<f32>,
    mixw: Option<(symphonia::core::audio::Channels, Vec<[f32; 2]>)>, // fold-down weights for the layout last seen (R204)
}

/// Biggest song that is read whole into memory (typical mp3 / flac are far below). Larger files stream from disk.
pub(crate) const RAM_MAX: u64 = 48 * 1024 * 1024;

/// File behind a `BufReader`: symphonia reads 1 to 32 KiB blocks, the buffer turns that into few large reads.
struct BufFile {
    r: std::io::BufReader<File>,
    len: u64,
}

impl std::io::Read for BufFile {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.r, b)
    }
}

impl std::io::Seek for BufFile {
    fn seek(&mut self, p: std::io::SeekFrom) -> std::io::Result<u64> {
        std::io::Seek::seek(&mut self.r, p)
    }
}

impl symphonia::core::io::MediaSource for BufFile {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

fn stream(path: &Path) -> Result<Box<dyn symphonia::core::io::MediaSource>, String> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    Ok(Box::new(BufFile { r: std::io::BufReader::with_capacity(1 << 20, f), len }))
}

/// The song as a media source. A normal song is read whole into memory (a few MB): no disk or drive stall can interrupt playback mid-song.
/// A song above `RAM_MAX` (huge wav / flac) streams from disk instead, so current + preloaded song never hold hundreds of MB.
/// This is the slow part of opening a song (disk, network share); the preload runs it on a helper thread.
fn source(path: &Path) -> Result<Box<dyn symphonia::core::io::MediaSource>, String> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > 0 && size <= RAM_MAX {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Box::new(std::io::Cursor::new(bytes)))
    } else {
        stream(path)
    }
}

fn open(reg: &CodecRegistry, path: &Path) -> Result<Active, String> {
    open_source(reg, path, source(path)?, true)
}

/// Probes the source (fast when it is in memory) and makes the decoder.
/// `record`: remember the container's duration for the UI (playback opens only; the quality analysis must not push songs out).
fn open_source(reg: &CodecRegistry, path: &Path, src: Box<dyn symphonia::core::io::MediaSource>, record: bool) -> Result<Active, String> {
    let mss = MediaSourceStream::new(src, Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let fmt = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("unsupported file: {e}"))?;
    let track = fmt.default_track(TrackType::Audio).ok_or("no audio track")?;
    let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or("no audio parameters")?.clone();
    let (track_id, tb) = (track.id, track.time_base);
    let dur = track.time_base.zip(track.duration).and_then(|(b, d)| b.calc_duration(d)).map(|t| t.as_secs_f64()).filter(|d| d.is_finite() && *d > 0.0);
    let dec = reg.make_audio_decoder(&params, &AudioDecoderOptions::default()).map_err(|e| format!("no decoder: {e}"))?;
    if record {
        let key = path.to_string_lossy().into_owned();
        let mut g = DURS.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|(k, _)| *k != key); // an older value is dropped even when this open finds none (file replaced)
        if let Some(d) = dur {
            if g.len() >= 64 {
                g.remove(0);
            }
            g.push((key, d));
        }
    }
    Ok(Active { fmt, dec, track_id, tb, rs: None, buf: Vec::new(), mixw: None })
}

fn registry() -> CodecRegistry {
    let mut reg = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut reg);
    reg.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    reg
}

/// Decodes a whole file for the quality analysis (not for playback): the first channel at the file's own rate, no resampling.
/// `sink(rate, samples)` gets every decoded block. Returns the codec's short name, or None when `cancel` was set.
pub fn decode_first_channel(path: &Path, cancel: &AtomicBool, mut sink: impl FnMut(u32, &[f32])) -> Result<Option<&'static str>, String> {
    let reg = registry();
    let mut a = open_source(&reg, path, stream(path)?, false)?;
    let codec = a.dec.codec_info().short_name;
    let mut mono: Vec<f32> = Vec::new();
    loop {
        if cancel.load(Relaxed) {
            return Ok(None);
        }
        let packet = match a.fmt.next_packet() {
            Ok(Some(p)) => p,
            // symphonia 0.6.1 readers turn EOF into `Ok(None)`: an `IoError` left here is a real read error
            Ok(None) | Err(SymError::ResetRequired) => return Ok(Some(codec)),
            Err(e) => return Err(format!("read error: {e}")),
        };
        if packet.track_id != a.track_id {
            continue;
        }
        match a.dec.decode(&packet) {
            Ok(b) => {
                let ch = b.spec().channels().count().max(1);
                let rate = b.spec().rate();
                a.buf.resize(b.samples_interleaved(), f32::MID);
                b.copy_to_slice_interleaved(&mut a.buf);
                mono.clear();
                mono.extend(a.buf.chunks_exact(ch).map(|f| f[0]));
                sink(rate, &mono);
            }
            Err(SymError::DecodeError(_)) => {} // a damaged packet is skipped
            Err(e) => return Err(format!("decode error: {e}")),
        }
    }
}

fn decoder_thread(rx: Receiver<Cmd>, mut prod: rtrb::Producer<Frame>, sh: Arc<Shared>, out_rate: u32) {
    crate::prio::set(crate::prio::Prio::High); // the decoder must never wait behind cover/scan threads
    let reg = registry();

    let mut act: Option<Active> = None;
    let mut pending: Vec<Frame> = Vec::new();
    let mut pend_i = 0usize;
    let mut tmp: Vec<Frame> = Vec::new();

    let flush = |sh: &Shared, base_secs: f64| {
        sh.tl().bound = None; // first: the UI must not take over a song that is being thrown away
        sh.eof.store(false, Release);
        sh.finished.store(false, Release);
        sh.flush_req.store(true, Release);
        for _ in 0..300 {
            if !sh.flush_req.load(Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut tl = sh.tl();
        tl.start = 0;
        tl.base = base_secs.max(0.0);
    };

    let mut cur: Option<PathBuf> = None; // the song `act` decodes (kept after its end); None after a failure
    let mut prev: Option<PathBuf> = None; // the song before `cur`, needed while `bound` is set
    let mut next: Option<(PathBuf, Active)> = None; // preloaded, opened ahead
    // the preload's file read, done on a helper thread (a slow disk must not stall the decoder while the ring drains)
    type PreRead = std::sync::mpsc::Receiver<Result<Box<dyn symphonia::core::io::MediaSource>, String>>;
    let mut next_rx: Option<(PathBuf, PreRead)> = None;
    // only one read runs at a time (up to `RAM_MAX` = 48 MB each): `busy` is set while the helper thread lives, `held` is the wanted song waiting for it
    struct Busy(Arc<AtomicBool>);
    impl Drop for Busy {
        fn drop(&mut self) {
            self.0.store(false, Release);
        }
    }
    fn start_read(p: PathBuf, busy: &Arc<AtomicBool>) -> (PathBuf, PreRead) {
        let (tx, rx) = std::sync::mpsc::channel();
        let q = p.clone();
        busy.store(true, Release);
        let guard = Busy(busy.clone());
        // (when the thread cannot start, the closure is dropped: the sender closes, the guard clears `busy`, the poll clears the entry)
        let _ = std::thread::Builder::new().name("preload-read".into()).spawn(move || {
            let _guard = guard;
            let _ = tx.send(source(&q));
        });
        (p, rx)
    }
    let reading = Arc::new(AtomicBool::new(false));
    let mut held: Option<PathBuf> = None;
    let mut ended = false; // `act` reached its end; what follows is decided once `pending` is in the ring
    let mut pushed = 0u64; // frames put into the ring since the last flush
    let mut done = 0u64;
    let mut stash: Option<Cmd> = None; // a command that arrived while the thread waited for room in the ring (R201)

    loop {
        // commands
        let cmd = if let Some(c) = stash.take() {
            Some(c)
        } else if act.is_none() && !ended && pend_i >= pending.len() {
            if next_rx.is_some() || held.is_some() {
                // a preload read is under way: look at it again soon
                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(c) => Some(c),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                }
            }
        } else {
            match rx.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        if let Some(c) = cmd {
            if let Cmd::Preload(want) = c {
                held = None;
                // Has the decoder already gone on into a song that is not wanted any more and not yet heard?
                let rewind = {
                    let mut tl = sh.tl();
                    let played = sh.consumed.load(Relaxed);
                    let unheard = tl.bound.as_ref().is_some_and(|(b, p)| played < *b && want.as_ref() != Some(p));
                    if unheard {
                        tl.bound = None;
                        Some(tl.base + played.saturating_sub(tl.start) as f64 / out_rate as f64)
                    } else {
                        None
                    }
                };
                if let Some(pos) = rewind {
                    // go back to the song that is playing, at the place it has reached
                    pending.clear();
                    pend_i = 0;
                    ended = false;
                    next = None;
                    next_rx = None;
                    act = None;
                    cur = prev.take();
                    if let Some(p) = cur.as_ref() {
                        match open(&reg, p) {
                            Ok(mut a) => {
                                let at = seek(&mut a, pos).unwrap_or(0.0);
                                flush(&sh, at);
                                pushed = 0;
                                act = Some(a);
                            }
                            Err(e) => {
                                flush(&sh, 0.0);
                                pushed = 0;
                                cur = None;
                                if let Ok(mut g) = sh.err.lock() {
                                    *g = Some(e);
                                }
                                sh.eof.store(true, Release);
                            }
                        }
                    }
                }
                // already inside the wanted song (gone on, not yet taken over): nothing to open
                let inside = sh.tl().bound.as_ref().is_some_and(|(_, p)| want.as_ref() == Some(p));
                if !inside && next.as_ref().map(|n| &n.0) != want.as_ref() && next_rx.as_ref().map(|n| &n.0) != want.as_ref() {
                    // a file that does not open is left to the normal song change, which reports it
                    next = None;
                    next_rx = None;
                    if let Some(p) = want {
                        if reading.load(Acquire) {
                            held = Some(p); // the previous read still runs: start this one when it ends
                        } else {
                            next_rx = Some(start_read(p, &reading));
                        }
                    }
                }
                // the current song was already decoded to its end: join the late preload if it has not run out yet
                if next.is_some() && cur.is_some() && act.is_none() && !ended && sh.eof.compare_exchange(true, false, AcqRel, Acquire).is_ok() {
                    ended = true;
                }
                continue;
            }
            pending.clear();
            pend_i = 0;
            ended = false;
            match c {
                Cmd::Stop => {
                    act = None;
                    next = None;
                    next_rx = None;
                    held = None;
                    cur = None;
                    prev = None;
                    flush(&sh, 0.0);
                    pushed = 0;
                }
                Cmd::Load { path, start } => {
                    // drop the old song's buffered audio (up to 6 s) BEFORE the slow part (reading + probing the new file),
                    // otherwise the previous song keeps playing from the ring until the new file is ready
                    drop(act.take());
                    next = None;
                    next_rx = None;
                    held = None;
                    cur = None;
                    prev = None;
                    flush(&sh, 0.0);
                    pushed = 0;
                    match open(&reg, &path) {
                        Ok(mut a) => {
                            if start > 0.5 {
                                let at = seek(&mut a, start).unwrap_or(0.0);
                                flush(&sh, at);
                            }
                            act = Some(a);
                            cur = Some(path);
                        }
                        Err(e) => {
                            if let Ok(mut g) = sh.err.lock() {
                                *g = Some(e);
                            }
                            sh.eof.store(true, Release); // lets the UI move on to the next song
                        }
                    }
                }
                Cmd::Seek(s) => {
                    // The UI seeks in the song it shows. That is `prev` if the decoder has already gone on, and the file has to be
                    // opened again then, or when it was decoded to its end (the last seconds are only in the ring).
                    let gone_on = sh.tl().bound.is_some();
                    if !gone_on && act.is_some() {
                        if let Some(a) = act.as_mut() {
                            // a failed seek leaves decoder, ring and position as they are (R198)
                            if let Ok(at) = seek(a, s) {
                                flush(&sh, at);
                                pushed = 0;
                            }
                        }
                    } else {
                        let later = if gone_on { cur.take() } else { None };
                        if gone_on {
                            cur = prev.take();
                        }
                        let reopened = cur.as_ref().map(|p| open(&reg, p));
                        match reopened {
                            Some(Ok(mut a)) => {
                                let at = seek(&mut a, s).unwrap_or(0.0);
                                flush(&sh, at);
                                pushed = 0;
                                act = Some(a);
                                if let Some(p) = later {
                                    // R200: the song after the one seeked into is read on the helper thread, like every preload
                                    // (inline it held the first audio back for the whole file read on a slow disk or share)
                                    next_rx = None;
                                    held = None;
                                    next = None;
                                    if reading.load(Acquire) {
                                        held = Some(p);
                                    } else {
                                        next_rx = Some(start_read(p, &reading));
                                    }
                                }
                            }
                            Some(Err(e)) => {
                                // the file cannot be opened again (moved, drive gone): tell the UI and let it move on
                                flush(&sh, 0.0);
                                pushed = 0;
                                cur = None;
                                act = None; // else the decoder keeps filling the ring with the song it went on into (R199)
                                next = None;
                                next_rx = None;
                                held = None;
                                if let Ok(mut g) = sh.err.lock() {
                                    *g = Some(e);
                                }
                                sh.eof.store(true, Release);
                            }
                            None => {}
                        }
                    }
                }
                Cmd::Preload(_) => {} // handled above
            }
            done += 1;
            sh.tl().done = done;
            continue;
        }

        // a preload read that finished: probe it (fast, from memory) and keep it for the song change
        let polled = next_rx.as_ref().map(|(p, r)| (p.clone(), r.try_recv()));
        match polled {
            Some((p, Ok(res))) => {
                next_rx = None;
                // a file that does not open is left to the normal song change, which reports it
                next = res.ok().and_then(|src| open_source(&reg, &p, src, true).ok()).map(|a| (p, a));
                // the current song was already decoded to its end: join the late preload if it has not run out yet
                if next.is_some() && cur.is_some() && act.is_none() && !ended && sh.eof.compare_exchange(true, false, AcqRel, Acquire).is_ok() {
                    ended = true;
                }
            }
            Some((_, Err(TryRecvError::Disconnected))) => next_rx = None,
            _ => {}
        }
        if next_rx.is_none() && !reading.load(Acquire) {
            if let Some(p) = held.take() {
                next_rx = Some(start_read(p, &reading));
            }
        }

        // push what is waiting (never while a flush is still pending: the callback would throw the new audio away)
        if pend_i < pending.len() {
            if sh.flush_req.load(Acquire) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let n = prod.slots().min(pending.len() - pend_i);
            if n > 0 {
                if let Ok(mut w) = prod.write_chunk_uninit(n) {
                    let (a, b) = w.as_mut_slices();
                    let (ra, rb) = pending[pend_i..pend_i + n].split_at(a.len());
                    for (d, s) in a.iter_mut().zip(ra) {
                        d.write(*s);
                    }
                    for (d, s) in b.iter_mut().zip(rb) {
                        d.write(*s);
                    }
                    unsafe { w.commit_all() };
                    pend_i += n;
                    pushed += n as u64;
                }
            }
            if pend_i < pending.len() {
                // ring full: wait for room, but wake at once on a command (was `sleep(4 ms)`: 250 wakes a second, command waited for it)
                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(c) => stash = Some(c),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                pending.clear();
                pend_i = 0;
            }
            continue;
        }

        // decode the next packet
        if act.is_none() {
            if ended {
                ended = false;
                // one boundary at a time: a song shorter than the ring ends the normal way
                let free = sh.tl().bound.is_none();
                let taken = if free { next.take() } else { None };
                match taken {
                    Some((p, a)) => {
                        sh.tl().bound = Some((pushed, p.clone()));
                        prev = cur.replace(p);
                        act = Some(a);
                    }
                    None => sh.eof.store(true, Release),
                }
            }
            continue;
        }
        let Some(a) = act.as_mut() else { continue };
        let packet = match a.fmt.next_packet() {
            Ok(Some(p)) => p,
            // an `IoError` is a real read error (dropped share), not the end: it goes to the arm below (R206)
            Ok(None) | Err(SymError::ResetRequired) => {
                if let Some(rs) = a.rs.as_mut() {
                    rs.finish(&mut pending); // the last samples still inside the filter
                }
                act = None;
                ended = true;
                continue;
            }
            Err(e) => {
                if let Ok(mut g) = sh.err.lock() {
                    *g = Some(format!("read error: {e}"));
                }
                act = None;
                sh.eof.store(true, Release);
                continue;
            }
        };
        if packet.track_id != a.track_id {
            continue;
        }
        match a.dec.decode(&packet) {
            Ok(b) => {
                let ch = b.spec().channels().count().max(1);
                let rate = b.spec().rate();
                a.buf.resize(b.samples_interleaved(), f32::MID);
                b.copy_to_slice_interleaved(&mut a.buf);
                tmp.clear();
                if ch > 2 {
                    let chans = b.spec().channels();
                    if !matches!(&a.mixw, Some((c, _)) if c == chans) {
                        a.mixw = Some((chans.clone(), mix_weights(chans)));
                    }
                    let w = a.mixw.as_ref().map_or(&[][..], |m| &m.1[..]);
                    for f in a.buf.chunks_exact(ch) {
                        let (mut l, mut r) = (0.0f32, 0.0f32);
                        for (x, k) in f.iter().zip(w) {
                            l += x * k[0];
                            r += x * k[1];
                        }
                        tmp.push([(l * MIX_GAIN).clamp(-1.0, 1.0), (r * MIX_GAIN).clamp(-1.0, 1.0)]);
                    }
                } else {
                    for f in a.buf.chunks_exact(ch) {
                        tmp.push(if ch == 1 { [f[0], f[0]] } else { [f[0], f[1]] });
                    }
                }
                // a chained stream can change its rate mid-way: flush the old resampler, the next packets get one for the new rate
                if a.rs.as_ref().is_some_and(|r| r.src() != rate) {
                    if let Some(mut old) = a.rs.take() {
                        old.finish(&mut pending);
                    }
                }
                let rs = a.rs.get_or_insert_with(|| crate::resamp::Resampler::new(rate, out_rate));
                rs.process(&tmp, &mut pending);
            }
            Err(SymError::DecodeError(_)) => {} // a damaged packet is skipped
            Err(e) => {
                if let Ok(mut g) = sh.err.lock() {
                    *g = Some(format!("decode error: {e}"));
                }
                act = None;
                sh.eof.store(true, Release);
            }
        }
    }
}

/// Level of a fold-down with more than two channels: the front pair plus centre and surround at 0.707 can reach 2.4 times
/// full scale, so the sum is scaled by 1 / 1.707 and clamped (no LFE in the sum, as Dolby advises).
const MIX_GAIN: f32 = 0.586;

/// Left / right weight of every channel of a frame with more than two channels (ITU-R BS.775 fold-down: centre and surround
/// at -3 dB, LFE dropped). Interleaved order = ascending position bit (symphonia). Unknown layouts use the usual order for the count.
fn mix_weights(c: &symphonia::core::audio::Channels) -> Vec<[f32; 2]> {
    use symphonia::core::audio::Channels;
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let n = c.count();
    let mask: u64 = match c {
        Channels::Positioned(p) => p.bits(),
        _ => match n {
            3 => 0b000_0111,     // FL FR FC
            4 => 0b11_0011,      // FL FR BL BR
            5 => 0b11_0111,      // FL FR FC BL BR
            6 => 0b11_1111,      // FL FR FC LFE BL BR
            7 => 0b111_0000_1111, // FL FR FC LFE BC SL SR
            8 => 0b110_0011_1111, // FL FR FC LFE BL BR SL SR
            _ => 0,
        },
    };
    let mut w: Vec<[f32; 2]> = Vec::with_capacity(n);
    for bit in 0..64u32 {
        if mask >> bit & 1 == 0 {
            continue;
        }
        w.push(match bit {
            0 | 6 | 12 => [1.0, 0.0],      // front left, left of centre, top front left
            1 | 7 | 14 => [0.0, 1.0],      // front right, right of centre, top front right
            2 | 13 | 11 => [H, H],         // centre, top centre
            3 => [0.0, 0.0],               // LFE
            4 | 9 => [H, 0.0],             // rear left, side left
            5 | 10 => [0.0, H],            // rear right, side right
            8 => [H * 0.7, H * 0.7],       // rear centre
            _ => [0.0, 0.0],
        });
    }
    // not a layout we know (discrete count): first two channels as left / right, the rest dropped
    if w.len() != n {
        w = (0..n).map(|i| match i { 0 => [1.0, 0.0], 1 => [0.0, 1.0], _ => [0.0, 0.0] }).collect();
    }
    w
}

/// Seeks `a` to `secs`; returns the position actually reached. Err = the decoder did not move (R198): the caller keeps playing and keeps
/// the ring. When the seek worked but the reached time cannot be worked out (no time base), `secs` is taken as reached.
fn seek(a: &mut Active, secs: f64) -> Result<f64, ()> {
    let whole = secs.floor() as i64;
    let nanos = ((secs - secs.floor()) * 1e9) as u32;
    let time = Time::try_new(whole, nanos.min(999_999_999)).ok_or(())?;
    let to = SeekTo::Time { time, track_id: Some(a.track_id) };
    let r = a.fmt.seek(SeekMode::Accurate, to).map_err(|_| ())?;
    a.dec.reset();
    a.rs = None;
    Ok(a.tb.and_then(|tb| tb.calc_time(r.actual_ts)).map_or(secs, |t| t.as_secs_f64()))
}
