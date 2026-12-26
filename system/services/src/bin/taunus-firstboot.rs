//! taunus-firstboot: one-time setup on the device, natively (the image was built on x86_64 without running any
//! package scripts). Run by /init while /etc/.firstboot exists; the boot screen's bar follows /run/taunus-progress.
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use taunus_system::{log, run};

const TAG: &str = "taunus-firstboot";

fn prog(p: u32) {
    let _ = std::fs::write(taunus_system::PROGRESS_FILE, format!("{p}\n"));
}

/// The installed packages in install order (/lib/apk/db/installed, the P: lines).
fn install_order(db: &str) -> Vec<String> {
    db.lines().filter_map(|l| l.strip_prefix("P:")).map(str::to_string).collect()
}

/// `<pkg>-<version>.<phase>` scripts of one package, in `dir`.
fn scripts_of(dir: &Path, pkg: &str, phase: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let n = p.file_name().unwrap_or_default().to_string_lossy();
                    n.strip_prefix(pkg).and_then(|r| r.strip_prefix('-')).is_some_and(|r| {
                        r.starts_with(|c: char| c.is_ascii_digit())
                            && r.ends_with(&format!(".{phase}"))
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn exec(s: &Path, args: &[String]) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(s, std::fs::Permissions::from_mode(0o755));
    Command::new(s).args(args).status().is_ok_and(|st| st.success())
}

/// One phase of every package's scripts; the bar moves from..to over the packages.
fn run_phase(dir: &Path, order: &[String], phase: &str, from: u32, to: u32) {
    for (i, p) in order.iter().enumerate() {
        prog(from + (to - from) * (i as u32 + 1) / order.len().max(1) as u32);
        for s in scripts_of(dir, p, phase) {
            println!("+ {}", s.display());
            if !exec(&s, &[]) {
                println!("script failed: {}", s.display());
            }
        }
    }
}

/// "(n/total) Reinstalling ..." from apk: (n, total).
fn apk_step(line: &str) -> Option<(u32, u32)> {
    let r = line.strip_prefix('(')?;
    let (nt, _) = r.split_once(')')?;
    let (n, t) = nt.split_once('/')?;
    let (n, t) = (n.trim().parse().ok()?, t.trim().parse().ok()?);
    (t > 0).then_some((n, t))
}

/// Setuid/setgid files of packages that nothing here needs: every D-Bus system activation file runs /bin/false,
/// no account has a password to check, nobody uses wall. The image check (xtask check.rs, SETUID) has the same list.
const NO_SETUID: [&str; 3] =
    ["/usr/libexec/dbus-daemon-launch-helper", "/usr/sbin/unix_chkpwd", "/usr/bin/wall"];

fn install(mode: &str, user: &str, src: &str, dst: &str) {
    run(&["install", "-m", mode, "-o", user, "-g", user, src, dst]);
}

fn main() {
    std::env::set_var("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    let p = taunus_system::profile(TAG);
    prog(2);

    // 1. package install scripts, in install order (pre-install, then post-install)
    let tmp = Path::new("/run/taunus-firstboot");
    let _ = std::fs::remove_dir_all(tmp);
    let _ = std::fs::create_dir_all(tmp);
    run(&["tar", "-xzf", "/lib/apk/db/scripts.tar.gz", "-C", &tmp.to_string_lossy()]);
    let order =
        install_order(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default());
    run_phase(tmp, &order, "pre-install", 2, 12);

    // The build installed files before the pre-install scripts had created their system users/groups
    // (messagebus, avahi, ...), so apk fell back to root for those owners (e.g. dbus-daemon-launch-helper
    // root:root -> dbus activation fails). Now that the accounts exist, reinstall everything from the image's
    // package cache to get owners right. Modified /etc files are kept (.apk-new).
    // (the slow part: the bar follows apk's "(n/total)" lines)
    println!("+ apk fix --no-network --no-scripts -r ...");
    let apk = Command::new("apk")
        .args(["fix", "--no-network", "--no-scripts", "-r"])
        .args(&order)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn();
    match apk {
        Ok(mut c) => {
            if let Some(out) = c.stdout.take() {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    println!("{line}");
                    if let Some((n, t)) = apk_step(&line) {
                        prog(12 + 58 * n.min(t) / t);
                    }
                }
            }
            if !c.wait().is_ok_and(|s| s.success()) {
                println!("apk fix failed");
            }
        }
        Err(e) => println!("apk fix failed: {e}"),
    }
    prog(70);
    // The cache was only for that reinstall: it is a second copy of every package (~430 MB on a 1.7 GB root).
    // Without the /etc/apk/cache link later `apk add`s download without keeping the .apk files.
    let _ = std::fs::remove_file("/etc/apk/cache");
    if let Ok(d) = std::fs::read_dir("/var/cache/apk") {
        for e in d.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with(".apk") || n.starts_with("APKINDEX.") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    // Branding: Taunus, not Alpine. Done after the reinstall above, which owns and restores Alpine's
    // /etc/os-release (a symlink into /usr/lib), /etc/issue and /etc/motd.
    let _ = std::fs::remove_file("/etc/os-release");
    for f in ["os-release", "issue", "motd"] {
        run(&[
            "install",
            "-m",
            "644",
            &format!("/usr/local/share/taunus/{f}"),
            &format!("/etc/{f}"),
        ]);
    }
    run_phase(tmp, &order, "post-install", 70, 85);

    // triggers, with every existing directory any trigger watches as arguments
    let mut dirs: Vec<String> = std::fs::read_to_string("/lib/apk/db/triggers")
        .unwrap_or_default()
        .lines()
        .flat_map(|l| l.split_whitespace().skip(1).map(str::to_string).collect::<Vec<_>>())
        .filter(|d| Path::new(d).is_dir())
        .collect();
    dirs.sort();
    dirs.dedup();
    let mut triggers: Vec<PathBuf> = std::fs::read_dir(tmp)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "trigger"))
                .collect()
        })
        .unwrap_or_default();
    triggers.sort();
    for s in triggers {
        println!("+ {} {}", s.display(), dirs.join(" "));
        if !exec(&s, &dirs) {
            println!("trigger failed: {}", s.display());
        }
    }
    let _ = std::fs::remove_dir_all(tmp);
    // after `apk fix` and the scripts, which set the packages' modes
    for f in NO_SETUID {
        if Path::new(f).exists() {
            run(&["chmod", "ug-s", f]);
        }
    }
    prog(92);
    run(&["udevadm", "hwdb", "--update"]);

    // 2. grow the root filesystem to fill the system partition
    match taunus_system::block::partition(&p.storage, &p.storage.system) {
        Some(root)
            if taunus_system::block::ext4_label(&root).as_deref()
                == Some(p.storage.root_label.as_str()) =>
        {
            run(&["resize2fs", &root.to_string_lossy()]);
        }
        _ => log(
            TAG,
            &format!(
                "no {} filesystem on the {} partition, not resizing",
                p.storage.root_label, p.storage.system
            ),
        ),
    }

    prog(95);
    // 3. users: root has no password (release: no way in at all; debug builds: ssh key + USB serial), the session
    // user runs the UI. No root password, but not "locked": OpenSSH rejects even key logins for a '!' account.
    run(&["sed", "-i", "s|^root:[^:]*:|root:*:|", "/etc/shadow"]);
    let user = taunus_system::SESSION_USER;
    let home = format!("/home/{user}");
    // /home is persistent (/data): keep an existing home, uid 1000 matches it
    if Path::new(&home).is_dir() {
        run(&["adduser", "-D", "-H", "-u", "1000", "-s", "/bin/sh", user]);
    } else {
        run(&["adduser", "-D", "-u", "1000", "-s", "/bin/sh", user]);
    }
    run(&["chown", "-R", &format!("{user}:{user}"), &home]);
    // no "input": the hardware keys come through taunus-hwd. Create the groups
    // first: minimal images may lack them (the tab's render group did).
    for g in ["video", "audio", "seat", "render"] {
        run(&["addgroup", "-S", g]);
        run(&["addgroup", user, g]);
    }
    // taunus-pinpad (the passcode window, started by taunus-authd) runs as its own user
    run(&["addgroup", "-S", "taunus-pin"]);
    run(&[
        "adduser",
        "-S",
        "-D",
        "-H",
        "-h",
        "/var/empty",
        "-s",
        "/sbin/nologin",
        "-G",
        "taunus-pin",
        "taunus-pin",
    ]);
    // taunus-linkd (the companion app's link) runs as its own user
    run(&["addgroup", "-S", "taunus-link"]);
    run(&[
        "adduser",
        "-S",
        "-D",
        "-H",
        "-h",
        "/var/empty",
        "-s",
        "/sbin/nologin",
        "-G",
        "taunus-link",
        "taunus-link",
    ]);
    run(&["install", "-d", "-o", user, "-g", user, &format!("{home}/.config")]);
    install("644", user, "/usr/local/share/taunus/profile", &format!("{home}/.profile"));

    prog(98);
    // 4. services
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
    // a device with a wired network port (its overlay's /etc/network/interfaces says so): bring it up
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
    if let Ok(seed) = std::fs::read_to_string("/usr/local/share/taunus/tdt-debug-authorized") {
        let cfg = format!("{home}/.config/taunus");
        run(&["install", "-d", "-m", "700", "-o", user, "-g", user, &cfg]);
        let auth = format!("{cfg}/tdt-authorized");
        let mut cur = std::fs::read_to_string(&auth).unwrap_or_default();
        let mut changed = false;
        for line in seed.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let key = line.split_whitespace().next().unwrap_or("");
            if !key.is_empty() && !cur.lines().any(|l| l.split_whitespace().next() == Some(key)) {
                if !cur.is_empty() && !cur.ends_with('\n') {
                    cur.push('\n');
                }
                cur.push_str(line);
                cur.push('\n');
                changed = true;
            }
        }
        if changed && std::fs::write(&auth, cur).is_ok() {
            run(&["chown", &format!("{user}:{user}"), &auth]);
            run(&["chmod", "600", &auth]);
        }
    }
    let chrony = Path::new("/etc/chrony/chrony.conf");
    let conf = std::fs::read_to_string(chrony).unwrap_or_default();
    if !conf.lines().any(|l| l.starts_with("makestep 1 -1")) {
        let sep = if conf.is_empty() || conf.ends_with('\n') { "" } else { "\n" };
        let _ = std::fs::write(chrony, format!("{conf}{sep}makestep 1 -1\n"));
    }

    // the update that brought this image (cargo xtask deploy) is not needed any more
    let _ = std::fs::remove_dir_all("/data/update");
    run(&["setup-timezone", "-z", "Europe/Berlin"]);
    unsafe { libc::sync() };
    prog(100);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_scripts() {
        assert_eq!(install_order("C:Q1\nP:musl\nV:1\n\nP:busybox\nV:2\n"), ["musl", "busybox"]);
        let d = tempfile::tempdir().unwrap();
        for f in [
            "dbus-1.16.2-r1.pre-install",
            "dbus-1.16.2-r1.post-install",
            "dbus-libs-1.16.2-r1.pre-install",
            "dbus-x.pre-install",
            "udev-1.trigger",
        ] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let names = |v: Vec<PathBuf>| {
            v.iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(scripts_of(d.path(), "dbus", "pre-install")),
            ["dbus-1.16.2-r1.pre-install"]
        );
        assert_eq!(
            names(scripts_of(d.path(), "dbus-libs", "pre-install")),
            ["dbus-libs-1.16.2-r1.pre-install"]
        );
        assert_eq!(
            names(scripts_of(d.path(), "dbus", "post-install")),
            ["dbus-1.16.2-r1.post-install"]
        );
    }

    #[test]
    fn apk_progress() {
        assert_eq!(apk_step("(12/340) Reinstalling musl (1.2.5-r10)"), Some((12, 340)));
        assert_eq!(apk_step("(0/0) x"), None);
        assert_eq!(apk_step("OK: 900 MiB in 340 packages"), None);
    }
}
