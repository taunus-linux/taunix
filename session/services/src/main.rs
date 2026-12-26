//! taunus-servicesd: runs the services installed in `/usr/share/taunus/services/<id>/` and, for
//! this user, `~/.local/share/taunus/services/<id>/` (the user's copy of an id wins). Each folder
//! has a `service.json` (manifest.rs); the folders are looked at every few seconds, so adding,
//! changing or removing one starts, restarts or stops its service. Output goes to
//! /tmp/taunus-service-<id>.log.
mod manifest;
mod run;

use run::Service;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SCAN_EVERY: Duration = Duration::from_secs(5);

fn roots() -> Vec<PathBuf> {
    vec![
        taunus_core::paths::data_dir().join("services"),
        PathBuf::from("/usr/share/taunus/services"),
    ]
}

fn main() {
    let _lock = match taunus_core::paths::only_instance("taunus-servicesd") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-servicesd: already running");
            return;
        }
        Err(e) => {
            eprintln!("taunus-servicesd: {e}");
            std::process::exit(1);
        }
    };
    let mut running: BTreeMap<String, Service> = BTreeMap::new();
    let mut last_scan: Option<Instant> = None;
    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY) {
            last_scan = Some(Instant::now());
            let wanted = manifest::scan(&roots());
            // removed or changed: stop; the changed ones start again below
            let gone: Vec<String> = running
                .iter()
                .filter(|(id, s)| wanted.get(*id) != Some(&s.manifest))
                .map(|(id, _)| id.clone())
                .collect();
            for id in gone {
                running.remove(&id).unwrap().stop();
            }
            for (id, m) in wanted {
                running.entry(id).or_insert_with(|| Service::new(m));
            }
        }
        for s in running.values_mut() {
            s.tick();
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
