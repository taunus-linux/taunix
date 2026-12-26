//! taunus-hwd's line protocol and key logic. The daemon (root) reads the device's buttons and
//! switches (the profile's [keys]) and tells every client on SOCKET, one line each:
//!
//!   state mute=0 cover=1     on connect: where the switches are (only those the device has)
//!   mute 0|1                 the microphone/camera switch moved (1: off)
//!   cover 0|1                the camera cover moved (1: closed)
//!   volume up|down           a volume key was pressed or repeats
//!   screenshot               both volume keys together
//!
//! Clients may ask `poweroff`, `reboot` or `refresh <Hz>` (experimental display refresh rate) as
//! root or the session user; the answer is `ok` or `error <why>`.
use std::io::{BufRead, Read};

mod combo;
mod volume;
pub use combo::{Combo, COMBO_WAIT};
pub use volume::{amixer_percents, needs_initial_volume};

pub const SOCKET: &str = "/run/taunus-hwd.sock";

/// What the daemon tells its clients.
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
    /// The line sent to clients, newline included.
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

    /// None: not a whole, known event line.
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

/// The longest request line a client may send, newline included.
const MAX_REQUEST: u64 = 64;

/// A client's next request line. None: hung up, unreadable, or too long (any user may connect, so
/// the daemon does not buffer what they send without limit).
pub fn read_request(client: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    let n = client.take(MAX_REQUEST + 1).read_line(&mut line).ok()?;
    (n > 0 && n as u64 <= MAX_REQUEST).then_some(line)
}

/// Who may send requests (power off, restart, refresh rate): root and the session user.
pub fn may_power(uid: u32, session_uid: Option<u32>) -> bool {
    uid == 0 || Some(uid) == session_uid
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
    fn request_lines_are_bounded() {
        let mut r = &b"reboot\nrefresh 30\n"[..];
        assert_eq!(read_request(&mut r).as_deref(), Some("reboot\n"));
        assert_eq!(read_request(&mut r).as_deref(), Some("refresh 30\n"));
        assert_eq!(read_request(&mut r), None);
        let long = vec![b'x'; 1 << 16];
        assert_eq!(read_request(&mut &long[..]), None);
        assert_eq!(read_request(&mut &b"\xff\n"[..]), None);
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
}
