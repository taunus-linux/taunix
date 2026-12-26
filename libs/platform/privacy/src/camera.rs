//! Camera use, from sensor power state and who holds the video devices open.
use std::collections::HashSet;
use std::path::Path;

use crate::tree::{entries, first_line};

/// video4linux nodes that are not cameras (hardware JPEG / codec engines).
fn not_camera(name: &str) -> bool {
    let n = name.to_lowercase();
    ["jpeg", "codec", "mdp", "decoder", "encoder", "-enc", "-dec"].iter().any(|w| n.contains(w))
}

/// /dev nodes of the camera pipeline (capture node, sensor and ISP sub-devices).
pub fn camera_nodes(sys: &Path) -> HashSet<String> {
    entries(&sys.join("class/video4linux"))
        .into_iter()
        .filter(|d| !not_camera(&first_line(&d.join("name"))))
        .filter_map(|d| Some(format!("/dev/{}", d.file_name()?.to_str()?)))
        .collect()
}

/// A camera sensor of one of `drivers` (the device profile's camera.sensor_drivers) is powered:
/// its runtime-PM state says "active" only while a frame source runs.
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
    rd.flatten().any(|e| {
        let pid = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok());
        pid.is_some_and(|pid| pid != own) && holds_any(&e.path(), nodes)
    })
}

/// One of the process's file descriptors points at one of the nodes.
fn holds_any(process: &Path, nodes: &HashSet<String>) -> bool {
    let Ok(fds) = std::fs::read_dir(process.join("fd")) else { return false }; // gone, or not ours
    fds.flatten().any(|fd| {
        std::fs::read_link(fd.path()).is_ok_and(|t| t.to_str().is_some_and(|t| nodes.contains(t)))
    })
}

/// A sensor is powered, or a process other than `own` holds a camera node.
pub fn camera_active(sys: &Path, proc: &Path, own: u32, drivers: &[String]) -> bool {
    sensor_powered(sys, drivers) || open_by_other(&camera_nodes(sys), proc, own)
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
}
