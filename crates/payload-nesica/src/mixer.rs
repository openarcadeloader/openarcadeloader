//! `WAL_MIXER_IGNORE=1`: the game's winmm mixer calls (`mixerOpen`, the speakers line, its volume)
//! answer success whatever the mixer says. On Windows a sound output is a mixer whose lines are
//! its kind's: an HDMI screen or an S/PDIF output has no speakers line and no volume control.
//! Dragon Dance takes the first mixer's lines and stops with "Unable to initialize audio mixer"
//! when any call fails; the volume it would set is the game's own session volume, the general
//! one stays the user's. A failing call is logged (`mixer: <call> failed (<code>), ignored`).

use std::sync::atomic::{AtomicUsize, Ordering};

use wal_payload_common::{iat, log};

static NUM_DEVS: AtomicUsize = AtomicUsize::new(0);
static OPEN: AtomicUsize = AtomicUsize::new(0);
static CLOSE: AtomicUsize = AtomicUsize::new(0);
static CAPS: AtomicUsize = AtomicUsize::new(0);
static LINE_INFO: AtomicUsize = AtomicUsize::new(0);
static LINE_CONTROLS: AtomicUsize = AtomicUsize::new(0);
static GET_DETAILS: AtomicUsize = AtomicUsize::new(0);
static SET_DETAILS: AtomicUsize = AtomicUsize::new(0);

type Call3 = unsafe extern "system" fn(usize, usize, u32) -> u32;

pub(crate) fn init() {
    if !std::env::var("WAL_MIXER_IGNORE").is_ok_and(|v| v.trim() == "1") {
        return;
    }
    for (name, hook, orig) in [
        ("mixerGetNumDevs", num_devs as *const () as usize, &NUM_DEVS),
        ("mixerOpen", open as *const () as usize, &OPEN),
        ("mixerClose", close as *const () as usize, &CLOSE),
        ("mixerGetDevCapsA", caps as *const () as usize, &CAPS),
        ("mixerGetLineInfoA", line_info as *const () as usize, &LINE_INFO),
        ("mixerGetLineControlsA", line_controls as *const () as usize, &LINE_CONTROLS),
        ("mixerGetControlDetailsA", get_details as *const () as usize, &GET_DETAILS),
        ("mixerSetControlDetails", set_details as *const () as usize, &SET_DETAILS),
    ] {
        match unsafe { iat::hook("winmm.dll", name, hook) } {
            Some(o) => orig.store(o, Ordering::Relaxed),
            None => log!("mixer: the game does not import {name}"),
        }
    }
}

fn call3(orig: &AtomicUsize, a: usize, b: usize, c: u32) -> u32 {
    let orig: Call3 = unsafe { std::mem::transmute(orig.load(Ordering::Relaxed)) };
    unsafe { orig(a, b, c) }
}

/// Success, whatever the mixer's answer.
fn ignored(name: &str, r: u32) -> u32 {
    if r != 0 {
        log!("mixer: {name} failed ({r}), ignored");
    }
    0
}

unsafe extern "system" fn num_devs() -> u32 {
    let orig: unsafe extern "system" fn() -> u32 = unsafe { std::mem::transmute(NUM_DEVS.load(Ordering::Relaxed)) };
    unsafe { orig() }.max(1)
}

unsafe extern "system" fn open(mixer: *mut usize, id: u32, callback: usize, instance: usize, flags: u32) -> u32 {
    type Open = unsafe extern "system" fn(*mut usize, u32, usize, usize, u32) -> u32;
    let orig: Open = unsafe { std::mem::transmute(OPEN.load(Ordering::Relaxed)) };
    ignored("mixerOpen", unsafe { orig(mixer, id, callback, instance, flags) })
}

unsafe extern "system" fn close(mixer: usize) -> u32 {
    let orig: unsafe extern "system" fn(usize) -> u32 = unsafe { std::mem::transmute(CLOSE.load(Ordering::Relaxed)) };
    ignored("mixerClose", unsafe { orig(mixer) })
}

unsafe extern "system" fn caps(id: usize, caps: usize, size: u32) -> u32 {
    ignored("mixerGetDevCaps", call3(&CAPS, id, caps, size))
}

unsafe extern "system" fn line_info(mixer: usize, line: usize, flags: u32) -> u32 {
    let r = call3(&LINE_INFO, mixer, line, flags);
    if r != 0 && line != 0 {
        // the game reads the line's fields whatever the answer: zeroed, after its `cbStruct`
        let size = unsafe { *(line as *const u32) } as usize;
        if (4..=4096).contains(&size) {
            unsafe { std::ptr::write_bytes((line + 4) as *mut u8, 0, size - 4) };
        }
    }
    ignored("mixerGetLineInfo", r)
}

unsafe extern "system" fn line_controls(mixer: usize, controls: usize, flags: u32) -> u32 {
    ignored("mixerGetLineControls", call3(&LINE_CONTROLS, mixer, controls, flags))
}

unsafe extern "system" fn get_details(mixer: usize, details: usize, flags: u32) -> u32 {
    let r = call3(&GET_DETAILS, mixer, details, flags);
    // MIXERCONTROLDETAILS (32-bit): cChannels at 8, cbDetails at 16, paDetails at 20; the values
    // the game reads are zeroed, not left as they were
    #[cfg(target_pointer_width = "32")]
    if r != 0 && details != 0 {
        let (channels, each, buf) = unsafe { (*((details + 8) as *const u32), *((details + 16) as *const u32), *((details + 20) as *const usize)) };
        let len = channels as usize * each as usize;
        if buf != 0 && len <= 4096 {
            unsafe { std::ptr::write_bytes(buf as *mut u8, 0, len) };
        }
    }
    ignored("mixerGetControlDetails", r)
}

unsafe extern "system" fn set_details(mixer: usize, details: usize, flags: u32) -> u32 {
    ignored("mixerSetControlDetails", call3(&SET_DETAILS, mixer, details, flags))
}
