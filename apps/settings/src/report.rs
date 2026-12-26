//! What no page can show still goes to the log: a setting that was not saved, a request nobody
//! took.
use serde_json::Value;
use std::fmt::Display;
use taunus_core::{control, settings::Settings};

fn line(what: &str, e: &impl Display) -> String {
    format!("taunus-settings: {what}: {e}")
}

/// The value, or the failure in the log.
pub fn report<T, E: Display>(what: &str, result: Result<T, E>) -> Option<T> {
    result.map_err(|e| eprintln!("{}", line(what, &e))).ok()
}

pub fn save_settings(values: impl IntoIterator<Item = (String, Value)>) {
    report("saving settings", Settings::save(values));
}

pub fn save_setting(key: impl Into<String>, value: impl Into<Value>) {
    save_settings([(key.into(), value.into())]);
}

/// One command to the shell's control socket.
pub fn shell(cmd: &str) {
    if !control::send(cmd) {
        eprintln!("{}", line(cmd, &"the shell is not running"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_not_dropped_without_a_word() {
        assert_eq!(report::<i32, &str>("x", Ok(1)), Some(1));
        assert_eq!(report::<i32, &str>("x", Err("no")), None);
        assert_eq!(
            line("saving settings", &"disk full"),
            "taunus-settings: saving settings: disk full"
        );
    }
}
