//! Playing-row equaliser: port of music_player.html `eqFrame` (line ~4529).
//! Three bars (bass 40-180 Hz, mids 300-1800 Hz, highs 2.5-9 kHz) from the same signal as the big wave. The HTML reads the Web Audio analyser
//! (fftSize 2048, Blackman window, smoothingTimeConstant .55, -100..-30 dB mapped to bytes); this does the same maths on the last 2048 output samples.
//! About 30 fps (>= 33 ms between steps), only while playing, plus a short ease-down after pausing.
use crate::audio::Engine;

const N: usize = 2048;
const HALF: usize = N / 2;
/// HTML EQ_SWING: how far a bar swings from the middle (lower = calmer).
const EQ_SWING: f32 = 0.5;

pub struct Eq {
    win: Vec<f64>,
    mag: Vec<f64>,   // smoothed linear magnitudes (analyser smoothing .55)
    bytes: Vec<f32>, // getByteFrequencyData
    wbuf: Vec<f32>,
    re: Vec<f64>,
    im: Vec<f64>,
    lv: [f32; 3],
    avg: [f32; 3],
    sp: [f32; 3],
    last: Option<f64>,
    live: bool, // HTML body.eqlive
}

impl Eq {
    pub fn new() -> Eq {
        // Blackman window, alpha .16 (Web Audio)
        let a = 0.16f64;
        let (a0, a1, a2) = ((1.0 - a) / 2.0, 0.5, a / 2.0);
        let win = (0..N)
            .map(|i| {
                let x = std::f64::consts::PI * 2.0 * i as f64 / N as f64;
                a0 - a1 * x.cos() + a2 * (2.0 * x).cos()
            })
            .collect();
        Eq {
            win,
            mag: vec![0.0; HALF],
            bytes: vec![0.0; HALF],
            wbuf: vec![0.0; N],
            re: vec![0.0; N],
            im: vec![0.0; N],
            lv: [0.0; 3],
            avg: [-1.0; 3],
            sp: [8.0; 3],
            last: None,
            live: false,
        }
    }

    /// Height factor of bar `k` (0..3): CSS scaleY, .2 at rest, up to 1.
    pub fn scale(&self, k: usize) -> f32 {
        if self.live {
            0.2 + 0.8 * self.lv[k].min(1.0)
        } else {
            0.2
        }
    }

    /// Runs one frame of the HTML eqFrame. Returns true while the caller should keep repainting (playing, or still easing down).
    pub fn update(&mut self, now_ms: f64, playing: bool, engine: Option<&Engine>) -> bool {
        let Some(engine) = engine else {
            self.stop();
            return false;
        };
        if !playing && !self.live {
            return false;
        }
        if playing && !self.live {
            self.live = true; // eqStart
            self.last = None;
        }
        if let Some(t) = self.last {
            if now_ms - t < 33.0 {
                return true;
            }
        }
        let dt = self.last.map_or(100.0, |t| (now_ms - t).min(100.0)) as f32;
        self.last = Some(now_ms);
        if !playing {
            // fade: eases down in about half a second
            for l in self.lv.iter_mut() {
                *l *= 0.5f32.powf(dt / 110.0);
            }
            if self.lv.iter().sum::<f32>() < 0.06 {
                self.stop();
                return false;
            }
            return true;
        }
        engine.wave(&mut self.wbuf);
        self.analyse();
        let hz = engine.sample_rate() / N as f32;
        let b = |f: f32| ((f / hz).round() as usize).max(1);
        let bands = [(b(40.0), b(180.0)), (b(300.0), b(1800.0)), (b(2500.0), b(9000.0))];
        for k in 0..3 {
            let (lo, hi) = (bands[k].0, bands[k].1.min(HALF));
            let mut sum = 0.0f32;
            for i in lo..hi {
                sum += self.bytes[i];
            }
            let v = sum / (hi.saturating_sub(lo)).max(1) as f32;
            if self.avg[k] < 0.0 {
                self.avg[k] = v;
            }
            let ka = 1.0 - (-dt / 3000.0).exp(); // slow memory (about 3 s) of the band's usual level and how much it varies
            self.avg[k] += (v - self.avg[k]) * ka;
            self.sp[k] = (self.sp[k] + ((v - self.avg[k]).abs() - self.sp[k]) * ka).max(5.0);
            let z = (v - self.avg[k]) / (2.0 * self.sp[k]);
            let want = (0.4 + z * EQ_SWING * 1.2).clamp(0.0, 1.0) * (v / 30.0).min(1.0);
            let rate = if want > self.lv[k] { 0.6 } else { 0.25 }; // fast attack, quick release
            self.lv[k] += (want - self.lv[k]) * rate;
        }
        true
    }

    /// Low CPU mode: no equaliser, no ease-down frames. Same state as after a finished fade.
    pub fn halt(&mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.live = false;
        self.last = None;
        self.lv = [0.0; 3];
        self.avg = [-1.0; 3];
    }

    /// Analyser.getByteFrequencyData: Blackman window, FFT, |X|/N, smoothing .55, dB -> 0..255 (-100..-30 dB).
    fn analyse(&mut self) {
        for i in 0..N {
            self.re[i] = self.wbuf[i] as f64 * self.win[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        for i in 0..HALF {
            let m = (self.re[i] * self.re[i] + self.im[i] * self.im[i]).sqrt() / N as f64;
            self.mag[i] = 0.55 * self.mag[i] + 0.45 * m;
            let db = 20.0 * self.mag[i].max(1e-12).log10();
            self.bytes[i] = (255.0 * (db + 100.0) / 70.0).clamp(0.0, 255.0).floor() as f32;
        }
    }
}

/// In-place radix-2 FFT.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut s = 0;
        while s < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (s + k, s + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            s += len;
        }
        len <<= 1;
    }
}
