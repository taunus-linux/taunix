//! tdt: Taunus debug tool, the PC side. Like adb, for devices running Taunus.
//! Needs developer mode on the device (Settings > About > tap the device name 5 times).
use std::io::{self, BufRead, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{exit, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use tdt::keys::{self, fingerprint};
use tdt::proto::{self, read_frame, write_frame, Kind};
use tdt::seq;

const USAGE: &str = "\
tdt - Taunus debug tool

usage: tdt [-H host[:port]] [--root] <command>

  --root                        run as root: connects to the root daemon (needs Settings > Developer > Rooted
                                debugging); without it every command runs as the device's user. `tdt --root` alone
                                opens a root shell.

  devices                       is the device reachable, developer mode on, this computer allowed?
  shell [command...]            interactive shell on the device; with a command: run it (exit status passes through)
  ui <args...>                  taunus-shell control command, e.g. `tdt ui --home`, `tdt ui --recents`, `tdt ui --state`
  push <local>... <remote>      copy files/directories to the device (a directory is copied recursively; a remote
                                that is a directory, or ends in `/`, receives the items under their own names)
  pull <remote>... [local]      copy files/directories from the device (default: current directory)
  screenshot [file]             PNG screenshot (default screenshot-<time>.png; `-` = stdout)
  layout [-a app] [file]        the visible Slint windows as Slint-like markup with the values on screen (texts,
                                colours, positions); -a: only apps whose name contains this (e.g. settings);
                                default: print it, with a file: save it there
  tap <x> <y> [hold-ms]         touch
  swipe <x1> <y1> <x2> <y2> [ms]
  press <key>                   a remote's key, through labwc as if pressed: up down left right ok back home menu
                                vol-up vol-down mute power
  type [-s] [-e] [text]         type text into what has the keyboard focus on the device (any characters).
                                -s/--secret: read the text from stdin instead (hidden while you type, sent when
                                you press Enter; a pipe works too), so it never appears in a command line or
                                in the shell history; -e/--enter: press Enter on the device afterwards
  input <sequence>              steps: down X Y | move X Y [ms] | up | wait ms | tap X Y [ms] | swipe X1 Y1 X2 Y2 [ms]
                                separated by `;`, e.g.  tdt input 'down 640 790; move 640 500 200; wait 400; up'
  input -f <file> | -           read the sequence from a file / stdin
  mirror [--layout L[:V]]       window with the device's screen; mouse and keyboard in the window control the device
  control [--layout L[:V]]      no window: this computer's mouse and keyboard control the device (needs the `input`
                                group); Ctrl+Alt+Esc hands them back to this computer and takes them again
                                --layout: what the keys type on the device (default: this computer's layout)
  reboot [recovery] [-w|--wait] restart the device (or boot into recovery); --wait: until tdt reaches it again
                                (Rooted debugging is off after a restart; debug builds ask on the device whether to keep it)
  shutdown                      switch the device off
  key                           print this computer's key fingerprint
  forget [host]                 forget the remembered device keys of host (after a factory reset or for another
                                device on the same address)
  help

host: -H or $TDT_HOST (default 172.16.42.1, the device over USB); port 5788 (root: 578).
The first connection from a new computer asks for permission on the device.";

fn die(msg: &str) -> ! {
    eprintln!("tdt: {msg}");
    exit(1)
}

/// `--root`: talk to the root daemon instead of the user daemon.
static ROOT: AtomicBool = AtomicBool::new(false);

struct Session {
    stream: TcpStream,
    out: Arc<Mutex<TcpStream>>,
}

fn connect(host: &str, verbose: bool) -> Result<Session, String> {
    connect_as(host, ROOT.load(Ordering::Relaxed), verbose)
}

fn connect_as(host: &str, root: bool, verbose: bool) -> Result<Session, String> {
    let port = if root { proto::ROOT_PORT } else { proto::PORT };
    let addr = if host.contains(':') { host.to_string() } else { format!("{host}:{port}") };
    let sock = addr
        .to_socket_addrs()
        .map_err(|e| format!("{addr}: {e}"))?
        .next()
        .ok_or_else(|| format!("{addr}: no address"))?;
    let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(3)).map_err(|e| {
        if root {
            format!("cannot reach the root daemon at {addr} ({e}). Rooted debugging is off: Settings > Developer > \
                     Rooted debugging on the device (release builds: pick this computer, `tdt key`, and enter the passcode; \
                     debug builds: Keep in the popup after a restart)")
        } else {
            format!("cannot reach {addr} ({e}). Is the device plugged in and developer mode on? (Settings > About > tap the device name 5 times)")
        }
    })?;
    stream.set_nodelay(true).ok();
    let (kind, hello) = read_frame(&mut stream).map_err(|e| format!("handshake: {e}"))?;
    if kind != Kind::Hello || hello.first() != Some(&proto::VERSION) || hello.len() != 66 {
        return Err("the device speaks another protocol version: update tdt here and on the device (cargo xtask tdt, sync)".into());
    }
    let role = if root { proto::ROLE_ROOT } else { proto::ROLE_USER };
    if hello[1] != role {
        return Err(format!("{addr} is not the {} daemon", if root { "root" } else { "user" }));
    }
    let device: [u8; 32] = hello[2..34].try_into().unwrap();
    let device_nonce: [u8; 32] = hello[34..66].try_into().unwrap();
    let key = keys::host_key().map_err(|e| format!("key: {e}"))?;
    let public = key.verifying_key().to_bytes();
    let client_nonce = keys::random_bytes::<32>().map_err(|e| e.to_string())?;
    let sig = keys::sign(&key, &keys::client_message(role, &device, &device_nonce, &client_nonce));
    write_frame(&mut stream, Kind::Auth, &[&public[..], &client_nonce, &sig[..]].concat())
        .map_err(|e| e.to_string())?;
    // the daemon proves it holds the key; only then the key is compared with the remembered one
    let (kind, proof) = read_frame(&mut stream).map_err(|e| format!("auth: {e}"))?;
    if kind == Kind::Deny {
        return Err(format!("not allowed: {}", String::from_utf8_lossy(&proof)));
    }
    let proof: [u8; 64] = match (kind, <[u8; 64]>::try_from(proof.as_slice())) {
        (Kind::Proof, Ok(p)) => p,
        _ => return Err("the device did not prove its key".into()),
    };
    if !keys::verify(
        &device,
        &keys::device_message(role, &public, &device_nonce, &client_nonce),
        &proof,
    ) {
        return Err("the device's key proof is wrong: not talking to it".into());
    }
    let pinned_host = addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(&addr).to_string();
    match keys::pin(&keys::known_hosts(), &pinned_host, role, &device) {
        Ok(keys::Pin::Same) => {}
        Ok(keys::Pin::New) => eprintln!("tdt: new device key for {pinned_host} ({}): {}", if root { "root" } else { "user" }, fingerprint(&device)),
        Err(e) => return Err(format!("{e}. A factory reset or another device makes a new key; if that is what happened: tdt forget {pinned_host}")),
    }
    loop {
        let (kind, p) = read_frame(&mut stream).map_err(|e| format!("auth: {e}"))?;
        match kind {
            Kind::Ok => break,
            Kind::Wait => {
                if verbose || true {
                    eprintln!(
                        "tdt: waiting for permission on the device (key {}) ...",
                        String::from_utf8_lossy(&p)
                    );
                }
                stream.set_read_timeout(Some(Duration::from_secs(70))).ok();
            }
            Kind::Deny => return Err(format!("not allowed: {}", String::from_utf8_lossy(&p))),
            _ => return Err("unexpected reply while authenticating".into()),
        }
    }
    stream.set_read_timeout(None).ok();
    let out = Arc::new(Mutex::new(stream.try_clone().map_err(|e| e.to_string())?));
    Ok(Session { stream, out })
}

impl Session {
    fn request(&self, head: &str, body: &str) -> io::Result<()> {
        write_frame(&mut *self.out.lock().unwrap(), Kind::Req, format!("{head}\n{body}").as_bytes())
    }

    /// Stream replies until Exit; Data -> `data`, Err -> stderr. Returns the exit code.
    fn drain(&mut self, mut data: impl Write) -> i32 {
        loop {
            match read_frame(&mut self.stream) {
                Ok((Kind::Data, p)) => {
                    if data.write_all(&p).and_then(|_| data.flush()).is_err() {
                        return 1;
                    }
                }
                Ok((Kind::Err, p)) => {
                    let _ = io::stderr().write_all(&p);
                }
                Ok((Kind::Exit, p)) => return proto::exit_code(&p),
                Ok(_) => {}
                Err(_) => return 255,
            }
        }
    }
}

fn term_size() -> (u16, u16) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 {
        (ws.ws_col, ws.ws_row)
    } else {
        (80, 24)
    }
}

struct RawMode(libc::termios);

impl RawMode {
    fn enter() -> Option<RawMode> {
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(0, &mut t) } != 0 {
            return None;
        }
        let saved = t;
        unsafe { libc::cfmakeraw(&mut t) };
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
        Some(RawMode(saved))
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
    }
}

fn forward_stdin(out: Arc<Mutex<TcpStream>>) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut stdin = io::stdin().lock();
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = write_frame(&mut *out.lock().unwrap(), Kind::Eof, b"");
                    break;
                }
                Ok(n) => {
                    if write_frame(&mut *out.lock().unwrap(), Kind::Stdin, &buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

fn shell(host: &str, cmd: &[String]) -> i32 {
    let mut s = connect(host, false).unwrap_or_else(|e| die(&e));
    let tty = unsafe { libc::isatty(0) == 1 && libc::isatty(1) == 1 };
    if !cmd.is_empty() {
        s.request(&format!("exec {}", cmd.join(" ")), "").unwrap_or_else(|e| die(&e.to_string()));
        forward_stdin(s.out.clone());
        return s.drain(io::stdout());
    }
    if !tty {
        die("interactive shell needs a terminal; give a command: tdt shell <command>");
    }
    let (c, r) = term_size();
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    s.request(&format!("shell {c} {r} {term}"), "").unwrap_or_else(|e| die(&e.to_string()));
    let _raw = RawMode::enter();
    forward_stdin(s.out.clone());
    let out = s.out.clone();
    thread::spawn(move || {
        let mut last = (c, r);
        loop {
            thread::sleep(Duration::from_millis(250));
            let now = term_size();
            if now != last {
                last = now;
                if write_frame(
                    &mut *out.lock().unwrap(),
                    Kind::Resize,
                    format!("{} {}", now.0, now.1).as_bytes(),
                )
                .is_err()
                {
                    break;
                }
            }
        }
    });
    let code = s.drain(io::stdout());
    drop(_raw);
    code
}

/// After `reboot`: wait for the device to go away and to answer again.
fn wait_reboot(host: &str) -> i32 {
    let step = |phase: &str, until_up: bool, secs: u64| -> bool {
        eprint!("{phase}");
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < end {
            if connect_as(host, false, false).is_ok() == until_up {
                eprintln!(" ok");
                return true;
            }
            eprint!(".");
            std::thread::sleep(Duration::from_secs(2));
        }
        eprintln!(" timed out");
        false
    };
    if step("restarting", false, 60) && step("waiting for the device", true, 300) {
        0
    } else {
        1
    }
}

/// The text to type for `tdt type -s`: a line from stdin. On a terminal it is asked for without echo and
/// taken when Enter is pressed; from a pipe it is everything up to the last newline.
fn read_secret() -> String {
    use std::io::IsTerminal;
    let stdin = io::stdin();
    let mut line = String::new();
    if stdin.is_terminal() {
        eprint!("Text to type (hidden), then Enter: ");
        let fd = libc::STDIN_FILENO;
        let mut old: libc::termios = unsafe { std::mem::zeroed() };
        let have = unsafe { libc::tcgetattr(fd, &mut old) } == 0;
        if have {
            let mut raw = old;
            raw.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) };
        }
        let read = stdin.lock().read_line(&mut line);
        if have {
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &old) };
        }
        eprintln!();
        if read.is_err() {
            die("cannot read stdin");
        }
    } else {
        stdin.lock().read_to_string(&mut line).unwrap_or_else(|_| die("cannot read stdin"));
    }
    line.trim_end_matches(['\n', '\r']).to_string()
}

fn simple(host: &str, head: &str, body: &str, data: impl Write) -> i32 {
    let mut s = connect(host, false).unwrap_or_else(|e| die(&e));
    s.request(head, body).unwrap_or_else(|e| die(&e.to_string()));
    s.drain(data)
}

const CHUNK: usize = 64 * 1024;

fn base_name(path: &str) -> String {
    let p = path.trim_end_matches('/');
    let n = p.rsplit('/').next().unwrap_or("");
    if n.is_empty() || n == "." || n == ".." {
        "root".into()
    } else {
        n.to_string()
    }
}

/// Send `src` (file or directory) to `remote`. Returns the exit code of the device.
fn push_one(host: &str, src: &str, remote: &str) -> i32 {
    let meta = std::fs::metadata(src).unwrap_or_else(|e| die(&format!("{src}: {e}")));
    let root = ROOT.load(Ordering::Relaxed);
    let mut s = connect(host, false).unwrap_or_else(|e| die(&e));
    let name = base_name(
        &std::fs::canonicalize(src)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| src.to_string()),
    );
    let mut total = 0usize;
    let mut tar = None;
    if meta.is_dir() {
        s.request("push", &format!("{remote}\ntar\n{name}"))
            .unwrap_or_else(|e| die(&e.to_string()));
        let mut cmd = Command::new("tar");
        cmd.args(["-c", "-C", src]);
        if root {
            cmd.args(["--owner=0", "--group=0", "--numeric-owner"]);
        }
        cmd.arg(".");
        let mut child =
            cmd.stdout(Stdio::piped()).spawn().unwrap_or_else(|e| die(&format!("tar: {e}")));
        let mut r = child.stdout.take().unwrap();
        let mut buf = vec![0u8; CHUNK];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            total += n;
            if write_frame(&mut *s.out.lock().unwrap(), Kind::Stdin, &buf[..n]).is_err() {
                break; // the device stopped listening: its error follows
            }
        }
        tar = Some(child);
    } else {
        use std::os::unix::fs::PermissionsExt;
        s.request("push", &format!("{remote}\n{:o}\n{name}", meta.permissions().mode() & 0o7777))
            .unwrap_or_else(|e| die(&e.to_string()));
        let mut f = std::fs::File::open(src).unwrap_or_else(|e| die(&format!("{src}: {e}")));
        let mut buf = vec![0u8; CHUNK];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            total += n;
            if write_frame(&mut *s.out.lock().unwrap(), Kind::Stdin, &buf[..n]).is_err() {
                break;
            }
        }
    }
    let _ = write_frame(&mut *s.out.lock().unwrap(), Kind::Eof, b"");
    if let Some(mut c) = tar {
        let _ = c.wait();
    }
    let code = s.drain(io::sink());
    if code == 0 {
        eprintln!("{src} -> {remote} ({} KiB)", total / 1024);
    }
    code
}

/// Fetch `remote` into `local` (an existing directory or a path ending in `/` receives it under its own name).
fn pull_one(host: &str, remote: &str, local: &str) -> i32 {
    let mut s = connect(host, false).unwrap_or_else(|e| die(&e));
    s.request("pull", remote).unwrap_or_else(|e| die(&e.to_string()));
    // first Data frame is the header; an error comes as Err + Exit instead
    let header = loop {
        match read_frame(&mut s.stream) {
            Ok((Kind::Data, p)) => break String::from_utf8_lossy(&p).into_owned(),
            Ok((Kind::Err, p)) => {
                let _ = io::stderr().write_all(&p);
            }
            Ok((Kind::Exit, p)) => return proto::exit_code(&p),
            Ok(_) => {}
            Err(e) => die(&format!("connection lost: {e}")),
        }
    };
    let into_dir =
        local.ends_with('/') || std::fs::metadata(local).map(|m| m.is_dir()).unwrap_or(false);
    let target = if into_dir {
        std::path::Path::new(local).join(base_name(remote))
    } else {
        std::path::PathBuf::from(local)
    };
    let mut total = 0usize;
    enum Sink {
        File(std::fs::File, std::path::PathBuf),
        Tar(std::process::Child),
    }
    let mut sink = if header.trim() == "tar" {
        std::fs::create_dir_all(&target)
            .unwrap_or_else(|e| die(&format!("{}: {e}", target.display())));
        Sink::Tar(
            Command::new("tar")
                .args(["-x", "-C"])
                .arg(&target)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap_or_else(|e| die(&format!("tar: {e}"))),
        )
    } else {
        let mut parts = header.split_whitespace();
        if parts.next() != Some("file") {
            die("unexpected reply from the device");
        }
        let mode = parts.next().and_then(|m| u32::from_str_radix(m, 8).ok()).unwrap_or(0o644);
        let part = std::path::PathBuf::from(format!("{}.tdt-part", target.display()));
        let f = std::fs::File::create(&part)
            .unwrap_or_else(|e| die(&format!("{}: {e}", target.display())));
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(mode));
        Sink::File(f, part)
    };
    let mut code = 255;
    loop {
        match read_frame(&mut s.stream) {
            Ok((Kind::Data, p)) => {
                total += p.len();
                let ok = match &mut sink {
                    Sink::File(f, _) => f.write_all(&p).is_ok(),
                    Sink::Tar(c) => {
                        c.stdin.as_mut().map(|i| i.write_all(&p).is_ok()).unwrap_or(false)
                    }
                };
                if !ok {
                    eprintln!("tdt: cannot write {}", target.display());
                    code = 1;
                    break;
                }
            }
            Ok((Kind::Err, p)) => {
                let _ = io::stderr().write_all(&p);
            }
            Ok((Kind::Exit, p)) => {
                code = proto::exit_code(&p);
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    match sink {
        Sink::File(f, part) => {
            drop(f);
            if code == 0 {
                std::fs::rename(&part, &target)
                    .unwrap_or_else(|e| die(&format!("{}: {e}", target.display())));
            } else {
                let _ = std::fs::remove_file(&part);
            }
        }
        Sink::Tar(mut c) => {
            drop(c.stdin.take());
            if !c.wait().map(|s| s.success()).unwrap_or(false) && code == 0 {
                code = 1;
            }
        }
    }
    if code == 0 {
        eprintln!("{remote} -> {} ({} KiB)", target.display(), total / 1024);
    }
    code
}

fn push(host: &str, rest: &[String]) -> i32 {
    if rest.len() < 2 {
        die("usage: tdt push <local>... <remote>");
    }
    let (srcs, remote) = rest.split_at(rest.len() - 1);
    let mut remote = remote[0].clone();
    if srcs.len() > 1 && !remote.ends_with('/') {
        remote.push('/'); // several items need a directory to land in
    }
    let mut worst = 0;
    for src in srcs {
        let c = push_one(host, src, &remote);
        if c != 0 {
            worst = c;
        }
    }
    worst
}

fn pull(host: &str, rest: &[String]) -> i32 {
    if rest.is_empty() {
        die("usage: tdt pull <remote>... [local]");
    }
    let (srcs, local) = if rest.len() == 1 {
        (rest, ".".to_string())
    } else {
        (&rest[..rest.len() - 1], rest[rest.len() - 1].clone())
    };
    let local = if srcs.len() > 1 && !local.ends_with('/') { format!("{local}/") } else { local };
    let mut worst = 0;
    for src in srcs {
        let c = pull_one(host, src, &local);
        if c != 0 {
            worst = c;
        }
    }
    worst
}

/// `tdt mirror` (window) and `tdt control` (no window): both drive the device from this computer's input.
fn remote(host: &str, rest: &[String], window: bool) -> i32 {
    if ROOT.load(Ordering::Relaxed) {
        die("remote control is not available over the root connection");
    }
    let layout = match rest {
        [] => None,
        [flag, l] if flag == "--layout" => Some(l.as_str()),
        _ => die("usage: tdt mirror|control [--layout L[:V]]"),
    };
    let s = connect(host, false).unwrap_or_else(|e| die(&e));
    let result = if window {
        mirror(s.stream, layout)
    } else {
        tdt::control::capture::run(s.stream, layout)
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("tdt: {e}");
            1
        }
    }
}

#[cfg(feature = "gui")]
fn mirror(stream: TcpStream, layout: Option<&str>) -> Result<(), String> {
    tdt::viewer::run(stream, layout)
}

#[cfg(not(feature = "gui"))]
fn mirror(_: TcpStream, _: Option<&str>) -> Result<(), String> {
    Err("this tdt was built without the `gui` feature".into())
}

fn timestamp() -> String {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut host = std::env::var("TDT_HOST").unwrap_or_else(|_| "172.16.42.1".into());
    // global options may come in any order before the command, and --root right after it too (`tdt shell --root`)
    loop {
        match args.first().map(String::as_str) {
            Some("-H") => {
                if args.len() < 2 {
                    die("-H needs a host");
                }
                host = args[1].clone();
                args.drain(..2);
            }
            Some("--root") => {
                ROOT.store(true, Ordering::Relaxed);
                args.remove(0);
            }
            _ => break,
        }
    }
    if args.len() > 1 && args[1] == "--root" {
        ROOT.store(true, Ordering::Relaxed);
        args.remove(1);
    }
    let default_cmd = if ROOT.load(Ordering::Relaxed) { "shell" } else { "help" };
    let cmd = args.first().cloned().unwrap_or_else(|| default_cmd.into());
    let rest = &args[args.len().min(1)..];
    let code = match cmd.as_str() {
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            0
        }
        "key" => {
            let k = keys::host_key().unwrap_or_else(|e| die(&e.to_string()));
            let pub_bytes = k.verifying_key().to_bytes();
            if rest.first().map(String::as_str) == Some("--hex") {
                println!("{}", keys::hex(&pub_bytes));
            } else {
                println!("{}", fingerprint(&pub_bytes));
            }
            0
        }
        "forget" => {
            let h = rest.first().cloned().unwrap_or_else(|| host.clone());
            match keys::forget(&keys::known_hosts(), &h) {
                Ok(true) => {
                    println!("forgot the device keys of {h}");
                    0
                }
                Ok(false) => {
                    println!("no device keys remembered for {h}");
                    0
                }
                Err(e) => die(&e.to_string()),
            }
        }
        "devices" => match connect(&host, true) {
            Ok(mut s) => {
                s.request("info", "").ok();
                let mut text = Vec::new();
                s.drain(&mut text);
                let root = if host.contains(':') {
                    ""
                } else if connect_as(&host, true, false).is_ok() {
                    "root: on"
                } else {
                    "root: off"
                };
                println!(
                    "{host}\tdevice\t{} {root}",
                    String::from_utf8_lossy(&text).replace('\n', " ").trim()
                );
                0
            }
            Err(e) => {
                println!("{host}\toffline\t{e}");
                1
            }
        },
        "shell" => shell(&host, rest),
        "push" => push(&host, rest),
        "pull" => pull(&host, rest),
        "ui" => {
            if rest.is_empty() {
                die("usage: tdt ui <taunus-shell args>, e.g. tdt ui --home");
            }
            let quoted: Vec<String> =
                rest.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))).collect();
            shell(&host, &["taunus-shell".to_string(), quoted.join(" ")])
        }
        "press" => {
            let Some(code) = rest.first().and_then(|k| key_code(k)) else {
                die("usage: tdt press up|down|left|right|ok|back|home|menu|vol-up|vol-down|mute|power");
            };
            shell(&host, &["taunus-shell".to_string(), format!("--vkey {code}")])
        }
        "screenshot" => {
            let target =
                rest.first().cloned().unwrap_or_else(|| format!("screenshot-{}.png", timestamp()));
            let mut png = Vec::new();
            let code = simple(&host, "screenshot", "", &mut png);
            if code == 0 {
                if target == "-" {
                    io::stdout().write_all(&png).unwrap_or_else(|e| die(&e.to_string()));
                } else {
                    std::fs::write(&target, &png)
                        .unwrap_or_else(|e| die(&format!("{target}: {e}")));
                    eprintln!("{target} ({} KiB)", png.len() / 1024);
                }
            }
            code
        }
        "layout" => {
            let mut filter = String::new();
            let mut target = None;
            let mut it = rest.iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "-a" | "--app" => {
                        filter = it.next().cloned().unwrap_or_else(|| die("-a needs an app name"))
                    }
                    f => target = Some(f.to_string()),
                }
            }
            let mut text = Vec::new();
            let code = simple(&host, &format!("layout {filter}"), "", &mut text);
            if code == 0 {
                match target.as_deref() {
                    None | Some("-") => {
                        io::stdout().write_all(&text).unwrap_or_else(|e| die(&e.to_string()))
                    }
                    Some(t) => {
                        std::fs::write(t, &text).unwrap_or_else(|e| die(&format!("{t}: {e}")));
                        eprintln!(
                            "{t} ({} lines)",
                            text.split(|b| *b == b'\n').count().saturating_sub(1)
                        );
                    }
                }
            }
            code
        }
        "reboot" | "shutdown" | "poweroff" => {
            let verb = if cmd == "reboot" { "reboot" } else { "shutdown" };
            let recovery =
                verb == "reboot" && rest.iter().any(|a| a == "recovery" || a == "--recovery");
            let req = if recovery { "reboot recovery" } else { verb };
            let code = simple(&host, req, "", io::sink());
            let wait = !recovery && rest.iter().any(|a| a == "-w" || a == "--wait");
            if code == 0 && verb == "reboot" && wait {
                wait_reboot(&host)
            } else {
                if code == 0 {
                    eprintln!(
                        "{}",
                        if recovery {
                            "restarting into recovery"
                        } else if verb == "reboot" {
                            "restarting"
                        } else {
                            "switching off"
                        }
                    );
                }
                code
            }
        }
        "mirror" => remote(&host, rest, true),
        "control" => remote(&host, rest, false),
        "type" => {
            let (mut secret, mut enter, mut words) = (false, false, Vec::new());
            for a in rest.iter() {
                match a.as_str() {
                    "-s" | "--secret" => secret = true,
                    "-e" | "--enter" => enter = true,
                    _ => words.push(a.clone()),
                }
            }
            let text = if secret {
                if !words.is_empty() {
                    die("tdt type -s reads the text from stdin: do not put it on the command line");
                }
                read_secret()
            } else {
                words.join(" ")
            };
            if text.is_empty() {
                die("usage: tdt type [-s] [-e] [text]");
            }
            simple(&host, if enter { "type enter" } else { "type" }, &text, io::sink())
        }
        "tap" | "swipe" => {
            let body = format!("{cmd} {}", rest.join(" "));
            seq::parse(&body).unwrap_or_else(|e| die(&e));
            simple(&host, "input", &body, io::sink())
        }
        "input" => {
            let body = if rest.first().map(String::as_str) == Some("-f") {
                let name = rest.get(1).unwrap_or_else(|| die("-f needs a file"));
                if name == "-" {
                    let mut s = String::new();
                    io::stdin().read_to_string(&mut s).ok();
                    s
                } else {
                    std::fs::read_to_string(name).unwrap_or_else(|e| die(&format!("{name}: {e}")))
                }
            } else {
                rest.join(" ")
            };
            seq::parse(&body).unwrap_or_else(|e| die(&e));
            simple(&host, "input", &body, io::sink())
        }
        other => {
            eprintln!("tdt: unknown command `{other}`\n\n{USAGE}");
            2
        }
    };
    exit(code);
}

/// `tdt press` names → evdev codes (what a remote sends).
fn key_code(name: &str) -> Option<u32> {
    Some(match name {
        "up" => 103,
        "down" => 108,
        "left" => 105,
        "right" => 106,
        "ok" => 352,
        "back" => 158,
        "home" => 172,
        "menu" => 139,
        "vol-up" => 115,
        "vol-down" => 114,
        "mute" => 113,
        "power" => 116,
        _ => return None,
    })
}
