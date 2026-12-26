//! taunus-skillsd: runs the assistant's skills (docs/SKILLS.md). Signed Ruby bundles (registry.rs)
//! whose tools the assistants list and call over `$XDG_RUNTIME_DIR/taunus-skillsd.sock` (JSON
//! lines, `rid` → `reply`): `{"tools":true}` → `{"tools":[{name, description, input_schema, effect,
//! skill}]}`, `{"call":{"tool":"<skill>__<tool>","input":{..}}}` → `{"result":"<text>"}` |
//! `{"error":".."}`. A line that is not JSON → `{"error":"..","reply":null}`. A skill runs in its
//! sandbox (sandbox.rs) from its first call until 60 s without one.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use taunus_skills::manifest::Skill;
use taunus_skills::rpc::{Launch, Running};
use taunus_skills::{broker, registry};

const IDLE: Duration = Duration::from_secs(60);
/// the Ruby SDK (runtimes.rs in xtask puts it there)
const SDK: &str = "/usr/lib/ruby/site_ruby";

#[derive(Default)]
struct State {
    skills: Vec<Skill>,
    running: HashMap<String, Arc<Mutex<Option<Running>>>>,
}

type Shared = Arc<Mutex<State>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--sandbox") {
        eprintln!("taunus-skillsd sandbox: {}", taunus_skills::sandbox::run(&args[1..]));
        std::process::exit(126);
    }
    let _lock = match taunus_core::paths::only_instance("taunus-skillsd") {
        Ok(Some(l)) => l,
        Ok(None) => return eprintln!("taunus-skillsd: already running"),
        Err(e) => {
            eprintln!("taunus-skillsd: {e}");
            std::process::exit(1);
        }
    };
    let key = match taunus_skills_api::verify::installed_key() {
        Ok(k) => Some(k),
        Err(e) => {
            eprintln!("taunus-skillsd: no skills: {e}");
            None
        }
    };
    let launch =
        Arc::new(Launch { exe: std::env::current_exe().expect("own path"), sdk: SDK.into() });
    let state: Shared = Arc::default();
    {
        let state = state.clone();
        std::thread::spawn(move || watch(key, &state));
    }
    let path = taunus_core::paths::runtime_dir().join("taunus-skillsd.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for s in listener.incoming().flatten() {
        let (state, launch) = (state.clone(), launch.clone());
        std::thread::spawn(move || client(s, &state, &launch));
    }
}

/// Rescans the skills every 10 s and ends the idle ones.
fn watch(key: Option<[u8; 32]>, state: &Shared) {
    let mut refused = Vec::new();
    loop {
        let skills =
            key.map(|k| registry::scan(&registry::roots(), &k, &mut refused)).unwrap_or_default();
        let mut st = state.lock().unwrap();
        if st.skills != skills {
            eprintln!(
                "taunus-skillsd: skills: {}",
                skills.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
            );
            st.running.clear();
            st.skills = skills;
        }
        // idle ones end (a call in progress holds its lock: try_lock skips it)
        for r in st.running.values() {
            if let Ok(mut g) = r.try_lock() {
                if g.as_ref().is_some_and(|r| r.used.elapsed() > IDLE) {
                    *g = None;
                }
            }
        }
        drop(st);
        std::thread::sleep(Duration::from_secs(10));
    }
}

fn client(s: UnixStream, state: &Shared, launch: &Launch) {
    let Ok(mut w) = s.try_clone() else { return };
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let reply = answer(&line, state, launch);
        if w.write_all(format!("{reply}\n").as_bytes()).is_err() {
            return;
        }
    }
}

/// The reply to one request line. A line that is not JSON gets an error with a `null` `reply`.
fn answer(line: &str, state: &Shared, launch: &Launch) -> Value {
    let req = match serde_json::from_str::<Value>(line) {
        Ok(req) => req,
        Err(e) => return json!({"error": format!("not a JSON request: {e}"), "reply": null}),
    };
    let mut reply = if req["tools"] == true {
        json!({"tools": registry::tools(&state.lock().unwrap().skills)})
    } else if let Some(c) = req.get("call") {
        match call(state, launch, c["tool"].as_str().unwrap_or(""), &c["input"]) {
            Ok(r) => json!({"result": r}),
            Err(e) => json!({"error": e}),
        }
    } else {
        json!({"error": "unknown request"})
    };
    reply["reply"] = req["rid"].clone();
    reply
}

fn call(state: &Shared, launch: &Launch, name: &str, input: &Value) -> Result<String, String> {
    if !input.is_object() {
        return Err("the input must be an object".into());
    }
    let (skill, tool, slot) = {
        let mut st = state.lock().unwrap();
        let (skill, tool) =
            registry::find(&st.skills, name).ok_or_else(|| format!("no such tool: {name}"))?;
        let (skill, tool) = (skill.clone(), tool.to_string());
        let slot = st.running.entry(skill.id.clone()).or_default().clone();
        (skill, tool, slot)
    };
    let mut running = slot.lock().unwrap();
    if !running.as_mut().is_some_and(|r| r.alive()) {
        // checked again right before it runs: the files may have changed since the scan
        let key = taunus_skills_api::verify::installed_key()?;
        registry::load(&skill.dir, &key)?;
        *running = Some(Running::start(&skill, launch)?);
    }
    match running.as_mut().unwrap().call(&tool, input, &mut |m, p| broker::handle(&skill, m, p)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("taunus-skillsd: {}: {e}", skill.id);
            *running = None;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_request_gets_a_reply() {
        let state = Shared::default();
        let launch = Launch { exe: "/nowhere".into(), sdk: "/nowhere".into() };
        let ask = |line| answer(line, &state, &launch);
        for bad in ["{\"rid\":1,", "tools"] {
            let r = ask(bad);
            assert!(r["error"].as_str().unwrap().starts_with("not a JSON request"), "{r}");
            assert!(r["reply"].is_null());
        }
        assert_eq!(ask(r#"{"rid":2}"#), json!({"error": "unknown request", "reply": 2}));
        assert_eq!(ask(r#"{"rid":3,"tools":true}"#), json!({"tools": [], "reply": 3}));
    }
}
