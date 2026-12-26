//! Who is on the other end of a socket: the peer's credentials, and whether a process is exactly
//! one program, untraced, non-dumpable and running only code nobody else can change. Shared by
//! taunus-keyd and taunus-authd.
//!
//! A pid check alone can be raced: a program connects, forks a child that keeps the socket, then
//! execs the trusted binary, which passes; the child writes the request. So `request` checks the
//! peer first, refuses data written before its `ready`, and takes only bytes the checked process
//! itself sent (SCM_CREDENTIALS).
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The pid and uid of the process that connected.
pub fn peer(s: &UnixStream) -> Result<(i32, u32), String> {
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
    if r != 0 || cr.pid <= 0 {
        return Err("no peer credentials".into());
    }
    Ok((cr.pid, cr.uid))
}

/// One request line (at most `max` bytes) from the process that connected, if `who` accepts it,
/// before `deadline`. Returns what `who` said, the peer's uid and the line.
pub fn request<T>(
    s: &UnixStream,
    max: usize,
    deadline: Instant,
    who: impl Fn(i32) -> Result<T, String>,
) -> Result<(T, u32, String), String> {
    let (pid, uid) = peer(s)?;
    let on: libc::c_int = 1;
    let fd = s.as_raw_fd();
    if unsafe {
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_PASSCRED, &on as *const _ as *const _, 4)
    } != 0
    {
        return Err("SO_PASSCRED".into());
    }
    let t = who(pid)?;
    // the check passed, so the process runs the trusted binary now; anything already sent came from
    // before
    let mut queued: libc::c_int = 0;
    if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut queued) } != 0 || queued != 0 {
        return Err(format!("pid {pid} wrote before ready"));
    }
    (&*s).write_all(b"ready\n").map_err(|e| e.to_string())?;
    let mut line = Vec::new();
    while !line.contains(&b'\n') {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("too slow".into());
        }
        s.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 256];
        let want = (max + 1).saturating_sub(line.len()).min(buf.len());
        let (n, from) = match recv_cred(s, &mut buf[..want]) {
            Ok(r) => r,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err("too slow".into())
            }
            Err(e) => return Err(e.to_string()),
        };
        if n == 0 {
            break;
        }
        if from != Some(pid) {
            return Err(format!("data from pid {from:?}, not {pid}"));
        }
        line.extend_from_slice(&buf[..n]);
        if line.len() > max {
            return Err("request too long".into());
        }
    }
    let end = line.iter().position(|&b| b == b'\n').unwrap_or(line.len());
    line.truncate(end);
    // still the same process, still all it should be
    who(pid)?;
    let line = String::from_utf8(line).map_err(|_| "not text")?;
    Ok((t, uid, line))
}

/// recv with the sender's credentials: (bytes, the pid that sent them).
fn recv_cred(s: &UnixStream, buf: &mut [u8]) -> std::io::Result<(usize, Option<i32>)> {
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as *mut _, iov_len: buf.len() };
    let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<libc::ucred>() as u32) } as usize;
    let mut cbuf = vec![0u64; space.div_ceil(8)];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf.as_mut_ptr() as *mut _;
    msg.msg_controllen = space as _;
    let n = unsafe { libc::recvmsg(s.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut from = None;
    let mut c = unsafe { libc::CMSG_FIRSTHDR(&msg) };
    while !c.is_null() {
        let h = unsafe { &*c };
        if h.cmsg_level == libc::SOL_SOCKET && h.cmsg_type == libc::SCM_CREDENTIALS {
            let cr: libc::ucred =
                unsafe { std::ptr::read_unaligned(libc::CMSG_DATA(c) as *const libc::ucred) };
            from = Some(cr.pid);
        }
        c = unsafe { libc::CMSG_NXTHDR(&msg, c) };
    }
    Ok((n as usize, from.filter(|p| *p > 0)))
}

/// Files that may run inside a key holder: root's (or ours, for tests as a normal user), and nobody
/// else may write them.
pub fn trusted(p: &Path) -> Result<(), String> {
    let m = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let me = unsafe { libc::geteuid() };
    if m.uid() != 0 && m.uid() != me {
        return Err(format!("{} belongs to uid {}", p.display(), m.uid()));
    }
    if m.mode() & 0o022 != 0 {
        return Err(format!("{} is writable by others", p.display()));
    }
    Ok(())
}

/// Is `pid` exactly `exe`, untraced, non-dumpable and running only trusted code?
pub fn verify(pid: i32, exe: &Path) -> Result<(), String> {
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let start = started(&proc)?;
    // a non-dumpable process: the files in its /proc dir belong to root (the dir itself stays the
    // user's), the user's programs cannot ptrace it or read its memory
    let m = std::fs::metadata(proc.join("environ")).map_err(|e| e.to_string())?;
    if m.uid() != 0 {
        return Err("dumpable (other programs could read its memory)".into());
    }
    let real = std::fs::read_link(proc.join("exe")).map_err(|e| format!("exe: {e}"))?;
    if real != exe {
        return Err(format!("is {}", real.display()));
    }
    trusted(&real)?;
    let status = std::fs::read_to_string(proc.join("status")).map_err(|e| e.to_string())?;
    let tracer =
        status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim).unwrap_or("?");
    if tracer != "0" {
        return Err(format!("traced by {tracer}"));
    }
    let maps = std::fs::read_to_string(proc.join("maps")).map_err(|e| format!("maps: {e}"))?;
    for l in maps.lines() {
        let f: Vec<&str> = l.splitn(6, char::is_whitespace).collect();
        if f.len() < 6 || !f[1].contains('x') {
            continue;
        }
        let path = f[5].trim();
        if path.is_empty() || path == "[vdso]" || path == "[vsyscall]" {
            continue;
        }
        if !path.starts_with('/') || path.ends_with(" (deleted)") {
            return Err(format!("runs code from {path}"));
        }
        trusted(Path::new(path))?;
    }
    // still the same process (the pid was not reused while we looked)
    if started(&proc).ok() != Some(start) {
        return Err("went away".into());
    }
    Ok(())
}

/// The start time of a process (field 22 of /proc/PID/stat): with the pid, it names one process.
fn started(proc: &Path) -> Result<u64, String> {
    let st = std::fs::read_to_string(proc.join("stat")).map_err(|e| e.to_string())?;
    let rest = st.rsplit_once(')').map(|(_, r)| r).ok_or("bad stat")?;
    rest.split_whitespace().nth(19).and_then(|v| v.parse().ok()).ok_or_else(|| "bad stat".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::time::Duration;

    fn serve_one(
        who: impl Fn(i32) -> Result<(), String> + Send + 'static,
    ) -> (UnixStream, std::thread::JoinHandle<Result<String, String>>) {
        let (a, b) = UnixStream::pair().unwrap();
        let h = std::thread::spawn(move || {
            request(&b, 64, Instant::now() + Duration::from_secs(2), who).map(|(_, _, l)| l)
        });
        (a, h)
    }

    #[test]
    fn a_request_after_ready_is_read() {
        let (a, h) = serve_one(|_| Ok(()));
        let mut r = BufReader::new(a.try_clone().unwrap());
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        assert_eq!(l, "ready\n");
        (&a).write_all(b"status\n").unwrap();
        assert_eq!(h.join().unwrap().unwrap(), "status");
    }

    #[test]
    fn data_before_ready_is_refused() {
        let (a, b) = UnixStream::pair().unwrap();
        (&a).write_all(b"status\n").unwrap();
        let e = request(&b, 64, Instant::now() + Duration::from_secs(1), |_| Ok(())).unwrap_err();
        assert!(e.contains("before ready"), "{e}");
    }

    #[test]
    fn data_from_another_process_is_refused() {
        let (a, h) = serve_one(|_| Ok(()));
        let mut r = BufReader::new(a.try_clone().unwrap());
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        // a child that kept the socket writes the request
        match unsafe { libc::fork() } {
            0 => {
                let _ = (&a).write_all(b"status\n");
                unsafe { libc::_exit(0) };
            }
            pid => unsafe {
                libc::waitpid(pid, std::ptr::null_mut(), 0);
            },
        }
        let e = h.join().unwrap().unwrap_err();
        assert!(e.contains("data from pid"), "{e}");
    }

    #[test]
    fn a_silent_peer_times_out_and_a_long_line_is_refused() {
        let (b_keep, b) = UnixStream::pair().unwrap();
        let t = Instant::now();
        assert_eq!(
            request(&b, 64, Instant::now() + Duration::from_millis(300), |_| Ok(())).unwrap_err(),
            "too slow"
        );
        assert!(t.elapsed() < Duration::from_secs(2));
        drop(b_keep);
        let (a, h) = serve_one(|_| Ok(()));
        let mut r = BufReader::new(a.try_clone().unwrap());
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        (&a).write_all(&[b'x'; 100]).unwrap();
        assert!(h.join().unwrap().unwrap_err().contains("too long"));
    }
}
