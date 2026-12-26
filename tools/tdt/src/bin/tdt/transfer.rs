//! `tdt push` and `tdt pull`.
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use tdt::proto::{self, read_frame, write_frame, Kind};

use crate::session::{connect, die, Session, ROOT};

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

/// Send `src` (file or directory) to `remote`. Returns the exit code of the device. Stream `from`
/// as Stdin frames; returns the bytes sent. A device that stops listening ends it early (its error
/// follows); a local read error is returned.
fn send_stdin(out: &Arc<Mutex<TcpStream>>, mut from: impl Read) -> io::Result<usize> {
    let mut total = 0;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        total += n;
        if write_frame(&mut *out.lock().unwrap(), Kind::Stdin, &buf[..n]).is_err() {
            break;
        }
    }
    Ok(total)
}

/// Request a push of the directory `src` and send it as a tar archive.
fn send_dir(s: &Session, src: &str, remote: &str, name: &str) -> (usize, Child) {
    s.request("push", &format!("{remote}\ntar\n{name}")).unwrap_or_else(|e| die(&e.to_string()));
    let mut cmd = Command::new("tar");
    cmd.args(["-c", "-C", src]);
    if ROOT.load(Ordering::Relaxed) {
        cmd.args(["--owner=0", "--group=0", "--numeric-owner"]);
    }
    cmd.arg(".");
    let mut child =
        cmd.stdout(Stdio::piped()).spawn().unwrap_or_else(|e| die(&format!("tar: {e}")));
    let r = child.stdout.take().unwrap();
    // no Eof after a read error: the device then never puts the file in place
    let total = send_stdin(&s.out, r).unwrap_or_else(|e| die(&format!("{src}: {e}")));
    (total, child)
}

/// Request a push of the file `src` and send its bytes.
fn send_file(s: &Session, src: &str, remote: &str, name: &str, mode: u32) -> usize {
    s.request("push", &format!("{remote}\n{mode:o}\n{name}"))
        .unwrap_or_else(|e| die(&e.to_string()));
    let f = std::fs::File::open(src).unwrap_or_else(|e| die(&format!("{src}: {e}")));
    // no Eof after a read error: the device then never puts the file in place
    send_stdin(&s.out, f).unwrap_or_else(|e| die(&format!("{src}: {e}")))
}

/// Send `src` (file or directory) to `remote`. Returns the exit code of the device.
fn push_one(host: &str, src: &str, remote: &str) -> i32 {
    let meta = std::fs::metadata(src).unwrap_or_else(|e| die(&format!("{src}: {e}")));
    let mut s = connect(host).unwrap_or_else(|e| die(&e));
    let name = base_name(
        &std::fs::canonicalize(src)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| src.to_string()),
    );
    let (total, tar) = if meta.is_dir() {
        let (total, child) = send_dir(&s, src, remote, &name);
        (total, Some(child))
    } else {
        use std::os::unix::fs::PermissionsExt;
        (send_file(&s, src, remote, &name, meta.permissions().mode() & 0o7777), None)
    };
    let _ = write_frame(&mut *s.out.lock().unwrap(), Kind::Eof, b"");
    // tar has already said why on stderr
    let tar_failed = tar.is_some_and(|mut c| !c.wait().is_ok_and(|status| status.success()));
    let mut code = s.drain(io::sink());
    if code == 0 && tar_failed {
        code = 1;
    }
    if code == 0 {
        eprintln!("{src} -> {remote} ({} KiB)", total / 1024);
    }
    code
}

/// Where pulled data goes: a part file next to the target, or `tar -x`.
enum Sink {
    File(std::fs::File, PathBuf),
    Tar(Child),
}

impl Sink {
    /// Open the sink the device's header frame (`tar` or `file <mode> <size>`) asks for.
    fn open(header: &str, target: &Path) -> Sink {
        if header.trim() == "tar" {
            std::fs::create_dir_all(target)
                .unwrap_or_else(|e| die(&format!("{}: {e}", target.display())));
            Sink::Tar(
                Command::new("tar")
                    .args(["-x", "-C"])
                    .arg(target)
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
            let part = PathBuf::from(format!("{}.tdt-part", target.display()));
            let f = std::fs::File::create(&part)
                .unwrap_or_else(|e| die(&format!("{}: {e}", target.display())));
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(mode));
            Sink::File(f, part)
        }
    }

    fn write(&mut self, p: &[u8]) -> bool {
        match self {
            Sink::File(f, _) => f.write_all(p).is_ok(),
            Sink::Tar(c) => c.stdin.as_mut().is_some_and(|i| i.write_all(p).is_ok()),
        }
    }

    /// Keep the result if `code` says the transfer worked; returns the final exit code.
    fn finish(self, target: &Path, mut code: i32) -> i32 {
        match self {
            Sink::File(f, part) => {
                drop(f);
                if code == 0 {
                    std::fs::rename(&part, target)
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
        code
    }
}

/// Write Data frames into `sink` until the device's Exit; returns (exit code, bytes received).
fn receive(s: &mut Session, sink: &mut Sink, target: &Path) -> (i32, usize) {
    let mut total = 0usize;
    let mut code = 255;
    loop {
        match read_frame(&mut s.stream) {
            Ok((Kind::Data, p)) => {
                total += p.len();
                total += p.len();
                if !sink.write(&p) {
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
    (code, total)
}

/// Fetch `remote` into `local` (an existing directory or a path ending in `/` receives it under its
/// own name).
fn pull_one(host: &str, remote: &str, local: &str) -> i32 {
    let mut s = connect(host).unwrap_or_else(|e| die(&e));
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
    let target =
        if into_dir { Path::new(local).join(base_name(remote)) } else { PathBuf::from(local) };
    let mut sink = Sink::open(&header, &target);
    let (code, total) = receive(&mut s, &mut sink, &target);
    let code = sink.finish(&target, code);
    if code == 0 {
        eprintln!("{remote} -> {} ({} KiB)", target.display(), total / 1024);
    }
    code
}

pub(crate) fn push(host: &str, rest: &[String]) -> i32 {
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

pub(crate) fn pull(host: &str, rest: &[String]) -> i32 {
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
