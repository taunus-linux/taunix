//! The image was built without running package scripts: run them here, give the files their owners,
//! and brand the system.
use crate::{prog, TAG};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use taunus_system::{log_failure, run};

/// pre-install scripts, reinstall (owners), post-install scripts, triggers.
pub fn set_up() {
    let tmp = Path::new("/run/taunus-firstboot");
    let _ = std::fs::remove_dir_all(tmp);
    let _ = std::fs::create_dir_all(tmp);
    run(&["tar", "-xzf", "/lib/apk/db/scripts.tar.gz", "-C", &tmp.to_string_lossy()]);
    let db = "/lib/apk/db/installed";
    let installed = std::fs::read_to_string(db).unwrap_or_else(|e| {
        log_failure::<()>(TAG, db, Err(e));
        String::new()
    });
    let order = install_order(&installed);
    run_phase(tmp, &order, "pre-install", 2, 12);
    reinstall(&order);
    prog(70);
    drop_package_cache();
    brand();
    run_phase(tmp, &order, "post-install", 70, 85);
    run_triggers(tmp);
    let _ = std::fs::remove_dir_all(tmp);
    clear_setuid();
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

/// Setuid/setgid files of packages that nothing here needs: every D-Bus system activation file runs
/// /bin/false, no account has a password to check, nobody uses wall. The image check (xtask
/// check.rs, SETUID) has the same list.
const NO_SETUID: [&str; 3] =
    ["/usr/libexec/dbus-daemon-launch-helper", "/usr/sbin/unix_chkpwd", "/usr/bin/wall"];

fn reinstall(order: &[String]) {
    // The build installed files before the pre-install scripts had created their system
    // users/groups (messagebus, avahi, ...), so apk fell back to root for those owners (e.g.
    // dbus-daemon-launch-helper root:root -> dbus activation fails). Now that the accounts exist,
    // reinstall everything from the image's package cache to get owners right. Modified /etc files
    // are kept (.apk-new). (the slow part: the bar follows apk's "(n/total)" lines)
    println!("+ apk fix --no-network --no-scripts -r ...");
    let apk = Command::new("apk")
        .args(["fix", "--no-network", "--no-scripts", "-r"])
        .args(order)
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
}

fn drop_package_cache() {
    // The cache was only for that reinstall: it is a second copy of every package (~430 MB on a 1.7
    // GB root). Without the /etc/apk/cache link later `apk add`s download without keeping the .apk
    // files.
    let _ = std::fs::remove_file("/etc/apk/cache");
    if let Ok(d) = std::fs::read_dir("/var/cache/apk") {
        for e in d.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with(".apk") || n.starts_with("APKINDEX.") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn brand() {
    // Branding: Taunus, not Alpine. Done after the reinstall above, which owns and restores
    // Alpine's /etc/os-release (a symlink into /usr/lib), /etc/issue and /etc/motd.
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
}

fn run_triggers(tmp: &Path) {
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
}

fn clear_setuid() {
    // after `apk fix` and the scripts, which set the packages' modes
    for f in NO_SETUID {
        if Path::new(f).exists() {
            run(&["chmod", "ug-s", f]);
        }
    }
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
