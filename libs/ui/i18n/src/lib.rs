//! Translations: one `lang/` folder per crate, one language for the whole system. See the README.
mod current;
pub mod generate;
mod lookup;

pub use current::{current, DEFAULT};
pub use lookup::{plural, text, Catalog, Entries};

/// The languages the system can be set to: (code, name in that language).
/// A new `<code>.json` needs an entry here.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("de", "Deutsch"),
    // for developers: translated texts show as their keys
    ("template", "Text keys"),
];

/// At a crate root: the crate's `lang/` files as `LANG` (build.rs must have generated them).
#[macro_export]
macro_rules! load {
    () => {
        #[allow(dead_code)]
        pub(crate) static LANG: $crate::Catalog = include!(concat!(env!("OUT_DIR"), "/lang.rs"));
    };
}

/// The text of `key` in the system's language; further arguments fill its `{}`.
#[macro_export]
#[allow(clippy::crate_in_macro_def)] // the caller's LANG is meant
macro_rules! t {
    ($key:literal $(, $arg:expr)* $(,)?) => {
        $crate::text(crate::LANG, $key, &[$(&$arg as &dyn ::std::fmt::Display),*])
    };
}

/// Like [`t!`] for a `[one, other]` entry: `n` picks the form and fills `{n}`.
#[macro_export]
#[allow(clippy::crate_in_macro_def)] // the caller's LANG is meant
macro_rules! tn {
    ($key:literal, $n:expr $(, $arg:expr)* $(,)?) => {
        $crate::plural(crate::LANG, $key, ($n) as i64, &[$(&$arg as &dyn ::std::fmt::Display),*])
    };
}
