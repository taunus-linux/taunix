//! Sanity-check a built image without booting it (debugfs reads the ext4 file).
use crate::config::Config;
use crate::programs::is_static;
use crate::run::{say, Result};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const PRESENT: &str = "
    /init /usr/local/sbin/taunus-firstboot /usr/local/sbin/taunus-datamount /usr/local/sbin/taunus-usb
    /usr/local/sbin/taunus-flash /usr/local/sbin/taunus-hwd /usr/local/sbin/resolvconf /usr/local/bin/poweroff
    /usr/local/bin/reboot /usr/local/bin/taunus-shell /usr/local/bin/taunus-settings /usr/local/bin/taunus-setup
    /usr/local/bin/taunus-chat /usr/local/bin/taunus-voice /usr/share/taunus/voice/hey_jarvis_v0.1.onnx
    /usr/local/share/applications/taunus-chat.desktop /usr/bin/llama-server /usr/local/bin/tdtd /etc/.firstboot
    /etc/taunus-build /etc/inittab /etc/fstab /usr/share/taunus/device.toml /etc/xdg/labwc/rc.xml /sbin/init
    /usr/bin/labwc /usr/bin/amixer /lib/apk/db/scripts.tar.gz /etc/wireplumber/wireplumber.conf.d/10-taunus.conf
    /usr/share/alsa/ucm2/ucm.conf /usr/local/share/taunus/os-release /etc/init.d/taunus-hwd /etc/init.d/tdtd-root
    /etc/init.d/taunus-keyd /usr/local/sbin/taunus-keyd /etc/init.d/taunus-authd /usr/local/sbin/taunus-authd
    /etc/init.d/taunus-splash /usr/local/sbin/taunus-splash /usr/local/bin/taunus-webview /usr/bin/pipewire
    /usr/bin/wireplumber /usr/lib/spa-0.2/bluez5/libspa-bluez5.so /etc/bluetooth/main.conf
    /usr/local/bin/taunus-castd /usr/local/bin/taunus-servicesd /usr/local/bin/taunus-skillsd /usr/share/taunus/skill-key.pub /usr/bin/shairport-sync /usr/local/sbin/taunus-updated /etc/init.d/taunus-updated
    /usr/lib/libtaunus_ui.so /usr/share/taunus/theme/slint/index.slint /usr/lib/ruby/site_ruby/taunus/ui.rb /usr/bin/ruby
    /usr/share/taunus/update-key.pub /usr/lib/taunus/spa-ldac/bluez5/libspa-codec-bluez5-ldac.so
    /usr/lib/taunus/spa-ldac/libldacBT_dec.so.1 /usr/local/bin/taunus-files /usr/local/bin/taunus-filechooser
    /usr/local/share/applications/taunus-files.desktop /usr/local/bin/ldropd /usr/local/bin/ldrop
    /etc/xdg/ldrop/config.toml /etc/machine-info /usr/local/sbin/taunus-linkd /usr/local/sbin/taunus-pinpad /etc/init.d/taunus-linkd
    /etc/dbus-1/system.d/taunus-link.conf /usr/local/bin/taunus-companiond";

const EXECUTABLE: &str = "
    /init /usr/local/sbin/taunus-firstboot /usr/local/sbin/taunus-datamount /usr/local/sbin/taunus-usb
    /usr/local/sbin/taunus-flash /usr/local/sbin/taunus-hwd /usr/local/sbin/resolvconf /usr/local/bin/poweroff
    /usr/local/bin/reboot";

/// the shell scripts the system services replaced, doas, Flatpak, macropad, the fixed audio nodes
const GONE: &str = "
    /usr/local/sbin/firstboot /usr/local/sbin/data-mount /usr/local/sbin/usb-gadget /usr/local/sbin/taunus-audio
    /usr/local/sbin/taunus-factory-reset /etc/init.d/taunus-audio /etc/pipewire/pipewire.conf.d/10-taunus-speaker.conf
    /etc/pipewire/pipewire.conf.d/11-taunus-mic.conf /etc/doas.d /usr/bin/doas /usr/bin/flatpak /usr/bin/bazaar
    /usr/local/share/taunus/flathub.flatpakrepo /opt/macropad /usr/local/bin/macropad
    /usr/local/share/applications/macropad.desktop";

/// the ways in of debug builds, and their tools (packages.txt @debug, debug-only apps)
const DEBUG_ONLY: &str = "
    /root/.ssh/authorized_keys /usr/sbin/sshd /etc/init.d/tdtd /bin/bbsuid /usr/local/bin/taunus-gallery
    /usr/local/share/applications/taunus-gallery.desktop /usr/libexec/libinput/libinput-debug-events /usr/bin/evtest
    /usr/bin/wayland-info /usr/bin/fastfetch /usr/bin/wlr-randr /usr/bin/firefox
    /usr/bin/spotifyd";

/// the programs that act on the build type carry it (taunus_core::build_type, tdtd)
const TYPED: &str = "/usr/local/sbin/taunus-authd /usr/local/bin/taunus-shell /usr/local/bin/taunus-settings /usr/local/bin/tdtd /usr/local/sbin/taunus-linkd";

/// The setuid/setgid files a release image may carry: first boot clears their bits (taunus-firstboot, NO_SETUID),
/// so a new one fails the check until it is justified or added to both lists.
const SETUID: &str = "/usr/libexec/dbus-daemon-launch-helper /usr/sbin/unix_chkpwd /usr/bin/wall";

/// Every setuid or setgid file below `root`, as a path on the device; a directory that cannot be read is listed too.
fn setuid(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let name = |p: &Path| format!("/{}", p.strip_prefix(root).unwrap_or(p).display());
    let Ok(entries) = std::fs::read_dir(dir) else {
        out.push(format!("{} (unreadable)", name(dir)));
        return;
    };
    for e in entries.flatten() {
        match e.metadata() {
            Ok(m) if m.is_dir() => setuid(&e.path(), root, out),
            Ok(m) if m.is_file() && m.mode() & 0o6000 != 0 => out.push(name(&e.path())),
            _ => {}
        }
    }
}

struct Image(PathBuf);

impl Image {
    /// debugfs says nothing useful in its exit status: its output counts
    fn ask(&self, request: &str) -> String {
        let o = Command::new("debugfs").arg("-R").arg(request).arg(&self.0).output();
        o.map_or_else(|_| String::new(), |o| String::from_utf8_lossy(&o.stdout).into_owned())
    }

    fn has(&self, path: &str) -> bool {
        self.ask(&format!("stat {path}")).lines().any(|l| l.starts_with("Inode:"))
    }

    fn dump(&self, path: &str, to: &Path) -> Vec<u8> {
        let _ = std::fs::remove_file(to);
        self.ask(&format!("dump {path} {}", to.display()));
        std::fs::read(to).unwrap_or_default()
    }
}

/// "Mode:  0755": everything for the owner, read and execute for others
fn executable(stat: &str) -> bool {
    let Some(mode) = stat.split("Mode:").nth(1).and_then(|s| s.split_whitespace().next()) else {
        return false;
    };
    let d: Vec<char> = mode.trim_start_matches('0').chars().collect();
    d.len() == 3 && d[0] == '7' && d[2] == '5'
}

/// Every file below `dir`, relative to it.
fn files(dir: &Path, below: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => files(&e.path(), below, out),
            Ok(t) if t.is_file() => out.extend(
                e.path().strip_prefix(below).ok().map(|p| p.to_string_lossy().into_owned()),
            ),
            _ => {}
        }
    }
}

fn contains(data: &[u8], what: &str) -> bool {
    data.windows(what.len()).any(|w| w == what.as_bytes())
}

pub fn image(c: &Config) -> Result<()> {
    let path = c.rootfs("img");
    if !path.is_file() {
        return Err(format!("no {} (run cargo xtask rootfs)", path.display()));
    }
    say(&format!("check {}", path.display()));
    let img = Image(path);
    let tmp = c.base.join("xtask-check.tmp");
    let kind = c.build_type();
    let mut bad: Vec<String> = Vec::new();
    for f in PRESENT.split_whitespace().filter(|f| !img.has(f)) {
        bad.push(format!("MISSING {f}"));
    }
    for f in EXECUTABLE.split_whitespace().filter(|f| !executable(&img.ask(&format!("stat {f}")))) {
        bad.push(format!("NOT EXECUTABLE {f}"));
    }
    // the device: its profile and every file of its overlay
    let id = format!("id = \"{}\"", c.device);
    if !img.ask("cat /usr/share/taunus/device.toml").lines().any(|l| l == id) {
        bad.push(format!("/usr/share/taunus/device.toml is not the profile of {}", c.device));
    }
    let mut own = Vec::new();
    for d in c.device_dirs() {
        let overlay = d.join("overlay");
        files(&overlay, &overlay, &mut own);
    }
    for f in own.iter().filter(|f| !img.has(&format!("/{f}"))) {
        bad.push(format!("MISSING /{f} ({} overlay)", c.device));
    }
    // the second phase of an update runs while / is overwritten: nothing may come from there
    if img.dump("/usr/local/sbin/taunus-flash", &tmp).is_empty()
        || !is_static(&tmp).unwrap_or(false)
    {
        bad.push("taunus-flash is not static".into());
    }
    for f in GONE.split_whitespace().filter(|f| img.has(f)) {
        bad.push(format!("{f} must be gone"));
    }
    if let Some(e) = crate::ldac::check(&img.ask("cat /lib/apk/db/installed")) {
        bad.push(e);
    }
    if !img.ask("ls /var/cache/apk").contains(".apk") {
        bad.push("package cache empty (first-boot apk fix needs it)".into());
    }
    for f in DEBUG_ONLY.split_whitespace() {
        match (c.debug, img.has(f)) {
            (true, false) => bad.push(format!("MISSING {f} (debug build)")),
            (false, true) => bad.push(format!("{f} must not be in a release build")),
            _ => {}
        }
    }
    if !c.debug && img.has("/etc/ssh/sshd_config.d") {
        bad.push("/etc/ssh/sshd_config.d must not be in a release build".into());
    }
    let console = img
        .ask("cat /etc/inittab")
        .lines()
        .any(|l| l.starts_with("ttyGS0:") && l.contains("--autologin root"));
    if console != c.debug {
        bad.push(format!(
            "{} root login on ttyGS0 in a {kind} build",
            if console { "a" } else { "no" }
        ));
    }
    let other = if c.debug { "release" } else { "debug" };
    for f in TYPED.split_whitespace() {
        let data = img.dump(f, &tmp);
        if !contains(&data, &format!("taunus-build-type={kind}"))
            || contains(&data, &format!("taunus-build-type={other}"))
        {
            bad.push(format!("{f} is not a {kind} build"));
        }
    }
    // system keys reach the shell; labwc's defaults (Alt-F4, amixer volume, …) stay out
    let rc = img.ask("cat /etc/xdg/labwc/rc.xml");
    if rc.contains("<default") {
        bad.push("/etc/xdg/labwc/rc.xml keeps labwc's default keybinds".into());
    }
    if !rc.contains("taunus-shell --key home") {
        bad.push("/etc/xdg/labwc/rc.xml does not bind the Home key".into());
    }
    // taunus-linkd: its own user, and a data directory nobody else reads
    let link = img.ask("cat /etc/init.d/taunus-linkd");
    for line in [
        "command_user=taunus-link:taunus-link",
        "checkpath -d -o taunus-link:taunus-link -m 0700 /data/link",
    ] {
        if !link.contains(line) {
            bad.push(format!("/etc/init.d/taunus-linkd: no `{line}`"));
        }
    }
    if !c.debug {
        // the tree the image was made from
        let root = c.base.join("rootfs-build/root");
        let mut found = Vec::new();
        setuid(&root, &root, &mut found);
        for f in found.iter().filter(|f| !SETUID.split_whitespace().any(|s| s == f.as_str())) {
            bad.push(format!("setuid/setgid and not on the list: {f}"));
        }
    }
    if img.ask("cat /etc/taunus-build").trim().ends_with("-debug") != c.debug {
        bad.push(format!("/etc/taunus-build is not a {kind} build id"));
    }
    let _ = std::fs::remove_file(&tmp);
    for b in &bad {
        eprintln!("  {b}");
    }
    if !bad.is_empty() {
        return Err("image check failed".into());
    }
    eprintln!("  ok");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_setuid_files() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("xtask-setuid-{}", std::process::id()));
        std::fs::create_dir_all(d.join("usr/bin")).unwrap();
        for (f, mode) in [("usr/bin/su", 0o4755), ("usr/bin/wall", 0o2755), ("usr/bin/ls", 0o755)] {
            std::fs::write(d.join(f), "").unwrap();
            std::fs::set_permissions(d.join(f), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let mut found = Vec::new();
        setuid(&d, &d, &mut found);
        found.sort();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(found, ["/usr/bin/su", "/usr/bin/wall"]);
    }

    #[test]
    fn modes() {
        let stat = |m: &str| format!("Inode: 12   Type: regular    Mode:  {m}   Flags: 0x80000");
        assert!(executable(&stat("0755")) && executable(&stat("0775")));
        assert!(
            !executable(&stat("0644"))
                && !executable(&stat("0700"))
                && !executable("File not found")
        );
    }
}
