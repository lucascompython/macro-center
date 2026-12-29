//! Stable physical key names use KeyboardEvent.code, never host-specific numbers.
use rdev::Key;

// rdev, project name, X11 keycode, macOS virtual key, Windows set-1 scan.
// 0xe0 marks extended Windows keys. A missing native code is unsupported.
type Position = (Key, &'static str, u16, Option<u16>, Option<u16>);
#[rustfmt::skip]
const KEYS: &[Position] = &[
    (Key::Escape, "physical:Escape", 9, Some(53), Some(0x1)),
    (Key::Num1, "physical:Digit1", 10, Some(18), Some(0x2)),
    (Key::Num2, "physical:Digit2", 11, Some(19), Some(0x3)),
    (Key::Num3, "physical:Digit3", 12, Some(20), Some(0x4)),
    (Key::Num4, "physical:Digit4", 13, Some(21), Some(0x5)),
    (Key::Num5, "physical:Digit5", 14, Some(23), Some(0x6)),
    (Key::Num6, "physical:Digit6", 15, Some(22), Some(0x7)),
    (Key::Num7, "physical:Digit7", 16, Some(26), Some(0x8)),
    (Key::Num8, "physical:Digit8", 17, Some(28), Some(0x9)),
    (Key::Num9, "physical:Digit9", 18, Some(25), Some(0xa)),
    (Key::Num0, "physical:Digit0", 19, Some(29), Some(0xb)),
    (Key::Minus, "physical:Minus", 20, Some(27), Some(0xc)),
    (Key::Equal, "physical:Equal", 21, Some(24), Some(0xd)),
    (Key::Backspace, "physical:Backspace", 22, Some(51), Some(0xe)),
    (Key::Tab, "physical:Tab", 23, Some(48), Some(0xf)),
    (Key::KeyQ, "physical:KeyQ", 24, Some(12), Some(0x10)),
    (Key::KeyW, "physical:KeyW", 25, Some(13), Some(0x11)),
    (Key::KeyE, "physical:KeyE", 26, Some(14), Some(0x12)),
    (Key::KeyR, "physical:KeyR", 27, Some(15), Some(0x13)),
    (Key::KeyT, "physical:KeyT", 28, Some(17), Some(0x14)),
    (Key::KeyY, "physical:KeyY", 29, Some(16), Some(0x15)),
    (Key::KeyU, "physical:KeyU", 30, Some(32), Some(0x16)),
    (Key::KeyI, "physical:KeyI", 31, Some(34), Some(0x17)),
    (Key::KeyO, "physical:KeyO", 32, Some(31), Some(0x18)),
    (Key::KeyP, "physical:KeyP", 33, Some(35), Some(0x19)),
    (Key::LeftBracket, "physical:BracketLeft", 34, Some(33), Some(0x1a)),
    (Key::RightBracket, "physical:BracketRight", 35, Some(30), Some(0x1b)),
    (Key::Return, "physical:Enter", 36, Some(36), Some(0x1c)),
    (Key::ControlLeft, "physical:ControlLeft", 37, Some(59), Some(0x1d)),
    (Key::KeyA, "physical:KeyA", 38, Some(0), Some(0x1e)),
    (Key::KeyS, "physical:KeyS", 39, Some(1), Some(0x1f)),
    (Key::KeyD, "physical:KeyD", 40, Some(2), Some(0x20)),
    (Key::KeyF, "physical:KeyF", 41, Some(3), Some(0x21)),
    (Key::KeyG, "physical:KeyG", 42, Some(5), Some(0x22)),
    (Key::KeyH, "physical:KeyH", 43, Some(4), Some(0x23)),
    (Key::KeyJ, "physical:KeyJ", 44, Some(38), Some(0x24)),
    (Key::KeyK, "physical:KeyK", 45, Some(40), Some(0x25)),
    (Key::KeyL, "physical:KeyL", 46, Some(37), Some(0x26)),
    (Key::SemiColon, "physical:Semicolon", 47, Some(41), Some(0x27)),
    (Key::Quote, "physical:Quote", 48, Some(39), Some(0x28)),
    (Key::BackQuote, "physical:Backquote", 49, Some(50), Some(0x29)),
    (Key::ShiftLeft, "physical:ShiftLeft", 50, Some(56), Some(0x2a)),
    (Key::BackSlash, "physical:Backslash", 51, Some(42), Some(0x2b)),
    (Key::KeyZ, "physical:KeyZ", 52, Some(6), Some(0x2c)),
    (Key::KeyX, "physical:KeyX", 53, Some(7), Some(0x2d)),
    (Key::KeyC, "physical:KeyC", 54, Some(8), Some(0x2e)),
    (Key::KeyV, "physical:KeyV", 55, Some(9), Some(0x2f)),
    (Key::KeyB, "physical:KeyB", 56, Some(11), Some(0x30)),
    (Key::KeyN, "physical:KeyN", 57, Some(45), Some(0x31)),
    (Key::KeyM, "physical:KeyM", 58, Some(46), Some(0x32)),
    (Key::Comma, "physical:Comma", 59, Some(43), Some(0x33)),
    (Key::Dot, "physical:Period", 60, Some(47), Some(0x34)),
    (Key::Slash, "physical:Slash", 61, Some(44), Some(0x35)),
    (Key::ShiftRight, "physical:ShiftRight", 62, Some(60), Some(0x36)),
    (Key::KpMultiply, "physical:NumpadMultiply", 63, Some(67), Some(0x37)),
    (Key::Alt, "physical:AltLeft", 64, Some(58), Some(0x38)),
    (Key::Space, "physical:Space", 65, Some(49), Some(0x39)),
    (Key::CapsLock, "physical:CapsLock", 66, Some(57), Some(0x3a)),
    (Key::F1, "physical:F1", 67, Some(122), Some(0x3b)),
    (Key::F2, "physical:F2", 68, Some(120), Some(0x3c)),
    (Key::F3, "physical:F3", 69, Some(99), Some(0x3d)),
    (Key::F4, "physical:F4", 70, Some(118), Some(0x3e)),
    (Key::F5, "physical:F5", 71, Some(96), Some(0x3f)),
    (Key::F6, "physical:F6", 72, Some(97), Some(0x40)),
    (Key::F7, "physical:F7", 73, Some(98), Some(0x41)),
    (Key::F8, "physical:F8", 74, Some(100), Some(0x42)),
    (Key::F9, "physical:F9", 75, Some(101), Some(0x43)),
    (Key::F10, "physical:F10", 76, Some(109), Some(0x44)),
    (Key::NumLock, "physical:NumLock", 77, Some(71), Some(0xe045)),
    (Key::ScrollLock, "physical:ScrollLock", 78, None, Some(0x46)),
    (Key::Kp7, "physical:Numpad7", 79, Some(89), Some(0x47)),
    (Key::Kp8, "physical:Numpad8", 80, Some(91), Some(0x48)),
    (Key::Kp9, "physical:Numpad9", 81, Some(92), Some(0x49)),
    (Key::KpMinus, "physical:NumpadSubtract", 82, Some(78), Some(0x4a)),
    (Key::Kp4, "physical:Numpad4", 83, Some(86), Some(0x4b)),
    (Key::Kp5, "physical:Numpad5", 84, Some(87), Some(0x4c)),
    (Key::Kp6, "physical:Numpad6", 85, Some(88), Some(0x4d)),
    (Key::KpPlus, "physical:NumpadAdd", 86, Some(69), Some(0x4e)),
    (Key::Kp1, "physical:Numpad1", 87, Some(83), Some(0x4f)),
    (Key::Kp2, "physical:Numpad2", 88, Some(84), Some(0x50)),
    (Key::Kp3, "physical:Numpad3", 89, Some(85), Some(0x51)),
    (Key::Kp0, "physical:Numpad0", 90, Some(82), Some(0x52)),
    (Key::KpDelete, "physical:NumpadDecimal", 91, Some(65), Some(0x53)),
    (Key::IntlBackslash, "physical:IntlBackslash", 94, Some(10), Some(0x56)),
    (Key::F11, "physical:F11", 95, Some(103), Some(0x57)),
    (Key::F12, "physical:F12", 96, Some(111), Some(0x58)),
    (Key::KpReturn, "physical:NumpadEnter", 104, Some(76), Some(0xe01c)),
    (Key::ControlRight, "physical:ControlRight", 105, Some(62), Some(0xe01d)),
    (Key::KpDivide, "physical:NumpadDivide", 106, Some(75), Some(0xe035)),
    (Key::PrintScreen, "physical:PrintScreen", 107, None, Some(0xe037)),
    (Key::AltGr, "physical:AltRight", 108, Some(61), Some(0xe038)),
    (Key::Home, "physical:Home", 110, Some(115), Some(0xe047)),
    (Key::UpArrow, "physical:ArrowUp", 111, Some(126), Some(0xe048)),
    (Key::PageUp, "physical:PageUp", 112, Some(116), Some(0xe049)),
    (Key::LeftArrow, "physical:ArrowLeft", 113, Some(123), Some(0xe04b)),
    (Key::RightArrow, "physical:ArrowRight", 114, Some(124), Some(0xe04d)),
    (Key::End, "physical:End", 115, Some(119), Some(0xe04f)),
    (Key::DownArrow, "physical:ArrowDown", 116, Some(125), Some(0xe050)),
    (Key::PageDown, "physical:PageDown", 117, Some(121), Some(0xe051)),
    (Key::Insert, "physical:Insert", 118, None, Some(0xe052)),
    (Key::Delete, "physical:Delete", 119, Some(117), Some(0xe053)),
    (Key::Pause, "physical:Pause", 127, None, None),
    (Key::MetaLeft, "physical:MetaLeft", 133, Some(55), Some(0xe05b)),
    (Key::MetaRight, "physical:MetaRight", 134, Some(54), Some(0xe05c)),
];

pub(crate) fn recorded_name(key: Key) -> Option<&'static str> {
    // The pinned rdev fork leaves X11 right Meta (134) unmapped.
    // Its Wayland table calls evdev 126 AltGr and leaves right Alt (100) unmapped.
    #[cfg(target_os = "linux")]
    let key = match key {
        Key::Unknown(134) => Key::MetaRight,
        Key::Unknown(100) if crate::capabilities::wayland() => Key::AltGr,
        Key::AltGr if crate::capabilities::wayland() => Key::MetaRight,
        other => other,
    };
    #[cfg(target_os = "macos")]
    if let Key::Unknown(code) = key {
        return KEYS
            .iter()
            .find(|row| row.3.map(u32::from) == Some(code))
            .map(|row| row.1);
    }
    if key == Key::Pause {
        return Some("Pause");
    }
    KEYS.iter().find(|row| row.0 == key).map(|row| row.1)
}

pub(crate) fn native_code(name: &str) -> Option<u16> {
    let row = KEYS.iter().find(|row| row.1 == name)?;
    if cfg!(target_os = "windows") {
        row.4
    } else if cfg!(target_os = "macos") {
        row.3
    } else {
        Some(row.2)
    }
}

// Enigo infers the extended flag from the virtual key, which collapses
// keypad Enter into Return and can turn keypad digits into navigation.
#[cfg(windows)]
pub(crate) fn emit(scan: u16, mode: crate::types::ActionMode) -> crate::error::Result<()> {
    use crate::{error::MacroCenterError, types::ActionMode};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let event = |up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: scan & 0xff,
                dwFlags: KEYEVENTF_SCANCODE
                    | if scan >> 8 == 0xe0 {
                        KEYEVENTF_EXTENDEDKEY
                    } else {
                        0
                    }
                    | if up { KEYEVENTF_KEYUP } else { 0 },
                ..Default::default()
            },
        },
    };
    let events = [event(false), event(true)];
    let batch = match mode {
        ActionMode::Click => &events[..],
        ActionMode::Press => &events[..1],
        ActionMode::Release => &events[1..],
    };
    // SAFETY: batch contains count initialized INPUT records for the entire call.
    let count = batch.len() as u32;
    let sent = unsafe { SendInput(count, batch.as_ptr(), size_of::<INPUT>() as i32) };
    if sent != count {
        let error = std::io::Error::last_os_error();
        if sent == 1 {
            // SAFETY: the second record is the matching release for a partial click.
            unsafe {
                SendInput(1, &events[1], size_of::<INPUT>() as i32);
            }
        }
        return Err(MacroCenterError::InputError(error.to_string()));
    }
    Ok(())
}

#[cfg(any(windows, test))]
pub(crate) fn from_scan(scan: u16, extended: bool) -> Option<Key> {
    let code = if extended { scan | 0xe000 } else { scan };
    KEYS.iter().find(|row| row.4 == Some(code)).map(|row| row.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn native_positions_do_not_alias() {
        let mut names = HashSet::new();
        let mut x11 = HashSet::new();
        let mut mac = HashSet::new();
        let mut windows = HashSet::new();
        for &(key, name, x, m, w) in KEYS {
            assert!(names.insert(name), "{name}");
            assert!(x11.insert(x), "{name}");
            if let Some(code) = m {
                assert!(mac.insert(code), "{name}");
            }
            if let Some(code) = w {
                assert!(windows.insert(code), "{name}");
                assert_eq!(from_scan(code & 255, code > 255), Some(key));
            }
        }
        assert_eq!(from_scan(28, true), Some(Key::KpReturn));
        assert_eq!(from_scan(28, false), Some(Key::Return));
        assert_eq!(from_scan(79, true), Some(Key::End));
        assert_eq!(from_scan(79, false), Some(Key::Kp1));
    }
}
