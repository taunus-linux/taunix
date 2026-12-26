//! taunus-datamount: persistent state on the user partition (the profile's storage.userdata, ext4
//! with its data_label) at /data, so rewriting the system partition keeps it. Run from /init before
//! OpenRC and before the first-boot setup.
//!
//! Bind-mounted from /data:  /home /root /var/lib/iwd /var/lib/bluetooth /var/log SSH host keys:
//! /data/ssh (sshd_config.d/taunus.conf points there; debug builds, release has no ssh)
//!
//! Formatted only on the first boot of a new image without a filesystem there, after a factory
//! reset (the marker /data/.factory-reset, which only root can write) or when `cargo xtask deploy
//! --wipe-data` asked for it.
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use taunus_system::datamount::{self, Before, PERSISTENT, PRIVATE};
use taunus_system::{log, log_failure, mount, mountpoint, run, umount};

const TAG: &str = "taunus-datamount";
const NOATIME: libc::c_ulong = libc::MS_NOATIME;

fn fail(msg: &str) -> ! {
    log(TAG, msg);
    std::process::exit(1)
}

fn format(dev: &str, label: &str) {
    log(TAG, &format!("formatting {dev} as {label}"));
    if !run(&["mkfs.ext4", "-q", "-F", "-L", label, dev]) {
        fail(&format!("formatting {dev} failed"));
    }
}

fn mount_data(dev: &str) {
    if let Err(e) = mount(Some(dev), "/data", Some("ext4"), NOATIME, None) {
        fail(&format!("mount {dev}: {e}"));
    }
}

/// Root's only.
fn make_private(dir: &Path) {
    let mode = std::fs::Permissions::from_mode(0o700);
    log_failure(TAG, &dir.to_string_lossy(), std::fs::set_permissions(dir, mode));
}

/// The user partition at /data, formatted first when datamount's rules say so. Returns its device.
fn mount_user_partition(s: &taunus_device::Storage) -> String {
    let firstboot = Path::new("/etc/.firstboot").exists();
    let dev = taunus_system::block::partition(s, &s.userdata)
        .unwrap_or_else(|| fail(&format!("no {} partition on {}", s.userdata, s.disk)));
    let dev_s = dev.to_string_lossy().into_owned();
    let has_fs = taunus_system::block::ext4_label(&dev).as_deref() == Some(s.data_label.as_str());
    match datamount::before_mount(has_fs, firstboot) {
        Before::Mount => {}
        Before::Format => format(&dev_s, &s.data_label),
        Before::Refuse => fail(&format!(
            "{dev_s} has no {} filesystem, not formatting outside first boot",
            s.data_label
        )),
    }

    let _ = std::fs::create_dir_all("/data");
    if !mountpoint(Path::new("/data")) {
        mount_data(&dev_s);
    }

    // nothing has started yet, so nothing holds /data open
    let reset = Path::new("/data/.factory-reset").exists();
    let wipe = Path::new("/data/update/wipe-data").exists();
    if let Some(why) = datamount::reformat(reset, wipe, firstboot) {
        log(TAG, why);
        if let Err(e) = umount("/data") {
            fail(&format!("umount /data: {e}"));
        }
        format(&dev_s, &s.data_label);
        mount_data(&dev_s);
    }
    dev_s
}

/// Bind the persistent directories over the system's.
fn bind_persistent() {
    // first use of each dir: seed it from the system image's copy
    for d in PERSISTENT {
        let data = Path::new("/data").join(d);
        let sys = Path::new("/").join(d);
        if !data.is_dir() {
            let _ = std::fs::create_dir_all(&data);
            if sys.is_dir() {
                run(&[
                    "cp",
                    "-a",
                    &format!("{}/.", sys.display()),
                    &format!("{}/", data.display()),
                ]);
            }
        }
        let _ = std::fs::create_dir_all(&sys);
        if !mountpoint(&sys) {
            if let Err(e) = mount(
                Some(&data.to_string_lossy()),
                &sys.to_string_lossy(),
                None,
                libc::MS_BIND,
                None,
            ) {
                log(TAG, &format!("bind {}: {e}", sys.display()));
            }
        }
    }
    for d in PRIVATE {
        make_private(&Path::new("/data").join(d));
    }
}

/// User data under the project's old name (taunix).
fn migrate_old_names() {
    let homes = std::fs::read_dir("/home")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .chain([Path::new("/root").to_path_buf()]);
    for home in homes {
        let migrate = || taunus_system::rename::migrate_home(&home);
        match taunus_system::owner::as_owner(&home, migrate) {
            Ok(done) => done.iter().for_each(|line| log(TAG, line)),
            Err(e) => log(TAG, &format!("{}: {e}", home.display())),
        }
    }
}

/// The session user's home is gone after a factory reset (on a first boot taunus-firstboot makes
/// it).
fn restore_session_home() {
    let user = taunus_system::SESSION_USER;
    if let Some((_, _, home)) = taunus_system::user(user) {
        if !Path::new(&home).is_dir() {
            log(TAG, &format!("creating {home}"));
            run(&["install", "-d", "-o", user, "-g", user, &home, &format!("{home}/.config")]);
            run(&[
                "install",
                "-m",
                "644",
                "-o",
                user,
                "-g",
                user,
                "/usr/local/share/taunus/profile",
                &format!("{home}/.profile"),
            ]);
        }
    }
}

/// ssh host keys (debug builds): keep the existing identity, else create one.
fn ssh_host_keys() {
    if !Path::new("/usr/bin/ssh-keygen").exists() {
        return;
    }
    let _ = std::fs::create_dir_all("/data/ssh");
    make_private(Path::new("/data/ssh"));
    for t in ["ed25519", "ecdsa", "rsa"] {
        let k = format!("/data/ssh/ssh_host_{t}_key");
        if std::fs::metadata(&k).is_ok_and(|m| m.len() > 0) {
            continue;
        }
        let etc = format!("/etc/ssh/ssh_host_{t}_key");
        if std::fs::metadata(&etc).is_ok_and(|m| m.len() > 0) {
            run(&["cp", "-a", &etc, &format!("{etc}.pub"), "/data/ssh/"]);
        } else {
            run(&["ssh-keygen", "-q", "-N", "", "-t", t, "-f", &k]);
        }
    }
}

fn main() {
    let p = taunus_system::profile(TAG);
    let dev_s = mount_user_partition(&p.storage);
    bind_persistent();
    migrate_old_names();
    restore_session_home();
    ssh_host_keys();
    // what cargo xtask deploy pushed (the system image is ~800 MB) is not needed after the restart
    let _ = std::fs::remove_dir_all("/data/update");
    log(TAG, &format!("/data on {dev_s} ready"));
}
