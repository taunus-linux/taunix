//! Which physical key (Linux evdev code) winit reports.
use winit::keyboard::{NativeKeyCode, PhysicalKey};
use winit::platform::scancode::PhysicalKeyExtScancode;

/// Linux evdev code of a key. winit's `to_scancode` already returns the evdev code for every key it
/// knows (`KeyA` = 30); only a key it does not know (`Unidentified(Xkb(raw))`) carries the raw xkb
/// keycode, which is evdev + 8. (Subtracting 8 from every code made `a` type `u`, `r` type `0` and
/// Enter type `t`.)
pub fn evdev(key: PhysicalKey) -> Option<u32> {
    let code = match key {
        PhysicalKey::Unidentified(NativeKeyCode::Xkb(raw)) => raw.checked_sub(8)?,
        k => k.to_scancode()?,
    };
    (code > 0).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode;

    #[test]
    fn known_keys_are_their_evdev_codes() {
        assert_eq!(evdev(PhysicalKey::Code(KeyCode::KeyA)), Some(30));
        assert_eq!(evdev(PhysicalKey::Code(KeyCode::KeyR)), Some(19));
        assert_eq!(evdev(PhysicalKey::Code(KeyCode::Enter)), Some(28));
        assert_eq!(evdev(PhysicalKey::Code(KeyCode::Space)), Some(57));
    }

    #[test]
    fn unknown_keys_carry_the_xkb_code() {
        assert_eq!(evdev(PhysicalKey::Unidentified(NativeKeyCode::Xkb(38))), Some(30));
        assert_eq!(evdev(PhysicalKey::Unidentified(NativeKeyCode::Xkb(8))), None);
    }
}
