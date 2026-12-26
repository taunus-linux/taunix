//! `tdt type`, device side: type a text into whatever has the keyboard focus, through a virtual
//! keyboard.
//!
//! The keymap is made for the text: every different character gets a key of its own whose symbol is
//! that character, so any text comes out right whatever the device's layout is, and no modifier is
//! needed. Only newline (Return) and tab (Tab) are real keys. Nothing is logged: the text can be a
//! secret.
use crate::control::device::memfd;
use crate::wl::{millis, Wl};
use std::os::fd::AsFd;
use std::time::Duration;

const XKB_V1: u32 = 1;
/// evdev key codes 1..=MAX_KEYS (xkb code = evdev + 8, up to 255)
const MAX_KEYS: usize = 200;
/// A text this long is a mistake, not a password.
pub const MAX_CHARS: usize = 4096;
/// Between key events: fast enough to type a long key, slow enough for every toolkit to keep up.
const GAP: Duration = Duration::from_millis(8);

/// The keymap for `text` and the evdev key codes to press, in order.
pub fn plan(text: &str, enter: bool) -> Result<(String, Vec<u32>), String> {
    let mut chars: Vec<char> = Vec::new();
    let mut presses = Vec::new();
    let all = text.chars().chain(enter.then_some('\n'));
    for c in all {
        if c.is_control() && c != '\n' && c != '\t' {
            return Err(format!("cannot type control character U+{:04X}", c as u32));
        }
        let i = match chars.iter().position(|&k| k == c) {
            Some(i) => i,
            None => {
                if chars.len() >= MAX_KEYS {
                    return Err("too many different characters".into());
                }
                chars.push(c);
                chars.len() - 1
            }
        };
        presses.push(i as u32 + 1);
    }
    let mut codes = String::new();
    let mut syms = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let sym = match c {
            '\n' => "Return".to_string(),
            '\t' => "Tab".to_string(),
            c => format!("U{:04X}", c as u32),
        };
        codes += &format!("  <K{}> = {};\n", i + 1, i + 1 + 8);
        syms += &format!("  key <K{}> {{ [ {sym} ] }};\n", i + 1);
    }
    let keymap = format!(
        "xkb_keymap {{\n xkb_keycodes {{\n  minimum = 8;\n  maximum = 255;\n{codes} }};\n \
         xkb_types {{ include \"complete\" }};\n xkb_compat {{ include \"complete\" }};\n \
         xkb_symbols {{\n{syms} }};\n}};\n"
    );
    Ok((keymap, presses))
}

/// Type `text` (and a final Enter if asked).
pub fn run(text: &str, enter: bool) -> Result<(), String> {
    if text.chars().count() > MAX_CHARS {
        return Err(format!("text longer than {MAX_CHARS} characters"));
    }
    let (keymap, presses) = plan(text, enter)?;
    if presses.is_empty() {
        return Err("nothing to type".into());
    }
    let mut wl = Wl::connect()?;
    let kbd = wl.keyboard_manager()?.create_virtual_keyboard(&wl.seat, &wl.qh, ());
    let f = memfd(&keymap)?;
    kbd.keymap(XKB_V1, f.as_fd(), keymap.len() as u32 + 1);
    wl.roundtrip()?;
    // let the focused window take the new keymap before the first key
    std::thread::sleep(Duration::from_millis(60));
    for code in presses {
        kbd.key(millis(), code, 1);
        wl.conn.flush().map_err(|e| e.to_string())?;
        std::thread::sleep(GAP);
        kbd.key(millis(), code, 0);
        wl.conn.flush().map_err(|e| e.to_string())?;
        std::thread::sleep(GAP);
    }
    kbd.destroy();
    wl.roundtrip()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_per_distinct_character() {
        let (map, presses) = plan("abca", false).unwrap();
        assert_eq!(presses, vec![1, 2, 3, 1]);
        assert!(map.contains("<K1> = 9;") && map.contains("key <K3> { [ U0063 ] };"));
    }

    #[test]
    fn newline_and_tab_are_real_keys_and_enter_is_appended() {
        let (map, presses) = plan("a\tb", true).unwrap();
        assert_eq!(presses.len(), 4);
        assert!(map.contains("[ Tab ]") && map.contains("[ Return ]"));
    }

    #[test]
    fn any_character_works_and_control_characters_do_not() {
        assert!(plan("ÄÖ€😀 sk-ant-api03_X", false).is_ok());
        assert!(plan("a\u{7}b", false).is_err());
        assert!(plan("", false).unwrap().1.is_empty());
    }

    #[test]
    fn too_many_distinct_characters_are_refused() {
        let s: String = (0x4e00u32..0x4e00 + 300).filter_map(char::from_u32).collect();
        assert!(plan(&s, false).is_err());
    }
}
