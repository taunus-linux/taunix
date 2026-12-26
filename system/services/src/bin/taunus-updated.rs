//! taunus-updated: over-the-air system updates (docs/OTA.md). Root, started by OpenRC.
//!
//! Settings › About asks on /run/taunus-updated.sock, one line, answered with one JSON status line:
//!   status   what it is doing now
//!   check    fetch <base>/<device>/stable/latest.json (+ .sig), verify, compare with the running
//!   build
//!   install  download the offered image to /data/update, check it twice, hand it to taunus-flash
//!   (which reboots)
//! Only the session user and root may ask. Nothing unsigned is parsed, nothing older or for another
//! device is taken (taunus_system::update::judge), so a caller that tricks it gains nothing but the
//! restart of a signed update.
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use taunus_system::update::{self, Manifest, Phase, Status, Verdict};
use taunus_system::{flash, log, log_failure, write_atomic};

const TAG: &str = "taunus-updated";
const FLASH: &str = "/usr/local/sbin/taunus-flash";

struct Daemon {
    status: Mutex<Status>,
    offered: Mutex<Option<Manifest>>,
    device: String,
    base: String,
}

type Shared = Arc<Daemon>;

fn running_build() -> String {
    std::fs::read_to_string("/etc/taunus-build").map(|s| s.trim().to_string()).unwrap_or_default()
}

impl Daemon {
    fn set(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
    }

    fn fail(&self, why: impl Into<String>) {
        let why = why.into();
        log(TAG, &format!("failed: {why}"));
        self.set(|s| {
            s.phase = Phase::Error;
            s.error = why;
        });
    }

    /// Starts `job` unless one is running; false then.
    fn start(self: &Shared, from: &[Phase], now: Phase, job: fn(&Shared)) -> bool {
        {
            let mut s = self.status.lock().unwrap();
            if !from.contains(&s.phase) {
                return false;
            }
            s.phase = now;
            s.error.clear();
            s.percent = 0;
        }
        let d = self.clone();
        std::thread::spawn(move || job(&d));
        true
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn get_small(ag: &ureq::Agent, url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut r = ag.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    r.body_mut().with_config().limit(max).read_to_vec().map_err(|e| format!("{url}: {e}"))
}

fn check(d: &Shared) {
    let r = (|| -> Result<(Manifest, Verdict), String> {
        let ag = agent(Duration::from_secs(30));
        let url = format!("{}/{}/stable/latest.json", d.base, d.device);
        let man = get_small(&ag, &url, 64 * 1024)?;
        let sig = String::from_utf8(get_small(&ag, &format!("{url}.sig"), 1024)?)
            .map_err(|_| "the signature is not text")?;
        let key = std::fs::read_to_string(update::KEY_FILE)
            .map_err(|e| format!("{}: {e}", update::KEY_FILE))?;
        let m = update::verify(&man, &sig, &key)?;
        let v = update::judge(&m, &d.device, &running_build())?;
        Ok((m, v))
    })();
    match r {
        Ok((m, Verdict::Newer)) => {
            log(TAG, &format!("{} is available ({})", m.version, m.build));
            d.set(|s| {
                s.phase = Phase::Available;
                s.version = m.version.clone();
                s.size = m.image.size;
            });
            *d.offered.lock().unwrap() = Some(m);
        }
        Ok((_, Verdict::UpToDate)) => d.set(|s| s.phase = Phase::UpToDate),
        Err(e) => d.fail(e),
    }
}

fn free_bytes(path: &str) -> Option<u64> {
    let p = std::ffi::CString::new(path).ok()?;
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(p.as_ptr(), &mut v) } == 0)
        .then(|| v.f_bavail as u64 * v.f_frsize as u64)
}

fn install(d: &Shared) {
    let Some(m) = d.offered.lock().unwrap().clone() else { return d.fail("nothing is offered") };
    if let Err(e) = download(d, &m).and_then(|_| flash_it()) {
        let _ = std::fs::remove_dir_all(update::DIR);
        return d.fail(e);
    }
    d.set(|s| s.phase = Phase::Installing);
}

/// The image into /data/update, its sha256 checked against the signed manifest, then what
/// taunus-flash expects.
fn download(d: &Shared, m: &Manifest) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if !taunus_system::mountpoint(Path::new("/data")) {
        return Err("/data is not mounted".into());
    }
    let need = m.image.size + m.image.size / 8 + (64 << 20);
    if free_bytes("/data").is_some_and(|f| f < need) {
        return Err(format!("not enough space on the device: {} MB needed", need >> 20));
    }
    let dir = Path::new(update::DIR);
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| e.to_string())?;
    let url = update::url(&d.base, &d.device, &m.version, &m.image.file);
    log(TAG, &format!("downloading {url}"));
    let mut r =
        agent(Duration::from_secs(4 * 3600)).get(&url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut body = r.body_mut().with_config().limit(m.image.size + 1).reader();
    let mut out = std::fs::File::create(dir.join("system.img.gz")).map_err(|e| e.to_string())?;
    let (mut sum, mut got, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 20]);
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("download: {e}"))?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| format!("writing the download: {e}"))?;
        got += n as u64;
        d.set(|s| s.percent = (got * 100 / m.image.size).min(100) as u8);
    }
    out.sync_all().map_err(|e| e.to_string())?;
    d.set(|s| s.phase = Phase::Verifying);
    if got != m.image.size || flash::hex(&sum.finalize()) != m.image.sha256 {
        return Err("the download does not match the signed manifest".into());
    }
    // what taunus-flash checks after unpacking, from the signed manifest
    write_atomic(
        &dir.join("system.sha256"),
        format!("{}  system.img\n", m.image.image_sha256).as_bytes(),
        0o600,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn flash_it() -> Result<(), String> {
    // its own session: it stops the services, this one included
    Command::new("setsid")
        .arg(FLASH)
        .arg(update::DIR)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{FLASH}: {e}"))
}

fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    (r == 0).then_some(cred.uid)
}

fn client(d: Shared, mut s: UnixStream, session_uid: Option<u32>) {
    let uid = peer_uid(&s);
    if uid != Some(0) && uid != session_uid {
        return;
    }
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    if BufReader::new(&s).take(64).read_line(&mut line).is_err() {
        return;
    }
    match line.trim() {
        "check" => {
            d.start(
                &[Phase::Idle, Phase::Available, Phase::UpToDate, Phase::Error],
                Phase::Checking,
                check,
            );
        }
        "install" => {
            d.start(&[Phase::Available], Phase::Downloading, install);
        }
        _ => {}
    }
    let st = d.status.lock().unwrap().clone();
    let _ = writeln!(s, "{}", serde_json::to_string(&st).unwrap_or_default());
}

fn main() {
    let profile = taunus_system::profile(TAG);
    let base = std::env::var("TAUNUS_UPDATE_URL")
        .unwrap_or_else(|_| update::BASE_URL.into())
        .trim_end_matches('/')
        .to_string();
    let d: Shared = Arc::new(Daemon {
        status: Mutex::new(Status { running: running_build(), ..Default::default() }),
        offered: Mutex::new(None),
        device: profile.id.clone(),
        base,
    });
    let _ = std::fs::remove_file(update::SOCKET);
    let l = UnixListener::bind(update::SOCKET).unwrap_or_else(|e| {
        log(TAG, &format!("{}: {e}", update::SOCKET));
        std::process::exit(1)
    });
    let mode = std::fs::Permissions::from_mode(0o666);
    log_failure(TAG, update::SOCKET, std::fs::set_permissions(update::SOCKET, mode));
    log(TAG, &format!("ready: {} at {}", d.device, d.base));
    let session_uid = taunus_system::user(taunus_system::SESSION_USER).map(|u| u.0);
    for s in l.incoming().flatten() {
        let d = d.clone();
        std::thread::spawn(move || client(d, s, session_uid));
    }
}
