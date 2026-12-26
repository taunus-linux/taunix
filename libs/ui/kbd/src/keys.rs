//! The keymap the virtual keyboard sends, and the evdev codes that type each character on it.
use std::collections::HashMap;
use std::sync::OnceLock;

/// XKB keymap the virtual keyboard uploads before typing: `us(altgr-intl)`.
pub const KEYMAP: &str = concat!(
    "xkb_keymap {\n",
    "  xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n",
    "  xkb_types { include \"complete\" };\n",
    "  xkb_compat { include \"complete\" };\n",
    "  xkb_symbols { include \"pc+us(altgr-intl)+inet(evdev)\" };\n",
    "};\n",
);

/// Modifier masks of that keymap (Shift, Lock, Mod5 = AltGr).
pub const SHIFT: u32 = 0x01;
pub const LOCK: u32 = 0x02;
pub const ALTGR: u32 = 0x80;
pub const KEY_ESC: u32 = 1;
pub const KEY_BACKSPACE: u32 = 14;
pub const KEY_TAB: u32 = 15;
pub const KEY_ENTER: u32 = 28;
pub const KEY_SPACE: u32 = 57;
pub const KEY_LEFT: u32 = 105;
pub const KEY_RIGHT: u32 = 106;
pub const KEY_UP: u32 = 103;
pub const KEY_DOWN: u32 = 108;

/// US layout on evdev codes: (unshifted, shifted, first code).
const US_ROWS: [(&str, &str, u32); 5] = [
    ("qwertyuiop[]", "QWERTYUIOP{}", 16),
    ("asdfghjkl;'", "ASDFGHJKL:\"", 30),
    ("\\", "|", 43),
    ("zxcvbnm,./", "ZXCVBNM<>?", 44),
    ("1234567890-=", "!@#$%^&*()_+", 2),
];

/// AltGr level of us(altgr-intl): (character, base key).
const ALTGR_LEVEL: &[(char, char)] = &[
    ('ä', 'q'),
    ('å', 'w'),
    ('é', 'e'),
    ('ë', 'r'),
    ('þ', 't'),
    ('ü', 'y'),
    ('ú', 'u'),
    ('í', 'i'),
    ('ó', 'o'),
    ('ö', 'p'),
    ('á', 'a'),
    ('ß', 's'),
    ('ð', 'd'),
    ('ï', 'j'),
    ('œ', 'k'),
    ('ø', 'l'),
    ('æ', 'z'),
    ('©', 'c'),
    ('®', 'v'),
    ('µ', 'm'),
    ('ñ', 'n'),
    ('€', '5'),
    ('£', '4'),
    ('¿', '/'),
    ('¶', ';'),
];

/// AltGr + Shift level: (character, base key).
const ALTGR_SHIFT_LEVEL: &[(char, char)] = &[
    ('Ä', 'q'),
    ('Å', 'w'),
    ('É', 'e'),
    ('Ë', 'r'),
    ('Þ', 't'),
    ('Ü', 'y'),
    ('Ú', 'u'),
    ('Í', 'i'),
    ('Ó', 'o'),
    ('Ö', 'p'),
    ('Á', 'a'),
    ('Ð', 'd'),
    ('Ï', 'j'),
    ('Œ', 'k'),
    ('Ø', 'l'),
    ('Æ', 'z'),
    ('Ñ', 'n'),
    ('¢', 'c'),
    ('¡', '1'),
    ('§', 's'),
    ('°', ';'),
];

fn table() -> &'static HashMap<char, (u32, u32)> {
    static T: OnceLock<HashMap<char, (u32, u32)>> = OnceLock::new();
    T.get_or_init(build_table)
}

fn build_table() -> HashMap<char, (u32, u32)> {
    let mut m = HashMap::new();
    for (lo, hi, first) in US_ROWS {
        for (code, (a, b)) in (first..).zip(lo.chars().zip(hi.chars())) {
            m.insert(a, (code, 0));
            m.insert(b, (code, SHIFT));
        }
    }
    m.insert('`', (41, 0));
    m.insert('~', (41, SHIFT));
    m.insert(' ', (KEY_SPACE, 0));
    for (level, mods) in [(ALTGR_LEVEL, ALTGR), (ALTGR_SHIFT_LEVEL, ALTGR | SHIFT)] {
        for &(c, base) in level {
            let code = m[&base].0;
            m.insert(c, (code, mods));
        }
    }
    m
}

/// (evdev code, modifier mask) that types `c`.
pub fn keys_for(c: char) -> Option<(u32, u32)> {
    table().get(&c).copied()
}

/// Number of typeable characters.
pub fn typeable() -> usize {
    table().len()
}
