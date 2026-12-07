# Quick Share

The device receives files, text and links from Android phones. The logic is [ldrop](https://github.com/Hinterhaeltiger/ldrop),
the git submodule `third_party/ldrop`; the shell asks about each one
(`session/shell/src/quickshare/`).

## How it runs

- `ldropd` runs in the session (labwc autostart), log in `/tmp/ldropd.log`. It starts **hidden**: phones see the device
  only while a program made it visible, and every transfer needs an answer. Nothing is accepted by itself.
- Over the shared network (mDNS), or over Bluetooth without one (slow). While visible over Bluetooth the adapter has an
  encoded name; it gets its own back afterwards.
- Files land in `~/Downloads`.
- Settings: `/etc/xdg/ldrop/config.toml` (image), overridden key by key by `~/.config/ldrop/config.toml`. The name
  phones see is `PRETTY_HOSTNAME` in `devices/<id>/overlay/etc/machine-info` (the profile's `name`, a test checks it).
- AirDrop is not included.

## Becoming visible

Settings › Casting › Quick Share: off, for 10 minutes, or always (`libs/platform/quickshare`; the shell keeps
"always" up across restarts). While visible, the Bluetooth adapter is discoverable under an encoded name, so pairing
a phone with the device as a speaker shows that name.

## The question

A card (`session/shell/ui/share.slint`) with the sender, the PIN (the phone shows the same one), the files and the
folder: `~/Downloads` unless changed by tapping that row, which opens the file chooser.

After Accept the card shows a progress bar (Cancel, or Hide: it comes back when the transfer ends), then where the
files went (with "Open folder"), or what went wrong. Declining or cancelling on the device closes it without a word.

## For other UI

Session bus, name `org.ldrop.Ldrop1`, object `/org/ldrop/Ldrop1` (full API: `third_party/ldrop/SPEC.md` §10;
a Rust client: `third_party/ldrop/crates/ldrop-client`, tokio and zbus).

| Need | Call |
|---|---|
| Become visible / hidden | `Manager.SetVisibility("everyone", seconds)` (0: 10 minutes), `("hidden", 0)`; properties `Visibility`, `VisibilityExpiresAt` |
| Be asked | `Manager.RegisterAgent(path)`, serving `org.ldrop.Ldrop1.Agent.RequestAccept(transfer, info) -> bool` there; info: `peer`, `pin`, `items`, `bytes_total`, `deadline` |
| Or without an agent | signal `Manager.IncomingRequest(transfer)`, then `Manager.Accept` / `Reject` |
| Progress | properties of `org.ldrop.Ldrop1.Transfer` on the transfer's object: `State`, `BytesDone`, `BytesTotal`, `Items` (with `path` once saved), `Error` |
| Accept into a folder | `Manager.AcceptInto(transfer, directory)` |
| Stop one | `Manager.Cancel(transfer)` |

Show the `pin` with the question: the phone shows the same one.

## Making it visible

In a `tdt shell`:

    export $(tr '\0' '\n' </proc/$(pidof ldropd)/environ | grep ^DBUS_SESSION_BUS_ADDRESS)
    ldrop visible

Then share to the device from the phone and answer on the device.

## Updating ldrop

Commit and push in ldrop (branch `m5`), then here:

    git submodule update --remote third_party/ldrop
    git add third_party/ldrop

Building needs `protoc` on the PC.
