//! `exec` and `shell`: programs on the device with their streams forwarded.
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

use tdt::proto::{self, read_frame, Kind};

use crate::{send, Out};

/// `exec <command line>`: sh -c, no terminal; stdin/stdout/stderr are streamed.
pub(crate) fn exec(mut stream: TcpStream, out: Out, cmdline: &str) -> io::Result<()> {
    let mut child = Command::new("/bin/sh")
        .args(["-c", cmdline])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pump = |mut r: Box<dyn Read + Send>, kind: Kind, out: Out| {
        thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 || send(&out, kind, &buf[..n]).is_err() {
                    break;
                }
            }
        })
    };
    let t1 = pump(Box::new(child.stdout.take().unwrap()), Kind::Data, out.clone());
    let t2 = pump(Box::new(child.stderr.take().unwrap()), Kind::Err, out.clone());
    let mut stdin = child.stdin.take();
    let waiter = {
        let out = out.clone();
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            let _ = t1.join();
            let _ = t2.join();
            let _ = send(&out, Kind::Exit, &proto::exit_payload(code));
            let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
        })
    };
    while let Ok((kind, p)) = read_frame(&mut stream) {
        match kind {
            Kind::Stdin => {
                if let Some(s) = stdin.as_mut() {
                    let _ = s.write_all(&p);
                }
            }
            Kind::Eof => stdin = None,
            _ => {}
        }
    }
    drop(stdin);
    let _ = waiter.join();
    Ok(())
}

fn set_winsize(fd: i32, cols: u16, rows: u16) {
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) };
}

/// `shell <cols> <rows> <TERM>`: login shell on a pseudo terminal.
pub(crate) fn pty_shell(mut stream: TcpStream, out: Out, args: &str) -> io::Result<()> {
    let mut a = args.split_whitespace();
    let cols: u16 = a.next().and_then(|v| v.parse().ok()).unwrap_or(80);
    let rows: u16 = a.next().and_then(|v| v.parse().ok()).unwrap_or(24);
    let term = a.next().unwrap_or("xterm-256color").to_string();

    let (mut m, mut s) = (-1, -1);
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    if unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &ws) } != 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(s, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s)) };
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-l").env("TERM", term);
    cmd.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    drop(cmd);
    let mut reader = fs::File::from(master.try_clone()?);
    let mut writer = fs::File::from(master.try_clone()?);
    let master_fd = std::os::fd::AsRawFd::as_raw_fd(&master);

    let pump_out = out.clone();
    let pump = thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || send(&pump_out, Kind::Data, &buf[..n]).is_err() {
                break;
            }
        }
    });
    let waiter = {
        let out = out.clone();
        let pid = child.id();
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            let _ = pump.join();
            let _ = send(&out, Kind::Exit, &proto::exit_payload(code));
            let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
            pid
        })
    };
    while let Ok((kind, p)) = read_frame(&mut stream) {
        match kind {
            Kind::Stdin => {
                let _ = writer.write_all(&p);
            }
            Kind::Resize => {
                let t = String::from_utf8_lossy(&p).into_owned();
                let mut it = t.split_whitespace().filter_map(|v| v.parse::<u16>().ok());
                if let (Some(c), Some(r)) = (it.next(), it.next()) {
                    set_winsize(master_fd, c, r);
                }
            }
            _ => {}
        }
    }
    // client went away: hang the terminal up so the shell exits
    drop(writer);
    drop(master);
    let pid = waiter.join().unwrap_or(0);
    if pid != 0 {
        unsafe { libc::kill(-(pid as i32), libc::SIGHUP) };
    }
    Ok(())
}
