# xtask

Build, check and install Taunus. Run from the repository root:

    cargo xtask <command> [--force]

| Command | What it does |
|---|---|
| `test [--all]` | unit tests of changed crates, and of crates depending on a changed one |
| `ui` | cross-build the device programs into `work/stage` (beside `image/rootfs`) |
| `tdt` | build `tdt` (linked into `~/.local/bin`) and `tdtd` |
| `kernel` | kernel and `out/boot.img` |
| `sdk` | generate the C# and Ruby bindings in `sdk/` |
| `rootfs [--no-test]` | test, tdt, ui, build the image, check it, compress it |
| `sdcard [--no-test]` | rootfs, then the SD card image of a Raspberry Pi device |
| `skill-key` | make the skill signing key (once); its public half goes into `image/rootfs` |
| `all` | kernel if needed, then rootfs |
| `check` | check the built image |
| `sync` | apply `image/rootfs`, programs and packages to the running device |
| `deploy [--boot] [--wipe-data]` | install the image over USB. `--wipe-data` erases all user data |
| `flash`, `flash --restore DIR` | write through TWRP; restore the stock backup |
| `status` | build on the device and the last local build |

Settings come from `build.conf` (see `build.conf.example`). It holds secrets: never commit or print
it.

## Skipping

Cargo rebuilds only changed crates. xtask also skips tests and the image when their inputs are
unchanged; the recorded hashes are in `$BASE/xtask/` (`$BASE`: where the link `work` in the
repository root points; `ln -sfn DIR work` to change it). `--force` runs everything, and is needed
to pick up newer Alpine packages. Programs are copied only when they differ. Only one xtask build
runs at a time.

## Changing it

- New device program: `PROGRAMS` or `DEBUG_APPS` in `src/programs.rs`, image checks in
  `src/check/`.
- A test reading files outside its crate: `EXTRA` in `src/tests_run.rs`.
- Still shell scripts: `image/build-rootfs.sh`, `image/build-sysroot.sh`,
  `devices/<id>/kernel/build-kernel.sh`.
