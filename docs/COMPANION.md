# Taunus companion app: plan

A phone app, **Taunus**, for Taunus devices: use the phone as the remote, set up a new device, change settings, move
files both ways. **Device side (D0 to D5) is written and unit-tested on a PC, not yet tried on hardware**
(Bluetooth spike steps: `system/link/README.md`). Statements about current behaviour cite the file (section 0 is the
state before this work); everything else is the spec. Revised 2026-12-07 after an interview with the owner; where this differs from an earlier version,
this version wins. Points the owner left to the app agent are listed in section 12.

## Who builds what

| Part | Where | Who |
|---|---|---|
| Phone app (Flutter + Rust core) | `~/Projects/taunix-companion` (own repo) | app agent |
| Device side: daemons, shell, Setup, browser, Settings page | this repo | device agent: sections 1, 2, 10 (D steps), 11 |
| Wire contract: `libs/platform/companion-proto` | this repo, used by the app as a path dependency (`../taunix`) | device agent writes it first, from 1.8; a change to the wire changes 1.8 in the same commit |

## Decisions

- Android 12+ first, iOS later. **Flutter** UI over a **Rust core** (protocol, TLS, pairing, transfers, colours).
  One user. Installed with adb now, F-Droid later.
- The phone can be a device's **only input**: remote, keyboard, touchpad, Wi-Fi setup, passcode entry.
- **Bluetooth** for setup, guests and as fallback; **home Wi-Fi** for paired phones. No cloud, no relay, no VPN work.
- Two roles: **guest** (any phone that types the code on the screen; remote only) and **companion** (added with the
  passcode; everything).
- Tabs: **Remote, Files, Settings**. No Home tab, no assistant, no clock, no calendar. (An assistant using the
  phone's own on-device AI may come later; it would not talk to the device's assistant.)
- The same device service on touch (`tab`) and `tv` form factors.

---

## 0. What exists today

| Need | Exists | Missing |
|---|---|---|
| Network API | none. Services listen on Unix sockets (`session/*/api.toml`); `tdtd` is a debug tool on USB (`tools/tdt/src/bin/tdtd/`) | listener, pairing, encryption |
| Pairing keys | ed25519 identities, pinning, on-device confirm (`tools/tdt/src/keys.rs`) | `tdt` authenticates but does **not encrypt** (`tools/tdt/src/proto.rs`): reuse the ideas, not the wire protocol |
| Discovery | avahi in the image (`image/packages.txt`), started at boot (`system/services/src/bin/taunus-firstboot/services.rs`) | a `_taunus._tcp` service |
| Settings | one `~/.config/taunus/settings.json` (`libs/platform/core/src/settings.rs`), D-Bus radios, service sockets; a checked subset for skills (`session/skills/src/settings.rs`) | one typed API over all of them; change notifications (`docs/TODO.md` 7b) |
| Files, phone to device | Quick Share, encrypted, asks every time (`docs/QUICKSHARE.md`) | device to phone UI, browsing, trusted transfers |
| Files, safe access | `taunus-fs`: home only, dot files invisible (`libs/platform/fs/src/root.rs`, `docs/FILES.md`) | a remote front end |
| Bluetooth | BlueZ in the image (`image/packages.txt`); LE advertising through BlueZ over D-Bus (`third_party/ldrop/crates/ldrop-ble`) | a stream service for phones |
| App lock | per app, asks for the passcode, off without one (`session/shell/src/applock.rs`) | forced lock while a guest is connected |
| Setup | `taunus-setup --if-needed` (`image/rootfs/etc/xdg/labwc/autostart`) | driving it from a phone |
| Remote input | focus engine for keys (`libs/platform/focus`, `docs/DESIGN.md` 18) | key, text and pointer injection from a phone; focus events |
| Theme | tokens in `libs/ui/theme/slint/theme.slint`, colours from a seed (`libs/ui/wallpaper/src/colour.rs`) | a phone version |

---

# Phase 1: features

## 1. Foundations

### 1.1 Pieces

    phone                          device
    +------------------+  BLE L2CAP / Wi-Fi  +---------------+  unix  +--------------------+  sockets, D-Bus
    | Flutter UI       |<------------------->| taunus-linkd  |<------>| taunus-companiond  |--> shell, iwd,
    | Rust core (FFI)  |  TLS 1.3, mutual,   | user          |        | user pad (session) |    BlueZ, wpctl,
    +------------------+  pinned             | taunus-link   |        | settings, files    |    accountsd, voice
                                             +-------+-------+        +--------------------+
                                                     | checks passcode proofs with /run/taunus-authd.pub
                                                /data/link (device key, phones, claimed flag; pad has no access)

| Where | What |
|---|---|
| `system/link` | `taunus-linkd`: Bluetooth and TCP listeners, TLS, code and pairing, roles, forwarding. No device logic. OpenRC service, restarted on exit (`panic = "abort"`) |
| `session/companion` | `taunus-companiond`: the API in 1.8. Started in `image/rootfs/etc/xdg/labwc/autostart` |
| `libs/platform/companion-proto` | message types, framing, version |
| `libs/platform/settings-api` | every setting as name, type, range, tier, how to apply; grows out of `session/skills/src/settings.rs` |
| shell | code and pairing cards, input injection, "text field focused" events, guest lock, "phone connected" indicator |
| browser | "pointer in use" event, "focus the address bar" command |
| Setup | usable entirely from a phone; passcode step; phone becomes companion at the end |
| Settings | Phones page: list, remove, phone access off |

Why two daemons: a single one running as `pad` would let any `pad` program add its own phone (a permanent back door)
or copy the device key. The split stops both. It does not stop a malicious `pad` program from posing as companiond,
and so reading what a phone sends, **including passcode digits typed with the remote** (risk 2).

### 1.2 Finding and reaching the device

| Link | Used by | How |
|---|---|---|
| Bluetooth LE | setup, guests, companions when Wi-Fi fails | linkd advertises a fixed Taunus service UUID (device name, protocol version, L2CAP PSM) and accepts **L2CAP connection-oriented channels**. No Bluetooth bonding: security is TLS above it |
| Home Wi-Fi | companions | avahi publishes `_taunus._tcp`, port 5790, TXT: protocol version only. The app remembers addresses and allows a typed one |

- Identity never comes from discovery, only from the pinned key.
- Bluetooth advertising: while Bluetooth and "Phone access" are on. TCP: only while a companion exists.
- Over Bluetooth fallback a companion gets remote and settings; files need Wi-Fi.
- **Spike first (step D1):** L2CAP channels from an unprivileged user next to A2DP audio, on every device in
  `devices/` that has Bluetooth. If that fails, the fallback is a GATT write/notify byte stream; nothing above the
  byte stream changes.

### 1.3 Transport and encryption

- TLS 1.3 (rustls) over either link, self-signed ed25519 certificates, **both sides pinned** once known. No CA, no
  hostname checks, no resumption data that outlives a removal.
- The Rust core treats TLS as sans-IO over a byte stream: Android's Bluetooth socket (Kotlin, through a platform
  channel) and TCP look the same above it.
- One control connection with JSON lines; over Wi-Fi one extra connection per file transfer (1.8).

### 1.4 Roles

| Role | How a phone gets it | May do |
|---|---|---|
| none | connected, nothing proven | ask for a code, nothing else |
| setup | code, on a device that was never claimed | remote, text, Wi-Fi scan and join |
| guest | code | D-pad, Back, Home, Recents, volume and mute, screen off, text, touchpad. Bluetooth only. No files, no settings |
| companion | end of Setup, or pairing with the passcode | everything |

**Code.** The first time an unknown phone connects, the device shows a 6 digit code; the person types it in the app.
This proves they see the screen (a neighbour in Bluetooth range cannot). The code is checked with a PAKE (SPAKE2)
bound to the TLS exporter, so it cannot be guessed offline and a man in the middle fails. 3 tries per code, then a
new code with growing delay. linkd remembers a guest's key **until the device restarts** (in memory or `/run`).

**QR shortcut.** The code card also shows a QR code with the same 6 digits:
`taunus://code?v=1&c=482913&k=<base64url SHA-256 of the device certificate>`. Scanning replaces typing; the app also
checks `k` against the TLS certificate. Camera permission is asked only when the person taps Scan.

### 1.5 First setup (phone as the only input)

1. A new device advertises over Bluetooth and Setup shows "Use your phone: open Taunus".
2. The phone connects, types the code, becomes the **setup** phone.
3. Who leads is chosen on the phone (`setup.lead`, the device by default) and can change at any time, also on the
   device ("Set up here instead"). Each step exists in one place at a time:
   - **The device leads:** its own Setup screens; the phone is the remote and keyboard. Wi-Fi: the app lists the
     networks the device sees, the password is typed on the phone and sent with `wifi.join`.
   - **The phone leads:** the app has the steps (Wi-Fi, passcode, finish); the device shows "Continue on your
     phone". Display settings keep their defaults.
4. A passcode is **required**. Either way it is set in the window taunus-authd opens on the device (1.7): the
   device draws the pad and checks the digits, so no program of the session types for the person. The phone may
   press that window's keys (`setup.passcode`: digits, back, ok): linkd passes them to authd, which takes them from
   linkd only, only for the setup role, and only while the device has no passcode.
5. When Setup finishes, linkd stores that phone as **companion**, without a further prompt, and sets the permanent
   `claimed` flag.

Only a never-claimed device gives companion for free. Removing every phone later does not reopen this; only a factory
reset does. On touch devices Setup works by touch as today, and a phone is optional.

### 1.6 Pairing a further (or replacement) phone

1. The phone is a guest (1.4) and taps "Make this my companion".
2. The device shows "Pair *name*?" and then the passcode pad.
3. The person enters the passcode with that phone's remote (or by touch).
4. The shell asks `taunus-authd` to sign `attest companion.pair NONCE CODE` (NONCE = hash(phone key, linkd random),
   CODE = the passcode just entered, as in every `attest`); linkd checks the token against `/run/taunus-authd.pub` and stores the phone
   (`libs/platform/core/src/attest.rs`, `system/keyd/src/bin/authd.rs`). No new root code; authd counts wrong codes.
5. The shell refuses `companion.*` purposes on the public `taunus-auth.sock` (`session/shell/src/commands/sockets.rs`,
   `listen_auth`), so no app can raise that prompt.

The QR shortcut (1.4) only replaces typing the code; the passcode step is the same. A lost or wiped phone is replaced the same way: any phone plus the passcode.
Without a passcode: no pairing and **no guests** (the guest lock would be empty); the card says to set one.
Debug builds without a passcode accept a tap, as for `tdt`.

The phone keeps its key in app storage, encrypted with an Android Keystore key.

### 1.7 Trust model

The rule (`CLAUDE.md`): nothing `pad` can write may grant root. authd still takes the passcode only from the shell
and Settings (`system/keyd/src/verify.rs`). What is new: remote key presses can operate the passcode pad, so for
these actions the proof is **knowing the passcode**, no longer standing at the device.

| Tier | Meaning |
|---|---|
| **D** direct | applied at once |
| **C** confirm | the app asks first (fingerprint where listed below) |
| **L** passcode on the device screen | the app opens the flow, switches to the remote, the person enters the passcode there |

| Action | Rule |
|---|---|
| Unlock, app lock prompts, pairing, passcode set/change, factory reset, developer mode on | remote keys allowed |
| Rooted debugging on, allow a new `tdt` computer | remote keys allowed from a **companion** only; refused while any guest is connected and from guests (owner's decision, see risk 2) |

- The app never has its own passcode field: digits are remote key presses on the pad the device draws. The app
  stores and logs none of them.
- **Guest lock:** while any guest is connected, Settings and Files on the device ask for the passcode, as app lock
  does (`session/shell/src/applock.rs`), regardless of the `app_lock` list. It ends when the last guest leaves.
- The assistant stays usable while a guest is connected, but **skills and assistant tools that change
  security-related settings** (app lock, passcode, developer, phones, radios, accounts) are refused
  (`session/skills/src/settings.rs`).
- Without a passcode there are no guests.
- A companion works while the device is locked, files included.
- **Fingerprint in the app** before: power off and restart, deleting device files, adding or removing accounts,
  security settings (browser lock, removing phones, developer off). Falls back to the phone's screen lock. The
  device cannot verify it.
- Rate and size limits in linkd; the privacy pill shows a "phone" entry while one is connected
  (`session/shell/src/privacy.rs`).

### 1.8 Wire protocol and API

The code is `libs/platform/companion-proto` (its README outlines the API); this section and that crate change
together. Protocol version 1.

**TLS.** 1.3 only, ALPN `taunus/1`, server name `taunus` (never checked), self-signed ed25519 certificates, the
client always sends one. A peer is the SHA-256 of its certificate (DER). No tickets or resumption. TCP port 5790;
Bluetooth: LE L2CAP channel on the advertised PSM, no bonding.

**Bluetooth advertisement.** Service data under UUID `9f1c7a52-3b0e-4d5a-9c41-6a7461756e75`: protocol version
(1 byte), PSM (2 bytes, little endian). The device's name is the advertised local name. mDNS: `_taunus._tcp`,
TXT `v=1`.

**Control channel.** UTF-8 JSON objects, one per line ending in `\n`, at most 65536 bytes without it; a longer or
non-UTF-8 line closes the connection. Unknown fields are ignored.

    > {"hello":1,"name":"Pixel 8"}
    < {"hello":1,"role":"none","device":{"name":"Kitchen","form":"tv","claimed":true}}
    < {"ev":"role","p":{"role":"guest","id":"..","build":"..","lang":"de","seed":1234,"hue":0.61,"font":"Inter"}}
    > {"id":7,"m":"settings.set","p":{"name":"volume","value":54}}
    < {"id":7,"ok":{}}            or  {"id":7,"err":{"code":"forbidden","text":"..","wait":30,"reason":".."}}
    < {"ev":"settings.changed","p":{"name":"volume","value":54}}

- A device that speaks another version answers `{"hello":N,"err":{"code":"version",..}}` and closes.
- A request without `id` gets no reply (pointer moves). `p` may be left out when empty.
- Replies may come in another order than the requests.
- The phone sends something at least every 30 s (`status`, or any request); the device closes a connection that
  was silent for 90 s. Setup and guest phones use `{"m":"remote.pointer","p":{"dx":0,"dy":0}}` without `id`.
- `role` is sent after the hello when the phone is already known, on every change of role, and again when `lang`,
  `font` or the wallpaper change. `seed` is the wallpaper id (bit 63: a picture, bit 62: a plain colour), `hue` the
  palette's hue from which `scheme()` makes the colours. Companions also get `addresses` and `port`.

Error codes: `forbidden`, `invalid`, `unsupported` (unknown method), `busy`, `failed`, `rate` (with `wait` seconds),
`version`, `exists` (file transfer). `reason`: `no_passcode`, `code_expired`, `wrong_code`, `needs_flow`.

**Roles** are enforced in **linkd** from a method allow list (`role.rs`); the daemons behind it are never asked to
judge. Over Wi-Fi only companions can call anything; `files.*` is refused over Bluetooth.

| Group | Methods and events | Role |
|---|---|---|
| auth | `code.start` → `{expires}`; `code.pake {msg}` → `{msg}`; `code.confirm {mac}` → `{mac}` | none |
| auth | `pair.request {name}`; event `pair.failed {reason: declined,timeout,busy,no_passcode,failed}` | guest |
| auth | `unpair`; event `role` | setup, guest, companion (`role` also none) |
| remote | `remote.key {key: up,down,left,right,ok,back,home,recents,play_pause; action: down,up}` (device repeats while down; release on disconnect); `remote.text {text}` (at most 4096 characters); `remote.edit {delete: count, enter: bool}`; `remote.pointer {dx,dy}`; `remote.click`; `remote.scroll {dx,dy}`; `remote.address_bar` | setup, guest, companion |
| input state | events `input.focus {active, kind: text,password,url, text?}` (never `text` for passwords), `input.pointer {active}` | setup, guest, companion |
| audio, screen | `audio.get`, `audio.set {volume?: 0..100, mute?}` → `{volume, mute}`, `system.screen_off`; event `audio.changed` | guest, companion |
| setup | `setup.lead {lead?: phone,device}` → `{lead}` (the app asks again now and then: the device can take the lead back); `setup.passcode {do: open,key,close,state; key?: 0-9,back,ok}` → `{set, open}`; `setup.finish` (refused while the device has no passcode) | setup |
| network | `wifi.scan` → Wi-Fi state, `wifi.join {ssid, password?}`; event `wifi.state` | setup, companion |
| network | `wifi.status`, `wifi.disconnect`, `bt.status`, `bt.discover {on}`, `bt.visible {on}`, `bt.action {id, action: connect,disconnect,pair,forget}`, `bt.pair_answer {on}`; event `bt.state` (with `ask {name, code?}` while a device asks to pair) | companion |
| core | `status`, `subscribe {topics: settings,wifi,bt,accounts,speech,update,audio}` (replaces the list; each topic's state follows at once) | companion |
| settings | `settings.schema` → `{settings:[{name,type,tier,tier_off?,flow?,available,min?,max?,choices?,value}]}`, `settings.get {names?}` → `{values}`, `settings.set {name,value}`; event `settings.changed {name,value}` | companion |
| flows (tier L) | `flow.open {flow: passcode,factory_reset,developer,rooted,browser_unlock,aod_no_lock,google}`, `flow.cancel {flow}`; event `flow.done {flow, result: done,cancelled,timeout,failed}` | companion |
| accounts | `accounts.list`, `.add {kind,name,url,user,secret,model}` → `{id}`, `.remove {id}`, `.calendar {account,cal,on}`, `.sync`, `.model {account,model}`, `.login {provider: microsoft,cancel}`; event `accounts.state` (secrets go in, never out) | companion |
| speech | `speech.list`, `.download {code}`, `.cancel {code}`, `.remove {code}`, `.use {code,on}`; event `speech.state` | companion |
| phones | `phones.list` → `{phones:[{id,name,role,added,last_seen,connected,this}]}`, `phones.remove {id}` | companion |
| developer | `developer.computers` → `{computers:[{key,name}]}`, `developer.remove_computer {key}` | companion |
| files | `files.list {path, offset?}` → `{entries:[{name,dir,size,mtime}], next?}`, `.stat {path}`, `.mkdir {path}`, `.rename {path,name}`, `.delete {path}`, `.thumb {path,size}` → `{mime,data}` (base64, edge at most 256) | companion, Wi-Fi |
| system | `system.restart`, `.poweroff`, `.new_wallpaper`, `.keyboard` (show/hide), `.run_setup`, `.open {url or path}`; `update.status`, `.check`, `.install`; event `update.state {phase,version?,percent?,error?}` | companion |

**Code exchange.** SPAKE2, Ed25519 group (crate `spake2` 0.4), password = the six digits, phone = side A with
identity `taunus-phone`, device = side B with `taunus-device`. `k` = HKDF-SHA256(salt = TLS exporter
`EXPORTER-taunus-code`, 32 bytes, no context; ikm = SPAKE2 key; info `taunus code v1`). The phone sends
HMAC-SHA256(k, `phone`), the device answers HMAC-SHA256(k, `device`) only when that was right. `msg` and `mac` are
standard base64 with padding. A wrong MAC: `err` `forbidden`, reason `wrong_code`; `code.pake` again for the next
try while the code lasts.

**Settings names** are what `settings.schema` lists (`libs/platform/settings-api`): `wifi`, `bluetooth`,
`quick_share` (off, 10min, always), `casting_bluetooth`, `casting_airplay`, `casting_spotify`, `assistant_backend`
(auto, claude, ollama, local), `speak_answers`, `volume`, `mute`, `brightness` (0..100), `adaptive_brightness`,
`high_contrast`, `wallpaper_mode` (shape, color, pictures), `wallpaper_collection` (a folder in Pictures › Backgrounds; "" the folder itself), `wallpaper_every` (minutes, 5 unless set), `text_size` (small, default,
large, larger, largest), `font` (Poppins, Inter), `banner_seconds`, `animations`, `navigation` (bar, home_button),
`aod`, `aod_clock` (small, medium, large), `aod_brightness` (dim, medium, bright), `aod_date`, `aod_wallpaper`,
`aod_schedule`, `aod_from`, `aod_until` ("HH:MM"), `aod_no_lock`, `language` (en, de), `location`
({lat,lon,name} or null), `browser_lock`, `developer`, `rooted_debugging`, `launcher_apps` (list), `layout_bounds`,
`ldac`, `form_factor` (auto, tab, tv), `system_bar`, `bar_side` (left, right), `refresh_rate`. A change in the L
direction answers `forbidden`, reason `needs_flow`, with the flow's name in `text`.

**File transfer** (Wi-Fi, companions): a new TLS connection whose first line is a header, then raw bytes.

    > {"put":{"dir":"Downloads","name":"a.jpg","size":123,"sha256":"..","conflict":"ask|keep_both|replace|skip"}}
    < {"ok":{"offset":0}}      then size - offset bytes, then  < {"done":{"path":"..","skipped":false}}
    > {"get":{"path":"Pictures/a.jpg","offset":0}}
    < {"ok":{"size":123,"sha256":".."}}      then size - offset bytes

With a file of that name there: `skip` answers `done` with `skipped` at once, `ask` answers
`{"err":{"code":"exists",..}}`. `keep_both` makes `name (2).ext`. An upload is refused when it would leave less than
64 MiB free; unfinished part files are removed after 7 days. The checksum of a large file takes a
while before `ok` (get) or `done` (put): the device allows 10 minutes of silence, and so should the app. One transfer per connection; any `err` closes it. A `put` resumes when the same
`dir`, `name`, `size` and `sha256` are sent again (`offset` says from where). Paths are relative to the home
folder; no `..`, no names starting with a dot.

`settings.schema` lists the settings this device has, with `available: false` for those stored but inactive (the app
shows them disabled), and keeps old apps working with new devices: unknown entries show as generic rows. Nothing
broadcasts setting changes today, so companiond polls the subscribed topics once a second (radios, Quick Share,
rooted debugging and refresh rate every 5 s), and only while a phone is subscribed.

**Behaviour the app relies on.**

- `wifi.scan` answers when the scan is over (at most about 8 s). `wifi.join` answers `{}` at once; the outcome is in
  `wifi.state` (`error`: `wrong password` or `failed`). `wifi.scan` and `wifi.join` subscribe to `wifi` by themselves
  (the setup phone may not call `subscribe`).
- **Rollback:** after `wifi.join`, `wifi.disconnect` or `settings.set wifi false` sent over Wi-Fi, the phone has 60 s
  to **open a new connection** (or connect over Bluetooth), even if the old one survived; otherwise the device goes
  back.
- `bt.action {id}` takes the `id` of `bt.state`. `bt.discover` stops by itself after 2 minutes, `bt.visible` after
  BlueZ's timeout.
- `files.list` returns `next` when the folder does not fit one line. Links that lead out of home are left out.
- A flow ends with `flow.done` after 2 minutes (`google`: 10, as an account is typed with the remote). One at a
  time: `busy` while the device is asking something else. `rooted` is `forbidden` while a guest is connected.

Backing services: shell (input, flows, screen), `libs/platform/net` (Wi-Fi, Bluetooth), accountsd, taunus-voice,
`taunus-fs` (files), `wpctl`, `taunus-hwd`, `taunus-updated`.

### 1.9 Away from home

Not reachable; the app says so and queues nothing. No relay, no push notifications.

### 1.10 Removal

- Device: Settings > Phones lists companions and guests: name, role, added, last seen. Remove closes live
  connections at once.
- Phone: "Forget this device" sends `unpair` and deletes its key.
- Companions unused for 180 days are removed (guests are only remembered until the restart anyway, 1.4).
- "Phone access" off stops both listeners without forgetting phones. On a device with no other input, the app warns
  that this removes the remote.
- The same warning applies to turning Bluetooth off while the phone is connected over it.
- Factory reset erases `/data`: device key, phones and `claimed` go; phones see a changed key.

### 1.11 Phone technology

- **Flutter** for UI; **Kotlin** platform code for Bluetooth L2CAP, share target, foreground service, Keystore,
  fingerprint, mDNS, volume keys, haptics.
- **Rust core** through `flutter_rust_bridge`: `companion-proto`, rustls, SPAKE2, transfers, and `taunus-wallpaper`
  without its `device` feature, so colours match the device bit for bit.
- Tokens and icons are generated into Dart from `../taunix/libs/ui/theme/slint` by a tool in the app repo, with a
  test that fails on drift.
- F-Droid later: free dependencies only (no Play services), builds from source.
- iOS later: same Flutter UI and core; CoreBluetooth offers L2CAP channels.

## 2. Settings inventory

From `apps/settings/ui` and `apps/settings/src/pages`. "json" is `~/.config/taunus/settings.json`; "cmd" is a shell
control command that makes the change take effect. Tiers as in 1.7. "Cut link" rows must keep a way back: Wi-Fi
rolls back, and the app warns before turning off the link it is using.

### Network and casting

| Setting | Stored / applied today | Remote write needs | Tier |
|---|---|---|---|
| Wi-Fi on/off | iwd over system D-Bus (`libs/platform/net`) | companiond as `pad` | C (cuts the link) |
| Wi-Fi join, password, disconnect | iwd, agent for the password (`pages/network.rs`) | own iwd agent; **roll back after 60 s** if the phone does not return | C |
| Bluetooth on/off, visible | BlueZ over D-Bus; visible only while the page is open | same; visible times out | on/off C (may cut the remote), visible D |
| Bluetooth pair, connect, forget | BlueZ; pairing asks (`PairPopup`) | mirror the question to the phone | D, forget C |
| Quick Share off / 10 min / always | ldropd over session D-Bus; json `quickshare_always` (`libs/platform/quickshare`) | call the same library | D |
| Bluetooth speaker, AirPlay, Spotify (debug) | json `cast_bluetooth`, `airplay_speaker`, `spotify_speaker`; castd follows | write json | D |

### Accounts and assistant

| Setting | Stored / applied today | Remote write needs | Tier |
|---|---|---|---|
| Add iCloud, CalDAV, .ics, Home Assistant, Claude, Ollama | accountsd, `~/.config/taunus/accounts.json` (0600) | `add` request; secrets typed on the phone | D |
| Add Microsoft | device code | show code and link on the phone: works well | D |
| Add Google | page on the device, redirect to `127.0.0.1` there (`session/accounts/src/google/signin.rs`) | new accountsd request taking the redirect captured on the phone; until then | L |
| Remove account, calendar on/off, sync now, Ollama model | accountsd | passthrough | D, remove C |
| Which account answers | json `assistant_backend` | write json | D |
| Speech languages: download, use, remove | taunus-voice; json `speech_languages` | passthrough | D, remove C |
| Read answers aloud | json `speak_answers`, through voice | passthrough | D |

### Display, sound, keyboard, location

| Setting | Stored / applied today | Remote write needs | Tier |
|---|---|---|---|
| Brightness | sysfs backlight, not in json (`libs/platform/core/src/hw.rs`) | write as `pad`; hidden without backlight | D |
| Adaptive brightness, high contrast, wallpaper source | json `adaptive_brightness`, `high_contrast`, `wallpaper_mode`; **stored, not active** (`backend.slint`) | write json; hide until they do something | D |
| New wallpaper | json `wallpaper_seed`, cmd `wallpaper new` | cmd; phone recolours | D |
| Text size | json `text_step`, GTK/foot files, cmd `textsize N` | `write_text_files` + cmd | D |
| Font | json `font`, cmd `font` | json + cmd | D |
| Info banner time | json `hud_seconds` | json | D |
| Animations, navigation bar or home button | json `animations`, `nav_home_button`; cmd `animations`, `nav` | json + cmd | D |
| Always-on display: on, clock size, light, date, wallpaper, schedule, from, until | json `aod`, `aod_*` | json | D |
| Skip passcode after always-on display | json `aod_nolock` (Security page) | turning on loosens | on L, off D |
| Volume, mute | PipeWire via `wpctl` | same | D |
| Language | json `language`; programs follow | json | D |
| Show/hide on-screen keyboard | cmd `keyboard toggle` | cmd | D |
| Location | json `location` {lat, lon, name} | json; phone can fill it from GPS or a map | D |

### Security, power, about, developer, setup

| Setting | Stored / applied today | Remote write needs | Tier |
|---|---|---|---|
| Passcode set/change/remove | authd, `/data/keys/authd` (root) | nothing: open Settings > Security on the device | L |
| App lock (browser) | json `app_lock` | json | on D, off L |
| Screen off | cmd `screenoff` | cmd | D |
| Restart, power off | `taunus-hwd` | same socket; warn that power off cannot be undone remotely | C |
| Update check / install | `taunus-updated`, signed images only | same socket | D / C |
| Run Setup again | spawns `taunus-setup --all`; json `setup_seen` | spawn | C |
| Factory reset | shell + authd with passcode | cmd `factory-reset` | L |
| Developer mode on / off | json `developer`; shell asks | cmd `developer ask` / `developer off` | on L, off C |
| Rooted debugging on / off | authd, `/run/taunus-rootdebug` | cmd `developer root ask` / `off` | on L, off C |
| Allowed computers | `~/.config/taunus/tdt-authorized` | remove + cmd `developer root refresh`; adding is on the device | remove C |
| Launcher apps, layout bounds, LDAC | json `launcher_apps`, `layout_bounds`, `bluetooth_ldac` (need developer mode) | json | D |
| Form factor override | json `form_factor`, after restart | json | C |
| System bar and its side | json `system_bar`, `bar_side`; cmd `bar` | json + cmd | D |
| Refresh rate | `taunus-hwd`; not stored | same socket; only if the profile has it | D |

Not settings today, so not "modifiable" yet: time zone (fixed to Europe/Berlin at first boot,
`system/services/src/bin/taunus-firstboot/services.rs`; changing it needs a new root request) and the device name (hostname
and `machine-info`; needs the same). Both are listed as F16.

## 3. Feature list

P0 first release, P1 next, P2 later.

| # | Feature | Prio | Needs |
|---|---|---|---|
| F1 | Link: discovery, TLS, Bluetooth and Wi-Fi, code, guest and companion roles, pairing | P0 | linkd |
| F2 | Remote: D-pad, Back, Home, Recents, volume, mute, screen off and power; hold to repeat, vibration; phone volume keys on the Remote tab | P0 | shell input |
| F3 | Text field on the phone only while a field is focused on the device | P0 | focus events |
| F4 | Touchpad while the browser uses the pointer; Back closes it and focuses the address bar | P0 | browser events |
| F5 | First setup from the phone (1.5) | P0 | Setup, F1 to F3 |
| F6 | Several devices with a switcher | P0 | F1 |
| F7 | All direct, confirm and passcode tier settings; radios with rollback | P0 | `settings-api` |
| F8 | Accounts from the phone (passwords and API keys typed on the phone) | P0 | F7 |
| F9 | Send files, photos, text and links: from the app and the share sheet; resume; no prompt on the device | P0 | `taunus-fs` |
| F10 | Browse the device's files (list or grid with thumbnails), download, rename, delete | P0 | `taunus-fs` |
| F11 | Paired phones: list, remove, phone access off; guest lock | P0 | F1 |
| F12 | "Send to phone" on the device (arrives while the app is open) | P2 | F9 |
| F13 | Now playing and transport for casting | P2 | castd |
| F14 | Quick tiles and widget | P2 | |
| F15 | Open a link or paste text directly (beyond the share sheet) | P2 | |
| F16 | Rename the device, set the time zone | P2 | new root request |

Dropped: assistant (text and voice), clock and alarms, calendar, Home dashboard, relay, background connection for
alerts. Never: live camera or microphone, remote shell (that is `tdt`), anything that grants root.

File transfer details:

- Encrypted in transit by TLS. **Not** encrypted at rest on the device (no disk encryption found in `system/` or
  `image/packages.txt`).
- All paths go through `taunus-fs`: home folder only, no dot files, so settings, accounts and keys are never
  reachable. Default target `~/Downloads`. Nothing is overwritten without a choice (Keep both, Skip, Replace).
- Written under a hidden partial name, renamed when complete, SHA-256 checked, resumable by offset. Free space
  checked first.
- A running transfer holds `taunus_core::lifecycle::busy()` where an app is involved; companiond itself is a
  daemon and survives the assistant ending apps (the limit in `docs/FILES.md`).
- Quick Share stays: it is the way for phones that are not paired.
- Android keeps a foreground service **only while a transfer runs**; otherwise the app connects only while open.

---

# Phase 2: UI plan

Source: `libs/ui/theme/slint/theme.slint`, `motion.slint`, `docs/DESIGN.md`.

**Colour.** The app takes the paired device's `wallpaper_seed` and runs the same `scheme()`
(`libs/ui/wallpaper/src/colour.rs`): `background` = hsv(h, .30, .075), `surface` = hsv(h, .22, .13),
`surface-high` = hsv(h, .18, .19), `accent` = hsv(h, .45, .80) raised until 4.5:1, `on-accent` by contrast.
Derived: `text` #f3f2f5, `text-dim` 62 %, `text-faint` 38 %, `outline` 9 %, `pressed` 10 %, `accent-soft` 18 %,
`danger` #ff8f87 on #3b0907, `scrim` black 48 %, `glass-tint` surface 50 %, `glass-edge` white 12 %. Dark only.
Not Android Material You: the colours are the device's. A new wallpaper cross-fades the app too. Before connecting:
the defaults in `theme.slint` (accent #8eb1ec, background #0f1115).

**Wallpaper.** Rendered on the phone from the seed at the screen's size, sharp and blurred (sigma 44), cached. Same
palette; the shapes are composed for the other aspect (check the look early).

**Type.** Poppins or Inter as set on the device, files from `theme/slint/fonts` (OFL). The phone is held closer
than the display, so use the base ("Small") sizes in sp and let Android's font scale do the rest, not the device's
text step: caption 12, body 15, headline 18, title 24, display 64. Weights as DESIGN 3.

**Shape and space** (px become dp): card 28, group 20, field 14, buttons pill; 8 grid; screen margins 16; row
inset 20; row at least 56; target at least 48; icon 24; chip 36 with 22 glyph.

**Motion.** One curve, cubic-bezier(0.2, 0, 0, 1); 120 / 240 / 380 ms. Push from the right (+30 %), page below
-12 % and fades; dialogs 0.96 to 1; Hero flights as in Display. Follow the phone's "remove animations".

**Icons.** The Material Symbols Rounded SVGs in `theme/slint/icons`, converted to vector drawables. Category chip
colours as DESIGN 4.

**Rules kept:** wallpaper and glass only on the "shell-like" screen (welcome); other screens opaque. One
filled button per view. Confirmations are a Dialog (D2). Disabled rows 38 % (D12). Footers in `text-dim` (D6).
Say "the device".

**Language.** English or German, following the connected device's `language`; the phone's before any connection.

**Layout.** Adaptive: portrait and landscape, phone and tablet. From 600 dp width the bottom bar becomes a side rail,
Settings and Files show list and detail side by side, and the remote keeps a thumb-sized pad.

## 5. Navigation

    Welcome -> Connect (find, code)
    Tabs: Remote (start) | Files | Settings
      Header on every tab: device name (switcher) and a gear (app settings)
      Files    -> folder (push), Transfers
      Settings -> one page per device settings page, sub-pages push
    Share sheet (from any Android app) -> Send

A **guest** sees only the Remote screen, without tabs, plus "Make this my companion".
Android back does what the header arrow does (DESIGN 11, 18.5). Tabs keep their scroll position and stack.

## 6. Screens

### Welcome and connect

    +------------------------------+   +------------------------------+
    |        (wallpaper)           |   | < Add a device               |
    |   Taunus                     |   | Nearby                       |
    |   Control your device from   |   | [Living room       new     >] |
    |   this phone.                |   | [Kitchen                   >] |
    |   [      Add a device      ] |   | (Enter address)              |
    +------------------------------+   +------------------------------+
    then: "Type the code shown on the device"  [ _ _ _ _ _ _ ]  (Scan QR)

### Devices and app settings

    +------------------------------+   +------------------------------+
    | < Devices                    |   | < App                        |
    | [* Kitchen    Wi-Fi        ] |   | [Forget this device...     ] |
    | [  Office     Bluetooth    ] |   | [Version              1.0  ] |
    | [+ Add a device            ] |   |                              |
    +------------------------------+   +------------------------------+

### Remote

    +------------------------------+   +------------------------------+   +------------------------------+
    | Living room v         (gear) |   | Living room v         (gear) |   | Living room v         (gear) |
    | (screen off)        (power)  |   | [Type here...       (enter)] |   | +--------------------------+ |
    |            ( ^ )             |   |            ( ^ )             |   | |                          | |
    |      ( < )  (OK)  ( > )      |   |      ( < )  (OK)  ( > )      |   | |         touchpad         | |
    |            ( v )             |   |            ( v )             |   | |                          | |
    |   (Back)  (Home)  (Recents)  |   |   (Back)  (Home)  (Recents)  |   | +--------------------------+ |
    |   (vol -)  (mute)  (vol +)   |   |        phone keyboard        |   |   (Back)  (vol -)  (vol +)   |
    |   Remote    Files   Settings |   |                              |   |   Remote    Files   Settings |
    +------------------------------+   +------------------------------+   +------------------------------+
          normal                           device field focused               browser uses the pointer

- The text field appears on `input.focus` and goes away with it. Password fields show dots and a reveal button.
- Touchpad: drag moves, tap clicks, two fingers scroll. Back closes it and sends `remote.address_bar`.
- "power" opens Restart / Power off (fingerprint). Guests have no power button.

### Files

    +------------------------------+
    | Files    (grid)   (Transfers)|
    | Home > Pictures              |
    | [(dir) Screenshots        >] |
    | [(img) IMG_2041.jpg  2 MB  ] |
    | [(aud) song.mp3      5 MB  ] |
    |                        ( + ) |
    |   Remote    Files   Settings |
    +------------------------------+

Tap a file: Download, Share, Rename, Delete (menu). Long press selects several. `+`: send from phone, new folder.

### Transfers and the share-sheet target

    +------------------------------+   +------------------------------+
    | < Transfers                  |   | Send to Kitchen         (x)  |
    | Sending                      |   | [(img) 3 photos     8 MB  ]  |
    | [IMG_2041.jpg  =====-- 71% ] |   | [Folder       Downloads  >]  |
    | Done                         |   | [Show on device      (  o)]  |
    | [report.pdf   to Downloads ] |   |          (Cancel)  [Send]    |
    | [video.mp4    failed, Retry] |   +------------------------------+
    +------------------------------+

Shared text or a link offers "Open on the device" or "Save as a file".

`(grid)` switches between list and grid; the grid shows thumbnails. Opening a shared link or text "on the device"
is part of F9.

### Settings root

    +------------------------------+
    | Settings                     |
    | [Wi-Fi         HomeNet    >] |
    | [Bluetooth     On         >] |
    | [Casting                  >] |
    | [Accounts      3          >] |
    | [Assistant                >] |
    | [Display / Sound /        >] |
    | [Language / Location      >] |
    | [Security / Power / About >] |
    | [Developer   (if on)      >] |
    +------------------------------+

Same groups, order, icons and chip colours as `apps/settings/ui/app.slint`; the sidebar becomes this list.

### Wi-Fi and Bluetooth

    +------------------------------+   +------------------------------+
    | < Wi-Fi                      |   | < Bluetooth                  |
    | Connected                    |   | [Bluetooth           (  o)]  |
    | [Wi-Fi               (  o) ] |   | [Visible             (o  )]  |
    | [(w3) HomeNet      (check) ] |   | Devices                      |
    | [(w2) Guest  lock          ] |   | [(hp) Headphones Connected]  |
    | footer: changing the network |   | [(ph) Phone       Paired  ]  |
    | can disconnect this phone    |   +------------------------------+
    +------------------------------+

### Casting

    +------------------------------+
    | < Casting                    |
    | Quick Share                  |
    | [Off | 10 min | Always]      |
    | [Bluetooth speaker    (  o)] |
    | [AirPlay              (  o)] |
    +------------------------------+

### Accounts, add, detail

    +------------------------------+  +------------------------------+  +------------------------------+
    | < Accounts           (Sync)  |  | < Add account                |  | < Home Assistant             |
    | [ole@...   2 calendars    >] |  | [Google    on the device  >] |  | Connected                    |
    | [Claude                   >] |  | [Microsoft                >] |  | [Use for assistant    (  o)] |
    | [Home  error: offline     >] |  | [iCloud, CalDAV, link     >] |  | [Work calendar        (  o)] |
    | [+ Add account             ] |  | [Home Assistant, Claude   >] |  | [Remove account...         ] |
    +------------------------------+  +------------------------------+  +------------------------------+

The add form is a Popup with labelled fields (DESIGN 10), "Checking..." with a spinner, error under the field.

### Assistant settings

    +------------------------------+
    | < Assistant                  |
    | [Read answers aloud   (  o)] |
    | On the device                |
    | [Deutsch   46 MB      (  o)] |
    | Download                     |
    | [Francais  42 MB      30 % ] |
    +------------------------------+

### Display and always-on display

    +------------------------------+   +------------------------------+
    | < Display                    |   | < Always-on display          |
    | [Brightness  ======---     ] |   |   [ preview: 18:42 ]         |
    | [New wallpaper            >] |   | [Always-on display    (  o)] |
    | [Text size   Default ..o.. ] |   | [Clock size    Medium .o.  ] |
    | [Font        Poppins      >] |   | [Brightness    Medium .o.  ] |
    | [Always-on display     On >] |   | [Date / Wallpaper     (  o)] |
    | [Navigation, Animations    ] |   | [Schedule             (  o)] |
    | [Info banner  3 s          ] |   | [From 07:00   Until 23:00  ] |
    +------------------------------+   +------------------------------+

### Sound, language and keyboard, location

    +------------------------------+  +------------------------------+  +------------------------------+
    | < Sound                      |  | < Language & keyboard        |  | < Location                   |
    | [Volume  ====----     54 % ] |  | [English              (o)  ] |  | [Search a town...          ] |
    | [Mute                 (o  )] |  | [Deutsch              ( )  ] |  |  [ map with centre pin ]     |
    |                              |  | [Show keyboard on device   ] |  | [Use this place]  (My place) |
    +------------------------------+  +------------------------------+  | [Remove location           ] |
                                                                        +------------------------------+

Remote volume changes never play a test sound.

### Security, power, about

    +------------------------------+  +------------------------------+  +------------------------------+
    | < Security                   |  | < Power                      |  | < About                      |
    | [Passcode  On             >] |  | [(moon) Turn screen off    ] |  | [Device      Echo Show 8   ] |
    | [Lock browser         (  o)] |  | [Restart...                ] |  | [Storage  3.4 of 3.6 GB    ] |
    | [Skip after always-on (o  )] |  | [Power off...  (red)       ] |  | [IP, Build                 ] |
    | Phones                       |  |                              |  | [Check for update          ] |
    | [This phone   Companion   >] |  |                              |  | [Set up again...           ] |
    +------------------------------+  +------------------------------+  | [Factory reset... (red)    ] |
                                                                        +------------------------------+

### Developer

    +------------------------------+
    | < Developer                  |
    | [Developer mode       (  o)] |
    | [Rooted debugging        >] |
    | [Launcher apps            >] |
    | [Layout bounds, LDAC       ] |
    | [Form factor  Auto|Tab|TV  ] |
    | [System bar, Refresh rate  ] |
    | Allowed computers            |
    | [laptop  0a1b:...  Remove >] |
    +------------------------------+

### Passcode flow sheet (every tier L row)

    +------------------------------+
    |   Enter the passcode         |
    |   on Living room's screen.   |
    |            ( ^ )             |
    |      ( < )  (OK)  ( > )      |
    |            ( v )             |
    |       (Back)    (Cancel)     |
    +------------------------------+

Closes with a toast on `flow.done`, or says it was cancelled or timed out (2 minutes).

## 7. Pairing flow

    phone                            device
    guest remote                     (anything)
    [Make this my companion]   ->    "Pair 'Pixel 8'?"  then the passcode pad
    passcode flow sheet        ->    digits entered with the remote
    "Paired", name the device  <-    event role {companion, addresses, port}

Failures, each with "Try again": code wrong or expired, declined, wrong passcode with authd's wait time, no passcode
set, device key changed (stop; offer only Forget).

## 8. Empty, offline, loading and error states

Pattern: DESIGN 12 (`EmptyState` card, inline errors in `danger`, spinner with one line, `Toast` for done).

| Where | State | Shows |
|---|---|---|
| Any tab | connecting | subtitle "Connecting..." and spinner; last values greyed |
| Any tab | offline | banner "Can't reach Kitchen" + (Try again) (Enter address) |
| Files, Transfers | Bluetooth only | "Files need Wi-Fi" |
| Any | Bluetooth off or permission missing | what to enable + button to Android settings |
| Any tab | removed | "This phone was removed" + [Pair again] |
| Any tab | device key changed | "This is not the device you paired" + (Forget) |
| Any tab | version too new or old | which side to update |
| Settings | inactive setting | disabled row, "not available yet" |
| Files | empty folder | "Nothing here" + [Send files] |
| Transfers | interrupted | "Paused, 71 %" + Resume; failed with reason |
| Wi-Fi change | phone lost the device | "Waiting for the device... it returns to the old network in 60 s" |
| Restart, update | expected outage | full-page spinner, reconnects by itself |

## 9. Components, mapped to Taunus widgets

| Taunus (`libs/ui/theme/slint`) | Flutter | Phone change |
|---|---|---|
| `Theme`, `Icon` | `TaunusTheme`, `TaunusIcons` (generated) | dp/sp, colours from seed |
| `PageHeader`, `Page` | same names | header stays while scrolling (D1) |
| `ListGroup`, `ListRow`, `ControlRow`, `Trailing` | same | |
| `Button`, `IconButton` | same | |
| `Switch`, `Slider`, `StepSlider`, `Segmented`, `TimePicker` | custom, not Material defaults | slider 52 thick, icon inside |
| `TextField`, `Dialog`, `Popup`, `Menu`, `Toast`, `Spinner`, `Chip` | same | popup top-anchored (D3) |
| `Wallpaper`, `Glass` | same | welcome only; pre-blurred image |
| `PushStack`, `PushPage` | page transitions | |
| `MapView` | `MapView` | same tile source as Location |
| not in the theme | `TabBar`, `SideRail`, `EmptyState`, `Banner`, `TransferRow`, `DPad`, `Touchpad`, `CodeField` | |

Accessibility labels (TalkBack) on every control.

## 10. Implementation order

Device (D) and app (A) work in parallel; the app starts with UI against an in-app fake device and moves to
`companion-proto` when D0 is done.

| Step | Content | Done when |
|---|---|---|
| D0 | `companion-proto` from 1.8, first of all | round-trip tests; the app builds against it |
| D1 | Bluetooth spike (1.2), then linkd: both listeners, TLS, code, roles, allow list | a PC test client gets guest over Bluetooth; negative tests per role |
| D2 | Shell input injection, refused prompts, focus and pointer events, guest lock; companiond remote and audio | a guest drives the UI; rooted prompt ignores a guest's input |
| D3 | Pairing with attest, Setup path, Settings > Phones, removal, expiry | fresh device set up with only a phone |
| D4 | `settings-api` (skills moves onto it), settings, network with rollback, accounts, flows | every row of section 2 works |
| D5 | Files, thumbnails, transfers; discovery on Wi-Fi | resume after a dropped connection |
| A1 | Flutter project, Rust bridge, theme generator, fake device | runs on the phone by adb |
| A2 | Connect, code, Remote with text and touchpad, switcher | drives a real device (needs D2) |
| A3 | Setup path, pairing | needs D3 |
| A4 | Settings pages, fingerprint | needs D4 |
| A5 | Files, transfers, share sheet | first release; needs D5 |

Device rules as usual: new strings through `tools/add-translation.py` (en, de), programs in
`tools/xtask/src/programs.rs`, image checks in `check.rs` (linkd user, `/data/link` mode), files under 300 lines,
nothing hard-coded per device. The user tests UI on hardware.

## 11. Risks

1. **New listeners reachable by radio and LAN.** Keep linkd tiny and unprivileged, allow list per role, fuzz the
   framing and the pre-authentication messages, security review before release.
2. **Passcode digits pass through `pad` processes** when typed with the remote, and the shell learns "this input is a
   companion's" from those processes. Malicious `pad` code that recorded the passcode could pose as a companion and
   approve rooted debugging itself. This weakens the `CLAUDE.md` rule that nothing running as `pad` may lead to
   root. The owner accepted it so that a phone-only device can do everything. Revisit if linkd can ever feed input to
   the shell without passing through `pad` (see also `docs/TODO.md` "UI taps are not proof").
3. **A stolen unlocked companion phone** has files and settings up to `pad` level. Fingerprint, the passcode for
   tier L and removal limit it.
4. **Guests** can open any app but Settings and Files: browser, assistant (calendar, home control), casting.
5. **Bluetooth L2CAP** is unproven on these devices (spike in D1); coexistence with audio and Wi-Fi.
6. **Existing trust gaps** (first passcode without presence proof, virtual input) weaken pairing.
7. **Locking yourself out** on a phone-only device: radios off, phone access off, power off. Warnings and rollback.

## 12. Chosen by the app agent

The owner left these open ("you choose"); change them if wrong.

1. No passcode means no guests.
2. Over Bluetooth, companions get remote and settings, not files.

## 13. Chosen by the device agent

1. `remote.*` and `flow.*` go from linkd to the **shell** directly; everything else to companiond; the Phones page
   talks to linkd. One local socket (`/run/taunus-link/local.sock`, `libs/platform/companion-ipc`), session user
   only; the first shell and companiond to attach keep their place.
2. The setup role exists only while the device is unclaimed and Setup is not finished; the claim happens when the
   shell reports Setup done.
3. linkd checks the pairing token itself. Debug builds without a passcode allow guests and pair on a tap.
4. Rooted-debugging and new-computer prompts take phone input only from a companion while no guest is connected;
   held keys are released before such a prompt opens.
5. Guest lock: Settings, Files and the file chooser. The shell writes `$XDG_RUNTIME_DIR/taunus-guest` for skills.
6. The code card is not modal and wakes the screen; the pairing dialog sits under the lock screen (unlock first).
7. The default Bluetooth pairing agent belongs to whoever makes the device visible.
8. Flows open the device's own screens (Settings for `passcode` and `google`, the existing dialogs for the others).
