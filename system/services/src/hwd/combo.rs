//! The volume keys: single steps, repeats and both together (a screenshot).
use super::Event;
use std::time::{Duration, Instant};

/// A volume key waits a moment for the other one: both together are a screenshot, not two volume
/// steps.
pub const COMBO_WAIT: Duration = Duration::from_millis(90);

/// The volume keys: presses, repeats and the two-key combination.
pub struct Combo {
    up: u16,
    down: u16,
    up_held: bool,
    down_held: bool,
    /// both were pressed: no volume steps until both are up again
    combo: bool,
    pending: Option<(u16, Instant)>,
}

impl Combo {
    pub fn new(up: u16, down: u16) -> Combo {
        Combo { up, down, up_held: false, down_held: false, combo: false, pending: None }
    }

    pub fn is_key(&self, code: u16) -> bool {
        code == self.up || code == self.down
    }

    /// When `expire` has to be called (a key waiting for its partner).
    pub fn deadline(&self) -> Option<Instant> {
        self.pending.map(|(_, t)| t)
    }

    /// The wait is over: the waiting key was a plain press.
    pub fn expire(&mut self, now: Instant) -> Option<Event> {
        let (c, t) = self.pending?;
        (now >= t).then(|| {
            self.pending = None;
            self.step(c)
        })
    }

    fn step(&self, code: u16) -> Event {
        Event::Volume(code == self.up)
    }

    /// An EV_KEY event of one of the keys (value 1 press, 0 release, 2 repeat).
    pub fn key(&mut self, code: u16, value: i32, now: Instant) -> Option<Event> {
        let down = value != 0;
        if value != 2 {
            if code == self.up {
                self.up_held = down
            } else {
                self.down_held = down
            }
        }
        if !self.up_held && !self.down_held && !down {
            self.combo = false;
        }
        match value {
            1 if self.pending.is_some_and(|(p, _)| p != code) => {
                self.pending = None;
                self.combo = true;
                Some(Event::Screenshot)
            }
            1 if !self.combo => {
                self.pending = Some((code, now + COMBO_WAIT));
                None
            }
            2 if !self.combo => {
                self.pending = None;
                Some(self.step(code))
            }
            // released before the wait was over: a plain press
            0 if self.pending.is_some_and(|(p, _)| p == code) => {
                self.pending = None;
                Some(self.step(code))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: u16 = 115;
    const DN: u16 = 114;

    #[test]
    fn single_press_waits_for_partner() {
        let t = Instant::now();
        let mut c = Combo::new(UP, DN);
        assert_eq!(c.key(UP, 1, t), None);
        assert_eq!(c.deadline(), Some(t + COMBO_WAIT));
        assert_eq!(c.expire(t + Duration::from_millis(10)), None);
        assert_eq!(c.expire(t + COMBO_WAIT), Some(Event::Volume(true)));
        assert_eq!(c.deadline(), None);
        assert_eq!(c.key(UP, 0, t + Duration::from_millis(200)), None);
        // released quickly: the step comes with the release
        assert_eq!(c.key(DN, 1, t), None);
        assert_eq!(c.key(DN, 0, t + Duration::from_millis(30)), Some(Event::Volume(false)));
        assert_eq!(c.deadline(), None);
    }

    #[test]
    fn repeat_steps() {
        let t = Instant::now();
        let mut c = Combo::new(UP, DN);
        c.key(DN, 1, t);
        assert_eq!(c.key(DN, 2, t + Duration::from_millis(300)), Some(Event::Volume(false)));
        assert_eq!(c.key(DN, 2, t + Duration::from_millis(330)), Some(Event::Volume(false)));
        assert_eq!(c.key(DN, 0, t + Duration::from_millis(340)), None);
    }

    #[test]
    fn both_keys_screenshot_once() {
        let t = Instant::now();
        let mut c = Combo::new(UP, DN);
        c.key(UP, 1, t);
        assert_eq!(c.key(DN, 1, t + Duration::from_millis(40)), Some(Event::Screenshot));
        assert_eq!(c.deadline(), None);
        // held: repeats and the releases change nothing
        assert_eq!(c.key(UP, 2, t + Duration::from_millis(400)), None);
        assert_eq!(c.key(UP, 0, t + Duration::from_millis(500)), None);
        assert_eq!(c.key(DN, 2, t + Duration::from_millis(510)), None);
        assert_eq!(c.key(DN, 0, t + Duration::from_millis(520)), None);
        // and then a normal press again
        c.key(UP, 1, t + Duration::from_secs(1));
        assert_eq!(c.key(UP, 0, t + Duration::from_secs(1)), Some(Event::Volume(true)));
    }
}
