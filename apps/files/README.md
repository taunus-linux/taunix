# taunus-files (Files)

The file manager, and under the name `taunus-filechooser` the chooser other programs open (docs/FILES.md). The file
operations and their rules are in `../../libs/platform/fs`.

Source: `src/browse.rs` (where the window is, the selection), `actions.rs` (questions and changes), `jobs.rs` (copy,
move, delete off the UI thread). Tests, also of the window: `cargo test --release -p taunus-files --features shot`.
