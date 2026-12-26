//! The clients' requests: checking them and applying them to the clock.
use crate::ring::Ringer;
use serde_json::Value;
use taunus_clockd::{now_ms, Alarm, Clock, Snoozed, Stopwatch, Timer, SNOOZE_MS};

/// The longest time a request may give the timer: more is a mistake, and the sums would overflow.
const MAX_TIMER_MS: u64 = 365 * 24 * 3_600_000;

fn reject(why: &str) -> bool {
    eprintln!("taunus-clockd: ignoring a request: {why}");
    false
}

/// One request; true when the clock changed.
pub fn apply(clock: &mut Clock, v: &Value, ringer: &mut Ringer) -> bool {
    if let Some(a) = v.get("alarm") {
        match serde_json::from_value::<Alarm>(a.clone()) {
            Ok(a) => return save_alarm(clock, a),
            Err(e) => eprintln!("taunus-clockd: not an alarm: {e}"),
        }
    }
    if let Some(id) = v["delete"].as_u64() {
        clock.alarms.retain(|a| a.id != id);
        return true;
    }
    if let Some(t) = v["timer"].as_str() {
        return timer(clock, t, v["ms"].as_i64().unwrap_or(0));
    }
    if let Some(r) = v["timer_ringtone"].as_str() {
        clock.timer_ringtone = r.into();
        return true;
    }
    if let Some(s) = v["stopwatch"].as_str() {
        return stopwatch(&mut clock.stopwatch, s);
    }
    if let Some(r) = v["ring"].as_str() {
        return answer_ring(clock, r, ringer);
    }
    reject("unknown")
}

fn save_alarm(clock: &mut Clock, mut a: Alarm) -> bool {
    // the next new alarm gets the highest id + 1
    if a.id == u64::MAX {
        return reject("alarm id out of range");
    }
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
    true
}

fn timer(clock: &mut Clock, verb: &str, ms: i64) -> bool {
    let now = now_ms();
    if ms.unsigned_abs() > MAX_TIMER_MS {
        return reject("timer time out of range");
    }
    match (verb, clock.timer.as_mut()) {
        ("start", _) if ms > 0 => {
            clock.timer = Some(Timer { total_ms: ms, end_ms: Some(now + ms), left_ms: ms })
        }
        ("start", _) => return reject("a timer needs a time above zero"),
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
    true
}

fn stopwatch(sw: &mut Stopwatch, verb: &str) -> bool {
    let now = now_ms();
    match verb {
        "start" if sw.since_ms.is_none() => sw.since_ms = Some(now),
        "pause" if sw.since_ms.is_some() => {
            sw.acc_ms = sw.elapsed(now);
            sw.since_ms = None;
        }
        "lap" if sw.since_ms.is_some() => sw.laps.push(sw.elapsed(now)),
        "reset" => *sw = Stopwatch::default(),
        _ => return false,
    }
    true
}

fn answer_ring(clock: &mut Clock, verb: &str, ringer: &mut Ringer) -> bool {
    if verb != "stop" && verb != "snooze" {
        return reject("a ring is answered with stop or snooze");
    }
    let Some(ring) = clock.ringing.clone() else { return false };
    if verb == "snooze" && ring.kind == "alarm" {
        clock.snoozed.push(Snoozed {
            label: ring.label,
            ringtone: ring.ringtone,
            at_ms: now_ms() + SNOOZE_MS,
        });
    }
    ringer.end(clock);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use taunus_clockd::Ring;

    fn send(clock: &mut Clock, v: Value) -> bool {
        apply(clock, &v, &mut Ringer::default())
    }

    #[test]
    fn times_out_of_range_are_rejected() {
        let mut clock = Clock::default();
        assert!(!send(&mut clock, json!({ "timer": "start", "ms": i64::MAX })));
        assert!(!send(&mut clock, json!({ "timer": "start", "ms": 0 })));
        assert_eq!(clock.timer, None);
        assert!(send(&mut clock, json!({ "timer": "start", "ms": 60_000 })));
        let started = clock.timer.clone();
        assert!(!send(&mut clock, json!({ "timer": "add", "ms": i64::MAX })));
        assert!(!send(&mut clock, json!({ "timer": "add", "ms": i64::MIN })));
        assert_eq!(clock.timer, started);
    }

    #[test]
    fn bad_alarms_and_answers_are_rejected() {
        let mut clock = Clock::default();
        let alarm = |id: u64| json!({ "alarm": { "id": id, "hour": 7, "minute": 0, "on": true } });
        assert!(!send(&mut clock, alarm(u64::MAX)));
        assert!(!send(&mut clock, json!({ "alarm": { "hour": "seven" } })));
        assert!(clock.alarms.is_empty());
        assert!(send(&mut clock, alarm(0)));
        assert_eq!(clock.alarms[0].id, 1);
        clock.ringing = Some(Ring {
            kind: "alarm".into(),
            label: String::new(),
            ringtone: String::new(),
            since_ms: 0,
        });
        assert!(!send(&mut clock, json!({ "ring": "later" })));
        assert!(clock.ringing.is_some());
    }
}
