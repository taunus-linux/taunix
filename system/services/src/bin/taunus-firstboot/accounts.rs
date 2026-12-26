//! root, the session user and the users of the services that run as their own.
use std::path::Path;
use taunus_core::paths::write_atomic;
use taunus_system::owner::as_owner;
use taunus_system::{log_failure, run};

/// A system user without a home or shell, in its own group.
fn add_service_user(name: &str) {
    run(&["addgroup", "-S", name]);
    let user =
        ["adduser", "-S", "-D", "-H", "-h", "/var/empty", "-s", "/sbin/nologin", "-G", name, name];
    run(&user);
}

/// root has no password (release: no way in at all; debug builds: ssh key + USB serial), the
/// session user runs the UI.
pub fn set_up(user: &str, home: &str) {
    // No root password, but not "locked": OpenSSH rejects even key logins for a '!' account.
    run(&["sed", "-i", "s|^root:[^:]*:|root:*:|", "/etc/shadow"]);
    // /home is persistent (/data): keep an existing home, uid 1000 matches it
    if Path::new(home).is_dir() {
        run(&["adduser", "-D", "-H", "-u", "1000", "-s", "/bin/sh", user]);
    } else {
        run(&["adduser", "-D", "-u", "1000", "-s", "/bin/sh", user]);
    }
    run(&["chown", "-R", &format!("{user}:{user}"), home]);
    // no "input": the hardware keys come through taunus-hwd. Create the groups
    // first: minimal images may lack them (the tab's render group did).
    for g in ["video", "audio", "seat", "render"] {
        run(&["addgroup", "-S", g]);
        run(&["addgroup", user, g]);
    }
    // taunus-pinpad (the passcode window, started by taunus-authd) runs as its own user
    add_service_user("taunus-pin");
    // taunus-linkd (the companion app's link) runs as its own user
    add_service_user("taunus-link");
    let written = as_owner(Path::new(home), || write_profile(Path::new(home))).and_then(|r| r);
    log_failure("taunus-firstboot", home, written);
}

/// The login profile and the config folder. A kept home can hold links: see `as_owner`.
fn write_profile(home: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(home.join(".config"))?;
    let profile = std::fs::read("/usr/local/share/taunus/profile")?;
    write_atomic(&home.join(".profile"), &profile, Some(0o644))
}
