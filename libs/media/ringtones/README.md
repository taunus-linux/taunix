# taunus-ringtones

The ringtones of the device, for every app and service that rings (alarms, timer, later apps).

    for r in taunus_ringtones::all() { /* r.id, r.name, r.artist */ }
    let r = taunus_ringtones::resolve(&saved_id);          // gone or "": the built-in Chime
    let playing = taunus_ringtones::Player::start(&r.id, "Alarm");   // loops until dropped

- Files: `/usr/share/taunus/ringtones/` (from `res/ringtones/` in the repository);
  `$TAUNUS_RINGTONES` points elsewhere (PC previews, tests).
- Store a ringtone as its `id` (the file name; `""` is the built-in Chime).
- Name and artist come from the file's tags; without a title the file name is the name.
- `Player` plays through PipeWire (`pw-play`, with the given media role). A file that is gone or
  cannot be played becomes the Chime: a ring is never silent because of a bad file.
- Read and playback errors are logged to stderr.
