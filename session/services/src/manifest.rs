//! `service.json` in a service's folder: which program to run, and whether to restart it.
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub dir: PathBuf,
    /// program and arguments; a relative program path with a `/` is in `dir`
    pub exec: Vec<String>,
    pub restart: bool,
    /// changes when service.json or the program file changes: the service is then restarted
    pub stamp: Vec<Option<SystemTime>>,
}

/// Reverse-DNS id, as app IDs: two parts or more of letters, digits, `_`, `-`, not starting with a
/// digit or `-`.
pub fn valid_id(id: &str) -> bool {
    let part = |p: &str| {
        p.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    id.len() <= 255 && id.split('.').count() >= 2 && id.split('.').all(part)
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Manifest {
    pub fn read(dir: &Path) -> Result<Manifest, String> {
        let file = dir.join("service.json");
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        let id = v["id"].as_str().ok_or("no \"id\"")?.to_string();
        if !valid_id(&id) {
            return Err(format!("\"{id}\" is not an id like com.example.Name"));
        }
        if dir.file_name().and_then(|n| n.to_str()) != Some(id.as_str()) {
            return Err(format!("the folder must be named after the id ({id})"));
        }
        let exec: Vec<String> = v["exec"]
            .as_array()
            .ok_or("no \"exec\" list")?
            .iter()
            .map(|a| a.as_str().map(String::from).ok_or("\"exec\" holds strings only"))
            .collect::<Result<_, _>>()?;
        if exec.first().is_none_or(|p| p.is_empty()) {
            return Err("\"exec\" names no program".into());
        }
        let restart = v
            .get("restart")
            .map_or(Ok(true), |r| r.as_bool().ok_or("\"restart\" is true or false"))?;
        let mut m = Manifest { id, dir: dir.to_path_buf(), exec, restart, stamp: vec![] };
        m.stamp = vec![mtime(&file), mtime(&m.program())];
        Ok(m)
    }

    /// The program to start: `./svc` and `bin/svc` are in the service's folder, `ruby` is looked up
    /// in PATH.
    pub fn program(&self) -> PathBuf {
        let p = Path::new(&self.exec[0]);
        if p.is_relative() && self.exec[0].contains('/') {
            self.dir.join(p)
        } else {
            p.to_path_buf()
        }
    }
}

/// The folders in `root` that have a `service.json`, sorted; none when `root` is not there.
fn service_dirs(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut dirs = vec![];
    for entry in entries {
        let dir = entry?.path();
        if dir.join("service.json").is_file() {
            dirs.push(dir);
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// Every service in the `services` folders, by id; the first folder that has an id wins (user
/// before system).
pub fn scan(roots: &[PathBuf]) -> BTreeMap<String, Manifest> {
    let mut all = BTreeMap::new();
    for root in roots {
        let dirs = service_dirs(root).unwrap_or_else(|e| {
            eprintln!("taunus-servicesd: cannot read {}: {e}", root.display());
            vec![]
        });
        for d in dirs {
            match Manifest::read(&d) {
                Ok(m) => {
                    all.entry(m.id.clone()).or_insert(m);
                }
                Err(e) => eprintln!("taunus-servicesd: {} skipped: {e}", d.display()),
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, folder: &str, json: &str) -> PathBuf {
        let d = root.join(folder);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("service.json"), json).unwrap();
        d
    }

    #[test]
    fn reads_and_checks() {
        let t = tempfile::tempdir().unwrap();
        let d = put(t.path(), "com.example.A", r#"{"id":"com.example.A","exec":["./a","--x"]}"#);
        let m = Manifest::read(&d).unwrap();
        assert!(m.restart);
        assert_eq!(m.program(), d.join("./a"));
        let d = put(
            t.path(),
            "com.example.R",
            r#"{"id":"com.example.R","exec":["ruby","s.rb"],"restart":false}"#,
        );
        let m = Manifest::read(&d).unwrap();
        assert!(!m.restart);
        assert_eq!(m.program(), PathBuf::from("ruby"));
        for (folder, bad) in [
            ("com.example.B", r#"{"id":"com.example.C","exec":["x"]}"#),
            ("nodots", r#"{"id":"nodots","exec":["x"]}"#),
            ("com.example.E", r#"{"id":"com.example.E","exec":[]}"#),
            ("com.example.F", r#"{"id":"com.example.F","exec":[1]}"#),
            ("com.example.G", r#"{"id":"com.example.G","exec":["x"],"restart":"yes"}"#),
            ("com.example.H", "not json"),
        ] {
            assert!(Manifest::read(&put(t.path(), folder, bad)).is_err(), "{folder}");
        }
    }

    #[test]
    fn user_wins_over_system() {
        let (user, system) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(system.path(), "com.example.S", r#"{"id":"com.example.S","exec":["sys"]}"#);
        put(system.path(), "com.example.Both", r#"{"id":"com.example.Both","exec":["sys"]}"#);
        put(user.path(), "com.example.Both", r#"{"id":"com.example.Both","exec":["user"]}"#);
        put(user.path(), "com.example.Bad", r#"{"id":"com.example.Other","exec":["x"]}"#);
        let all = scan(&[user.path().into(), system.path().into(), "/nonexistent".into()]);
        assert_eq!(all.keys().collect::<Vec<_>>(), ["com.example.Both", "com.example.S"]);
        assert_eq!(all["com.example.Both"].exec, ["user"]);
    }

    #[test]
    fn only_a_missing_folder_is_no_error() {
        let t = tempfile::tempdir().unwrap();
        assert!(service_dirs(&t.path().join("none")).unwrap().is_empty());
        let file = t.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert!(service_dirs(&file).is_err());
    }

    #[test]
    fn a_new_program_changes_the_stamp() {
        let t = tempfile::tempdir().unwrap();
        let d = put(t.path(), "com.example.A", r#"{"id":"com.example.A","exec":["./a"]}"#);
        let before = Manifest::read(&d).unwrap();
        std::fs::write(d.join("a"), "x").unwrap();
        assert_ne!(Manifest::read(&d).unwrap(), before);
    }
}
