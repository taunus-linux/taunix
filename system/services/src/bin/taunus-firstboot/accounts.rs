//! root, the session user and the users of the services that run as their own.
use std::path::Path;
use taunus_system::run;

fn install_file(mode: &str, user: &str, src: &str, dst: &str) {
    run(&["install", "-m", mode, "-o", user, "-g", user, src, dst]);
}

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
    run(&["install", "-d", "-o", user, "-g", user, &format!("{home}/.config")]);
    install_file("644", user, "/usr/local/share/taunus/profile", &format!("{home}/.profile"));
}
