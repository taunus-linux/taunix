---
sidebar_position: 2
title: The source tree
langs: [rust]
sidebar_class_name: lang-item lang-rust
---

# The source tree

| Directory | What |
|---|---|
| `apps/` | normal apps: `settings`, `alarm` (Clock), `calendar`, `chat`, `browser`, `files`, `gallery` (debug builds), `hello` (example) |
| `session/` | run as the session user: `shell`, `clockd`, `accounts`, `voice`, `cast`, `companion`, `services`, `skills` |
| `system/` | run as root: `keyd` (keyd and authd), `services` (hwd, usb, datamount, firstboot, flash, …), `link`, `pinpad`, `splash` |
| `libs/` | shared crates in `platform/` (core, device, net, wl, …), `ui/` (theme, focus, i18n, …), `media/`, `framework/` (app, ui) and `mali` ([Platform APIs](../apis/overview)) |
| `skills/` | the assistant's Ruby skills |
| `sdk/` | the C# and Ruby clients |
| `tools/` | `tdt` (debug tool), `xtask` (build), `cargo-taunus` (new projects) and helpers |
| `image/` | the root filesystem: `packages.txt`, `rootfs/` (files copied over it), build scripts |
| `devices/<id>/` | one device: `device.toml`, `overlay/` (files), `kernel/` |
| `res/brand/` | the wordmark (`gen_wordmark.py`) |
| `docs/` | design guideline and TODO list |
| `web/` | this documentation and the website |

## Cargo workspaces

- **The root workspace**: every device program. Cross-compiled for `aarch64-unknown-linux-musl`, linked dynamically
  against the Alpine sysroot. `panic = "abort"`: a panic ends the program.
- **`tools/tdt/`**: static, built for the PC (with the GUI viewer) and for the device (`tdtd`).
- **`tools/xtask/`**: the build tool.

## Conventions

- App IDs are `org.taunus.*`, program names `taunus-*`, D-Bus paths `/org/taunus/*`.
- Facts about the hardware live only in the [device profile](../apis/device-profile). Apps and services stay the
  same on every device.
- Files stay under about 300 lines; each module has one clear job.
- UI text goes through [translations](../apps/translations); it says "the device", never a product name.
