//! `skill.json`: what a skill offers (tools) and what it may use (permissions). Signed with the
//! code, so both are ours; the broker lends exactly these permissions (docs/SKILLS.md). Anything
//! unknown is an error: a typo must not quietly mean something else.
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// "read" (only answers) or "act" (changes something)
    pub effect: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Perms {
    /// hosts it may fetch from over HTTPS (exact names)
    pub net: Vec<String>,
    /// read the calendar events
    pub calendar: bool,
    /// start the timer
    pub timer: bool,
    /// a folder of its own (/data in the sandbox)
    pub storage: bool,
    /// where the device is (Settings › Location)
    pub location: bool,
    /// read and change the settings in settings.rs
    pub settings: bool,
    /// ask the user to restart or turn off the device
    pub power: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub id: String,
    /// the tools' prefix for the model: `<short>__<tool>`
    pub short: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    /// the Ruby file to run, relative to `dir`
    pub entry: String,
    pub tools: Vec<Tool>,
    pub perms: Perms,
}

/// Reverse-DNS id (as app and service ids).
pub fn valid_id(id: &str) -> bool {
    let part = |p: &str| {
        p.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    id.len() <= 255 && id.split('.').count() >= 2 && id.split('.').all(part)
}

fn tool_name(n: &str) -> bool {
    n.len() <= 32
        && n.starts_with(|c: char| c.is_ascii_lowercase())
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !n.contains("__")
}

fn host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').count() >= 2
        && h.split('.').all(|p| {
            !p.is_empty()
                && !p.starts_with('-')
                && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

fn s<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    v[k].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("\"{k}\" is missing"))
}

/// The tools' prefix: the id's last part, as a tool name allows it.
fn short_name(id: &str) -> String {
    id.rsplit('.')
        .next()
        .unwrap_or(id)
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '-' { '_' } else { c })
        .take(24)
        .collect()
}

/// One entry of `tools`; its name must differ from those in `seen`.
fn tool(t: &Value, seen: &[Tool]) -> Result<Tool, String> {
    let name = s(t, "name")?;
    if !tool_name(name) || seen.iter().any(|x| x.name == name) {
        return Err(format!("tool name must be unique, lowercase letters, digits and _: {name}"));
    }
    let description = s(t, "description")?;
    if description.len() > 1024 {
        return Err(format!("{name}: the description is longer than 1024 bytes"));
    }
    let input_schema = t
        .get("input_schema")
        .cloned()
        .unwrap_or(serde_json::json!({"type": "object", "properties": {}}));
    if input_schema["type"] != "object" {
        return Err(format!("{name}: input_schema must be of type object"));
    }
    let effect = t["effect"].as_str().unwrap_or("read");
    if !matches!(effect, "read" | "act") {
        return Err(format!("{name}: effect must be read or act"));
    }
    Ok(Tool {
        name: name.into(),
        description: description.into(),
        input_schema,
        effect: effect.into(),
    })
}

/// The manifest of the bundle in `dir` (whose folder name must be its id).
pub fn parse(dir: &Path, text: &str) -> Result<Skill, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("skill.json: {e}"))?;
    if v["format"] != 1 {
        return Err("\"format\" must be 1".into());
    }
    let id = s(&v, "id")?;
    if !valid_id(id) {
        return Err(format!("not a valid id: {id}"));
    }
    if dir.file_name().and_then(|n| n.to_str()) != Some(id) {
        return Err(format!("the folder must be named {id}"));
    }
    let entry = v["entry"].as_str().unwrap_or("main.rb");
    if entry.starts_with('/')
        || entry.split('/').any(|p| p == ".." || p.is_empty())
        || !entry.ends_with(".rb")
        || !dir.join(entry).is_file()
    {
        return Err(format!("\"entry\" must be a Ruby file in the skill: {entry}"));
    }
    let short = short_name(id);
    let mut tools: Vec<Tool> = Vec::new();
    for t in v["tools"].as_array().ok_or("\"tools\" is missing")? {
        tools.push(tool(t, &tools)?);
    }
    if tools.is_empty() {
        return Err("no tools".into());
    }
    Ok(Skill {
        id: id.into(),
        short,
        name: s(&v, "name")?.into(),
        version: v["version"].as_str().unwrap_or("0").into(),
        dir: dir.to_path_buf(),
        entry: entry.into(),
        tools,
        perms: perms(&v["permissions"])?,
    })
}

fn perms(p: &Value) -> Result<Perms, String> {
    let mut out = Perms::default();
    let Some(map) = p.as_object() else {
        return if p.is_null() { Ok(out) } else { Err("\"permissions\" must be an object".into()) };
    };
    for (k, v) in map {
        match k.as_str() {
            "net" => {
                for h in v.as_array().ok_or("\"net\" must be a list of host names")? {
                    let h = h
                        .as_str()
                        .filter(|h| host(h))
                        .ok_or_else(|| format!("not a host name: {h}"))?;
                    out.net.push(h.into());
                }
            }
            "calendar" if v == "read" => out.calendar = true,
            "clock" if v.as_array().is_some_and(|a| a.iter().all(|x| x == "timer")) => {
                out.timer = !v.as_array().unwrap().is_empty()
            }
            "storage" if v.is_boolean() => out.storage = v == true,
            "location" if v.is_boolean() => out.location = v == true,
            "settings" if v.is_boolean() => out.settings = v == true,
            "power" if v.is_boolean() => out.power = v == true,
            _ => return Err(format!("unknown permission: {k} = {v}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bundle(id: &str, m: &Value) -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join(id);
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("main.rb"), "").unwrap();
        std::fs::write(d.join("skill.json"), m.to_string()).unwrap();
        (t, d)
    }

    fn weather() -> Value {
        json!({"format": 1, "id": "org.taunus.weather", "name": "Weather", "version": "1",
            "tools": [{"name": "forecast", "description": "The weather.",
                "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}}}],
            "permissions": {"net": ["api.open-meteo.com"]}})
    }

    #[test]
    fn reads_a_skill() {
        let (_t, d) = bundle("org.taunus.weather", &weather());
        let s = parse(&d, &std::fs::read_to_string(d.join("skill.json")).unwrap()).unwrap();
        assert_eq!(
            (s.short.as_str(), s.entry.as_str(), s.tools[0].effect.as_str()),
            ("weather", "main.rb", "read")
        );
        assert_eq!(s.perms, Perms { net: vec!["api.open-meteo.com".into()], ..Default::default() });
    }

    #[test]
    fn refuses_what_is_unclear() {
        let bad = |f: &dyn Fn(&mut Value)| {
            let mut m = weather();
            f(&mut m);
            let (_t, d) = bundle("org.taunus.weather", &m);
            parse(&d, &m.to_string()).unwrap_err()
        };
        bad(&|m| m["permissions"]["camera"] = json!(true));
        bad(&|m| m["permissions"]["net"] = json!(["*.example.com"]));
        bad(&|m| m["permissions"]["net"] = json!(["https://api.open-meteo.com"]));
        bad(&|m| m["permissions"]["calendar"] = json!("write"));
        bad(&|m| m["permissions"]["location"] = json!("precise"));
        bad(&|m| m["tools"][0]["name"] = json!("Forecast"));
        bad(&|m| m["tools"][0]["name"] = json!("a__b"));
        bad(&|m| m["tools"][0]["effect"] = json!("delete"));
        bad(&|m| m["entry"] = json!("../x.rb"));
        bad(&|m| m["format"] = json!(2));
        bad(&|m| m["id"] = json!("org.taunus.other"));
        bad(&|m| m["tools"] = json!([]));
    }
}
