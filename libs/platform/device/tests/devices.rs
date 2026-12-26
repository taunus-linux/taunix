//! The repository's device profiles and the overlays next to them.
use std::path::{Path, PathBuf};
use taunus_device::{Code, FormFactor, Profile};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
fn athena() {
    let p = Profile::load(&repo().join("devices/athena/device.toml")).unwrap();
    assert_eq!(p.id, "athena");
    assert_eq!(p.name, "Echo Show 8 (2nd gen)");
    assert_eq!(p.form_factor, FormFactor::Tab);
    assert_eq!((p.display.output.as_str(), p.display.rotation), ("DSI-1", 270));
    assert_eq!(p.display.refresh, None);
    assert_eq!(p.keys.device.as_deref(), Some("gpio-keys"));
    assert_eq!((p.keys.volume_up, p.keys.volume_down), (Some(Code(115)), Some(Code(114))));
    assert_eq!((p.keys.mute_switch, p.keys.camera_cover), (Some(Code(14)), Some(Code(9))));
    assert_eq!(
        (p.keys.power, p.keys.ignore.as_slice()),
        (None, ["mtk-pmic-keys".to_string()].as_slice())
    );
    assert_eq!(
        (p.storage.system.as_str(), p.storage.boot.as_str(), p.storage.userdata.as_str()),
        ("system", "boot", "userdata")
    );
    assert_eq!(p.storage.data_label, "athena-data");
    assert_eq!(p.usb.serial("ro androidboot.serialno=G0123 quiet").as_deref(), Some("G0123"));
    assert_eq!(p.usb.serial("ro androidboot.serialno= quiet"), None);
    assert_eq!(p.audio.as_ref().unwrap().initial_volume, Some(35));
    assert_eq!(p.camera.sensor_drivers, ["ov13855"]);
    let c = p.camera.capture.as_ref().unwrap();
    assert_eq!(
        (c.video.as_str(), c.width, c.height, c.bayer.as_str(), c.black_level, c.front),
        ("1a050510.camsv video stream", 2112, 1568, "BGGR", 64, true)
    );
    assert_eq!(c.packing, "lsb");
    assert_eq!(c.pads.first().map(String::as_str), Some("ov13855 2-0036:0"));
}

#[test]
fn every_device_profile_parses_and_matches_its_overlay() {
    let dir = repo().join("devices");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = Profile::load(&e.path().join("device.toml")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.id, e.file_name().to_string_lossy(), "id = the directory name");
        // the touch rule in the overlay sets what the profile says
        if let Some(t) = &p.touch {
            let rules = std::fs::read_dir(e.path().join("overlay/etc/udev/rules.d"))
                .map(|d| {
                    d.flatten()
                        .filter_map(|f| std::fs::read_to_string(f.path()).ok())
                        .collect::<String>()
                })
                .unwrap_or_default();
            assert!(
                rules.contains(&format!("ATTRS{{name}}==\"{}\"", t.name)),
                "{}: no udev rule for {}",
                p.id,
                t.name
            );
            if let Some(m) = t.calibration {
                let m: Vec<String> = m.iter().map(|v| v.to_string()).collect();
                assert!(
                    rules.contains(&format!("LIBINPUT_CALIBRATION_MATRIX}}=\"{}\"", m.join(" "))),
                    "{}: calibration",
                    p.id
                );
            }
        }
        // the root label in the overlay's fstab
        if let Ok(fstab) = std::fs::read_to_string(e.path().join("overlay/etc/fstab")) {
            assert!(fstab.contains(&format!("LABEL={} ", p.storage.root_label)), "{}: fstab", p.id);
        }
        n += 1;
    }
    assert!(n > 0);
}

/// A device overlay that replaces a generic file keeps everything of it (only adds its own lines).
#[test]
fn device_overlays_extend_the_generic_files() {
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                files(&e.path(), out)
            } else {
                out.push(e.path())
            }
        }
    }
    let mut n = 0;
    for d in std::fs::read_dir(repo().join("devices")).unwrap().flatten() {
        let ov = d.path().join("overlay");
        let mut v = Vec::new();
        files(&ov, &mut v);
        for f in v {
            let generic = repo().join("image/rootfs").join(f.strip_prefix(&ov).unwrap());
            let Ok(g) = std::fs::read_to_string(&generic) else { continue };
            let mine = std::fs::read_to_string(&f).unwrap();
            let code = |l: &&str| {
                !l.trim().is_empty()
                    && !l.trim_start().starts_with('#')
                    && !l.trim_start().starts_with("<!--")
            };
            for l in g.lines().filter(code) {
                assert!(
                    mine.lines().any(|m| m == l),
                    "{} lacks {:?} of {}",
                    f.display(),
                    l,
                    generic.display()
                );
            }
            n += 1;
        }
    }
    assert!(n > 0);
}
