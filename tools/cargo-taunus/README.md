# cargo taunus

Creates and runs Taunus apps, services and skills outside this repository. A workspace of its own.

    cargo install --path tools/cargo-taunus
    cargo taunus new          # asks what to make; `cargo taunus help` lists the flags
    cargo taunus run          # in a Rust app's folder: a window on this computer

- Inputs of `new`: package name (the folder), app ID, and, where the kind has one, display name,
  socket name and SDK (`--sdk-path` or `--sdk-git`).
- Failures (exit 1, message on stderr): an invalid name, app ID, display name, socket or SDK
  source, a folder that exists already, a kind and language without a template.

`src/new/` holds the command line (`command.rs`), the questions (`wizard.rs`), the checks and
writing (`plan.rs`) and the file list (`templates.rs`); the files themselves are in `template/`.

    cargo test --manifest-path tools/cargo-taunus/Cargo.toml
