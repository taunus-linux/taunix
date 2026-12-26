# taunus-calendar

A month with the busy days marked, and the agenda from the chosen day on.

It only displays: events come from `taunus-accountsd`, which syncs the accounts set up in Settings > Accounts.

Source: `src/` (`service.rs` talks to accountsd, `state.rs` holds what is shown, `view.rs` fills the
window, `shot.rs` draws it headlessly), `ui/` (`model.slint` is the interface to the Rust side). Cargo feature `shot`: headless screenshots.
