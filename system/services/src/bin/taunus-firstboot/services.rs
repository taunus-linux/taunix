//! Which services start, and the settings they need before their first start.
use crate::TAG;
use std::path::Path;
use taunus_system::{log_failure, run};

/// Add the OpenRC services to their runlevels.
pub fn enable() {
    let levels: [(&str, &[&str]); 4] = [
        ("sysinit", &["devfs", "dmesg", "udev", "udev-trigger", "udev-settle", "taunus-splash"]),
        (
            "boot",
            &[
                "loopback",
                "localmount",
                "hwclock",
                "modules",
                "sysctl",
                "hostname",
                "bootmisc",
                "syslog",
                "seedrng",
            ],
        ),
        ("shutdown", &["mount-ro", "killprocs"]),
        (
            "default",
            &[
                "dbus",
                "iwd",
                "bluetooth",
                "avahi-daemon",
                "chronyd",
                "seatd",
                "taunus-hwd",
                "taunus-keyd",
                "taunus-authd",
                "taunus-updated",
                "taunus-linkd",
            ],
        ),
    ];
    for (level, services) in levels {
        for s in services {
            run(&["rc-update", "add", s, level]);
        }
    }
    // a device with a wired network port (its overlay's /etc/network/interfaces says so): bring it
    // up
    if std::fs::read_to_string("/etc/network/interfaces")
        .is_ok_and(|t| t.lines().any(|l| l.trim() == "auto eth0"))
    {
        run(&["rc-update", "add", "networking", "boot"]);
    }
    // debug builds only (release images have no openssh or tdtd service)
    if Path::new("/etc/init.d/sshd").exists() {
        run(&["rc-update", "add", "sshd", "default"]);
    }
    if Path::new("/etc/init.d/tdtd").exists() {
        run(&["rc-update", "add", "tdtd", "default"]);
    }
    if Path::new("/etc/init.d/taunus-fb-session").exists() {
        run(&["rc-update", "add", "taunus-fb-session", "default"]);
    }
}

/// `current` with the seed's keys it does not have yet; None: nothing to add.
fn add_keys(current: &str, seed: &str) -> Option<String> {
    let mut all = current.to_string();
    let mut changed = false;
    for line in seed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let key = line.split_whitespace().next().unwrap_or("");
        if !key.is_empty() && !all.lines().any(|l| l.split_whitespace().next() == Some(key)) {
            if !all.is_empty() && !all.ends_with('\n') {
                all.push('\n');
            }
            all.push_str(line);
            all.push('\n');
            changed = true;
        }
    }
    changed.then_some(all)
}

/// Debug images carry the build PC's tdt key.
pub fn authorize_debug_keys(user: &str, home: &str) {
    let Ok(seed) = std::fs::read_to_string("/usr/local/share/taunus/tdt-debug-authorized") else {
        return;
    };
    let cfg = format!("{home}/.config/taunus");
    run(&["install", "-d", "-m", "700", "-o", user, "-g", user, &cfg]);
    let auth = format!("{cfg}/tdt-authorized");
    let current = std::fs::read_to_string(&auth).unwrap_or_default();
    let Some(keys) = add_keys(&current, &seed) else { return };
    match std::fs::write(&auth, keys) {
        Ok(()) => {
            run(&["chown", &format!("{user}:{user}"), &auth]);
            run(&["chmod", "600", &auth]);
        }
        Err(e) => log_failure::<()>(TAG, &auth, Err(e)),
    }
}

/// chrony may set the clock in one step at any time: the device has no battery-backed clock to
/// trust.
pub fn step_clock_on_start() {
    let chrony = Path::new("/etc/chrony/chrony.conf");
    let conf = std::fs::read_to_string(chrony).unwrap_or_default();
    if !conf.lines().any(|l| l.starts_with("makestep 1 -1")) {
        let sep = if conf.is_empty() || conf.ends_with('\n') { "" } else { "\n" };
        let written = std::fs::write(chrony, format!("{conf}{sep}makestep 1 -1\n"));
        log_failure(TAG, "/etc/chrony/chrony.conf", written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_added_once() {
        assert_eq!(add_keys("", "k1 pc\n\n"), Some("k1 pc\n".into()));
        assert_eq!(add_keys("k0 x", "k1 pc"), Some("k0 x\nk1 pc\n".into()));
        assert_eq!(add_keys("k1 old name\n", "k1 pc\n"), None);
        assert_eq!(add_keys("k1\n", ""), None);
    }
}
