//! `WAL_VSYNC=1` (the GUI's Common options, off by default), native Windows only: the game's
//! frames shown on the screen's refreshes, without tearing (issue #47). `force`: under Wine too
//! (tests).
//!
//! The frame limits (`WAL_D3D9_MAX_FPS`, `WAL_DXGI_MAX_FPS`, `WAL_GL_MAX_FPS`) space the frames
//! without lining them up with the refreshes, and both clocks at the same rate drift against
//! each other and drop frames. So one of them paces the game:
//!
//! * a screen at the limit's rate (60 Hz): the screen, the limit off;
//! * another one (120, 144, 165 Hz): the limit kept, each frame shown on the next refresh. (A
//!   frame every 2 refreshes at 120 Hz instead: uneven on Windows, Direct3D 11's presents 0 to 32
//!   ms apart; 40 frames per second in gamescope.)
//!
//! The frames still counted: coming faster than the limit (vsync turned off in the graphics
//! driver), the limit paces them again, or the games would run too fast (issue #21).
//!
//! Not with the split screen, whose compositor presents the pictures itself.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::log;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = match std::env::var("WAL_VSYNC").as_deref().map(str::trim) {
            Ok("1") => !crate::registry::under_wine(),
            Ok("force") => true,
            _ => false,
        } && !crate::split_capture::active();
        if on {
            log!("vsync: on");
        }
        on
    })
}

/// The present or swap interval: every refresh.
pub const INTERVAL: u32 = 1;

/// Whether the screen paces the frame about to be presented on `key` (a swap chain, a device, a
/// DC) in `window` (0: the primary monitor), in place of the game's limit of one per `period`.
/// Called once per frame. Vsync off: false.
pub fn paces(key: usize, window: usize, period: Duration) -> bool {
    if !on() {
        return false;
    }
    let hz = refresh(window);
    let same = same_rate(hz, period);
    static LAST: Mutex<Option<u32>> = Mutex::new(None);
    if LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(hz) != Some(hz) {
        log!("vsync: {hz} Hz screen, frame limit {}", if same { "off" } else { "kept" });
    }
    if !same {
        return false;
    }
    static IGNORED: AtomicBool = AtomicBool::new(false);
    static RATE: Mutex<Rate> = Mutex::new(Rate::NEW);
    if !IGNORED.load(Ordering::Relaxed) && RATE.lock().unwrap_or_else(|e| e.into_inner()).too_fast(key, Instant::now(), period) {
        IGNORED.store(true, Ordering::Relaxed);
        log!("vsync: the frames do not wait for the screen (off in the graphics driver?): the frame limit paces the game");
    }
    !IGNORED.load(Ordering::Relaxed)
}

/// The screen shows one frame per `period` (59 Hz: Windows' name for 59.94).
fn same_rate(hz: u32, period: Duration) -> bool {
    (f64::from(hz) * period.as_secs_f64() - 1.0).abs() <= 0.02
}

/// The frames of one swap chain counted over [`Rate::FRAMES`].
struct Rate {
    key: usize,
    since: Option<Instant>,
    frames: u32,
    /// Counts in a row over the limit.
    fast: u32,
}

impl Rate {
    const FRAMES: u32 = 120;
    const NEW: Rate = Rate { key: 0, since: None, frames: 0, fast: 0 };

    /// Three counts in a row more than 5% faster than one frame per `period` (a window's first
    /// frames do not wait on Windows, and a driver queues a few ahead).
    fn too_fast(&mut self, key: usize, now: Instant, period: Duration) -> bool {
        let Some(since) = self.since else {
            (self.key, self.since, self.frames) = (key, Some(now), 0);
            return false;
        };
        let elapsed = now.saturating_duration_since(since);
        if key != self.key {
            // the counted one gone (a game's first window)
            if elapsed > period * Self::FRAMES * 4 {
                *self = Rate { key, since: Some(now), frames: 0, fast: 0 };
            }
            return false;
        }
        self.frames += 1;
        if self.frames < Self::FRAMES {
            return false;
        }
        (self.since, self.frames) = (Some(now), 0);
        let fast = elapsed.as_secs_f64() * 1.05 < period.as_secs_f64() * f64::from(Self::FRAMES);
        self.fast = if fast { self.fast + 1 } else { 0 };
        self.fast >= 3
    }
}

/// The refresh rate of the window's monitor, read again every 5 s (a game changing the mode).
fn refresh(window: usize) -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
    };
    static KNOWN: Mutex<Option<(usize, Instant, u32)>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((w, at, hz)) = *known
        && w == window
        && at.elapsed() < Duration::from_secs(5)
    {
        return hz;
    }
    let hz = unsafe {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let monitor = MonitorFromWindow(window as *mut c_void, MONITOR_DEFAULTTOPRIMARY);
        let named = GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>()) != 0;
        let name = if named { info.szDevice.as_ptr() } else { std::ptr::null() };
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) != 0 { mode.dmDisplayFrequency } else { 0 }
    };
    *known = Some((window, Instant::now(), hz));
    hz
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIXTY: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn refresh_rates() {
        for hz in [59, 60, 61] {
            assert!(same_rate(hz, SIXTY), "{hz} Hz");
        }
        for hz in [0, 1, 30, 50, 75, 119, 120, 144, 165, 240] {
            assert!(!same_rate(hz, SIXTY), "{hz} Hz");
        }
    }

    #[test]
    fn frames_not_waiting() {
        let run = |step: Duration, counts: u32| {
            let mut rate = Rate::NEW;
            let start = Instant::now();
            (0..=Rate::FRAMES * counts).any(|i| rate.too_fast(1, start + step * i, SIXTY))
        };
        assert!(!run(SIXTY, 5));
        assert!(!run(SIXTY * 2, 5));
        // a window's first frames, then a driver without vsync
        assert!(!run(SIXTY / 2, 2));
        assert!(run(SIXTY / 2, 3));
        assert!(run(SIXTY * 9 / 10, 3));
    }
}
