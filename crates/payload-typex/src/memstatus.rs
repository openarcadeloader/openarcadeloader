//! `WAL_MEMORY_LIMIT_MB=<n>`: the memory sizes the game reads (`GlobalMemoryStatus`,
//! `GlobalMemoryStatusEx`: physical, page file, virtual) at most `n` MB. Half-Life 2 Survivor's
//! engine reads `GlobalMemoryStatus` (32-bit sizes, `0xFFFFFFFF` once a PC has 4 GB or more free)
//! as signed numbers: "Available memory less than 128MB!!! -1", then a crash.

use std::sync::atomic::{AtomicUsize, Ordering};

use wal_payload_common::{late_hooks, log};

static REAL: AtomicUsize = AtomicUsize::new(0);
static REAL_EX: AtomicUsize = AtomicUsize::new(0);

/// The limit in bytes (under 2 GB: the games read the sizes as signed 32-bit numbers).
fn limit() -> u64 {
    let mb = std::env::var("WAL_MEMORY_LIMIT_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
    (mb << 20).min(0x7FFF_FFFF)
}

/// MEMORYSTATUS: length, load, then the sizes (`u32` at +8 .. +28: physical, page file, virtual).
unsafe extern "system" fn global_memory_status(status: *mut u32) {
    type F = unsafe extern "system" fn(*mut u32);
    let real: F = unsafe { std::mem::transmute(REAL.load(Ordering::Relaxed)) };
    unsafe { real(status) };
    if !status.is_null() {
        let max = limit() as u32;
        for i in 2..8 {
            let v = unsafe { &mut *status.add(i) };
            *v = (*v).min(max);
        }
    }
}

/// MEMORYSTATUSEX: length and load (`u32`), then the sizes (`u64` at +8 .. +48).
unsafe extern "system" fn global_memory_status_ex(status: *mut u64) -> i32 {
    type F = unsafe extern "system" fn(*mut u64) -> i32;
    let real: F = unsafe { std::mem::transmute(REAL_EX.load(Ordering::Relaxed)) };
    let ok = unsafe { real(status) };
    if ok != 0 && !status.is_null() {
        let max = limit();
        for i in 1..7 {
            let v = unsafe { &mut *status.add(i) };
            *v = (*v).min(max);
        }
    }
    ok
}

pub(crate) fn init() {
    if limit() == 0 {
        return;
    }
    late_hooks::hook("kernel32.dll", "GlobalMemoryStatus", global_memory_status as *const () as usize, &REAL);
    late_hooks::hook("kernel32.dll", "GlobalMemoryStatusEx", global_memory_status_ex as *const () as usize, &REAL_EX);
    log!("memory: sizes read by the game limited to {} MB", limit() >> 20);
}
