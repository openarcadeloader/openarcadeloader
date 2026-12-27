//! Densha de GO!! (Taito / Square Enix, Type X4, 2017, `TG4AC-Win64-Shipping.exe`, 64-bit
//! Unreal Engine 4), `WAL_NESICA_GAME=densha`: the cabinet's I/O board library
//! `dll\ArrowheadUSBIO.dll`, which the game loads with `LoadLibraryW` and reads with
//! `GetProcAddress`: both are hooked and its ten functions are this module's (not exports:
//! Theatrhythm'''s plugins have the same `NESiCAReader*` names).
//!
//! `ArrowheadUSBIOUpdate(buffer)`, as the game reads it:
//! - +0x00 the switches: bits 0-3 the master controller's four photo sensors (a Gray code of
//!   its 15 positions), bit 4 the grip button (under the thumb), bits 5 / 6 the horn's two foot
//!   pedals (light and heavy, active low), bit 10 ENTER, 11 SELECT, 12 TEST, 13 SERVICE, 15 COIN;
//! - +0x12 the speaker volume knob (0-0xFFFF: below 1% the game is mute);
//! - +0x3C the coin counter (14 bits), +0x40 the coins the game takes off it (set back to 0);
//! - the lamps (from +0x1C) are written by the game.
//!
//! `ArrowheadUSBIOGetStatus` 0: the board is running. The NESiCA reader is the card input's
//! card: `NESiCAReaderRead`, then `GetStatus` (1 while reading), `GetResult` (0: read, 3:
//! cancelled) and `GetID` (44 bytes: the card's 16-character id first).
//!
//! The master controller is a lever with 15 positions: emergency brake, brakes B8 to B1,
//! neutral, power P1 to P5. `power` / `brake` move it one position, `neutral` / `emergency`
//! jump there, and the right stick steps it too. The grip button is held by itself with any power. `WAL_DENSHA_LEVER_AXIS` follows an axis
//! instead: `zuiki` (a ZUIKI MasCon, its own notches; should work, untested: we have none), or `ly`, `-ry`... (travel shared evenly).
//!
//! Natives for `WAL_MAP`: `power brake neutral emergency horn horn2 grip select enter test
//! service coin tap`.
//!
//! The touch panel is the mouse's, or a gamepad touchpad's (`input.touch`): the finger moves the
//! pointer over the panel, `tap` (the touchpad pressed) clicks it.
//!
//! Credits, what this was learned from:
//! * the Train Controller Database by marcriera (traincontrollerdb.marcriera.cat/hardware/zkns001):
//!   the ZUIKI MasCon's handle values;

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use wal_payload_common::mapping::ButtonMap;
use wal_payload_common::subwindow_d3d11::Screen;
use wal_payload_common::{iat, input_filter, log, subwindow_d3d11};
use wal_protocol::Axis;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId,
    SM_CXSCREEN, SM_CYSCREEN, SetCursorPos,
};

pub(crate) fn detected() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("WAL_NESICA_GAME").is_ok_and(|v| v.trim().eq_ignore_ascii_case("densha"))
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Native {
    Power,
    Brake,
    Neutral,
    Emergency,
    /// A switch of the board: its bit.
    Switch(u8),
    /// An active low switch (the pedals).
    Pedal(u8),
    Coin,
    /// A click of the touch panel where the pointer is.
    Tap,
}

const NATIVES: &[(&str, Native)] = &[
    ("power", Native::Power),
    ("brake", Native::Brake),
    ("neutral", Native::Neutral),
    ("emergency", Native::Emergency),
    ("horn", Native::Pedal(5)),
    ("horn2", Native::Pedal(6)),
    ("grip", Native::Switch(4)),
    ("enter", Native::Switch(10)),
    ("select", Native::Switch(11)),
    ("test", Native::Switch(12)),
    ("service", Native::Switch(13)),
    ("coin", Native::Coin),
    ("tap", Native::Tap),
];

/// The lever as on the cabinet: pulled (down) for power, pushed (up) to brake.
const DEFAULT_MAP: &[(&str, &str)] = &[
    ("down", "power"),
    ("up", "brake"),
    ("b1", "horn"),
    ("b2", "horn2"),
    ("b3", "neutral"),
    ("b4", "emergency"),
    ("b5", "grip"),
    ("b6", "tap"),
    ("left", "select"),
    ("start", "enter"),
    ("test", "test"),
    ("service", "service"),
    ("coin", "coin"),
];

/// The sensors' bits at each position, from the emergency brake (0) to P5 (14).
const SENSORS: [u32; 15] = [15, 14, 12, 13, 9, 8, 10, 11, 3, 2, 0, 1, 5, 4, 6];
const NEUTRAL: usize = 9;

/// A direction held this long steps again, then every [`REPEAT`].
const HOLD: Duration = Duration::from_millis(350);
const REPEAT: Duration = Duration::from_millis(130);

/// How far the right stick is pushed to step the lever.
const PUSH: i16 = 16000;
/// A trigger pulled beyond its rest.
const TOUCHED: i16 = 4000;
/// The grip button under the thumb, and a power trigger just off its rest.
const GRIP: u32 = 1 << 4;
const GRIPPING: i16 = 1000;

/// The game leaves a station only with the grip button held while the lever is pulled: held for
/// the player with any power, and as soon as the trigger moves (before the lever leaves neutral).
fn holds_grip(position: usize, power: i16) -> bool {
    position > NEUTRAL || power > GRIPPING
}

struct Lever {
    position: usize,
    /// The direction held (power: true) and when it steps next.
    held: Option<(bool, Instant)>,
    /// Set by a trigger or the emergency button, which spring back: neutral once let go.
    sprung: bool,
}

impl Lever {
    /// The triggers as two sprung pedals (power P1 to P5, brake B1 to B8, the brake first) and the
    /// emergency button: held while pressed, neutral once let go; else the lever stays.
    fn spring(&mut self, power: i16, brake: i16, emergency: bool) {
        let notches = |value: i16, most: usize| (value.max(0) as usize * most).div_ceil(32767);
        let held = if emergency {
            Some(0)
        } else if brake > TOUCHED {
            Some(NEUTRAL - notches(brake, 8))
        } else if power > TOUCHED {
            Some(NEUTRAL + notches(power, 5))
        } else {
            None
        };
        match held {
            Some(position) => self.position = position,
            None if self.sprung => self.position = NEUTRAL,
            None => {}
        }
        self.sprung = held.is_some();
    }

    /// One step per press, repeated while held.
    fn step(&mut self, power: bool, brake: bool, now: Instant) {
        if power == brake {
            self.held = None;
            return;
        }
        let next = match self.held {
            Some((way, at)) if way == power => {
                if now < at {
                    return;
                }
                REPEAT
            }
            _ => HOLD,
        };
        self.held = Some((power, now + next));
        self.position = if power {
            (self.position + 1).min(SENSORS.len() - 1)
        } else {
            self.position.saturating_sub(1)
        };
    }
}

/// The ZUIKI one-handle MasCon's handle axis at each position, EB to P5, as its HID report's byte
/// (traincontrollerdb.marcriera.cat/hardware/zkns001): N in the middle, the steps uneven.
const ZUIKI: [u8; 15] = [
    0x00, 0x05, 0x13, 0x20, 0x2E, 0x3C, 0x49, 0x57, 0x65, 0x80, 0x9F, 0xB7, 0xCE, 0xE6, 0xFF,
];

/// The ZUIKI's position nearest to its axis as the loader reads it (byte * 257 - 32768).
fn zuiki_position(value: i16) -> usize {
    let byte = (i32::from(value) + 32768) / 257;
    (0..ZUIKI.len())
        .min_by_key(|&i| (i32::from(ZUIKI[i]) - byte).abs())
        .unwrap_or(NEUTRAL)
}

/// `WAL_DENSHA_LEVER_AXIS`.
#[derive(Clone, Copy)]
enum LeverAxis {
    /// A ZUIKI MasCon on the left stick: its own notches.
    Zuiki,
    /// An axis, its travel shared evenly; true: inverted.
    Even(Axis, bool),
}

fn lever_axis(value: &str) -> Option<LeverAxis> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("zuiki") {
        return Some(LeverAxis::Zuiki);
    }
    let (name, invert) = value
        .strip_prefix('-')
        .map_or((value, false), |n| (n, true));
    Axis::from_name(name).map(|a| LeverAxis::Even(a, invert))
}

/// The position of an axis value: its whole travel over the lever's.
fn axis_position(value: i16) -> usize {
    ((i32::from(value) + 32768) as usize * (SENSORS.len() - 1) + 32767) / 65535
}

static MAP: OnceLock<ButtonMap<Native>> = OnceLock::new();
static LEVER: Mutex<Lever> = Mutex::new(Lever {
    position: NEUTRAL,
    held: None,
    sprung: false,
});
static COINS: Mutex<(u16, bool)> = Mutex::new((0, false));
static READING: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static LOAD_LIBRARY: AtomicUsize = AtomicUsize::new(0);
static GET_PROC_ADDRESS: AtomicUsize = AtomicUsize::new(0);
/// The handle the game gets for its board library.
const LIBRARY: usize = 0x4447_0000;

/// Before the window hooks read the profile's window size: for a chosen resolution the window at
/// its picture's size, or the screen's when the picture is smaller (stretched to fill it).
pub(crate) fn window_size() {
    if let Some((w, h)) = std::env::var("WAL_DENSHA_RESOLUTION").ok().as_deref().and_then(picture_size) {
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32) };
        let size = if w <= sw && h <= sh { "screen".into() } else { format!("{w}x{h}") };
        unsafe { std::env::set_var("WAL_WINDOW_SIZE", size) };
    }
}

pub(crate) fn init() {
    MAP.get_or_init(|| ButtonMap::new(NATIVES, DEFAULT_MAP));
    let exe = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let hooks: [(&str, usize, &AtomicUsize); 2] = [
        (
            "LoadLibraryW",
            load_library as *const () as usize,
            &LOAD_LIBRARY,
        ),
        (
            "GetProcAddress",
            get_proc_address as *const () as usize,
            &GET_PROC_ADDRESS,
        ),
    ];
    for (name, hook, slot) in hooks {
        match unsafe { iat::hook_module(exe, "kernel32.dll", name, hook) } {
            Some(orig) => slot.store(orig, Ordering::Relaxed),
            None => log!("densha: {name} not imported: the I/O board library is not replaced"),
        }
    }
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(std::path::Path::parent) {
        // only for free play, which needs them: the cabinet's choice screen stays without it
        if std::env::var("WAL_DENSHA_FREEPLAY").is_ok_and(|v| v.trim() == "1") {
            settings(dir, "DefaultGame.ini", one_pc);
        }
        if let Some(size) = std::env::var("WAL_DENSHA_RESOLUTION").ok().as_deref().and_then(picture_size) {
            settings(dir, "DefaultGameUserSettings.ini", |ini| picture_settings(ini, size));
        }
        free_play(dir);
    }
    screens(exe);
    log!("densha: I/O board emulated");
    // the game reads a PC keyboard of its own (UseKeyboardDevice): only the board plays
    input_filter::init(exe, |_| false);
    // the touch panel is the mouse's
    input_filter::keep_clicks(click_place);
}

/// The game reads `name` of its `Config` folder changed by `change`: a copy in the loader's
/// folder, the dump's file staying as it is.
fn settings(exe_dir: &std::path::Path, name: &str, change: impl Fn(&str) -> String) {
    let Ok(ini) = std::path::absolute(exe_dir.join("../../Config").join(name)) else { return };
    let Some(text) = std::fs::read(&ini).ok().and_then(|b| String::from_utf8(b).ok()) else {
        log!("densha: {} not read: the game's settings as they are", ini.display());
        return;
    };
    let copy = exe_dir.join("WindowsLoader").join(name);
    let written = std::fs::create_dir_all(exe_dir.join("WindowsLoader")).and_then(|()| std::fs::write(&copy, change(&text)));
    match written {
        Ok(()) => wal_payload_common::drive::redirect_file(&ini.display().to_string(), &copy.display().to_string()),
        Err(e) => log!("densha: {}: {e}", copy.display()),
    }
}

/// `WAL_DENSHA_RESOLUTION` ("1280x720": one screen's size) as the game's picture, its four
/// screens: twice as wide and high.
fn picture_size(screen: &str) -> Option<(u32, u32)> {
    let (w, h) = screen.trim().split_once('x')?;
    Some((w.parse::<u32>().ok()?.checked_mul(2)?, h.parse::<u32>().ok()?.checked_mul(2)?))
}

/// `DefaultGameUserSettings.ini` for a picture of `w` x `h`, the window at minus half of it (the
/// cabinet's screens around the first), as the guide has it.
fn picture_settings(ini: &str, (w, h): (u32, u32)) -> String {
    ini.split_inclusive('\n')
        .map(|line| {
            let content = line.trim_end_matches(['\r', '\n']);
            let end = &line[content.len()..];
            let changed = match content.split_once('=') {
                Some((key @ ("ResolutionSizeX" | "LastUserConfirmedResolutionSizeX"), _)) => format!("{key}={w}"),
                Some((key @ ("ResolutionSizeY" | "LastUserConfirmedResolutionSizeY"), _)) => format!("{key}={h}"),
                Some((key @ "WindowPosX", _)) => format!("{key}=-{}", w / 2),
                Some((key @ "WindowPosY", _)) => format!("{key}=-{}", h / 2),
                _ => content.to_string(),
            };
            changed + end
        })
        .collect()
}

/// `DefaultGame.ini` with the guide's one-PC settings, every other line as it was.
fn one_pc(ini: &str) -> String {
    ini.split_inclusive('\n')
        .map(|line| {
            let content = line.trim_end_matches(['\r', '\n']);
            let end = &line[content.len()..];
            let changed = match content.split_once('=') {
                Some((key @ ("EnableGameSwitch" | "EnableMonitorHandling" | "WindowTopmost"), _)) => format!("{key}=False"),
                // the folder's first backslash doubled, as the guide has it
                Some((key @ "SaveGamePath", value)) if !value.contains(":\\\\") => format!("{key}={}", value.replacen(":\\", ":\\\\", 1)),
                _ => content.to_string(),
            };
            changed + end
        })
        .collect()
}

/// The game's free play (`WAL_DENSHA_FREEPLAY` 1: on, 0: off), `IsFreeplay` in its hardware
/// save: set there before the game loads it (its test mode, where a cabinet sets it, does not
/// open). The folder is `SaveGamePath` of the dump's `DefaultGame.ini`, made when missing. A
/// game without a save yet writes one on its first run: free play from the next start.
fn free_play(exe_dir: &std::path::Path) {
    let Ok(on) = std::env::var("WAL_DENSHA_FREEPLAY").map(|v| v.trim() == "1") else { return };
    let ini = std::fs::read(exe_dir.join("../../Config/DefaultGame.ini")).unwrap_or_default();
    let Some(folder) = save_folder(&String::from_utf8_lossy(&ini)) else {
        log!("densha: free play: no SaveGamePath in DefaultGame.ini");
        return;
    };
    // where the game's own file calls go (the profile's c_folders); the payload's are not redirected
    let folder = wal_payload_common::drive::redirected(&folder);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        log!("densha: free play: {folder}: {e}");
    }
    for name in ["HardData.sav", "HardData_backup.sav"] {
        let path = std::path::Path::new(&folder).join(name);
        let Ok(mut save) = std::fs::read(&path) else {
            log!("densha: free play: {name} not there yet: from the next start");
            continue;
        };
        if set_free_play(&mut save, on) {
            match std::fs::write(&path, save) {
                Ok(()) => log!("densha: free play {} in {name}", if on { "on" } else { "off" }),
                Err(e) => log!("densha: free play: {name}: {e}"),
            }
        }
    }
}

/// `SaveGamePath="C:\DDGo\\"`: the folder, its doubled backslashes single.
fn save_folder(ini: &str) -> Option<String> {
    let value = ini.lines().find_map(|l| l.trim().strip_prefix("SaveGamePath="))?;
    let folder = value.trim().trim_matches('"').replace("\\\\", "\\");
    (!folder.is_empty()).then_some(folder)
}

/// `IsFreeplay` of a hardware save (UE4.15 `GVAS`) set to `on`; whether the file changed. The
/// game leaves the property out while it is off.
fn set_free_play(save: &mut Vec<u8>, on: bool) -> bool {
    /// A serialized string: its length with the NUL, then the bytes.
    fn string(s: &str) -> Vec<u8> {
        [&(s.len() as u32 + 1).to_le_bytes()[..], s.as_bytes(), &[0]].concat()
    }
    let find = |save: &[u8], what: &[u8]| save.windows(what.len()).position(|w| w == what);
    // name, type, size (0), array index (0); then the value and "no property GUID"
    let tag = [string("IsFreeplay"), string("BoolProperty"), vec![0; 8]].concat();
    if let Some(at) = find(save, &tag) {
        return match save.get_mut(at + tag.len()) {
            Some(value) if *value != u8::from(on) => {
                *value = u8::from(on);
                true
            }
            _ => false,
        };
    }
    // the first property follows the save's class name
    let class = b".HardSaveGame_C\0";
    let Some(at) = find(save, class).filter(|_| on) else { return false };
    let at = at + class.len();
    save.splice(at..at, [tag, vec![1, 0]].concat());
    true
}

/// The cabinet's four 1920x1080 screens, the quadrants of the game's one picture: the left view
/// (top left), the front view (top right), the right view (bottom left) and the touch panel
/// (bottom right).
const LEFT: [f32; 4] = [0.0, 0.0, 0.5, 0.5];
const FRONT: [f32; 4] = [0.5, 0.0, 0.5, 0.5];
const RIGHT: [f32; 4] = [0.0, 0.5, 0.5, 0.5];
const PANEL: [f32; 4] = [0.5, 0.5, 0.5, 0.5];

/// `WAL_DENSHA_SCREENS`: their places on the one monitor. `cockpit` (default): the front view
/// large, the side views small beside it, the touch panel as large below. `panorama`: the three
/// views side by side, the panel twice their size below. `quad`: as the game draws them.
/// `arcade`: the cabinet's proportions ([`arcade`]), for an `aspect` (width / height) monitor.
fn layout(name: &str, aspect: f32) -> Vec<Screen> {
    let screen = |source, place| Screen { source, place };
    match name {
        "arcade" => arcade(aspect),
        "quad" => vec![screen([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0])],
        "panorama" => {
            let t = 1.0 / 3.0;
            vec![
                screen(LEFT, [0.0, 0.0, t, t]),
                screen(FRONT, [t, 0.0, t, t]),
                screen(RIGHT, [2.0 * t, 0.0, t, t]),
                screen(PANEL, [t / 2.0, t, 2.0 * t, 2.0 * t]),
            ]
        }
        _ => vec![
            screen(LEFT, [0.0, 0.125, 0.25, 0.25]),
            screen(FRONT, [0.25, 0.0, 0.5, 0.5]),
            screen(RIGHT, [0.75, 0.125, 0.25, 0.25]),
            screen(PANEL, [0.25, 0.5, 0.5, 0.5]),
        ],
    }
}

/// The cabinet seen flat, as DDGUltrawide (github.com/percentcer/DDGUltrawide, MIT) lays it out
/// on an ultrawide monitor: 43" side screens 2" beside the 55" center one, their bottoms level,
/// the touch panel a quarter of the monitor's height below, without the rows the cabinet mattes
/// off.
fn arcade(aspect: f32) -> Vec<Screen> {
    // inches
    let (side, center, gap) = ((37.48, 21.08), (47.94, 26.96), 2.0);
    let panel_height = 0.25;
    // inches to heights of the monitor: across its width, or down to the panel
    let k = (aspect / (2.0 * side.0 + center.0 + 2.0 * gap)).min((1.0 - panel_height) / center.1);
    let top = (1.0 - center.1 * k - panel_height) / 2.0;
    let bottom = top + center.1 * k;
    let x = |inches: f32| 0.5 + inches * k / aspect;
    let forward = |source, left: f32, (w, h): (f32, f32)| Screen {
        source,
        place: [x(left), bottom - h * k, w * k / aspect, h * k],
    };
    let half = center.0 / 2.0;
    let panel_width = panel_height * 1920.0 / 822.0 / aspect;
    vec![
        forward(LEFT, -half - gap - side.0, side),
        forward(FRONT, -half, center),
        forward(RIGHT, half + gap, side),
        Screen {
            source: [PANEL[0], PANEL[1], PANEL[2], 822.0 / 2160.0],
            place: [0.5 - panel_width / 2.0, bottom, panel_width, panel_height],
        },
    ]
}

static PLACES: OnceLock<Vec<Screen>> = OnceLock::new();
static GET_CURSOR_POS: AtomicUsize = AtomicUsize::new(0);
static WINDOW_FROM_POINT: AtomicUsize = AtomicUsize::new(0);

/// The screens rearranged, and the mouse over a screen's place put where that screen is in the
/// game's picture (its window at the desktop's corner).
fn screens(exe: usize) {
    let name = std::env::var("WAL_DENSHA_SCREENS").unwrap_or_default();
    let places = PLACES.get_or_init(|| {
        // SM_CXSCREEN, SM_CYSCREEN
        let aspect = unsafe { GetSystemMetrics(0) as f32 / GetSystemMetrics(1).max(1) as f32 };
        layout(name.trim(), aspect)
    });
    subwindow_d3d11::init_screens(places.clone(), pointer);
    match unsafe {
        iat::hook_module(
            exe,
            "user32.dll",
            "GetCursorPos",
            get_cursor_pos as *const () as usize,
        )
    } {
        Some(orig) => GET_CURSOR_POS.store(orig, Ordering::Relaxed),
        None => log!("densha: GetCursorPos not imported: no clicks on the rearranged screens"),
    }
    if let Some(orig) = unsafe {
        iat::hook_module(
            exe,
            "user32.dll",
            "WindowFromPoint",
            window_from_point as *const () as usize,
        )
    } {
        WINDOW_FROM_POINT.store(orig, Ordering::Relaxed);
    }
}

/// The mouse in the game window's pixels, the window's size and the size of its part on the
/// monitor.
fn mouse() -> Option<(POINT, (f32, f32), (f32, f32))> {
    let mut at = POINT { x: 0, y: 0 };
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        let window = GetForegroundWindow();
        if GetCursorPos(&mut at) == 0
            || GetClientRect(window, &mut client) == 0
            || client.right < 64
            || ScreenToClient(window, &mut at) == 0
        {
            return None;
        }
    }
    let (w, h) = (client.right as f32, client.bottom as f32);
    // SM_CXSCREEN, SM_CYSCREEN
    let seen = unsafe {
        (
            w.min(GetSystemMetrics(0) as f32),
            h.min(GetSystemMetrics(1) as f32),
        )
    };
    Some((at, (w, h), seen))
}

fn pointer() -> Option<(f32, f32)> {
    mouse().map(|(at, _, (w, h))| (at.x as f32 / w, at.y as f32 / h))
}

/// A point of the window (fractions) in the game's picture (fractions): on the screen shown
/// there.
fn in_picture(places: &[Screen], (u, v): (f32, f32)) -> Option<(f32, f32)> {
    places.iter().find_map(|s| {
        let [x, y, w, h] = s.place;
        (u >= x && u < x + w && v >= y && v < y + h).then(|| {
            (
                s.source[0] + (u - x) / w * s.source[2],
                s.source[1] + (v - y) / h * s.source[3],
            )
        })
    })
}

/// A mouse message's point in the game window, where its screen is in the game's picture (black
/// around the screens: outside the window). The game reads a click's place from the message.
fn click_place(x: i32, y: i32) -> (i32, i32) {
    let (Some(places), Some((_, (w, h), (seen_w, seen_h)))) = (PLACES.get(), mouse()) else {
        return (x, y);
    };
    in_picture(places, (x as f32 / seen_w, y as f32 / seen_h))
        .map_or((-16, -16), |(u, v)| ((u * w) as i32, (v * h) as i32))
}

/// A point of the game's picture (fractions) where the window shows it (fractions).
fn on_window(places: &[Screen], (u, v): (f32, f32)) -> Option<(f32, f32)> {
    places.iter().find_map(|s| {
        let [x, y, w, h] = s.source;
        (u >= x && u <= x + w && v >= y && v <= y + h).then(|| {
            (
                s.place[0] + (u - x) / w * s.place[2],
                s.place[1] + (v - y) / h * s.place[3],
            )
        })
    })
}

/// The touchpad's finger moves the pointer over the touch panel, `tap` is the left button.
fn touch_panel(tap: bool) {
    static DOWN: AtomicBool = AtomicBool::new(false);
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    let ours = pid == unsafe { GetCurrentProcessId() };
    if ours
        && let Some(&(x, y)) = wal_payload_common::touches().first()
        && let Some(places) = PLACES.get()
        && let Some((u, v)) = on_window(
            places,
            (
                PANEL[0] + f32::from(x) / 65535.0 * PANEL[2],
                PANEL[1] + f32::from(y) / 65535.0 * PANEL[3],
            ),
        )
        && let Some((_, _, (w, h))) = mouse()
    {
        unsafe { SetCursorPos((u * w) as i32, (v * h) as i32) };
    }
    // let go even when the game is no longer in front
    let tap = tap && (ours || DOWN.load(Ordering::Relaxed));
    if DOWN.swap(tap, Ordering::Relaxed) != tap {
        let flags = if tap {
            MOUSEEVENTF_LEFTDOWN
        } else {
            MOUSEEVENTF_LEFTUP
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    }
}

/// `WindowFromPoint`: the game's window anywhere in its picture. The points [`get_cursor_pos`]
/// gives (the touch panel's: bottom right) are mostly past the monitor, where Windows finds no
/// window of the game's, and its interface took no click.
unsafe extern "system" fn window_from_point(point: POINT) -> HWND {
    let orig: unsafe extern "system" fn(POINT) -> HWND =
        unsafe { std::mem::transmute(WINDOW_FROM_POINT.load(Ordering::Relaxed)) };
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == GetCurrentProcessId()
            && GetClientRect(window, &mut client) != 0
            && (0..client.right).contains(&point.x)
            && (0..client.bottom).contains(&point.y)
        {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                log!(
                    "densha: the game's window at {}, {} of its picture",
                    point.x,
                    point.y
                )
            });
            return window;
        }
        orig(point)
    }
}

unsafe extern "system" fn get_cursor_pos(point: *mut POINT) -> i32 {
    let orig: unsafe extern "system" fn(*mut POINT) -> i32 =
        unsafe { std::mem::transmute(GET_CURSOR_POS.load(Ordering::Relaxed)) };
    let ok = unsafe { orig(point) };
    if ok != 0
        && !point.is_null()
        && let Some(places) = PLACES.get()
        && let Some((_, (w, h), _)) = mouse()
        && let Some(at) = pointer()
        && (0.0..1.0).contains(&at.0)
        && (0.0..1.0).contains(&at.1)
    {
        // black around the screens: outside the window, nothing clicked
        let at = in_picture(places, at).map_or(POINT { x: -16, y: -16 }, |(u, v)| POINT {
            x: (u * w) as i32,
            y: (v * h) as i32,
        });
        unsafe { *point = at };
    }
    ok
}

unsafe extern "system" fn load_library(name: *const u16) -> usize {
    if !name.is_null() {
        let len = (0..).take_while(|&i| unsafe { *name.add(i) } != 0).count();
        let path = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(name, len) });
        if path
            .rsplit(['\\', '/'])
            .next()
            .is_some_and(|f| f.eq_ignore_ascii_case("ArrowheadUSBIO.dll"))
        {
            log!("densha: {path}: emulated");
            return LIBRARY;
        }
    }
    let orig: unsafe extern "system" fn(*const u16) -> usize =
        unsafe { std::mem::transmute(LOAD_LIBRARY.load(Ordering::Relaxed)) };
    unsafe { orig(name) }
}

/// A function of the board library by name.
fn function(name: &[u8]) -> Option<usize> {
    Some(match name {
        b"ArrowheadUSBIOOpen" => ArrowheadUSBIOOpen as *const () as usize,
        b"ArrowheadUSBIOClose" => ArrowheadUSBIOClose as *const () as usize,
        b"ArrowheadUSBIOUpdate" => ArrowheadUSBIOUpdate as *const () as usize,
        b"ArrowheadUSBIOGetStatus" => ArrowheadUSBIOGetStatus as *const () as usize,
        b"ArrowheadUSBGetDeviceVersion" => ArrowheadUSBGetDeviceVersion as *const () as usize,
        b"NESiCAReaderRead" => NESiCAReaderRead as *const () as usize,
        b"NESiCAReaderCancelRead" => NESiCAReaderCancelRead as *const () as usize,
        b"NESiCAReaderGetStatus" => NESiCAReaderGetStatus as *const () as usize,
        b"NESiCAReaderGetResult" => NESiCAReaderGetResult as *const () as usize,
        b"NESiCAReaderGetID" => NESiCAReaderGetID as *const () as usize,
        _ => return None,
    })
}

unsafe extern "system" fn get_proc_address(module: usize, name: *const u8) -> usize {
    // an ordinal: not a string
    if module == LIBRARY && name as usize > 0xFFFF {
        return function(unsafe { CStr::from_ptr(name.cast()) }.to_bytes()).unwrap_or(0);
    }
    let orig: unsafe extern "system" fn(usize, *const u8) -> usize =
        unsafe { std::mem::transmute(GET_PROC_ADDRESS.load(Ordering::Relaxed)) };
    unsafe { orig(module, name) }
}

/// The switches from player 1's stick (ENTER, TEST, SERVICE, COIN from any).
fn switches() -> (u32, bool) {
    let map = MAP.get().expect("densha: map");
    let (mut bits, mut pedals) = (0u32, 0u32);
    let (mut power, mut brake, mut neutral, mut emergency, mut coin) =
        (false, false, false, false, false);
    let mut tap = false;
    for p in 0..wal_protocol::MAX_PLAYERS {
        map.for_each_pressed(&wal_payload_common::input(p), |n| match n {
            Native::Coin => coin = true,
            Native::Tap => tap = true,
            Native::Switch(bit) if p == 0 || bit >= 10 => bits |= 1 << bit,
            _ if p != 0 => {}
            Native::Power => power = true,
            Native::Brake => brake = true,
            Native::Neutral => neutral = true,
            Native::Emergency => emergency = true,
            Native::Pedal(bit) => pedals |= 1 << bit,
            Native::Switch(_) => {}
        });
    }
    touch_panel(tap);
    let mut lever = LEVER.lock().unwrap();
    static AXIS: OnceLock<Option<LeverAxis>> = OnceLock::new();
    let axis = AXIS
        .get_or_init(|| lever_axis(&std::env::var("WAL_DENSHA_LEVER_AXIS").unwrap_or_default()));
    let stick = wal_payload_common::input(0);
    match *axis {
        Some(LeverAxis::Zuiki) => lever.position = zuiki_position(stick.axis(Axis::LeftY)),
        Some(LeverAxis::Even(axis, invert)) => {
            let value = stick.axis(axis);
            lever.position = axis_position(if invert {
                value.saturating_neg()
            } else {
                value
            });
        }
        None => {
            // the right stick steps as the d-pad does (the left one is already the d-pad)
            let right = stick.axis(Axis::RightY);
            lever.step(
                power || right > PUSH,
                brake || right < -PUSH,
                Instant::now(),
            );
            if neutral {
                lever.position = NEUTRAL;
            }
            // neutral releases the brake whatever a trigger reads
            let trigger = |axis| if neutral { 0 } else { stick.axis(axis) };
            lever.spring(trigger(Axis::Accel), trigger(Axis::Brake), emergency);
        }
    }
    bits |= SENSORS[lever.position];
    if holds_grip(lever.position, stick.axis(Axis::Accel)) {
        bits |= GRIP;
    }
    // the pedals are up when their bit is set
    bits |= 0x60 & !pedals;
    if coin {
        bits |= 1 << 15;
    }
    (bits, coin)
}

extern "C" fn ArrowheadUSBIOOpen() -> i32 {
    log!("densha: ArrowheadUSBIOOpen");
    1
}

extern "C" fn ArrowheadUSBIOClose() -> i32 {
    1
}

extern "C" fn ArrowheadUSBIOGetStatus() -> u32 {
    0
}

extern "C" fn ArrowheadUSBGetDeviceVersion() -> i32 {
    100
}

/// # Safety
/// `buffer` is the game's I/O block, 0x44 bytes or more.
unsafe extern "C" fn ArrowheadUSBIOUpdate(buffer: *mut u8) -> i32 {
    if buffer.is_null() || MAP.get().is_none() {
        return 0;
    }
    let (bits, coin) = switches();
    static LAST: Mutex<(u32, [u8; 0x20])> = Mutex::new((0, [0; 0x20]));
    let mut coins = COINS.lock().unwrap();
    if coin && !coins.1 {
        coins.0 = (coins.0 + 1) & 0x3FFF;
    }
    coins.1 = coin;
    unsafe {
        let w16 = |off: usize, v: u16| (buffer.add(off) as *mut u16).write_unaligned(v);
        let take = (buffer.add(0x40) as *const u16).read_unaligned();
        if take != 0 {
            coins.0 = coins.0.saturating_sub(take);
            log!("densha: {take} coin(s) used");
            w16(0x40, 0);
        }
        (buffer as *mut u32).write_unaligned(bits);
        std::ptr::write_bytes(buffer.add(4), 0, 0x18);
        w16(0x12, 0xFFFF);
        w16(0x3C, coins.0);
        w16(0x3E, 0);
        let mut output = [0u8; 0x20];
        std::ptr::copy_nonoverlapping(buffer.add(0x1C), output.as_mut_ptr(), output.len());
        let mut last = LAST.lock().unwrap();
        if *last != (bits, output) {
            let stick = wal_payload_common::input(0);
            log!(
                "densha: switches {bits:#06x}, L2 {} R2 {} right stick {}, outputs {output:02x?}",
                stick.axis(Axis::Brake),
                stick.axis(Axis::Accel),
                stick.axis(Axis::RightY)
            );
            *last = (bits, output);
        }
    }
    1
}

extern "C" fn NESiCAReaderRead() -> i32 {
    CANCELLED.store(false, Ordering::Relaxed);
    if READING.swap(true, Ordering::Relaxed) {
        return 0;
    }
    log!("densha: NESiCA read");
    crate::rfid::card_requested();
    1
}

extern "C" fn NESiCAReaderCancelRead() -> i32 {
    if !READING.swap(false, Ordering::Relaxed) {
        return 0;
    }
    CANCELLED.store(true, Ordering::Relaxed);
    1
}

/// 1 while the reader waits for a card.
extern "C" fn NESiCAReaderGetStatus() -> i32 {
    if crate::rfid::card_inserted() {
        READING.store(false, Ordering::Relaxed);
    }
    i32::from(READING.load(Ordering::Relaxed))
}

extern "C" fn NESiCAReaderGetResult() -> i32 {
    if CANCELLED.load(Ordering::Relaxed) {
        3
    } else {
        0
    }
}

/// # Safety
/// `id` takes the reader's 44-byte card block.
unsafe extern "C" fn NESiCAReaderGetID(id: *mut c_void) -> i32 {
    if id.is_null() || CANCELLED.load(Ordering::Relaxed) {
        return 0;
    }
    let mut block = [0u8; 44];
    for (d, c) in block[..16].iter_mut().zip(crate::rfid::card_id().bytes()) {
        *d = c;
    }
    unsafe { std::ptr::copy_nonoverlapping(block.as_ptr(), id.cast(), block.len()) };
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_of_one_screen() {
        assert_eq!(picture_size(""), None);
        let size = picture_size("1280x720").unwrap();
        assert_eq!(size, (2560, 1440));
        let ini = "ResolutionSizeX=3840\r\nResolutionSizeY=2160\r\nWindowPosX=-1920\r\nWindowPosY=-1080\r\nVersion=5\r\n";
        let want = "ResolutionSizeX=2560\r\nResolutionSizeY=1440\r\nWindowPosX=-1280\r\nWindowPosY=-720\r\nVersion=5\r\n";
        assert_eq!(picture_settings(ini, size), want);
    }

    #[test]
    fn one_pc_settings() {
        let ini = "A=True\r\nEnableGameSwitch=True\r\nSaveGamePath=\"C:\\DDGo\\\\\"\r\nWindowTopmost=True\r\n";
        let want = "A=True\r\nEnableGameSwitch=False\r\nSaveGamePath=\"C:\\\\DDGo\\\\\"\r\nWindowTopmost=False\r\n";
        assert_eq!(one_pc(ini), want);
        assert_eq!(one_pc(want), want);
    }

    #[test]
    fn free_play_in_the_hardware_save() {
        assert_eq!(save_folder("a=1\r\nSaveGamePath=\"C:\\DDGo\\\\\"\r\n").as_deref(), Some("C:\\DDGo\\"));
        let save = b"GVAS..\0/Game/x/HardSaveGame.HardSaveGame_C\0rest".to_vec();
        let mut off = save.clone();
        assert!(!set_free_play(&mut off, false));
        assert_eq!(off, save);
        let mut on = save.clone();
        assert!(set_free_play(&mut on, true));
        assert!(on.ends_with(b"BoolProperty\0\0\0\0\0\0\0\0\0\x01\0rest"));
        assert!(!set_free_play(&mut on.clone(), true));
        assert!(set_free_play(&mut on, false));
        assert!(on.ends_with(b"\0\0\x00\0rest"));
    }

    #[test]
    fn positions_have_their_own_sensors() {
        let mut seen = SENSORS.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), SENSORS.len());
        // neighbours differ by one sensor (a Gray code)
        assert!(SENSORS.windows(2).all(|w| (w[0] ^ w[1]).count_ones() == 1));
    }

    #[test]
    fn an_axis_covers_the_lever() {
        assert_eq!(axis_position(i16::MIN), 0);
        assert_eq!(axis_position(0), 7);
        assert_eq!(axis_position(i16::MAX), 14);
    }

    #[test]
    fn the_cabinets_bottoms_level_and_inside_the_monitor() {
        for aspect in [16.0 / 9.0, 32.0 / 9.0] {
            let places: Vec<[f32; 4]> = layout("arcade", aspect).iter().map(|s| s.place).collect();
            let bottom = places[1][1] + places[1][3];
            assert!(
                places[..3]
                    .iter()
                    .all(|p| (p[1] + p[3] - bottom).abs() < 1e-5)
            );
            assert!(places.iter().all(|p| p[0] > -1e-5
                && p[1] > -1e-5
                && p[0] + p[2] < 1.00001
                && p[1] + p[3] < 1.00001));
        }
    }

    #[test]
    fn a_click_lands_on_its_screen() {
        let places = layout("cockpit", 16.0 / 9.0);
        // the middle of the panel, below the front view
        assert_eq!(in_picture(&places, (0.5, 0.75)), Some((0.75, 0.75)));
        // black around the screens
        assert_eq!(in_picture(&places, (0.1, 0.9)), None);
    }

    #[test]
    fn the_touchpad_covers_the_panel() {
        let places = layout("cockpit", 16.0 / 9.0);
        assert!(on_window(&places, (0.5, 0.5)).is_some());
        assert_eq!(on_window(&places, (0.75, 0.75)), Some((0.5, 0.75)));
    }

    #[test]
    fn the_lever_steps_once_per_press_and_repeats_when_held() {
        let mut lever = Lever {
            position: NEUTRAL,
            held: None,
            sprung: false,
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        lever.step(true, false, at(0));
        lever.step(true, false, at(100));
        assert_eq!(lever.position, NEUTRAL + 1);
        lever.step(true, false, at(350));
        lever.step(true, false, at(400));
        lever.step(true, false, at(480));
        assert_eq!(lever.position, NEUTRAL + 3);
        lever.step(false, false, at(490));
        lever.step(false, true, at(500));
        assert_eq!(lever.position, NEUTRAL + 2);
    }

    #[test]
    fn a_let_go_trigger_returns_to_neutral() {
        let mut lever = Lever {
            position: 12,
            held: None,
            sprung: false,
        };
        lever.spring(0, 0, false);
        assert_eq!(lever.position, 12);
        lever.spring(0, 32767, false);
        assert_eq!(lever.position, 1);
        lever.spring(32767, 0, false);
        assert_eq!(lever.position, 14);
        lever.spring(0, 0, true);
        assert_eq!(lever.position, 0);
        lever.spring(0, 0, false);
        assert_eq!(lever.position, NEUTRAL);
    }

    #[test]
    fn power_holds_the_grip() {
        assert!(!holds_grip(NEUTRAL, 0));
        assert!(holds_grip(NEUTRAL, 2000));
        assert!(holds_grip(NEUTRAL + 1, 0));
        assert!(!holds_grip(NEUTRAL - 4, 0));
    }

    #[test]
    fn a_zuiki_notch_is_its_position() {
        for (position, byte) in ZUIKI.iter().enumerate() {
            let value = (i32::from(*byte) * 257 - 32768) as i16;
            assert_eq!(zuiki_position(value), position);
        }
    }
}
