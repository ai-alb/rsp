//! Wheel over the library tab row switches tab (music_player.html 2950-2972): cyclic, one notch = one tab,
//! faster scrolling shortens the pause between steps and skips up to 3 tabs per step.

#[derive(Default)]
pub struct TabWheel {
    acc: f32,
    lock: f64, // ms
    dir: f32,
    hist: Vec<(f64, f32)>, // (ms, |px|) of the last 220 ms
}

impl TabWheel {
    /// One wheel event of `raw` HTML pixels (100 = one notch, positive = scrolled down) at `now` ms.
    /// Returns how many tabs to move (signed), or 0.
    pub fn step(&mut self, raw: f32, now: f64) -> isize {
        if raw == 0.0 {
            return 0;
        }
        let dir = raw.signum();
        if dir != self.dir {
            self.hist.clear();
            self.acc = 0.0;
            self.dir = dir;
        }
        self.hist.push((now, raw.abs()));
        self.hist.retain(|&(t, _)| now - t <= 220.0);
        let speed = self.hist.iter().map(|x| x.1).sum::<f32>() / 100.0 / 0.22; // notches per second
        let mult = 1.0 + ((speed - 4.0).max(0.0) / 4.0).powf(1.3).min(4.0);
        self.acc += raw.abs();
        if now < self.lock || self.acc < 30.0 {
            return 0;
        }
        self.acc = 0.0;
        self.lock = now + 140.0 / mult as f64;
        let steps = (mult.round() as isize).clamp(1, 3);
        if dir > 0.0 {
            steps
        } else {
            -steps
        }
    }
}
