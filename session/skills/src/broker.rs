//! What a skill may ask skillsd for (`taunus/*` requests), each checked against its manifest on
//! every request: a permission it did not declare does not exist for it (docs/SKILLS.md,
//! "Capabilities").
use crate::manifest::Skill;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const DAY_MS: i64 = 24 * 3600 * 1000;

pub fn handle(skill: &Skill, method: &str, p: &Value) -> Result<Value, String> {
    let p_ = &skill.perms;
    match method {
        "taunus/fetch" if !p_.net.is_empty() => crate::fetch::fetch(p, &p_.net),
        "taunus/calendar.events" if p_.calendar => {
            let from = p["from_ms"].as_i64().ok_or("\"from_ms\" is missing")?;
            let to = p["to_ms"].as_i64().ok_or("\"to_ms\" is missing")?;
            if to < from || to - from > 62 * DAY_MS {
                return Err("the range must be at most 62 days".into());
            }
            let v = ask("taunus-accountsd.sock", json!({"events": {"from": from, "to": to}}))?;
            events(v)
        }
        "taunus/timer.start" if p_.timer => {
            let ms = p["ms"]
                .as_i64()
                .filter(|ms| (1000..=DAY_MS).contains(ms))
                .ok_or("\"ms\" must be 1 s to 24 h")?;
            ask("taunus-clockd.sock", json!({"timer": "start", "ms": ms}))?;
            Ok(json!({"started": true}))
        }
        "taunus/location.get" if p_.location => location(&taunus_core::settings::Settings::load()),
        // only the question: the shell shows it and acts on the user's tap, which a skill cannot
        // give
        "taunus/power.ask" if p_.power => {
            let what = match p["action"].as_str() {
                Some("restart") => "restart",
                Some("power_off") => "off",
                _ => return Err("\"action\" must be restart or power_off".into()),
            };
            if !taunus_core::control::send(&format!("power {what}")) {
                return Err("the screen is not available to ask the user".into());
            }
            Ok(json!({"asked": true}))
        }
        "taunus/settings.get" if p_.settings => Ok(crate::settings::get()),
        "taunus/settings.set" if p_.settings => crate::settings::set(p),
        m if m.starts_with("taunus/") => {
            Err(format!("{m}: not permitted for this skill (or unknown)"))
        }
        m => Err(format!("{m}: unknown")),
    }
}

/// The skill's answer from accountsd's reply (none within the wait is `null`).
fn events(v: Value) -> Result<Value, String> {
    if !v["events"].is_array() {
        return Err("taunus-accountsd.sock: no events in the answer".into());
    }
    Ok(json!({"events": v["events"]}))
}

/// {lat, lon, name}, or an error the skill passes on (the model tells the user where to set it).
fn location(s: &taunus_core::settings::Settings) -> Result<Value, String> {
    s.location()
        .map(|l| l.to_json())
        .ok_or_else(|| "No location is set. Choose one in Settings › Location.".into())
}

/// One request to a session daemon's socket. With `rid`, its reply; daemons that only take a
/// command answer nothing, which is fine after a short wait.
fn ask(sock: &str, mut req: Value) -> Result<Value, String> {
    let path = taunus_core::paths::runtime_dir().join(sock);
    let mut s = UnixStream::connect(&path).map_err(|_| format!("{sock}: not running"))?;
    req["rid"] = json!(9);
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["reply"] == 9 {
            return v["error"].as_str().map_or(Ok(v.clone()), |e| Err(e.to_string()));
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Perms, Tool};

    fn skill(perms: Perms) -> Skill {
        Skill {
            id: "org.taunus.t".into(),
            short: "t".into(),
            name: "T".into(),
            version: "1".into(),
            dir: "/nowhere".into(),
            entry: "main.rb".into(),
            tools: vec![Tool {
                name: "x".into(),
                description: "x".into(),
                input_schema: json!({"type": "object"}),
                effect: "read".into(),
            }],
            perms,
        }
    }

    #[test]
    fn only_declared_permissions() {
        let none = skill(Perms::default());
        for m in [
            "taunus/fetch",
            "taunus/calendar.events",
            "taunus/timer.start",
            "taunus/location.get",
            "taunus/settings.get",
            "taunus/settings.set",
            "taunus/power.ask",
            "taunus/anything",
            "other",
        ] {
            assert!(
                handle(
                    &none,
                    m,
                    &json!({"url": "https://a.b/", "from_ms": 0, "to_ms": 1, "ms": 5000})
                )
                .is_err(),
                "{m}"
            );
        }
        let cal = skill(Perms { calendar: true, ..Default::default() });
        assert!(handle(
            &cal,
            "taunus/calendar.events",
            &json!({"from_ms": 0, "to_ms": 100 * DAY_MS})
        )
        .unwrap_err()
        .contains("62 days"));
        assert!(handle(&cal, "taunus/timer.start", &json!({"ms": 5000}))
            .unwrap_err()
            .contains("not permitted"));
        let net = skill(Perms { net: vec!["a.example".into()], ..Default::default() });
        assert!(handle(&net, "taunus/fetch", &json!({"url": "https://b.example/"}))
            .unwrap_err()
            .contains("not one of"));
    }

    #[test]
    fn no_answer_from_accountsd_is_an_error() {
        assert!(events(Value::Null).is_err());
        assert!(events(json!({"reply": 9})).is_err());
        assert_eq!(events(json!({"events": [], "reply": 9})), Ok(json!({"events": []})));
    }

    #[test]
    fn location_from_the_settings() {
        use taunus_core::settings::Settings;
        let d = tempfile::tempdir().unwrap();
        assert!(location(&Settings::load_from(d.path()))
            .unwrap_err()
            .contains("Settings › Location"));
        Settings::save_in(
            d.path(),
            [("location".into(), json!({"lat": 50.11, "lon": 8.68, "name": "Frankfurt"}))],
        )
        .unwrap();
        assert_eq!(
            location(&Settings::load_from(d.path())).unwrap(),
            json!({"lat": 50.11, "lon": 8.68, "name": "Frankfurt"})
        );
        let loc = skill(Perms { location: true, ..Default::default() });
        assert!(handle(&loc, "taunus/fetch", &json!({"url": "https://a.b/"}))
            .unwrap_err()
            .contains("not permitted"));
    }
}
