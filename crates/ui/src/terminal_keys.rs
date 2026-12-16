//! Translating gpui keystrokes into the bytes a terminal program expects.
use gpui_kit::Keystroke;
use terminal::{Modes, MouseMode};

/// Bytes to send for a keystroke, or `None` if it is not a terminal key (e.g. Super combos).
pub fn keystroke_bytes(k: &Keystroke, modes: Modes) -> Option<Vec<u8>> {
    let m = k.modifiers;
    if m.platform {
        return None;
    }
    // xterm modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let param = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let modified = param > 1;
    let csi = |fin: char| -> Vec<u8> {
        if modified {
            format!("\x1b[1;{param}{fin}").into_bytes()
        } else if modes.application_cursor {
            format!("\x1bO{fin}").into_bytes()
        } else {
            format!("\x1b[{fin}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modified {
            format!("\x1b[{n};{param}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let esc_prefixed = |mut bytes: Vec<u8>| -> Vec<u8> {
        if m.alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };

    match k.key.as_str() {
        "enter" => return Some(esc_prefixed(b"\r".to_vec())),
        "tab" => {
            return Some(if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                esc_prefixed(b"\t".to_vec())
            })
        }
        "escape" => return Some(b"\x1b".to_vec()),
        "backspace" => {
            return Some(esc_prefixed(if m.control {
                vec![0x08]
            } else {
                vec![0x7f]
            }))
        }
        "delete" => return Some(tilde(3)),
        "insert" => return Some(tilde(2)),
        "pageup" => return Some(tilde(5)),
        "pagedown" => return Some(tilde(6)),
        "up" => return Some(csi('A')),
        "down" => return Some(csi('B')),
        "right" => return Some(csi('C')),
        "left" => return Some(csi('D')),
        "home" => return Some(csi('H')),
        "end" => return Some(csi('F')),
        "space" if m.control => return Some(esc_prefixed(vec![0])),
        "f1" => return Some(fkey_ss3('P', modified, param)),
        "f2" => return Some(fkey_ss3('Q', modified, param)),
        "f3" => return Some(fkey_ss3('R', modified, param)),
        "f4" => return Some(fkey_ss3('S', modified, param)),
        "f5" => return Some(tilde(15)),
        "f6" => return Some(tilde(17)),
        "f7" => return Some(tilde(18)),
        "f8" => return Some(tilde(19)),
        "f9" => return Some(tilde(20)),
        "f10" => return Some(tilde(21)),
        "f11" => return Some(tilde(23)),
        "f12" => return Some(tilde(24)),
        _ => {}
    }

    // Control characters.
    if m.control {
        let c = k
            .key
            .chars()
            .next()
            .filter(|_| k.key.chars().count() == 1)?;
        let byte = match c.to_ascii_lowercase() {
            'a'..='z' => c.to_ascii_lowercase() as u8 - b'a' + 1,
            '@' | '2' => 0,
            '[' | '3' => 0x1b,
            '\\' | '4' => 0x1c,
            ']' | '5' => 0x1d,
            '^' | '6' => 0x1e,
            '_' | '/' | '7' => 0x1f,
            _ => return None,
        };
        return Some(esc_prefixed(vec![byte]));
    }

    // Printable text (already accounts for shift and layout).
    let text = k.key_char.as_deref().filter(|t| !t.is_empty())?;
    Some(esc_prefixed(text.as_bytes().to_vec()))
}

fn fkey_ss3(fin: char, modified: bool, param: u8) -> Vec<u8> {
    if modified {
        format!("\x1b[1;{param}{fin}").into_bytes()
    } else {
        format!("\x1bO{fin}").into_bytes()
    }
}

/// What happened with the mouse, for reporting to a program that asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    /// A button went down (0 = left, 1 = middle, 2 = right).
    Press(u8),
    /// A button was released.
    Release(u8),
    /// The pointer moved; `Some(button)` while one is held.
    Motion(Option<u8>),
    WheelUp,
    WheelDown,
}

/// The escape sequence that reports `event` at `cell` (row, column; 0-based) to the
/// program, or `None` if its mouse mode does not want it (or the position cannot be
/// encoded). `mods` are the held modifiers as (shift, alt, control).
pub fn mouse_bytes(
    event: MouseEvent,
    cell: (u16, u16),
    mods: (bool, bool, bool),
    modes: Modes,
) -> Option<Vec<u8>> {
    use MouseEvent::*;
    let wants = match (modes.mouse, event) {
        (MouseMode::Off, _) => false,
        (_, Press(_) | WheelUp | WheelDown) => true,
        (MouseMode::Press, _) => false,
        (_, Release(_)) => true,
        (MouseMode::PressRelease, Motion(_)) => false,
        (MouseMode::ButtonMotion, Motion(b)) => b.is_some(),
        (MouseMode::AnyMotion, Motion(_)) => true,
    };
    if !wants {
        return None;
    }
    let (base, release) = match event {
        Press(b) => (b, false),
        Release(b) => (b, true),
        Motion(b) => (b.unwrap_or(3), false),
        WheelUp => (64, false),
        WheelDown => (65, false),
    };
    let mut code =
        u32::from(base) + 4 * u32::from(mods.0) + 8 * u32::from(mods.1) + 16 * u32::from(mods.2);
    if matches!(event, Motion(_)) {
        code += 32;
    }
    let (row, col) = (u32::from(cell.0) + 1, u32::from(cell.1) + 1);
    if modes.mouse_sgr {
        let end = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{col};{row}{end}").into_bytes());
    }
    // Classic encoding: a release is reported as button 3, and coordinates are one byte.
    let limit = if modes.mouse_utf8 { 95 } else { 223 };
    if col > limit || row > limit {
        return None;
    }
    let code = if release {
        3 + (code - u32::from(base))
    } else {
        code
    };
    Some(vec![
        0x1b,
        b'[',
        b'M',
        (32 + code) as u8,
        (32 + col) as u8,
        (32 + row) as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Modifiers;

    fn mouse_modes(mouse: MouseMode, sgr: bool) -> Modes {
        Modes {
            mouse,
            mouse_sgr: sgr,
            ..Modes::default()
        }
    }

    #[core::prelude::v1::test]
    fn mouse_reports_follow_the_requested_mode() {
        use MouseEvent::*;
        let none = (false, false, false);
        let off = mouse_modes(MouseMode::Off, true);
        assert_eq!(mouse_bytes(Press(0), (0, 0), none, off), None);
        // SGR: 1-based column;row, 'M' down / 'm' up, release keeps the button.
        let sgr = mouse_modes(MouseMode::PressRelease, true);
        assert_eq!(
            mouse_bytes(Press(0), (4, 9), none, sgr).unwrap(),
            b"\x1b[<0;10;5M"
        );
        assert_eq!(
            mouse_bytes(Release(0), (4, 9), none, sgr).unwrap(),
            b"\x1b[<0;10;5m"
        );
        assert_eq!(
            mouse_bytes(Motion(Some(0)), (0, 0), none, sgr),
            None,
            "no motion in this mode"
        );
        assert_eq!(
            mouse_bytes(WheelUp, (0, 0), none, sgr).unwrap(),
            b"\x1b[<64;1;1M"
        );
        assert_eq!(
            mouse_bytes(WheelDown, (0, 0), none, sgr).unwrap(),
            b"\x1b[<65;1;1M"
        );
        // Modifiers and motion add to the button code.
        let any = mouse_modes(MouseMode::AnyMotion, true);
        assert_eq!(
            mouse_bytes(Motion(None), (0, 0), (false, false, true), any).unwrap(),
            b"\x1b[<51;1;1M"
        );
        let drag = mouse_modes(MouseMode::ButtonMotion, true);
        assert_eq!(mouse_bytes(Motion(None), (0, 0), none, drag), None);
        assert_eq!(
            mouse_bytes(Motion(Some(0)), (0, 0), none, drag).unwrap(),
            b"\x1b[<32;1;1M"
        );
        // X10 only reports presses.
        let x10 = mouse_modes(MouseMode::Press, true);
        assert_eq!(mouse_bytes(Release(0), (0, 0), none, x10), None);
    }

    #[core::prelude::v1::test]
    fn classic_mouse_encoding_is_bytes_with_an_offset() {
        use MouseEvent::*;
        let none = (false, false, false);
        let m = mouse_modes(MouseMode::PressRelease, false);
        assert_eq!(
            mouse_bytes(Press(0), (0, 0), none, m).unwrap(),
            vec![0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            mouse_bytes(Release(2), (1, 2), none, m).unwrap(),
            vec![0x1b, b'[', b'M', 35, 35, 34],
            "a release is button 3"
        );
        assert_eq!(
            mouse_bytes(Press(0), (0, 300), none, m),
            None,
            "column too large to encode"
        );
    }

    fn ks(key: &str, text: Option<&str>, mods: Modifiers) -> Keystroke {
        Keystroke {
            modifiers: mods,
            key: key.to_string(),
            key_char: text.map(str::to_string),
        }
    }
    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Default::default()
        }
    }
    fn alt() -> Modifiers {
        Modifiers {
            alt: true,
            ..Default::default()
        }
    }
    fn bytes(k: &Keystroke) -> Vec<u8> {
        keystroke_bytes(k, Modes::default()).unwrap()
    }

    #[core::prelude::v1::test]
    fn printable_and_named_keys() {
        assert_eq!(bytes(&ks("a", Some("a"), Default::default())), b"a");
        assert_eq!(
            bytes(&ks(
                "a",
                Some("A"),
                Modifiers {
                    shift: true,
                    ..Default::default()
                }
            )),
            b"A"
        );
        assert_eq!(bytes(&ks("space", Some(" "), Default::default())), b" ");
        assert_eq!(bytes(&ks("enter", None, Default::default())), b"\r");
        assert_eq!(bytes(&ks("tab", None, Default::default())), b"\t");
        assert_eq!(
            bytes(&ks(
                "tab",
                None,
                Modifiers {
                    shift: true,
                    ..Default::default()
                }
            )),
            b"\x1b[Z"
        );
        assert_eq!(bytes(&ks("backspace", None, Default::default())), b"\x7f");
        assert_eq!(bytes(&ks("escape", None, Default::default())), b"\x1b");
        assert_eq!(bytes(&ks("delete", None, Default::default())), b"\x1b[3~");
        assert_eq!(bytes(&ks("pageup", None, Default::default())), b"\x1b[5~");
        assert_eq!(
            bytes(&ks("é", Some("é"), Default::default())),
            "é".as_bytes()
        );
    }

    #[core::prelude::v1::test]
    fn control_and_alt() {
        assert_eq!(bytes(&ks("c", Some("c"), ctrl())), [3]);
        assert_eq!(bytes(&ks("d", None, ctrl())), [4]);
        assert_eq!(bytes(&ks("w", None, ctrl())), [0x17]);
        assert_eq!(bytes(&ks("[", None, ctrl())), [0x1b]);
        assert_eq!(bytes(&ks("space", Some(" "), ctrl())), [0]);
        assert_eq!(bytes(&ks("b", Some("b"), alt())), b"\x1bb");
        assert_eq!(bytes(&ks("backspace", None, alt())), b"\x1b\x7f");
        assert!(keystroke_bytes(&ks("1", None, ctrl()), Modes::default()).is_none());
    }

    #[core::prelude::v1::test]
    fn arrows_follow_application_cursor_mode_and_modifiers() {
        let up = ks("up", None, Default::default());
        assert_eq!(bytes(&up), b"\x1b[A");
        let app = Modes {
            application_cursor: true,
            ..Default::default()
        };
        assert_eq!(keystroke_bytes(&up, app).unwrap(), b"\x1bOA");
        assert_eq!(bytes(&ks("left", None, ctrl())), b"\x1b[1;5D");
        assert_eq!(bytes(&ks("right", None, alt())), b"\x1b[1;3C");
        assert_eq!(bytes(&ks("home", None, Default::default())), b"\x1b[H");
        assert_eq!(bytes(&ks("f1", None, Default::default())), b"\x1bOP");
        assert_eq!(bytes(&ks("f5", None, Default::default())), b"\x1b[15~");
    }

    #[core::prelude::v1::test]
    fn super_combos_and_unknown_keys_are_not_terminal_input() {
        let sup = Modifiers {
            platform: true,
            ..Default::default()
        };
        assert!(keystroke_bytes(&ks("c", Some("c"), sup), Modes::default()).is_none());
        assert!(
            keystroke_bytes(&ks("shift", None, Default::default()), Modes::default()).is_none()
        );
    }
}
