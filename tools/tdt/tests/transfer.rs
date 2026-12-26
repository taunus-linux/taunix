//! End to end on loopback: real tdtd (user and root instance) and the real tdt binary, a throw-away
//! config directory with this test's key already authorised, and the root daemon's authorization
//! (as taunus-authd writes it). Covers push/pull of files and directories, paths with spaces,
//! modes, the root daemon's refusals.
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tdt::keys::{hex, host_key};

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A stand-in for taunus-shell's control socket in `run`: answers `state` with the lock line in
/// `run/lock`.
fn fake_shell(run: &Path) {
    use std::io::{Read, Write};
    let l = std::os::unix::net::UnixListener::bind(run.join("taunus-shell.sock")).unwrap();
    let lock = run.join("lock");
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut q = String::new();
            let _ = c.read_to_string(&mut q);
            if q == "state" {
                let _ = write!(
                    c,
                    "state home under home\n{}\n",
                    fs::read_to_string(&lock).unwrap_or_default().trim()
                );
            }
        }
    });
}

fn start(config: &Path, port: u16, root: bool) -> Daemon {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tdtd"));
    cmd.env("TDTD_BIND", format!("127.0.0.1:{port}"))
        .env("TDTD_CONFIG", config)
        .env("TDTD_AUTH", config.join("rootdebug"));
    cmd.env("XDG_RUNTIME_DIR", config.join("run"));
    if root {
        cmd.arg("--root");
    }
    let d = Daemon(cmd.stdin(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let t0 = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t0.elapsed() < Duration::from_secs(5), "daemon did not start");
        sleep(Duration::from_millis(50));
    }
    d
}

struct Env {
    home: PathBuf,
    work: PathBuf,
}

impl Env {
    fn tdt(&self, port: u16, args: &[&str]) -> (i32, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_tdt"))
            .env("XDG_CONFIG_HOME", &self.home)
            .arg("-H")
            .arg(format!("127.0.0.1:{port}"))
            .args(args)
            .current_dir(&self.work)
            .output()
            .unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }
}

#[test]
fn push_pull_and_root_mode() {
    let base = std::env::temp_dir().join(format!("tdt-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (home, config, work, device) =
        (base.join("home"), base.join("device-config"), base.join("work"), base.join("device"));
    for d in [&home, &config, &work, &device] {
        fs::create_dir_all(d).unwrap();
    }
    // this computer's key, authorised on the "device" and for rooted debugging (never runs out)
    std::env::set_var("XDG_CONFIG_HOME", &home);
    let key = host_key().unwrap();
    let hexkey = hex(&key.verifying_key().to_bytes());
    fs::write(config.join("tdt-authorized"), format!("{hexkey} test\n")).unwrap();
    let auth = config.join("rootdebug");
    fs::write(&auth, format!("expires 0\nkey {hexkey}\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&auth, fs::Permissions::from_mode(0o644)).unwrap();
    let env = Env { home, work: work.clone() };
    let run = config.join("run");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("lock"), "lock unlocked").unwrap();
    fake_shell(&run);

    let (user_port, root_port) = (free_port(), free_port());
    let _user = start(&config, user_port, false);
    let _root = start(&config, root_port, true);
    let dev = device.to_str().unwrap();

    // a file with spaces in its name, executable; lands under its own name in an existing directory
    let src = work.join("a file.sh");
    fs::write(&src, "#!/bin/sh\necho hi\n").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o750)).unwrap();
    let (code, _, err) = env.tdt(user_port, &["push", src.to_str().unwrap(), dev]);
    assert_eq!(code, 0, "push file: {err}");
    let pushed = device.join("a file.sh");
    assert_eq!(fs::read_to_string(&pushed).unwrap(), "#!/bin/sh\necho hi\n");
    assert_eq!(fs::metadata(&pushed).unwrap().permissions().mode() & 0o777, 0o750);
    assert!(!device.join("a file.sh.tdt-part").exists());

    // to an explicit new name, overwriting
    fs::write(&src, "second\n").unwrap();
    let renamed = device.join("renamed.txt");
    assert_eq!(
        env.tdt(user_port, &["push", src.to_str().unwrap(), renamed.to_str().unwrap()]).0,
        0
    );
    assert_eq!(fs::read_to_string(&renamed).unwrap(), "second\n");

    // big file (many frames), pulled back byte for byte
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 31 % 251) as u8).collect();
    fs::write(work.join("big.bin"), &big).unwrap();
    assert_eq!(env.tdt(user_port, &["push", "big.bin", dev]).0, 0);
    let back = work.join("back");
    fs::create_dir_all(&back).unwrap();
    let (code, _, err) = env.tdt(
        user_port,
        &["pull", device.join("big.bin").to_str().unwrap(), back.to_str().unwrap()],
    );
    assert_eq!(code, 0, "pull file: {err}");
    assert_eq!(fs::read(back.join("big.bin")).unwrap(), big);

    // a directory tree
    let tree = work.join("tree");
    fs::create_dir_all(tree.join("sub dir")).unwrap();
    fs::write(tree.join("one.txt"), "1").unwrap();
    fs::write(tree.join("sub dir/two.txt"), "2").unwrap();
    assert_eq!(env.tdt(user_port, &["push", "tree", dev]).0, 0);
    assert_eq!(fs::read_to_string(device.join("tree/sub dir/two.txt")).unwrap(), "2");
    let out = work.join("out");
    let (code, _, err) =
        env.tdt(user_port, &["pull", device.join("tree").to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(code, 0, "pull dir: {err}");
    assert_eq!(fs::read_to_string(out.join("one.txt")).unwrap(), "1");
    assert_eq!(fs::read_to_string(out.join("sub dir/two.txt")).unwrap(), "2");

    // several items into a new directory (trailing slash added by the client)
    let multi = device.join("multi");
    assert_eq!(env.tdt(user_port, &["push", "tree", "big.bin", multi.to_str().unwrap()]).0, 0);
    assert!(multi.join("tree/one.txt").exists() && multi.join("big.bin").exists());

    // errors: missing source / remote path, unwritable destination
    assert_ne!(env.tdt(user_port, &["push", "nope", dev]).0, 0);
    let (code, _, err) = env.tdt(user_port, &["pull", "/definitely/not/here", "."]);
    assert_ne!(code, 0);
    assert!(err.contains("No such file"), "{err}");
    assert_ne!(env.tdt(user_port, &["push", "big.bin", "/proc/nope/x"]).0, 0);

    // a local read error must not leave a truncated file behind (reading /proc/self/mem fails)
    let (code, _, err) = env.tdt(user_port, &["push", "/proc/self/mem", dev]);
    assert_ne!(code, 0, "unreadable file: {err}");
    assert!(!device.join("mem").exists());
    // neither must a failing tar (root reads everything, so only for other users)
    let locked_tree = work.join("locked-tree");
    fs::create_dir_all(&locked_tree).unwrap();
    fs::write(locked_tree.join("secret"), "s").unwrap();
    fs::set_permissions(locked_tree.join("secret"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(locked_tree.join("secret")).is_err() {
        let (code, _, err) = env.tdt(user_port, &["push", "locked-tree", dev]);
        assert_ne!(code, 0, "unreadable file in a directory: {err}");
    }

    // exec still works next to the new verbs
    let (code, out, _) = env.tdt(user_port, &["shell", "echo", "alive"]);
    assert_eq!((code, out.trim()), (0, "alive"));

    // release builds: while the device is locked only `info` (tdt devices), and it says so
    fs::write(run.join("lock"), "lock locked").unwrap();
    let (code, out, err) = env.tdt(user_port, &["shell", "echo", "alive"]);
    let (dcode, dout, _) = env.tdt(user_port, &["devices"]);
    assert_eq!(dcode, 0);
    if cfg!(feature = "debug-build") {
        assert_eq!((code, out.trim()), (0, "alive"));
    } else {
        assert_ne!(code, 0);
        assert!(err.contains("locked"), "{err}");
        assert!(dout.contains("locked"), "{dout}");
        assert_ne!(env.tdt(user_port, &["push", "big.bin", dev]).0, 0);
    }
    // the root daemon asks too (release)
    assert_eq!(
        env.tdt(root_port, &["--root", "shell", "true"]).0 == 0,
        cfg!(feature = "debug-build")
    );
    // no shell to ask: refused too
    fs::write(run.join("lock"), "").unwrap();
    assert_eq!(env.tdt(user_port, &["shell", "true"]).0 == 0, cfg!(feature = "debug-build"));
    fs::write(run.join("lock"), "lock unlocked").unwrap();
    assert_eq!(env.tdt(user_port, &["shell", "true"]).0, 0);

    // root daemon: same transfers, no screenshot/input, refuses another key, when it ran out and
    // when it is off
    assert_eq!(env.tdt(root_port, &["--root", "push", "big.bin", dev]).0, 0);
    let (code, out, _) = env.tdt(root_port, &["--root", "shell", "echo", "rooted"]);
    assert_eq!((code, out.trim()), (0, "rooted"));
    let (code, _, err) = env.tdt(root_port, &["tap", "1", "2"]);
    assert_ne!(code, 0, "tap must not exist on the root connection: {err}");

    let stranger = base.join("stranger");
    let strange_env = Env { home: stranger, work: work.clone() };
    let (code, _, err) = strange_env.tdt(root_port, &["--root", "shell", "true"]);
    assert_ne!(code, 0);
    assert!(err.contains("not the one"), "{err}");

    // settings.json and the allowed computers are the session user's: they do not matter to the
    // root daemon
    fs::write(config.join("settings.json"), r#"{"developer": false, "developer_root": false}"#)
        .unwrap();
    fs::write(config.join("tdt-authorized"), "").unwrap();
    assert_eq!(env.tdt(root_port, &["--root", "shell", "true"]).0, 0);

    fs::write(&auth, format!("expires 1\nkey {hexkey}\n")).unwrap();
    let (code, _, err) = env.tdt(root_port, &["--root", "shell", "true"]);
    assert_ne!(code, 0);
    assert!(err.contains("run out"), "{err}");

    // a file others may write is no authorization
    fs::write(&auth, format!("expires 0\nkey {hexkey}\n")).unwrap();
    fs::set_permissions(&auth, fs::Permissions::from_mode(0o666)).unwrap();
    let (code, _, err) = env.tdt(root_port, &["--root", "shell", "true"]);
    assert_ne!(code, 0);
    assert!(err.contains("off"), "{err}");

    fs::remove_file(&auth).unwrap();
    let (code, _, err) = env.tdt(root_port, &["--root", "shell", "true"]);
    assert_ne!(code, 0);
    assert!(err.contains("off"), "{err}");
    let _ = fs::remove_dir_all(&base);
}
