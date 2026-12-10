//! Quality analysis for Song details (like Spek): decode once, FFT, spectrogram, find an encoder's lowpass, give a verdict.
//! The verdict is an ESTIMATE from the lowpass frequency (LAME: 128k ~16-17 kHz, 192k ~19 kHz, 320k ~20 kHz; other encoders differ).
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

const N: usize = 4096; // FFT size, frames do not overlap
const HALF: usize = N / 2 + 1;
pub const ROWS: usize = 256; // spectrogram height, row 0 = the highest frequency
pub const COLS: usize = 600; // spectrogram width at most
pub const FLOOR_DB: f32 = -120.0; // spectrogram level 0
const HIST: usize = 141; // 1 dB steps, -140 ..= 0

pub struct Report {
    pub spec: Vec<u8>, // cols x ROWS, row by row; 0 = FLOOR_DB or less, 255 = full scale
    pub cols: usize,
    pub rate: u32,
    pub codec: &'static str,
    pub edge: Option<f32>, // sharp lowpass, Hz
    pub top: f32,          // highest frequency with any content, Hz
    pub silent: bool,      // too quiet to judge
}

pub struct Verdict {
    pub headline: String,
    pub detail: String,
    pub flag: bool, // the file claims more than it holds
}

/// In-place radix-2 FFT (length = power of two). `tw[k]` = e^(-2 pi i k / len).
fn fft(re: &mut [f32], im: &mut [f32], tw: &[(f32, f32)]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (c, s) = tw[k * step];
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

struct Acc {
    win: Vec<f32>,
    tw: Vec<(f32, f32)>,
    block: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    hist: Vec<u32>,      // HALF x HIST: how often each bin reached each level (loud frames only)
    loud: u32,           // frames counted in `hist`
    frames: Vec<[u8; ROWS]>, // at most 4 x COLS columns: pairs are merged (max) when full, `group` frames per column
    group: usize,
    pend: [u8; ROWS],
    pend_n: usize,
}

impl Acc {
    fn new() -> Acc {
        let tau = std::f32::consts::TAU;
        Acc {
            win: (0..N).map(|i| 0.5 - 0.5 * (tau * i as f32 / N as f32).cos()).collect(),
            tw: (0..N / 2).map(|k| { let a = -tau * k as f32 / N as f32; (a.cos(), a.sin()) }).collect(),
            block: Vec::with_capacity(N),
            re: vec![0.0; N],
            im: vec![0.0; N],
            hist: vec![0; HALF * HIST],
            loud: 0,
            frames: Vec::new(),
            group: 1,
            pend: [0; ROWS],
            pend_n: 0,
        }
    }

    fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            self.block.push(if s.is_finite() { s } else { 0.0 });
            if self.block.len() == N {
                self.frame();
                self.block.clear();
            }
        }
    }

    fn frame(&mut self) {
        let power = self.block.iter().map(|x| x * x).sum::<f32>() / N as f32;
        let loud = power > 1e-6; // above -60 dBFS: silence and fades say nothing about the lowpass
        for i in 0..N {
            self.re[i] = self.block[i] * self.win[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.tw);
        let mut col = [0u8; ROWS];
        for b in 0..HALF {
            // a full-scale sine reads 0 dB (Hann window)
            let mag = (self.re[b] * self.re[b] + self.im[b] * self.im[b]).sqrt() * 4.0 / N as f32;
            let db = 20.0 * mag.max(1e-9).log10();
            if loud {
                let h = (db + 140.0).clamp(0.0, (HIST - 1) as f32) as usize;
                self.hist[b * HIST + h] += 1;
            }
            let v = (((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * 255.0) as u8;
            let row = ROWS - 1 - (b * ROWS / HALF).min(ROWS - 1);
            col[row] = col[row].max(v);
        }
        if loud {
            self.loud += 1;
        }
        for (p, c) in self.pend.iter_mut().zip(col) {
            *p = (*p).max(c);
        }
        self.pend_n += 1;
        if self.pend_n >= self.group {
            self.flush_col();
        }
    }

    /// Moves the column being built into `frames`; a full list is halved (neighbours merged by max) and `group` doubles.
    fn flush_col(&mut self) {
        if self.pend_n == 0 {
            return;
        }
        self.frames.push(self.pend);
        self.pend = [0; ROWS];
        self.pend_n = 0;
        if self.frames.len() >= 4 * COLS {
            let merged: Vec<[u8; ROWS]> = self
                .frames
                .chunks(2)
                .map(|c| {
                    let mut m = c[0];
                    if let Some(d) = c.get(1) {
                        for (a, b) in m.iter_mut().zip(d) {
                            *a = (*a).max(*b);
                        }
                    }
                    m
                })
                .collect();
            self.frames = merged;
            self.group *= 2;
        }
    }

    /// Per bin, the level that the loudest 5 % of the frames reach, lightly smoothed.
    fn levels(&self) -> Vec<f32> {
        let need = (self.loud / 20).max(1);
        let raw: Vec<f32> = (0..HALF)
            .map(|b| {
                let mut seen = 0;
                for h in (0..HIST).rev() {
                    seen += self.hist[b * HIST + h];
                    if seen >= need {
                        return h as f32 - 140.0;
                    }
                }
                -140.0
            })
            .collect();
        (0..HALF)
            .map(|b| {
                let s = &raw[b.saturating_sub(3)..(b + 4).min(HALF)];
                s.iter().sum::<f32>() / s.len() as f32
            })
            .collect()
    }
}

/// A lowpass is a cliff: the level drops 20 dB or more within a few hundred Hz and nothing above comes back.
/// A natural treble roll-off is gradual and is not reported.
fn find_edge(db: &[f32], hz_per_bin: f32) -> Option<f32> {
    let w = |hz: f32| ((hz / hz_per_bin) as usize).max(1);
    let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    let (lo, hi) = (w(7000.0), db.len().saturating_sub(w(700.0)));
    let mut best: Option<(f32, f32, usize)> = None; // drop, level below, bin
    for e in lo..hi {
        let below = mean(&db[e - w(1200.0)..e - w(200.0)]);
        let above = mean(&db[e + w(200.0)..e + w(700.0)]);
        let drop = below - above;
        if drop < 20.0 || below < -105.0 || best.is_some_and(|b| b.0 >= drop) {
            continue;
        }
        let rest = &db[(e + w(700.0)).min(db.len())..];
        if rest.iter().any(|&v| v > below - 15.0) {
            continue;
        }
        best = Some((drop, below, e));
    }
    let (drop, below, e) = best?;
    let from = e - w(500.0);
    let at = (from..db.len()).find(|&b| db[b] < below - drop / 2.0).unwrap_or(e);
    Some(at as f32 * hz_per_bin)
}

/// None = cancelled. `secs` (from the tags, 0 = unknown) only drives `progress` (0 ..= 100).
pub fn analyse(path: &Path, secs: f32, cancel: &AtomicBool, progress: &AtomicU32) -> Result<Option<Report>, String> {
    let mut acc = Acc::new();
    let mut rate = 0u32;
    let mut done = 0u64;
    let codec = crate::audio::decode_first_channel(path, cancel, |r, s| {
        rate = r;
        done += s.len() as u64;
        acc.push(s);
        if secs > 0.0 && r > 0 {
            progress.store((done as f32 / r as f32 / secs * 100.0).min(99.0) as u32, Relaxed);
        }
    })?;
    let Some(codec) = codec else { return Ok(None) };
    acc.flush_col(); // the last, shorter column
    if rate == 0 || acc.frames.is_empty() {
        return Err("no audio to analyse".into());
    }
    let hz = rate as f32 / N as f32;
    let db = acc.levels();
    let silent = acc.loud < 10;
    let top = db.iter().rposition(|&v| v > -115.0).map_or(0.0, |b| b as f32 * hz);
    let edge = if silent { None } else { find_edge(&db, hz) };

    let n = acc.frames.len();
    let cols = n.min(COLS);
    let mut spec = vec![0u8; cols * ROWS];
    for (i, f) in acc.frames.iter().enumerate() {
        let c = i * cols / n;
        for (r, &v) in f.iter().enumerate() {
            let o = &mut spec[r * cols + c];
            *o = (*o).max(v);
        }
    }
    Ok(Some(Report { spec, cols, rate, codec, edge, top, silent }))
}

/// Rough MP3 bitrate whose encoder lowpass sits at `hz`.
fn source_kbps(hz: f32) -> Option<(u32, &'static str)> {
    Some(match hz {
        f if f < 11_500.0 => (64, "64 kbps or lower"),
        f if f < 15_500.0 => (96, "~96 kbps"),
        f if f < 17_500.0 => (128, "~128 kbps"),
        f if f < 19_400.0 => (192, "~160-192 kbps"),
        f if f < 20_800.0 => (320, "~256-320 kbps"),
        _ => return None,
    })
}

fn khz(hz: f32) -> String {
    format!("{:.1} kHz", hz / 1000.0)
}

/// `declared` = the bitrate in the file's header (kbps).
pub fn verdict(r: &Report, declared: Option<u32>) -> Verdict {
    let out = |headline: String, detail: String, flag: bool| Verdict { headline, detail, flag };
    let lossless = r.codec.starts_with("pcm") || r.codec == "flac" || r.codec == "alac";
    if r.silent {
        return out("Cannot judge".into(), "The file is too quiet.".into(), false);
    }
    if r.rate <= 32_000 {
        return out("Low sample rate".into(), format!("{} Hz holds nothing above {}.", r.rate, khz(r.rate as f32 / 2.0)), false);
    }
    let Some(edge) = r.edge else {
        return if r.top >= 20_000.0 {
            out(
                if lossless { "Looks like true lossless".into() } else { "Full range".into() },
                format!("No lowpass found; content up to {}.", khz(r.top)),
                false,
            )
        } else {
            out("Cannot judge".into(), format!("Treble fades out gradually (up to {}), as in old or soft recordings.", khz(r.top)), false)
        };
    };
    let cut = format!("Sharp lowpass at {}.", khz(edge));
    if r.rate > 50_000 && (20_000.0..24_500.0).contains(&edge) {
        return out("May be upsampled".into(), format!("{cut} A {} Hz file with CD / 48 kHz content. Some real hi-res masters look the same.", r.rate), true);
    }
    if r.codec == "opus" {
        // Opus always stops at 20 kHz: that is the codec, not an older source
        if edge >= 19_000.0 {
            return out("Full range for Opus".into(), format!("{cut} Opus never goes above 20 kHz."), false);
        }
        // low-bitrate Opus stops at a fixed bandwidth (NB 4, MB 6, WB 8, SWB 12 kHz, RFC 6716 / RFC 7587 table 1): not an MP3 cut (R193)
        return out("Opus bandwidth limit".into(), format!("{cut} Opus encoders stop at a fixed bandwidth at low bitrates."), false);
    }
    let Some((kbps, name)) = source_kbps(edge) else {
        return out(if lossless { "Looks like true lossless".into() } else { "Full range".into() }, cut, false);
    };
    if lossless {
        return out(format!("May not be lossless: looks like a {name} source"), format!("{cut} Old tape or vinyl masters can roll off like this."), true);
    }
    if r.codec != "mp3" {
        return out(format!("Cut like a {name} MP3"), format!("{cut} {} encoders cut differently from MP3.", r.codec.to_uppercase()), false);
    }
    let upscaled = declared.is_some_and(|d| (d >= 256 && kbps <= 192 && edge < 18_800.0) || (d >= 192 && kbps <= 128));
    match declared {
        Some(d) if upscaled => out(format!("Probably fake {d} kbps: looks like a {name} source"), cut, true),
        _ => out(format!("Looks like a {name} source"), cut, false),
    }
}
