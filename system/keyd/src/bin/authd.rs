//! taunus-authd: signs proofs that the user entered the right passcode, and decides rooted debugging. Runs as root;
//! its signing key and its own copy of the passcode (in /data/keys/authd, root only) are out of reach of the user's
//! programs, so nobody else can make a proof or turn rooted debugging on.
//!
//! Serving (`taunus-authd`) on /run/taunus-authd.sock, one request per connection, answered only for the shell
//! (/proc/PID/exe is taunus-shell, non-dumpable, untraced, only trusted code mapped) and Settings (the same checks).
//! The service says `ready` once the caller is checked; the request must come after that, from that process
//! (verify::request). It is the only holder of the passcode:
//!   status                         shell, Settings: `none` or `set LENGTH WAIT`
//!   check CODE                     shell, Settings: `ok` when it is the passcode (lock screen, app lock)
//!   attest PURPOSE NONCE CODE      shell: a signed token when the code is right (see taunus_core::attest)
//!   passcode open on|change|off    shell, Settings: open the passcode window (window.rs): `ok`, `busy`, `refused`
//!   passcode open on               linkd, for the phone that sets up a new device (the device has no passcode yet)
//!   passcode key 0-9|back|ok       linkd: that key of the phone's, in the open window (`closed` when there is none)
//!   passcode state                 shell, Settings, linkd: `open` while the window is, else `idle`
//!   passcode close                 shell, Settings, linkd: close the window (nothing is changed)
//! The passcode itself is only set, changed or removed from that window (taunus-pinpad, its own user, input read
//! from the grabbed touchscreen and remote), which talks to authd on a socket pair: `status`, `check CODE` and
//!   passcode OLD|- NEW|-           window: set / change / remove the passcode (the old one when one is set)
//!   rootdebug on CODE|- KEY...     shell: rooted debugging for these computers (release: one, with the passcode)
//!   rootdebug off|keep|status      shell: off; debug builds: keep it after a restart; on / off / pending
//!   factory-reset CODE|-           shell: erase the user partition at the next start and restart now (`-` only when
//!                                  no passcode is set); the marker is for taunus-datamount
//! Answers: a token or `ok`, or `wrong`, `wait SECONDS`, `short`, `nopasscode`, `refused`. Wrong codes make the
//! service wait longer and longer (guard.rs), also across restarts. It starts and stops tdtd --root (OpenRC
//! service tdtd-root) itself and writes what that reads (taunus_core::rootdebug).
//!
//! For programs and scripts (any user):
//!   taunus-authd pubkey                      the public key (hex)
//!   taunus-authd request PURPOSE             asks the user (the shell shows the passcode screen), checks and prints the token
//!   taunus-authd verify TOKEN PURPOSE NONCE  checks a token (exit status 0 = valid)
use ed25519_dalek::{Signer, SigningKey};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use taunus_core::attest;
use taunus_core::passcode;
use taunus_core::rootdebug;
use taunus_keyd::guard::{other, Guard, Refusal};
use taunus_keyd::verify::{self, verify};
use taunus_keyd::window::{self, Closed, Window};

struct Conf {
    dir: PathBuf,
    socket: PathBuf,
    public: PathBuf,
    /// where older systems kept the passcode (imported once)
    passcode_dir: PathBuf,
    shell: PathBuf,
    settings: PathBuf,
    run: PathBuf,
    /// factory reset: taunus-datamount formats /data when this is there
    reset: PathBuf,
    window: window::Conf,
    /// taunus-linkd: it types the setup phone's keys into the window
    link: PathBuf,
    /// the shell's control socket (told when the passcode changed)
    shell_socket: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Peer {
    Shell,
    Settings,
    /// taunus-linkd, for the phone that sets up a new device: it opens the first-passcode window and feeds it keys
    Link,
    /// the passcode window authd started itself (its socket pair, not the service socket)
    Window,
}

/// What to do with tdtd --root after an answer.
#[derive(PartialEq, Debug)]
enum Act {
    None,
    Start,
    Stop,
    /// restart the device (factory reset)
    Reboot,
    /// open the passcode window of this kind
    Open(&'static str),
    /// say whether it is open
    State,
    /// close it
    Close,
    /// press this key in it (a digit, `back` or `ok`)
    Key(&'static str),
}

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
            let mut c = Conf {
                dir: "/data/keys/authd".into(),
                socket: attest::SERVICE_SOCKET.into(),
                public: attest::PUBLIC_KEY_FILE.into(),
                passcode_dir: "/home/pad/.config/taunus".into(),
                shell: "/usr/local/bin/taunus-shell".into(),
                settings: "/usr/local/bin/taunus-settings".into(),
                link: "/usr/local/sbin/taunus-linkd".into(),
                run: rootdebug::FILE.into(),
                reset: "/data/.factory-reset".into(),
                window: window::Conf::default(),
                shell_socket: "/run/user/1000/taunus-shell.sock".into(),
            };
            let mut i = 0;
            while i < a.len() {
                let v = a.get(i + 1).cloned().unwrap_or_default();
                match a[i].as_str() {
                    "--dir" => c.dir = v.into(),
                    "--socket" => c.socket = v.into(),
                    "--pub" => c.public = v.into(),
                    "--passcode-dir" => c.passcode_dir = v.into(),
                    "--shell" => c.shell = v.into(),
                    "--settings" => c.settings = v.into(),
                    "--link" => c.link = v.into(),
                    "--run" => c.run = v.into(),
                    "--reset-marker" => c.reset = v.into(),
                    x => {
                        eprintln!("taunus-authd: unknown argument {x}");
                        std::process::exit(2);
                    }
                }
                i += 2;
            }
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

fn guard(c: &Conf) -> Guard {
    Guard::new(c.dir.clone(), c.run.clone(), taunus_core::DEBUG_BUILD)
}

/// tdtd --root (OpenRC service tdtd-root, not in any runlevel). False when it failed.
fn root_service(act: &Act) -> bool {
    let verb = match act {
        Act::None | Act::Open(_) | Act::State | Act::Close | Act::Key(_) => return true,
        Act::Start => "start",
        Act::Stop => "stop",
        Act::Reboot => {
            unsafe { libc::sync() };
            if let Err(e) = std::process::Command::new("/sbin/reboot").status() {
                eprintln!("taunus-authd: reboot: {e}");
            }
            return true;
        }
    };
    match std::process::Command::new("/sbin/rc-service")
        .args(["tdtd-root", verb])
        .stdin(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => true,
        Ok(s) => {
            eprintln!("taunus-authd: tdtd-root {verb}: {s}");
            false
        }
        Err(e) => {
            eprintln!("taunus-authd: tdtd-root {verb}: {e}");
            false
        }
    }
}

/// Wait up to `ms` for a connection or a line from the window (so a running out rooted debugging is noticed
/// without either): (connection, window).
fn readable(l: &UnixListener, window: Option<&Window>, ms: i32) -> (bool, bool) {
    let mut p = [
        libc::pollfd { fd: l.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: window.map_or(-1, Window::fd), events: libc::POLLIN, revents: 0 },
    ];
    unsafe { libc::poll(p.as_mut_ptr(), 2, ms) };
    (p[0].revents & libc::POLLIN != 0, p[1].revents != 0)
}

/// The window sent a line, or closed the line (it is over).
fn serve_window(c: &Conf, g: &Guard, key: &SigningKey, win: &mut Option<Window>) {
    let Some(w) = win.as_mut() else { return };
    let Some(line) = w.line() else { return close_window(c, win) };
    let (reply, act) = match handle(c, g, key, Peer::Window, 0, &line, attest::now()) {
        Ok(r) => r,
        Err(Refusal::Other(e)) => {
            eprintln!("taunus-authd: window: refused: {e}");
            (Refusal::Other(e).reply(), Act::None)
        }
        Err(r) => (r.reply(), Act::None),
    };
    w.reply(&reply);
    root_service(&act);
}

fn close_window(c: &Conf, win: &mut Option<Window>) {
    if let Some(w) = win.take() {
        if w.close() == Closed::Changed {
            // the shell forgets what it knew of the passcode, and tells a phone that asked
            let _ = UnixStream::connect(&c.shell_socket)
                .and_then(|mut s| s.write_all(b"passcode-changed"));
        }
    }
}

fn open_window(c: &Conf, g: &Guard, win: &mut Option<Window>, kind: &str) -> String {
    if win.is_some() {
        return "busy".into();
    }
    // the kinds match what there is: the first passcode is set, a set one changed or removed
    if (kind == "on") == g.has_passcode() {
        return "refused".into();
    }
    let profile = taunus_device::get().ok();
    let touch = profile.and_then(|p| p.touch.as_ref()).map(|t| t.name.as_str());
    // taunus-hwd keeps these
    let hwd: Vec<&str> = profile
        .map(|p| p.keys.device.iter().chain(p.keys.ignore.iter()).map(String::as_str).collect())
        .unwrap_or_default();
    match Window::open(&c.window, kind, touch, &hwd) {
        Ok(w) => {
            eprintln!("taunus-authd: passcode window open ({kind})");
            *win = Some(w);
            "ok".into()
        }
        Err(e) => {
            eprintln!("taunus-authd: passcode window: {e}");
            "refused".into()
        }
    }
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

/// The keys a phone may press in the window.
const KEYS: [&str; 12] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "back", "ok"];

fn code_arg(v: &str) -> Option<&str> {
    (v != "-").then_some(v)
}

fn handle(
    c: &Conf,
    g: &Guard,
    key: &SigningKey,
    who: Peer,
    uid: u32,
    line: &str,
    now: u64,
) -> Result<(String, Act), Refusal> {
    let f: Vec<&str> = line.split(' ').collect();
    match (who, &f[..]) {
        (_, ["status"]) => {
            let st = match passcode::length_in(&g.dir) {
                Some(length) if g.has_passcode() => {
                    taunus_core::authd::Status::Set { length, wait: g.wait(now) }
                }
                _ if g.has_passcode() => {
                    taunus_core::authd::Status::Set { length: 0, wait: g.wait(now) }
                }
                _ => taunus_core::authd::Status::None,
            };
            Ok((st.render(), Act::None))
        }
        (_, ["check", code]) => g.check(code, now).map(|()| ("ok".into(), Act::None)),
        (Peer::Shell, ["attest", ..]) => sign_for(g, key, uid, line, now).map(|t| (t, Act::None)),
        (Peer::Shell | Peer::Settings, ["passcode", "open", kind @ ("on" | "change" | "off")]) => {
            let kind = ["on", "change", "off"].into_iter().find(|k| k == kind).unwrap_or("change");
            Ok(("ok".into(), Act::Open(kind)))
        }
        // a phone sets up a new device: only the first passcode, and only the digits it types go into the window
        (Peer::Link, ["passcode", "open", "on"]) => Ok(("ok".into(), Act::Open("on"))),
        (Peer::Link, ["passcode", "key", k]) => match KEYS.iter().find(|n| *n == k) {
            Some(k) => Ok(("ok".into(), Act::Key(k))),
            None => Err(Refusal::Other(format!("no such key: {k}"))),
        },
        (Peer::Shell | Peer::Settings | Peer::Link, ["passcode", "state"]) => {
            Ok(("idle".into(), Act::State))
        }
        // closing can set nothing: a program that moves on (Setup, the phone) may do it
        (Peer::Shell | Peer::Settings | Peer::Link, ["passcode", "close"]) => {
            Ok(("ok".into(), Act::Close))
        }
        (Peer::Window, ["passcode", old, new]) => {
            g.set_passcode(code_arg(old), code_arg(new), now)?;
            eprintln!("taunus-authd: passcode {}", if *new == "-" { "removed" } else { "set" });
            // release: without a passcode there is no rooted debugging
            let act = if *new == "-" && !g.debug { Act::Stop } else { Act::None };
            Ok(("ok".into(), act))
        }
        (Peer::Shell, ["rootdebug", "on", code, keys @ ..]) => {
            let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
            let a = g.on(code_arg(code), &keys, now, rootdebug::boot_now())?;
            eprintln!(
                "taunus-authd: rooted debugging on for {} computer(s){}",
                a.keys.len(),
                if a.expires > 0 { format!(", until {}", a.expires) } else { String::new() }
            );
            Ok(("ok".into(), Act::Start))
        }
        (Peer::Shell, ["rootdebug", "off"]) => {
            g.off();
            eprintln!("taunus-authd: rooted debugging off");
            Ok(("ok".into(), Act::Stop))
        }
        (Peer::Shell, ["rootdebug", "keep"]) => {
            g.keep()?;
            eprintln!("taunus-authd: rooted debugging kept after the restart");
            Ok(("ok".into(), Act::Start))
        }
        (Peer::Shell, ["rootdebug", "status"]) => {
            Ok((g.status(rootdebug::boot_now()).into(), Act::None))
        }
        (Peer::Shell, ["factory-reset", code]) => {
            match (g.has_passcode(), code_arg(code)) {
                (true, Some(code)) => g.check(code, now)?,
                (true, None) => return Err(Refusal::Wrong),
                (false, Some(_)) => return Err(Refusal::NoPasscode),
                (false, None) => {}
            }
            std::fs::write(&c.reset, "").map_err(other)?;
            eprintln!("taunus-authd: factory reset: erasing the user partition at the next start");
            Ok(("ok".into(), Act::Reboot))
        }
        _ => Err(other(format!("bad request from {who:?}"))),
    }
}

/// `attest PURPOSE NONCE CODE` from user `uid`.
fn sign_for(
    g: &Guard,
    key: &SigningKey,
    uid: u32,
    line: &str,
    now: u64,
) -> Result<String, Refusal> {
    let f: Vec<&str> = line.split(' ').collect();
    let ["attest", purpose, nonce, code] = f[..] else { return Err(other("bad request")) };
    if !attest::purpose_ok(purpose) || !attest::nonce_ok(nonce) {
        return Err(other("bad purpose or nonce"));
    }
    g.check(code, now)?;
    let issued = attest::now();
    let expires = issued + attest::LIFETIME;
    let sig = key.sign(attest::message(uid, purpose, nonce, issued, expires).as_bytes());
    Ok(attest::token(uid, purpose, nonce, issued, expires, &sig.to_bytes()))
}

#[cfg(test)]
#[path = "authd/tests.rs"]
mod tests;
