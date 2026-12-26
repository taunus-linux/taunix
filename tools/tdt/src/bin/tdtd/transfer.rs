//! `push` and `pull`: files, and directories as tar archives.
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tdt::proto::{read_frame, Kind};

use crate::serve::{fail, finish};
use crate::{send, Out};

/// Where a pushed item lands: `dest` itself, or `dest/<name>` when dest is a directory or ends in
/// `/`.
fn push_target(dest: &str, name: &str) -> PathBuf {
    let name = Path::new(name).file_name().map(PathBuf::from).unwrap_or_default();
    let is_dir = dest.ends_with('/') || fs::metadata(dest).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir && !name.as_os_str().is_empty() {
        PathBuf::from(dest).join(name)
    } else {
        PathBuf::from(dest)
    }
}

/// `push` (body `<dest>\n<mode|tar>\n<name>`): receive Stdin frames until Eof. A file is written
/// next to its target as `.tdt-part` and renamed, so a broken transfer never leaves half a file in
/// place.
pub(crate) fn push(mut stream: TcpStream, out: Out, body: &str) -> io::Result<()> {
    let mut lines = body.split('\n');
    let dest = lines.next().unwrap_or("");
    let mode = lines.next().unwrap_or("644");
    let name = lines.next().unwrap_or("");
    if dest.is_empty() {
        return fail(&out, "push: no destination");
    }
    let target = push_target(dest, name);
    let result = if mode == "tar" {
        push_tar(&mut stream, &target)
    } else {
        push_file(&mut stream, &target, dest, mode)
    };
    match result {
        Err(e) => {
            send(&out, Kind::Err, format!("{e}\n").as_bytes())?;
            finish(&out, 1)
        }
        Ok(()) => finish(&out, 0),
    }
}

/// Stdin frames until Eof into `tar -x` below `target`.
fn push_tar(stream: &mut TcpStream, target: &Path) -> Result<(), String> {
    let mut error: Option<String> = None;
    let made = fs::create_dir_all(target);
    let child = made.map_err(|e| format!("{}: {e}", target.display())).and_then(|_| {
        Command::new("tar")
            .args(["-x", "-o", "-C"])
            .arg(target)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("tar: {e}"))
    });
    let mut child = match child {
        Ok(c) => Some(c),
        Err(e) => {
            error = Some(e);
            None
        }
    };
    let mut stdin = child.as_mut().and_then(|c| c.stdin.take());
    while let Ok((kind, p)) = read_frame(stream) {
        match kind {
            Kind::Stdin => {
                if let Some(s) = stdin.as_mut() {
                    if s.write_all(&p).is_err() {
                        stdin = None;
                    }
                }
            }
            Kind::Eof => break,
            _ => {}
        }
    }
    drop(stdin);
    if let Some(c) = child {
        match c.wait_with_output() {
            Ok(o) if o.status.success() => {}
            Ok(o) => error = Some(format!("tar: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => error = Some(format!("tar: {e}")),
        }
    }
    error.map_or(Ok(()), Err)
}

/// Stdin frames until Eof into one file, through `<target>.tdt-part`.
fn push_file(stream: &mut TcpStream, target: &Path, dest: &str, mode: &str) -> Result<(), String> {
    let mut error: Option<String> = None;
    if dest.ends_with('/') {
        let _ = fs::create_dir_all(dest);
    }
    let part = PathBuf::from(format!("{}.tdt-part", target.display()));
    let mut file = match fs::File::create(&part) {
        Ok(f) => Some(f),
        Err(e) => {
            error = Some(format!("{}: {e}", target.display()));
            None
        }
    };
    while let Ok((kind, p)) = read_frame(stream) {
        match kind {
            Kind::Stdin => {
                if let Some(f) = file.as_mut() {
                    if let Err(e) = f.write_all(&p) {
                        error = Some(format!("{}: {e}", target.display()));
                        file = None;
                    }
                }
            }
            Kind::Eof => {
                if file.is_some() && error.is_none() {
                    use std::os::unix::fs::PermissionsExt;
                    let bits = u32::from_str_radix(mode, 8).unwrap_or(0o644) & 0o7777;
                    let done = fs::set_permissions(&part, fs::Permissions::from_mode(bits))
                        .and_then(|_| fs::rename(&part, target));
                    if let Err(e) = done {
                        error = Some(format!("{}: {e}", target.display()));
                    }
                }
                break;
            }
            _ => {}
        }
    }
    if error.is_some() || file.is_none() {
        let _ = fs::remove_file(&part);
    }
    error.map_or(Ok(()), Err)
}

/// `pull` (body `<path>`): header frame, then the file bytes or a tar archive of the directory.
pub(crate) fn pull(out: Out, body: &str) -> io::Result<()> {
    let path = body.trim_end_matches('\n');
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return fail(&out, &format!("{path}: {e}")),
    };
    if meta.is_dir() {
        send(&out, Kind::Data, b"tar\n")?;
        let mut child = match Command::new("tar")
            .args(["-c", "-C", path, "."])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => return fail(&out, &format!("tar: {e}")),
        };
        let mut stdout = child.stdout.take().unwrap();
        let mut buf = vec![0u8; 65536];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 || send(&out, Kind::Data, &buf[..n]).is_err() {
                break;
            }
        }
        let o = child.wait_with_output()?;
        if !o.status.success() {
            send(&out, Kind::Err, &o.stderr)?;
        }
        return finish(&out, if o.status.success() { 0 } else { 1 });
    }
    use std::os::unix::fs::PermissionsExt;
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return fail(&out, &format!("{path}: {e}")),
    };
    send(
        &out,
        Kind::Data,
        format!("file {:o} {}\n", meta.permissions().mode() & 0o7777, meta.len()).as_bytes(),
    )?;
    let mut buf = vec![0u8; 65536];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => send(&out, Kind::Data, &buf[..n])?,
            Err(e) => return fail(&out, &format!("{path}: {e}")),
        }
    }
    finish(&out, 0)
}
