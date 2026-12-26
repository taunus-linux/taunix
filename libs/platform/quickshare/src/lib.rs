//! Whether phones see the device over Quick Share (docs/QUICKSHARE.md). `ldropd` starts hidden
//! and forgets, so "always" is a setting of ours that the shell keeps applying ([`keep`]).
//! All of it blocks.
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use taunus_core::settings::Settings;
use zbus::blocking::{proxy::Builder, Connection, Proxy};
use zbus::proxy::CacheProperties;

/// settings.json: stay visible, also after restarts.
pub const ALWAYS: &str = "quickshare_always";
const TEN_MINUTES: u32 = 600;
/// `ldropd` has no "for good": a day is the most it takes, and [`keep`] renews it.
const FOREVER: u32 = 86_400;
/// How soon a restarted `ldropd` (or Bluetooth switched on late) is visible again.
const KEEP_EVERY: Duration = Duration::from_secs(20);

/// What the user asks for in [`set`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Off,
    TenMinutes,
    Always,
}

/// What `ldropd` is doing, from [`state`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Hidden,
    /// seconds left
    For(u64),
    Always,
}

fn manager<'a>() -> zbus::Result<Proxy<'a>> {
    Builder::new(&Connection::session()?)
        .destination("org.ldrop.Ldrop1")?
        .path("/org/ldrop/Ldrop1")?
        .interface("org.ldrop.Ldrop1.Manager")?
        .cache_properties(CacheProperties::No)
        .build()
}

fn tell(mode: &str, secs: u32) -> zbus::Result<()> {
    manager()?.call("SetVisibility", &(mode, secs))
}

/// From `ldropd`'s `Visibility` and `VisibilityExpiresAt` (µs since 1970).
fn read(mode: &str, expires: u64, now: u64) -> State {
    let left = expires.saturating_sub(now) / 1_000_000;
    match mode {
        "everyone" if left > u64::from(FOREVER / 2) => State::Always,
        // (only [`Choice::Always`] asks for that long)
        "everyone" => State::For(left),
        _ => State::Hidden,
    }
}

/// Asks `ldropd`. Fails when the session bus or `ldropd` cannot be reached.
pub fn state() -> zbus::Result<State> {
    let m = manager()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
    Ok(read(&m.get_property::<String>("Visibility")?, m.get_property("VisibilityExpiresAt")?, now))
}

/// Saves "always" or not, then tells `ldropd`. Fails with a message when either does; if only
/// `ldropd` failed, the setting stays saved and [`keep`] applies it later.
pub fn set(choice: Choice) -> Result<(), String> {
    let _held = turn().map_err(|e| e.to_string())?;
    Settings::save([(ALWAYS.to_string(), (choice == Choice::Always).into())])
        .map_err(|e| e.to_string())?;
    match choice {
        Choice::Off => tell("hidden", 0),
        Choice::TenMinutes => tell("everyone", TEN_MINUTES),
        Choice::Always => tell("everyone", FOREVER),
    }
    .map_err(|e| e.to_string())
}

/// Changing what `ldropd` shows: one program at a time, so that a renewal of "always" cannot
/// arrive after an "off" given meanwhile.
fn turn() -> std::io::Result<std::fs::File> {
    taunus_core::paths::lock("taunus-quickshare")
}

/// Tell `ldropd` again, when "always" is (still) asked for.
fn renew() -> Option<String> {
    let _held = match turn() {
        Ok(f) => f,
        Err(e) => return Some(e.to_string()),
    };
    Settings::load().bool(ALWAYS).then(|| {
        // not running yet or restarting: the next round has it
        tell("everyone", FOREVER).map_or_else(|e| e.to_string(), |()| "visible".to_string())
    })
}

/// Holds "always" up, on a thread of its own. Asking again changes nothing when all is well.
pub fn keep() {
    std::thread::spawn(|| {
        let mut said = String::new();
        loop {
            if let Some(result) = renew() {
                if result != said {
                    eprintln!("quick share, always: {result}");
                    said = result;
                }
            }
            std::thread::sleep(KEEP_EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ldropd_says() {
        let now = 1_000_000_000_000;
        assert_eq!(read("hidden", 0, now), State::Hidden);
        assert_eq!(read("everyone", now + 599_500_000, now), State::For(599));
        assert_eq!(read("everyone", now + u64::from(FOREVER) * 1_000_000, now), State::Always);
        assert_eq!(read("everyone", 0, now), State::For(0));
    }
}
