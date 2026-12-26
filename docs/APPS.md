# Apps outside the repository

Goal: anyone can write a Taunus app with `cargo`, outside this repository, by writing a UI file and an entrypoint.
A framework does the rest (window, theme, language, focus and keys, devtools, packaging), as with Android apps.

Licence: Slint is used under GPL-3.0 (the royalty-free licence excludes embedded systems), so every app that links
the framework is GPL-3.0-or-later and its source goes to whoever gets the binary. The docs say so.

## What an app is

    hello/
      Cargo.toml       taunus-app (+ build dependency), [package.metadata.taunus]
      build.rs         taunus_app_build::compile()   (the template writes it)
      src/main.rs      taunus_app::main!(Hello, HelloWindow); the App impl
      ui/app.slint     the window
      lang/en.json     texts (tools/add-translation.py)

The app implements `taunus_app::App`: `create(&window, &context)` runs once on the UI thread. The framework owns
`fn main`: language, app ID, form factor, focus engine, keys, on-screen keyboard, wallpaper colours, devtools.
An app depends on `taunus-app` only, never on `taunus-core`, `taunus-theme` or a service crate.

## Manifest (`[package.metadata.taunus]`)

    app-id = "com.example.Hello"      reverse DNS; org.taunus.* is for the system's own apps
    name = "Hello"
    icon = "data/icon.svg"
    ui = "ui/app.slint"               default
    api-level = 1                     framework version the app was built for (like Android's targetSdk)
    permissions = ["network"]         later: enforced

It replaces the `.desktop` file, the entry in `tools/xtask/src/programs.rs`, the icon path and the keyd lists.

## Phases

1. **Framework crate** `libs/framework/app` (`taunus-app`): `App`, `main!`, the build helper, the manifest. The apps in this
   repository move onto it one by one. A `hello` app proves it.
2. **`cargo taunus`** (`tools/cargo-taunus`, done: `new` and `run`): `new` (the template; framework crates by `--sdk-path` or git;
   without arguments a step-by-step wizard in the parent folder (kind, name, app ID, language, …); with a path the same by
   flags `--kind app|service|skill --lang rust|ruby|csharp`. GUI apps: Rust, Ruby (window through `libtaunus_ui`,
   `libs/framework/ui`); services: Rust/Ruby/C#, run on the device by `taunus-servicesd` (`session/services`) from
   `~/.local/share/taunus/services/<id>/service.json`; skills for the assistant: Ruby, `skill.json`, signed by us to
   run, see docs/SKILLS.md),
   `run` (PC window, `--tv`, `--lang`), outside the repository.
3. **Device build**: `cargo taunus build --device` cross-compiles for aarch64 musl against an SDK bundle (the Alpine
   sysroot and the cross linker).
4. **Packages**: `cargo taunus package` makes a `.tpk` (binary, manifest, icon, texts); an installer service puts it
   in `/data/apps/<id>/` and writes the launcher entry; `tdt install` pushes one.
5. **Isolation**: before untrusted apps, each app gets its own data directory (Landlock or a per-app user) and the
   shell and service APIs check who calls and the manifest's permissions. Services get a versioned public API
   (D-Bus `org.taunus.*`); the `//2bi` items in the docs.
6. Signing, and a store if wanted.

## Rules

- Nothing in the framework's public API names an internal crate, so internals can move.
- Services are reached through the framework's clients, over versioned protocols.
- The built-in apps use the same framework (we test it on ourselves).
