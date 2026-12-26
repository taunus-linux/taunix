//! taunus-linkd (OpenRC service, user taunus-link). Options for tests: --dir, --socket,
//! --authd-key, --uid, --name.
use std::path::PathBuf;
use std::time::{Duration, Instant};
use taunus_companion_ipc::Info;
use taunus_link::conn::Shared;
use taunus_link::hub::{Hub, Settings};
use taunus_link::store::{self, Store};
use taunus_link::{local, serve, SESSION_UID};

struct Options {
    dir: PathBuf,
    socket: PathBuf,
    authd_key: PathBuf,
    uid: u32,
    name: Option<String>,
}

fn options() -> Result<Options, String> {
    let mut o = Options {
        dir: "/data/link".into(),
        socket: taunus_companion_ipc::SOCKET.into(),
        authd_key: taunus_core::attest::PUBLIC_KEY_FILE.into(),
        uid: SESSION_UID,
        name: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().ok_or_else(|| format!("{a} needs a value"))?;
        match a.as_str() {
            "--dir" => o.dir = v.into(),
            "--socket" => o.socket = v.into(),
            "--authd-key" => o.authd_key = v.into(),
            "--uid" => o.uid = v.parse().map_err(|_| "bad uid")?,
            "--name" => o.name = Some(v),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    Ok(o)
}

fn run() -> Result<(), String> {
    let o = options()?;
    // authd answers linkd for the setup phone only while nobody can read or trace this process
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    unsafe { libc::umask(0o077) };
    let profile = taunus_device::get().ok();
    let name = o
        .name
        .clone()
        .or_else(|| profile.map(|p| p.name.clone()))
        .unwrap_or_else(|| "Taunus".into());
    let form = profile.map_or("tab", |p| p.form_factor.as_str()).to_string();
    let build = std::fs::read_to_string("/etc/taunus-build")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let store = Store::open(&o.dir)?;
    let info = Info {
        name: name.clone(),
        form,
        lang: "en".into(),
        font: "Poppins".into(),
        ..Default::default()
    };
    let hub = Hub::new(
        store,
        Settings {
            authd_key: o.authd_key.clone(),
            authd: taunus_core::authd::request,
            build,
            info,
        },
    );
    eprintln!(
        "taunus-linkd: {} build, device {}",
        taunus_core::build_type(),
        hub.fingerprint().hex()
    );
    let shared = Shared::new(hub)?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let tasks = tokio::task::LocalSet::new();
    rt.block_on(tasks.run_until(async {
        let listener =
            local::bind(&o.socket).map_err(|e| format!("{}: {e}", o.socket.display()))?;
        tokio::task::spawn_local(local::serve(shared.clone(), listener, o.uid));
        tokio::task::spawn_local(serve::run(shared.clone(), name));
        let mut second = tokio::time::interval(Duration::from_secs(1));
        let mut n: u64 = 0;
        loop {
            second.tick().await;
            let mut hub = shared.hub();
            hub.tick(Instant::now());
            if n.is_multiple_of(3600) {
                hub.expire(store::now());
            }
            n += 1;
        }
    }))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("taunus-linkd: {e}");
        std::process::exit(1);
    }
}
