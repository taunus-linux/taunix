# taunus-companiond

The session side of the companion app: answers what a paired phone asks that is not input. It runs
as the session user, started by labwc's autostart, and connects to `taunus-linkd`, which has already
checked the phone's role. The methods, events and file transfers are specified in
`docs/COMPANION.md` 1.8; their types are in `libs/platform/companion-proto`.

| File | Answers |
| --- | --- |
| `methods.rs` | dispatch, `audio.*`, `settings.*`, `subscribe` |
| `topics.rs` | events for subscribed state |
| `net.rs` | `wifi.*`, `bt.*`, undoing a network change that lost the phone |
| `services.rs` | `accounts.*`, `speech.*` (their daemons' sockets) |
| `system.rs` | `status`, `system.*`, `update.*`, `developer.*` |
| `setup.rs` | `setup.lead`, `setup.finish` |
| `files.rs`, `thumb.rs` | `files.*` below the home folder |
| `transfer.rs` | uploads and downloads |
| `look.rs` | name, form, language and colours told to the phone |

`taunus-companiond --socket PATH` connects to another linkd socket, for runs on a PC.
