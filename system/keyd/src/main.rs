//! taunus-keyd: the key service. Runs as root, so the keys are out of reach of the user's programs.
//!
//! A program asks for a key by name on `/run/taunus-keyd.sock` ("browser\n") and gets 32 bytes
//! back, but only when it is the program that key belongs to (`browser` →
//! /usr/local/bin/taunus-webview) and nothing else is inside it:
//!   - /proc/PID/exe is that program,
//!   - nobody traces it (TracerPid 0),
//!   - it is non-dumpable (other programs of the user can neither ptrace it nor read its memory),
//!   - all its executable mappings are files of root (or of the service's own user), writable by no
//!     one else (no LD_PRELOAD from the home directory).
//!
//! Keys are per uid, made on first use: /data/keys/UID/NAME (root, 0600).
//! The service checks the caller, says `ready`, and takes the name only after that and only from
//! that process (verify::request: a program cannot connect, then turn into the right one and let a
//! child ask).
//!
//! `taunus-keyd [--dir D] [--socket S] [--allow NAME=PATH]...` serves; `taunus-keyd --get NAME`
//! asks (prints hex) and is what every other program looks like to the service, so it is refused.
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use taunus_keyd::verify::{self, verify};

const SOCKET: &str = "/run/taunus-keyd.sock";

struct Conf {
    dir: PathBuf,
    socket: PathBuf,
    allow: Vec<(String, PathBuf)>,
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut c = Conf {
        dir: "/data/keys".into(),
        socket: SOCKET.into(),
        allow: vec![("browser".into(), "/usr/local/bin/taunus-webview".into())],
    };
    let mut i = 0;
    while i < a.len() {
        let v = a.get(i + 1).cloned().unwrap_or_default();
        match a[i].as_str() {
            "--get" => {
                let sock = std::env::var("TAUNUS_KEYD_SOCKET").unwrap_or_else(|_| SOCKET.into());
                match get(Path::new(&sock), &v) {
                    Ok(k) => {
                        println!("{}", k.iter().map(|b| format!("{b:02x}")).collect::<String>())
                    }
                    Err(e) => {
                        eprintln!("taunus-keyd: {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            "--dir" => c.dir = v.into(),
            "--socket" => c.socket = v.into(),
            "--allow" => {
                let (n, p) = v.split_once('=').unwrap_or((&v, ""));
                c.allow.retain(|(m, _)| m != n);
                c.allow.push((n.into(), p.into()));
            }
            x => {
                eprintln!("taunus-keyd: unknown argument {x}");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    if let Err(e) = serve(&c) {
        eprintln!("taunus-keyd: {e}");
        std::process::exit(1);
    }
}

/// The client side (what taunus-webview does too).
fn get(sock: &Path, name: &str) -> Result<[u8; 32], String> {
    let mut s = UnixStream::connect(sock).map_err(|e| format!("{}: {e}", sock.display()))?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut hello = [0u8; 6];
    s.read_exact(&mut hello).map_err(|_| "refused".to_string())?;
    if &hello != b"ready\n" {
        return Err("refused".into());
    }
    writeln!(s, "{name}").map_err(|e| e.to_string())?;
    let mut k = [0u8; 32];
    s.read_exact(&mut k).map_err(|_| "refused".to_string())?;
    Ok(k)
}

fn serve(c: &Conf) -> std::io::Result<()> {
    unsafe { libc::umask(0o077) };
    std::fs::create_dir_all(&c.dir)?;
    std::fs::set_permissions(&c.dir, std::fs::Permissions::from_mode(0o700))?;
    let _ = std::fs::remove_file(&c.socket);
    let l = UnixListener::bind(&c.socket)?;
    // anyone may ask; the answer depends on who asks
    std::fs::set_permissions(&c.socket, std::fs::Permissions::from_mode(0o666))?;
    eprintln!("taunus-keyd: serving on {}", c.socket.display());
    for s in l.incoming() {
        let Ok(mut s) = s else { continue };
        s.set_read_timeout(Some(Duration::from_secs(2))).ok();
        s.set_write_timeout(Some(Duration::from_secs(2))).ok();
        match answer(c, &s) {
            Ok(k) => {
                let _ = s.write_all(&k);
            }
            Err(e) => eprintln!("taunus-keyd: refused: {e}"),
        }
    }
    Ok(())
}

fn answer(c: &Conf, s: &UnixStream) -> Result<[u8; 32], String> {
    // the program that is allowed some key; the name it asks for must be one of its own
    let deadline = Instant::now() + Duration::from_secs(2);
    let (exe, uid, name) = verify::request(s, 64, deadline, |pid| {
        let mut why = String::from("no program with keys");
        for (_, exe) in &c.allow {
            match verify(pid, exe) {
                Ok(()) => return Ok(exe.clone()),
                Err(e) => why = format!("pid {pid}: {e}"),
            }
        }
        Err(why)
    })?;
    if !c.allow.iter().any(|(n, p)| *n == name && *p == exe) {
        return Err(format!("{} may not have key {name:?}", exe.display()));
    }
    key(&c.dir, uid, &name).map_err(|e| format!("key {name}: {e}"))
}

fn key(dir: &Path, uid: u32, name: &str) -> std::io::Result<[u8; 32]> {
    let d = dir.join(uid.to_string());
    std::fs::create_dir_all(&d)?;
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    let p = d.join(name);
    if let Ok(b) = std::fs::read(&p) {
        if let Ok(k) = <[u8; 32]>::try_from(b.as_slice()) {
            return Ok(k);
        }
    }
    let mut k = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut k)?;
    let tmp = d.join(format!(".{name}.tmp"));
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&k)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &p)?;
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use taunus_keyd::verify::trusted;

    #[test]
    fn a_dumpable_process_is_refused() {
        // this test process is dumpable and is not taunus-webview
        let e = verify(std::process::id() as i32, Path::new("/usr/local/bin/taunus-webview"))
            .unwrap_err();
        assert!(e.contains("dumpable"), "{e}");
    }

    #[test]
    fn keys_are_stable_and_private() {
        let dir = std::env::temp_dir().join(format!("taunus-keyd-{}", std::process::id()));
        let a = key(&dir, 1000, "browser").unwrap();
        assert_eq!(a, key(&dir, 1000, "browser").unwrap());
        assert_ne!(a, key(&dir, 1001, "browser").unwrap());
        assert_ne!(a, key(&dir, 1000, "other").unwrap());
        let m = std::fs::metadata(dir.join("1000/browser")).unwrap();
        assert_eq!(m.mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn code_from_a_writable_place_is_not_trusted() {
        let f = std::env::temp_dir().join(format!("taunus-keyd-w-{}", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(trusted(&f).unwrap_err().contains("writable"));
        std::fs::remove_file(&f).unwrap();
    }
}
