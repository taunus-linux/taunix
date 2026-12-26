//! Small models say they did things they never did ("Your Wi-Fi is now off." without a tool call).
//! The assistants check: an answer that claims an action, with no tool having changed anything, is
//! not shown as it is.

/// The rule for the system prompt; with it models call the tool instead of only talking about it.
pub const ACT_FIRST: &str =
    "When asked to change or start something, your reply is the tool call itself, not words. \
Only after the tool's result do you say what happened. Never ask \"are you sure\".";

/// Tools that only look things up: using one does not make a claim true.
pub fn only_reads(tool: &str) -> bool {
    matches!(tool, "calendar_events" | "home_devices" | "web_search")
        || tool.ends_with("__get")
        || tool.starts_with("weather__")
}

const DONE: [&str; 12] = [
    "turned",
    "set",
    "started",
    "stopped",
    "cancelled",
    "canceled",
    "switched",
    "changed",
    "enabled",
    "disabled",
    "created",
    "restarted",
];
const DOING: [&str; 7] =
    ["turning", "setting", "starting", "stopping", "cancelling", "switching", "restarting"];
const DONE_DE: [&str; 8] = [
    "ausgeschaltet",
    "eingeschaltet",
    "gestellt",
    "gesetzt",
    "deaktiviert",
    "aktiviert",
    "gestartet",
    "abgebrochen",
];

fn words(sentence: &str) -> Vec<String> {
    sentence
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn claims(sentence: &str) -> bool {
    // a question offers, it does not report
    if sentence.trim_end().ends_with('?') {
        return false;
    }
    let w = words(&sentence.replace('’', "'"));
    let at = |i: usize| w.get(i).map(String::as_str).unwrap_or("");
    let is = |i: usize, list: &[&str]| list.contains(&at(i));
    (0..w.len()).any(|i| {
        // "I have turned", "I've set", "has been cancelled", "is now off", "I am turning",
        // "Turning off … now"
        (at(i) == "i"
            && at(i + 1) == "have"
            && (is(i + 2, &DONE) || (at(i + 2) == "now" && is(i + 3, &DONE))))
            || (at(i) == "i've" && (is(i + 1, &DONE) || is(i + 2, &DONE)))
            || (at(i) == "has" && at(i + 1) == "been" && is(i + 2, &DONE))
            || (at(i) == "is"
                && at(i + 1) == "now"
                && (is(i + 2, &["on", "off"]) || is(i + 2, &DONE)))
            || (at(i) == "i" && at(i + 1) == "am" && is(i + 2, &DOING))
            || (i == 0 && is(0, &DOING) && w.len() < 10)
    }) || (w.iter().any(|x| DONE_DE.contains(&x.as_str()))
        && w.iter().any(|x| matches!(x.as_str(), "habe" | "wurde" | "ist")))
}

/// A tool call typed out as text instead of made.
fn typed_call(answer: &str) -> bool {
    let a = answer.trim_start_matches(['`', ' ', '\n']);
    let name: &str = a.split(['{', '(']).next().unwrap_or("");
    name.len() < a.len()
        && name.contains('_')
        && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

/// Does the answer say something was done?
pub fn claims_action(answer: &str) -> bool {
    typed_call(answer) || answer.split_inclusive(['.', '!', '?', '\n']).any(claims)
}

/// What is said instead, in the answer's language.
pub fn nothing_done(answer: &str) -> &'static str {
    if words(answer).iter().any(|w| matches!(w.as_str(), "ich" | "der" | "die" | "das" | "ist")) {
        "Das habe ich nicht getan: Es wurde nichts geändert. Bitte frag noch einmal."
    } else {
        "I did not do that: nothing was changed. Please ask me again."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_and_the_rest() {
        for said in [
            "I have turned off the Wi-Fi.",
            "Your Wi-Fi is now turned off.",
            "Wi-Fi is now off.",
            "Turning off Wi-Fi now.",
            "Setting a timer for 10 minutes.",
            "Okay. I've set an alarm for 7.",
            "Der Timer wurde gestellt.",
            "Ich habe das WLAN ausgeschaltet.",
            "settings__set{wifi:false}",
        ] {
            assert!(claims_action(said), "{said}");
        }
        for said in [
            "Your Wi-Fi is currently on.",
            "I can turn off your Wi-Fi. Should I proceed with turning it off now?",
            "I did not understand what you asked.",
            "The sun sets at half past four.",
            "Setting up a router takes a few steps: plug it in, then open its page and choose a \
             password.",
            "Es ist 15 Uhr.",
        ] {
            assert!(!claims_action(said), "{said}");
        }
        assert!(only_reads("settings__get") && !only_reads("settings__set"));
    }
}
