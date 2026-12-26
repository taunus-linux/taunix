//! Home Assistant through its REST API, with a long-lived token.
use serde_json::{json, Value};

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
