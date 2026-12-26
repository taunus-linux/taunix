//! The system prompt.
use std::process::Command;

/// Short on purpose: every token of it is processed before the first answer (slowly, on this CPU).
const SYSTEM: &str =
    "You are the assistant on Taunus, a small smart display. Answer briefly and plainly, \
like in a conversation; no tables. If you do not know something, say so.";

/// The system prompt with today's date (the model knows nothing about "now" otherwise). Chat and
/// voice use the same one, so they share the saved prompt state.
pub fn system_prompt() -> String {
    let date = Command::new("date")
        .arg("+%A, %d %B %Y")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if date.is_empty() {
        SYSTEM.to_string()
    } else {
        format!("{SYSTEM} Today is {date}.")
    }
}
