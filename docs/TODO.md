# Taunus Linux TODO

Open work for Taunus Linux (Rust/Slint programs in `apps/ session/ system/ libs/`, tools in `tools/`, image in `image/`). 2026-11-25.

Line numbers are from the review and may have moved. "(unconfirmed)" means the review called it plausible, not proven.

## 1. Done, not yet tested on the device

- [x] **`pad` leaves the `input` group**: hardware keys and power go through the root service `taunus-hwd` (`system/services`); doas is gone.
- [x] **Factory reset behind the passcode**: `factory-reset CODE` in `taunus-authd`.
- [x] **Macropad, Flatpak, portals removed; app IDs `org.taunus.*`, D-Bus agent paths `/org/taunus/*`**.
- [x] **Experimental refresh rate** setting (Settings › Developer › Experimental features): enabled by `[display.refresh]` (control file, min, max) in `device.toml`, else greyed out; `taunus-hwd` `refresh <Hz>` writes the file. athena has no variable refresh rate (greyed out); the enabled path has not run on any device.
- [x] **Device profile** (`devices/<id>/`, crate `libs/platform/device`), **sbin scripts in Rust** (`system/services`: usb, datamount, firstboot, flash (static), resolvconf, hwd, poweroff/reboot), **audio via ALSA UCM**.
- [x] **Debug-only packages** (`@debug`: libinput-tools, evtest, wayland-utils, fastfetch, wlr-randr, firefox).
- [x] **Release tdtd refuses everything but `info` while locked** (user daemon). Root daemon: see P1.
- [x] **`taunus-flash` "verify failed" on the system partition**: processes still ran from the old root during the write (init logged `pad` in again), and ext4 stamped its errors into the new superblock. Now init is paused and every process stopped first (`system/services/src/quiesce.rs`). Verified on athena 2026-12-07 (`ok=1`, no ext4 errors, filesystem grown); not yet through an over-the-air update.

Follow-ups from that work:

- [ ] **PipeWire node names under UCM unverified**: the privacy fixture assumes `alsa_input.platform-sound.HiFi__Mic__source` → check `pw-dump` on the device and fix the fixture/matching (`libs/platform/privacy`)
- [ ] **`50-athena.conf` match unverified**: matches `alsa.card_name`; if the rule doesn't apply, match `api.alsa.card.name` or the node name (`devices/athena/overlay/etc/wireplumber/wireplumber.conf.d/50-athena.conf`)
- [ ] **After `sync`, the running session keeps the `input` group** until the next login → note in the sync output, or restart the session
- [ ] **`apk del` in sync can fail quietly** when another package still needs the removed one → check the result (`tools/xtask/src/sync.rs`)
- [ ] **Firefox prefs ship in release** although Firefox is debug-only → move `image/rootfs/usr/lib/firefox/.../taunus.js` to a debug-only place
- [ ] **Still athena-only in the build**: tools/xtask/src/flash.rs and the Wi-Fi firmware copy in image/build-rootfs.sh; the kernel steps (devices/athena/kernel) still assume TECHO5
- [ ] **Bluetooth Now Playing, one volume, LDAC (Developer)**: untested with a phone. Check: the view opens on play,
  the buttons, the phone's slider and the device's keys move the same level, LDAC is offered and decodes
  (`/tmp/taunus-castd.log` names the codec; `/proc/$(pidof wireplumber)/maps` shows `spa-ldac`)
- [ ] **Now Playing album art** (castd `cover.rs`, obexd): untested; needs a phone that offers AVRCP cover art
  (the player shows `ObexPort`; Android: Developer options › Bluetooth AVRCP version 1.6, then reconnect)
- [x] **Skills for the assistant** (docs/SKILLS.md): signed Ruby bundles in `skills/`, `taunus-skillsd` runs them sandboxed (namespaces, seccomp, broker); Claude and the local model call them; Settings › Accounts › Claude switch "Use Claude for the assistant"; first skill: weather. Try "what's the weather in Berlin" in Chat and by voice, with and without Claude
- [x] **Settings › Location** (page 11): search (Nominatim) and an OpenStreetMap map (`libs/ui/map`, theme `MapView`, also in the gallery); offline → Wi-Fi notice with "Not now"; settings.json `location`. Skills get it with `"location": true`; the weather skill without a place uses it and fails without one. Not in Setup (onboarding is rewritten later). Try: pick a place, drag/zoom the map, ask "what's the weather?"
- [x] **Speech recognition on Vosk**: a small model per language (`libs/media/speech`), downloaded by taunus-voice from Settings › Display › Speech recognition; up to two in use, each question goes to both while it is spoken and the surer one wins (`session/voice/src/recognize.rs`). Untested on the device
- [x] **Spoken answers** (`session/voice/src/tts/`): Piper voices (one per language, downloaded with its speech model) on Alpine's onnxruntime via `ort` (load-dynamic; tract cannot run the VITS graph), espeak-ng phonemes, sentence by sentence through pw-play; shell panel "Speaking" + stop. Settings › Display › Speech › "Read answers aloud". Untested on the device: no inference ran yet (onnxruntime is not on the PC); first try at low volume

## Raspberry Pi 4 (rpi4, rpi4-touch; notes: docs/ports/rpi4.md)

- [ ] **Start the image on a Pi** and fix what the open questions in docs/ports/rpi4.md turn up (firmware loads `vmlinuz-rpi`, `vc4` before the splash, GPU rendering, sound card, `rpi4-touch` orientation and controller name)
- [ ] **Grow `/data` to the card** at the first start (the user partition is 2 GiB): extend the DOS partition and `resize2fs`
- [ ] **`tdt` for release builds without USB**: a Pi 4 has no USB gadget port; rooted debugging needs a network path with the same checks (pinned keys, passcode)
- [ ] **Updates without `deploy`**: `taunus-flash` writes GPT partitions; a Pi image needs its own update (write the root partition from the running system, boot files too) or a new card
- [ ] **HDMI-CEC remote input**, analog and USB audio, camera connector
- [ ] **`xtask deploy`/`flash` and `taunus-flash` still assume a flash device with GPT names**: refuse clearly for `rpi4*`

## 2. Security: release blockers (P0)

Done, not yet tested on the device (see D18-D21):

- [x] **Peer check can be raced**: `verify::request` (authd, keyd) checks the peer, refuses data sent before its `ready`, and takes only bytes the checked pid sent (SCM_CREDENTIALS); clients wait for `ready`.
- [x] **authd is the only passcode holder**: lock screen, app lock and Settings ask authd (`status`, `check`, `passcode`); its persistent counter covers all of them; Settings no longer writes the pad hash and deletes the old one; no pad-file fallback (authd imports an old pad copy once).
- [x] **Settings no longer fails open**: no authd, no change; prompt lengths come from authd.
- [x] **Wrong-code counter**: counted before the check, refused when it cannot be stored, kept in memory too, `fails` rewritten in place.
- [x] **Root daemon squatting/relay**: root port 578 (<1024); protocol v2: both sides sign role + both keys + both nonces; each daemon has a key (root: `/data/keys/tdtd-root/key`), the PC pins it (`~/.config/tdt/known_hosts`, `tdt forget HOST`).
- [x] **authd stall**: 2 s deadline per request; passcode records with more than 1,000,000 rounds are refused.
- [x] **Bluetooth agent**: says yes only to the device the user is pairing in Settings, while it pairs; everything else `org.bluez.Error.Rejected`.
- [x] **Bluetooth passkey comparison**: also for a pairing the user starts, the code is shown and has to be confirmed (not yet tried with a phone). BlueZ 5.86 defaults checked: `JustWorksRepairing = never`, `SecureConnections = on`.
- [x] **The passcode changes only in authd's window**: `passcode open on|change|off` starts `taunus-pinpad` (system/pinpad; own user `taunus-pin`), which reads the grabbed touchscreen and remote itself and sends codes to authd over a socket pair; Settings and the shell cannot set it any more, so no program of the session can set the first one either. **Not run on the device yet**: the grab, the touch mapping (athena: unit-tested as the identity), EGL as another user, the Wayland socket handed over as `WAYLAND_SOCKET`.
- [ ] **Passcode window**: no arrow-key focus (a remote types digits and confirms); the compositor draws the window, so it can show something else over it or read the digits from screen capture (it proves a person is there, not secrecy); a device that connects while it is open is not taken; the phone's keys (setup) come over a second socket pair, one word a line.
- [ ] **Setup from the phone** (docs/COMPANION.md 1.5): rewritten (`setup.lead`, `setup.passcode`, `setup.finish`; `taunus_core::setup_link`; `apps/settings/src/setup_phone.rs`; phone `setup_screen.dart`, `setup_keypad.dart`). Tests pass; not run on a device: linkd as an authd peer (non-dumpable, `/usr/local/sbin/taunus-linkd`), the keys reaching the window, the code card now centred (`taunus-code` has no anchor), a release build without a passcode.

Open:

- [ ] **A keyboard that wants a code typed cannot pair**: `display_passkey` does nothing → show the code in Settings (`libs/platform/net/src/pairing.rs`)

## 3. Security (P1)

Done, not yet tested on the device (see D22-D25):

- [x] **Release `sync` onto an old image**: drops sshd, `authorized_keys`, the serial root login, alpine-base/openssh from world (busybox-suid goes with the release set); apk errors stop the sync; checks bbsuid/sshd/keys are gone. Old root services run until the reboot.
- [x] **Debug: pad could grant itself root**: `root refresh` only removes computers; a computer joins only when the user allows it on the device (`developer_root_add`); no root daemon takes connections from the device itself (debug too).
- [x] **Root daemon while locked**: release refuses everything but `info` while locked, like the user daemon (asks the session user's shell socket).
- [x] **Browser `window.open`**: http/https only, through `load_uri`.
- [x] **Devtools layout dump**: password fields show only their length.
- [x] **llama-server**: random API key per start (`--api-key-file`, 0600 in the runtime dir), sent as `Authorization`.
- [x] **Rooted-debugging expiry**: `expires` is CLOCK_BOOTTIME seconds (authd, tdtd, `state()`); Settings converts for display.
- [x] **Build type in the binaries**: authd, shell, settings, tdtd carry `taunus-build-type=…`; `check_rootfs` checks it. The loopback exception stays: only the tests bind tdtd to loopback, OpenRC never does.
- [x] **Microphone indicator**: the passive listener is matched by `pipewire.sec.pid` → the process's (or its parent's) exe is taunus-voice.
- [x] **Rescue shell**: only in debug builds (`/etc/taunus-build`); release prints a reflash hint.
- [x] **Setuid files**: a release image has three (dbus launch helper, unix_chkpwd, wall); first boot clears their bits, `check` fails on a new one.
- [x] **Passcode delay and the wall clock**: the delay also has to pass on the boot clock while authd runs.

Open:

- [ ] **A restart plus a clock set forward skips the passcode delay**: `Guard::start` could hold the stored delay on the boot clock again (a restart during a wait then waits anew)
- [ ] **`cargo xtask sync` can restore setuid bits** when apk replaces dbus, linux-pam or util-linux-misc (first boot clears them) → clear them after `apk add` too

## 4. Bugs

- [ ] **iwd crash on Wi-Fi off** (athena, seen once 2026-12-06): iwd died when Settings switched Wi-Fi off, cause unknown. It is now restarted (`image/rootfs/etc/conf.d/iwd`), which turns Wi-Fi back on; the signal is in `/var/log/messages` (supervise-daemon). While iwd is down, `libs/platform/net` retries D-Bus activation about once a second.
Done, not yet tested on the device (see D26-D28):

- [x] **Non-ASCII panics in accountsd**: `urldecode` works on bytes; `color()` uses `get(..7)`.
- [x] **WebView compositor thread leak**: `Cmd::Quit` on drop; the loop sleeps until an event (50 ms only while a frame waits for "shown").
- [x] **Compositor `PIXELS`**: removed in `CompositorHandler::destroyed`.
- [x] **Two daemon copies**: `paths::only_instance` (flock in the runtime dir) in accountsd, clockd, voice.
- [x] **Stale sync overwrites a new sign-in**: tokens from a sync are kept only if the refresh token did not change meanwhile.
- [x] **A failed calendar loses its events**: per-calendar results (`Fetched.failed`); failed calendars keep their cached events, `status` names them; the sync fails only when every calendar failed (Google too).
- [x] **Daemons block on slow clients**: 500 ms write timeout per client, a client that times out is dropped (accountsd, clockd, voice).
- [x] **`on_terminate` after threads**: `lifecycle::block_terminate()` first in Browser and Settings (not Setup, which has no handler).
- [x] **`write_atomic` and a stale `.tmp`**: the tmp is removed and created new (core and system).
- [x] **WebView engine killed before saving cookies**: stdin closed, killed only after 1 s.
- [x] **Alarms**: everything due in (last check, now] rings (two of a minute, and the wake-up 5 ms after the due time, which the old `next(now - 1)` skipped: alarms may never have rung from a sleep). A clock step over 2 min (time sync) skips instead of catching up.
- [x] **`warm()` timeout**: 10 min overall deadline.
- [x] **tdtd-root start failure**: authd starts it before answering, says `failed` (and turns rooted debugging off) when it did not start; the HUD says "Connect the USB cable" when usb0 has no carrier.

Open:

- [ ] **`tdt reboot recovery` boots the normal system on athena**: `reboot_to("recovery")` (LINUX_REBOOT_CMD_RESTART2)
  passes the reason, but athena's device tree has no reboot-mode node (kernel has `CONFIG_SYSCON_REBOOT_MODE=y`), so
  the bootloader never sees it. → reboot-mode node for MT8183 (the boot-mode register lk reads: RTC/toprgu, check
  the stock kernel), per device in the profile/kernel fragment; until then TWRP only by the button combination.
  Also check the Tab S6 Lite.

## 5. UX (from DESIGN.md Audit; keep its ranking)

Source: the Audit at the end of `docs/DESIGN.md` (item numbers are its own). Developer and Security pages and the lock screen are still in flux.

- [ ] **#1 Popup under the keyboard**: Accounts popups run to y 490, keyboard starts at 470; Cancel/Add end up under the keys → cap the card at `Theme.keyboard-y - 16px - y` while the keyboard is up; scroll or collapse the note (`apps/settings/ui/popup.slint:17-20`)
- [ ] **#2 One tap removes an allowed computer**: the row shows a chevron and deletes at once → tap opens a `Dialog` with a `danger` Remove; no chevron (`apps/settings/ui/pages/developer.slint:76-83`, `apps/settings/src/pages/developer.rs:88-94`)
- [ ] **#3 Google sheet**: 8 s blank white panel; Next hidden by the keyboard; panel runs under the nav pill → height capped by keyboard; `Theme.surface` + centred Spinner + "Opening Google…" until loaded; 24 px bottom padding (`apps/settings/ui/pages/accounts.slint:206-240`)
- [ ] **#4 Three ways back in Settings**: arrow scrolls away, text "‹ Accounts", "‹ Cancel" → fixed `PageHeader` above the `Scroller`; remove `BackButton`; set `back` on the page (`apps/settings/ui/pages/page.slint:16`, `accounts.slint:63-68,285`)
- [ ] **#5 Four confirmation styles; home menu "Power off" has none**: → one `Dialog` everywhere; send "off" and "reboot" to a `DialogWindow` (`session/shell/src/main.rs:1484-1494`, `power.slint:18-37`, `accounts.slint:268-274`)
- [ ] **#6 Title barely bigger than headline at Larger/Largest** → scale `title` more (`24px * (1 + (text-scale - 1) * 0.75)`); check the sidebar still fits (`libs/ui/theme/slint/theme.slint:51`)
- [ ] **#7 Faint text at 3.2:1** (footers, Accounts note, calendar weekdays) → use `Theme.text-dim` (`libs/ui/theme/slint/lists.slint:36`, `accounts.slint:57`, `apps/calendar/ui/app.slint:92`)
- [ ] **#8 Microsoft row is a dead end** with developer jargon and only "Cancel" → `enabled: Backend.acc-ms-ready`, hint "Not available on this device"; move the text to docs (`apps/settings/ui/pages/accounts.slint:91,170`)
- [ ] **#9 Settings sidebar overflows at Larger**: About and Developer hidden, no scroll hint → fixed row height 56 or tighter groups; keep the header outside the `Scroller`; bottom fade (`apps/settings/ui/app.slint:34-61`)
- [ ] **#10 Connected Wi-Fi has no check mark** → add `checked: entry.connected;` (`apps/settings/ui/pages/rows.slint:13`)
- [ ] **#11 Bluetooth search looks frozen** → `trailing: busy` while discovering; a row "No devices found yet — put your device in pairing mode" (`apps/settings/ui/pages/bluetooth.slint:10-28`)
- [ ] **#12 Placeholders are the only labels in popups** → caption label above each field; keep the example as placeholder (`apps/settings/ui/pages/accounts.slint:111-137`)
- [ ] **#13 Disabled "Try it" row looks tappable** → `opacity: root.enabled ? 1 : 0.38` on the content (`libs/ui/theme/slint/lists.slint:106-136`)
- [ ] **#14 Red titles with teal chips** (Power off, Factory reset) → chip colour `root.danger ? Theme.danger : root.icon-color` (`libs/ui/theme/slint/lists.slint:98,103`)
- [ ] **#15 Calendar "Next up" starts a sync, with a chevron** → tap selects the event's day; sync gets a refresh `IconButton` with Spinner (`apps/calendar/ui/app.slint:237-245`)
- [ ] **#16 Calendar → Add account lands on the overview** → open `taunus-settings accounts add`; return to the caller afterwards (`apps/calendar/src/main.rs:381-383`)
- [ ] **#17 Icons repeat or mislead** (power for screen-off, `grid-view` for three things) → `Icon.dark-mode` for screen off, `Icon.apps` for Launcher apps, a picture icon for Pictures (`apps/settings/ui/pages/display.slint:87-89`, `power.slint:11-12`, `developer.slint:34`, `setup.slint:56`)
- [ ] **#18 Calendar agenda: no space under the header** → 24 px bottom padding on the header (`apps/calendar/ui/app.slint:184-194`)
- [ ] **#19 Accounts: duplicate title, misaligned note** → drop the group title; make the note a `ListGroup` footer (`apps/settings/ui/pages/accounts.slint:36,54-60`)
- [ ] **#20 Security: "Change passcode…" has no icon** → `icon: Icon.pin` (`apps/settings/ui/pages/security.slint:57-60`)
- [ ] **#21 Privacy indicator**: 46x28 hit area, covers gear and power when open, fixed 15 px labels, dim off rows, stray mark → 48 px hit box; theme text sizes; text-dim for off rows; right padding 16+; find the stray element (`session/shell/ui/shell.slint:609-705`)
- [ ] **#22 Volume and brightness sliders show no value; icon stays "volume up" at 0** → show "NN %"; `Icon.volume-off` below 0.01 (`apps/settings/ui/pages/sound.slint:9-16`, `display.slint:28-36`)
- [ ] **#23 Popups appear instantly; six different scrims** → fade and scale with `Theme.normal`; one `Theme.scrim` (`popup.slint:14`, `setup.slint:249`, `shell.slint:185`)
- [ ] **#24 Keyboard has no `@` on e-mail fields; two backspace keys** → pass an input purpose from `TextField` to the keyboard; show `@` and `.` for e-mail/URL; one backspace (`session/shell/src/osk.rs`, `kbd` crate)
- [ ] **#25 Scrolling pages cut hard at top and bottom** → 24 px gradient fades inside the `Scroller` (`apps/settings/ui/pages/page.slint`)
- [ ] **#26 Home: double-tap to sleep works only below the clock** → `DoubleTap` full size (`session/shell/ui/shell.slint:59`)
- [ ] **#27 Home labels may be unreadable on light wallpapers** → dim from wallpaper luminance, or a soft text shadow (`session/shell/ui/shell.slint:54-57`)
- [ ] **#28 Recents: "Clear all" has no pressed state; flick-to-close not discoverable** → pressed tint like `shot-pressed`; maybe a first-use hint (`session/shell/ui/shell.slint:316-325`)
  Once a tap on the centre card opened a different app; not reproduced (unconfirmed).
- [ ] **#29 Shell and apps draw their own dialogs, chips and popups** → shell windows wrap the theme components; `Chip` for "Now"; `Popup` in Setup (`apps/calendar/ui/app.slint:149-158`, `apps/settings/ui/setup.slint:247-287`)
- [ ] **#30 Wi-Fi password replaces the page inline** → use `PasswordPopup` with "Cancel" (`apps/settings/ui/pages/wifi.slint:17-18,42-57`)
- [ ] **#31 Calendar hides "service down"** (`Cal.online` never shown) → "Can't reach the accounts service" in `Theme.danger` (`apps/calendar/ui/app.slint:32`)
- [ ] **#32 Calendar header copy contradicts itself** → "Today" only without accounts; shorter empty text (`apps/calendar/src/main.rs:212`, `app.slint:197`)
- [ ] **#33 Settings copy**: long footers → one-sentence footers (`security.slint` ~65-67, `developer.slint` ~52); "Echo Show" in `power.slint` is fixed
- [ ] **#34 One-button popups say "Cancel"** → "Close", or disable the row (see #8)
- [ ] **#35 Home power menu radii off-token (24/16)** → 28/20; `tint: 1.4` on the menu `Glass`
- [ ] **#36 "Turn screen off" in both Display and Power** → remove it from Display (`apps/settings/ui/pages/display.slint:86-91`)
- [ ] **#37 Text-field lift uses a one-off 260 ms animation** → `Theme.normal`; scroll the field into view first (`libs/ui/theme/slint/controls.slint:317`)

## 6. Performance and cleanup

- [ ] **Privacy polling**: `pw-dump` every second (the mic is always held by taunus-voice) and a scan of every process's fds, also with the screen off → subscribe once (`pw-mon` / registry listener); scan `/proc` only on a hint (sensor power, inotify on `/dev/video*`); poll slower with the screen off (`session/shell/src/privacy.rs:507-521`, `libs/platform/privacy/src/lib.rs:70-78,98-118`)
- [ ] **Compositor copies full frames per commit**: new 4 MB buffer plus a `Vec` per surface for the swizzle → reuse buffers; copy damaged rectangles only (`apps/browser/src/compositor.rs:363-386,515-531`)
- [ ] **Model downloads are not verified**: wget of GGUF files; the Vosk zips only get a length check → pin a SHA-256 per model; verify before the rename (`libs/media/llm/src/lib.rs:408-443`, `libs/media/speech/src/store.rs`)
- [ ] **`/tmp/tdt-control.pid` is a fixed path**: written through symlinks, any pad process can fake it, a second session's exit deletes the first's. Pad-to-pad only (root refuses `control`) → use the runtime dir with `O_NOFOLLOW` and `O_EXCL`; count sessions (`tools/tdt/src/control/serve.rs:14,57,79`, `libs/platform/core/src/hw.rs:138`)
- [ ] **Google button comes from the cargo feature**: builds without a client ID show Google, then fail → expose `google_ready` in the daemon state like `microsoft_ready` (`apps/settings/src/pages/accounts.rs:270`)
- [ ] **Alarm 25 Hz UI timer runs when idle or hidden** (`apps/alarm/src/main.rs:270`)
- [ ] **Calendar rebuilds the whole model every 30 s** (about 70k time-zone conversions for 500 events) (`apps/calendar/src/main.rs:414`)
- [ ] **`system_prompt()` spawns `date` per prompt** → use chrono (`libs/media/llm/src/lib.rs:36`)
- [ ] **Chat `on_terminate` blocks the UI thread on `SERVER.lock()`** during generation; the 2.5 s fallback hides it → set `stop` first (`apps/chat/src/main.rs:79`)

## 7. Later / design-level

- [ ] **Encrypted tdt channel**: the Wi-Fi session in a debug build is unencrypted, so a LAN attacker can sit in the middle → Noise or similar, together with host key pinning (see P0 root daemon)
- [ ] **Computer picker shows only a 64-bit fingerprint**: pad controls names and order → show more of the key; mark new keys
- [ ] **`check_rootfs` does not scan for setuid binaries** on the release image (a package may bring one in, e.g. pkexec) → add the scan
- [ ] **UI taps are not proof of user presence**: labwc gives wlr-virtual-pointer and zwp-virtual-keyboard to any client, so pad can drive the confirm dialogs → restrict both protocols to a privileged client, or keep the passcode as the real proof; check what the installed labwc allows
- [ ] **Bootloader**: check that an unlocked LK/fastboot does not undo the physical-access guarantees
- [ ] **One shared Slint library for all programs** (tried, dropped on 2026-12-02): every program embeds its own ~14 MB of Slint, femtovg, focus and theme (programs are 17–23 MB). A soft fork of Slint 1.19.0 as a patched workspace built and passed all tests, but a shared Rust `dylib` for aarch64 musl needs `panic = "unwind"` (the shared `libstd` is built with it, so `panic = "abort"` fails; keep "a panic kills the daemon" with an aborting panic hook), no LTO (`-C prefer-dynamic` refuses it), and the matching `libstd-*.so` (5.6 MB) on the device. Cargo still rebuilds every app when the library changes, so only a C ABI boundary (also the basis for bindings in other languages) gives "change the library, apps stay as they are". Gain of the Rust dylib: smaller programs, shared RAM, quick relinks. Reconsider with the bindings work

- [ ] **Skill marketplace** (docs/SKILLS.md): third-party skills need a per-skill consent record (id, bundle hash, granted subset of the manifest's permissions) shown and confirmed by the user, a store signature next to ours, and revocation; the broker already checks every request
- [ ] **Skills: Landlock** as an extra layer where the kernel has it (athena's has not), and `home.read`/`home.control` permissions through accountsd; a confirmation step for tools with `effect: act`
- [ ] **Ollama account** (session/accounts/README.md): address in Settings › Accounts › Ollama; debug builds find Ollama on the computer (start it with `OLLAMA_HOST=0.0.0.0`). Try Chat and voice with it, choosing the model from the list, the "Use Ollama for the assistant" switch, removing "This computer"
- [ ] **Chat with Claude streams**: answers come in one piece through accountsd `{"ask"}`; stream them like the local model's

## 7a. TV mode (branch `tv-mode`; rules in DESIGN.md §18)

Done, tested on athena with the TV override and a Chromecast remote: focus engine (`libs/ui/focus`), theme widgets,
Settings, shell keyboard (home, recents, dialogs, lock), system keys (labwc → `taunus-shell --key`), TV on-screen
keyboard, remote auto-pairing, browser arrow (the last two not yet tried by hand).

- [ ] **Real TV hardware**: a device profile with `form_factor = "tv"`, HDMI output, CEC, screen off by DPMS/CEC instead of the backlight, fractional scale (`wp_fractional_scale_v1` in `libs/platform/wl`, profile `display.scale`: 1.5 on 1080p, 3.0 on 4K)
- [ ] **Recents by holding Home** (labwc `onRelease`); **Assistant/search key** → voice panel; **media keys**
- [ ] **Google sign-in on TV** by device code instead of typing in the web view
- [ ] **Bare `TouchArea` targets in apps** → `Tappable`: `apps/alarm/ui/widgets.slint`, `alarms.slint`, `apps/chat/ui/app.slint`, `apps/calendar/ui/app.slint`; Clock and Calendar sidebars → `FocusGroup`
- [ ] **Privacy panel by keys** (shell; touch only today)
- [ ] **Browser arrow, top of page**: "can't scroll further up" is guessed from no new frame for 250 ms, so on a page with video or animation at the top Up keeps scrolling instead of reaching the toolbar → ask the engine for the scroll position (`apps/browser/src/cursor.rs`)
- [ ] **Auto-pairing accepts any advertising input device** while no remote or keyboard is connected (`libs/platform/net/src/autopair.rs`) → consider a confirm step (OK on the new remote) or a short window after boot
- [ ] **Bluetooth pairings move to `/data` on the first boot of the new image**: a device updated from an older image needs one plain reboot before the next image install, or it loses its pairings once

## 7b. Found while writing the docs (marked `//2bi` on docs.taunus-linux.org)

The docs (`web/docs`) describe these as they should be, marked `//2bi`. Fix the code, then drop the marker.

App interface:
- [ ] **App manifest**: apps are listed by hand in `tools/xtask/src/programs.rs`, their `.desktop` and icon live in `image/rootfs/`, and "Taunus app" means "name starts with `taunus-`" (`taunus_core::apps::App::is_taunus`) → `[package.metadata.taunus]` (app id, name, icon, keyd key, may-be-ended) in the app's `Cargo.toml`; xtask finds apps, writes `.desktop`, icon and the keyd allow list
- [ ] **One call for the main-window boilerplate**: `follow_language`, `set_xdg_app_id`, `attach!`, the Look worker thread, `devtools::register/serve` are repeated in every app → `taunus_theme::run(ui, APP_ID)`
- [ ] **`Look::current((1280, 800))`** and `preferred-width: 1280px` in every app → the window's real size (`Theme.screen-*`)
- [ ] **Live theme changes only reach the shell and Settings**: other apps keep the old wallpaper colours, text size and animations until restarted → `attach!` subscribes to a settings broadcast
- [ ] **Public app API**: apps steer the shell through its private text control socket, which also takes system commands (`lock`, `factory-reset`, `developer`) → a scoped D-Bus API (`org.taunus.Shell`: open app/page, toast, passcode proof) that checks the caller; the control socket stays for tdt and system programs
- [ ] **Typed service clients and protocol versions**: clockd/accountsd/voice protocols are documented in source comments, every app writes JSON by hand → `Client` types in each service crate, `{"hello": N}` on connect
- [ ] **clockd: scheduled wake-ups for any program** (`{"schedule": {"at_ms", "notify"}}`), so a program need not keep running to act later
- [ ] **Settings per program**: one shared `settings.json` that every program can write → typed, namespaced keys; a program writes only its own; changes broadcast
- [ ] **Lifecycle**: apps can't say "don't end me" or get a "trim memory" notice before SIGTERM → manifest flag + notice
- [ ] **App logs**: apps launched by the shell have stdout/stderr discarded (`taunus_core::apps::App::launch`) → per-app log in the runtime dir, `tdt logs [APP] [-f]`
- [ ] **Web view storage key**: every embedding app shares the `browser` keyd key → per-app key from the manifest
- [ ] **Component reference generated** from doc comments in `libs/ui/theme/slint/*.slint` instead of hand-written pages (`web/docs/docs/developer/components`)

Features named in the user guide:
- [ ] **Calendar**: create and edit events (accountsd writes: CalDAV PUT, Graph, Google)
- [ ] **Browser**: tabs and bookmarks
- [ ] **Voice**: speak answers (on-device TTS); voice intents registered by apps

System:
- [ ] **Per-app isolation**: all apps run as `pad` and can read each other's files → per-app data dirs (Landlock or per-app users); services check which app calls
- [ ] **Self-updates**: signed images from the project, A/B system partitions, rollback when the new system doesn't come up
- [ ] (already above) first passcode needs a presence proof (§2); TV auto-pairing confirm step (§7a)

Cleanup:
- [ ] **Stale "Python" references** in doc comments (`libs/platform/core/src/{lib,paths,apps,passcode}.rs`, `libs/platform/net/src/lib.rs`, DESIGN.md intro)

## 8. Test on the device: debug image first, then release

Not yet run on hardware: OpenRC start/stop of tdtd-root from authd, `SO_BINDTODEVICE` on usb0, apk resolving the release package set (`alpine-base` without `busybox-suid`), `check_rootfs` on a built image, the exec-race timing for the peer check. The 8 h expiry is covered by unit tests only.

Debug image

- [ ] **D1 Build and deploy**: `BUILD_TYPE=debug` in build.conf, `cargo xtask rootfs` gives `out/rootfs-debug.img`, the image check passes, `cargo xtask deploy`
- [ ] **D2 Labels**: Settings › About shows "Build: Debug build"; the lock screen shows "Debug build"
- [ ] **D3 Change passcode**: a wrong old code is refused; the right one is accepted and creates authd's copy
- [ ] **D4 Rooted debugging on**: Developer › Rooted debugging, confirm tap, "Rooted debugging is on" notice; `tdt --root shell id` works over USB and Wi-Fi
- [ ] **D5 Two computers**: both work; remove one, it is refused, the other still works
- [ ] **D6 Restart**: Keep popup appears; Keep works; Disable gives "off" from `tdt --root`
- [ ] **D7 Developer mode off**: rooted debugging turns off
- [ ] **D8 Root access paths**: root ssh with your key, serial autologin and `su` all exist
- [ ] **D9 Lock backoff**: 6 or more wrong lock-screen codes give a wait; a restart keeps it
- [ ] **D10 Sync**: `cargo xtask sync` works on debug; with a release BUILD_TYPE it refuses with the mismatch message
- [ ] **D11 Update and first boot**: deploy onto the old image works with the pushed static `taunus-flash`; splash progress shown and rotated right; firstboot log has no "failed"; usb0 172.16.42.1 + DHCP; `/data` and its binds mounted; `/usr/share/taunus/device.toml` present
- [ ] **D12 Display**: rotated before the first frame (no wlr-randr); touch lands where tapped
- [ ] **D13 Keys**: volume keys change volume + HUD; both together take a screenshot; mute switch and camera cover update the UI, also right after a shell restart; `id pad` has no `input`
- [ ] **D14 Audio** (quietly): `pw-dump` shows the UCM Speaker and Mic as defaults; first-boot volume 35 %, kept across a reboot; wake word and voice work; mic indicator shows
- [ ] **D15 Power**: power off and restart from the shell and from `tdt reboot`; another uid gets `error`
- [ ] **D16 Factory reset**: wrong code backs off; right code reboots into a wiped `/data`
- [ ] **D18 Passcode via authd**: lock screen, app lock, Settings change/remove work; 5 wrong codes on the lock screen give a wait that Settings and the app lock also show; an older device's passcode still works after the update (imported); `ls -l /home/pad/.config/taunus/passcode` gone after a change in Settings
- [ ] **D19 Lock without authd**: `rc-service taunus-authd stop`, lock: the keypad stays (no way past it); start it again, unlocking works
- [ ] **D20 tdt v2**: `cargo xtask tdt` + sync; first `tdt shell` prints "new device key"; `tdt --root` on port 578; after deleting `/data/keys/tdtd-root/key` and restarting rooted debugging, tdt refuses with "changed", `tdt forget` fixes it
- [ ] **D21 Bluetooth**: pairing a headset from Settings works; a phone trying to pair with the device by itself is refused
- [ ] **D22 Release sync onto a debug image**: after `cargo xtask sync` (release): no sshd, `/bin/bbsuid`, `authorized_keys`, ttyGS0 login; reboot, everything else works
- [ ] **D23 Rooted debugging (debug build)**: allowing a new computer while it is on adds it; removing one in Settings drops it; `tdt --root` from the device itself (`tdt shell 'tdt --root -H 127.0.0.1 shell true'` style) is refused
- [ ] **D24 Locked device**: release, locked: `tdt --root shell true` refused ("locked"), `tdt --root info` works
- [ ] **D25 Misc security**: Chat answers (llama-server with API key; `curl 127.0.0.1:PORT/slots` gives 401); mic indicator stays off while only the wake word listens and turns on for another recorder; Settings › Developer shows the right "until" time
- [ ] **D26 Alarms**: two alarms at the same minute both ring (one ring) and both one-shot alarms turn off; an alarm set 2 min ahead rings with the screen asleep; snooze and timer still ring
- [ ] **D27 Accounts**: Google/iCloud sync works; turning off Wi-Fi keeps the events; a re-sign-in during a sync keeps working afterwards; `pkill -STOP taunus-calendar` does not stop alarms or syncs (resume it after)
- [ ] **D28 Browser and Settings**: Google sign-in twice in a row: no extra threads in `ps -T -p $(pidof taunus-settings)`; Browser keeps its logins after the shell ends it in the background; `<select>` popups open and close
- [ ] **D17 Misc**: Wi-Fi DNS in `/etc/resolv.conf`; apps show as `org.taunus.*` in Recents (icons, names); Wi-Fi and Bluetooth agents work; debug tools present

Release image

- [ ] **R1 Build and deploy**: `BUILD_TYPE=release`, `cargo xtask rootfs` gives `out/rootfs.img`, deploy
- [ ] **R2 Labels**: About shows "Release build"; no label on the lock screen
- [ ] **R3 4-digit passcode**: the toggle shows the "needs 6+ digits" message
- [ ] **R4 6-digit passcode**: the toggle shows the computer picker; check the fingerprint against `tdt key`, enter the passcode; `tdt --root shell id` works over USB, fails over Wi-Fi; plain `tdt shell` still works
- [ ] **R5 Second computer**: another allowed computer gets "not the one chosen"
- [ ] **R6 Wrong passcode**: "wrong"; repeated gives a wait
- [ ] **R7 Restart**: rooted debugging is off, no popup
- [ ] **R8 Image contents**: no sshd, no serial login, no `/bin/bbsuid`, no `/etc/doas.d/tdt.conf`
- [ ] **R9 Turn-off paths**: removing the chosen computer, or removing the passcode, turns rooted debugging off
- [ ] **R10 Sync**: `cargo xtask sync` works on release once rooted debugging is on
- [ ] **R11 Old-image sync**: run a release `sync` onto an old-style image; check that openssh, sshd and bbsuid are gone (after the P1 sync fix)
- [ ] **R12 Locked tdt**: `tdt devices` says "locked" while locked; other `tdt` verbs refused until unlock; debug tools absent

## Found by the code audit (2026-12)

Read from the code by the audit agents, not reproduced unless marked. Paths are the crate's folder.

Security and data loss:
- [ ] keyd `guard.rs import()`: marker written even if copying the old passcode failed → no passcode
- [ ] keyd: an unreadable key or signing seed is silently replaced by a new one
- [ ] keyd `window.rs line()`: read timeout is per read; a dripping pinpad stalls authd
- [ ] core `passcode.rs`: a corrupt record reads as "no passcode" (root-only file)
- [ ] system/services: root follows symlinks in pad-writable homes (`rename.rs migrate_home`,
  firstboot `authorize_debug_keys`)
- [ ] core `settings.rs`, accounts `store.rs`, chat `chats.rs`, clockd `store.rs`: a corrupt file
  loads as empty and the next save overwrites it
- [ ] tdt `keys.rs pin()`: unreadable known_hosts counts as empty, key accepted as new
- [ ] xtask `skills.rs`: signs a file in a predictable /tmp folder
- [ ] image `fetch-alpine.sh`: apk.static downloaded without checksum, then run
- [ ] quickshare `keep()` can race "Off": device may stay visible up to a day
- [ ] camera `switches.rs`: cover/mute state freezes if taunus-hwd restarts

Behaviour:
- [ ] player: seek to the end is fatal for mp3/flac/m4a/aac (**reproduced**; Files slider)
- [ ] map `tiles.rs`: a failed tile fetch is retried at once, in a loop, against OSM
- [ ] focus `nav.rs settle`: can pick the wrong neighbour after a row is removed
- [ ] settings UI tests "back restores focus" are flaky (**reproduced**, also before the audit)
- [ ] chat: Stop does not cancel online requests; the UI blocks on exit until the answer ends
- [ ] llm: no limit on tool rounds; a cut stream counts as a complete answer
- [ ] session/services: `stop` leaves group members that ignore SIGTERM
- [ ] calendar: the time column clips "past midnight"; day names are not translated (also alarm)
- [ ] Untranslated: "Wrong passcode", "Sorry" (shell), "Name", "Connected" (settings)
