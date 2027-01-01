# Taunus Linux

An operating system for touch screens and TVs, built on [Alpine Linux](https://alpinelinux.org). Everything on
screen and every Taunus service is written in Rust; the interface is made with [Slint](https://slint.dev).

It turns a device into a smart display you own: clock and alarms, calendar, a voice assistant and a chat model that
run on the device, a browser, and a speaker for your phone. One interface serves tablets (touch) and TVs (remote
control); every screen works both ways.

**Documentation: [docs.taunus-linux.org](https://docs.taunus-linux.org)**

## Supported devices

| Device | Status |
|---|---|
| Amazon Echo Show 8 (2nd gen, `athena`) | works |
| Samsung Galaxy Tab S6 Lite (`tabs6lite`) | port in progress, not installable yet |
| Raspberry Pi 4 (`rpi4`, `rpi4-touch`) | experimental: the SD card image builds, not tested on a Pi yet |

How to install on each: [Devices](https://docs.taunus-linux.org/devices).

## Building

You need a Linux PC with Rust and the `aarch64-unknown-linux-musl` target, and about 30 GB of disk for build output,
kept outside the repository behind the link `work`. You also need `protoc`. Every app, service and library is a repository of its own, mounted here as a submodule:
clone with `git clone --recurse-submodules`, then run `tools/dev-setup.sh`.

    ln -sfn /path/to/big/disk work        # where builds go
    cp build.conf.example build.conf      # choose DEVICE and BUILD_TYPE (release or debug)
    image/build-sysroot.sh                # the Alpine libraries the device programs link against (xtask runs it when missing)

    cargo xtask rootfs                    # tests, programs, root filesystem image, checks
    cargo xtask test                      # unit tests only
    cargo run --release -p taunus-gallery # try the UI in a window on the PC

`cargo xtask` is the build tool (`tools/xtask`); steps whose inputs did not change are skipped. More in the
[building guide](https://docs.taunus-linux.org/developer/getting-started/building).

## Where things are

| Directory | What |
|---|---|
| `apps/` | apps: settings, chat, calendar, alarm, browser, files (and the file chooser, docs/FILES.md) |
| `session/` | the shell and the services of the logged-in user (`services`: `taunus-servicesd` runs the services of apps; `skills`: `taunus-skillsd` runs the assistant's skills, [docs/SKILLS.md](docs/SKILLS.md)) |
| `skills/` | the assistant's skills (Ruby, signed into the image) |
| `system/` | services that run as root |
| `libs/` | shared crates, in groups: `platform`, `ui`, `media`, `framework` |
| `devices/<id>/` | one device: profile, overlay, kernel |
| `image/` | the root filesystem: packages, files, build scripts |
| `third_party/ldrop` | git submodule: receiving files over Quick Share, [docs/QUICKSHARE.md](docs/QUICKSHARE.md) |
| `tools/` | `xtask` (build), `tdt` (debug tool), `apigen`, `cargo-taunus` and `wallpaper-web` |
| `sdk/` | generated bindings (C#, Ruby) for the platform's services; Ruby windows (`Taunus::UI`) on `libtaunus_ui` |
| `docs/`, `web/` | design rules and open work; the website and documentation site |

Each program has its own README. The [developer guide](https://docs.taunus-linux.org/developer) covers the
architecture, writing apps, the design system and porting to a new device. Open work is in
[docs/TODO.md](docs/TODO.md), UI rules in [docs/DESIGN.md](docs/DESIGN.md).

## Repositories

Each app, service, library, skill and device under [github.com/taunus-linux](https://github.com/taunus-linux) is
named like its crate and sits here at the path it is built from (`.gitmodules` lists them). This repository pins
the commits that belong together; the image, the build tool and `docs/` live here. None of the parts builds alone.

To change something:

    tools/dev-setup.sh                  # once, and after pulls: every submodule on main
    cd apps/settings                    # edit, commit, push
    cd ../.. && git add apps/settings   # then commit and push the new pointer here

A change across several parts is one commit in each, then one commit here that moves all their pointers.

## Contributing

GitHub builds every push and pull request (`.github/workflows/build.yml`): both build types and all tests, with
warnings as errors. Run `cargo xtask test` before you push.

## License

Copyright (C) 2026 the Taunus authors.

Taunus is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License
as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
It is distributed without any warranty; see [LICENSE](LICENSE). Third-party material: [THIRD-PARTY.md](docs/THIRD-PARTY.md).
