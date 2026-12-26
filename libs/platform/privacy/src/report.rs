//! Failures of the polled checks: said once, not every poll.
use std::fmt::Display;

/// `result`'s value, or the default. A failure is passed to `log` once, until a call succeeds
/// again.
pub(crate) fn or_report<T: Default>(
    result: Result<T, impl Display>,
    what: &str,
    failing: &mut bool,
    log: impl FnOnce(String),
) -> T {
    match result {
        Ok(value) => {
            *failing = false;
            value
        }
        Err(e) => {
            if !*failing {
                log(format!("taunus-privacy: {what}: {e}"));
            }
            *failing = true;
            T::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_is_logged_once() {
        let (mut failing, mut logged) = (false, Vec::new());
        let mut run =
            |r: Result<bool, &str>| or_report(r, "GeoClue", &mut failing, |m| logged.push(m));
        assert!(!run(Err("no bus")));
        assert!(!run(Err("no bus")));
        assert!(run(Ok(true)));
        assert!(!run(Err("gone")));
        assert_eq!(logged, ["taunus-privacy: GeoClue: no bus", "taunus-privacy: GeoClue: gone"]);
    }
}
