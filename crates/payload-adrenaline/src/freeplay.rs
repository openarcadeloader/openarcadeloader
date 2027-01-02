//! Free play (`WAL_ADRENALINE_FREEPLAY`, else the common `WAL_FREEPLAY`) of the games on
//! Adrenaline's Unity template (Tomb Raider, Crazy Tower, Snaky Tickets): the game's free mode
//! is its operator setting credits per game at 0 (`OperatorMenu.IsFreeGameMode`); set in the
//! loaded settings (off: 0 made 1), every second from a call of the game's main thread (Unity's
//! object search crashes the game from another thread).

use std::sync::Mutex;
use std::time::Instant;

use wal_payload_common::log;
use wal_payload_common::mono::{self, Mono};

/// The operator settings' credits per game: 0 with free play, 1 instead of 0 without.
pub fn set(m: &Mono, core: mono::P) {
    let Some(on) = wal_payload_common::free_play("WAL_ADRENALINE_FREEPLAY") else { return };
    let menu = m.class(m.image("Assembly-CSharp"), "", "OperatorMenu");
    if menu.is_null() {
        return;
    }
    let save = m.field(menu, "m_SaveInfo");
    if save.is_null() {
        return;
    }
    // the operator menu's object stays inactive until opened: not found by FindObjectOfType
    let find = m.method(m.class(core, "UnityEngine", "Resources"), "FindObjectsOfTypeAll", 1);
    let Some(array) = m.invoke(find, std::ptr::null_mut(), &mut [m.type_object(menu)]).filter(|a| !a.is_null()) else { return };
    if unsafe { mono::read::<usize>(array as *const u8, mono::ARRAY_DATA - size_of::<usize>()) } == 0 {
        return;
    }
    let menu = unsafe { mono::read::<usize>(array as *const u8, mono::ARRAY_DATA) } as *const u8;
    let save = unsafe { mono::read::<usize>(menu, m.offset(save)) } as *mut u8;
    if save.is_null() {
        return;
    }
    // OperatorMenuSaveInfo, nested in the operator menu's class: found from its object
    let credits = m.field(m.class_of(save.cast()), "m_CreditsPerGame");
    if credits.is_null() {
        return;
    }
    let offset = m.offset(credits);
    let was = unsafe { mono::read::<i32>(save, offset) };
    static SEEN: std::sync::Once = std::sync::Once::new();
    SEEN.call_once(|| log!("adrenaline: free play: credits per game is {was}"));
    let want = match (on, was) {
        (true, _) => 0,
        (false, 0) => 1,
        (false, n) => n,
    };
    if was != want {
        unsafe { mono::write::<i32>(save, offset, want) };
        log!("adrenaline: credits per game {was} -> {want} (free play {})", if on { "on" } else { "off" });
    }
}

/// Crazy Tower: [`frame`] at each `KaboomAdrioFxPlusFourFeeders.Update`, its manager's call of
/// the main thread. Its board polls come from a thread of its own, where Unity's object search
/// crashed the game during play. Set at the board's `InitLib`: the main thread, before that
/// thread starts.
#[cfg(target_pointer_width = "64")]
pub fn hook_board_update() {
    static HOOKED: std::sync::Once = std::sync::Once::new();
    extern "C" fn update(_board: mono::P) {
        frame();
    }
    let Some(m) = mono::mono() else { return };
    let image = m.image("Assembly-CSharp");
    let (board, menu) = (m.class(image, "", "KaboomAdrioFxPlusFourFeeders"), m.class(image, "", "OperatorMenu"));
    if board.is_null() || menu.is_null() || m.field(menu, "m_SaveInfo").is_null() {
        return;
    }
    HOOKED.call_once(|| {
        let ok = m.prefix(m.method(board, "Update", 0), update);
        log!("adrenaline: free play from the board's Update ({})", if ok { "ok" } else { "not hooked" });
    });
}

/// From a function the game's main thread calls every frame: [`set`] once a second.
pub fn frame() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_secs() < 1) {
            return;
        }
        *last = Some(Instant::now());
    }
    now();
}

/// From a function of the game's main thread: [`set`] now (Snaky Tickets: the operator
/// settings just loaded).
pub fn now() {
    let Some(m) = mono::mono() else { return };
    // `Resources`: UnityEngine.CoreModule since Unity 2017.2, UnityEngine before (Unity 5)
    let core = m.image("UnityEngine.CoreModule");
    set(m, if core.is_null() { m.image("UnityEngine") } else { core });
}
