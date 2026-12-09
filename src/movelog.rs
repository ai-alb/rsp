// Temporary diagnostic (v1.7t, user 2026-12-09): frame times while the window is moved, to find why a move looks choppy at 144 Hz.
// While the window position changes, one line per frame is kept in memory; when the move stops they are appended to `move.log` in the data folder.
// Remove after the cause is found.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// Window move without frames (user 2026-12-09, 144 Hz choppy move). While the system moves the window the Windows move loop
// waits for every frame we draw; with a slow DWM present path the window then steps. So no frame is asked for during a move:
// raw mouse motion (patched `egui-winit`, `SYSTEM_MOVE`) and our own repaint calls (`rp`) stay quiet until the move ends.
// Redraws asked by the system itself (`RedrawRequested` inside the move loop) are skipped by the patched `eframe` (`egui_winit::move_skip`):
// the system keeps showing the last picture and moves it; drawing runs again 200 ms after the last position change.
static MV_T: AtomicU64 = AtomicU64::new(0); // ms: last StartDrag or last seen change of the window position

fn clock_ms() -> u64 {
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Hands the window to the system move and keeps frames away until it ends.
fn start_drag(ctx: &egui::Context) {
    egui_winit::begin_move();
    MV_T.store(clock_ms(), Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    ctx.request_repaint_after(Duration::from_millis(500)); // runs after the move loop: the flag is checked then
}

/// Pointer position on the screen in points (None when it cannot be read).
fn cursor_points(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: `p` is a valid POINT for the call
        if unsafe { GetCursorPos(&mut p) } == 0 {
            return None;
        }
        let k = ctx.pixels_per_point();
        Some(egui::pos2(p.x as f32 / k, p.y as f32 / k))
    }
    #[cfg(not(windows))]
    {
        let _ = ctx;
        None
    }
}

/// Muted repaint wakes come back this long after the window stopped moving.
const MOVE_WAKE: Duration = Duration::from_millis(130);

/// `ctx.request_repaint()` that stays quiet while the system moves the window (asks again 130 ms later).
pub(crate) fn rp(ctx: &egui::Context) {
    if egui_winit::move_active() {
        ctx.request_repaint_after(MOVE_WAKE);
    } else {
        ctx.request_repaint();
    }
}

/// `ctx.request_repaint_after(d)` that stays quiet while the system moves the window (the 16 ms timers of playback
/// kept 60 frames a second going inside the move loop: move.log 2026-12-09).
pub(crate) fn rp_after(ctx: &egui::Context, d: Duration) {
    if egui_winit::move_active() {
        ctx.request_repaint_after(d.max(MOVE_WAKE));
    } else {
        ctx.request_repaint_after(d);
    }
}

static UI_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Measures how long `ui` takes (stored when it ends).
struct UiTime(Instant);

impl Drop for UiTime {
    fn drop(&mut self) {
        UI_US.store(self.0.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}

impl App {
    fn move_log(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = self.mv_last.map_or(0.0, |t| now.duration_since(t).as_secs_f64() * 1000.0);
        self.mv_last = Some(now);
        let pos = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
        let moving = pos.is_some() && self.mv_pos.is_some() && pos != self.mv_pos;
        self.mv_pos = pos;
        if egui_winit::SYSTEM_MOVE.load(Relaxed) {
            if moving {
                MV_T.store(clock_ms(), Relaxed);
            }
            // no position change for 1.2 s: the move is over (or the press was a click), frames and raw motion run again
            // (400 ms was too short: a pause inside one drag ended the muting for the rest of that drag)
            if clock_ms().saturating_sub(MV_T.load(Relaxed)) > 1200 {
                egui_winit::SYSTEM_MOVE.store(false, Relaxed);
            } else {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
        if moving {
            if self.mv_buf.len() < 3000 {
                let ui_ms = UI_US.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0;
                self.mv_buf.push(format!("dt {dt:.1} ms, previous ui {ui_ms:.1} ms, playing {}, muted {}, skipped {}", self.engine.as_ref().is_some_and(|e| e.is_playing()), egui_winit::SYSTEM_MOVE.load(Relaxed), egui_winit::take_skips()));
            }
            ctx.request_repaint_after(Duration::from_millis(250)); // a frame after the move ends writes the file
        } else if !self.mv_buf.is_empty() {
            use std::io::Write;
            let mut text = format!("--- move, {} frames\n", self.mv_buf.len());
            for l in self.mv_buf.drain(..) {
                text.push_str(&l);
                text.push('\n');
            }
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(db::data_dir().join("move.log")) {
                let _ = f.write_all(text.as_bytes());
            }
        }
    }
}
