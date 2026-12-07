//! Thread priorities (Windows only; elsewhere a no-op). The audio decoder runs above normal,
//! cover / warm-up threads below normal, so a busy library can never starve the sound.
#[derive(Clone, Copy)]
pub enum Prio {
    High,
    Low,
}

#[cfg(windows)]
pub fn set(p: Prio) {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL};
    let v = match p {
        Prio::High => THREAD_PRIORITY_ABOVE_NORMAL,
        Prio::Low => THREAD_PRIORITY_BELOW_NORMAL,
    };
    unsafe {
        SetThreadPriority(GetCurrentThread(), v);
    }
}

#[cfg(not(windows))]
pub fn set(_p: Prio) {}
