//! Which privacy-relevant hardware is being used right now.
//!
//! All checks read what the kernel says (ALSA stream state, sensor power state, who holds the
//! video device open), never what an app claims. Each takes the root directories as arguments so
//! the tests can feed fake trees.
use std::collections::HashSet;
use std::path::Path;

pub const ASOUND: &str = "/proc/asound";
pub const SYS: &str = "/sys";
pub const PROC: &str = "/proc";
pub const GPSD_PORT: u16 = 2947;

fn first_line(p: &Path) -> String {
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_default()
}

fn entries(p: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> =
        std::fs::read_dir(p).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn name_starts(p: &Path, prefix: &str) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix))
}

/// video4linux nodes that are not cameras (hardware JPEG / codec engines).
fn not_camera(name: &str) -> bool {
    let n = name.to_lowercase();
    ["jpeg", "codec", "mdp", "decoder", "encoder", "-enc", "-dec"].iter().any(|w| n.contains(w))
}

/// A capture stream is open on any sound card (status is "closed" otherwise).
pub fn mic_active(asound: &Path) -> bool {
    for card in entries(asound).iter().filter(|p| name_starts(p, "card")) {
        for pcm in entries(card)
            .iter()
            .filter(|p| name_starts(p, "pcm") && p.to_string_lossy().ends_with('c'))
        {
            for sub in entries(pcm).iter().filter(|p| name_starts(p, "sub")) {
                let s = first_line(&sub.join("status"));
                if !s.is_empty() && s != "closed" {
                    return true;
                }
            }
        }
    }
    false
}

/// Programs that hold the microphones open without using them: the voice assistant listening for its wake word
/// (the shell shows the indicator itself while it records a question). Matched by the program the PipeWire client
/// really is (`pipewire.sec.pid`, which PipeWire sets from the socket), not by the node name a client picks.
pub const PASSIVE_LISTENERS: &[&str] = &["/usr/local/bin/taunus-voice"];

/// From `pw-dump` output: a capture stream that is running, other than the passive listeners'. `passive(pid)`
/// says whether that process is one of them.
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

/// The process runs one of the [`PASSIVE_LISTENERS`] or was started by one (taunus-voice records through pw-record).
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

/// /dev nodes of the camera pipeline (capture node, sensor and ISP sub-devices).
pub fn camera_nodes(sys: &Path) -> HashSet<String> {
    entries(&sys.join("class/video4linux"))
        .into_iter()
        .filter(|d| !not_camera(&first_line(&d.join("name"))))
        .filter_map(|d| Some(format!("/dev/{}", d.file_name()?.to_str()?)))
        .collect()
}

/// A camera sensor of one of `drivers` (the device profile's camera.sensor_drivers) is powered: its runtime-PM
/// state says "active" only while a frame source runs.
pub fn sensor_powered(sys: &Path, drivers: &[String]) -> bool {
    entries(&sys.join("bus/i2c/devices")).iter().any(|d| {
        let drv = std::fs::canonicalize(d.join("driver")).ok();
        let drv = drv.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
        drivers.iter().any(|x| x == drv) && first_line(&d.join("power/runtime_status")) == "active"
    })
}

/// True when any process but `own` has one of the device nodes open.
pub fn open_by_other(nodes: &HashSet<String>, proc: &Path, own: u32) -> bool {
    if nodes.is_empty() {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(proc) else { return false };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == own {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else { continue }; // gone, or not ours
        for fd in fds.flatten() {
            if let Ok(t) = std::fs::read_link(fd.path()) {
                if t.to_str().is_some_and(|t| nodes.contains(t)) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn camera_active(sys: &Path, proc: &Path, own: u32, drivers: &[String]) -> bool {
    sensor_powered(sys, drivers) || open_by_other(&camera_nodes(sys), proc, own)
}

/// An established TCP connection to gpsd's port (we are looking at the client side).
pub fn gpsd_client(proc: &Path) -> bool {
    let want = format!(":{GPSD_PORT:04X}");
    ["tcp", "tcp6"].iter().any(|n| {
        std::fs::read_to_string(proc.join("net").join(n)).unwrap_or_default().lines().skip(1).any(
            |l| {
                let f: Vec<_> = l.split_whitespace().collect();
                f.len() > 3 && f[2].ends_with(&want) && f[3] == "01"
            },
        )
    })
}

/// GeoClue2's Manager.InUse: true while any client has an active location request.
#[derive(Default)]
pub struct GeoClue {
    bus: Option<zbus::blocking::Connection>,
}

impl GeoClue {
    const NAME: &'static str = "org.freedesktop.GeoClue2";

    pub fn in_use(&mut self) -> bool {
        let r = (|| -> zbus::Result<bool> {
            if self.bus.is_none() {
                self.bus = Some(zbus::blocking::Connection::system()?);
            }
            let bus = self.bus.as_ref().unwrap();
            let dbus = zbus::blocking::fdo::DBusProxy::new(bus)?;
            if !dbus.name_has_owner(Self::NAME.try_into()?)? {
                return Ok(false);
            }
            let p = zbus::blocking::Proxy::new(
                bus,
                Self::NAME,
                "/org/freedesktop/GeoClue2/Manager",
                "org.freedesktop.GeoClue2.Manager",
            )?;
            p.get_property::<bool>("InUse").map_err(Into::into)
        })();
        r.unwrap_or_else(|_| {
            self.bus = None;
            false
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub mic: bool,
    pub camera: bool,
    pub location: bool,
}

/// Polls everything.
#[derive(Default)]
pub struct Sensors {
    geo: GeoClue,
    /// camera sensor drivers, from the device profile (read on the first poll)
    drivers: Option<Vec<String>>,
}

impl Sensors {
    pub fn read(&mut self) -> State {
        let (sys, proc) = (Path::new(SYS), Path::new(PROC));
        let drivers = self.drivers.get_or_insert_with(|| {
            taunus_device::get().map(|p| p.camera.sensor_drivers.clone()).unwrap_or_default()
        });
        State {
            mic: mic_in_use(Path::new(ASOUND)),
            camera: camera_active(sys, proc, std::process::id(), drivers),
            location: gpsd_client(proc) || self.geo.in_use(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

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
                r#"[{{"id":30,"type":"PipeWire:Interface:Client","info":{{"props":{{"pipewire.sec.pid":7,"application.name":"taunus-voice"}}}}}},
                {{"id":31,"type":"PipeWire:Interface:Client","info":{{"props":{{"pipewire.sec.pid":"8"}}}}}},
                {{"type":"PipeWire:Interface:Node","info":{{"state":"{state}","props":{{"media.class":"Stream/Input/Audio","node.name":"{name}","client.id":{client}}}}}}},
                {{"type":"PipeWire:Interface:Node","info":{{"state":"running","props":{{"media.class":"Audio/Source","node.name":"alsa_input.platform-sound.HiFi__Mic__source"}}}}}}]"#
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

    #[test]
    fn camera_nodes_skip_codecs() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("sys");
        write(&s.join("class/video4linux/video0/name"), "1a050510.camsv video stream\n");
        write(&s.join("class/video4linux/video1/name"), "mtk-jpeg-enc\n");
        assert_eq!(camera_nodes(&s), HashSet::from(["/dev/video0".to_string()]));
    }

    #[test]
    fn open_by_others() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("proc");
        std::fs::create_dir_all(p.join("10/fd")).unwrap();
        std::fs::create_dir_all(p.join("11/fd")).unwrap();
        symlink("/dev/video0", p.join("10/fd/3")).unwrap();
        symlink("/dev/null", p.join("11/fd/0")).unwrap();
        let v0 = HashSet::from(["/dev/video0".to_string()]);
        assert!(open_by_other(&v0, &p, 99));
        assert!(!open_by_other(&v0, &p, 10)); // our own handle is ignored
        assert!(!open_by_other(&HashSet::from(["/dev/video5".to_string()]), &p, 99));
    }

    #[test]
    fn sensor_power() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("sys");
        std::fs::create_dir_all(s.join("bus/i2c/drivers/ov13855")).unwrap();
        std::fs::create_dir_all(s.join("bus/i2c/devices/2-0036")).unwrap();
        symlink(s.join("bus/i2c/drivers/ov13855"), s.join("bus/i2c/devices/2-0036/driver"))
            .unwrap();
        write(&s.join("bus/i2c/devices/2-0036/power/runtime_status"), "suspended\n");
        let drivers = ["ov13855".to_string()];
        assert!(!sensor_powered(&s, &drivers));
        write(&s.join("bus/i2c/devices/2-0036/power/runtime_status"), "active\n");
        assert!(sensor_powered(&s, &drivers));
        assert!(!sensor_powered(&s, &["imx219".to_string()]));
    }

    #[test]
    fn gpsd() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("proc");
        let head = "  sl  local_address rem_address   st\n";
        write(&p.join("net/tcp"), &format!("{head}   0: 0100007F:C350 0100007F:0B83 01 0:0\n"));
        assert!(gpsd_client(&p));
        write(&p.join("net/tcp"), &format!("{head}   0: 0100007F:C350 0100007F:0B83 06 0:0\n")); // TIME_WAIT
        assert!(!gpsd_client(&p));
    }
}
