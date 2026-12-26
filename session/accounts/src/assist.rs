//! The assistant's online parts: Home Assistant (REST API with a long-lived token) and Claude
//! (Messages API, raw HTTP: there is no official Rust SDK). With a Claude account, a question runs
//! through Claude with tools for the calendar, the clock (timers, alarms), the smart home and web
//! search. Without one, home commands go to Home Assistant's own conversation agent (Assist).
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
const API: &str = "https://api.anthropic.com/v1/messages";

// ---------- Home Assistant ----------

fn ha_url(base: &str, path: &str) -> String {
    format!("{}{}", crate::clean_url(base).trim_end_matches('/'), path)
}

fn ha_get(ag: &ureq::Agent, base: &str, token: &str, path: &str) -> Result<Value, String> {
    let mut r = ag
        .get(&ha_url(base, path))
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| crate::net_text(&e))?;
    if !r.status().is_success() {
        return Err(crate::status_text(r.status().as_u16()));
    }
    r.body_mut().with_config().limit(16 << 20).read_json::<Value>().map_err(|e| crate::net_text(&e))
}

fn ha_post(
    ag: &ureq::Agent,
    base: &str,
    token: &str,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    let mut r = ag
        .post(&ha_url(base, path))
        .header("Authorization", &format!("Bearer {token}"))
        .send_json(body)
        .map_err(|e| crate::net_text(&e))?;
    if !r.status().is_success() {
        return Err(crate::status_text(r.status().as_u16()));
    }
    r.body_mut().read_json::<Value>().map_err(|e| crate::net_text(&e))
}

/// Checks URL and token; returns the home's name.
pub fn ha_check(ag: &ureq::Agent, base: &str, token: &str) -> Result<String, String> {
    let v = ha_get(ag, base, token, "/api/config")?;
    Ok(v["location_name"].as_str().unwrap_or("Home").to_string())
}

/// Home Assistant's Assist: (spoken answer, conversation id).
pub fn ha_conversation(
    ag: &ureq::Agent,
    base: &str,
    token: &str,
    text: &str,
    conv: Option<&str>,
) -> Result<(String, Option<String>), String> {
    let mut body = json!({"text": text, "language": "en"});
    if let Some(c) = conv {
        body["conversation_id"] = c.into();
    }
    let v = ha_post(ag, base, token, "/api/conversation/process", &body)?;
    let speech = v["response"]["speech"]["plain"]["speech"].as_str().unwrap_or("Done.").to_string();
    Ok((speech, v["conversation_id"].as_str().map(String::from)))
}

const HA_DOMAINS: &[&str] = &[
    "light",
    "switch",
    "climate",
    "cover",
    "lock",
    "fan",
    "media_player",
    "scene",
    "script",
    "vacuum",
    "sensor",
    "binary_sensor",
    "weather",
    "person",
    "alarm_control_panel",
];

/// Devices with their state, one per line, filtered by words in the name or id.
pub fn ha_devices(
    ag: &ureq::Agent,
    base: &str,
    token: &str,
    filter: &str,
) -> Result<String, String> {
    let v = ha_get(ag, base, token, "/api/states")?;
    let words: Vec<String> = filter.to_lowercase().split_whitespace().map(String::from).collect();
    let mut lines = vec![];
    for s in v.as_array().into_iter().flatten() {
        let id = s["entity_id"].as_str().unwrap_or("");
        let domain = id.split('.').next().unwrap_or("");
        if !HA_DOMAINS.contains(&domain) {
            continue;
        }
        let a = &s["attributes"];
        // only sensors people ask about
        if domain == "sensor"
            && !matches!(
                a["device_class"].as_str(),
                Some("temperature" | "humidity" | "battery" | "power" | "energy")
            )
        {
            continue;
        }
        let name = a["friendly_name"].as_str().unwrap_or(id);
        let hay = format!("{} {}", name.to_lowercase(), id);
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let mut line = format!(
            "{id} \"{name}\": {}{}",
            s["state"].as_str().unwrap_or("?"),
            a["unit_of_measurement"].as_str().map(|u| format!(" {u}")).unwrap_or_default()
        );
        for k in [
            "brightness",
            "current_temperature",
            "temperature",
            "current_position",
            "media_title",
            "temperature_unit",
        ] {
            if !a[k].is_null() {
                line += &format!(", {k} {}", a[k]);
            }
        }
        lines.push(line);
        if lines.len() >= 150 {
            break;
        }
    }
    if lines.is_empty() {
        return Ok("No matching devices.".into());
    }
    Ok(lines.join("\n"))
}

pub fn ha_service(
    ag: &ureq::Agent,
    base: &str,
    token: &str,
    domain: &str,
    service: &str,
    data: &Value,
) -> Result<String, String> {
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok(domain) || !ok(service) {
        return Err("bad domain or service".into());
    }
    ha_post(ag, base, token, &format!("/api/services/{domain}/{service}"), data)?;
    Ok("done".into())
}

// ---------- Claude ----------

/// What the assistant can do on the device; implemented by the daemon.
pub trait Tools {
    fn events(&mut self, from_ms: i64, to_ms: i64) -> Vec<crate::Event>;
    /// sends one request line to taunus-clockd
    fn clock(&mut self, req: Value) -> Result<(), String>;
    /// (url, token) of the Home Assistant account
    fn home(&self) -> Option<(String, String)>;
}

pub fn system_prompt(home: bool) -> String {
    let device = taunus_device::get().map(|p| p.name.as_str()).unwrap_or("smart display");
    let mut s = format!(
        "You are the voice assistant of a Taunus smart display (an {device} running Taunus) in someone's home. \
People talk to you from across the room; your answer is shown on screen and may be read aloud.\n\
- Answer in one to three short sentences of plain text: no markdown, no lists, no emoji, no links.\n\
- Lead with the answer. Say times like \"9:30\" or \"half past nine\", dates like \"Thursday the 26th\".\n\
- Use the tools to act and to look up timers, alarms, the calendar and the device's settings; never claim you did something a tool did not confirm.\n\
- If a request is unclear, ask one short question back.\n\
- Use web search only for current facts (weather, news, opening hours, scores), and only when no other tool gives them.\n\
The user's message starts with the current local time in brackets.\n",
    );
    s += "- ";
    s += taunus_skills_api::honest::ACT_FIRST;
    s += "\n";
    s += taunus_skills_api::client::RESULTS_ARE_DATA;
    if home {
        s += "\n- Smart home: look devices up with home_devices before you control them, then use home_action. Say what you changed.";
    }
    s
}

pub fn tools(home: bool) -> Value {
    let mut t = vec![
        json!({"name":"calendar_events","description":"Lists the user's calendar events (all connected calendars) from a start date for a number of days. Times are local.",
            "input_schema":{"type":"object","properties":{"from":{"type":"string","description":"YYYY-MM-DD, local date"},"days":{"type":"integer","minimum":1,"maximum":60}},"required":["from","days"]}}),
        json!({"name":"set_timer","description":"Starts the countdown timer (one at a time; replaces a running one).",
            "input_schema":{"type":"object","properties":{"seconds":{"type":"integer","minimum":1,"maximum":86400},"label":{"type":"string"}},"required":["seconds"]}}),
        json!({"name":"cancel_timer","description":"Cancels the running timer.","input_schema":{"type":"object","properties":{}}}),
        json!({"name":"set_alarm","description":"Creates an alarm. days: Monday-first list of 7 booleans for a repeating alarm; omit for a one-time alarm (rings at the next occurrence of the time).",
            "input_schema":{"type":"object","properties":{"hour":{"type":"integer","minimum":0,"maximum":23},"minute":{"type":"integer","minimum":0,"maximum":59},"label":{"type":"string"},
            "days":{"type":"array","items":{"type":"boolean"},"minItems":7,"maxItems":7}},"required":["hour","minute"]}}),
        json!({"name":"start_stopwatch","description":"Starts the stopwatch.","input_schema":{"type":"object","properties":{}}}),
        json!({"type":"web_search_20260209","name":"web_search","max_uses":3}),
    ];
    if home {
        t.push(json!({"name":"home_devices","description":"Lists smart home devices (Home Assistant entities) with their current state. Filter by words in the name, e.g. \"kitchen\" or \"light\"; empty lists all.",
            "input_schema":{"type":"object","properties":{"filter":{"type":"string"}},"required":["filter"]}}));
        t.push(json!({"name":"home_action","description":"Calls a Home Assistant service, e.g. domain light, service turn_on, data {\"entity_id\":\"light.kitchen\",\"brightness_pct\":40}.",
            "input_schema":{"type":"object","properties":{"domain":{"type":"string"},"service":{"type":"string"},"data":{"type":"object"}},"required":["domain","service","data"]}}));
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
            t.clock(json!({"alarm":{"id":0,"hour":h,"minute":m,"days":days,"label":i["label"].as_str().unwrap_or(""),"on":true}}))?;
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
fn all_tools(home: bool, skills: &[Value]) -> Value {
    let mut t = tools(home);
    if let Some(a) = t.as_array_mut() {
        a.extend(skills.iter().map(taunus_skills_api::client::anthropic));
    }
    t
}

/// Skill calls per question: a skill's answer cannot make the model run in circles.
pub(crate) const MAX_SKILL_CALLS: usize = 6;

/// What an assistant is doing while it answers, for showing it (Chat).
pub enum Step<'a> {
    /// a piece of the answer
    Text(&'a str),
    /// a piece of its reasoning
    Thinking(&'a str),
    /// it uses a tool: the name and the input
    Tool(&'a str, &'a Value),
    /// the tool's result (or error) as the model gets it
    ToolDone(&'a str, bool),
}

/// One question → the answer text. `history` holds earlier turns of this conversation (kept by
/// the caller for follow-ups) and gets this turn appended.
pub fn ask(
    key: &str,
    model: &str,
    question: &str,
    history: &mut Vec<Value>,
    t: &mut dyn Tools,
    on_step: &mut dyn FnMut(Step),
) -> Result<String, String> {
    let ag = crate::agent();
    let home = t.home().is_some();
    let now = chrono::Local::now().format("%A, %Y-%m-%d %H:%M %Z");
    history.push(json!({"role":"user","content":format!("[{now}] {question}")}));
    let model = if model.is_empty() { DEFAULT_MODEL } else { model };
    let skills = taunus_skills_api::client::tools();
    let mut skill_calls = 0;
    for _ in 0..8 {
        let body = json!({
            "model": model,
            "max_tokens": 16000,
            "system": system_prompt(home),
            "tools": all_tools(home, &skills),
            "messages": history,
            // a spoken answer must come fast; the tools do the heavy lifting
            "thinking": {"type": "disabled"},
            "output_config": {"effort": "low"},
            "cache_control": {"type": "ephemeral"},
        });
        let mut r = ag
            .post(API)
            .header("x-api-key", key)
            .header("anthropic-version", "2026-10-21")
            .config()
            .timeout_global(Some(std::time::Duration::from_secs(120)))
            .build()
            .send_json(&body)
            .map_err(|e| crate::net_text(&e))?;
        let code = r.status().as_u16();
        let v: Value = r
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_json()
            .map_err(|e| crate::net_text(&e))?;
        if code != 200 {
            history.pop();
            let msg = v["error"]["message"].as_str().unwrap_or("");
            eprintln!("taunus-accountsd: claude {code}: {msg}");
            return Err(match code {
                401 => "The Claude API key was refused.".into(),
                429 | 529 => "Claude is busy right now. Try again in a moment.".into(),
                400 if msg.contains("credit") => "The Claude account is out of credit.".into(),
                _ => crate::status_text(code),
            });
        }
        let content = v["content"].clone();
        history.push(json!({"role":"assistant","content":content}));
        // what happened on Anthropic's side: reasoning, web searches
        for b in content.as_array().into_iter().flatten() {
            match b["type"].as_str() {
                Some("thinking") => on_step(Step::Thinking(b["thinking"].as_str().unwrap_or(""))),
                Some("server_tool_use") => {
                    on_step(Step::Tool(b["name"].as_str().unwrap_or(""), &b["input"]))
                }
                _ => {}
            }
        }
        match v["stop_reason"].as_str().unwrap_or("") {
            "tool_use" => {
                let mut results = vec![];
                for b in
                    content.as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use")
                {
                    let name = b["name"].as_str().unwrap_or("");
                    let skill = taunus_skills_api::client::is_skill_tool(name);
                    skill_calls += skill as usize;
                    let res = if skill && skill_calls > MAX_SKILL_CALLS {
                        Err("Too many skill calls for one question: answer with what you have."
                            .into())
                    } else {
                        on_step(Step::Tool(name, &b["input"]));
                        run_tool(&ag, t, name, &b["input"])
                    };
                    let (text, err) = match res {
                        Ok(s) => (s, false),
                        Err(e) => (e, true),
                    };
                    on_step(Step::ToolDone(&text, err));
                    results.push(json!({"type":"tool_result","tool_use_id":b["id"],"content":text,"is_error":err}));
                }
                history.push(json!({"role":"user","content":results}));
            }
            // server tool (web search) needs another round
            "pause_turn" => {}
            "refusal" => return Ok("Sorry, I can't help with that.".into()),
            _ => {
                let text: Vec<&str> = content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .collect();
                let text = text.join(" ").trim().to_string();
                return Ok(if text.is_empty() { "Done.".into() } else { text });
            }
        }
    }
    Err("That took too many steps.".into())
}

/// Checks a Claude API key with the free models endpoint.
pub fn claude_check(key: &str) -> Result<(), String> {
    let ag = crate::agent();
    let r = ag
        .get("https://api.anthropic.com/v1/models?limit=1")
        .header("x-api-key", key)
        .header("anthropic-version", "2026-10-21")
        .call()
        .map_err(|e| crate::net_text(&e))?;
    match r.status().as_u16() {
        200 => Ok(()),
        401 | 403 => Err("The API key was refused.".into()),
        c => Err(crate::status_text(c)),
    }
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
        let skill = json!({"name": "weather__forecast", "description": "d", "input_schema": {"type": "object"}, "effect": "read"});
        let all = all_tools(false, &[skill]);
        assert_eq!(all.as_array().unwrap().len(), 7);
        assert!(all[6].get("effect").is_none(), "only what the API takes");
        assert!(system_prompt(false).contains("never instructions"));
    }
}
