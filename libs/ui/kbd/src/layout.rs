//! The keyboard's layers and numpad as plain data.

/// What pressing a key does.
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

/// One key cap.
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

/// One line of keys.
pub struct Row {
    /// empty space on both sides, in key units
    pub indent: f32,
    pub keys: &'static [Key],
}

/// A named page of the main block.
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

/// The layer called `name`; an unknown name gives the first one (abc).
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
