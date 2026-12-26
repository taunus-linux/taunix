# taunus-i18n

One language for the whole system, one set of language files per crate.

## Language

`language` in `~/.config/taunus/settings.json` (Settings › Display › Language), default `en`.
`TAUNUS_LANG` overrides it, for tests and PC runs.

## Files

    <crate>/lang/en.json         { "alarms.sound": "Sound", "alarms.count": ["{n} alarm", "{n} alarms"] }
    <crate>/lang/template.json   { "alarms.sound": "alarms.sound", "alarms.count": ["alarms.count", "alarms.count"] }

Keys are lower case, `<area>.<name>`. A string value is a plain text, a pair is `[one, other]`.
`template` shows every translated text as its key, so text that still reads as English is not translated yet.
Another language is one more file, `<crate>/lang/<code>.json`, and an entry in `LANGUAGES` (`src/lib.rs`), which
Settings offers. Keys it lacks, and crates without such a file, show English. German (`de`) is set up this way.

Add or change a text with `tools/add-translation.py <crate>/lang <key> "<English>"` (two values for a plural):
it writes every language file of the folder and keeps translations.

## In `.slint`

    Text { text: @tr("alarms.sound"); }
    Text { text: @tr("alarms.rings-in", root.minutes); }          // en: "Rings in {} min"
    Text { text: @tr("alarms.count" | "alarms.count" % root.n); } // en: ["{n} alarm", "{n} alarms"]

Only keys, no `@tr("context" => ...)`. The build.rs compiles the files in (`taunus_theme::build`), and a
program calls `taunus_theme::follow_language()` after creating its first window. Strings of a shared
`.slint` library (`libs/ui/theme`, the browser widget) live in that library's `lang/`; their keys start with the
library's name (`theme.`, `webview.`) so they cannot collide with an app's.

## In Rust

    // build.rs (crates without .slint)         fn main() { taunus_i18n::generate::rust(); }
    // crate root (lib.rs / main.rs)            taunus_i18n::load!();
    use taunus_i18n::{t, tn};
    t!("alarms.sound")                          // String
    t!("alarms.rings-in", minutes)
    tn!("alarms.count", n)

## Failures

`build.rs` stops on an unreadable or malformed language file and on a key that two merged folders define.
At run time a key in no file shows as itself; a broken `settings.json` means English, reported once on stderr.

## Check

`cargo test --release -p taunus-i18n` compares the language files with every `@tr`, `t!` and `tn!`.
