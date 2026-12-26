//! The socket: clients get the switches' state and every event, and may ask for power off, restart
//! or a refresh rate. Protocol: taunus_system::hwd.
use crate::{Hub, TAG};
use std::io::{BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;
use taunus_device::Profile;
use taunus_system::hwd::{may_power, read_request, Request, SOCKET};
use taunus_system::{log, log_failure, refresh};

fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    (r == 0).then_some(cred.uid)
}

/// Accept clients on SOCKET, tell them the state and take their requests.
pub fn serve(hub: Hub, profile: &'static Profile) {
    let _ = std::fs::remove_file(SOCKET);
    let l = match UnixListener::bind(SOCKET) {
        Ok(l) => l,
        Err(e) => {
            log(TAG, &format!("{SOCKET}: {e}"));
            std::process::exit(1)
        }
    };
    // anyone may listen; only root and the session user may power off (checked per request)
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::Permissions::from_mode(0o666);
    log_failure(TAG, SOCKET, std::fs::set_permissions(SOCKET, mode));
    let session = taunus_system::user(taunus_system::SESSION_USER).map(|u| u.0);
    for c in l.incoming().flatten() {
        let _ = c.set_write_timeout(Some(Duration::from_secs(1)));
        let Ok(w) = c.try_clone() else { continue };
        {
            let mut h = hub.lock().unwrap();
            if (&w).write_all(h.state.line().as_bytes()).is_err() {
                continue;
            }
            h.clients.push(w);
        }
        let uid = peer_uid(&c);
        let hub = hub.clone();
        std::thread::spawn(move || requests(c, uid, session, hub, profile));
    }
}

fn requests(
    c: UnixStream,
    uid: Option<u32>,
    session: Option<u32>,
    hub: Hub,
    profile: &'static Profile,
) {
    let mut lines = BufReader::new(&c);
    while let Some(line) = read_request(&mut lines) {
        let who = uid.unwrap_or(u32::MAX);
        let reply = match Request::parse(&line) {
            None => "error unknown request".to_string(),
            Some(_) if !uid.is_some_and(|u| may_power(u, session)) => "error not allowed".into(),
            Some(Request::Refresh(hz)) => {
                log(TAG, &format!("refresh {hz} (uid {who})"));
                set_refresh(profile, hz)
            }
            Some(Request::RebootRecovery) => {
                log(TAG, &format!("reboot recovery (uid {who})"));
                accept(&hub, &c);
                std::thread::sleep(Duration::from_millis(200));
                taunus_system::power::reboot_to("recovery");
            }
            Some(r) => {
                log(TAG, &format!("{} (uid {who})", r.word()));
                // the answer first
                accept(&hub, &c);
                run_power_program(r);
                continue;
            }
        };
        let _h = hub.lock().unwrap();
        if (&c).write_all(format!("{reply}\n").as_bytes()).is_err() {
            break;
        }
    }
}

/// The reply to `refresh`. Without the hub's lock: the kernel waits for frames, seconds at the
/// lowest rates.
fn set_refresh(profile: &Profile, hz: u32) -> String {
    match refresh::set(profile.display.refresh.as_ref(), hz) {
        Ok(()) => "ok".into(),
        Err(why) => {
            log(TAG, &why);
            format!("error {why}")
        }
    }
}

/// "ok", under the lock so it does not cut into an event line. A client that is gone does not
/// matter.
fn accept(hub: &Hub, mut c: &UnixStream) {
    let _h = hub.lock().unwrap();
    let _ = c.write_all(b"ok\n");
}

fn run_power_program(r: Request) {
    let ok = std::process::Command::new(format!("/sbin/{}", r.word()))
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        log(TAG, &format!("/sbin/{} failed", r.word()));
    }
}
