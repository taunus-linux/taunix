//! taunus-authd: signs proofs that the user entered the right passcode, and decides rooted
//! debugging. Runs as root; its signing key and its own copy of the passcode (in /data/keys/authd,
//! root only) are out of reach of the user's programs, so nobody else can make a proof or turn
//! rooted debugging on.
//!
//! Serving (`taunus-authd`) on /run/taunus-authd.sock, one request per connection, answered only
//! for the shell (/proc/PID/exe is taunus-shell, non-dumpable, untraced, only trusted code mapped)
//! and Settings (the same checks). The service says `ready` once the caller is checked; the request
//! must come after that, from that process (verify::request). It is the only holder of the
//! passcode:
//!   status                         shell, Settings: `none` or `set LENGTH WAIT`
//!   check CODE                     shell, Settings: `ok` when it is the passcode (lock screen, app
//!                                  lock)
//!   attest PURPOSE NONCE CODE      shell: a signed token when the code is right (see
//!                                  taunus_core::attest)
//!   passcode open on|change|off    shell, Settings: open the passcode window (window.rs): `ok`,
//!                                  `busy`, `refused`
//!   passcode open on               linkd, for the phone that sets up a new device (the device has
//!                                  no passcode yet)
//!   passcode key 0-9|back|ok       linkd: that key of the phone's, in the open window (`closed`
//!                                  when there is none)
//!   passcode state                 shell, Settings, linkd: `open` while the window is, else `idle`
//!   passcode close                 shell, Settings, linkd: close the window (nothing is changed)
//! The passcode itself is only set, changed or removed from that window (taunus-pinpad, its own
//! user, input read from the grabbed touchscreen and remote), which talks to authd on a socket
//! pair: `status`, `check CODE` and
//!   passcode OLD|- NEW|-           window: set / change / remove the passcode (the old one when
//!                                  one is set)
//!   rootdebug on CODE|- KEY...     shell: rooted debugging for these computers (release: one, with
//!                                  the passcode)
//!   rootdebug off|keep|status      shell: off; debug builds: keep it after a restart; on / off /
//!                                  pending
//!   factory-reset CODE|-           shell: erase the user partition at the next start and restart
//!                                  now (`-` only when no passcode is set); the marker is for
//!                                  taunus-datamount
//! Answers: a token or `ok`, or `wrong`, `wait SECONDS`, `short`, `nopasscode`, `refused`. Wrong
//! codes make the service wait longer and longer (guard.rs), also across restarts. It starts and
//! stops tdtd --root (OpenRC service tdtd-root) itself and writes what that reads
//! (taunus_core::rootdebug).
//!
//! For programs and scripts (any user):
//!   taunus-authd pubkey                      the public key (hex)
//!   taunus-authd request PURPOSE             asks the user (the shell shows the passcode screen),
//!                                            checks and prints the token
//!   taunus-authd verify TOKEN PURPOSE NONCE  checks a token (exit status 0 = valid)
#[path = "authd/config.rs"]
mod config;
#[path = "authd/effects.rs"]
mod effects;
#[path = "authd/requests.rs"]
mod requests;

use config::{parse_args, Conf};
use ed25519_dalek::SigningKey;
use effects::{close_window, open_window, root_service, serve_window};
#[cfg(test)]
use requests::sign_for;
use requests::{handle, Act, Peer};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};
use taunus_core::attest;
#[cfg(test)]
use taunus_core::passcode;
use taunus_core::rootdebug;
use taunus_keyd::guard::{other, Guard, Refusal};
use taunus_keyd::verify::{self, verify};
#[cfg(test)]
use taunus_keyd::window;
use taunus_keyd::window::Window;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("pubkey") => match attest::public_key() {
            Ok(k) => println!("{}", hex::encode(k)),
            Err(e) => fail(&e),
        },
        Some("request") => {
            let purpose = a.get(1).map(String::as_str).unwrap_or("");
            let nonce = attest::new_nonce();
            match attest::request(purpose, &nonce)
                .and_then(|t| attest::verify(&t, purpose, &nonce).map(|_| t))
            {
                Ok(t) => println!("{t}"),
                Err(e) => fail(&e),
            }
        }
        Some("verify") if a.len() == 4 => match attest::verify(&a[1], &a[2], &a[3]) {
            Ok(p) => println!("valid: user {} for {}, until {}", p.uid, p.purpose, p.expires),
            Err(e) => fail(&e),
        },
        _ => {
            let c = parse_args(&a);
            if let Err(e) = serve(&c) {
                fail(&e.to_string());
            }
        }
    }
}

fn fail(e: &str) -> ! {
    eprintln!("taunus-authd: {e}");
    std::process::exit(1)
}

/// The signing key, made on first start.
fn signing_key(dir: &Path) -> std::io::Result<SigningKey> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let p = dir.join("seed");
    if let Ok(b) = std::fs::read(&p) {
        if let Ok(s) = <[u8; 32]>::try_from(b.as_slice()) {
            return Ok(SigningKey::from_bytes(&s));
        }
    }
    let mut seed = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
    let tmp = dir.join(".seed.tmp");
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&seed)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &p)?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Wait up to `ms` for a connection or a line from the window (so a running out rooted debugging is
/// noticed without either): (connection, window).
fn readable(l: &UnixListener, window: Option<&Window>, ms: i32) -> (bool, bool) {
    let mut p = [
        libc::pollfd { fd: l.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: window.map_or(-1, Window::fd), events: libc::POLLIN, revents: 0 },
    ];
    unsafe { libc::poll(p.as_mut_ptr(), 2, ms) };
    (p[0].revents & libc::POLLIN != 0, p[1].revents != 0)
}

fn guard(c: &Conf) -> Guard {
    Guard::new(c.dir.clone(), c.run.clone(), taunus_core::DEBUG_BUILD)
}

fn serve(c: &Conf) -> std::io::Result<()> {
    unsafe { libc::umask(0o077) };
    let key = signing_key(&c.dir)?;
    std::fs::write(&c.public, hex::encode(key.verifying_key().to_bytes()))?;
    std::fs::set_permissions(&c.public, std::fs::Permissions::from_mode(0o644))?;
    let g = guard(c);
    g.start();
    g.import(&c.passcode_dir);
    eprintln!("taunus-authd: {} build", taunus_core::build_type());
    let _ = std::fs::remove_file(&c.socket);
    let l = UnixListener::bind(&c.socket)?;
    // anyone may connect; only the shell and Settings are answered
    std::fs::set_permissions(&c.socket, std::fs::Permissions::from_mode(0o666))?;
    eprintln!("taunus-authd: serving on {}", c.socket.display());
    let mut win: Option<Window> = None;
    loop {
        if g.expire(rootdebug::boot_now()) {
            eprintln!("taunus-authd: rooted debugging ran out");
            root_service(&Act::Stop);
        }
        if win.as_ref().is_some_and(Window::expired) {
            close_window(c, &mut win);
        }
        let ms = win.as_ref().map_or(30_000, |w| w.left().as_millis().min(30_000) as i32);
        let (conn, from_window) = readable(&l, win.as_ref(), ms);
        if from_window {
            serve_window(c, &g, &key, &mut win);
        }
        if !conn {
            continue;
        }
        let Ok((mut s, _)) = l.accept() else { continue };
        s.set_write_timeout(Some(Duration::from_secs(2))).ok();
        let (reply, act) = match answer(c, &g, &key, &s) {
            Ok(r) => r,
            Err(Refusal::Other(e)) => {
                eprintln!("taunus-authd: refused: {e}");
                (Refusal::Other(e).reply(), Act::None)
            }
            Err(r) => (r.reply(), Act::None),
        };
        // the start before the answer: the shell says so when the root daemon did not start
        let reply = match &act {
            Act::Start if !root_service(&act) => {
                g.off();
                "failed".to_string()
            }
            Act::Open(kind) => open_window(c, &g, &mut win, kind),
            Act::State => (if win.is_some() { "open" } else { "idle" }).into(),
            Act::Close => {
                close_window(c, &mut win);
                "ok".into()
            }
            Act::Key(k) => {
                if win.as_mut().is_some_and(|w| w.key(k)) { "ok" } else { "closed" }.into()
            }
            _ => reply,
        };
        let _ = writeln!(s, "{reply}");
        drop(s);
        if act != Act::Start {
            root_service(&act);
        }
    }
}

fn answer(c: &Conf, g: &Guard, key: &SigningKey, s: &UnixStream) -> Result<(String, Act), Refusal> {
    // the whole request in 2 s: a slow caller cannot hold up everybody else
    let deadline = Instant::now() + Duration::from_secs(2);
    let (who, uid, line) = verify::request(s, 4096, deadline, |pid| match verify(pid, &c.shell) {
        Ok(()) => Ok(Peer::Shell),
        Err(e) => match verify(pid, &c.settings) {
            Ok(()) => Ok(Peer::Settings),
            Err(_) => match verify(pid, &c.link) {
                Ok(()) => Ok(Peer::Link),
                Err(_) => Err(format!("pid {pid}: {e}")),
            },
        },
    })
    .map_err(other)?;
    handle(c, g, key, who, uid, &line, attest::now())
}

#[cfg(test)]
#[path = "authd/tests.rs"]
mod tests;
