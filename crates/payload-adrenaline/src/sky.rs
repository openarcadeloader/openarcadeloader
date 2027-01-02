//! Crazy Tower's picture, for a window (the cabinet has four displays of 2560x800: each player's
//! 1280x800 view in the middle, 640 pixels of scenery on each side behind the bezel).
//!
//! - `WAL_ADRENALINE_SKY=1`: the background. The gameplay camera clears to solid black
//!   (`CameraClearFlags.SolidColor`), so the camera's own `Skybox` component (a purple nebula) never
//!   draws; each camera clearing to a solid colour clears to the skybox instead. `scene`: the
//!   scene's skybox (`sky.mat`, a stock sky cubemap) instead of the nebula.
//! - `WAL_ADRENALINE_CENTER=1`: the first display's gameplay and UI cameras draw the middle half
//!   of their width only (the player's 1280x800 view), the sides hidden.
//!
//! Run from a call of the game's main thread (Unity's object search crashes the game from another
//! thread): the message peek, a quarter of a second apart (the game resets the viewports with each
//! scene), as the cameras are created with each scene.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use wal_payload_common::log;
use wal_payload_common::mono::{self, P};

const SOLID_COLOR: i32 = 2;
const SKYBOX: i32 = 1;

/// An option's value; `auto`: on in the 32-bit build only (Crazy Tower's Unity 5 original: its cabinet display
/// layout, the 64-bit rebuild composes its own), `0` or empty: off.
fn option(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty() && v != "0" && (v != "auto" || cfg!(target_pointer_width = "32")))
}

fn sky() -> bool {
    option("WAL_ADRENALINE_SKY").is_some()
}

/// `scene`: the scene's skybox instead of the camera's nebula.
fn scene_sky() -> bool {
    option("WAL_ADRENALINE_SKY").is_some_and(|v| v == "scene")
}

fn center() -> bool {
    option("WAL_ADRENALINE_CENTER").is_some()
}

/// The game run at its player's view size (1280x800) instead of the cabinet's 5120x800.
fn zoom() -> bool {
    option("WAL_ADRENALINE_ZOOM").is_some()
}

/// The thread owning the game's window (Unity's main thread), once it has one.
fn main_thread() -> Option<u32> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    static THREAD: AtomicU32 = AtomicU32::new(0);
    let known = THREAD.load(Ordering::Relaxed);
    if known != 0 {
        return Some(known);
    }
    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> i32 {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == unsafe { GetCurrentProcessId() } && unsafe { IsWindowVisible(hwnd) } != 0 {
            THREAD.store(tid, Ordering::Relaxed);
            return 0;
        }
        1
    }
    unsafe { EnumWindows(Some(each), 0) };
    Some(THREAD.load(Ordering::Relaxed)).filter(|t| *t != 0)
}

/// From a function the game's main thread calls every frame (the message peek).
pub fn frame() {
    // the 32-bit build: the board has no Update hook there (`m.prefix` is x86_64 only), so free play (credits
    // per game 0) rides this call of the main thread too
    let freeplay = cfg!(target_pointer_width = "32");
    if !freeplay && !sky() && !center() && !zoom() {
        return;
    }
    if main_thread() != Some(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }) {
        return;
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    static PASS: AtomicU32 = AtomicU32::new(0);
    {
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_millis() < 250) {
            return;
        }
        *last = Some(Instant::now());
    }
    if freeplay {
        crate::freeplay::frame();
    }
    if !sky() && !center() && !zoom() {
        return;
    }
    // the viewports every pass, the rest every fourth
    apply(PASS.fetch_add(1, Ordering::Relaxed) % 4 == 0);
}

/// `Screen.SetResolution(1280, 800, false)` unless the screen already is that size (the game sets
/// 5120x800 at its start, and again with some screens): a few tries, for a loader that keeps the
/// window's size.
fn set_resolution(m: &mono::Mono, core: P) {
    static TRIES: AtomicU32 = AtomicU32::new(0);
    let screen = m.class(core, "UnityEngine", "Screen");
    if screen.is_null() {
        return;
    }
    let (get_width, get_height, set) = (m.method(screen, "get_width", 0), m.method(screen, "get_height", 0), m.method(screen, "SetResolution", 3));
    if get_width.is_null() || get_height.is_null() || set.is_null() {
        return;
    }
    let read = |method| m.invoke(method, std::ptr::null_mut(), &mut []).filter(|r| !r.is_null()).map(|r| unsafe { mono::read::<i32>(r as *const u8, mono::BOXED) });
    let (w, h) = (read(get_width), read(get_height));
    if (w, h) == (Some(zoom_width()), Some(800)) || TRIES.load(Ordering::Relaxed) >= 60 {
        return;
    }
    // gently: the game sets its 5120x800 again as its scenes start (CameraManager.Awake), and windows made
    // over and over by a resolution forced at once, repeatedly, stopped the players' inputs: only once the
    // game has settled (2 s after the first look), then again 3 s apart whenever the game set its size back
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut since = SINCE.lock().unwrap();
        let wait = if TRIES.load(Ordering::Relaxed) == 0 { 2 } else { 3 };
        match *since {
            None => {
                *since = Some(Instant::now());
                return;
            }
            Some(t) if t.elapsed().as_secs() < wait => return,
            _ => *since = Some(Instant::now()),
        }
    }
    TRIES.fetch_add(1, Ordering::Relaxed);
    let (mut w2, mut h2, mut fullscreen): (i32, i32, u8) = (zoom_width(), 800, 0);
    let ok = m.invoke(set, std::ptr::null_mut(), &mut [&mut w2 as *mut i32 as P, &mut h2 as *mut i32 as P, &mut fullscreen as *mut u8 as P]).is_some();
    log!("adrenaline: picture: screen {w:?}x{h:?} -> {}x800 ({})", zoom_width(), if ok { "set" } else { "failed" });
}

/// A Unity object's name.
fn name_of(m: &mono::Mono, get_name: P, object: P) -> String {
    m.invoke(get_name, object, &mut [])
        .filter(|s| !s.is_null())
        .map(|s| unsafe {
            let header = 2 * size_of::<usize>();
            let len = mono::read::<i32>(s as *const u8, header).clamp(0, 64) as usize;
            String::from_utf16_lossy(&(0..len).map(|i| mono::read::<u16>(s as *const u8, header + 4 + 2 * i)).collect::<Vec<_>>())
        })
        .unwrap_or_default()
}

fn apply(full: bool) {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    let Some(m) = mono::mono() else { return };
    // `Camera`, `Skybox`: UnityEngine.CoreModule since Unity 2017.2, UnityEngine before (Unity 5)
    let mut core = m.image("UnityEngine.CoreModule");
    if core.is_null() {
        core = m.image("UnityEngine");
    }
    if core.is_null() {
        return;
    }
    let camera = m.class(core, "UnityEngine", "Camera");
    let skybox = m.class(core, "UnityEngine", "Skybox");
    let behaviour = m.class(core, "UnityEngine", "Behaviour");
    let resources = m.class(core, "UnityEngine", "Resources");
    let object = m.class(core, "UnityEngine", "Object");
    if camera.is_null() || skybox.is_null() || behaviour.is_null() || resources.is_null() || object.is_null() {
        return;
    }
    let find = m.method(resources, "FindObjectsOfTypeAll", 1);
    let get_flags = m.method(camera, "get_clearFlags", 0);
    let set_flags = m.method(camera, "set_clearFlags", 1);
    let set_rect = m.method(camera, "set_rect", 1);
    let get_display = m.method(camera, "get_targetDisplay", 0);
    let get_active = m.method(behaviour, "get_isActiveAndEnabled", 0);
    let set_enabled = m.method(behaviour, "set_enabled", 1);
    let get_name = m.method(object, "get_name", 0);
    if find.is_null() || get_flags.is_null() || set_flags.is_null() || set_enabled.is_null() {
        return;
    }
    if zoom() {
        set_resolution(m, core);
    }
    let (mut cameras, mut skyboxes, mut views) = (0, 0, 0);
    let Some(array) = m.invoke(find, std::ptr::null_mut(), &mut [m.type_object(camera)]).filter(|a| !a.is_null()) else { return };
    for c in unsafe { mono::array_items(array as *const u8) } {
        let c = c as P;
        if c.is_null() {
            continue;
        }
        if center() && !set_rect.is_null() && !get_display.is_null() && !get_name.is_null() && !get_active.is_null() {
            let display = m.invoke(get_display, c, &mut []).filter(|r| !r.is_null()).map(|r| unsafe { mono::read::<i32>(r as *const u8, mono::BOXED) });
            let active = m.invoke(get_active, c, &mut []).filter(|r| !r.is_null()).is_some_and(|r| unsafe { mono::read::<u8>(r as *const u8, mono::BOXED) } != 0);
            if display == Some(0) && active {
                let name = name_of(m, get_name, c);
                if name == "GameplayCamera" || name == "UICamera" {
                    // x, y, width, height: at 1280x800 the picture less its edges (a little of the neighbouring
                    // views shows there, behind the cabinet's bezel), else the middle half of 2560x800
                    let mut rect: [f32; 4] = if zoom() { [0.052, 0.0, 0.896, 0.996] } else { [0.25, 0.0, 0.5, 1.0] };
                    if m.invoke(set_rect, c, &mut [rect.as_mut_ptr() as P]).is_some() {
                        views += 1;
                    }
                }
            }
        }
        if full && sky() {
            let Some(flags) = m.invoke(get_flags, c, &mut []).filter(|f| !f.is_null()) else { continue };
            if unsafe { mono::read::<i32>(flags as *const u8, mono::BOXED) } == SOLID_COLOR {
                let mut value = SKYBOX;
                if m.invoke(set_flags, c, &mut [&mut value as *mut i32 as P]).is_some() {
                    cameras += 1;
                }
            }
        }
    }
    if full && sky() && scene_sky() {
        if let Some(array) = m.invoke(find, std::ptr::null_mut(), &mut [m.type_object(skybox)]).filter(|a| !a.is_null()) {
            for s in unsafe { mono::array_items(array as *const u8) } {
                let s = s as P;
                if s.is_null() {
                    continue;
                }
                let mut off: u8 = 0;
                if m.invoke(set_enabled, s, &mut [&mut off as *mut u8 as P]).is_some() {
                    skyboxes += 1;
                }
            }
        }
    }
    if (cameras > 0 || skyboxes > 0 || !LOGGED.swap(true, Ordering::Relaxed)) && cameras + skyboxes + views > 0 {
        log!("adrenaline: picture: {cameras} camera(s) cleared to the skybox, {skyboxes} scene skybox(es) on, {views} view(s) narrowed");
    }
}

/// The zoomed window's width: `WAL_ADRENALINE_ZOOM_WIDTH` (1280 to 2560, the player's view 1280 with that
/// much of the neighbouring views' scenery beside it), 1360 by default.
fn zoom_width() -> i32 {
    std::env::var("WAL_ADRENALINE_ZOOM_WIDTH").ok().and_then(|v| v.trim().parse::<i32>().ok()).map_or(1360, |w| w.clamp(1280, 2560))
}
