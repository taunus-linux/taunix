//! What a key types besides its own character: long-press alternatives and shifted forms.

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
    ('.', "/:-_"), // web addresses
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

/// The long-press alternatives of `c`; empty if it has none.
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
