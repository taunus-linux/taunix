# taunus-clockd

User daemon that keeps the alarms, one timer and one stopwatch, and rings when one is due, also with the Clock app
closed and the device locked or off. It plays the alarm's or the timer's ringtone ([taunus-ringtones](../../libs/media/ringtones/README.md)) and asks the shell to wake the screen and show
Snooze / Stop.

- Socket: `$XDG_RUNTIME_DIR/taunus-clockd.sock`, JSON lines. Each client gets `{"clock":{…},"now":ms}` on connect
  and after every change.
- State: `~/.local/share/taunus/clock.json`.

Requests:

    {"alarm":{…}}                        add or replace (id 0 = new); "ringtone": its sound
    {"timer_ringtone":id}                what the timer rings with
    {"delete":id}
    {"timer":"start","ms":N}             also "pause", "resume", "cancel", "add"
    {"stopwatch":"start"}                also "pause", "lap", "reset"
    {"ring":"stop"}                      or "snooze"

Requests that are not valid (not JSON, not an alarm, a timer time of zero or over a year, an unknown answer to a
ring) change nothing and are logged to stderr, as are failures to read or save the state. A state file that cannot
be read is replaced by an empty clock on the next change.

Any program that has to act at a set time can use it. `src/lib.rs` is the shared model; `src/main.rs` is the daemon's
loop, `clients.rs` its socket, `requests.rs` the requests, `ring.rs` the ringing and `store.rs` the state file.
Started and restarted by the session's autostart.
