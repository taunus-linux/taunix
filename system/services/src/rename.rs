//! The project was called Taunix: a device updated from such an image keeps its user data under the old names.
//! taunus-datamount moves it once, after /home is mounted. Remove when no device runs a Taunix image any more.
use std::path::Path;

/// Old → new, relative to a home directory.
const DIRS: &[(&str, &str)] =
    &[(".config/taunix", ".config/taunus"), (".local/share/taunix", ".local/share/taunus")];
/// Written again by the new program under the new name (taunus-castd), so the old copy goes.
const STALE: &[&str] = &[".config/wireplumber/wireplumber.conf.d/20-taunix-cast.conf"];

/// App IDs and program names inside settings.json (launcher choices, per-app settings).
pub fn settings_text(s: &str) -> String {
    s.replace("org.taunix.", "org.taunus.").replace("taunix-", "taunus-")
}

/// Moves one home directory's data; what it did, for the log.
pub fn migrate_home(home: &Path) -> Vec<String> {
    let mut done = Vec::new();
    for (old, new) in DIRS {
        let (o, n) = (home.join(old), home.join(new));
        if o.is_dir() && !n.exists() {
            match std::fs::rename(&o, &n) {
                Ok(()) => done.push(format!("{} -> {}", o.display(), n.display())),
                Err(e) => done.push(format!("{}: {e}", o.display())),
            }
        }
    }
    let settings = home.join(".config/taunus/settings.json");
    if let Ok(s) = std::fs::read_to_string(&settings) {
        let t = settings_text(&s);
        if t != s && std::fs::write(&settings, t).is_ok() {
            done.push(format!("{}: new app IDs", settings.display()));
        }
    }
    for f in STALE {
        if std::fs::remove_file(home.join(f)).is_ok() {
            done.push(format!("removed {f}"));
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_old_dirs_once() {
        let home = std::env::temp_dir().join(format!("taunus-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".config/taunix")).unwrap();
        std::fs::create_dir_all(home.join(".local/share/taunix")).unwrap();
        std::fs::write(
            home.join(".config/taunix/settings.json"),
            r#"{"launcher":["org.taunix.Chat","taunix-browser"]}"#,
        )
        .unwrap();
        std::fs::write(home.join(".local/share/taunix/chat.json"), "[]").unwrap();
        assert_eq!(migrate_home(&home).len(), 3);
        let s = std::fs::read_to_string(home.join(".config/taunus/settings.json")).unwrap();
        assert_eq!(s, r#"{"launcher":["org.taunus.Chat","taunus-browser"]}"#);
        assert!(home.join(".local/share/taunus/chat.json").exists());
        assert!(!home.join(".config/taunix").exists());
        // second boot: nothing left to do
        assert!(migrate_home(&home).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }
}
