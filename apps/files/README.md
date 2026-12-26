# taunus-files (Files)

The file manager, and under the name `taunus-filechooser` the chooser other programs open
(docs/FILES.md). The file operations and their rules are in `../../libs/platform/fs`.

Source in `src/`: `browse.rs` (where the window is, the selection), `view.rs` (the window drawn from
it), `control.rs` (the window's callbacks), `actions.rs` (questions and changes), `jobs.rs` (copy,
move, delete off the UI thread), `show.rs` (picture viewer, music bar), `media.rs`, `picture.rs`,
`text.rs`. Tests, also of the window: `cargo test --release -p taunus-files --features shot`.
