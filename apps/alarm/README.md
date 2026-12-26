# taunus-alarm (Clock)

Alarms, timer and stopwatch. Each alarm and the timer has a ringtone to pick
(`libs/media/ringtones`). This app is only a view: `taunus-clockd` keeps them and rings, also when
the app is closed. The app remembers which page was open.

The model both share is in `../../session/clockd/src/lib.rs`. Source in `src/`:

- `service.rs`: the connection to `taunus-clockd`
- `view.rs`, `format.rs`: what the window shows
- `actions.rs`: what the pages ask for
- `sounds.rs`: the ringtone picker
- `page.rs`: the remembered page

`ui/app.slint` is the window, with one file per page beside it.
