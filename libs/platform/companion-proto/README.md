# taunus-companion-proto

The wire contract between the phone app and a Taunus device: docs/COMPANION.md section 1.8. Sans-IO,
no Unix-only dependencies; builds for the device (aarch64 musl) and Android. Use it as a path
dependency:

    taunus-companion-proto = { path = "../taunix/libs/platform/companion-proto", features = ["tls"] }

`tls` brings rustls + ring + rcgen (ring needs the NDK compiler when cross-building:
`CC_aarch64_linux_android=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android31-clang`,
`AR_aarch64_linux_android=.../llvm-ar`; cargo-ndk does that by itself).

## API

| Item | What |
|---|---|
| `VERSION`, `CODE_DIGITS`, `code_ok` | protocol version of `hello`; the code's six digits and their check |
| `LineDecoder` (`push`, `next_line`, `take_rest`), `MAX_LINE` | lines out of the TLS plaintext |
| `ToDevice::{Hello, Request}`, `ToPhone::{Welcome, Rejected, Reply, Event}` | `parse(line)`, `to_line()` (with `\n`) |
| `Error { code: Code, text, wait, reason }`, `error::reason::*` | |
| `Role::{None, Setup, Guest, Companion}`, `Link`, `Role::may(method, link)`, `Role::receives(event)`, `role::known` | the allow list linkd enforces |
| `api::*` | typed `p` / `ok` of every method and event (`Empty` for `{}`) |
| `transfer::{Header, Put, Get, Conflict, Reply, Accept, Done}` | file transfer connections |
| `pake::{Pake, Keys, Side, EXPORTER_LABEL, EXPORTER_LEN}` | `Pake::start(Side::Phone, code)` → `finish(device_msg, &exporter)` → `mine()`, `check(mac)` |
| `Fingerprint` (`of(der)`, `hex`, `base64`), `uri::CodeUri` (`parse`, `to_uri`) | identity, the QR code |
| `discovery::{MDNS_TYPE, TCP_PORT, BLE_SERVICE_UUID, advert, read_advert}` | |
| `tls::{Identity, client_config, server_config, peer, exporter, SERVER_NAME, ALPN}` | feature `tls` |

Phone flow for an unknown device: TLS with `client_config(&me, None)` (or the pin from the QR code),
`Hello`, `code.start`, then `Pake::start`, `code.pake`, `finish` with `tls::exporter`, `code.confirm
{mac: mine()}`, check the reply with `check`; pin `tls::peer` from then on.

## Where it differs from the first draft of 1.8 (all written into 1.8)

- `unpair` also for companion and setup (the draft said none, guest; "Forget this device" needs it).
- New error code `exists`; `err` has an optional `reason`.
- Requests without `id` get no reply. Keepalive: something every 30 s, closed after 90 s of silence.
- `role` event has `hue` besides `seed` (picture wallpapers cannot be rendered from the seed).
- Method parameters and results are now spelled out; added methods `flow.cancel`, `wifi.status`,
  `wifi.disconnect`, `bt.*`, `phones.*`, `developer.*`,
  `system.new_wallpaper|keyboard|run_setup|open`, `update.status`.
