//! Who may ask for what: one request line from a checked peer, its answer and what is to be done.
use super::config::Conf;
use ed25519_dalek::{Signer, SigningKey};
use taunus_core::{attest, passcode, rootdebug};
use taunus_keyd::guard::{other, Guard, Refusal};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Peer {
    Shell,
    Settings,
    /// taunus-linkd, for the phone that sets up a new device: it opens the first-passcode window
    /// and feeds it keys
    Link,
    /// the passcode window authd started itself (its socket pair, not the service socket)
    Window,
}

/// What to do with tdtd --root after an answer.
#[derive(PartialEq, Debug)]
pub(super) enum Act {
    None,
    Start,
    Stop,
    /// restart the device (factory reset)
    Reboot,
    /// open the passcode window of this kind
    Open(&'static str),
    /// say whether it is open
    State,
    /// close it
    Close,
    /// press this key in it (a digit, `back` or `ok`)
    Key(&'static str),
}

/// The keys a phone may press in the window.
pub(super) const KEYS: [&str; 12] =
    ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "back", "ok"];

pub(super) fn code_arg(v: &str) -> Option<&str> {
    (v != "-").then_some(v)
}

pub(super) fn handle(
    c: &Conf,
    g: &Guard,
    key: &SigningKey,
    who: Peer,
    uid: u32,
    line: &str,
    now: u64,
) -> Result<(String, Act), Refusal> {
    let f: Vec<&str> = line.split(' ').collect();
    match (who, &f[..]) {
        (_, ["status"]) => {
            let st = match passcode::length_in(&g.dir) {
                Some(length) if g.has_passcode() => {
                    taunus_core::authd::Status::Set { length, wait: g.wait(now) }
                }
                _ if g.has_passcode() => {
                    taunus_core::authd::Status::Set { length: 0, wait: g.wait(now) }
                }
                _ => taunus_core::authd::Status::None,
            };
            Ok((st.render(), Act::None))
        }
        (_, ["check", code]) => g.check(code, now).map(|()| ("ok".into(), Act::None)),
        (Peer::Shell, ["attest", ..]) => sign_for(g, key, uid, line, now).map(|t| (t, Act::None)),
        (Peer::Shell | Peer::Settings, ["passcode", "open", kind @ ("on" | "change" | "off")]) => {
            let kind = ["on", "change", "off"].into_iter().find(|k| k == kind).unwrap_or("change");
            Ok(("ok".into(), Act::Open(kind)))
        }
        // a phone sets up a new device: only the first passcode, and only the digits it types go
        // into the window
        (Peer::Link, ["passcode", "open", "on"]) => Ok(("ok".into(), Act::Open("on"))),
        (Peer::Link, ["passcode", "key", k]) => match KEYS.iter().find(|n| *n == k) {
            Some(k) => Ok(("ok".into(), Act::Key(k))),
            None => Err(Refusal::Other(format!("no such key: {k}"))),
        },
        (Peer::Shell | Peer::Settings | Peer::Link, ["passcode", "state"]) => {
            Ok(("idle".into(), Act::State))
        }
        // closing can set nothing: a program that moves on (Setup, the phone) may do it
        (Peer::Shell | Peer::Settings | Peer::Link, ["passcode", "close"]) => {
            Ok(("ok".into(), Act::Close))
        }
        (Peer::Window, ["passcode", old, new]) => {
            g.set_passcode(code_arg(old), code_arg(new), now)?;
            eprintln!("taunus-authd: passcode {}", if *new == "-" { "removed" } else { "set" });
            // release: without a passcode there is no rooted debugging
            let act = if *new == "-" && !g.debug { Act::Stop } else { Act::None };
            Ok(("ok".into(), act))
        }
        (Peer::Shell, ["rootdebug", "on", code, keys @ ..]) => {
            let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
            let a = g.on(code_arg(code), &keys, now, rootdebug::boot_now())?;
            eprintln!(
                "taunus-authd: rooted debugging on for {} computer(s){}",
                a.keys.len(),
                if a.expires > 0 { format!(", until {}", a.expires) } else { String::new() }
            );
            Ok(("ok".into(), Act::Start))
        }
        (Peer::Shell, ["rootdebug", "off"]) => {
            g.off();
            eprintln!("taunus-authd: rooted debugging off");
            Ok(("ok".into(), Act::Stop))
        }
        (Peer::Shell, ["rootdebug", "keep"]) => {
            g.keep()?;
            eprintln!("taunus-authd: rooted debugging kept after the restart");
            Ok(("ok".into(), Act::Start))
        }
        (Peer::Shell, ["rootdebug", "status"]) => {
            Ok((g.status(rootdebug::boot_now()).into(), Act::None))
        }
        (Peer::Shell, ["factory-reset", code]) => {
            match (g.has_passcode(), code_arg(code)) {
                (true, Some(code)) => g.check(code, now)?,
                (true, None) => return Err(Refusal::Wrong),
                (false, Some(_)) => return Err(Refusal::NoPasscode),
                (false, None) => {}
            }
            std::fs::write(&c.reset, "").map_err(other)?;
            eprintln!("taunus-authd: factory reset: erasing the user partition at the next start");
            Ok(("ok".into(), Act::Reboot))
        }
        _ => Err(other(format!("bad request from {who:?}"))),
    }
}

/// `attest PURPOSE NONCE CODE` from user `uid`.
pub(super) fn sign_for(
    g: &Guard,
    key: &SigningKey,
    uid: u32,
    line: &str,
    now: u64,
) -> Result<String, Refusal> {
    let f: Vec<&str> = line.split(' ').collect();
    let ["attest", purpose, nonce, code] = f[..] else { return Err(other("bad request")) };
    if !attest::purpose_ok(purpose) || !attest::nonce_ok(nonce) {
        return Err(other("bad purpose or nonce"));
    }
    g.check(code, now)?;
    let issued = attest::now();
    let expires = issued + attest::LIFETIME;
    let sig = key.sign(attest::message(uid, purpose, nonce, issued, expires).as_bytes());
    Ok(attest::token(uid, purpose, nonce, issued, expires, &sig.to_bytes()))
}
