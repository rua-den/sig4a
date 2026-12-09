//! Keyboard mapping: egui key events to the byte sequences a terminal application expects.

use egui::{Key, Modifiers};

/// xterm modifier parameter (`1 + shift + 2*alt + 4*ctrl`), or `None` when no modifier is held.
fn modifier_param(m: Modifiers) -> Option<u8> {
    let v = u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    (v != 0).then_some(1 + v)
}

/// `ESC [ <final>` / `ESC O <final>` (cursor keys), with the xterm modifier form `ESC [ 1 ; m <final>`.
fn cursor_seq(final_byte: char, m: Modifiers, app_cursor: bool) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[1;{p}{final_byte}").into_bytes(),
        None if app_cursor => format!("\x1bO{final_byte}").into_bytes(),
        None => format!("\x1b[{final_byte}").into_bytes(),
    }
}

/// `ESC [ <n> ~` style sequences (PageUp, Delete, F5..), with optional modifier parameter.
fn tilde_seq(n: u8, m: Modifiers) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[{n};{p}~").into_bytes(),
        None => format!("\x1b[{n}~").into_bytes(),
    }
}

/// F1..F4 use SS3 (`ESC O P`..); with modifiers the CSI form `ESC [ 1 ; m P` is used.
fn ss3_seq(final_byte: char, m: Modifiers) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[1;{p}{final_byte}").into_bytes(),
        None => format!("\x1bO{final_byte}").into_bytes(),
    }
}

/// Control code for Ctrl+letter (`0x01`..`0x1A`) and the few punctuation combos.
fn ctrl_code(key: Key) -> Option<u8> {
    const LETTERS: [Key; 26] = [
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::V,
        Key::W,
        Key::X,
        Key::Y,
        Key::Z,
    ];
    if let Some(i) = LETTERS.iter().position(|k| *k == key) {
        return Some(i as u8 + 1);
    }
    match key {
        Key::Space | Key::Num2 => Some(0x00),
        Key::OpenBracket => Some(0x1b),
        Key::Backslash => Some(0x1c),
        Key::CloseBracket => Some(0x1d),
        Key::Num6 => Some(0x1e),
        Key::Minus => Some(0x1f),
        _ => None,
    }
}

fn function_key(key: Key, m: Modifiers) -> Option<Vec<u8>> {
    Some(match key {
        Key::F1 => ss3_seq('P', m),
        Key::F2 => ss3_seq('Q', m),
        Key::F3 => ss3_seq('R', m),
        Key::F4 => ss3_seq('S', m),
        Key::F5 => tilde_seq(15, m),
        Key::F6 => tilde_seq(17, m),
        Key::F7 => tilde_seq(18, m),
        Key::F8 => tilde_seq(19, m),
        Key::F9 => tilde_seq(20, m),
        Key::F10 => tilde_seq(21, m),
        Key::F11 => tilde_seq(23, m),
        Key::F12 => tilde_seq(24, m),
        _ => return None,
    })
}

/// Maps a pressed key plus modifiers to the bytes to send to the PTY.
///
/// Printable characters are NOT handled here (they arrive as `egui::Event::Text`); this covers
/// special keys and Ctrl+letter control codes. `app_cursor` selects the application cursor key
/// mode (`ESC O A` instead of `ESC [ A`). Returns `None` for keys with no terminal meaning.
pub fn encode_key(key: Key, mods: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    match key {
        Key::Enter => Some(if mods.alt || mods.shift {
            b"\x1b\r".to_vec()
        } else {
            b"\r".to_vec()
        }),
        Key::Backspace => Some(if mods.ctrl {
            vec![0x08]
        } else if mods.alt {
            vec![0x1b, 0x7f]
        } else {
            vec![0x7f]
        }),
        Key::Tab => Some(if mods.shift {
            b"\x1b[Z".to_vec()
        } else {
            b"\t".to_vec()
        }),
        Key::Escape => Some(vec![0x1b]),
        Key::ArrowUp => Some(cursor_seq('A', mods, app_cursor)),
        Key::ArrowDown => Some(cursor_seq('B', mods, app_cursor)),
        Key::ArrowRight => Some(cursor_seq('C', mods, app_cursor)),
        Key::ArrowLeft => Some(cursor_seq('D', mods, app_cursor)),
        Key::Home => Some(cursor_seq('H', mods, app_cursor)),
        Key::End => Some(cursor_seq('F', mods, app_cursor)),
        Key::PageUp => Some(tilde_seq(5, mods)),
        Key::PageDown => Some(tilde_seq(6, mods)),
        Key::Insert => Some(tilde_seq(2, mods)),
        Key::Delete => Some(tilde_seq(3, mods)),
        Key::F1
        | Key::F2
        | Key::F3
        | Key::F4
        | Key::F5
        | Key::F6
        | Key::F7
        | Key::F8
        | Key::F9
        | Key::F10
        | Key::F11
        | Key::F12 => function_key(key, mods),
        _ if mods.ctrl && !mods.alt => ctrl_code(key).map(|c| vec![c]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn enc(key: Key, mods: Modifiers) -> Option<Vec<u8>> {
        encode_key(key, mods, false)
    }

    #[test]
    fn basic_keys() {
        assert_eq!(enc(Key::Enter, NONE).unwrap(), b"\r");
        assert_eq!(enc(Key::Backspace, NONE).unwrap(), [0x7f]);
        assert_eq!(enc(Key::Tab, NONE).unwrap(), b"\t");
        assert_eq!(enc(Key::Tab, Modifiers::SHIFT).unwrap(), b"\x1b[Z");
        assert_eq!(enc(Key::Escape, NONE).unwrap(), [0x1b]);
        assert_eq!(enc(Key::Enter, Modifiers::SHIFT).unwrap(), b"\x1b\r");
    }

    #[test]
    fn navigation_keys() {
        assert_eq!(enc(Key::ArrowUp, NONE).unwrap(), b"\x1b[A");
        assert_eq!(enc(Key::ArrowLeft, NONE).unwrap(), b"\x1b[D");
        assert_eq!(encode_key(Key::ArrowUp, NONE, true).unwrap(), b"\x1bOA");
        assert_eq!(enc(Key::Home, NONE).unwrap(), b"\x1b[H");
        assert_eq!(enc(Key::End, NONE).unwrap(), b"\x1b[F");
        assert_eq!(enc(Key::PageUp, NONE).unwrap(), b"\x1b[5~");
        assert_eq!(enc(Key::PageDown, NONE).unwrap(), b"\x1b[6~");
        assert_eq!(enc(Key::Delete, NONE).unwrap(), b"\x1b[3~");
        assert_eq!(enc(Key::ArrowRight, Modifiers::CTRL).unwrap(), b"\x1b[1;5C");
        assert_eq!(enc(Key::Delete, Modifiers::SHIFT).unwrap(), b"\x1b[3;2~");
    }

    #[test]
    fn function_keys() {
        assert_eq!(enc(Key::F1, NONE).unwrap(), b"\x1bOP");
        assert_eq!(enc(Key::F4, NONE).unwrap(), b"\x1bOS");
        assert_eq!(enc(Key::F5, NONE).unwrap(), b"\x1b[15~");
        assert_eq!(enc(Key::F12, NONE).unwrap(), b"\x1b[24~");
        assert_eq!(enc(Key::F2, Modifiers::SHIFT).unwrap(), b"\x1b[1;2Q");
    }

    #[test]
    fn ctrl_letters() {
        assert_eq!(enc(Key::C, Modifiers::CTRL).unwrap(), [0x03]);
        assert_eq!(enc(Key::A, Modifiers::CTRL).unwrap(), [0x01]);
        assert_eq!(enc(Key::Z, Modifiers::CTRL).unwrap(), [0x1a]);
        assert_eq!(enc(Key::OpenBracket, Modifiers::CTRL).unwrap(), [0x1b]);
        assert_eq!(enc(Key::Space, Modifiers::CTRL).unwrap(), [0x00]);
    }

    #[test]
    fn plain_letters_are_left_to_text_events() {
        assert!(enc(Key::A, NONE).is_none());
        assert!(enc(Key::Num1, NONE).is_none());
    }
}
