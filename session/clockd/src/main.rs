//! taunus-clockd: keeps the alarms, the timer and the stopwatch (started by the session's
//! autostart, a few hundred KB). It rings when one is due, also with the Alarm app closed and the
//! device locked or off: it plays its ringtone and asks the shell (control socket `ring <json>` /
//! `ring-end`) to wake the screen and show Snooze / Stop.
//!
//! Socket $XDG_RUNTIME_DIR/taunus-clockd.sock, JSON lines. Every client gets `{"clock":{...},
//! "now":ms}` on connecting and after each change. Requests:
//! `{"alarm":{...}}` add/replace (id 0 = new), `{"delete":id}`,
//! `{"timer":"start","ms":N}` | `{"timer":"pause"|"resume"|"cancel"|"add","ms":N}`,
//! `{"timer_ringtone":id}`, `{"stopwatch":"start"|"pause"|"lap"|"reset"}`,
//! `{"ring":"stop"|"snooze"}`.
//! Ringtones (`"ringtone"` of an alarm, the timer's) are taunus-ringtones ids.
//! State: $XDG_DATA_HOME/taunus/clock.json (alarms survive a restart).
taunus_i18n::load!();
mod clients;
mod requests;
mod ring;
mod store;

use clients::{Clients, Ev};
use ring::Ringer;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;
use taunus_clockd::*;

/// A step of the clock bigger than this is a clock change.
const JUMP_MS: i64 = 120_000;
/// the longest sleep: notices clock changes
const IDLE_MS: i64 = 20_000;
/// how often a ring is sent to a shell that does not answer yet
const SHELL_RETRY_MS: i64 = 1000;

/// Binds the service's socket; None when another copy runs. The lock is held while it lives.
fn listen() -> Option<(std::fs::File, UnixListener)> {
    let path = socket();
    // one service per session
    // the lock first: two copies started together both see no socket
    let lock = match taunus_core::paths::only_instance("taunus-clockd") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-clockd: already running");
            return None;
        }
        Err(e) => {
            eprintln!("taunus-clockd: lock: {e}");
            std::process::exit(1);
        }
    };
    if UnixStream::connect(&path).is_ok() {
        eprintln!("taunus-clockd: already running");
        return None;
    }
    // a leftover of a previous run; if it cannot be removed, bind fails and says so
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(l) => Some((lock, l)),
        Err(e) => {
            eprintln!("taunus-clockd: {}: {e}", path.display());
            std::process::exit(1);
        }
    }
}

/// How long to wait for a request: until the next due time, at most `IDLE_MS`.
fn wait_ms(clock: &Clock, checked: i64, awaits_shell: bool) -> u64 {
    let limit = if awaits_shell { SHELL_RETRY_MS } else { IDLE_MS };
    let due = clock.next_due(checked).map(|d| (d.at_ms - now_ms()).max(0) + 5);
    due.unwrap_or(IDLE_MS).min(limit) as u64
}

fn main() {
    let Some((_lock, listener)) = listen() else { return };
    let (tx, rx) = channel::<Ev>();
    clients::accept(listener, tx.clone());
    let mut clock = store::load();
    let mut clients = Clients::default();
    let mut ringer = Ringer::default();
    // alarms due by this time were handled (those missed while the device was off do not ring late)
    let mut checked = now_ms();

    loop {
        let now = now_ms();
        // the loop wakes at least every `IDLE_MS`: a bigger step is the clock being set (time sync
        // after boot), not alarms to catch up on
        if now < checked || now - checked > JUMP_MS {
            checked = now - 1;
        }
        // all of them: two alarms of the same minute ring once, but both are handled
        let due = clock.due(checked, now);
        checked = checked.max(now);
        let rang = ringer.ring(&mut clock, &due, now);
        let ended = ringer.follow_up(&mut clock, now);
        if rang || ended {
            store::save(&clock);
            clients.broadcast(&clock);
        }

        let wait = wait_ms(&clock, checked, ringer.awaits_shell(&clock));
        let ev = match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match ev {
            Ev::Client(s) => clients.add(s, &clock, &tx),
            Ev::Gone(id) => clients.remove(id),
            Ev::Msg(v) => {
                if requests::apply(&mut clock, &v, &mut ringer) {
                    store::save(&clock);
                    clients.broadcast(&clock);
                }
            }
        }
    }
}
