---
sidebar_position: 3
title: Images and updates
langs: [rust]
sidebar_class_name: lang-item lang-rust
---

# Images and updates

An image is **Alpine packages + files + programs**:

- `image/packages.txt`: the Alpine packages; `@debug` / `@release` tags select per build type.
- `image/rootfs/`: files copied over the root filesystem (init scripts, labwc config, `.desktop` files, icons).
- `work/stage`: the built programs (`tools/xtask/src/programs.rs` says where each goes).
- `devices/<id>/overlay/` and `device.toml`.

`image/build-rootfs.sh` builds it rootless with `apk.static` inside a user namespace. Package scripts can't run
there (wrong architecture, no root), so the first start runs them natively (`taunus-firstboot`).

`cargo xtask rootfs` builds it and runs the image checks (`tools/xtask/src/check/lists.rs`): required files, no
`<default />` labwc keybinds, permissions, the device profile.

## Installing

| Way | When |
|---|---|
| `cargo xtask sync` | programs and files onto the running device; restarts what changed. Same build type only. |
| `cargo xtask deploy` | a whole image over USB: `taunus-flash` writes the system partition from the running system and reboots. User data stays. |
| `cargo xtask flash` | from TWRP, when the system doesn't start |

After an image install the device starts twice: the second start runs the package scripts with a progress bar.

A release build can also update itself: `taunus-updated` fetches a signed image from the project's update server
and installs it with `taunus-flash` (Settings › About; the format is in
[OTA.md](https://github.com/taunus-linux/taunix/blob/main/docs/OTA.md)).

//2bi: A/B system partitions, with rollback when the new system doesn't come up.
