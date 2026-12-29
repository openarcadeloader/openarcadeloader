//! Time Crisis 5 (2015, Unreal Engine 3, 64-bit): `RSLauncher.exe` (cabinet launcher) starts
//! `TC5\Binaries\Win64\TimeCrisisGame-Win64-Shipping.exe`. Both import
//! `hasp_windows_x64_105293.dll`. One player per PC (a cabinet side).
//!
//! Game:
//! - dongle: the dongle type (`[0x1861958]`) selects the HASP (0x40 bytes at 0xd00, byte 0x3f the
//!   complement of 0x3e, then the serial against the template 0x16f4360 `2737212499**`) or the
//!   USB key (the enumeration at 0x20b0, id 0x0c10, template 0x16f4350 `27371*2400**` or the
//!   script's 0x16f4330; TC5200-1-NA: all three 0x1000 higher, [`Build::templates`]).
//!   [`cabinet_serial`] answers both, the same serial.
//! - I/O board: the USIO on USB (`usio.rs`): switches, coins, outputs.
//! - gun board: a serial device the game looks for on COM1, COM2, COM15..COM3 (38400 bauds),
//!   one command byte, then a fixed-size answer whose last byte is the complement of the sum
//!   of the others (table 0x16f2f80): `08` 10 bytes (x, y, two more 16-bit values big endian,
//!   flags: 0x20 trigger, 0x80 out of screen, 0x10 unknown), `1C` 10 bytes (10-bit x / y), `14`, `18`,
//!   `0C`, `04` 1 byte; `10` asks a 31-byte version string starting with `R`.
//! - launcher: Banapass reader on COM4, NEC projector on COM1, the status window as Lost Land
//!   Adventure's, the loopback card when the PC has no network card; the game it starts gets a
//!   borderless window the size of the screen.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use wal_payload_common::log;
use wal_payload_common::mapping::ButtonMap;
use wal_protocol::{Axis, StickState};

use crate::{GAME_BASE, module, patches, usio};

/// This library's name in this game's dump.
const HASP: &str = "hasp_windows_x64_105293.dll";
const LAUNCHER: &str = "RSLauncher.exe";
const GAME: &str = "TimeCrisisGame-Win64-Shipping.exe";

/// The cabinet serial for the HASP check (template `2737212499**`).
pub(crate) const HASP_SERIAL: &[u8; 12] = b"273721249900";
/// The serial the game's own dongle answers, for the network's cabinet (it must be the dongle's):
/// the built-in template `27371*2400**` (`*` as 0) in TC5200-1-NA, the HASP one `2737212499**` in
/// the earlier build. The launcher has no game code to look at: the game exe's PE time stamp.
fn dongle_serial() -> &'static str {
    const NA_STAMP: u32 = 0x55bb6093;
    let stamp = std::fs::read("TC5/Binaries/Win64/TimeCrisisGame-Win64-Shipping.exe").ok().and_then(|d| {
        let pe = u32::from_le_bytes(d.get(0x3C..0x40)?.try_into().ok()?) as usize;
        Some(u32::from_le_bytes(d.get(pe + 8..pe + 12)?.try_into().ok()?))
    });
    if stamp == Some(NA_STAMP) { "273710240000" } else { "273721249900" }
}

pub(crate) fn is_tc5() -> bool {
    module(HASP) != 0
}

/// The cabinet serial, for the HASP and the USB key alike (the launcher compares the two: 05-56
/// otherwise): [`HASP_SERIAL`] when it fits the script's template (else the built-in one), else
/// that template with its `*` filled.
pub(crate) fn cabinet_serial() -> [u8; 12] {
    let base = crate::game_base();
    if base == 0 {
        return *HASP_SERIAL;
    }
    let templates = build(base).unwrap_or(&BUILD_A).templates;
    let script = unsafe { *((base + templates) as *const u8) } != b'*';
    let template = if script { templates } else { templates + 0x20 };
    let matches = (0..12).all(|i| {
        let t = unsafe { *((base + template + i) as *const u8) };
        t == b'*' || t == HASP_SERIAL[i]
    });
    if matches {
        *HASP_SERIAL
    } else {
        patches::serial(template)
    }
}

unsafe extern "C" fn usb_key_enum(_a: i32, _b: i32, _c: u16, _d: u16, out: *mut u8) -> i32 {
    let serial = cabinet_serial();
    unsafe { patches::usb_key(out, 0x0c10, &serial) };
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| log!("tc5: usb key serial {}", String::from_utf8_lossy(&serial)));
    1
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Native {
    Test,
    Service,
    Coin,
    Enter,
    Up,
    Down,
    Trigger,
    Weapon,
    LeftPedal,
    RightPedal,
    Offscreen,
}

const NATIVES: &[(&str, Native)] = &[
    ("test", Native::Test),
    ("service", Native::Service),
    ("coin", Native::Coin),
    ("enter", Native::Enter),
    ("up", Native::Up),
    ("down", Native::Down),
    ("trigger", Native::Trigger),
    ("weapon", Native::Weapon),
    ("left_pedal", Native::LeftPedal),
    ("right_pedal", Native::RightPedal),
    ("offscreen", Native::Offscreen),
];

/// Virtual stick -> cabinet; profiles override it with `native_map`. The cabinet has no start
/// button: a pedal starts the game. The keyboard's C / V (b7 / b8) are the pedals.
const DEFAULT_MAP: &[(&str, &str)] = &[
    ("test", "test"),
    ("service", "service"),
    ("coin", "coin"),
    ("start", "left_pedal"),
    ("b1", "trigger"),
    ("b2", "weapon"),
    ("b3", "left_pedal"),
    ("b4", "right_pedal"),
    ("b5", "enter"),
    ("b6", "offscreen"),
    ("b7", "left_pedal"),
    ("b8", "right_pedal"),
    ("up", "up"),
    ("down", "down"),
];

/// USIO switch bits (names from the operator menu's switch test; the trigger and the sensor
/// are the gun board's).
const SW_TEST: u32 = 0x80;
const SW_ENTER: u32 = 0x200;
const SW_RIGHT_PEDAL: u32 = 0x400;
const SW_LEFT_PEDAL: u32 = 0x800;
const SW_DOWN: u32 = 0x1000;
const SW_UP: u32 = 0x2000;
const SW_SERVICE: u32 = 0x4000;
const SW_GUN_BUTTON: u32 = 0x80_0000;
/// Push10: on, the cabinet's right side (2P) board. The script (`TCArcadeIO.UpdateUSIO`)
/// takes `bIsRightAssy` from it, and `Is1PAssy` / `IsLeftAssy` from that: the solo player is
/// 2P (Marc Godart) on the right side.
const SW_RIGHT_ASSY: u32 = 0x1_0000;

struct State {
    map: ButtonMap<Native>,
    coins: u16,
    coin_held: bool,
    test_on: bool,
    test_held: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The test switch outlives the game process: a game that ends with it on (a crash entering the
/// operator menu) is started again by the launcher in the operator menu, as on the cabinet
/// where the switch stays on. Kept in a file, cleared when the launcher starts.
fn test_switch_file() -> std::path::PathBuf {
    std::env::temp_dir().join("wal-tc5-test-switch")
}

fn with_state<T>(f: impl FnOnce(&mut State, &StickState) -> T) -> T {
    let mut guard = STATE.lock().unwrap();
    let state = guard.get_or_insert_with(|| State {
        map: ButtonMap::new(NATIVES, DEFAULT_MAP),
        coins: 0,
        coin_held: false,
        test_on: test_switch_file().exists(),
        test_held: false,
    });
    let stick: StickState = wal_payload_common::input(0);
    f(state, &stick)
}

fn usio_poll() -> usio::Inputs {
    with_state(|s, stick| {
        let mut sw = 0u32;
        let (mut coin, mut test) = (false, false);
        s.map.for_each_pressed(stick, |n| match n {
            Native::Test => test = true,
            Native::Coin => coin = true,
            Native::Service => sw |= SW_SERVICE,
            Native::Enter => sw |= SW_ENTER,
            Native::Up => sw |= SW_UP,
            Native::Down => sw |= SW_DOWN,
            Native::Weapon => sw |= SW_GUN_BUTTON,
            Native::LeftPedal => sw |= SW_LEFT_PEDAL,
            Native::RightPedal => sw |= SW_RIGHT_PEDAL,
            Native::Trigger | Native::Offscreen => {}
        });
        // the cabinet's test switch latches
        if test && !s.test_held {
            s.test_on = !s.test_on;
            log!("tc5: test switch {}", if s.test_on { "on" } else { "off" });
            let _ = if s.test_on {
                std::fs::write(test_switch_file(), b"1")
            } else {
                std::fs::remove_file(test_switch_file())
            };
        }
        s.test_held = test;
        if s.test_on {
            sw |= SW_TEST;
        }
        if side() == 2 {
            sw |= SW_RIGHT_ASSY;
        }
        if s.coin_held && !coin {
            s.coins = s.coins.wrapping_add(1) & 0x3FFF;
        }
        s.coin_held = coin;
        usio::Inputs {
            switches: sw,
            coins: [s.coins, 0],
            analog: [0; 8],
        }
    })
}

fn checksum(data: &[u8]) -> u8 {
    !data.iter().fold(0u8, |s, b| s.wrapping_add(*b))
}

/// Gun board coordinates (0..1, y up) the game puts at screen position `(x, y)` (0..1 from
/// the top left corner), with the operator menu's default calibration: measured in its gun
/// test, a linear fit (residuals under 2% of the screen).
fn camera(x: f32, y: f32) -> (f32, f32) {
    (
        ((x + 0.080) / 1.148).clamp(0.0, 1.0),
        ((1.163 - y) / 1.268).clamp(0.0, 1.0),
    )
}

/// The gun board's answer to one command byte.
fn gun_reply(cmd: u8) -> Vec<u8> {
    let mut out = match cmd {
        0x08 | 0x1C => {
            let (x, y, trigger, offscreen) = with_state(|s, stick| {
                let (mut trigger, mut offscreen) = (false, false);
                s.map.for_each_pressed(stick, |n| match n {
                    Native::Trigger => trigger = true,
                    Native::Offscreen => offscreen = true,
                    _ => {}
                });
                let unit = |a: Axis| (stick.axis(a) as f32 + 32768.0) / 65535.0;
                (unit(Axis::LeftX), unit(Axis::LeftY), trigger, offscreen)
            });
            let (x, y) = camera(x, y);
            let (x, y) = ((x * 1023.0).round() as u16, (y * 1023.0).round() as u16);
            let mut flags = 0u8;
            if trigger {
                flags |= 0x20;
            }
            if offscreen {
                flags |= 0x80;
            }
            if cmd == 0x08 {
                let mut d = Vec::with_capacity(11);
                for v in [x, y, x, y] {
                    d.extend_from_slice(&v.to_be_bytes());
                }
                d.extend_from_slice(&[flags, 0]);
                d
            } else {
                let mut d = vec![
                    (x >> 2) as u8,
                    (x << 6) as u8,
                    (y >> 2) as u8,
                    (y << 6) as u8,
                ];
                d.extend_from_slice(&[0; 5]);
                d.push(flags);
                d
            }
        }
        0x10 => {
            let mut v = b"RTC5 GUN BOARD Ver.1.00".to_vec();
            v.resize(31, b' ');
            return v;
        }
        0x14 | 0x18 | 0x0C | 0x04 => vec![0],
        c => {
            log!("tc5: gun board command {c:02x}");
            return Vec::new();
        }
    };
    out.push(checksum(&out));
    out
}

fn gun_board(data: &[u8]) -> Vec<u8> {
    data.iter().flat_map(|&c| gun_reply(c)).collect()
}

static CO_CREATE_INSTANCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The launcher's AMCUS auth daemon (`IAuth`), in-process (`amcus.rs`).
unsafe extern "system" fn co_create_instance(
    clsid: *const u8,
    outer: *mut c_void,
    context: u32,
    iid: *const u8,
    out: *mut *mut c_void,
) -> i32 {
    if !clsid.is_null() && unsafe { std::slice::from_raw_parts(clsid, 16) } == crate::amcus::CLSID {
        if !out.is_null() {
            let object = crate::amcus::daemon(&crate::amcus::OBJECT);
            unsafe { *out = (object as *const crate::amcus::Object).cast_mut().cast() };
        }
        log!("tc5: in-process AMCUS auth (IAuth)");
        return 0;
    }
    type F =
        unsafe extern "system" fn(*const u8, *mut c_void, u32, *const u8, *mut *mut c_void) -> i32;
    let real: F = unsafe { std::mem::transmute(CO_CREATE_INSTANCE.load(Ordering::Relaxed)) };
    unsafe { real(clsid, outer, context, iid, out) }
}

/// UE3 keeps the window's last size as `ResX` / `ResY` in the user's
/// `My Games\UnrealEngine3\TimeCrisisGame\Config\TimeCrisisSystemSettings.ini` and starts at it
/// (`-NOINI` does not apply): a window once minimized (160x31) made a 160x120 game. Set to the
/// screen size at each start, before the engine reads it.
fn reset_saved_resolution() {
    let Ok(profile) = std::env::var("USERPROFILE") else {
        return;
    };
    let path = std::path::Path::new(&profile).join(
        "Documents\\My Games\\UnrealEngine3\\TimeCrisisGame\\Config\\TimeCrisisSystemSettings.ini",
    );
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    let (w, h) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    let fixed: String = text
        .lines()
        .map(|l| {
            if l.starts_with("ResX=") {
                format!("ResX={w}")
            } else if l.starts_with("ResY=") {
                format!("ResY={h}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    if fixed.trim_end() != text.trim_end() {
        match std::fs::write(&path, fixed + "\r\n") {
            Ok(()) => log!("tc5: saved resolution set to {w}x{h}"),
            Err(e) => log!("tc5: {}: {e}", path.display()),
        }
    }
}

/// The game's window is a borderless popup (`WAL_WINDOW_POPUP`), but the engine sizes it for a
/// captioned frame (AdjustWindowRect) then fits that frame to the screen: a 1863x1048 game under
/// the top left corner of a 1920x1080 screen (the command line's `FULLSCREEN` is ignored, the
/// cabinet build stays windowed). No frame: the client area is the screen.
fn frameless(base: usize) {
    for (name, f) in [
        ("AdjustWindowRect", adjust_window_rect as *const () as usize),
        (
            "AdjustWindowRectEx",
            adjust_window_rect_ex as *const () as usize,
        ),
    ] {
        if unsafe { wal_payload_common::iat::hook_module(base, "user32.dll", name, f) }.is_none() {
            log!("tc5: {name} not hooked");
        }
    }
}

static SYSTEM_PARAMETERS_INFO_W: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static GET_MONITOR_INFO_W: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The windowed engine fits its window in the desktop's work area: with the taskbar a
/// 2453x1380 game on a 2560x1440 screen (seen with the earlier build; both import the same
/// calls). The work area is the whole screen.
fn whole_work_area(base: usize) {
    for (name, f, slot) in [
        ("SystemParametersInfoW", system_parameters_info_w as *const () as usize, &SYSTEM_PARAMETERS_INFO_W),
        ("GetMonitorInfoW", get_monitor_info_w as *const () as usize, &GET_MONITOR_INFO_W),
    ] {
        match unsafe { wal_payload_common::iat::hook_module(base, "user32.dll", name, f) } {
            Some(o) => slot.store(o, Ordering::Relaxed),
            None => log!("tc5: {name} not hooked"),
        }
    }
}

unsafe extern "system" fn system_parameters_info_w(action: u32, param: u32, out: *mut c_void, ini: u32) -> i32 {
    const SPI_GETWORKAREA: u32 = 0x30;
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    if action == SPI_GETWORKAREA && !out.is_null() {
        let rect = out as *mut i32;
        unsafe {
            *rect = 0;
            *rect.add(1) = 0;
            *rect.add(2) = GetSystemMetrics(0);
            *rect.add(3) = GetSystemMetrics(1);
        }
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| log!("tc5: work area answered as the whole screen"));
        return 1;
    }
    type F = unsafe extern "system" fn(u32, u32, *mut c_void, u32) -> i32;
    let real: F = unsafe { std::mem::transmute(SYSTEM_PARAMETERS_INFO_W.load(Ordering::Relaxed)) };
    unsafe { real(action, param, out, ini) }
}

/// `MONITORINFO`: cbSize, rcMonitor (+4), rcWork (+20): the work area is the monitor.
unsafe extern "system" fn get_monitor_info_w(monitor: *mut c_void, info: *mut u8) -> i32 {
    type F = unsafe extern "system" fn(*mut c_void, *mut u8) -> i32;
    let real: F = unsafe { std::mem::transmute(GET_MONITOR_INFO_W.load(Ordering::Relaxed)) };
    let r = unsafe { real(monitor, info) };
    if r != 0 && !info.is_null() {
        unsafe { std::ptr::copy(info.add(4), info.add(20), 16) };
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| log!("tc5: monitor work area answered as the whole monitor"));
    }
    r
}

unsafe extern "system" fn adjust_window_rect(rect: *mut c_void, _style: u32, _menu: i32) -> i32 {
    i32::from(!rect.is_null())
}

unsafe extern "system" fn adjust_window_rect_ex(
    rect: *mut c_void,
    _style: u32,
    _menu: i32,
    _ex_style: u32,
) -> i32 {
    i32::from(!rect.is_null())
}

/// Addresses (RVAs) of the Bink movie player code the patches below hook, per game build. The
/// builds are told apart by their bytes: the first whose copy calls match is used.
struct Build {
    /// The serial templates (the script's, then the built-in one 0x20 after, the HASP one 0x30).
    templates: usize,
    /// The padding before the frame copy function (7 `int3`), then its three unchecked calls.
    pad: usize,
    copy_calls: [usize; 3],
    /// The movie target's render to texture and end of drawing.
    render: usize,
    end: usize,
    /// The movie's clears through the RHI (`call [rax+0x570]`), the call of its whole frame
    /// and that frame function.
    clears: [usize; 2],
    frame_call: usize,
    frame: usize,
    /// `GDynamicRHI`.
    rhi: usize,
    /// Guards in the unused end of `.text`: render, clear, end, frame.
    guards: [usize; 4],
}

/// The first build (the earlier dump).
const BUILD_A: Build = Build {
    templates: 0x16f4330,
    pad: 0x345be5,
    copy_calls: [0x345d87, 0x345dc5, 0x345e03],
    render: 0x348df0,
    end: 0x33bc00,
    clears: [0x192542, 0x198817],
    frame_call: 0x19df5a,
    frame: 0x19c100,
    rhi: 0x1841260,
    guards: [0x1075f90, 0x1075fd0, 0x1075fe0, 0x1075fb0],
};

/// TC5200-1-NA (PE time stamp 0x55bb6093, exe of 2015-08-03): the same code moved.
const BUILD_B: Build = Build {
    templates: 0x16f5330,
    pad: 0x344f75,
    copy_calls: [0x345117, 0x345155, 0x345193],
    render: 0x3480e0,
    end: 0x33aec0,
    clears: [0x192712, 0x198c37],
    frame_call: 0x19e21a,
    frame: 0x19c350,
    rhi: 0x1842260,
    // after the end of `.text` (0x107610c), in the zeroed rest of its last page
    guards: [0x1076120, 0x1076160, 0x1076170, 0x1076140],
};

fn rel32(from_next: usize, to: usize) -> [u8; 4] {
    (to as i64 - from_next as i64).to_le_bytes()[..4]
        .try_into()
        .unwrap()
}

/// The game's build, found once from the unpatched code (the movie patches rewrite the call
/// this looks at, so a later look would find no build).
fn build(base: usize) -> Option<&'static Build> {
    static BUILD: std::sync::OnceLock<Option<&'static Build>> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        [&BUILD_A, &BUILD_B].into_iter().find(|b| {
            let call = b.copy_calls[0];
            let old = [&[0xE8][..], &rel32(call + 5, b.pad + 0xB)].concat();
            unsafe { std::slice::from_raw_parts((base + call) as *const u8, 5) == old.as_slice() }
        })
    })
}

/// The Bink movie player's frame copy locks its plane textures (`[movie+0x180]`,
/// `0x188`, `0x190`) without checking them (only the alpha plane at 0x198 is): entering the
/// operator menu frees them while the movie thread still copies, a null texture read at
/// +0x9e22c4, the game ended and started again by the launcher, in a loop with the test switch
/// on. A null check in the padding before the copy function, its three unchecked
/// calls sent through it.
fn bink_null_texture(base: usize, b: &Build) {
    // cmp qword [rcx], 0; jne copy; ret
    if !patches::patch(
        "bink null texture check",
        base,
        b.pad,
        &[0xCC; 7],
        &[0x48, 0x83, 0x39, 0x00, 0x75, 0x05, 0xC3],
    ) {
        return;
    }
    for call in b.copy_calls {
        let old = [&[0xE8][..], &rel32(call + 5, b.pad + 0xB)].concat();
        let new = [&[0xE8][..], &rel32(call + 5, b.pad)].concat();
        patches::patch("bink plane copy", base, call, &old, &new);
    }
}

/// Entering the operator menu releases the Direct3D device (`[GDynamicRHI+0x34]`) and makes a
/// new one, while the movie thread renders its frame with it (its render to texture, its clears,
/// its end of drawing): null device reads at +0x9d9261, +0x9d7fa6, the game ended and started
/// again by the launcher. Guards in the unused end of `.text`'s last page: that render skipped
/// without a device, and once a first device exists the movie's whole frame skipped without one
/// (before it, at boot, the movie must go on: skipping it stalled the boot).
fn bink_no_device(base: usize, b: &'static Build) {
    let [render_g, clear_g, end_g, frame_g] = b.guards;
    // mov rax, [GDynamicRHI]; test rax, rax; je done; cmp qword [rax+0x34], 0; je done;
    // push rdi; sub rsp, 0x30 (the function's first instructions); jmp function+6; done: ret
    let entry_guard = |g: usize, function: usize| -> Vec<u8> {
        let mut v = vec![0x48, 0x8B, 0x05];
        v.extend_from_slice(&rel32(g + 7, b.rhi));
        v.extend_from_slice(&[
            0x48, 0x85, 0xC0, 0x74, 0x12, 0x48, 0x83, 0x78, 0x34, 0x00, 0x74, 0x0B, 0x40, 0x57,
            0x48, 0x83, 0xEC, 0x30, 0xE9,
        ]);
        v.extend_from_slice(&rel32(g + 30, function + 6));
        v.push(0xC3);
        v
    };
    let entry =
        |g: usize, function: usize| [&[0xE9][..], &rel32(function + 5, g), &[0x90]].concat();
    const ENTRY: [u8; 6] = [0x40, 0x57, 0x48, 0x83, 0xEC, 0x30];
    if patches::patch(
        "bink render guard",
        base,
        render_g,
        &[0; 31],
        &entry_guard(render_g, b.render),
    ) {
        patches::patch(
            "bink render entry",
            base,
            b.render,
            &ENTRY,
            &entry(render_g, b.render),
        );
    }
    // the movie's clears through the RHI: rcx the RHI, rax its vtable.
    // cmp qword [rcx+0x34], 0; je done; jmp [rax+0x570]; done: ret
    const CLEAR_GUARD: [u8; 14] = [
        0x48, 0x83, 0x79, 0x34, 0x00, 0x74, 0x06, 0xFF, 0xA0, 0x70, 0x05, 0x00, 0x00, 0xC3,
    ];
    if patches::patch("bink clear guard", base, clear_g, &[0; 14], &CLEAR_GUARD) {
        for site in b.clears {
            patches::patch(
                "bink clear call",
                base,
                site,
                &[0xFF, 0x90, 0x70, 0x05, 0x00, 0x00],
                &[&[0xE8][..], &rel32(site + 5, clear_g), &[0x90]].concat(),
            );
        }
    }
    // the movie target's end of drawing (after the render in its vtable), same as its render
    if patches::patch(
        "bink end guard",
        base,
        end_g,
        &[0; 31],
        &entry_guard(end_g, b.end),
    ) {
        patches::patch("bink end entry", base, b.end, &ENTRY, &entry(end_g, b.end));
    }
    // mov rax, [GDynamicRHI]; test rax, rax; je done; cmp qword [rax+0x34], 0; je done;
    // jmp frame; done: ret
    let mut frame_guard = vec![0x48, 0x8B, 0x05];
    frame_guard.extend_from_slice(&rel32(frame_g + 7, b.rhi));
    frame_guard.extend_from_slice(&[
        0x48, 0x85, 0xC0, 0x74, 0x0C, 0x48, 0x83, 0x78, 0x34, 0x00, 0x74, 0x05, 0xE9,
    ]);
    frame_guard.extend_from_slice(&rel32(frame_g + 24, b.frame));
    frame_guard.push(0xC3);
    if !patches::patch("bink frame guard", base, frame_g, &[0; 25], &frame_guard) {
        return;
    }
    std::thread::spawn(move || {
        let device = || {
            let rhi = unsafe { *((base + b.rhi) as *const usize) };
            rhi != 0 && unsafe { std::ptr::read_unaligned((rhi + 0x34) as *const usize) } != 0
        };
        while !device() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let old = [&[0xE8][..], &rel32(b.frame_call + 5, b.frame)].concat();
        let new = [&[0xE8][..], &rel32(b.frame_call + 5, frame_g)].concat();
        patches::patch("bink frame call", base, b.frame_call, &old, &new);
    });
}

static GET_DRIVE_TYPE_A: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The launcher keeps its settings, credits and bookkeeping on the cabinet drives F: and G:
/// only when they are removable or fixed disks (0x54450): a dump on a network share (the
/// Batocera roms folder over NFS) made them remote drives, nothing was saved (the operator
/// menu's changes lost). They are fixed disks.
unsafe extern "system" fn get_drive_type_a(root: *const u8) -> u32 {
    const DRIVE_FIXED: u32 = 3;
    if !root.is_null() {
        let letter = unsafe { *root }.to_ascii_uppercase();
        if matches!(letter, b'F' | b'G') && unsafe { *root.add(1) } == b':' {
            return DRIVE_FIXED;
        }
    }
    type F = unsafe extern "system" fn(*const u8) -> u32;
    let real: F = unsafe { std::mem::transmute(GET_DRIVE_TYPE_A.load(Ordering::Relaxed)) };
    unsafe { real(root) }
}

static GET_ADAPTERS_INFO: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The launcher lists the PC's network cards at start (Poco's `NetworkInterface`,
/// `GetAdaptersInfo`) and handles only success and "buffer too small": with no card at all
/// (`ERROR_NO_DATA`, a PC or a sandbox without a network) it throws `NetException` "cannot get
/// network adapter list" (0x1400a14c0) and exits. Then it gets the loopback card alone
/// (64-bit `IP_ADAPTER_INFO`, 704 bytes); with a card, Windows' own answer.
unsafe extern "system" fn get_adapters_info(out: *mut u8, size: *mut u32) -> u32 {
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const ERROR_NO_DATA: u32 = 232;
    const INFO_SIZE: usize = 704;
    type F = unsafe extern "system" fn(*mut u8, *mut u32) -> u32;
    let real: F = unsafe { std::mem::transmute(GET_ADAPTERS_INFO.load(Ordering::Relaxed)) };
    let rc = unsafe { real(out, size) };
    if rc != ERROR_NO_DATA || size.is_null() {
        return rc;
    }
    let have = unsafe { *size } as usize;
    unsafe { *size = INFO_SIZE as u32 };
    if out.is_null() || have < INFO_SIZE {
        return ERROR_BUFFER_OVERFLOW;
    }
    let put = |offset: usize, text: &[u8]| unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out.add(offset), text.len())
    };
    unsafe { std::ptr::write_bytes(out, 0, INFO_SIZE) };
    put(12, b"Loopback"); // AdapterName
    put(272, b"Loopback"); // Description
    put(416, &1u32.to_le_bytes()); // Index
    put(420, &24u32.to_le_bytes()); // Type: MIB_IF_TYPE_LOOPBACK
    put(448, b"127.0.0.1"); // IpAddressList
    put(464, b"255.0.0.0");
    put(496, b"0.0.0.0"); // GatewayList
    put(512, b"0.0.0.0");
    put(544, b"0.0.0.0"); // DhcpServer
    put(560, b"0.0.0.0");
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| log!("tc5: no network card, the launcher gets the loopback card"));
    0
}

static FOPEN_S: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The operator menu's FREE PLAY is only shown by an offline build: the launcher reads its
/// build from `Data/romVersion.txt` (`TC5<n>-<region>-<RS|NA>-...`), the dump's is the online
/// one. Offline is region 5, region 2 with `NA`, or region 1 with an `X` at offset 12 (the
/// dump's JPN "offline" variant has it at 17: still online). Offline (no Banapass network), the
/// launcher opens the dump's international offline variant instead
/// (`Data/romVersions/romVersion_INT_Offline.txt`, `TC5100-2-NA-...`).
unsafe extern "C" fn fopen_s(file: *mut *mut c_void, name: *const u8, mode: *const u8) -> i32 {
    type F = unsafe extern "C" fn(*mut *mut c_void, *const u8, *const u8) -> i32;
    let real: F = unsafe { std::mem::transmute(FOPEN_S.load(Ordering::Relaxed)) };
    let path = if name.is_null() {
        String::new()
    } else {
        unsafe { std::ffi::CStr::from_ptr(name.cast()) }
            .to_string_lossy()
            .into_owned()
    };
    const OFFLINE: &str = "Data/romVersions/romVersion_INT_Offline.txt";
    if path
        .replace('\\', "/")
        .eq_ignore_ascii_case("Data/romVersion.txt")
        && std::path::Path::new(OFFLINE).exists()
    {
        log!("tc5: {path} -> {OFFLINE}");
        return unsafe {
            real(
                file,
                c"Data/romVersions/romVersion_INT_Offline.txt"
                    .as_ptr()
                    .cast(),
                mode,
            )
        };
    }
    unsafe { real(file, name, mode) }
}

/// Where the card and the server's players are kept: the game's folder in the saves folder
/// (`WAL_SAVES_DIR`, made by the launcher), not the dump. `WAL_NAMCOES3_CARD_SLOT` (letters, digits,
/// `-`, `_`; default `default`) names a card and its players: another name is a new card and
/// account, the earlier ones stay. Without the saves folder, the cabinet's drive F:. The
/// `default` slot first takes over what the dump's drive F: held (`F:\banapass.txt`,
/// `F:\tc5srv`). Returns the server's data folder and the card file.
fn card_place() -> (String, String) {
    let slot: String = std::env::var("WAL_NAMCOES3_CARD_SLOT")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let slot = if slot.is_empty() { "default".to_string() } else { slot };
    let Some(saves) = std::env::var("WAL_SAVES_DIR").ok().filter(|d| !d.trim().is_empty()) else {
        return ("F:\\tc5srv".into(), "F:\\banapass.txt".into());
    };
    let saves = std::path::PathBuf::from(saves);
    let data = saves.join("tc5srv").join(&slot);
    let card = saves.join(format!("banapass-{slot}.txt"));
    if slot == "default" {
        // the dump's drive F: by its real path (the game's file functions are redirected, a
        // folder listing or a copy is not)
        let dump_f = std::env::var("WAL_DRIVES").ok().and_then(|d| {
            d.split('|').find_map(|e| e.strip_prefix("F=").or_else(|| e.strip_prefix("f=")).map(std::path::PathBuf::from))
        });
        if let Some(dump_f) = dump_f {
            let (old_users, old_card) = (dump_f.join("tc5srv").join("users"), dump_f.join("banapass.txt"));
            let users = data.join("users");
            let empty = std::fs::read_dir(&users).map_or(true, |mut d| d.next().is_none());
            if empty && old_users.is_dir() {
                let _ = std::fs::create_dir_all(&users);
                let mut n = 0;
                for file in std::fs::read_dir(&old_users).into_iter().flatten().flatten() {
                    n += std::fs::copy(file.path(), users.join(file.file_name())).is_ok() as u32;
                }
                log!("tc5: {n} player file(s) taken over from {} into {}", old_users.display(), users.display());
            }
            if !card.exists() && old_card.is_file() {
                let _ = std::fs::create_dir_all(&saves);
                match std::fs::copy(&old_card, &card) {
                    Ok(_) => log!("tc5: card taken over from {} into {}", old_card.display(), card.display()),
                    Err(e) => log!("tc5: card not taken over from {}: {e}", old_card.display()),
                }
            }
        }
    }
    (data.display().to_string(), card.display().to_string())
}

/// `WAL_NAMCOES3_BANAPASS=1`: the network the Banapass cards need. The launcher's AMCUS auth
/// daemon (`IAuth`) in-process, the game server (`spp.rs`, players in the saves folder, [`card_place`]) at its
/// ALL.Net uri, the player's card on the reader with the `card` button. The launcher is online
/// and reads the card, but the game does not load its player yet (the touch shows an empty
/// message). Off: offline, network errors 05-20 / 05-34 on the test menu.
fn network(base: usize) {
    let (data_dir, card_file) = card_place();
    let card = crate::bpreader::player_card_in(&card_file);
    crate::bpreader::card_button(card);
    crate::amcus::set_identity(crate::amcus::Identity {
        game_id: "SBVE",
        game_cd: "TC51",
        game_ver: (1, 0),
        serial: dongle_serial(),
        scheme: "",
        path: "",
        net_id: "",
    });
    match unsafe {
        wal_payload_common::iat::hook_module(
            base,
            "ole32.dll",
            "CoCreateInstance",
            co_create_instance as *const () as usize,
        )
    } {
        Some(o) => CO_CREATE_INSTANCE.store(o, Ordering::Relaxed),
        None => log!("tc5: CoCreateInstance not hooked"),
    }
    let verbose = std::env::var("WAL_NAMCOES3_SERVER_LOG").is_ok_and(|v| v == "1");
    wal_namcoes3srv::spp::start(
        &crate::amcus::game_server(),
        &data_dir,
        &card.access_code,
        |line| log!("{line}"),
        verbose,
    );
}

static CREATE_PROCESS_W: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// `WAL_NAMCOES3_LANGUAGE` (texts) and `WAL_NAMCOES3_VOICE` (voices): what the launcher starts
/// the game with (`-Language=` / `-voicelanguage=`; its operator setting picks one of its own
/// lines: TC5200-1-NA only `-NOINI`, INT; the earlier build `-Language=JPN
/// -voicelanguage=English(US)`, and it has no JPN texts: INT). Texts in the earlier build: INT,
/// ESN, ITA, KOR, POR, RUS, THA, IND; in TC5200-1-NA: INT, JPN. Voices: English(US), Japanese.
/// `default` (or unset) keeps the launcher's.
fn language_args() -> Option<String> {
    let get = |key| std::env::var(key).ok().map(|v| v.trim().to_ascii_lowercase());
    let text = match get("WAL_NAMCOES3_LANGUAGE").as_deref() {
        Some("english") => Some("INT"),
        Some("japanese") => Some("JPN"),
        Some("spanish") => Some("ESN"),
        Some("italian") => Some("ITA"),
        Some("korean") => Some("KOR"),
        Some("portuguese") => Some("POR"),
        Some("russian") => Some("RUS"),
        Some("thai") => Some("THA"),
        Some("indonesian") => Some("IND"),
        _ => None,
    };
    let voice = match get("WAL_NAMCOES3_VOICE").as_deref() {
        Some("english") => Some("English(US)"),
        Some("japanese") => Some("Japanese"),
        _ => None,
    };
    let mut args = Vec::new();
    if let Some(t) = text {
        args.push(format!("-Language={t}"));
    }
    if let Some(v) = voice {
        args.push(format!("-voicelanguage={v}"));
    }
    (!args.is_empty()).then(|| args.join(" "))
}

unsafe extern "system" fn create_process_w(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: usize, pi: usize) -> i32 {
    type F = unsafe extern "system" fn(*const u16, *mut u16, usize, usize, i32, u32, usize, *const u16, usize, usize) -> i32;
    let real: F = unsafe { std::mem::transmute(CREATE_PROCESS_W.load(Ordering::Relaxed)) };
    if !cmd.is_null() {
        let len = (0..).take_while(|&i| unsafe { *cmd.add(i) } != 0).count();
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(cmd, len) });
        if text.to_ascii_lowercase().contains("timecrisisgame") {
            // the screen's size: the engine's settings file is shared by the dumps, and a
            // dump whose settings version differs writes its defaults again (1920x1080) after
            // `reset_saved_resolution`; the command line's ResX= / ResY= come after the file
            unsafe extern "system" {
                fn GetSystemMetrics(index: i32) -> i32;
            }
            let (w, h) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
            let args = match language_args() {
                Some(l) => format!("{l} ResX={w} ResY={h}"),
                None => format!("ResX={w} ResY={h}"),
            };
            let (new_text, new_voice) = (args.contains("-Language="), args.contains("-voicelanguage="));
            let kept: Vec<&str> = text
                .split(' ')
                .filter(|t| {
                    let t = t.to_ascii_lowercase();
                    !(new_text && t.starts_with("-language=")) && !(new_voice && t.starts_with("-voicelanguage="))
                })
                .collect();
            let line = format!("{} {args}", kept.join(" ").trim_end());
            log!("tc5: game started with {args}");
            let mut wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
            return unsafe { real(app, wide.as_mut_ptr(), pa, ta, inherit, flags, env, dir, si, pi) };
        }
    }
    unsafe { real(app, cmd, pa, ta, inherit, flags, env, dir, si, pi) }
}

/// The cabinet side this PC is (`WAL_NAMCOES3_PLAYSIDE`, 1 or 2): the right side's USIO board
/// has its Push10 switch on ([`SW_RIGHT_ASSY`]), and the solo player is then 2P.
fn side() -> u8 {
    std::env::var("WAL_NAMCOES3_PLAYSIDE").ok().and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(1)
}

pub(crate) fn attach(exe: &str, base: usize) {
    if exe.eq_ignore_ascii_case(LAUNCHER) {
        let _ = std::fs::remove_file(test_switch_file());
        crate::lla::status_window(base);
        match unsafe {
            wal_payload_common::iat::hook_module(
                base,
                "kernel32.dll",
                "GetDriveTypeA",
                get_drive_type_a as *const () as usize,
            )
        } {
            Some(o) => GET_DRIVE_TYPE_A.store(o, Ordering::Relaxed),
            None => log!("tc5: GetDriveTypeA not hooked"),
        }
        match unsafe {
            wal_payload_common::iat::hook_module(
                base,
                "kernel32.dll",
                "CreateProcessW",
                create_process_w as *const () as usize,
            )
        } {
            Some(o) => CREATE_PROCESS_W.store(o, Ordering::Relaxed),
            None => log!("tc5: CreateProcessW not hooked"),
        }
        match unsafe {
            wal_payload_common::iat::hook_module(
                base,
                "iphlpapi.dll",
                "GetAdaptersInfo",
                get_adapters_info as *const () as usize,
            )
        } {
            Some(o) => GET_ADAPTERS_INFO.store(o, Ordering::Relaxed),
            None => log!("tc5: GetAdaptersInfo not hooked"),
        }
        // the operator menu is this process' window (the game hides its own and hands it its
        // switches): the PC keyboard reached it too, two moves per arrow press. Its message loops
        // (mfc100u.dll's and its own) get no keyboard or mouse messages.
        wal_payload_common::input_filter::init(module("mfc100u.dll"), |_| false);
        wal_payload_common::input_filter::messages(base);
        free_play();
        rankings_to_saves();
        crate::bpreader::init("COM4", &[base]);
        crate::projector::init("COM1", &[base]);
        if std::env::var("WAL_NAMCOES3_BANAPASS").is_ok_and(|v| v == "1") {
            network(base);
        } else {
            match unsafe {
                wal_payload_common::iat::hook_module(
                    base,
                    "msvcr100.dll",
                    "fopen_s",
                    fopen_s as *const () as usize,
                )
            } {
                Some(o) => FOPEN_S.store(o, Ordering::Relaxed),
                None => log!("tc5: fopen_s not hooked, online build"),
            }
        }
        // the game (started by this process, its environment) in a borderless window the
        // size of the screen; this process' own windows keep their sizes
        unsafe {
            std::env::set_var("WAL_WINDOW_POPUP", "1");
            std::env::set_var("WAL_WINDOW_SIZE", "screen");
        }
    } else if exe.eq_ignore_ascii_case(GAME) {
        GAME_BASE.store(base, Ordering::Relaxed);
        reset_saved_resolution();
        rankings_to_saves();
        frameless(base);
        whole_work_area(base);
        if side() == 2 {
            log!("tc5: player side 2 (USIO Push10 on)");
        }
        match build(base) {
            Some(b) => {
                bink_null_texture(base, b);
                bink_no_device(base, b);
            }
            None => log!("tc5: unknown game build, movie patches not applied"),
        }
        // the cabinet has no crosshair: the common one (`WAL_CROSSHAIR`, the Options tab)
        wal_payload_common::crosshair::init();
        patches::hook_usb_key(base, usb_key_enum);
        usio::init(base, usio_poll);
        wal_payload_common::serial::install_in("COM1", gun_board, &[base]);
        log!("tc5: gun board on COM1");
        // the game's keyboard and mouse (the PC build's controls): from the launcher only
        crate::game_pads_hidden(base);
        // `WAL_NAMCOES3_DEBUG_KEYS=1`: the real keyboard and mouse reach the game, for its
        // developer keys (DefaultInput.ini: Shift+H `ToggleCrosshair`, Ctrl+Space the debug
        // menu, ...); its mouse binding also fires
        if std::env::var("WAL_NAMCOES3_DEBUG_KEYS").is_ok_and(|v| v.trim() == "1") {
            log!("tc5: keyboard and mouse passed to the game (debug keys)");
        } else {
            wal_payload_common::input_filter::init(base, |_| false);
        }
    } else {
        log!("tc5: loaded in {exe}, nothing to do");
    }
}

/// Free play (the common option, `WAL_FREEPLAY`, `WAL_NAMCOES3_FREEPLAY`; unset: the operator's
/// setting kept) in the launcher's test mode save on F: and its mirror G: (`TC5TestModeData.bin`).
/// The operator menu's FREE PLAY is `varFreePlay` (its choice list `varFreePlayIndex`: 0 on, 1
/// off). The file is `svd1`, a version, the data's size, 0, the SHA-1 of these 16 bytes and the
/// data, then the data: records of a name, a 0, a type byte and 23 bytes (a number is big-endian
/// in the first 8). A file the launcher has not made yet is left alone.
fn free_play() {
    let Some(on) = wal_payload_common::free_play("WAL_NAMCOES3_FREEPLAY") else { return };
    for drive in ["F", "G"] {
        let path = format!("{drive}:\\TC5TestModeData.bin\\TC5TestModeData.bin");
        let Ok(mut file) = std::fs::read(&path) else { continue };
        if file.len() < 0x24 || !file.starts_with(b"svd1") {
            continue;
        }
        let size = u32::from_le_bytes(file[8..12].try_into().unwrap()) as usize;
        if 0x24 + size > file.len() {
            continue;
        }
        let (mut free, mut index) = (None, None);
        let mut at = 0x24;
        while at < 0x24 + size {
            let Some(len) = file[at..0x24 + size].iter().position(|&b| b == 0) else { break };
            let name = &file[at..at + len];
            let value = at + len + 1 + 8; // after the name, its 0 and the type byte: the number's last byte
            if value >= 0x24 + size {
                break;
            }
            match name {
                b"varFreePlay" => free = Some(value),
                b"varFreePlayIndex" => index = Some(value),
                _ => {}
            }
            at += len + 1 + 24;
        }
        let (Some(free), Some(index)) = (free, index) else { continue };
        let (free_now, index_now) = (file[free], file[index]);
        file[free] = on as u8;
        file[index] = !on as u8;
        if (free_now, index_now) == (file[free], file[index]) {
            continue;
        }
        let mut ctx = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
        ctx.update(&file[..16]);
        ctx.update(&file[0x24..0x24 + size]);
        let sum = ctx.finish();
        file[16..0x24].copy_from_slice(sum.as_ref());
        match std::fs::write(&path, &file) {
            Ok(()) => log!("tc5: free play {} ({path})", if on { "on" } else { "off" }),
            Err(e) => log!("tc5: {path}: {e}"),
        }
    }
}

/// The launcher's ranking is at a hard-coded `C:\TCSaveData\RankingData.bin`: in the game's folder
/// of the saves folder (`WAL_SAVES_DIR`) instead, the game's and the launcher's file functions
/// redirected. The dump's own `TCSaveData\RankingData.bin` (made by the earlier `c_folders`
/// profile entry) is taken over once.
fn rankings_to_saves() {
    let Some(saves) = std::env::var("WAL_SAVES_DIR").ok().filter(|d| !d.trim().is_empty()) else { return };
    let dir = std::path::Path::new(&saves).join("TCSaveData");
    let dest = dir.join("RankingData.bin");
    let _ = std::fs::create_dir_all(&dir);
    if !dest.exists() {
        let dump = std::env::var("WAL_DRIVES").ok().and_then(|d| {
            d.split('|').find_map(|e| e.strip_prefix("F=").or_else(|| e.strip_prefix("f=")).map(std::path::PathBuf::from))
        });
        if let Some(old) = dump.and_then(|f| Some(f.parent()?.join("TCSaveData").join("RankingData.bin"))).filter(|p| p.is_file()) {
            match std::fs::copy(&old, &dest) {
                Ok(_) => log!("tc5: ranking taken over from {}", old.display()),
                Err(e) => log!("tc5: ranking not taken over from {}: {e}", old.display()),
            }
        }
    }
    wal_payload_common::drive::redirect_file("C:\\TCSaveData\\RankingData.bin", &dest.display().to_string());
}
