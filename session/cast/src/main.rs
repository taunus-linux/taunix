//! taunus-castd: makes the device a speaker for phones (started by the session's autostart).
//!
//! Follows Settings > Casting (settings.json, each on unless switched off): the Bluetooth speaker
//! (WirePlumber's roles), AirPlay (shairport-sync) and, in debug builds, Spotify Connect
//! (spotifyd). For a phone playing over Bluetooth it keeps one volume and tells the shell what
//! plays (phones.rs).
//!
//!   taunus-castd             the service
//!   taunus-castd --spa-dir   WirePlumber's plugin path while LDAC is on (empty: the default)
mod airplay;
mod bluetooth;
mod bluez;
mod cover;
mod ldac;
mod phone;
mod phones;
mod pwnode;
mod socket;
mod speaker;
mod spotify;
mod volume;

use std::path::Path;
use std::time::Duration;
use taunus_core::settings::Settings;

fn installed(program: &str) -> bool {
    Path::new("/usr/bin").join(program).exists()
}

/// WirePlumber reads its config and plugins when it starts; the session's loop starts it again.
fn restart_wireplumber() {
    if let Err(e) = std::process::Command::new("pkill").args(["-x", "wireplumber"]).status() {
        eprintln!("taunus-castd: restart wireplumber: {e}");
    }
}

/// The sign-in a phone handed over goes when Spotify is switched off.
fn forget_sign_in(cache: &Path) {
    match std::fs::remove_dir_all(cache) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("taunus-castd: {}: {e}", cache.display());
        }
        _ => {}
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--spa-dir") {
        println!("{}", ldac::spa_dir(Settings::load().bluetooth_ldac()).unwrap_or_default());
        return;
    }
    let _lock = match taunus_core::paths::only_instance("taunus-castd") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-castd: already running");
            return;
        }
        Err(e) => {
            eprintln!("taunus-castd: lock: {e}");
            std::process::exit(1);
        }
    };
    let name = taunus_device::get().map(|p| p.name.clone()).unwrap_or_else(|_| "Taunus".into());
    // in memory: the sign-in a phone hands over is gone after a restart, or when this is switched
    // off
    let cache = taunus_core::paths::runtime_dir().join("taunus-spotify");
    let config = taunus_core::paths::xdg_config();
    let mut air = speaker::Speaker::default();
    let mut spot = speaker::Speaker::default();
    // what WirePlumber was started with
    let mut ldac_dir = ldac::spa_dir(Settings::load().bluetooth_ldac());
    phones::start();
    loop {
        let s = Settings::load();

        let mut restart = false;
        match bluetooth::set(&config, s.cast_bluetooth()) {
            Ok(changed) => restart |= changed,
            Err(e) => eprintln!("taunus-castd: bluetooth: {e}"),
        }
        let dir = ldac::spa_dir(s.bluetooth_ldac());
        if dir != ldac_dir {
            eprintln!("taunus-castd: LDAC {}", if dir.is_some() { "on" } else { "off" });
            ldac_dir = dir;
            restart = true;
        }
        if restart {
            restart_wireplumber();
        }

        air.keep(s.airplay_speaker() && installed(airplay::PROGRAM), || airplay::command(&name));

        let wanted = taunus_core::DEBUG_BUILD && s.spotify_speaker() && installed(spotify::PROGRAM);
        if spot.keep(wanted, || spotify::command(&name, &cache)) || (!wanted && cache.exists()) {
            forget_sign_in(&cache);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
