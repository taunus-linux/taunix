# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Taunus Linux: an Alpine Linux (aarch64, musl) OS for touch devices, currently the Amazon Echo Show 8 2nd gen
("athena", MT8183, 1280×800 landscape). Everything on screen and every Taunus service is Rust; the old
Open work: `docs/TODO.md`. UI design rules: `docs/DESIGN.md`. Layout and per-program READMEs: `README.md`.

## Commands

    cargo xtask test [--all]     # unit tests of crates changed since they last passed (or depending on one) + tdt
    cargo xtask ui               # cross-build device programs -> work/stage
    cargo xtask tdt              # tdt (PC, symlinked to ~/.local/bin/tdt) + tdtd (device) -> work/stage
    cargo xtask rootfs           # test + tdt + ui + image -> $BASE/out/rootfs[-debug].img, then `check`
    cargo xtask sync             # image/rootfs + programs + packages onto the RUNNING device, restarts changed programs; fast `sync` profile, no tests
    cargo xtask deploy [--boot]  # flash the built image on the running device over USB and reboot
    cargo xtask status           # build on the device vs last local build
                                 # from the repo root; unchanged steps are skipped, --force runs them all

    cargo test --release --workspace
    cargo test --release -p taunus-accounts google::      # one crate / test filter
    cargo test --release -p taunus-settings --features shot uitest   # headless UI tests, PNGs to $TAUNUS_UITEST_SHOTS
    cargo run --release -p taunus-gallery                  # every widget in a PC window
    cd tools/tdt && cargo test --release

- Always build with all cores (`-j$(nproc)`); there are no dry-run modes, verify with tests and real runs.
- The build logic is Rust in `tools/xtask/` (its own workspace; `image/build-rootfs.sh`, `image/build-sysroot.sh` and
  `devices/<id>/kernel/build-kernel.sh` are still shell). Device programs are listed in `tools/xtask/src/programs.rs`,
  image checks in `check.rs` there. A test that reads files outside its crate needs an entry in `EXTRA` (`tests_run.rs`).
- Big outputs live outside the repo, behind the tracked link `work` (cargo targets, `stage/` with the built programs,
  sysroot, images in `out/`, kernel tree). The link is the only place naming the machine's directory.
- Root `.cargo/config.toml` (cross flags) also applies below `tools/`; xtask clears `RUSTFLAGS` for the static `tdtd`.
- `build.conf` (gitignored, holds OAuth secrets: never print it) sets `BUILD_TYPE=release|debug` (default
  release; any other value aborts) and optional `GOOGLE_CLIENT_ID/SECRET` (empty → Google sign-in compiled out
  via `taunus-settings/no-google`). `TAUNUS_BUILD_CONF=<file>` points the build at another conf.
- `sync` refuses when the device's build type differs from the local one: switch build types with an image.

## Device access

Only through `tdt` (adb-like; `tdt help`): `shell`, `push`/`pull`, `screenshot`, `layout` (Slint tree with
on-screen values), `ui <shell control cmd>`, `tap`/`swipe`/`type`. `tdt --root ...` talks to the root daemon
and needs Settings › Developer › Rooted debugging. Recovery without a working system: TWRP + `cargo xtask flash`.

## Architecture

**Layout.** `apps/` (normal apps), `session/` (shell and user daemons), `system/` (root services), `libs/` (shared
crates), `tools/`, `image/`, `devices/`, `docs/`. The directory says which privilege a program runs with.

**Cargo workspaces.** The root one (all device programs; cross-compiled for `aarch64-unknown-linux-musl`, linked
dynamically against the Alpine sysroot; `panic = "abort"`, so any panic kills the daemon), `tools/tdt/` (static,
separate on purpose; `default = ["gui"]` for the PC, device daemon built `--no-default-features`) and `tools/xtask/`.

**Image = Alpine packages + files + programs.** `image/packages.txt` (tags `@debug`/`@release` select per build
type), `image/rootfs/` (copied over the root fs), the built programs in `work/stage` and the device's files. `image/build-rootfs.sh` builds rootless with
`apk.static` in a user namespace; package scripts cannot run there, so the first boot runs them natively
(firstboot). `/init` (`image/rootfs`) brings up the USB gadget (usb0 172.16.42.1 + DHCP for the PC), mounts the
persistent `userdata` partition at `/data` (`/home /root /var/lib/iwd /var/lib/bluetooth /var/log` are bind mounts, so reflashing
the system partition keeps user data), runs first-boot setup, then OpenRC.

**Device-specific facts go in the device profile only** (`devices/<id>/device.toml` → `/usr/share/taunus/device.toml`,
read through the `libs/platform/device` crate; static per-device files in `devices/<id>/overlay/`, audio routing as ALSA
UCM). Apps, services and tdt must stay identical across devices: no hard-coded panel names, rotations, input
device names, partitions or mixer controls. (Being introduced now; see docs/TODO.md "In progress".)

**Session.** `pad` autologs in on tty1 → `dbus-run-session labwc` → `image/rootfs/etc/xdg/labwc/autostart` starts
`taunus-shell` (restart loop), PipeWire/WirePlumber, Setup, and the user daemons (`taunus-clockd`,
`taunus-accountsd`, `taunus-voice`, `taunus-servicesd` which runs app services from `services/<id>/service.json`,
`taunus-skillsd` which runs the assistant's signed Ruby skills from `skills/` sandboxed, docs/SKILLS.md). The shell is one process with many layer-shell surfaces (home, nav pill,
recents, lock, on-screen keyboard, dialogs, HUD) on the custom Slint platform in `libs/platform/wl`; normal apps
(settings, chat, calendar, alarm, browser) are winit windows started through a security-context socket so
they cannot use layer-shell/virtual input. Apps and tools steer the shell through its control socket
(`$XDG_RUNTIME_DIR/taunus-shell.sock`, `tdt ui ...`). User daemons talk JSON lines over Unix sockets.

**Shared crates.** `core` (settings.json, passcode, attest tokens, control socket, hw helpers, apps from
.desktop, `DEBUG_BUILD`), `theme` (design system: `.slint` tokens/widgets imported as `@taunus/index.slint`,
`Look` from the wallpaper palette; every app compiles via `taunus_theme::build::compile` and applies
`taunus_theme::apply!` and `taunus_theme::attach!` per window), `focus` (keyboard/remote focus engine behind
`attach!`; theme widgets are its stops, element ids `focus-trap/-default/-group/-pane` mark containers), `devtools` (layout-bounds overlay + the socket `tdt layout` reads; every
window registers), `nav` (navigation state machine), `wallpaper` (on-device renderer, accent colours).
See `README.md` for the theming recipe and icon regeneration. `libs/framework/ui` (`libtaunus_ui.so`) runs a `.slint`
file through the Slint interpreter with the same setup as `taunus_app::main!` (Ruby's `Taunus::UI`, C# later); keep
its `platform.rs` in step with `attach!`/`apply!`. `TAUNUS_SHOT=<png>` draws one frame (pixel parity checks).

**Form factors.** One UI for touch (`tab`) and remote (`tv`): profile `form_factor`, Developer override,
`TAUNUS_FORM_FACTOR`; Slint `Theme.tv`, Rust `taunus_core::form::form_factor()`. Every screen must work by keys:
use theme widgets or `Tappable`, never a bare `TouchArea` for a target. Rules in `docs/DESIGN.md` §18.

**Root services and the trust model.** Root has no password. Root-only daemons in `system/keyd`: `taunus-keyd`
(per-app encryption keys) and `taunus-authd` (passcode copy, persistent wrong-code backoff, rooted debugging:
writes `/run/taunus-rootdebug` and starts/stops `tdtd-root`). They accept a caller only if `verify.rs` shows
it is the expected non-dumpable binary with root-owned mappings. Anything `pad` can write (settings.json,
`tdt-authorized`, the pad passcode file) must never grant root. Release vs debug differ only at build time
(cargo feature `taunus-core/debug-build`, `tdt` feature `debug-build`, image contents); release: passcode +
one computer + USB only, no SSH/su/serial login; debug: confirm tap, SSH, serial autologin.

**Debug tool.** `tdtd` (user `pad`, port 5788) and `tdtd --root` (port 578, below 1024 so `pad` cannot take it) authenticate the PC by ed25519 key
(`tools/tdt/src/keys.rs`); new computers are confirmed on the device. Each daemon has its own key, which the PC pins in
`~/.config/tdt/known_hosts` (`tdt forget HOST` after a factory reset). The root daemon refuses screenshot/input.

## Repositories

Every app, service, library, skill, device and most tools are git submodules (`.gitmodules`), repositories of the
same organization named like their crate. Edit in place, on the submodule's `main` (`tools/dev-setup.sh`); commit
inside the submodule, push it, then commit the moved pointer here. `git grep` from the root needs
`--recurse-submodules`.

## Conventions

- Short comments, no essays; match neighbouring style. UI copy says "the device", never "the Show".
- App IDs `org.taunus.*`, D-Bus object paths `/org/taunus/*`.
- Don't drive the device UI in test runs (`tdt tap/type`); the user tests the UI and reports. Never play audio
  or raise the volume on the device.
- If certain functionality may be useful in multiple scenarios, consider adding a separate service or API that can be used by other programs. Example: a clock service (clockd) may be used by the clock app itself or by another app that has to time some action to be executed at a pre-determined time. 

## Code Style
- try not to exceed 300 lines per file when practical
- if code is complex, up to 500 lines are allowed. most of the time its better to split the code across multiple files.
- if a file is approaching 300 lines, evaluate splitting it into smaller modules.
- Each module shall have a clearly-defined purpose. 
- Avoid splitting code artificially just to satisfy line limits.
- Before adding substantial functionality to an existing file, check its current size.
- Keep `mod.rs` or module root files focused on declarations, exports, and module organization.
- When refactoring, preserve public APIs unless explicitly requested otherwise.

