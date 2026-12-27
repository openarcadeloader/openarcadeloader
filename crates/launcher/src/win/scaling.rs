//! `WAL_DISPLAY_SCALING=100`: the primary monitor's Windows display scaling at 100% while the
//! game runs, as a cabinet's (Densha de GO!! drew its screens 1.5 times too large at 150%),
//! the user's put back after. The scaling is Settings' own, read and set by the display
//! configuration calls it uses (device info types -3 and -4, not documented): a step relative to
//! the monitor's recommended one, the lowest step 100%.

use std::path::PathBuf;

use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::LUID;

#[repr(C)]
struct GetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    current: i32,
    max: i32,
}

#[repr(C)]
struct SetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    step: i32,
}

/// The primary monitor's source (its desktop place is 0, 0).
fn primary() -> Option<(LUID, u32)> {
    let (mut paths, mut modes) = (0, 0);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
            return None;
        }
        let mut path: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); paths as usize];
        let mut mode: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return None;
        }
        path.iter().take(paths as usize).find_map(|p| {
            let source = &p.sourceInfo;
            let mode = mode.get(source.Anonymous.modeInfoIdx as usize)?;
            let at = mode.Anonymous.sourceMode.position;
            (at.x == 0 && at.y == 0).then_some((source.adapterId, source.id))
        })
    }
}

fn header<T>(kind: i32, (adapter, id): (LUID, u32)) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id }
}

/// The monitor's step now, and the one of 100%.
fn steps(source: (LUID, u32)) -> Option<(i32, i32)> {
    let mut get = GetScale { header: header::<GetScale>(-3, source), min: 0, current: 0, max: 0 };
    (unsafe { DisplayConfigGetDeviceInfo(&mut get.header) } == 0).then_some((get.current, get.min))
}

fn set(source: (LUID, u32), step: i32) -> bool {
    let set = SetScale { header: header::<SetScale>(-4, source), step };
    unsafe { DisplayConfigSetDeviceInfo(&set.header) == 0 }
}

/// The user's step, kept on disk while changed: a launcher killed mid-game is made good by the
/// next run's end.
fn saved() -> PathBuf {
    std::env::temp_dir().join("wal-display-scaling")
}

/// 100% until dropped.
pub struct Scaling {
    source: (LUID, u32),
    before: i32,
}

impl Scaling {
    /// `None`: nothing to change (already 100%), or Windows refused.
    pub fn full() -> Option<Scaling> {
        let source = primary()?;
        let Some((current, lowest)) = steps(source) else {
            eprintln!("launcher: display scaling not read (WAL_DISPLAY_SCALING)");
            return None;
        };
        let left = std::fs::read_to_string(saved()).ok().and_then(|v| v.trim().parse::<i32>().ok());
        let before = left.unwrap_or(current);
        if before == lowest {
            return None;
        }
        let _ = std::fs::write(saved(), before.to_string());
        if current != lowest && !set(source, lowest) {
            eprintln!("launcher: display scaling not set to 100% (WAL_DISPLAY_SCALING)");
            let _ = std::fs::remove_file(saved());
            return None;
        }
        eprintln!("launcher: display scaling 100% during the game");
        // the desktop's new size seen by the game from its start
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Some(Scaling { source, before })
    }
}

impl Drop for Scaling {
    fn drop(&mut self) {
        if set(self.source, self.before) {
            let _ = std::fs::remove_file(saved());
            eprintln!("launcher: display scaling put back");
        } else {
            eprintln!("launcher: display scaling not put back: set it in Windows Settings > Display");
        }
    }
}
