# taunus-shell

The touch shell on labwc: everything on screen that is not an app. One process, one layer-shell surface per job,
on the custom Slint platform in `../../libs/platform/wl`.

| Surface | What it does |
|---|---|
| home | wallpaper (blurred behind apps), clock, app grid, settings button, voice panel, Now Playing (a phone over Bluetooth) |
| pill | bottom edge over apps: swipe up = Home, swipe up and hold = Recents, flick sideways = previous app |
| stage | the app shrinking into its card, and the Recents carousel |
| keyboard | on-screen keyboard, floating or docked; shows itself when a text field takes focus |
| hud | banner from the top (volume, mute switch, camera cover) |
| privacy | microphone / camera / location in use, developer mode |
| lock, auth | passcode lock (boot, screen off) and per-app lock |
| dialog | developer mode, USB debugging and rooted debugging questions |
| blackout, aod | screen off, and the optional always-on clock |
| sync | progress bar while `cargo xtask sync` updates the device |
| boot | copy of the boot screen that fades into the lock screen or home |

## Also its job

- Starts apps through a security-context socket, so they cannot draw layer surfaces, capture the screen or inject input.
- Ends apps (they remain in Recents and restore when reopened): `SIGTERM` = save your state and exit, then
  `SIGKILL` for what is left. Out of sight for 10 s (not playing sound): killed after 3 s. The wake word ends
  every app at once and kills after 500 ms (the assistant needs the memory). Apps: `taunus_app::App::save_state`
  / `restore_state`, or `taunus_core::lifecycle` by hand (web/docs `developer/apps/lifecycle.md`).
- Starts and stops `tdtd` with developer mode.
- Asks `taunus-authd` for everything about the passcode.

## Control

As the session user, through `$XDG_RUNTIME_DIR/taunus-shell.sock` (one text command per connection), the same
commands as `taunus-shell --…` and, from the PC, `tdt ui …`:

    --home | --recents | --settings [page] | --open <desktop id> | --state | --lock | --screenoff
    --sync 0-100|done|off
    --kbd show|hide|toggle | --textsize <0-4> | --wallpaper new | --hud test|volume|long
    --privacy toggle|sim mic,camera,location|off | --bar on|off|left|right | --fps on|off
    --developer ask|off|root ask|root off

## Source

`main.rs` (the shell's state, `main`) · `startup.rs` (wiring) · `commands.rs` (control commands, sockets, CLI) ·
`navigation.rs` · `toplevels.rs` (app windows) · `appopen.rs` · `thumbs.rs` · `look.rs` (wallpaper, fonts) ·
`screen.rs` · `stage.rs` (gestures, Recents) · `launch.rs` · `lifecycle.rs` · `osk.rs` · `overlays.rs` (banner,
hardware keys, lock, dialogs, screenshots) · `applock.rs` · `passcode_state.rs` · `privacy.rs` · `aod.rs` ·
`boot.rs` · `voice.rs` · `media.rs` (Now Playing, client of taunus-castd; `--media test|off`) · `rotate.rs` ·
`proto.rs` (second Wayland connection) · `ui/*.slint`. A module with more than one job has a folder of the same
name beside it.

Navigation rules live in `../../libs/ui/nav`: every action asks the state machine first.

Started by `image/rootfs/etc/xdg/labwc/autostart`, restarted if it dies. Logs: `/tmp/taunus-shell.log`, and
`taunus-shell.crash.log` for a run that died.
