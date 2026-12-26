//! Failures the shell goes on after are still said in its log.
use std::fmt::Display;

/// The log line for a failed step (None: it worked).
pub fn failure<T, E: Display>(what: &str, result: &Result<T, E>) -> Option<String> {
    result.as_ref().err().map(|e| format!("taunus-shell: {what}: {e}"))
}

/// Say it if `result` failed.
pub fn check<T, E: Display>(what: &str, result: Result<T, E>) {
    if let Some(line) = failure(what, &result) {
        eprintln!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_core::settings::Settings;

    #[test]
    fn a_failed_save_is_said() {
        // no directory can be made under a device file
        let saved = Settings::save_in(
            std::path::Path::new("/dev/null/taunus"),
            [("kbd_docked".to_string(), serde_json::Value::Bool(true))],
        );
        let line = failure("keyboard position", &saved).expect("the save fails");
        assert!(line.starts_with("taunus-shell: keyboard position: "), "{line}");
        assert_eq!(failure::<(), std::io::Error>("x", &Ok(())), None);
    }
}
