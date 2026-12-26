//! accounts.* (taunus-accountsd) and speech.* (taunus-voice): their sockets, passed through.
//! Answers go out through the protocol's own types, so nothing else the services say reaches a
//! phone.
use crate::methods::{ok, params};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_companion_proto::api::{
    AccountId, AccountModel, Accounts, CalendarSwitch, Language, LoginRequest, NewAccount, Speech,
    UseLanguage,
};
use taunus_companion_proto::Error;

const RID: u64 = 7;

/// Send `request` (if any) and read lines until `pick` takes one.
fn talk<T>(
    socket: &str,
    request: Option<Value>,
    wait: Duration,
    pick: impl Fn(Value) -> Option<T>,
) -> Result<T, Error> {
    let down = || Error::failed(format!("{socket} is not running"));
    let mut s =
        UnixStream::connect(taunus_core::paths::runtime_dir().join(socket)).map_err(|_| down())?;
    s.set_read_timeout(Some(wait)).map_err(|_| down())?;
    if let Some(r) = request {
        writeln!(s, "{r}").map_err(|_| down())?;
    }
    for line in BufReader::new(s).lines() {
        let line = line.map_err(|_| Error::failed("no answer"))?;
        if let Some(found) = serde_json::from_str(&line).ok().and_then(&pick) {
            return Ok(found);
        }
    }
    Err(down())
}

/// A request that has no answer.
fn tell(socket: &str, request: Value) -> Result<Value, Error> {
    let mut s = UnixStream::connect(taunus_core::paths::runtime_dir().join(socket))
        .map_err(|_| Error::failed(format!("{socket} is not running")))?;
    writeln!(s, "{request}").map_err(|e| Error::failed(e.to_string()))?;
    Ok(json!({}))
}

const ACCOUNTS: &str = "taunus-accountsd.sock";
const VOICE: &str = "taunus-voice.sock";

pub fn accounts() -> Result<Accounts, Error> {
    talk(ACCOUNTS, None, Duration::from_secs(5), |v| {
        v.get("accounts")?;
        serde_json::from_value(v).ok()
    })
}

pub fn speech() -> Result<Speech, Error> {
    talk(VOICE, Some(json!({"speech": "list"})), Duration::from_secs(5), |v| {
        serde_json::from_value(v.get("speech")?.clone()).ok()
    })
}

/// Checked with the server before it is saved, which takes a while.
fn add(a: NewAccount) -> Result<Value, Error> {
    let request = json!({"rid": RID, "add": a});
    let answer = talk(ACCOUNTS, Some(request), Duration::from_secs(60), |v| {
        (v["reply"] == RID).then_some(v)
    })?;
    match answer["added"].as_u64() {
        Some(id) => ok(AccountId { id }),
        None => Err(Error::failed(answer["error"].as_str().unwrap_or("could not add the account"))),
    }
}

pub fn call(method: &str, p: Value) -> Result<Value, Error> {
    match method {
        "accounts.list" => ok(accounts()?),
        "accounts.add" => add(params(p)?),
        "accounts.remove" => tell(ACCOUNTS, json!({"remove": params::<AccountId>(p)?.id})),
        "accounts.calendar" => tell(ACCOUNTS, json!({"calendar": params::<CalendarSwitch>(p)?})),
        "accounts.sync" => tell(ACCOUNTS, json!({"sync": true})),
        "accounts.model" => tell(ACCOUNTS, json!({"set_model": params::<AccountModel>(p)?})),
        "accounts.login" => match params::<LoginRequest>(p)?.provider.as_str() {
            // Google signs in on the device's screen: the flow
            provider @ ("microsoft" | "cancel") => tell(ACCOUNTS, json!({"login": provider})),
            _ => Err(Error::invalid("provider must be microsoft or cancel")),
        },
        "speech.list" => ok(speech()?),
        "speech.download" => tell(VOICE, json!({"speech_download": params::<Language>(p)?.code})),
        "speech.cancel" => tell(VOICE, json!({"speech_cancel": params::<Language>(p)?.code})),
        "speech.remove" => tell(VOICE, json!({"speech_remove": params::<Language>(p)?.code})),
        "speech.use" => {
            let u: UseLanguage = params(p)?;
            tell(VOICE, json!({"speech_active": u.code, "on": u.on}))
        }
        _ => Err(Error::unsupported("unknown method")),
    }
}
