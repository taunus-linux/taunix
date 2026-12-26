//! taunus-clockd: keeps the alarms, the timer and the stopwatch (started by the session's autostart,
//! a few hundred KB). It rings when one is due, also with the Alarm app closed and the device locked
//! or off: it plays its ringtone and asks the shell (control socket `ring <json>` / `ring-end`) to
//! wake the screen and show Snooze / Stop.
//!
//! Socket $XDG_RUNTIME_DIR/taunus-clockd.sock, JSON lines. Every client gets `{"clock":{...},
//! "now":ms}` on connecting and after each change. Requests:
//! `{"alarm":{...}}` add/replace (id 0 = new), `{"delete":id}`,
//! `{"timer":"start","ms":N}` | `{"timer":"pause"|"resume"|"cancel"|"add","ms":N}`,
//! `{"timer_ringtone":id}`, `{"stopwatch":"start"|"pause"|"lap"|"reset"}`, `{"ring":"stop"|"snooze"}`.
//! Ringtones (`"ringtone"` of an alarm, the timer's) are taunus-ringtones ids.
//! State: $XDG_DATA_HOME/taunus/clock.json (alarms survive a restart).
taunus_i18n::load!();
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;
use taunus_clockd::*;
use taunus_ringtones::Player;

enum Ev {
    Client(UnixStream),
    Msg(serde_json::Value),
    Gone(u64),
}

fn file() -> std::path::PathBuf {
    taunus_core::paths::data_dir().join("clock.json")
}

fn load() -> Clock {
    let mut c: Clock = std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    // a ring cut off by a restart is over
    c.ringing = None;
    c
}

fn save(c: &Clock) {
    let p = file();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if let Ok(b) = serde_json::to_vec_pretty(c) {
        let _ = taunus_core::paths::write_atomic(&p, &b, None);
    }
}

/// A step of the clock bigger than this is a clock change.
const JUMP_MS: i64 = 120_000;

fn main() {
    let path = socket();
    // one service per session
    // the lock first: two copies started together both see no socket
    let _lock = match taunus_core::paths::only_instance("taunus-clockd") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-clockd: already running");
            return;
        }
        Err(e) => {
            eprintln!("taunus-clockd: lock: {e}");
            std::process::exit(1);
        }
    };
    if UnixStream::connect(&path).is_ok() {
        eprintln!("taunus-clockd: already running");
        return;
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-clockd: {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    let (tx, rx) = channel::<Ev>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                // a client that stops reading is dropped (its write fails) instead of stopping us
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                if tx.send(Ev::Client(s)).is_err() {
                    break;
                }
            }
        });
    }
    let mut clock = load();
    let mut clients: Vec<(u64, UnixStream)> = Vec::new();
    let mut next_id = 1u64;
    let mut ringer: Option<Player> = None;
    // the shell may come up after us; a ring is sent again until it answers
    let mut told_shell = false;
    // alarms due by this time were handled (those missed while the device was off do not ring late)
    let mut checked = now_ms();

    loop {
        let now = now_ms();
        let mut changed = false;
        // the loop wakes at least every 20 s: a bigger step is the clock being set (time sync after boot), not
        // alarms to catch up on
        if now < checked || now - checked > JUMP_MS {
            checked = now - 1;
        }
        // ---- due? (all of them: two alarms of the same minute ring once, but both are handled)
        let due = clock.due(checked, now);
        checked = checked.max(now);
        for Due { at_ms, kind, label, id, .. } in &due {
            eprintln!("taunus-clockd: ringing ({kind} {label:?})");
            match *kind {
                "timer" => {
                    clock.timer = None;
                }
                _ => {
                    if id.is_none() {
                        clock.snoozed.retain(|s| s.at_ms != *at_ms);
                    }
                    if let Some(a) = id.and_then(|id| clock.alarms.iter_mut().find(|a| a.id == id))
                    {
                        if !a.repeats() {
                            a.on = false;
                        }
                    }
                }
            }
        }
        if let Some(d) = due.last() {
            clock.ringing = Some(Ring {
                kind: d.kind.into(),
                label: d.label.clone(),
                ringtone: d.ringtone.clone(),
                since_ms: now,
            });
            // replacing a playing one stops it
            ringer = Some(Player::start(&d.ringtone, "Alarm"));
            told_shell = false;
            changed = true;
        }
        if let Some(r) = &clock.ringing {
            if now - r.since_ms > RING_MAX_MS {
                end_ring(&mut clock, &mut ringer);
                changed = true;
            } else if !told_shell {
                let msg = serde_json::json!({ "kind": r.kind, "label": r.label });
                told_shell = taunus_core::control::send(&format!("ring {msg}"));
            }
        }
        if changed {
            save(&clock);
            broadcast(&mut clients, &clock);
        }

        // ---- wait for a request or the next due time (at most 20 s: clock changes, missed shell)
        let wait = clock
            .next_due(checked)
            .map(|d| (d.at_ms - now_ms()).max(0) + 5)
            .unwrap_or(20_000)
            .min(if clock.ringing.is_some() && !told_shell { 1000 } else { 20_000 });
        let ev = match rx.recv_timeout(Duration::from_millis(wait as u64)) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match ev {
            Ev::Client(s) => {
                let id = next_id;
                next_id += 1;
                if let Ok(r) = s.try_clone() {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        for line in BufReader::new(r).lines() {
                            let Ok(line) = line else { break };
                            if let Ok(v) = serde_json::from_str(&line) {
                                let _ = tx.send(Ev::Msg(v));
                            }
                        }
                        let _ = tx.send(Ev::Gone(id));
                    });
                }
                let mut c = vec![(id, s)];
                broadcast(&mut c, &clock);
                clients.append(&mut c);
            }
            Ev::Gone(id) => clients.retain(|c| c.0 != id),
            Ev::Msg(v) => {
                if request(&mut clock, &v, &mut ringer) {
                    save(&clock);
                    broadcast(&mut clients, &clock);
                }
            }
        }
    }
}

fn broadcast(clients: &mut Vec<(u64, UnixStream)>, clock: &Clock) {
    let line = format!("{}\n", serde_json::json!({ "clock": clock, "now": now_ms() }));
    clients.retain_mut(|(_, s)| s.write_all(line.as_bytes()).is_ok());
}

fn end_ring(clock: &mut Clock, ringer: &mut Option<Player>) {
    clock.ringing = None;
    // dropping it stops the sound
    ringer.take();
    taunus_core::control::send("ring-end");
}

/// One request; true when the clock changed.
fn request(clock: &mut Clock, v: &serde_json::Value, ringer: &mut Option<Player>) -> bool {
    let now = now_ms();
    let ms = v["ms"].as_i64().unwrap_or(0);
    if let Some(a) = v.get("alarm").and_then(|a| serde_json::from_value::<Alarm>(a.clone()).ok()) {
        let mut a = a;
        if a.id == 0 {
            a.id = clock.alarms.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        }
        a.hour %= 24;
        a.minute %= 60;
        match clock.alarms.iter_mut().find(|x| x.id == a.id) {
            Some(x) => *x = a,
            None => clock.alarms.push(a),
        }
        clock.alarms.sort_by_key(|a| (a.hour, a.minute));
        return true;
    }
    if let Some(id) = v["delete"].as_u64() {
        clock.alarms.retain(|a| a.id != id);
        return true;
    }
    if let Some(t) = v["timer"].as_str() {
        match (t, clock.timer.as_mut()) {
            ("start", _) if ms > 0 => {
                clock.timer = Some(Timer { total_ms: ms, end_ms: Some(now + ms), left_ms: ms })
            }
            ("pause", Some(tm)) if tm.end_ms.is_some() => {
                tm.left_ms = tm.left(now);
                tm.end_ms = None;
            }
            ("resume", Some(tm)) if tm.end_ms.is_none() => tm.end_ms = Some(now + tm.left_ms),
            ("add", Some(tm)) => {
                tm.total_ms += ms;
                match tm.end_ms.as_mut() {
                    Some(e) => *e += ms,
                    None => tm.left_ms += ms,
                }
            }
            ("cancel", _) => clock.timer = None,
            _ => return false,
        }
        return true;
    }
    if let Some(r) = v["timer_ringtone"].as_str() {
        clock.timer_ringtone = r.into();
        return true;
    }
    if let Some(s) = v["stopwatch"].as_str() {
        let sw = &mut clock.stopwatch;
        match s {
            "start" if sw.since_ms.is_none() => sw.since_ms = Some(now),
            "pause" if sw.since_ms.is_some() => {
                sw.acc_ms = sw.elapsed(now);
                sw.since_ms = None;
            }
            "lap" if sw.since_ms.is_some() => sw.laps.push(sw.elapsed(now)),
            "reset" => *sw = Stopwatch::default(),
            _ => return false,
        }
        return true;
    }
    if let Some(r) = v["ring"].as_str() {
        let Some(ring) = clock.ringing.clone() else { return false };
        if r == "snooze" && ring.kind == "alarm" {
            clock.snoozed.push(Snoozed {
                label: ring.label,
                ringtone: ring.ringtone,
                at_ms: now + SNOOZE_MS,
            });
        }
        end_ring(clock, ringer);
        return true;
    }
    false
}
