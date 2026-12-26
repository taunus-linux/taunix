# taunus-castd

Makes the device a speaker for phones. Runs in the session (labwc autostart) and follows Settings › Casting.
All switches are on unless turned off.

| casting | done by | setting (`settings.json`) | builds |
|---|---|---|---|
| Bluetooth | WirePlumber (`a2dp_sink` role) | `cast_bluetooth` | all |
| AirPlay (classic, not AirPlay 2) | `shairport-sync` | `airplay_speaker` | all |
| Spotify Connect | `spotifyd` | `spotify_speaker` | debug |

- **Bluetooth**: only paired phones can play (pair in Settings › Bluetooth). Off writes
  `~/.config/wireplumber/wireplumber.conf.d/20-taunus-cast.conf` and restarts WirePlumber (a short gap in sound).
- **AirPlay**: while on, anyone on the network can play to the device.
- **Spotify**: while on, anyone on the network can pick the speaker (Spotify Premium). The phone hands over its
  own sign-in; it stays in `$XDG_RUNTIME_DIR/taunus-spotify` (memory) and is deleted when the switch goes off.
  Spotify refuses the track keys to librespot (and so `spotifyd`) for newer accounts: they sign in, but every
  track fails with `audio key error` ([librespot#1649](https://github.com/librespot-org/librespot/issues/1649)).

Sound goes through PipeWire at the device's volume. Log: `/tmp/taunus-castd.log`.

## A phone playing over Bluetooth

- **One volume** (`volume.rs`): the speaker's level and the phone's slider (AVRCP absolute volume,
  `MediaTransport1.Volume` 0..127) are kept equal. When a phone connects it gets the device's level (nothing gets
  louder by connecting); after that whichever side moves is copied to the other. WirePlumber leaves the phone's
  volume alone (`bluez5.hw-volume = [ a2dp_sink bap_sink ]` in `10-taunus.conf`) and castd puts the phone's stream
  (`bluez_input.*`) at full, so the speaker is the only place the sound gets quieter. Headphones keep theirs.
- **Now Playing** (`phones.rs`, `phone.rs`, `bluez.rs`,
  `socket.rs`): BlueZ's objects (transport, device, AVRCP player) go to the
  shell over `$XDG_RUNTIME_DIR/taunus-cast.sock` (JSON lines): `{"phone": {device, title, artist, album, duration,
  position, status, controls, art}}` or `{"phone": null}`, and `{"volume": 0.54}` when the phone moved the level.
  Clients send `{"control": "play"|"pause"|"next"|"previous"}`, and `{"volume": 0.54}` when the level was set on
  the device (values outside 0..1 are clamped; anything else is logged and ignored). The shell's view:
  `session/shell/src/media.rs`.
- **Album art** (`cover.rs`): when the phone offers AVRCP cover art (the player shows `ObexPort`), castd opens a
  `bip-avrcp` session through obexd (`bluez-obexd`, session bus); the phone then names an `ImgHandle` per track,
  whose image goes to `$XDG_RUNTIME_DIR/taunus-cover/` and to the shell as `art` (a file). Android phones offer it
  with Developer options › Bluetooth AVRCP version 1.6 (reconnect after changing it).
- **LDAC** (Settings › Developer, `bluetooth_ldac`, off): Alpine's PipeWire only encodes LDAC. The image carries
  PipeWire's LDAC plugin built with the unofficial decoder libldacdec (`tools/xtask/src/ldac.rs`) in
  `/usr/lib/taunus/spa-ldac`. While the option is on, the autostart starts WirePlumber with
  `SPA_PLUGIN_DIR=$(taunus-castd --spa-dir)` (that directory first); castd restarts WirePlumber when it changes.
  A phone that is connected picks the codec again when it reconnects. The log names the codec in use.
