//! Finding and ending an app's processes (/proc, pw-dump).
use std::time::{Duration, Instant};

pub(super) fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Our user's processes whose program (argv[0] or exe) is called one of `names`.
pub(super) fn find_processes(names: &[String]) -> Vec<i32> {
    let me = std::process::id() as i32;
    let uid = unsafe { libc::getuid() };
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        if pid == me {
            continue;
        }
        use std::os::unix::fs::MetadataExt;
        if e.metadata().map(|m| m.uid()).ok() != Some(uid) {
            continue;
        }
        let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        let argv0 = cmd
            .split(|&b| b == 0)
            .next()
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_default();
        let exe = std::fs::read_link(e.path().join("exe"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let hit = |s: &str| !s.is_empty() && names.iter().any(|n| n.eq_ignore_ascii_case(base(s)));
        // the --prefetch run of Chat and similar helpers have arguments of their own; they are
        // children of the session, not of the app, and harmless to end too
        if hit(&argv0) || hit(&exe) {
            out.push(pid);
        }
    }
    out
}

pub(super) fn parent(pid: i32) -> Option<i32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // pid (comm) state ppid ...: comm may contain spaces and parentheses
    s[s.rfind(')')? + 2..].split(' ').nth(1)?.parse().ok()
}

/// `pid` is `anc` or one of its descendants.
pub(super) fn descends(mut pid: i32, anc: i32) -> bool {
    for _ in 0..64 {
        if pid == anc {
            return true;
        }
        match parent(pid) {
            Some(p) if p > 1 => pid = p,
            _ => return false,
        }
    }
    false
}

/// Processes with a PipeWire output stream that is playing.
pub(super) fn playing_pids() -> Vec<i32> {
    let out = std::process::Command::new("pw-dump").output();
    crate::report::check("pw-dump", out.as_ref().map(drop));
    let Ok(o) = out else { return Vec::new() };
    let parsed = serde_json::from_slice::<serde_json::Value>(&o.stdout);
    crate::report::check("pw-dump output", parsed.as_ref().map(drop));
    let Ok(v) = parsed else { return Vec::new() };
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|n| n["type"] == "PipeWire:Interface:Node")
        .filter(|n| {
            n["info"]["props"]["media.class"] == "Stream/Output/Audio"
                && n["info"]["state"] == "running"
        })
        .filter_map(|n| {
            let p = &n["info"]["props"]["application.process.id"];
            p.as_i64().or_else(|| p.as_str().and_then(|s| s.parse().ok())).map(|p| p as i32)
        })
        .collect()
}

/// SIGTERM, and SIGKILL for whatever is left after the grace period.
pub(super) fn terminate(pids: Vec<i32>, grace: Duration) {
    for &p in &pids {
        unsafe { libc::kill(p, libc::SIGTERM) };
    }
    let until = Instant::now() + grace;
    while Instant::now() < until {
        if pids.iter().all(|p| !std::path::Path::new(&format!("/proc/{p}")).exists() || zombie(*p))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for &p in &pids {
        if !zombie(p) && std::path::Path::new(&format!("/proc/{p}")).exists() {
            eprintln!("taunus-shell: {p} did not exit within {} ms: killed", grace.as_millis());
        }
        unsafe { libc::kill(p, libc::SIGKILL) };
    }
}

pub(super) fn zombie(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| s.rfind(')').and_then(|i| s.get(i + 2..i + 3)) == Some("Z"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_core::lifecycle::{ASSISTANT_GRACE, GRACE};

    #[test]
    fn process_tree() {
        let me = std::process::id() as i32;
        assert!(descends(me, me));
        let p = parent(me).unwrap();
        assert!(descends(me, p));
        assert!(!descends(p, me));
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        assert!(descends(child.id() as i32, me));
        let found = find_processes(&["sleep".into()]);
        assert!(found.contains(&(child.id() as i32)));
        terminate(vec![child.id() as i32], GRACE);
        let _ = child.wait();
    }

    #[test]
    fn killed_after_the_assistant_grace() {
        // ignores SIGTERM (as an app that does not save and exit)
        let mut child = std::process::Command::new("sh")
            .args(["-c", "trap '' TERM; while :; do sleep 0.05; done"])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        terminate(vec![child.id() as i32], ASSISTANT_GRACE);
        let st = child.wait().unwrap();
        assert!(
            t.elapsed() >= ASSISTANT_GRACE
                && t.elapsed() < ASSISTANT_GRACE + Duration::from_millis(300),
            "{:?}",
            t.elapsed()
        );
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(st.signal(), Some(libc::SIGKILL));
    }
}
