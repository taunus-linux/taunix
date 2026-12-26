//! Ringing: starting it when something is due, telling the shell, ending it.
use taunus_clockd::{Clock, Due, Ring, RING_MAX_MS};
use taunus_ringtones::Player;

#[derive(Default)]
pub struct Ringer {
    /// dropping it stops the sound
    player: Option<Player>,
    /// the shell may come up after us; a ring is sent again until it answers
    told_shell: bool,
}

impl Ringer {
    /// Rings for what is `due`; true when the clock changed.
    pub fn ring(&mut self, clock: &mut Clock, due: &[Due], now: i64) -> bool {
        for d in due {
            eprintln!("taunus-clockd: ringing ({} {:?})", d.kind, d.label);
            mark_rung(clock, d);
        }
        let Some(d) = due.last() else { return false };
        clock.ringing = Some(Ring {
            kind: d.kind.into(),
            label: d.label.clone(),
            ringtone: d.ringtone.clone(),
            since_ms: now,
        });
        // replacing a playing one stops it
        self.player = Some(Player::start(&d.ringtone, "Alarm"));
        self.told_shell = false;
        true
    }

    /// Ends a ring nobody stopped, else tells the shell about it; true when the clock changed.
    pub fn follow_up(&mut self, clock: &mut Clock, now: i64) -> bool {
        let Some(r) = &clock.ringing else { return false };
        if now - r.since_ms > RING_MAX_MS {
            self.end(clock);
            return true;
        }
        if !self.told_shell {
            let msg = serde_json::json!({ "kind": r.kind, "label": r.label });
            self.told_shell = taunus_core::control::send(&format!("ring {msg}"));
        }
        false
    }

    /// Whether the shell still has to be told about the ring.
    pub fn awaits_shell(&self, clock: &Clock) -> bool {
        clock.ringing.is_some() && !self.told_shell
    }

    pub fn end(&mut self, clock: &mut Clock) {
        clock.ringing = None;
        self.player.take();
        if !taunus_core::control::send("ring-end") {
            eprintln!("taunus-clockd: could not tell the shell that the ring ended");
        }
    }
}

/// What has rung does not ring again: the timer and snoozes go, a one-off alarm switches off.
fn mark_rung(clock: &mut Clock, due: &Due) {
    if due.kind == "timer" {
        clock.timer = None;
        return;
    }
    let Some(id) = due.id else {
        clock.snoozed.retain(|s| s.at_ms != due.at_ms);
        return;
    };
    if let Some(a) = clock.alarms.iter_mut().find(|a| a.id == id) {
        if !a.repeats() {
            a.on = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_clockd::{Alarm, Snoozed, Timer};

    #[test]
    fn what_rang_does_not_ring_again() {
        let once = Alarm { id: 1, on: true, ..Default::default() };
        let weekly = Alarm { id: 2, days: [true; 7], ..once.clone() };
        let mut clock = Clock {
            alarms: vec![once, weekly],
            timer: Some(Timer::default()),
            snoozed: vec![Snoozed { label: String::new(), at_ms: 5, ringtone: String::new() }],
            ..Default::default()
        };
        let due =
            |kind, id| Due { at_ms: 5, kind, label: String::new(), ringtone: String::new(), id };
        for d in [due("alarm", Some(1)), due("alarm", Some(2))] {
            mark_rung(&mut clock, &d);
        }
        assert_eq!(clock.alarms.iter().map(|a| a.on).collect::<Vec<_>>(), [false, true]);
        assert_eq!(clock.snoozed.len(), 1);
        mark_rung(&mut clock, &due("alarm", None));
        assert!(clock.snoozed.is_empty());
        mark_rung(&mut clock, &due("timer", None));
        assert_eq!(clock.timer, None);
    }
}
