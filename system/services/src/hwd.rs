//! taunus-hwd's line protocol and key logic. The daemon (root) reads the device's buttons and switches (the
//! profile's [keys]) and tells every client on SOCKET, one line each:
//!
//!   state mute=0 cover=1     on connect: where the switches are (only those the device has)
//!   mute 0|1                 the microphone/camera switch moved (1: off)
//!   cover 0|1                the camera cover moved (1: closed)
//!   volume up|down           a volume key was pressed or repeats
//!   screenshot               both volume keys together
//!
//! Clients may ask `poweroff`, `reboot` or `refresh <Hz>` (experimental display refresh rate) as root or the session
//! user; the answer is `ok` or `error <why>`.
use std::time::{Duration, Instant};

pub const SOCKET: &str = "/run/taunus-hwd.sock";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Mute(bool),
    Cover(bool),
    /// true: up
    Volume(bool),
    Screenshot,
    Power,
}

impl Event {
    pub fn line(&self) -> String {
        let b = |v: bool| if v { 1 } else { 0 };
        match self {
            Event::Mute(v) => format!("mute {}\n", b(*v)),
            Event::Cover(v) => format!("cover {}\n", b(*v)),
            Event::Volume(up) => format!("volume {}\n", if *up { "up" } else { "down" }),
            Event::Screenshot => "screenshot\n".into(),
            Event::Power => "power\n".into(),
        }
    }

    pub fn parse(line: &str) -> Option<Event> {
        let mut w = line.split_whitespace();
        let ev = match (w.next()?, w.next()) {
            ("mute", Some(v)) => Event::Mute(bit(v)?),
            ("cover", Some(v)) => Event::Cover(bit(v)?),
            ("volume", Some("up")) => Event::Volume(true),
            ("volume", Some("down")) => Event::Volume(false),
            ("screenshot", None) => Event::Screenshot,
            ("power", None) => Event::Power,
            _ => return None,
        };
        w.next().is_none().then_some(ev)
    }
}

fn bit(v: &str) -> Option<bool> {
    match v {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// The switches' positions (None: the device has no such switch).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub mute: Option<bool>,
    pub cover: Option<bool>,
}

impl State {
    pub fn line(&self) -> String {
        let mut s = "state".to_string();
        for (k, v) in [("mute", self.mute), ("cover", self.cover)] {
            if let Some(v) = v {
                s += &format!(" {k}={}", v as u8);
            }
        }
        s + "\n"
    }

    pub fn parse(line: &str) -> Option<State> {
        let mut w = line.split_whitespace();
        (w.next()? == "state").then_some(())?;
        let mut st = State::default();
        for kv in w {
            match kv.split_once('=')? {
                ("mute", v) => st.mute = Some(bit(v)?),
                ("cover", v) => st.cover = Some(bit(v)?),
                _ => {} // newer fields
            }
        }
        Some(st)
    }

    /// Note an event; true when it changed something.
    pub fn apply(&mut self, e: Event) -> bool {
        let (slot, v) = match e {
            Event::Mute(v) => (&mut self.mute, v),
            Event::Cover(v) => (&mut self.cover, v),
            _ => return false,
        };
        let changed = *slot != Some(v);
        *slot = Some(v);
        changed
    }
}

/// What a client may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Poweroff,
    Reboot,
    RebootRecovery,
    /// display refresh rate in Hz (refresh.rs)
    Refresh(u32),
}

impl Request {
    pub fn parse(line: &str) -> Option<Request> {
        match line.trim() {
            "poweroff" => Some(Request::Poweroff),
            "reboot" => Some(Request::Reboot),
            "reboot recovery" => Some(Request::RebootRecovery),
            line => line.strip_prefix("refresh ")?.parse().ok().map(Request::Refresh),
        }
    }

    /// The request word; for the power requests also the program in /sbin.
    pub fn word(&self) -> &'static str {
        match self {
            Request::Poweroff => "poweroff",
            Request::Reboot | Request::RebootRecovery => "reboot",
            Request::Refresh(_) => "refresh",
        }
    }

    pub fn line(&self) -> String {
        match self {
            Request::RebootRecovery => "reboot recovery\n".into(),
            Request::Refresh(hz) => format!("{} {hz}\n", self.word()),
            _ => format!("{}\n", self.word()),
        }
    }
}

/// Who may send requests (power off, restart, refresh rate): root and the session user.
pub fn may_power(uid: u32, session_uid: Option<u32>) -> bool {
    uid == 0 || Some(uid) == session_uid
}

/// A volume key waits a moment for the other one: both together are a screenshot, not two volume steps.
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

/// From `amixer sget`'s output: every channel's percentage.
pub fn amixer_percents(out: &str) -> Vec<u8> {
    out.lines()
        .filter(|l| {
            l.trim_start().starts_with(|c: char| c.is_ascii_alphabetic()) && l.contains(':')
        })
        .filter_map(|l| {
            let a = l.find('[')?;
            l[a + 1..].split(']').next()?.strip_suffix('%')?.parse().ok()
        })
        .collect()
}

/// The driver left the volume where it starts (all channels at 0): set the profile's.
pub fn needs_initial_volume(percents: &[u8]) -> bool {
    !percents.is_empty() && percents.iter().all(|p| *p == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        for e in [
            Event::Mute(true),
            Event::Mute(false),
            Event::Cover(true),
            Event::Volume(true),
            Event::Volume(false),
            Event::Screenshot,
            Event::Power,
        ] {
            assert_eq!(Event::parse(&e.line()), Some(e));
        }
        assert_eq!(Event::parse("volume sideways"), None);
        assert_eq!(Event::parse("mute 2"), None);
        assert_eq!(Event::parse("screenshot now"), None);
        assert_eq!(Event::parse(""), None);

        let s = State { mute: Some(false), cover: Some(true) };
        assert_eq!(s.line(), "state mute=0 cover=1\n");
        assert_eq!(State::parse(&s.line()), Some(s));
        assert_eq!(State::default().line(), "state\n");
        assert_eq!(State::parse("state"), Some(State::default()));
        assert_eq!(State::parse("state mute=1 later=x").unwrap().mute, Some(true));
        assert_eq!(State::parse("mute 1"), None);
        assert_eq!(State::parse("state mute=7"), None);
    }

    #[test]
    fn state_follows_events() {
        let mut s = State::default();
        assert!(s.apply(Event::Mute(true)));
        assert!(!s.apply(Event::Mute(true)));
        assert!(!s.apply(Event::Volume(true)));
        assert!(s.apply(Event::Cover(false)));
        assert_eq!(s, State { mute: Some(true), cover: Some(false) });
    }

    #[test]
    fn requests_and_peers() {
        assert_eq!(Request::parse("poweroff\n"), Some(Request::Poweroff));
        assert_eq!(Request::parse("reboot"), Some(Request::Reboot));
        assert_eq!(Request::parse("reboot recovery\n"), Some(Request::RebootRecovery));
        assert_eq!(Request::parse(&Request::RebootRecovery.line()), Some(Request::RebootRecovery));
        assert_eq!(Request::parse("reboot now"), None);
        assert_eq!(Request::parse(Request::Reboot.word()), Some(Request::Reboot));
        assert_eq!(Request::parse(&Request::Refresh(30).line()), Some(Request::Refresh(30)));
        assert_eq!(Request::parse("refresh"), None);
        assert_eq!(Request::parse("refresh -1"), None);
        assert_eq!(Request::parse("refresh 30 40"), None);
        assert!(may_power(0, None));
        assert!(may_power(1000, Some(1000)));
        assert!(!may_power(1001, Some(1000)));
        assert!(!may_power(1000, None));
    }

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

    #[test]
    fn amixer_output() {
        let out = "Simple mixer control 'Master',0\n  Capabilities: pvolume\n  Playback channels: Front Left - Front Right\n  Limits: Playback 0 - 158\n  Mono:\n  Front Left: Playback 119 [75%]\n  Front Right: Playback 119 [75%]\n";
        assert_eq!(amixer_percents(out), [75, 75]);
        assert!(!needs_initial_volume(&amixer_percents(out)));
        let zero = out.replace("119 [75%]", "0 [0%]");
        assert!(needs_initial_volume(&amixer_percents(&zero)));
        let mono = "Simple mixer control 'Master',0\n  Mono: Playback 0 [0%] [-99.99dB]\n";
        assert_eq!(amixer_percents(mono), [0]);
        assert!(!needs_initial_volume(&[]));
        assert!(!needs_initial_volume(&[0, 3]));
    }
}
