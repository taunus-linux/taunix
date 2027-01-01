//! Unit tests of what changed: a crate is tested again when its files, those of a crate it depends
//! on, or the workspace's (Cargo.toml, lock file, compiler) differ from when its tests last passed.
//! The whole workspace is compiled (so features, and with them the build cache, stay the same every
//! time), but only the changed crates' tests run.
use crate::config::Config;
use crate::run::{self, say, Result};
use crate::stamp::{Hash, Stamps};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Files outside a crate that its tests read (relative to the repository).
const EXTRA: &[(&str, &str)] = &[
    ("taunus-device", "devices"),
    ("taunus-device", "image/rootfs"),
    // compares every crate's lang/ with its sources
    ("taunus-i18n", "apps"),
    ("taunus-i18n", "session"),
    ("taunus-i18n", "system"),
    ("taunus-i18n", "libs"),
    // the Ruby binding and its smoke test, the hello app it compiles
    ("taunus-ui", "sdk/ruby"),
    ("taunus-ui", "apps/hello"),
    // the settings names are those the companion spec lists
    ("taunus-settings-api", "docs/COMPANION.md"),
    // the sandbox tests run a shipped skill against the Ruby SDK
    ("taunus-skills", "sdk/ruby"),
    ("taunus-skills", "skills"),
];

pub struct Package {
    pub id: String,
    pub dir: PathBuf,
    /// crates of this workspace it uses (normal, build and dev)
    pub deps: Vec<String>,
}

/// name -> package, from `cargo metadata`
pub fn parse_metadata(json: &str) -> Result<BTreeMap<String, Package>> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("cargo metadata: {e}"))?;
    let list = v["packages"].as_array().ok_or("cargo metadata: no packages")?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Ok(list
        .iter()
        .map(|p| {
            let dir = Path::new(p["manifest_path"].as_str().unwrap_or_default())
                .parent()
                .unwrap_or(Path::new(""))
                .to_path_buf();
            let deps = p["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|d| d["path"].is_string())
                .map(|d| text(&d["name"]))
                .collect();
            (text(&p["name"]), Package { id: text(&p["id"]), dir, deps })
        })
        .collect())
}

/// The package and everything of the workspace it depends on, directly or not.
pub fn closure(all: &BTreeMap<String, Package>, name: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![name.to_string()];
    while let Some(n) = todo.pop() {
        if let Some(p) = all.get(&n) {
            if seen.insert(n) {
                todo.extend(p.deps.iter().cloned());
            }
        }
    }
    seen
}

/// name -> hash of everything its tests depend on
fn fingerprints(c: &Config, all: &BTreeMap<String, Package>) -> Result<BTreeMap<String, String>> {
    let mut global = Hash::default();
    global.text(&run::output(Command::new("rustc").arg("-V").current_dir(&c.root))?);
    for f in ["Cargo.toml", "Cargo.lock", ".cargo/config.toml", "image/cross"] {
        global.path(&c.root.join(f))?;
    }
    let global = global.finish();
    let mut own = BTreeMap::new();
    for (name, p) in all {
        let mut h = Hash::default();
        h.path(&p.dir)?;
        for (_, extra) in EXTRA.iter().filter(|(n, _)| n == name) {
            h.path(&c.root.join(extra))?;
        }
        own.insert(name.clone(), h.finish());
    }
    Ok(all
        .keys()
        .map(|name| {
            let mut h = Hash::default();
            h.text(&global);
            for dep in closure(all, name) {
                h.text(&dep).text(&own[&dep]);
            }
            (name.clone(), h.finish())
        })
        .collect())
}

fn passed(output: &str) -> u64 {
    output
        .lines()
        .filter_map(|l| {
            l.strip_prefix("test result: ok. ")?.split_whitespace().next()?.parse::<u64>().ok()
        })
        .sum()
}

/// (package id, test program)
fn test_programs(messages: &str) -> Vec<(String, PathBuf)> {
    messages
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["profile"]["test"] == true)
        .filter_map(|m| {
            Some((m["package_id"].as_str()?.to_string(), PathBuf::from(m["executable"].as_str()?)))
        })
        .collect()
}

/// Run a crate's test programs: did all succeed, and how many tests passed.
fn run_crate(p: &Package, programs: &[(String, PathBuf)]) -> Result<(bool, u64)> {
    let (mut good, mut count) = (true, 0);
    for (_, exe) in programs.iter().filter(|(id, _)| *id == p.id) {
        let o = Command::new(exe)
            .current_dir(&p.dir)
            .env("CARGO_MANIFEST_DIR", &p.dir)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        let text = String::from_utf8_lossy(&o.stdout);
        count += passed(&text);
        if !o.status.success() {
            good = false;
            eprintln!("{text}{}", String::from_utf8_lossy(&o.stderr));
        }
    }
    Ok((good, count))
}

/// The crates of the root workspace.
fn workspace(c: &Config, force: bool) -> Result<()> {
    let dir = &c.root;
    let all = parse_metadata(&run::output(run::cargo(dir).args([
        "metadata",
        "--format-version",
        "1",
        "--no-deps",
    ]))?)?;
    let prints = fingerprints(c, &all)?;
    let stamps = Stamps::new(&c.base);
    let step = |n: &str| format!("test-{n}");
    let changed: Vec<&String> =
        all.keys().filter(|n| force || !stamps.same(&step(n), &prints[*n])).collect();
    if changed.is_empty() {
        say("ui tests: nothing changed since they passed");
        return Ok(());
    }
    say(&format!(
        "ui tests: {}",
        changed.iter().map(|n| n.trim_start_matches("taunus-")).collect::<Vec<_>>().join(" ")
    ));
    let jobs = run::jobs();
    let workspace = ["test", "--release", &jobs, "--workspace"];
    let built = run::output(
        run::cargo(dir)
            .args(workspace)
            .args(["--no-run", "--message-format=json-render-diagnostics"]),
    )?;
    let programs = test_programs(&built);
    let mut failed = Vec::new();
    let mut ok = Vec::new();
    for name in changed {
        let (good, count) = run_crate(&all[name], &programs)?;
        if good {
            if count > 0 {
                eprintln!("  {name}: {count} passed");
            }
            ok.push(name);
        } else {
            eprintln!("  {name}: FAILED");
            failed.push(name.clone());
        }
    }
    // documentation examples (few; compiled by rustdoc, not by the build above)
    run::run(run::cargo(dir).args(workspace).arg("--doc").stdout(Stdio::null()))?;
    for name in ok {
        stamps.save(&step(name), &prints[name])?;
    }
    if !failed.is_empty() {
        return Err(format!("tests failed: {}", failed.join(" ")));
    }
    Ok(())
}

/// A tool with a workspace of its own and the files outside it that its tests read.
const TOOLS: &[(&str, &[&str])] =
    &[("tools/tdt", &[]), ("sdk/apigen", &["session", "sdk"]), ("sdk/cargo-taunus", &[])];

fn tool(c: &Config, force: bool, path: &str, extra: &[&str]) -> Result<()> {
    let dir = c.root.join(path);
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut h = Hash::default();
    h.text(&run::output(Command::new("rustc").arg("-V").current_dir(&dir))?).path(&dir)?;
    for e in extra {
        h.path(&c.root.join(e))?;
    }
    let (h, stamps) = (h.finish(), Stamps::new(&c.base));
    let stamp = format!("test-{name}");
    if !force && stamps.same(&stamp, &h) {
        say(&format!("{name} tests: nothing changed since they passed"));
        return Ok(());
    }
    say(&format!("{name} tests"));
    let o = run::cargo(&dir)
        .args(["test", "--release", &run::jobs()])
        .env("CARGO_TARGET_DIR", c.base.join("cargo-target").join(name))
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let text = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() {
        eprintln!("{text}");
        return Err(format!("tests failed: {name}"));
    }
    eprintln!("  {name}: {} passed", passed(&text));
    stamps.save(&stamp, &h)
}

pub fn all(c: &Config, force: bool) -> Result<()> {
    crate::sdk::generate(c, force)?;
    workspace(c, force)?;
    TOOLS.iter().try_for_each(|(path, extra)| tool(c, force, path, extra))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependants_follow() {
        let json = r#"{"packages":[
            {"name":"a","id":"ia","manifest_path":"/w/a/Cargo.toml",
             "dependencies":[{"name":"serde"}]},
            {"name":"b","id":"ib","manifest_path":"/w/b/Cargo.toml",
             "dependencies":[{"name":"a","path":"/w/a"}]},
            {"name":"c","id":"ic","manifest_path":"/w/c/Cargo.toml",
             "dependencies":[{"name":"b","path":"/w/b"}]}]}"#;
        let m = parse_metadata(json).unwrap();
        assert_eq!(m["a"].dir, Path::new("/w/a"));
        assert!(m["a"].deps.is_empty());
        assert_eq!(closure(&m, "c").into_iter().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(closure(&m, "a").len(), 1);
    }

    #[test]
    fn cargo_output() {
        let out = "test x ... ok\ntest result: ok. 3 passed; 0 failed\n\
            test result: ok. 2 passed; 0\n";
        assert_eq!(passed(out), 5);
        let m = concat!(
            r#"{"reason":"compiler-artifact","package_id":"ia","#,
            r#""profile":{"test":true},"executable":"/t/a"}"#,
            "\n",
            r#"{"reason":"compiler-artifact","package_id":"ia","#,
            r#""profile":{"test":false},"executable":"/t/bin"}"#,
            "\n",
            r#"{"reason":"build-finished"}"#,
        );
        assert_eq!(test_programs(m), [("ia".to_string(), PathBuf::from("/t/a"))]);
    }
}
