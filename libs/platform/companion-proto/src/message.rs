//! The control channel: one JSON object per line.
use crate::error::Error;
use crate::role::Role;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// What the device says about itself before anything is proven.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    /// "tab" or "tv"
    pub form: String,
    /// false: never set up with or without a phone; a code gives the setup role
    pub claimed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToDevice {
    /// the first line: `{"hello":1,"name":"Pixel 8"}`
    Hello { version: u32, name: String },
    /// `{"id":7,"m":"..","p":{..}}`; without `id` there is no reply (pointer moves)
    Request { id: Option<u32>, method: String, params: Value },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToPhone {
    /// `{"hello":1,"role":"none","device":{..}}`
    Welcome { version: u32, role: Role, device: DeviceInfo },
    /// `{"hello":2,"err":{"code":"version",..}}`, then the device closes
    Rejected { version: u32, error: Error },
    /// `{"id":7,"ok":{}}` or `{"id":7,"err":{..}}`
    Reply { id: u32, result: Result<Value, Error> },
    /// `{"ev":"..","p":{..}}`
    Event { name: String, params: Value },
}

fn object(line: &str) -> Result<Map<String, Value>, Error> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(Error::invalid("not a JSON object")),
    }
}

fn number(m: &Map<String, Value>, key: &str) -> Option<u32> {
    m.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())
}

fn params(m: &mut Map<String, Value>) -> Value {
    match m.remove("p") {
        Some(Value::Null) | None => Value::Object(Map::new()),
        Some(p) => p,
    }
}

fn line(v: Value) -> String {
    let mut s = v.to_string();
    s.push('\n');
    s
}

impl ToDevice {
    pub fn parse(text: &str) -> Result<ToDevice, Error> {
        let mut m = object(text)?;
        if m.contains_key("hello") {
            let version = number(&m, "hello").ok_or_else(|| Error::invalid("bad hello"))?;
            let name = m.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            return Ok(ToDevice::Hello { version, name });
        }
        let method = m
            .get("m")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::invalid("no method"))?
            .to_string();
        let id = match m.get("id") {
            None | Some(Value::Null) => None,
            Some(_) => Some(number(&m, "id").ok_or_else(|| Error::invalid("bad id"))?),
        };
        Ok(ToDevice::Request { id, method, params: params(&mut m) })
    }

    /// With the ending `\n`.
    pub fn to_line(&self) -> String {
        line(match self {
            ToDevice::Hello { version, name } => json!({"hello": version, "name": name}),
            ToDevice::Request { id: Some(id), method, params } => {
                json!({"id": id, "m": method, "p": params})
            }
            ToDevice::Request { id: None, method, params } => json!({"m": method, "p": params}),
        })
    }
}

impl ToPhone {
    pub fn parse(text: &str) -> Result<ToPhone, Error> {
        let mut m = object(text)?;
        let err = |m: &mut Map<String, Value>| {
            m.remove("err").map(|e| {
                serde_json::from_value::<Error>(e).unwrap_or_else(|_| Error::failed("bad error"))
            })
        };
        if m.contains_key("hello") {
            let version = number(&m, "hello").ok_or_else(|| Error::invalid("bad hello"))?;
            if let Some(error) = err(&mut m) {
                return Ok(ToPhone::Rejected { version, error });
            }
            let role =
                m.remove("role").and_then(|r| serde_json::from_value(r).ok()).unwrap_or(Role::None);
            let device = m
                .remove("device")
                .and_then(|d| serde_json::from_value(d).ok())
                .ok_or_else(|| Error::invalid("hello without device"))?;
            return Ok(ToPhone::Welcome { version, role, device });
        }
        if let Some(name) = m.get("ev").and_then(Value::as_str).map(str::to_string) {
            return Ok(ToPhone::Event { name, params: params(&mut m) });
        }
        let id = number(&m, "id").ok_or_else(|| Error::invalid("neither event nor reply"))?;
        let result = match err(&mut m) {
            Some(e) => Err(e),
            None => Ok(m.remove("ok").ok_or_else(|| Error::invalid("reply without ok or err"))?),
        };
        Ok(ToPhone::Reply { id, result })
    }

    /// With the ending `\n`.
    pub fn to_line(&self) -> String {
        line(match self {
            ToPhone::Welcome { version, role, device } => {
                json!({"hello": version, "role": role, "device": device})
            }
            ToPhone::Rejected { version, error } => json!({"hello": version, "err": error}),
            ToPhone::Reply { id, result: Ok(v) } => json!({"id": id, "ok": v}),
            ToPhone::Reply { id, result: Err(e) } => json!({"id": id, "err": e}),
            ToPhone::Event { name, params } => json!({"ev": name, "p": params}),
        })
    }

    pub fn event(name: &str, params: impl Serialize) -> ToPhone {
        ToPhone::Event {
            name: name.into(),
            params: serde_json::to_value(params).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Code;

    fn same(a: &str, b: &str) {
        let v = |s: &str| serde_json::from_str::<Value>(s.trim()).unwrap();
        assert_eq!(v(a), v(b));
    }

    /// Every example line of docs/COMPANION.md 1.8 reads and writes back as it is.
    #[test]
    fn the_examples_of_the_spec() {
        for l in [
            r#"{"hello":1,"name":"Pixel 8"}"#,
            r#"{"id":7,"m":"settings.set","p":{"name":"volume","value":54}}"#,
            r#"{"m":"remote.pointer","p":{"dx":3,"dy":-1}}"#,
        ] {
            same(&ToDevice::parse(l).unwrap().to_line(), l);
        }
        for l in [
            r#"{"hello":1,"role":"none","device":{"name":"Kitchen","form":"tv","claimed":true}}"#,
            concat!(
                r#"{"ev":"role","p":{"role":"guest","id":"..","build":"..","#,
                r#""lang":"de","seed":1234,"font":"Inter"}}"#,
            ),
            r#"{"id":7,"ok":{}}"#,
            r#"{"id":7,"err":{"code":"forbidden","text":".."}}"#,
            r#"{"ev":"settings.changed","p":{"name":"volume","value":54}}"#,
            r#"{"hello":2,"err":{"code":"version","text":"update the app"}}"#,
        ] {
            same(&ToPhone::parse(l).unwrap().to_line(), l);
        }
    }

    #[test]
    fn odd_input() {
        assert!(ToDevice::parse("[1]").is_err());
        assert!(ToDevice::parse("{}").is_err());
        assert!(ToDevice::parse(r#"{"id":-1,"m":"status"}"#).is_err());
        // no params and unknown fields are fine
        let r = ToDevice::parse(r#"{"id":1,"m":"status","new":true}"#).unwrap();
        assert_eq!(
            r,
            ToDevice::Request { id: Some(1), method: "status".into(), params: json!({}) }
        );
        // an error code from a newer device
        let r = ToPhone::parse(r#"{"id":1,"err":{"code":"melted"}}"#).unwrap();
        assert!(matches!(r, ToPhone::Reply { result: Err(Error { code: Code::Failed, .. }), .. }));
    }
}
