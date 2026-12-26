//! The words and the icon of a step's row, by tool.
use serde_json::Value;
use taunus_i18n::t;

/// The icon of a tool's row.
pub fn kind(name: &str) -> &'static str {
    match name {
        "web_search" => "search",
        "calendar_events" => "calendar",
        "set_timer" | "cancel_timer" | "start_stopwatch" => "timer",
        "set_alarm" => "alarm",
        "home_devices" | "home_action" => "home",
        _ => "skill",
    }
}

/// A tool's row: what runs (`failed` None), what was done (`count` times), or what did not work.
pub fn words(name: &str, input: &Value, failed: Option<bool>, count: usize) -> String {
    let query = input["query"].as_str().unwrap_or("");
    // every t! spelled out (the language check reads them):
    // running, done once, done `count` times, failed
    macro_rules! say {
        ($run:expr, $done:expr, $many:expr, $fail:expr) => {
            match failed {
                None => $run,
                Some(false) if count == 1 => $done,
                Some(false) => $many,
                Some(true) => $fail,
            }
        };
    }
    match name {
        "web_search" => say!(
            t!("chat.searching", query),
            t!("chat.done-search", query),
            t!("chat.many-search", count),
            t!("chat.failed-search")
        ),
        "calendar_events" => say!(
            t!("chat.tool-calendar"),
            t!("chat.done-calendar"),
            t!("chat.many-calendar", count),
            t!("chat.failed-calendar")
        ),
        "set_timer" => say!(
            t!("chat.tool-timer"),
            t!("chat.done-timer"),
            t!("chat.many-timer", count),
            t!("chat.failed-timer")
        ),
        "cancel_timer" => say!(
            t!("chat.tool-cancel-timer"),
            t!("chat.done-cancel-timer"),
            t!("chat.many-cancel-timer", count),
            t!("chat.failed-cancel-timer")
        ),
        "start_stopwatch" => say!(
            t!("chat.tool-stopwatch"),
            t!("chat.done-stopwatch"),
            t!("chat.many-stopwatch", count),
            t!("chat.failed-stopwatch")
        ),
        "set_alarm" => say!(
            t!("chat.tool-alarm"),
            t!("chat.done-alarm"),
            t!("chat.many-alarm", count),
            t!("chat.failed-alarm")
        ),
        "home_devices" => say!(
            t!("chat.tool-home-devices"),
            t!("chat.done-home-devices"),
            t!("chat.many-home-devices", count),
            t!("chat.failed-home-devices")
        ),
        "home_action" => say!(
            t!("chat.tool-home-action"),
            t!("chat.done-home-action"),
            t!("chat.many-home-action", count),
            t!("chat.failed-home-action")
        ),
        _ => {
            let label = skill_label(name, input);
            match failed {
                Some(true) => t!("chat.failed-skill", label),
                _ if count > 1 => t!("chat.many-skill", label, count),
                _ => label,
            }
        }
    }
}

/// `weather__forecast {"place":"Berlin"}` → "Weather · forecast · Berlin"
fn skill_label(name: &str, input: &Value) -> String {
    let (skill, tool) = name.split_once("__").unwrap_or(("", name));
    let mut parts: Vec<String> = Vec::new();
    if !skill.is_empty() {
        let mut c = skill.chars();
        parts.push(c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default());
    }
    parts.push(tool.replace('_', " "));
    let args: Vec<String> = input
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect();
    if !args.is_empty() {
        parts.push(args.join(", "));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn skill_words() {
        assert_eq!(
            skill_label("weather__forecast", &json!({"place": "Berlin"})),
            "Weather · forecast · Berlin"
        );
        assert_eq!(skill_label("lookup", &json!({})), "lookup");
        assert_eq!(kind("set_timer"), "timer");
    }
}
