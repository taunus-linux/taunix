//! Control commands: the socket (`$XDG_RUNTIME_DIR/taunus-shell.sock`), the passcode-proof socket and the CLI.
use crate::*;

impl Shell {
    // ---- control commands (socket and CLI)
    pub fn command(&mut self, data: &str) -> String {
        let (cmd, arg) = data.split_once(' ').unwrap_or((data, ""));
        let arg = arg.trim();
        match cmd {
            "ping" => return "pong".into(),
            "state" => {
                let mut out =
                    format!("state {} under {}\n", self.nav.state.name(), self.nav.under.name());
                // tdtd (release builds) refuses commands while the device is locked
                out += &format!("lock {}\n", if self.lock.locked { "locked" } else { "unlocked" });
                for h in self.ordered() {
                    let t = &self.tops[&h];
                    out += &format!("window {} {:?} {:?}\n", t.app_id, t.states, t.title);
                }
                eprint!("taunus-shell: {out}");
                return out;
            }
            "sim" => {
                let (what, hold) = arg.split_once(' ').unwrap_or((arg, "0"));
                self.simulate(what, hold.parse().unwrap_or(0.0));
            }
            "settings" => {
                self.note_opener();
                self.open_settings(arg)
            }
            "textsize" => {
                if let Ok(n) = arg.parse::<usize>() {
                    self.apply_text_step(n);
                }
            }
            "hud" => {
                let ic = self.w.hud.global::<Icon>();
                match arg {
                    "volume" => {
                        self.hud_show(ic.get_volume_up(), &t!("overlays.volume"), "54%", Some(0.54))
                    }
                    "long" => self.hud_show(
                        ic.get_visibility_off(),
                        &t!("shell.mic-camera-off"),
                        &t!("shell.nothing-hear"),
                        None,
                    ),
                    _ => {
                        let s = t!("shell.stays-for", Settings::load().hud_seconds());
                        self.hud_show(ic.get_info(), &t!("shell.info-banner"), &s, None)
                    }
                }
            }
            "bar" => match arg {
                "on" | "off" => self.privacy_set_bar(arg == "on"),
                _ => self.privacy_set_side(arg),
            },
            "media" => self.media_test(arg),
            "animations" => self.apply_animations(arg != "off"),
            "font" => self.apply_font(),
            "nav" => self.set_nav_home_button(arg == "home"),
            "privacy" => {
                if arg == "toggle" {
                    let open = !self.privacy.open;
                    self.privacy_expand(open);
                } else {
                    self.privacy_set_sim(arg.strip_prefix("sim").unwrap_or(arg).trim());
                }
            }
            "lock" => self.lock_now(),
            "screenoff" => self.screen_off(),
            "sync" => self.sync_screen(arg),
            "power" => self.power_ask(arg),
            "ring" => self.ring_show(arg),
            "ring-end" => self.ring_hide(),
            "developer" => match arg {
                "ask" => {
                    if !Settings::load().developer() {
                        self.ask(overlays::Ask::Developer)
                    }
                }
                "off" => self.set_developer(false),
                "root ask" => self.developer_root_ask(),
                "root off" => Self::root_off(),
                "root refresh" => self.developer_root_refresh(),
                _ => {}
            },
            // the Setup app starts its last fade: the home screen's wallpaper is ready behind it
            "setup-ending" => self.w.home.set_setup_ending(true),
            "passcode-changed" => {
                self.pc.forget();
                self.flow_passcode_changed();
            }
            // Settings › About › Factory reset: an "are you sure", then the passcode (overlays.rs, applock.rs)
            "factory-reset" => self.factory_reset_begin(),
            "update" => self.ask(overlays::Ask::Update { wipe: arg == "wipe" }),
            "kbd" | "keyboard" => match arg {
                "show" => self.kbd_show(),
                "hide" => self.kbd_hide(),
                "toggle" => self.kbd_toggle(),
                _ => {}
            },
            "kstate" => {
                let s = self.kbd_state();
                eprintln!("taunus-shell: {s}");
                return s;
            }
            "ktouch" => {
                let a: Vec<&str> = arg.split_whitespace().collect();
                if let [kind, id, x, y] = a[..] {
                    let id: i32 = id
                        .parse()
                        .unwrap_or_else(|_| id.bytes().map(|b| b as i32).sum::<i32>() + 1000);
                    let (x, y) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                    let t = match kind {
                        "down" => Some(taunus_wl::Touch::Down { id, x, y }),
                        "move" => Some(taunus_wl::Touch::Move { id, x, y }),
                        "up" => {
                            self.kbd_touch(taunus_wl::Touch::Move { id, x, y });
                            Some(taunus_wl::Touch::Up { id })
                        }
                        _ => None,
                    };
                    if let Some(t) = t {
                        self.kbd_touch(t);
                    }
                }
            }
            "tdtauth" => {
                let (key, peer) = arg.split_once(' ').unwrap_or((arg, ""));
                self.tdt_auth_request(key, peer);
            }
            "fps" => self.w.home.set_show_fps(arg == "on"),
            "wallpaper" if arg == "new" => load_wallpaper(true),
            // Settings changed what the wallpaper is
            "wallpaper" if arg == "reload" => load_wallpaper(false),
            "open" => {
                self.note_opener();
                self.open_app_id(arg)
            }
            "key" => self.system_key(arg),
            "back" => self.back_key(),
            "vkey" => self.virtual_key(arg),
            "home" if !self.in_setup() => self.go_home(false),
            "recents" if !self.in_setup() => self.show_recents(),
            _ => {
                eprintln!("taunus-shell: unknown command {data:?}");
                return "unknown command\n".into();
            }
        }
        String::new()
    }
}

/// The control socket: one plain-text command per connection, the answer (if any) goes back.
pub fn listen() {
    let path = taunus_core::paths::control_socket();
    let _ = std::fs::remove_file(&path);
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-shell: control socket {}: {e}", path.display());
            return;
        }
    };
    std::thread::Builder::new()
        .name("taunus-control".into())
        .spawn(move || {
            use std::io::{Read, Write};
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { continue };
                // a client that connects and says nothing must not hold up the others
                let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buf = [0u8; 256];
                let mut n = 0;
                while n < buf.len() {
                    match conn.read(&mut buf[n..]) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => n += k,
                    }
                }
                let data = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                if data.is_empty() {
                    continue;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = slint::invoke_from_event_loop(move || {
                    let r = with(|sh| sh.command(&data)).unwrap_or_default();
                    let _ = tx.send(r);
                });
                if let Ok(reply) = rx.recv_timeout(Duration::from_secs(2)) {
                    let _ = conn.write_all(reply.as_bytes());
                }
            }
        })
        .ok();
}

/// Programs ask here for a proof that the user knows the passcode (taunus_core::attest): "PURPOSE NONCE\n". The
/// passcode screen opens; the answer is the signed token, "denied" or an error word. Each request waits in its own thread.
pub fn listen_auth() {
    use std::io::{BufRead, BufReader, Read, Write};
    let path = taunus_core::attest::request_socket();
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
        eprintln!("taunus-shell: auth socket {}: cannot bind", path.display());
        return;
    };
    std::thread::Builder::new()
        .name("taunus-auth".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                std::thread::spawn(move || {
                    let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut line = String::new();
                    if BufReader::new((&conn).take(256)).read_line(&mut line).is_err() {
                        return;
                    }
                    let f: Vec<&str> = line.trim().split(' ').collect();
                    let mut conn = conn;
                    let [purpose, nonce] = f[..] else {
                        let _ = writeln!(conn, "bad request");
                        return;
                    };
                    // companion.*: only the shell's own pairing card asks for those (no app may raise that prompt)
                    let own = purpose.starts_with("companion.");
                    if own
                        || !taunus_core::attest::purpose_ok(purpose)
                        || !taunus_core::attest::nonce_ok(nonce)
                    {
                        let _ = writeln!(conn, "bad purpose or nonce");
                        return;
                    }
                    let who = peer_name(&conn);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let req = applock::Attest {
                        purpose: purpose.into(),
                        nonce: nonce.into(),
                        who,
                        reply: tx,
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|sh| sh.attest_begin(req));
                    });
                    let answer = rx
                        .recv_timeout(Duration::from_secs(120))
                        .unwrap_or_else(|_| "timeout".into());
                    let _ = writeln!(conn, "{answer}");
                });
            }
        })
        .ok();
}

/// The name of the program on the other end of a socket (what it says it is: /proc/PID/comm).
fn peer_name(s: &std::os::unix::net::UnixStream) -> String {
    use std::os::fd::AsRawFd;
    let mut cr = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cr as *mut _ as *mut _,
            &mut len,
        )
    };
    if r != 0 {
        return t!("shell.an-app");
    }
    std::fs::read_to_string(format!("/proc/{}/comm", cr.pid))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| t!("shell.an-app"))
}

/// CLI: send one command to the running shell and print the answer.
pub fn client(cmd: &str) -> ! {
    use std::io::{Read, Write};
    let path = taunus_core::paths::control_socket();
    match std::os::unix::net::UnixStream::connect(&path) {
        Ok(mut s) => {
            let _ = s.write_all(cmd.as_bytes());
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            print!("{out}");
            std::process::exit(0)
        }
        Err(_) => {
            eprintln!("taunus-shell is not running");
            std::process::exit(1)
        }
    }
}

pub const CLI: &[&str] = &[
    "--ring",
    "--ring-end",
    "--home",
    "--recents",
    "--settings",
    "--textsize",
    "--hud",
    "--media",
    "--privacy",
    "--bar",
    "--screenoff",
    "--lock",
    "--developer",
    "--kbd",
    "--ktouch",
    "--kstate",
    "--open",
    "--sim",
    "--state",
    "--fps",
    "--wallpaper",
    "--update",
    "--ping",
    "--key",
    "--back",
    "--vkey",
    "--sync",
];
