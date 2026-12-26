//! A phone's requests: the allow list, the limits, and where each one goes.
use super::Hub;
use serde_json::{json, Value};
use std::time::Instant;
use taunus_companion_ipc::{FromLink, Request};
use taunus_companion_proto::api::{Edit, KeyPress, Motion, PhoneId, Text, MAX_TEXT};
use taunus_companion_proto::{role, Error, Link, Role, ToDevice};

/// Requests a second, and how many may come at once (a touchpad sends many).
const RATE: f64 = 150.0;
const BURST: f64 = 300.0;

pub(super) struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Default for Bucket {
    fn default() -> Bucket {
        Bucket { tokens: BURST, at: Instant::now() }
    }
}

impl Bucket {
    fn take(&mut self, now: Instant) -> bool {
        self.tokens =
            (self.tokens + now.saturating_duration_since(self.at).as_secs_f64() * RATE).min(BURST);
        self.at = now;
        let ok = self.tokens >= 1.0;
        if ok {
            self.tokens -= 1.0;
        }
        ok
    }
}

/// The shell gets only input that is what it says.
fn input_ok(method: &str, p: &Value) -> bool {
    fn is<T: serde::de::DeserializeOwned>(p: &Value) -> Option<T> {
        serde_json::from_value(p.clone()).ok()
    }
    match method {
        "remote.key" => is::<KeyPress>(p).is_some(),
        "remote.text" => is::<Text>(p).is_some_and(|t| t.text.chars().count() <= MAX_TEXT),
        "remote.edit" => is::<Edit>(p).is_some_and(|e| e.delete as usize <= MAX_TEXT),
        "remote.pointer" | "remote.scroll" => {
            is::<Motion>(p).is_some_and(|m| m.dx.abs() <= 10_000.0 && m.dy.abs() <= 10_000.0)
        }
        _ => true,
    }
}

fn to_session(
    conn: u64,
    id: Option<u32>,
    role: Role,
    link: Link,
    method: &str,
    p: Value,
) -> FromLink {
    let bluetooth = link == Link::Bluetooth;
    FromLink::Request(Request { conn, id, role, bluetooth, m: method.into(), p })
}

impl Hub {
    /// One line of a phone after its hello. False: the connection is not to be read on.
    pub fn line(&mut self, conn: u64, line: &str, now: Instant) -> bool {
        match ToDevice::parse(line) {
            Ok(ToDevice::Request { id, method, params }) => {
                self.request(conn, id, &method, params, now)
            }
            _ => self.close(conn),
        }
        self.conns.contains_key(&conn)
    }

    pub fn request(&mut self, conn: u64, id: Option<u32>, method: &str, p: Value, now: Instant) {
        let Some(c) = self.conns.get_mut(&conn).filter(|c| !c.transfer) else { return };
        if !c.bucket.take(now) {
            return self.reply(conn, id, Err(Error::rate(1)));
        }
        let (who, link, phone) = (c.role, c.link, c.id.clone());
        if !role::known(method) {
            return self.reply(conn, id, Err(Error::unsupported("unknown method")));
        }
        if !who.may(method, link) {
            return self.reply(conn, id, Err(Error::forbidden()));
        }
        let result = match method {
            "code.start" => self.code_start(conn, now),
            "code.pake" => self.code_pake(conn, p, now),
            "code.confirm" => {
                let r = self.code_confirm(conn, p, now);
                let right = r.is_ok();
                // the device's MAC goes out before the role event
                self.reply(conn, id, r);
                if right {
                    self.proven(conn);
                }
                return;
            }
            "pair.request" => self.pair_request(conn, p, now),
            "unpair" => {
                self.reply(conn, id, Ok(json!({})));
                self.remove(&phone);
                return;
            }
            "phones.list" => Ok(json!({"phones": self.phones(Some(&phone))})),
            "phones.remove" => match serde_json::from_value::<PhoneId>(p) {
                Ok(which) => {
                    self.reply(conn, id, Ok(json!({})));
                    self.remove(&which.id);
                    return;
                }
                Err(e) => Err(Error::invalid(e.to_string())),
            },
            m if m.starts_with("remote.") => self.remote_input(conn, who, link, m, p),
            "setup.passcode" => self.setup_passcode(p),
            m => match self.forward(conn, id, who, link, m, p) {
                // the program it went to answers
                Ok(()) => return,
                Err(e) => Err(e),
            },
        };
        self.reply(conn, id, result);
    }

    /// `remote.*`: checked, passed to the shell, answered at once.
    fn remote_input(
        &mut self,
        conn: u64,
        role: Role,
        link: Link,
        method: &str,
        p: Value,
    ) -> Result<Value, Error> {
        if !input_ok(method, &p) {
            return Err(Error::invalid("bad input"));
        }
        let request = to_session(conn, None, role, link, method, p);
        if !self.to_shell(request) {
            return Err(Error::failed("the device is not ready"));
        }
        Ok(json!({}))
    }

    /// What a session program answers itself.
    fn forward(
        &mut self,
        conn: u64,
        id: Option<u32>,
        role: Role,
        link: Link,
        method: &str,
        p: Value,
    ) -> Result<(), Error> {
        if method == "setup.finish" {
            self.finish_allowed()?;
        }
        let request = to_session(conn, id, role, link, method, p);
        // flows are the shell's own screens; the rest is companiond's
        let sent = if method.starts_with("flow.") {
            self.to_shell(request)
        } else {
            self.to_companion(request)
        };
        sent.then_some(()).ok_or_else(|| Error::failed("the device is not ready"))
    }
}
