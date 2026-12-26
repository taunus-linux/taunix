//! Talking to `ldropd` over D-Bus, on threads of their own.
use super::card::{clean, Phase, Problem, Share};
use crate::with;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use zbus::blocking::{proxy::Builder, Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const BUS: &str = "org.ldrop.Ldrop1";
const ROOT: &str = "/org/ldrop/Ldrop1";
const MANAGER: &str = "org.ldrop.Ldrop1.Manager";
const TRANSFER: &str = "org.ldrop.Ldrop1.Transfer";
/// How often a transfer is looked at: its state and how far it is.
const POLL: Duration = Duration::from_millis(400);

/// What to do about a share.
pub enum Call {
    Accept(PathBuf),
    Reject,
    Cancel,
}

fn proxy<'a>(conn: &Connection, path: &str, interface: &'a str) -> zbus::Result<Proxy<'a>> {
    Builder::new(conn)
        .destination(BUS)?
        .path(path.to_string())?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
}

fn name_of(dict: &HashMap<String, OwnedValue>) -> String {
    dict.get("name").and_then(|v| v.downcast_ref::<&str>().ok()).map(clean).unwrap_or_default()
}

fn read(conn: &Connection, transfer: OwnedObjectPath) -> zbus::Result<Share> {
    let t = proxy(conn, transfer.as_str(), TRANSFER)?;
    let peer: HashMap<String, OwnedValue> = t.get_property("Peer")?;
    let items: Vec<HashMap<String, OwnedValue>> = t.get_property("Items")?;
    let folder = PathBuf::from(proxy(conn, ROOT, MANAGER)?.get_property::<String>("DownloadDir")?);
    // there from the first question on, so it can be chosen
    let _ = std::fs::create_dir_all(&folder);
    Ok(Share {
        phase: Phase::Asking,
        from: name_of(&peer),
        pin: t.get_property("Pin")?,
        files: items.iter().map(name_of).collect(),
        bytes: t.get_property("BytesTotal")?,
        folder,
        transfer,
    })
}

/// Waits for requests.
pub fn start() {
    std::thread::spawn(|| {
        if let Err(e) = listen() {
            eprintln!("taunus-shell: quick share: {e}");
        }
    });
}

fn listen() -> zbus::Result<()> {
    let conn = Connection::session()?;
    // also while ldropd is not running yet
    for signal in proxy(&conn, ROOT, MANAGER)?.receive_signal("IncomingRequest")? {
        let share = signal
            .body()
            .deserialize::<OwnedObjectPath>()
            .map_err(zbus::Error::from)
            .and_then(|p| read(&conn, p));
        match share {
            Ok(share) => {
                let transfer = share.transfer.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.share_new(share));
                });
                watch(conn.clone(), transfer);
            }
            Err(e) => eprintln!("taunus-shell: quick share request: {e}"),
        }
    }
    Ok(())
}

/// The transfer's phase now, and whether that is the end. None: ended on purpose here.
fn look(conn: &Connection, transfer: &str) -> (Option<Phase>, bool) {
    let get = || -> zbus::Result<(String, u64, String)> {
        let t = proxy(conn, transfer, TRANSFER)?;
        Ok((t.get_property("State")?, t.get_property("BytesDone")?, t.get_property("Error")?))
    };
    match get() {
        Ok((state, done, error)) => match state.as_str() {
            "connecting" | "awaiting-acceptance" => (Some(Phase::Asking), false),
            "transferring" => (Some(Phase::Receiving { done }), false),
            "completed" => (Some(Phase::Saved), true),
            _ => (Problem::of(&state, &clean(&error)).map(Phase::Failed), true),
        },
        Err(e) => {
            eprintln!("taunus-shell: quick share: {e}");
            (Some(Phase::Failed(Problem::Stopped)), true)
        }
    }
}

/// Follows a transfer to its end and tells the shell what changes.
fn watch(conn: Connection, transfer: OwnedObjectPath) {
    std::thread::spawn(move || {
        let mut last = Some(Phase::Asking);
        loop {
            let (phase, over) = look(&conn, transfer.as_str());
            if phase != last || over {
                last = phase.clone();
                let transfer = transfer.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.share_changed(&transfer, phase));
                });
            }
            if over {
                break;
            }
            std::thread::sleep(POLL);
        }
    });
}

/// Calls `ldropd`; a refused one shows on the card.
pub fn call(transfer: OwnedObjectPath, what: Call) {
    std::thread::spawn(move || {
        let run = || -> zbus::Result<()> {
            let conn = Connection::session()?;
            let manager = proxy(&conn, ROOT, MANAGER)?;
            match &what {
                Call::Accept(dir) => manager
                    .call::<_, _, ()>("AcceptInto", &(&transfer, dir.to_string_lossy().as_ref())),
                Call::Reject => manager.call::<_, _, ()>("Reject", &(&transfer,)),
                Call::Cancel => manager.call::<_, _, ()>("Cancel", &(&transfer,)),
            }
        };
        if let Err(e) = run() {
            eprintln!("taunus-shell: quick share: {e}");
            if matches!(what, Call::Accept(_)) {
                let problem = Problem::Other(clean(&e.to_string()));
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.share_changed(&transfer, Some(Phase::Failed(problem))));
                });
            }
        }
    });
}
