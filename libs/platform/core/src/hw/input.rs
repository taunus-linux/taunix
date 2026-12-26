//! Which input devices are connected (from /sys/class/input).

/// KEY_A, the first letter key: devices with it are keyboards (volume buttons and power keys are
/// not).
const KEY_A: u32 = 30;

/// Does a /sys `capabilities/key` bitmask (space separated hex words, most significant first) have
/// `bit`?
fn has_key_bit(mask: &str, bit: u32) -> bool {
    let words: Vec<u64> =
        mask.split_whitespace().rev().filter_map(|w| u64::from_str_radix(w, 16).ok()).collect();
    let (word, within) = ((bit / 64) as usize, bit % 64);
    words.get(word).is_some_and(|w| w >> within & 1 == 1)
}

/// A real keyboard (USB or Bluetooth) is connected: then the on-screen keyboard stays away.
pub fn physical_keyboard_present() -> bool {
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                let dir = e.path().join("device");
                e.file_name().to_string_lossy().starts_with("event")
                    && std::fs::read_to_string(dir.join("capabilities/key"))
                        .is_ok_and(|m| has_key_bit(&m, KEY_A))
            })
        })
        .unwrap_or(false)
}

/// KEY_UP: remotes (D-pad) and keyboards have it; the device's own buttons do not.
const KEY_UP: u32 = 103;

/// A remote or keyboard is connected (one with arrow keys or letters, other than the device's own
/// buttons).
pub fn remote_or_keyboard_present() -> bool {
    let own = taunus_device::get().ok().and_then(|p| p.keys.device.clone());
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                let dir = e.path().join("device");
                let name = std::fs::read_to_string(dir.join("name")).unwrap_or_default();
                e.file_name().to_string_lossy().starts_with("event")
                    && own.as_deref() != Some(name.trim())
                    && std::fs::read_to_string(dir.join("capabilities/key"))
                        .is_ok_and(|m| has_key_bit(&m, KEY_UP) || has_key_bit(&m, KEY_A))
            })
        })
        .unwrap_or(false)
}

/// A mouse or touchpad is connected (relative X and Y axes; touch screens report absolute ones).
pub fn mouse_present() -> bool {
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                e.file_name().to_string_lossy().starts_with("event")
                    && std::fs::read_to_string(e.path().join("device/capabilities/rel"))
                        .is_ok_and(|m| is_mouse(&m))
            })
        })
        .unwrap_or(false)
}

/// REL_X and REL_Y in a `capabilities/rel` mask (a scroll wheel alone is no mouse).
fn is_mouse(rel: &str) -> bool {
    has_key_bit(rel, 0) && has_key_bit(rel, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_axes() {
        assert!(is_mouse("103"));
        assert!(!is_mouse("100")); // a wheel (REL_WHEEL) only
        assert!(!is_mouse("0"));
        assert!(!is_mouse(""));
    }

    #[test]
    fn keyboard_bit() {
        // 64-bit words: bit 30 is in the last word
        assert!(has_key_bit("ffff 0 0 ffffffff", KEY_A));
        assert!(!has_key_bit("100000 0 0 0", KEY_A));
        assert!(!has_key_bit("", KEY_A));
        // 32-bit words: bit 30 is in the last one too
        assert!(has_key_bit("1 0 40000000", KEY_A));
    }
}
