//! The sandbox a skill runs in (docs/SKILLS.md, "Isolation"). skillsd starts itself as
//! `taunus-skillsd --sandbox <skill dir> <entry> <sdk dir> <data dir|->`: a fresh single-threaded
//! process, so it may set up namespaces and mounts between fork and exec. It enters new user,
//! mount, pid, net, ipc, uts and cgroup namespaces, builds a root of only /usr and /lib
//! (read-only), the skill at /skill and the SDK at /sdk (read-only), /tmp, three devices and, with
//! the storage permission, /data; then limits, no_new_privs, the seccomp filter (seccomp.rs) and
//! Ruby. The net namespace has no interface at all, and nothing of the user's files, sockets or
//! devices is there.
use std::ffi::CString;
use std::path::Path;

fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL in paths")
}

fn check(r: libc::c_int, what: &str) -> Result<(), String> {
    if r < 0 {
        Err(format!("{what}: {}", std::io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

fn mount(
    src: Option<&str>,
    target: &str,
    fstype: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) -> Result<(), String> {
    let (s, f, d) = (src.map(cstr), fstype.map(cstr), data.map(cstr));
    let t = cstr(target);
    let p = |c: &Option<CString>| c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    check(
        unsafe { libc::mount(p(&s), t.as_ptr(), p(&f), flags, p(&d) as *const libc::c_void) },
        &format!("mount {target}"),
    )
}

/// The flags a bind's mount already has: a remount inside a user namespace must keep them (they are
/// locked).
fn kept_flags(path: &str) -> libc::c_ulong {
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(cstr(path).as_ptr(), &mut st) } != 0 {
        return 0;
    }
    let mut f = 0;
    for (st_flag, ms) in [
        (libc::ST_NOSUID, libc::MS_NOSUID),
        (libc::ST_NODEV, libc::MS_NODEV),
        (libc::ST_NOEXEC, libc::MS_NOEXEC),
        (libc::ST_NOATIME, libc::MS_NOATIME),
        (libc::ST_NODIRATIME, libc::MS_NODIRATIME),
    ] {
        if st.f_flag & st_flag != 0 {
            f |= ms;
        }
    }
    f
}

/// `from` at `to` (a folder or file in the new root), read-only unless `rw`.
fn bind(from: &str, to: &str, rw: bool) -> Result<(), String> {
    if Path::new(from).is_dir() {
        std::fs::create_dir_all(to).map_err(|e| format!("{to}: {e}"))?;
    } else {
        std::fs::write(to, b"").map_err(|e| format!("{to}: {e}"))?;
    }
    mount(Some(from), to, None, libc::MS_BIND | libc::MS_REC, None)?;
    let ro = if rw { 0 } else { libc::MS_RDONLY };
    mount(
        None,
        to,
        None,
        libc::MS_BIND | libc::MS_REMOUNT | libc::MS_NOSUID | ro | kept_flags(to),
        None,
    )
}

fn write(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))
}

/// (a macro: the resource's type differs between glibc and musl)
macro_rules! limit {
    ($res:expr, $n:expr) => {{
        let l = libc::rlimit { rlim_cur: $n, rlim_max: $n };
        unsafe { libc::setrlimit($res, &l) };
    }};
}

/// The sandbox side; returns only on failure (it ends in Ruby, or exits with Ruby's status).
pub fn run(args: &[String]) -> String {
    let [skill, entry, sdk, data] = args else {
        return "usage: --sandbox <skill dir> <entry> <sdk dir> <data dir|->".into();
    };
    match setup(skill, entry, sdk, data) {
        Ok(never) => match never {},
        Err(e) => e,
    }
}

enum Never {}

fn setup(skill: &str, entry: &str, sdk: &str, data: &str) -> Result<Never, String> {
    enter_namespaces()?;
    mount(None, "/", None, libc::MS_REC | libc::MS_PRIVATE, None)?;
    let (held, binds) = hold_sources(skill, sdk, data)?;
    build_root(held, &binds)?;
    confine()?;
    exec_ruby(entry)
}

/// New namespaces; returns in their first process, the parent waits for it and exits.
fn enter_namespaces() -> Result<(), String> {
    // ends with skillsd
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let ns = libc::CLONE_NEWUSER
        | libc::CLONE_NEWNS
        | libc::CLONE_NEWPID
        | libc::CLONE_NEWNET
        | libc::CLONE_NEWIPC
        | libc::CLONE_NEWUTS
        | libc::CLONE_NEWCGROUP;
    check(unsafe { libc::unshare(ns) }, "unshare")?;
    // inside: uid 1000 (not 0), so Ruby's exec leaves no capabilities
    write("/proc/self/setgroups", "deny")?;
    write("/proc/self/uid_map", &format!("1000 {uid} 1"))?;
    write("/proc/self/gid_map", &format!("1000 {gid} 1"))?;
    // the first child is pid 1 of the new pid namespace: when it ends, everything in there ends
    let pid = unsafe { libc::fork() };
    check(pid, "fork")?;
    if pid > 0 {
        let mut status = 0;
        unsafe { libc::waitpid(pid, &mut status, 0) };
        std::process::exit(if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else {
            128 + libc::WTERMSIG(status)
        });
    }
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
    Ok(())
}

/// (path of the held file, place in the new root, writable)
type Binds = Vec<(String, String, bool)>;

/// What goes into the new root, each source held open.
fn hold_sources(skill: &str, sdk: &str, data: &str) -> Result<(Vec<std::fs::File>, Binds), String> {
    // the sources are held open first: the new root is built on /tmp, which may hide them (a skill
    // under /tmp)
    let mut held = Vec::new();
    let mut hold = |p: &str| -> Result<String, String> {
        let f = std::fs::File::open(p).or_else(|_| {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH).open(p)
        });
        let f = f.map_err(|e| format!("{p}: {e}"))?;
        let path = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&f));
        held.push(f);
        Ok(path)
    };
    let mut binds = Binds::new();
    for d in ["usr", "lib", "lib64"] {
        let from = format!("/{d}");
        if Path::new(&from).exists() {
            binds.push((hold(&from)?, d.into(), false));
        }
    }
    binds.push((hold(skill)?, "skill".into(), false));
    binds.push((hold(sdk)?, "sdk".into(), false));
    if data != "-" {
        binds.push((hold(data)?, "data".into(), true));
    }
    for d in ["null", "zero", "urandom"] {
        binds.push((hold(&format!("/dev/{d}"))?, format!("dev/{d}"), true));
    }
    Ok((held, binds))
}

/// Builds the new root on /tmp, pivots into it and makes it read-only; ends in /skill.
fn build_root(held: Vec<std::fs::File>, binds: &Binds) -> Result<(), String> {
    let r = "/tmp";
    mount(
        Some("tmpfs"),
        r,
        Some("tmpfs"),
        libc::MS_NOSUID | libc::MS_NODEV,
        Some("size=1m,mode=0755"),
    )?;
    std::fs::create_dir_all(format!("{r}/dev")).map_err(|e| e.to_string())?;
    for (from, to, rw) in binds {
        bind(from, &format!("{r}/{to}"), *rw)?;
    }
    drop(held);
    std::fs::create_dir_all(format!("{r}/tmp")).map_err(|e| e.to_string())?;
    mount(
        Some("tmpfs"),
        &format!("{r}/tmp"),
        Some("tmpfs"),
        libc::MS_NOSUID | libc::MS_NODEV,
        Some("size=16m,mode=0777"),
    )?;
    std::fs::create_dir_all(format!("{r}/old")).map_err(|e| e.to_string())?;
    let (new, old) = (cstr(r), cstr(&format!("{r}/old")));
    check(
        unsafe { libc::syscall(libc::SYS_pivot_root, new.as_ptr(), old.as_ptr()) } as libc::c_int,
        "pivot_root",
    )?;
    check(unsafe { libc::chdir(cstr("/").as_ptr()) }, "chdir")?;
    check(unsafe { libc::umount2(cstr("/old").as_ptr(), libc::MNT_DETACH) }, "umount old root")?;
    let _ = std::fs::remove_dir("/old");
    mount(
        None,
        "/",
        None,
        libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV,
        None,
    )?;
    let host = b"skill";
    unsafe { libc::sethostname(host.as_ptr() as *const libc::c_char, host.len()) };
    check(unsafe { libc::chdir(cstr("/skill").as_ptr()) }, "chdir /skill")?;
    Ok(())
}

/// Limits, no open files but stdio, no_new_privs and the seccomp filter.
fn confine() -> Result<(), String> {
    limit!(libc::RLIMIT_AS, 1 << 30);
    limit!(libc::RLIMIT_CPU, 10);
    limit!(libc::RLIMIT_NOFILE, 64);
    limit!(libc::RLIMIT_FSIZE, 16 << 20);
    limit!(libc::RLIMIT_CORE, 0);
    // nothing but stdin, stdout and stderr
    unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) };
    check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, "no_new_privs")?;
    crate::seccomp::apply()
}

/// Replaces this process with Ruby; returns only if that failed.
fn exec_ruby(entry: &str) -> Result<Never, String> {
    let argv =
        [cstr("ruby"), cstr("-I"), cstr("/sdk"), cstr("--"), cstr(&format!("/skill/{entry}"))];
    let envp =
        [cstr("PATH=/usr/bin"), cstr("HOME=/tmp"), cstr("TMPDIR=/tmp"), cstr("LANG=C.UTF-8")];
    let mut a: Vec<*const libc::c_char> = argv.iter().map(|c| c.as_ptr()).collect();
    a.push(std::ptr::null());
    let mut e: Vec<*const libc::c_char> = envp.iter().map(|c| c.as_ptr()).collect();
    e.push(std::ptr::null());
    unsafe { libc::execve(cstr("/usr/bin/ruby").as_ptr(), a.as_ptr(), e.as_ptr()) };
    Err(format!("ruby: {}", std::io::Error::last_os_error()))
}
