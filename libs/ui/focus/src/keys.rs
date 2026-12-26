//! What a Slint key text means for navigation.
use crate::Dir;
use slint::platform::Key;

/// The navigation meaning of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Dir(Dir),
    /// Return (the remote's OK)
    Ok,
    /// Escape (the remote's Back)
    Back,
    /// Tab, or Shift-Tab with `back`
    Tab {
        back: bool,
    },
    /// PageUp / PageDown
    Page {
        up: bool,
    },
    /// a character that types something (Space included)
    Printable,
    /// Shift, Control, Alt, Meta …: never act alone
    Modifier,
    Other,
}

fn ch(k: Key) -> char {
    k.into()
}

/// The class of a Slint key text (more than one character: typed text).
pub fn classify(text: &str) -> Class {
    let mut it = text.chars();
    let (Some(c), None) = (it.next(), it.next()) else {
        return if text.is_empty() { Class::Other } else { Class::Printable };
    };
    match c {
        _ if c == ch(Key::UpArrow) => Class::Dir(Dir::Up),
        _ if c == ch(Key::DownArrow) => Class::Dir(Dir::Down),
        _ if c == ch(Key::LeftArrow) => Class::Dir(Dir::Left),
        _ if c == ch(Key::RightArrow) => Class::Dir(Dir::Right),
        _ if c == ch(Key::Return) => Class::Ok,
        _ if c == ch(Key::Escape) => Class::Back,
        _ if c == ch(Key::Tab) => Class::Tab { back: false },
        _ if c == ch(Key::Backtab) => Class::Tab { back: true },
        _ if c == ch(Key::PageUp) => Class::Page { up: true },
        _ if c == ch(Key::PageDown) => Class::Page { up: false },
        _ if [
            Key::Shift,
            Key::ShiftR,
            Key::Control,
            Key::ControlR,
            Key::Alt,
            Key::AltGr,
            Key::Meta,
            Key::MetaR,
            Key::CapsLock,
        ]
        .into_iter()
        .any(|k| c == ch(k)) =>
        {
            Class::Modifier
        }
        // private use area: Slint's function keys (F1, Home, End, Menu …)
        '\u{f700}'..='\u{f8ff}' => Class::Other,
        _ if c.is_control() => Class::Other,
        _ => Class::Printable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(k: Key) -> String {
        slint::SharedString::from(k).to_string()
    }

    #[test]
    fn classes() {
        assert_eq!(classify(&k(Key::UpArrow)), Class::Dir(Dir::Up));
        assert_eq!(classify(&k(Key::RightArrow)), Class::Dir(Dir::Right));
        assert_eq!(classify(&k(Key::Return)), Class::Ok);
        assert_eq!(classify(&k(Key::Escape)), Class::Back);
        assert_eq!(classify(&k(Key::Backtab)), Class::Tab { back: true });
        assert_eq!(classify(&k(Key::PageDown)), Class::Page { up: false });
        assert_eq!(classify(&k(Key::Shift)), Class::Modifier);
        assert_eq!(classify(&k(Key::Backspace)), Class::Other);
        assert_eq!(classify(&k(Key::Menu)), Class::Other);
        assert_eq!(classify(&k(Key::F5)), Class::Other);
        assert_eq!(classify("a"), Class::Printable);
        assert_eq!(classify(" "), Class::Printable);
        assert_eq!(classify("ä"), Class::Printable);
        assert_eq!(classify(""), Class::Other);
    }
}
