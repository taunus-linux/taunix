//! Data of Taunus's on-screen keyboard (the UI and the virtual-keyboard typing live in the shell).
//!
//! Text is typed as a physical US keyboard would: the virtual keyboard sends the `us(altgr-intl)`
//! keymap once, then evdev key codes plus modifier masks. AltGr gives the accents (ä ö ü ß é ñ €).
use std::collections::HashMap;
use std::sync::OnceLock;

pub const KEYMAP: &str = "xkb_keymap {\n  xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n  xkb_types { include \"complete\" };\n  xkb_compat { include \"complete\" };\n  xkb_symbols { include \"pc+us(altgr-intl)+inet(evdev)\" };\n};\n";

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

/// Long-press alternatives (lower case; upper-cased while shifted).
pub const ALTERNATES: &[(char, &str)] = &[
    ('a', "äá"),
    ('e', "éë"),
    ('i', "íï"),
    ('o', "öóø"),
    ('u', "üú"),
    ('s', "ß"),
    ('c', "©"),
    ('n', "ñ"),
    ('z', "æ"),
    ('4', "£"),
    ('5', "€"),
];

/// A shifted number key types its symbol.
pub const SHIFT_DIGITS: &[(char, char)] = &[
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    ('0', ')'),
];

pub fn alternates(c: char) -> &'static str {
    ALTERNATES.iter().find(|(b, _)| *b == c).map_or("", |(_, a)| a)
}

/// Shifted form of a long-press alternative (ß has no single-letter capital here).
pub fn upper(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn table() -> &'static HashMap<char, (u32, u32)> {
    static T: OnceLock<HashMap<char, (u32, u32)>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m = HashMap::new();
        // US layout on evdev codes: (unshifted, shifted, first code)
        for (lo, hi, first) in [
            ("qwertyuiop[]", "QWERTYUIOP{}", 16),
            ("asdfghjkl;'", "ASDFGHJKL:\"", 30),
            ("\\", "|", 43),
            ("zxcvbnm,./", "ZXCVBNM<>?", 44),
            ("1234567890-=", "!@#$%^&*()_+", 2),
        ] {
            for (i, (a, b)) in lo.chars().zip(hi.chars()).enumerate() {
                m.insert(a, (first + i as u32, 0));
                m.insert(b, (first + i as u32, SHIFT));
            }
        }
        m.insert('`', (41, 0));
        m.insert('~', (41, SHIFT));
        m.insert(' ', (KEY_SPACE, 0));
        // AltGr level of us(altgr-intl): character -> base key
        for (c, base) in [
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
        ] {
            let code = m[&base].0;
            m.insert(c, (code, ALTGR));
        }
        for (c, base) in [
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
        ] {
            let code = m[&base].0;
            m.insert(c, (code, ALTGR | SHIFT));
        }
        m
    })
}

/// (evdev code, modifier mask) that types `c`.
pub fn keys_for(c: char) -> Option<(u32, u32)> {
    table().get(&c).copied()
}

/// Number of typeable characters.
pub fn typeable() -> usize {
    table().len()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Char,
    Shift,
    Back,
    Enter,
    /// switch to another layer
    Mode,
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub kind: Kind,
    /// the character (Char, Space) or the layer name (Mode)
    pub value: &'static str,
    pub label: &'static str,
    /// width in key units (main block) or grid columns (numpad)
    pub width: f32,
}

const fn k(kind: Kind, value: &'static str, label: &'static str, width: f32) -> Key {
    Key { kind, value, label, width }
}
const fn c(s: &'static str) -> Key {
    Key { kind: Kind::Char, value: s, label: s, width: 1.0 }
}

pub struct Row {
    /// empty space on both sides, in key units
    pub indent: f32,
    pub keys: &'static [Key],
}

pub struct Layer {
    pub name: &'static str,
    pub rows: [Row; 4],
}

const BOTTOM_ABC: &[Key] = &[
    k(Kind::Mode, "sym", "?123", 1.5),
    c(","),
    k(Kind::Space, " ", "", 5.0),
    c("."),
    k(Kind::Enter, "", "↵", 1.5),
];
const BOTTOM_SYM: &[Key] = &[
    k(Kind::Mode, "abc", "ABC", 1.5),
    c(","),
    k(Kind::Space, " ", "", 5.0),
    c("."),
    k(Kind::Enter, "", "↵", 1.5),
];

pub const LAYERS: [Layer; 3] = [
    Layer {
        name: "abc",
        rows: [
            Row {
                indent: 0.0,
                keys: &[
                    c("q"),
                    c("w"),
                    c("e"),
                    c("r"),
                    c("t"),
                    c("y"),
                    c("u"),
                    c("i"),
                    c("o"),
                    c("p"),
                ],
            },
            Row {
                indent: 0.5,
                keys: &[c("a"), c("s"), c("d"), c("f"), c("g"), c("h"), c("j"), c("k"), c("l")],
            },
            Row {
                indent: 0.0,
                keys: &[
                    k(Kind::Shift, "", "⇧", 1.5),
                    c("z"),
                    c("x"),
                    c("c"),
                    c("v"),
                    c("b"),
                    c("n"),
                    c("m"),
                    k(Kind::Back, "", "⌫", 1.5),
                ],
            },
            Row { indent: 0.0, keys: BOTTOM_ABC },
        ],
    },
    Layer {
        name: "sym",
        rows: [
            Row {
                indent: 0.0,
                keys: &[
                    c("1"),
                    c("2"),
                    c("3"),
                    c("4"),
                    c("5"),
                    c("6"),
                    c("7"),
                    c("8"),
                    c("9"),
                    c("0"),
                ],
            },
            Row {
                indent: 0.5,
                keys: &[c("@"), c("#"), c("$"), c("%"), c("&"), c("-"), c("+"), c("("), c(")")],
            },
            Row {
                indent: 0.0,
                keys: &[
                    k(Kind::Mode, "sym2", "=\\<", 1.5),
                    c("*"),
                    c("\""),
                    c("'"),
                    c(":"),
                    c(";"),
                    c("!"),
                    c("?"),
                    k(Kind::Back, "", "⌫", 1.5),
                ],
            },
            Row { indent: 0.0, keys: BOTTOM_SYM },
        ],
    },
    Layer {
        name: "sym2",
        rows: [
            Row {
                indent: 0.0,
                keys: &[
                    c("["),
                    c("]"),
                    c("{"),
                    c("}"),
                    c("<"),
                    c(">"),
                    c("^"),
                    c("~"),
                    c("`"),
                    c("\\"),
                ],
            },
            Row {
                indent: 0.5,
                keys: &[c("€"), c("£"), c("|"), c("="), c("_"), c("/"), c("%"), c("."), c(",")],
            },
            Row {
                indent: 0.0,
                keys: &[
                    k(Kind::Mode, "sym", "?123", 1.5),
                    c("©"),
                    c("®"),
                    c("°"),
                    c("¿"),
                    c("¡"),
                    c("§"),
                    c("¶"),
                    k(Kind::Back, "", "⌫", 1.5),
                ],
            },
            Row { indent: 0.0, keys: BOTTOM_SYM },
        ],
    },
];

pub fn layer(name: &str) -> &'static Layer {
    LAYERS.iter().find(|l| l.name == name).unwrap_or(&LAYERS[0])
}

/// Numpad on the right of the docked keyboard: rows of 4 grid columns.
pub const NUMPAD: [&[Key]; 4] = [
    &[c("7"), c("8"), c("9"), k(Kind::Back, "", "⌫", 1.0)],
    &[c("4"), c("5"), c("6"), k(Kind::Char, "-", "−", 1.0)],
    &[c("1"), c("2"), c("3"), c("+")],
    &[k(Kind::Char, "0", "0", 2.0), c("."), c(",")],
];

#[cfg(test)]
mod tests {
    use super::*;

    fn every_char() -> Vec<char> {
        let mut v = Vec::new();
        for l in &LAYERS {
            for r in &l.rows {
                v.extend(
                    r.keys.iter().filter(|k| k.kind == Kind::Char).flat_map(|k| k.value.chars()),
                );
            }
        }
        for r in NUMPAD {
            v.extend(r.iter().filter(|k| k.kind == Kind::Char).flat_map(|k| k.value.chars()));
        }
        for (b, alts) in ALTERNATES {
            v.push(*b);
            for a in alts.chars() {
                v.push(a);
                v.push(upper(a));
            }
        }
        v
    }

    #[test]
    fn everything_is_typeable() {
        let missing: Vec<_> = every_char().into_iter().filter(|c| keys_for(*c).is_none()).collect();
        assert!(missing.is_empty(), "no key code for {missing:?}");
    }

    #[test]
    fn evdev_spot_checks() {
        assert_eq!(keys_for('q'), Some((16, 0)));
        assert_eq!(keys_for('Q'), Some((16, SHIFT)));
        assert_eq!((keys_for('a'), keys_for('m')), (Some((30, 0)), Some((50, 0))));
        assert_eq!(
            (keys_for('1'), keys_for('0'), keys_for('-')),
            (Some((2, 0)), Some((11, 0)), Some((12, 0)))
        );
        assert_eq!((keys_for('@'), keys_for('?')), (Some((3, SHIFT)), Some((53, SHIFT))));
        assert_eq!((keys_for(' '), keys_for('`')), (Some((57, 0)), Some((41, 0))));
        assert_eq!((keys_for('ä'), keys_for('Ä')), (Some((16, ALTGR)), Some((16, ALTGR | SHIFT))));
        assert_eq!((keys_for('€'), keys_for('ß')), (Some((6, ALTGR)), Some((31, ALTGR))));
        assert_eq!(upper('ß'), 'ß');
        assert_eq!(upper('ö'), 'Ö');
    }

    #[test]
    fn layout_geometry() {
        for l in &LAYERS {
            for r in &l.rows {
                let w = r.indent * 2.0 + r.keys.iter().map(|k| k.width).sum::<f32>();
                assert!((w - 10.0).abs() < 1e-6, "{} row is {w} units", l.name);
                for k in r.keys {
                    if k.kind == Kind::Mode {
                        assert!(LAYERS.iter().any(|l| l.name == k.value), "{}", k.value);
                    }
                }
            }
        }
        for r in NUMPAD {
            assert_eq!(r.iter().map(|k| k.width).sum::<f32>(), 4.0);
            assert!(!r.iter().any(|k| k.kind == Kind::Enter), "Enter lives on the main block only");
        }
        for (d, s) in SHIFT_DIGITS {
            assert_eq!(keys_for(*s), Some((keys_for(*d).unwrap().0, SHIFT)));
        }
        assert!(KEYMAP.contains("us(altgr-intl)"));
    }

    #[test]
    fn same_table_as_python() {
        // tests/test_kbd.py reported 141 typeable characters for kbd.py
        assert_eq!(typeable(), 141);
    }
}
