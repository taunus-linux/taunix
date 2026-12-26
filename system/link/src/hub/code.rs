//! The 6 digit code on the screen: one at a time, three tries, then a new one after a growing wait.
use std::time::{Duration, Instant};

pub const LIFETIME: Duration = Duration::from_secs(120);
pub const TRIES: u8 = 3;
/// The shortest time between two new codes (a stranger in range must not flash cards).
const BETWEEN: Duration = Duration::from_secs(10);
const MAX_WAIT: u64 = 600;

struct Live {
    digits: String,
    until: Instant,
    tries: u8,
}

#[derive(Default)]
pub struct Codes {
    live: Option<Live>,
    /// counts codes, so that an exchange with an old one is seen
    generation: u64,
    /// used up codes in a row
    failed: u32,
    not_before: Option<Instant>,
}

fn digits() -> String {
    // the last six digits of a random number below the largest multiple of a million: no bias
    loop {
        let mut b = [0u8; 4];
        getrandom::getrandom(&mut b).expect("random");
        let n = u32::from_le_bytes(b);
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

impl Codes {
    pub fn live(&self, now: Instant) -> Option<(&str, Duration)> {
        self.live.as_ref().filter(|l| l.until > now).map(|l| (l.digits.as_str(), l.until - now))
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The code to show: the live one, or a new one. Err: seconds to wait.
    pub fn start(&mut self, now: Instant) -> Result<(String, Duration), u64> {
        if let Some((d, left)) = self.live(now) {
            return Ok((d.to_string(), left));
        }
        if let Some(at) = self.not_before.filter(|at| *at > now) {
            return Err((at - now).as_secs() + 1);
        }
        let d = digits();
        self.live = Some(Live { digits: d.clone(), until: now + LIFETIME, tries: 0 });
        self.generation += 1;
        self.not_before = Some(now + BETWEEN);
        Ok((d, LIFETIME))
    }

    /// A MAC made with code `generation` was checked. True when the code is gone (right, or tries
    /// used up).
    pub fn tried(&mut self, right: bool, now: Instant) -> bool {
        if right {
            self.live = None;
            self.failed = 0;
            self.not_before = None;
            return true;
        }
        let Some(l) = &mut self.live else { return true };
        l.tries += 1;
        if l.tries < TRIES {
            return false;
        }
        self.live = None;
        self.failed += 1;
        let wait = (30u64 << (self.failed - 1).min(5)).min(MAX_WAIT);
        self.not_before = Some(now + Duration::from_secs(wait));
        true
    }

    /// True once when the code ran out.
    pub fn expired(&mut self, now: Instant) -> bool {
        if self.live.as_ref().is_some_and(|l| l.until <= now) {
            self.live = None;
            return true;
        }
        false
    }

    /// The user closed the card: that code is over.
    pub fn dismiss(&mut self, now: Instant) {
        if self.live.take().is_some() {
            self.not_before = Some(now + Duration::from_secs(30));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_tries_then_a_growing_wait() {
        let mut c = Codes::default();
        let t = Instant::now();
        let (first, _) = c.start(t).unwrap();
        assert!(taunus_companion_proto::code_ok(&first));
        assert_eq!(c.start(t).unwrap().0, first, "the same code while it lives");
        assert!(!c.tried(false, t) && !c.tried(false, t) && c.tried(false, t));
        assert_eq!(c.start(t), Err(31));
        let t = t + Duration::from_secs(31);
        c.start(t).unwrap();
        assert_eq!(c.generation(), 2);
        for _ in 0..3 {
            c.tried(false, t);
        }
        assert_eq!(c.start(t), Err(61), "twice as long");
        let t = t + Duration::from_secs(61);
        c.start(t).unwrap();
        assert!(c.tried(true, t));
        assert!(c.start(t).is_ok(), "success clears the wait");
    }

    #[test]
    fn runs_out() {
        let mut c = Codes::default();
        let t = Instant::now();
        c.start(t).unwrap();
        assert!(!c.expired(t + LIFETIME - Duration::from_secs(1)));
        assert!(c.expired(t + LIFETIME) && !c.expired(t + LIFETIME));
        assert!(c.live(t + LIFETIME).is_none());
    }
}
