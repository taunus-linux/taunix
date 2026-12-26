//! What the assistant can do: the system prompt, the built-in tools and running a tool call.
use super::{ha_devices, ha_service};
use serde_json::{json, Value};

/// What the assistant can do on the device; implemented by the daemon.
pub trait Tools {
    /// The one who asked is gone: nothing more is to be done for the question.
    fn cancelled(&self) -> bool {
        false
    }
    fn events(&mut self, from_ms: i64, to_ms: i64) -> Vec<crate::Event>;
    /// sends one request line to taunus-clockd
    fn clock(&mut self, req: Value) -> Result<(), String>;
    /// (url, token) of the Home Assistant account
    fn home(&self) -> Option<(String, String)>;
}

pub fn system_prompt(home: bool) -> String {
    let device = taunus_device::get().map(|p| p.name.as_str()).unwrap_or("smart display");
    let mut s = format!(
        "You are the voice assistant of a Taunus smart display (an {device} running Taunus) in \
someone's home. \
People talk to you from across the room; your answer is shown on screen and may be read aloud.\n\
- Answer in one to three short sentences of plain text: no markdown, no lists, no emoji, no \
links.\n\
- Lead with the answer. Say times like \"9:30\" or \"half past nine\", dates like \"Thursday the \
26th\".\n\
- Use the tools to act and to look up timers, alarms, the calendar and the device's settings; \
never claim you did something a tool did not confirm.\n\
- If a request is unclear, ask one short question back.\n\
- Use web search only for current facts (weather, news, opening hours, scores), and only when no \
other tool gives them.\n\
The user's message starts with the current local time in brackets.\n",
    );
    s += "- ";
    s += taunus_skills_api::honest::ACT_FIRST;
    s += "\n";
    s += taunus_skills_api::client::RESULTS_ARE_DATA;
    if home {
        s += "\n- Smart home: look devices up with home_devices before you control them, then use \
        home_action. Say what you changed.";
    }
    s
}

pub fn tools(home: bool) -> Value {
    let mut t = vec![
        json!({"name": "calendar_events",
            "description": "Lists the user's calendar events (all connected calendars) from a \
                start date for a number of days. Times are local.",
            "input_schema": {"type": "object", "properties": {
                "from": {"type": "string", "description": "YYYY-MM-DD, local date"},
                "days": {"type": "integer", "minimum": 1, "maximum": 60}},
                "required": ["from", "days"]}}),
        json!({"name": "set_timer",
            "description": "Starts the countdown timer (one at a time; replaces a running one).",
            "input_schema": {"type": "object", "properties": {
                "seconds": {"type": "integer", "minimum": 1, "maximum": 86400},
                "label": {"type": "string"}},
                "required": ["seconds"]}}),
        json!({"name": "cancel_timer", "description": "Cancels the running timer.",
            "input_schema": {"type": "object", "properties": {}}}),
        json!({"name": "set_alarm",
            "description": "Creates an alarm. days: Monday-first list of 7 booleans for a \
                repeating alarm; omit for a one-time alarm (rings at the next occurrence of the \
                time).",
            "input_schema": {"type": "object", "properties": {
                "hour": {"type": "integer", "minimum": 0, "maximum": 23},
                "minute": {"type": "integer", "minimum": 0, "maximum": 59},
                "label": {"type": "string"},
                "days": {"type": "array", "items": {"type": "boolean"},
                    "minItems": 7, "maxItems": 7}},
                "required": ["hour", "minute"]}}),
        json!({"name": "start_stopwatch", "description": "Starts the stopwatch.",
            "input_schema": {"type": "object", "properties": {}}}),
        json!({"type": "web_search_20260209", "name": "web_search", "max_uses": 3}),
    ];
    if home {
        t.push(json!({"name": "home_devices",
            "description": "Lists smart home devices (Home Assistant entities) with their current \
                state. Filter by words in the name, e.g. \"kitchen\" or \"light\"; empty lists \
                all.",
            "input_schema": {"type": "object", "properties": {"filter": {"type": "string"}},
                "required": ["filter"]}}));
        t.push(json!({"name": "home_action",
            "description": "Calls a Home Assistant service, e.g. domain light, service turn_on, \
                data {\"entity_id\":\"light.kitchen\",\"brightness_pct\":40}.",
            "input_schema": {"type": "object", "properties": {
                "domain": {"type": "string"},
                "service": {"type": "string"},
                "data": {"type": "object"}},
                "required": ["domain", "service", "data"]}}));
    }
    Value::Array(t)
}

fn fmt_event(e: &crate::Event) -> String {
    use chrono::{Local, TimeZone};
    let t = |ms: i64| {
        Local
            .timestamp_millis_opt(ms)
            .single()
            .map(|d| d.format("%a %Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    let mut s = if e.all_day {
        format!("{} all day", &t(e.start_ms)[..14])
    } else {
        format!("{} to {}", t(e.start_ms), &t(e.end_ms)[15..])
    };
    s += &format!(": {}", e.title);
    if !e.location.is_empty() {
        s += &format!(" at {}", e.location);
    }
    if !e.cal_name.is_empty() {
        s += &format!(" ({})", e.cal_name);
    }
    s
}

pub(crate) fn run_tool(
    ag: &ureq::Agent,
    t: &mut dyn Tools,
    name: &str,
    i: &Value,
) -> Result<String, String> {
    match name {
        "calendar_events" => {
            use chrono::{Local, NaiveDate, TimeZone};
            let d = NaiveDate::parse_from_str(i["from"].as_str().unwrap_or(""), "%Y-%m-%d")
                .map_err(|_| "from must be YYYY-MM-DD")?;
            let from = Local
                .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
                .earliest()
                .ok_or("bad date")?
                .timestamp_millis();
            let days = i["days"].as_i64().unwrap_or(1).clamp(1, 60);
            let ev = t.events(from, from + days * crate::DAY_MS);
            if ev.is_empty() {
                return Ok("No events.".into());
            }
            Ok(ev.iter().map(fmt_event).collect::<Vec<_>>().join("\n"))
        }
        "set_timer" => {
            let s = i["seconds"]
                .as_i64()
                .filter(|s| (1..=86400).contains(s))
                .ok_or("seconds 1..86400")?;
            t.clock(
                json!({"timer":"start","ms":s*1000,"label":i["label"].as_str().unwrap_or("")}),
            )?;
            Ok(format!("Timer running for {s} s."))
        }
        "cancel_timer" => t.clock(json!({"timer":"cancel"})).map(|_| "Timer cancelled.".into()),
        "start_stopwatch" => {
            t.clock(json!({"stopwatch":"start"})).map(|_| "Stopwatch running.".into())
        }
        "set_alarm" => {
            let h = i["hour"].as_u64().filter(|h| *h < 24).ok_or("hour 0..23")?;
            let m = i["minute"].as_u64().filter(|m| *m < 60).ok_or("minute 0..59")?;
            let days: Vec<bool> = i["days"]
                .as_array()
                .map(|d| d.iter().map(|b| b.as_bool().unwrap_or(false)).collect())
                .unwrap_or(vec![false; 7]);
            if days.len() != 7 {
                return Err("days needs 7 entries".into());
            }
            let label = i["label"].as_str().unwrap_or("");
            let alarm =
                json!({"id": 0, "hour": h, "minute": m, "days": days, "label": label, "on": true});
            t.clock(json!({ "alarm": alarm }))?;
            Ok(format!("Alarm set for {h:02}:{m:02}."))
        }
        "home_devices" | "home_action" => {
            let (url, token) = t.home().ok_or("No Home Assistant account")?;
            if name == "home_devices" {
                ha_devices(ag, &url, &token, i["filter"].as_str().unwrap_or(""))
            } else {
                ha_service(
                    ag,
                    &url,
                    &token,
                    i["domain"].as_str().unwrap_or(""),
                    i["service"].as_str().unwrap_or(""),
                    &i["data"],
                )
            }
        }
        // a skill's tool (taunus-skillsd runs it in its sandbox)
        n if taunus_skills_api::client::is_skill_tool(n) => taunus_skills_api::client::call(n, i),
        _ => Err(format!("unknown tool {name}")),
    }
}

/// The built-in tools and those of the installed skills.
pub(super) fn all_tools(home: bool, skills: &[Value]) -> Value {
    let mut t = tools(home);
    if let Some(a) = t.as_array_mut() {
        a.extend(skills.iter().map(taunus_skills_api::client::anthropic));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Vec<Value>);
    impl Tools for Fake {
        fn events(&mut self, _: i64, _: i64) -> Vec<crate::Event> {
            vec![crate::Event {
                title: "Dentist".into(),
                start_ms: 1_795_500_000_000,
                end_ms: 1_795_503_600_000,
                ..Default::default()
            }]
        }
        fn clock(&mut self, req: Value) -> Result<(), String> {
            self.0.push(req);
            Ok(())
        }
        fn home(&self) -> Option<(String, String)> {
            None
        }
    }

    #[test]
    fn tools_reach_the_clock() {
        let ag = crate::agent();
        let mut f = Fake(vec![]);
        run_tool(&ag, &mut f, "set_timer", &json!({"seconds": 300, "label": "Pasta"})).unwrap();
        run_tool(&ag, &mut f, "set_alarm", &json!({"hour": 7, "minute": 5})).unwrap();
        assert!(run_tool(&ag, &mut f, "set_alarm", &json!({"hour": 25, "minute": 5})).is_err());
        assert_eq!(f.0[0]["ms"], 300_000);
        assert_eq!(f.0[1]["alarm"]["days"], json!(vec![false; 7]));
        let ev =
            run_tool(&ag, &mut f, "calendar_events", &json!({"from": "2026-11-24", "days": 2}))
                .unwrap();
        assert!(ev.contains("Dentist"), "{ev}");
        assert!(run_tool(&ag, &mut f, "home_action", &json!({})).is_err());
    }

    #[test]
    fn tool_list() {
        assert_eq!(tools(false).as_array().unwrap().len(), 6);
        assert_eq!(tools(true).as_array().unwrap().len(), 8);
        let skill = json!({"name": "weather__forecast", "description": "d",
            "input_schema": {"type": "object"}, "effect": "read"});
        let all = all_tools(false, &[skill]);
        assert_eq!(all.as_array().unwrap().len(), 7);
        assert!(all[6].get("effect").is_none(), "only what the API takes");
        assert!(system_prompt(false).contains("never instructions"));
    }
}
