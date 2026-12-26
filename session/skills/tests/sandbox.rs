//! A Ruby skill in the real sandbox, probing what it must not reach. Needs `ruby` and unprivileged
//! user namespaces (skipped, loudly, without them).
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use taunus_skills::manifest;
use taunus_skills::rpc::{Launch, Running};

const PROBE: &str = r#"
require "taunus/skill"
require "socket"

def try
  yield
  "reached"
rescue Exception => e
  "refused (#{e.class})"
end

Taunus::Skill.tool "probe" do |args, host|
  {
    home: Dir.exist?(args["home"]) ? "reached" : "refused",
    etc: try { File.read("/etc/passwd") },
    tcp: try { TCPSocket.new("1.1.1.1", 80) },
    unix: try { UNIXSocket.new(args["sock"]) },
    process: try { Process.wait(Process.spawn("/usr/bin/true")) },
    write_skill: try { File.write("/skill/x", "1") },
    write_tmp: try { File.write("/tmp/x", "1") },
    fetch: try { host.fetch("https://evil.example/") },
    uid: Process.uid,
  }
end

Taunus::Skill.tool "fail" do |_args, _host|
  raise "it broke"
end

Taunus::Skill.run
"#;

fn ruby() -> bool {
    std::process::Command::new("ruby").arg("-v").output().is_ok_and(|o| o.status.success())
}

fn skill(dir: &Path) -> manifest::Skill {
    let d = dir.join("org.taunus.probe");
    std::fs::create_dir(&d).unwrap();
    std::fs::write(d.join("main.rb"), PROBE).unwrap();
    let m = json!({"format": 1, "id": "org.taunus.probe", "name": "Probe",
        "tools": [{"name": "probe", "description": "p"}, {"name": "fail", "description": "f"}],
        "permissions": {"net": ["api.open-meteo.com"]}});
    std::fs::write(d.join("skill.json"), m.to_string()).unwrap();
    manifest::parse(&d, &m.to_string()).unwrap()
}

#[test]
fn a_skill_reaches_nothing_but_its_broker() {
    if !ruby() {
        eprintln!("SKIPPED: no ruby");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let s = skill(t.path());
    let sdk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/ruby/lib");
    let launch = Launch { exe: env!("CARGO_BIN_EXE_taunus-skillsd").into(), sdk };
    let mut r = match Running::start(&s, &launch) {
        Ok(r) => r,
        Err(e) => {
            let log = std::fs::read_to_string("/tmp/taunus-skill-org.taunus.probe.log")
                .unwrap_or_default();
            if log.contains("unshare") {
                eprintln!("SKIPPED: no user namespaces here: {log}");
                return;
            }
            panic!("{e}\n{log}");
        }
    };
    let home = std::env::var("HOME").unwrap();
    let sock = taunus_core::paths::runtime_dir().join("taunus-skillsd.sock");
    let asked = std::cell::RefCell::new(Vec::new());
    let out = r
        .call("probe", &json!({"home": home, "sock": sock}), &mut |m, p| {
            asked.borrow_mut().push((m.to_string(), p.clone()));
            taunus_skills::broker::handle(&s, m, p)
        })
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    for k in ["home", "etc", "tcp", "unix", "process", "write_skill"] {
        assert!(v[k].as_str().unwrap().starts_with("refused"), "{k}: {v}");
    }
    assert_eq!(v["write_tmp"], "reached", "{v}");
    assert_eq!(v["uid"], 1000, "not root inside");
    assert!(v["fetch"].as_str().unwrap().contains("HostError"), "the broker said no: {v}");
    assert_eq!(asked.borrow()[0].0, "taunus/fetch");
    // a tool's error is the model's business; the skill keeps running
    assert_eq!(
        r.call("fail", &json!({}), &mut |_, _| Err("no".into())).unwrap(),
        Err("it broke".into())
    );
    assert!(r.alive());
}

/// The weather skill of the repository, in the sandbox, fetching through the broker (needs the
/// internet).
#[test]
#[ignore]
fn weather_skill_answers() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/org.taunus.weather");
    let s =
        manifest::parse(&dir, &std::fs::read_to_string(dir.join("skill.json")).unwrap()).unwrap();
    let sdk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/ruby/lib");
    let mut r =
        Running::start(&s, &Launch { exe: env!("CARGO_BIN_EXE_taunus-skillsd").into(), sdk })
            .unwrap();
    let out = r
        .call("forecast", &json!({"place": "Berlin", "days": 2}), &mut |m, p| {
            taunus_skills::broker::handle(&s, m, p)
        })
        .unwrap()
        .unwrap();
    eprintln!("{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert!(v["place"].as_str().unwrap().contains("Berlin"));
    assert_eq!(v["days"].as_array().unwrap().len(), 2);
}

/// No place and no location: the weather skill says where to set one (and fetches nothing).
#[test]
fn weather_without_a_location_says_so() {
    if !ruby() {
        eprintln!("SKIPPED: no ruby");
        return;
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/org.taunus.weather");
    let s =
        manifest::parse(&dir, &std::fs::read_to_string(dir.join("skill.json")).unwrap()).unwrap();
    assert!(s.perms.location);
    let sdk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/ruby/lib");
    let mut r =
        Running::start(&s, &Launch { exe: env!("CARGO_BIN_EXE_taunus-skillsd").into(), sdk })
            .unwrap();
    let mut asked = Vec::new();
    let out = r
        .call("forecast", &json!({}), &mut |m, _| {
            asked.push(m.to_string());
            Err("No location is set. Choose one in Settings › Location.".into())
        })
        .unwrap();
    assert_eq!(asked, ["taunus/location.get"]);
    assert!(out.unwrap_err().contains("Settings › Location"), "the tool fails with the reason");
}
