//! `WAL_NESICA_KEYBOARD=1`: the PC keyboard the game reads through DirectInput is filled from the
//! players' virtual sticks. Chaos Breaker, Dark Awake... take their input from the system
//! keyboard device (`GUID_SysKeyboard`, buffered `GetDeviceData`) and never poll the I/O
//! driver after its start: on Windows nothing carried the launcher's sticks (pad, coin, start)
//! to that device. The game's own keys are not known, so each action presses the usual arcade /
//! PC keys of its kind together (the arrows and WASD, Z X C V and J K L ;, Ctrl Alt Space,
//! Enter and 1 for start, 5 for the coin; player 2 on the numeric keypad). Needs
//! `WAL_DINPUT_DISABLE=1` (the fake DirectInput the keyboard is installed in).

use wal_payload_common::{dinput, input, log};
use wal_protocol::button;

// DirectInput scan codes (DIK_*)
const P1: &[(u32, &[u8])] = &[
    (button::UP, &[0xC8, 0x11]),
    (button::DOWN, &[0xD0, 0x1F]),
    (button::LEFT, &[0xCB, 0x1E]),
    (button::RIGHT, &[0xCD, 0x20]),
    (button::B1, &[0x2C, 0x24, 0x1D]),
    (button::B2, &[0x2D, 0x25, 0x38]),
    (button::B3, &[0x2E, 0x26, 0x39]),
    (button::B4, &[0x2F, 0x27]),
    (button::START, &[0x1C, 0x02]),
    (button::COIN, &[0x06]),
    (button::SERVICE, &[0x3B]),
    (button::TEST, &[0x3C]),
];
const P2: &[(u32, &[u8])] = &[
    (button::UP, &[0x48]),
    (button::DOWN, &[0x50]),
    (button::LEFT, &[0x4B]),
    (button::RIGHT, &[0x4D]),
    (button::B1, &[0x52]),
    (button::B2, &[0x4F]),
    (button::B3, &[0x51]),
    (button::B4, &[0x53]),
    (button::START, &[0x9C, 0x03]),
    (button::COIN, &[0x07]),
];

fn keyboard(keys: &mut [u8; 256]) {
    for (player, table) in [P1, P2].into_iter().enumerate() {
        let stick = input(player);
        for (mask, codes) in table {
            if stick.pressed(*mask) {
                for &c in *codes {
                    keys[c as usize] = 0x80;
                }
            }
        }
    }
}

pub(crate) fn init() {
    if !std::env::var("WAL_NESICA_KEYBOARD").is_ok_and(|v| v.trim() == "1") {
        return;
    }
    dinput::set_keyboard(keyboard);
    dinput::buffered_keyboard();
    log!("keyboard: the DirectInput keyboard follows the virtual sticks");
}
