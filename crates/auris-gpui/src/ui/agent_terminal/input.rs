//! Keyboard, paste, and mouse-wheel encoding for the embedded terminal emulator.
//!
//! Only non-character / control keys are converted in `on_key_down`; plain printable characters
//! and IME compositions flow through GPUI's `EntityInputHandler` so Japanese/CJK input works
//! identically on Windows and macOS without duplicate keystrokes.

use alacritty_terminal::term::TermMode;
use gpui::Keystroke;

/// Converts a non-character or modified [`Keystroke`] into terminal escape bytes.
///
/// Returns `None` for plain printable character presses so GPUI routes them through
/// `EntityInputHandler::replace_text_in_range` / IME composition instead.
pub(crate) fn non_text_keystroke_to_bytes(
    keystroke: &Keystroke,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let key = keystroke.key.as_str();
    let ctrl = keystroke.modifiers.control;
    let alt = keystroke.modifiers.alt;
    let shift = keystroke.modifiers.shift;
    let platform = keystroke.modifiers.platform;

    // Leave macOS Command shortcuts to GPUI / window menus rather than forwarding to the PTY.
    if platform {
        return None;
    }

    // Ctrl + key combinations (ASCII C0 controls + modified navigation).
    if ctrl
        && !alt
        && let Some(bytes) = ctrl_key_bytes(key, shift)
    {
        return Some(bytes);
    }

    // Modified or plain special keys.
    let modifier_code = xterm_modifier_code(shift, alt, ctrl);
    let app_cursor = mode.contains(TermMode::APP_CURSOR);

    let seq: Option<Vec<u8>> = match key {
        "enter" => {
            if alt && !ctrl {
                Some(b"\x1b\r".to_vec())
            } else if shift && !ctrl && !alt {
                // Newline insertion in modern TUIs (CSI u Shift+Enter).
                Some(b"\x1b[13;2u".to_vec())
            } else {
                Some(b"\r".to_vec())
            }
        }
        "tab" => {
            if shift {
                Some(b"\x1b[Z".to_vec())
            } else {
                Some(b"\t".to_vec())
            }
        }
        "escape" => Some(b"\x1b".to_vec()),
        "backspace" => {
            if alt {
                Some(b"\x1b\x7f".to_vec())
            } else if ctrl {
                Some(b"\x08".to_vec())
            } else {
                Some(b"\x7f".to_vec())
            }
        }
        "delete" => Some(csi_tilde(3, modifier_code)),
        "insert" => Some(csi_tilde(2, modifier_code)),
        "pageup" => Some(csi_tilde(5, modifier_code)),
        "pagedown" => Some(csi_tilde(6, modifier_code)),
        "up" => Some(cursor_key('A', modifier_code, app_cursor)),
        "down" => Some(cursor_key('B', modifier_code, app_cursor)),
        "right" => Some(cursor_key('C', modifier_code, app_cursor)),
        "left" => Some(cursor_key('D', modifier_code, app_cursor)),
        "home" => Some(cursor_key('H', modifier_code, app_cursor)),
        "end" => Some(cursor_key('F', modifier_code, app_cursor)),
        "f1" => Some(ss3_or_csi('P', modifier_code)),
        "f2" => Some(ss3_or_csi('Q', modifier_code)),
        "f3" => Some(ss3_or_csi('R', modifier_code)),
        "f4" => Some(ss3_or_csi('S', modifier_code)),
        "f5" => Some(csi_tilde(15, modifier_code)),
        "f6" => Some(csi_tilde(17, modifier_code)),
        "f7" => Some(csi_tilde(18, modifier_code)),
        "f8" => Some(csi_tilde(19, modifier_code)),
        "f9" => Some(csi_tilde(20, modifier_code)),
        "f10" => Some(csi_tilde(21, modifier_code)),
        "f11" => Some(csi_tilde(23, modifier_code)),
        "f12" => Some(csi_tilde(24, modifier_code)),
        _ => None,
    };
    if seq.is_some() {
        return seq;
    }

    // Alt + ASCII printable key (ESC prefix).
    if alt && !ctrl {
        let ch = keystroke
            .key_char
            .as_deref()
            .filter(|s| s.chars().count() == 1)
            .or_else(|| (key.chars().count() == 1).then_some(key));
        if let Some(s) = ch {
            let mut bytes = Vec::with_capacity(1 + s.len());
            bytes.push(0x1b);
            bytes.extend_from_slice(s.as_bytes());
            return Some(bytes);
        }
    }

    None
}

/// Encodes clipboard text for pasting into the PTY, honoring bracketed paste mode.
pub(crate) fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        let mut out = Vec::with_capacity(normalized.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(normalized.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        normalized.into_bytes()
    }
}

/// Encodes a mouse wheel tick as an SGR or X10 escape sequence when the running TUI requested
/// mouse reporting, returning `None` when the terminal emulator should scroll its own scrollback.
pub(crate) fn mouse_wheel_bytes(
    col_zero_based: usize,
    row_zero_based: usize,
    scroll_up: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    let button = if scroll_up { 64 } else { 65 };
    let col = col_zero_based + 1;
    let row = row_zero_based + 1;
    if mode.contains(TermMode::SGR_MOUSE) {
        Some(format!("\x1b[<{button};{col};{row}M").into_bytes())
    } else if col <= 223 && row <= 223 {
        Some(vec![
            0x1b,
            b'[',
            b'M',
            (button + 32) as u8,
            (col + 32) as u8,
            (row + 32) as u8,
        ])
    } else {
        None
    }
}

/// Quotes a local file path for pasting into a CLI agent prompt without breaking on spaces.
pub(crate) fn format_dropped_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    if raw.chars().any(char::is_whitespace) {
        format!("\"{raw}\"")
    } else {
        raw.into_owned()
    }
}

fn ctrl_key_bytes(key: &str, shift: bool) -> Option<Vec<u8>> {
    if key == "space" || key == " " || key == "@" {
        return Some(vec![0x00]);
    }
    if key.len() == 1 {
        let b = key.as_bytes()[0].to_ascii_lowercase();
        if b.is_ascii_lowercase() && !shift {
            return Some(vec![b - b'a' + 1]);
        }
        return match b {
            b'[' => Some(vec![0x1b]),
            b'\\' => Some(vec![0x1c]),
            b']' => Some(vec![0x1d]),
            b'^' | b'6' => Some(vec![0x1e]),
            b'_' | b'-' | b'/' => Some(vec![0x1f]),
            _ => None,
        };
    }
    None
}

fn xterm_modifier_code(shift: bool, alt: bool, ctrl: bool) -> u8 {
    let mut code = 1u8;
    if shift {
        code += 1;
    }
    if alt {
        code += 2;
    }
    if ctrl {
        code += 4;
    }
    code
}

fn cursor_key(final_char: char, modifier: u8, app_cursor: bool) -> Vec<u8> {
    if modifier > 1 {
        format!("\x1b[1;{modifier}{final_char}").into_bytes()
    } else if app_cursor {
        format!("\x1bO{final_char}").into_bytes()
    } else {
        format!("\x1b[{final_char}").into_bytes()
    }
}

fn ss3_or_csi(final_char: char, modifier: u8) -> Vec<u8> {
    if modifier > 1 {
        format!("\x1b[1;{modifier}{final_char}").into_bytes()
    } else {
        format!("\x1bO{final_char}").into_bytes()
    }
}

fn csi_tilde(code: u8, modifier: u8) -> Vec<u8> {
    if modifier > 1 {
        format!("\x1b[{code};{modifier}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_characters_are_deferred_to_entity_input_handler() {
        let ks = Keystroke::parse("a").unwrap();
        assert_eq!(non_text_keystroke_to_bytes(&ks, TermMode::empty()), None);
        let space = Keystroke::parse("space").unwrap();
        assert_eq!(non_text_keystroke_to_bytes(&space, TermMode::empty()), None);
    }

    #[test]
    fn control_and_navigation_keys_encode_standard_sequences() {
        let ctrl_c = Keystroke::parse("ctrl-c").unwrap();
        assert_eq!(
            non_text_keystroke_to_bytes(&ctrl_c, TermMode::empty()),
            Some(vec![0x03])
        );
        let up = Keystroke::parse("up").unwrap();
        assert_eq!(
            non_text_keystroke_to_bytes(&up, TermMode::empty()),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            non_text_keystroke_to_bytes(&up, TermMode::APP_CURSOR),
            Some(b"\x1bOA".to_vec())
        );
        let backtab = Keystroke::parse("shift-tab").unwrap();
        assert_eq!(
            non_text_keystroke_to_bytes(&backtab, TermMode::empty()),
            Some(b"\x1b[Z".to_vec())
        );
    }

    #[test]
    fn paste_wraps_in_bracketed_paste_when_enabled() {
        assert_eq!(paste_bytes("a\r\nb", TermMode::empty()), b"a\rb".to_vec());
        assert_eq!(
            paste_bytes("a\nb", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\rb\x1b[201~".to_vec()
        );
    }
}
