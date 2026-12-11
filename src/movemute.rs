use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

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

/// A minimized window is not seen: the playback timers (viz, seek wave, eq) ask for a frame this often instead of at every frame
/// (eframe only sleeps 10 ms per frame there, so the whole UI was laid out about 100 times a second for nothing).
const MIN_WAKE: Duration = Duration::from_millis(100);

/// Frame interval of the playback timers on a visible window (seek wave, viz, playing-row equaliser): about 30 fps (user 2026-12-11, R139).
/// Input events repaint at once. Frames that egui or the app ask for themselves (animations, glides, timers) are capped at
/// 33 ms too, by the patched `eframe` (`ANIM_FRAME`).
const PLAY_FRAME: Duration = Duration::from_millis(33);

/// Low CPU mode (user 2026-12-11, setting `lowcpu`): the playback timers tick this often instead of every `PLAY_FRAME`: about 2 fps,
/// enough for the time text and the seek handle. Viz, wavy seek bar and playing-row equaliser are off then.
const LOW_FRAME: Duration = Duration::from_millis(500);

/// Mirror of `App::low_cpu` for the free repaint helpers.
static LOW_CPU: AtomicBool = AtomicBool::new(false);

/// Interval of the playback timers: `PLAY_FRAME`, or `LOW_FRAME` in low CPU mode.
fn play_frame() -> Duration {
    if LOW_CPU.load(Relaxed) { LOW_FRAME } else { PLAY_FRAME }
}

impl App {
    /// Menu switch: low CPU mode on / off. Takes effect at the next frame (the click itself makes one).
    fn low_cpu_toggle(&mut self) {
        self.low_cpu = !self.low_cpu;
        LOW_CPU.store(self.low_cpu, Relaxed);
        self.put("lowcpu", if self.low_cpu { "1" } else { "0" });
        self.say(if self.low_cpu { "Low CPU mode on: visualiser hidden, straight seek bar, time updates twice a second" } else { "Low CPU mode off" });
    }
}

fn minimized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().minimized) == Some(true)
}

/// `ctx.request_repaint()` that stays quiet while the system moves the window (asks again 130 ms later) or the window is minimized (100 ms).
pub(crate) fn rp(ctx: &egui::Context) {
    if egui_winit::move_active() {
        ctx.request_repaint_after(MOVE_WAKE);
    } else if minimized(ctx) {
        ctx.request_repaint_after(MIN_WAKE);
    } else {
        ctx.request_repaint();
    }
}

/// `ctx.request_repaint_after(d)` that stays quiet while the system moves the window (the 16 ms timers of playback
/// kept 60 frames a second going inside the move loop).
pub(crate) fn rp_after(ctx: &egui::Context, d: Duration) {
    if egui_winit::move_active() {
        ctx.request_repaint_after(d.max(MOVE_WAKE));
    } else if minimized(ctx) {
        ctx.request_repaint_after(d.max(MIN_WAKE));
    } else {
        ctx.request_repaint_after(d);
    }
}

impl App {
    /// Once per frame: keeps the move mute alive while the window position changes, ends it 1.2 s after the last change.
    fn move_tick(&mut self, ctx: &egui::Context) {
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
    }
}
