//! The command line taunus-authd starts this program with: the step and the descriptors it passes.
use crate::flow::Kind;
use std::os::fd::RawFd;

pub struct Args {
    pub kind: Kind,
    pub link: RawFd,
    pub touch: Option<RawFd>,
    pub keys: Vec<RawFd>,
    /// the phone's keys, from authd, a word a line
    pub feed: Option<RawFd>,
}

pub fn args() -> Option<Args> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| a.iter().position(|x| x == name).and_then(|i| a.get(i + 1));
    let kind = match get("--kind")?.as_str() {
        "on" => Kind::On,
        "off" => Kind::Off,
        "change" => Kind::Change,
        _ => return None,
    };
    let fds = |v: Option<&String>| -> Vec<RawFd> {
        v.map(|s| s.split(',').filter_map(|f| f.parse().ok()).collect()).unwrap_or_default()
    };
    Some(Args {
        kind,
        link: get("--link")?.parse().ok()?,
        touch: fds(get("--touch")).first().copied(),
        keys: fds(get("--keys")),
        feed: get("--feed").and_then(|f| f.parse().ok()),
    })
}
