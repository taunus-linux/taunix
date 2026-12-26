# tdt

Taunus debug tool, like adb. Two programs from one crate:

| Program | Runs on | What it is |
|---|---|---|
| `tdt` | PC | command line client |
| `tdtd` | device | daemon: user instance (port 5788), and `tdtd --root` for rooted debugging (port 578) |

It needs developer mode on the device (Settings > About > tap the device name 5 times).

    tdt devices                      reachable, developer mode on, this computer allowed?
    tdt shell [command]              shell, or one command
    tdt push / pull                  copy files
    tdt screenshot [file]            screen as PNG
    tdt layout [-a app]              visible Slint windows as markup with the values on screen
    tdt ui <command>                 shell control command
    tdt tap / swipe / type / input   input on the device
    tdt mirror / control             remote control from the PC
    tdt reboot | shutdown
    tdt key                          this computer's key fingerprint
    tdt forget [host]                forget a device key (after a factory reset)
    tdt --root <command>             through the root daemon
    tdt help                         everything

## Trust

- The computer has an ed25519 key; a new one must be allowed on the device.
- Each daemon has its own key, which the PC pins in `~/.config/tdt/known_hosts`. If it changes, `tdt` refuses.
- The root daemon serves only computers listed in the authorization `taunus-authd` writes. No screenshots, input or
  remote control there. Release builds: USB only.

The protocol is in `src/proto.rs`; the two programs are in `src/bin/tdt/` and `src/bin/tdtd/`.

    cargo test --release
    cargo xtask tdt        # from the repository root: build both and install
