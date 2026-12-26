//! Location use: gpsd clients and GeoClue2.
use std::path::Path;

use crate::report::or_report;
use crate::GPSD_PORT;

/// An established TCP connection to gpsd's port (we are looking at the client side).
pub fn gpsd_client(proc: &Path) -> bool {
    let want = format!(":{GPSD_PORT:04X}");
    ["tcp", "tcp6"].iter().any(|n| {
        std::fs::read_to_string(proc.join("net").join(n)).unwrap_or_default().lines().skip(1).any(
            |l| {
                let f: Vec<_> = l.split_whitespace().collect();
                f.len() > 3 && f[2].ends_with(&want) && f[3] == "01"
            },
        )
    })
}

/// GeoClue2's Manager.InUse: true while any client has an active location request.
#[derive(Default)]
pub struct GeoClue {
    bus: Option<zbus::blocking::Connection>,
    /// the last query failed, and that was logged
    failing: bool,
}

impl GeoClue {
    const NAME: &'static str = "org.freedesktop.GeoClue2";

    /// False if GeoClue is not running, or cannot be asked (logged).
    pub fn in_use(&mut self) -> bool {
        let r = (|| -> zbus::Result<bool> {
            if self.bus.is_none() {
                self.bus = Some(zbus::blocking::Connection::system()?);
            }
            let bus = self.bus.as_ref().unwrap();
            let dbus = zbus::blocking::fdo::DBusProxy::new(bus)?;
            if !dbus.name_has_owner(Self::NAME.try_into()?)? {
                return Ok(false);
            }
            let p = zbus::blocking::Proxy::new(
                bus,
                Self::NAME,
                "/org/freedesktop/GeoClue2/Manager",
                "org.freedesktop.GeoClue2.Manager",
            )?;
            p.get_property::<bool>("InUse")
        })();
        if r.is_err() {
            self.bus = None; // reconnect next time
        }
        or_report(r, "GeoClue", &mut self.failing, |m| eprintln!("{m}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn gpsd() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("proc");
        let head = "  sl  local_address rem_address   st\n";
        write(&p.join("net/tcp"), &format!("{head}   0: 0100007F:C350 0100007F:0B83 01 0:0\n"));
        assert!(gpsd_client(&p));
        // state 06: TIME_WAIT
        write(&p.join("net/tcp"), &format!("{head}   0: 0100007F:C350 0100007F:0B83 06 0:0\n"));
        assert!(!gpsd_client(&p));
    }
}
