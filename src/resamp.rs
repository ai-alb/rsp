//! Sample-rate conversion for the decoder (stereo f32), built on the `rubato` crate (asynchronous sinc resampler).
//!
//! * Quality: high-quality sinc: 256-point BlackmanHarris2 windowed sinc, 256x oversampling, cubic interpolation.
//! * Same rate: files that already have the output rate are passed through untouched (no resampler is even created).
//! * The first and last sample of a song are held for as long as the filter reaches, so a seek or the end of a song does not click.
//!   The filter's start-up delay is removed: the output starts with the first sample and has exactly in x ratio frames.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Indexing, Resampler as _, SincInterpolationParameters, SincInterpolationType, WindowFunction};

type Frame = [f32; 2];

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Length of the sinc filter; rubato delays the signal by half of it, measured in input frames.
const SINC_LEN: usize = 256;

/// Input frames per rubato call (rubato wants fixed-size chunks; the decoder's packets are of any size).
const CHUNK: usize = 1024;

pub struct Resampler {
    rs: Option<Async<f32>>, // None = pass-through
    src: u32,               // input rate
    ratio: f64,             // output rate / input rate
    inp: Vec<Frame>,        // input waiting for a full chunk
    scratch: Vec<Frame>,    // rubato's output
    pre: usize,             // frames held before the first / after the last sample
    skip0: usize,           // output frames to drop at the start of a song (the filter's start-up + the held frames)
    skip: usize,            // ... still to drop
    n_in: u64,              // song frames received
    emitted: u64,           // song frames given out
    started: bool,
    last: Frame,
}

impl Resampler {
    pub fn new(src: u32, dst: u32) -> Self {
        let mut r = Resampler { rs: None, src, ratio: 1.0, inp: Vec::new(), scratch: Vec::new(), pre: 0, skip0: 0, skip: 0, n_in: 0, emitted: 0, started: false, last: [0.0; 2] };
        if src == dst || src == 0 || dst == 0 {
            return r;
        }
        r.ratio = dst as f64 / src as f64;
        let params = SincInterpolationParameters::new(SINC_LEN, WindowFunction::BlackmanHarris2).oversampling_factor(256).interpolation(SincInterpolationType::Cubic);
        match Async::<f32>::new_sinc(r.ratio, 1.0, &params, CHUNK, 2, FixedAsync::Input) {
            Ok(a) => {
                // The signal comes out delayed by SINC_LEN / 2 input frames. Hold the first sample for `pre` more frames and drop
                // (SINC_LEN / 2 + pre) x ratio output frames at the start; `pre` is chosen so that this is a whole number
                // (ratio = p / q, so SINC_LEN / 2 + pre must be a multiple of q) and the output is aligned to the input exactly.
                let g = gcd(src as u64, dst as u64);
                let (p, q) = ((dst as u64 / g) as usize, (src as u64 / g) as usize);
                let half = SINC_LEN / 2;
                r.pre = if q <= 8192 { (2 * half + 2).div_ceil(q) * q - half } else { half + 130 };
                // measured against rubato 5.1: its first useful output frame comes one frame earlier than SINC_LEN / 2 input frames
                // (tests below keep this honest if rubato is ever updated)
                r.skip0 = if q <= 8192 { (half + r.pre) / q * p - 1 } else { ((half + r.pre) as f64 * r.ratio).round() as usize - 1 };
                r.skip = r.skip0;
                r.scratch = vec![[0.0; 2]; a.output_frames_max()];
                r.rs = Some(a);
            }
            // R304: cannot happen. rubato 5.1 `new_sinc` only fails for a ratio that is not finite or <= 0, a relative ratio < 1 or a
            // chunk size of 0 (`validate_ratios`); `src` and `dst` are > 0 above, the other two are constants. Pass-through would play
            // at the output rate (wrong speed), so a new failure reason after a rubato update must be handled, not ignored.
            Err(e) => eprintln!("resampler: {e}"),
        }
        r
    }

    /// Input rate this resampler was made for.
    pub fn src(&self) -> u32 {
        self.src
    }

    /// True when the file already has the output rate (nothing is processed). Used by the tests only.
    #[cfg(test)]
    pub fn is_pass(&self) -> bool {
        self.rs.is_none()
    }

    pub fn process(&mut self, input: &[Frame], out: &mut Vec<Frame>) {
        if self.rs.is_none() {
            out.extend_from_slice(input);
            return;
        }
        let Some(&first) = input.first() else { return };
        if !self.started {
            self.started = true;
            self.inp.extend(std::iter::repeat(first).take(self.pre)); // history before the first sample = the first sample
        }
        self.inp.extend_from_slice(input);
        self.n_in += input.len() as u64;
        self.last = *input.last().unwrap();
        self.run(out, false);
    }

    /// End of the song: gives the last samples that are still inside the filter.
    pub fn finish(&mut self, out: &mut Vec<Frame>) {
        if self.rs.is_none() || !self.started {
            return;
        }
        let before = out.len();
        self.inp.extend(std::iter::repeat(self.last).take(self.pre));
        self.run(out, true);
        // exactly in x ratio frames
        let want = (self.n_in as f64 * self.ratio).round() as u64;
        if self.emitted > want {
            let cut = ((self.emitted - want) as usize).min(out.len() - before);
            out.truncate(out.len() - cut);
        }
        self.started = false;
        self.inp.clear();
        self.n_in = 0;
        self.emitted = 0;
        self.skip = self.skip0;
        if let Some(a) = self.rs.as_mut() {
            a.reset();
        }
    }

    /// Feeds full chunks to rubato; with `last` also the final partial chunk (the missing part counts as silence).
    fn run(&mut self, out: &mut Vec<Frame>, last: bool) {
        let Some(rs) = self.rs.as_mut() else { return };
        loop {
            let need = rs.input_frames_next();
            let have = self.inp.len();
            let partial = if have >= need {
                None
            } else if last && have > 0 {
                self.inp.resize(need, [0.0; 2]);
                Some(have)
            } else {
                break;
            };
            let cap = self.scratch.len();
            let Ok(inb) = InterleavedSlice::new(self.inp.as_flattened(), 2, need) else { break };
            let Ok(mut outb) = InterleavedSlice::new_mut(self.scratch.as_flattened_mut(), 2, cap) else { break };
            let idx = Indexing { partial_len: partial, ..Default::default() };
            let Ok((nin, nout)) = rs.process_into_buffer(&inb, &mut outb, Some(&idx)) else { break };
            let used = if partial.is_some() { self.inp.len() } else { nin };
            self.inp.drain(..used);
            let from = self.skip.min(nout);
            self.skip -= from;
            out.extend_from_slice(&self.scratch[from..nout]);
            self.emitted += (nout - from) as u64;
            if partial.is_some() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(fs: f64, f: f64, n: usize) -> Vec<Frame> {
        (0..n).map(|i| { let v = (2.0 * std::f64::consts::PI * f * i as f64 / fs + 0.7).sin() as f32 * 0.5; [v, -v] }).collect()
    }

    fn run(src: u32, dst: u32, x: &[Frame], chunk: usize) -> Vec<Frame> {
        let mut r = Resampler::new(src, dst);
        let mut o = Vec::new();
        for c in x.chunks(chunk) {
            r.process(c, &mut o);
        }
        r.finish(&mut o);
        o
    }

    #[test]
    fn same_rate_is_untouched() {
        let x = tone(44100.0, 440.0, 10_000);
        assert!(Resampler::new(44100, 44100).is_pass());
        assert!(run(44100, 44100, &x, 513) == x);
    }

    #[test]
    fn aligned_exact_length_and_clean() {
        for &(s, d) in &[(44100u32, 48000u32), (48000, 44100), (96000, 44100), (44100, 96000), (88200, 48000), (44100, 88200)] {
            let n = s as usize * 2;
            let x = tone(s as f64, 1000.0, n);
            let o = run(s, d, &x, 1000);
            assert_eq!(o.len(), (n as f64 * d as f64 / s as f64).round() as usize, "{s}->{d} length");
            // compared with the ideal sine at the output rate, from the very first frame to the very last
            // (the last output frames lie after the last input sample; nothing can be known about the wave there, so they are left out)
            let tail = (d as f64 / s as f64).ceil() as usize + 1;
            let mut worst = 0.0f64;
            for (i, f) in o.iter().enumerate().take(o.len() - tail) {
                let ideal = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / d as f64 + 0.7).sin() * 0.5;
                worst = worst.max((f[0] as f64 - ideal).abs());
            }
            assert!(worst < 0.01, "{s}->{d}: worst error {worst}"); // 0.01 = -34 dB re 0.5, includes the very first / last frames
            // away from the edges the error must be tiny (a misaligned start-up delay shows up here)
            let mid = o.len() / 4..o.len() * 3 / 4;
            let w2 = mid.map(|i| { let ideal = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / d as f64 + 0.7).sin() * 0.5; (o[i][0] as f64 - ideal).abs() }).fold(0.0, f64::max);
            assert!(w2 < 0.002, "{s}->{d}: mid error {w2}");
        }
    }

    #[test]
    fn chunking_does_not_matter() {
        let x = tone(44100.0, 3000.0, 100_000);
        assert!(run(44100, 48000, &x, 100_000) == run(44100, 48000, &x, 97));
    }

    #[test]
    fn songs_back_to_back_and_tiny_inputs() {
        let mut r = Resampler::new(44100, 48000);
        for k in 0..3 {
            let x = tone(44100.0, 440.0, 5000 + k * 777);
            let mut o = Vec::new();
            r.process(&x, &mut o);
            r.finish(&mut o);
            assert_eq!(o.len(), (x.len() as f64 * 48000.0 / 44100.0).round() as usize);
        }
        let mut r = Resampler::new(48000, 44100);
        let mut o = Vec::new();
        r.finish(&mut o);
        r.process(&[], &mut o);
        r.finish(&mut o);
        assert!(o.is_empty());
    }
}
