//! status, system.*, update.*, developer.*.
use crate::methods::{ok, params, shell};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;
use taunus_companion_proto::api::{Computer, ComputerKey, Computers, Open, Status, UpdateState};
use taunus_companion_proto::Error;
use taunus_core::settings::Settings;
use taunus_core::{authd, tdt};
use taunus_system::update;

/// (free, total) bytes of the file system `at` is on.
fn space(at: &std::path::Path) -> Option<(u64, u64)> {
    let path = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: a NUL-terminated path and a struct to fill
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some((s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
}

pub fn free_space(at: &std::path::Path) -> Option<u64> {
    space(at).map(|s| s.0)
}

fn status() -> Status {
    let profile = taunus_device::get().ok();
    let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
    let (storage_free, storage_total) = space(home.as_ref()).unwrap_or_default();
    Status {
        name: crate::look::info().name,
        model: profile.map(|p| p.name.clone()).unwrap_or_default(),
        build: std::fs::read_to_string("/etc/taunus-build")
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        addresses: taunus_companion_ipc::addresses(),
        storage_free,
        storage_total,
        wifi: crate::net::wifi_state().connected,
        passcode: matches!(authd::status(), Ok(authd::Status::Set { .. })),
        developer: Settings::load().developer(),
    }
}

/// What taunus-updated says, in the protocol's words.
fn update_of(s: &update::Status) -> UpdateState {
    use update::Phase;
    let phase = match s.phase {
        Phase::Idle | Phase::UpToDate => "idle",
        Phase::Checking => "checking",
        Phase::Available => "ready",
        Phase::Downloading | Phase::Verifying => "downloading",
        Phase::Installing => "installing",
        Phase::Error => "error",
    };
    UpdateState {
        phase: phase.into(),
        version: (!s.version.is_empty() && phase != "idle").then(|| s.version.clone()),
        percent: (s.phase == Phase::Downloading).then_some(s.percent),
        error: (s.phase == Phase::Error).then(|| s.error.clone()),
    }
}

pub fn update(command: &str) -> Result<UpdateState, Error> {
    let down = |_| Error::failed("the update service is not running");
    let mut s = UnixStream::connect(update::SOCKET).map_err(down)?;
    s.set_read_timeout(Some(Duration::from_secs(5))).map_err(down)?;
    writeln!(s, "{command}").map_err(down)?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(down)?;
    let status: update::Status =
        serde_json::from_str(&line).map_err(|e| Error::failed(e.to_string()))?;
    Ok(update_of(&status))
}

/// Start an app as the shell does (on the sandboxed Wayland socket, if it is there).
fn start(program: &str, arg: &std::ffi::OsStr) -> Result<(), Error> {
    let mut c = std::process::Command::new(program);
    c.arg(arg).stdin(std::process::Stdio::null());
    let sandbox = taunus_core::paths::runtime_dir().join("taunus-apps.sock");
    if sandbox.exists() {
        c.env("WAYLAND_DISPLAY", sandbox);
    }
    let mut child = c.spawn().map_err(|e| Error::failed(format!("{program}: {e}")))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn open(o: Open) -> Result<Value, Error> {
    match (o.url, o.path) {
        (Some(url), None) => {
            let web = url.starts_with("https://") || url.starts_with("http://");
            if !web || url.len() > 4096 || url.chars().any(char::is_control) {
                return Err(Error::invalid("only web addresses"));
            }
            start("taunus-browser", url.as_ref())?;
        }
        (None, Some(path)) => {
            let full = crate::files::readable(&crate::files::root()?, &path)?;
            let folder = if full.is_dir() {
                full.clone()
            } else {
                full.parent().map(PathBuf::from).unwrap_or_default()
            };
            start("taunus-files", folder.as_os_str())?;
        }
        _ => return Err(Error::invalid("a url or a path")),
    }
    Ok(json!({}))
}

/// Run `program` to its end; what went wrong, if it did.
fn run(program: &str) -> Result<(), String> {
    match std::process::Command::new(program).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{program}: {s}")),
        Err(e) => Err(format!("{program}: {e}")),
    }
}

/// The answer goes out before the device goes down.
fn power(program: &'static str) -> Result<Value, Error> {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        // the phone has its answer already: only the log can say it failed
        if let Err(e) = run(program) {
            eprintln!("taunus-companiond: {e}");
        }
    });
    Ok(json!({}))
}

pub fn call(method: &str, p: Value) -> Result<Value, Error> {
    match method {
        "status" => ok(status()),
        "system.screen_off" => shell("screenoff"),
        // /usr/local/bin asks taunus-hwd (only root may signal init)
        "system.restart" => power("/usr/local/bin/reboot"),
        "system.poweroff" => power("/usr/local/bin/poweroff"),
        "system.new_wallpaper" => shell("wallpaper new"),
        "system.keyboard" => shell("kbd toggle"),
        "system.run_setup" => {
            let mut child = std::process::Command::new("/usr/local/bin/taunus-setup")
                .arg("--all")
                .spawn()
                .map_err(|e| Error::failed(e.to_string()))?;
            std::thread::spawn(move || child.wait());
            Ok(json!({}))
        }
        "system.open" => open(params(p)?),
        "update.status" => ok(update("status")?),
        "update.check" => ok(update("check")?),
        "update.install" => ok(update("install")?),
        "developer.computers" => ok(Computers {
            computers: tdt::keys().into_iter().map(|(key, name)| Computer { key, name }).collect(),
        }),
        "developer.remove_computer" => {
            let which: ComputerKey = params(p)?;
            let keys: Vec<_> = tdt::keys().into_iter().filter(|(k, _)| *k != which.key).collect();
            tdt::save_keys(&keys).map_err(|e| Error::failed(e.to_string()))?;
            // rooted debugging follows the allowed computers
            shell("developer root refresh")
        }
        _ => Err(Error::unsupported("not on this device")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_power_command_is_reported() {
        assert!(run("true").is_ok());
        assert!(run("false").is_err_and(|e| e.starts_with("false: ")));
        assert!(run("/nonexistent").is_err_and(|e| e.starts_with("/nonexistent: ")));
    }

    #[test]
    fn open_takes_web_addresses_only() {
        for url in ["file:///etc/passwd", "javascript:alert(1)", "--help"] {
            assert!(open(Open { url: Some(url.into()), path: None }).is_err(), "{url}");
        }
        assert!(open(Open::default()).is_err());
    }
}
