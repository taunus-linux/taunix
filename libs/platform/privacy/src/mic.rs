//! Microphone use, from ALSA stream state and PipeWire's clients.
use std::path::Path;

use crate::tree::{entries, first_line};
use crate::PROC;

fn name_starts(p: &Path, prefix: &str) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix))
}

/// A capture stream is open on any sound card (status is "closed" otherwise).
pub fn mic_active(asound: &Path) -> bool {
    entries(asound).iter().filter(|p| name_starts(p, "card")).any(|card| {
        entries(card)
            .iter()
            .filter(|p| name_starts(p, "pcm") && p.to_string_lossy().ends_with('c'))
            .any(|pcm| entries(pcm).iter().filter(|p| name_starts(p, "sub")).any(|s| is_open(s)))
    })
}

fn is_open(substream: &Path) -> bool {
    let status = first_line(&substream.join("status"));
    !status.is_empty() && status != "closed"
}

/// Programs that hold the microphones open without using them: the voice assistant listening for
/// its wake word (the shell shows the indicator itself while it records a question). Matched by the
/// program the PipeWire client really is (`pipewire.sec.pid`, which PipeWire sets from the socket),
/// not by the node name a client picks.
pub const PASSIVE_LISTENERS: &[&str] = &["/usr/local/bin/taunus-voice"];

/// From `pw-dump` output: a capture stream that is running, other than the passive listeners'.
/// `passive(pid)` says whether that process is one of them. `None`: the output is not a JSON list.
pub fn pw_capture_in_use(dump: &[u8], passive: impl Fn(u32) -> bool) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_slice(dump).ok()?;
    let objs = v.as_array()?;
    let client_pid = |id: &serde_json::Value| {
        objs.iter()
            .find(|o| o["type"] == "PipeWire:Interface:Client" && o["id"] == *id)
            .and_then(|o| sec_pid(&o["info"]["props"]["pipewire.sec.pid"]))
    };
    Some(objs.iter().any(|n| {
        let props = &n["info"]["props"];
        n["type"] == "PipeWire:Interface:Node"
            && props["media.class"] == "Stream/Input/Audio"
            && n["info"]["state"] == "running"
            && !client_pid(&props["client.id"]).is_some_and(&passive)
    }))
}

/// pw-dump prints it as a number or a string, depending on the version.
fn sec_pid(v: &serde_json::Value) -> Option<u32> {
    v.as_u64().map(|p| p as u32).or_else(|| v.as_str()?.parse().ok())
}

/// The process runs one of the [`PASSIVE_LISTENERS`] or was started by one (taunus-voice records
/// through pw-record).
pub fn is_passive_listener(proc: &Path, pid: u32) -> bool {
    let runs = |pid: u32| {
        std::fs::read_link(proc.join(pid.to_string()).join("exe"))
            .is_ok_and(|e| PASSIVE_LISTENERS.iter().any(|l| e == Path::new(l)))
    };
    runs(pid) || parent(proc, pid).is_some_and(runs)
}

fn parent(proc: &Path, pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(proc.join(pid.to_string()).join("stat")).ok()?;
    // "pid (comm) state ppid ...": comm may hold spaces and parentheses
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// The microphones are in use: a capture stream is open on a sound card and, when PipeWire holds
/// it (it always does while the wake word is listened for), a client other than the passive
/// listeners is recording.
pub fn mic_in_use(asound: &Path) -> bool {
    if !mic_active(asound) {
        return false;
    }
    match std::process::Command::new("pw-dump").stderr(std::process::Stdio::null()).output() {
        Ok(o) if o.status.success() => {
            pw_capture_in_use(&o.stdout, |pid| is_passive_listener(Path::new(PROC), pid))
                .unwrap_or(true)
        }
        _ => true, // no PipeWire: whoever opened the card records
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn mic() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("asound");
        write(&a.join("card0/pcm1c/sub0/status"), "closed\n");
        write(&a.join("card0/pcm0p/sub0/status"), "state: RUNNING\n"); // playback does not count
        assert!(!mic_active(&a));
        write(&a.join("card0/pcm2c/sub0/status"), "state: RUNNING\nowner_pid: 5\n");
        assert!(mic_active(&a));
    }

    #[test]
    fn pipewire_streams() {
        // client 30 is pid 7 (the voice daemon), client 31 pid 8 (anything else)
        let dump = |name: &str, client: u32, state: &str| {
            format!(
                r#"[{{"id":30,"type":"PipeWire:Interface:Client","info":{{"props":{{
                    "pipewire.sec.pid":7,"application.name":"taunus-voice"}}}}}},
                {{"id":31,"type":"PipeWire:Interface:Client","info":{{"props":{{
                    "pipewire.sec.pid":"8"}}}}}},
                {{"type":"PipeWire:Interface:Node","info":{{"state":"{state}","props":{{
                    "media.class":"Stream/Input/Audio","node.name":"{name}",
                    "client.id":{client}}}}}}},
                {{"type":"PipeWire:Interface:Node","info":{{"state":"running","props":{{
                    "media.class":"Audio/Source",
                    "node.name":"alsa_input.platform-sound.HiFi__Mic__source"}}}}}}]"#
            )
        };
        let voice = |pid: u32| pid == 7;
        assert_eq!(
            pw_capture_in_use(dump("taunus-voice", 30, "running").as_bytes(), voice),
            Some(false)
        );
        // another program naming its stream like the voice daemon's
        assert_eq!(
            pw_capture_in_use(dump("taunus-voice", 31, "running").as_bytes(), voice),
            Some(true)
        );
        assert_eq!(pw_capture_in_use(dump("Firefox", 31, "running").as_bytes(), voice), Some(true));
        assert_eq!(
            pw_capture_in_use(dump("Firefox", 31, "suspended").as_bytes(), voice),
            Some(false)
        );
        // no client to tell: in use
        assert_eq!(
            pw_capture_in_use(dump("taunus-voice", 99, "running").as_bytes(), voice),
            Some(true)
        );
        assert_eq!(pw_capture_in_use(b"garbage", voice), None);
    }

    #[test]
    fn passive_listener_by_program_or_parent() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let proc_ = |pid: u32, exe: &str, ppid: u32| {
            let dir = p.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            std::os::unix::fs::symlink(exe, dir.join("exe")).unwrap();
            std::fs::write(dir.join("stat"), format!("{pid} (a) b) S {ppid} 1 1")).unwrap();
        };
        proc_(7, "/usr/local/bin/taunus-voice", 1);
        proc_(8, "/usr/bin/pw-cat", 7);
        proc_(9, "/usr/bin/pw-cat", 10);
        proc_(10, "/usr/bin/sh", 1);
        assert!(is_passive_listener(p, 7) && is_passive_listener(p, 8));
        assert!(
            !is_passive_listener(p, 9)
                && !is_passive_listener(p, 10)
                && !is_passive_listener(p, 11)
        );
    }
}
