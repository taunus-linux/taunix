//! The steps of turning the passcode on or off and changing it, without any GUI or file access
//! (the caller passes in how to check a code), so the logic is testable.
use taunus_core::passcode::{MAX, MIN};
use taunus_i18n::t;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    On,
    Off,
    Change,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Current,
    New,
    Confirm,
}

/// What a finished code entry led to.
#[derive(PartialEq, Debug)]
pub enum Outcome {
    /// ask for the next code
    Next,
    /// done: store this (None = remove the passcode) and show the message
    Finished(Option<String>, &'static str),
}

pub struct Flow {
    pub kind: Kind,
    pub step: Step,
    /// digits typed so far in this step
    pub entry: String,
    first: String,
    /// the current passcode, once entered (the auth service needs it to change its copy)
    current: Option<String>,
    pub message: String,
}

impl Flow {
    pub fn start(kind: Kind) -> Flow {
        let step = if kind == Kind::On { Step::New } else { Step::Current };
        Flow {
            kind,
            step,
            entry: String::new(),
            first: String::new(),
            current: None,
            message: String::new(),
        }
    }

    pub fn title(&self) -> String {
        match self.kind {
            Kind::On => t!("passcode.title-new"),
            Kind::Off => t!("passcode.title-off"),
            Kind::Change => t!("passcode.title-change"),
        }
    }

    pub fn prompt(&self) -> String {
        match self.step {
            Step::Current => t!("passcode.enter-current"),
            Step::New => t!("passcode.choose"),
            Step::Confirm => t!("passcode.enter-again"),
        }
    }

    /// Digits that complete this step by themselves; None = free length (4 to 32, then Continue).
    pub fn auto_length(&self, current_length: Option<usize>) -> Option<usize> {
        match self.step {
            Step::Current => current_length,
            Step::Confirm => Some(self.first.len()),
            Step::New => None,
        }
    }

    /// A digit key. Returns the completed code when the step has a fixed length and it is reached.
    pub fn digit(&mut self, d: &str, current_length: Option<usize>) -> Option<String> {
        if self.entry.len() >= self.auto_length(current_length).unwrap_or(MAX)
            || !d.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        self.entry.push_str(d);
        (Some(self.entry.len()) == self.auto_length(current_length))
            .then(|| std::mem::take(&mut self.entry))
    }

    /// The current passcode the user entered (none when turning it on).
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn back(&mut self) {
        self.entry.pop();
    }

    /// "Continue" while choosing: the typed code, if long enough.
    pub fn submit(&mut self) -> Option<String> {
        (self.entry.len() >= MIN).then(|| std::mem::take(&mut self.entry))
    }

    /// A complete code arrived; `check` says whether it is the current passcode.
    pub fn accept(&mut self, code: &str, check: impl Fn(&str) -> bool) -> Outcome {
        self.entry.clear();
        self.message.clear();
        match self.step {
            Step::Current if !check(code) => {
                self.message = t!("passcode.wrong");
                Outcome::Next
            }
            Step::Current if self.kind == Kind::Off => {
                self.current = Some(code.to_string());
                Outcome::Finished(None, "Passcode removed")
            }
            Step::Current => {
                self.current = Some(code.to_string());
                self.step = Step::New;
                Outcome::Next
            }
            Step::New => {
                self.first = code.to_string();
                self.step = Step::Confirm;
                Outcome::Next
            }
            Step::Confirm if code == self.first => {
                Outcome::Finished(Some(code.to_string()), "Passcode set")
            }
            Step::Confirm => {
                self.message = t!("passcode.mismatch");
                self.step = Step::New;
                Outcome::Next
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_code(f: &mut Flow, code: &str, len: Option<usize>) -> Option<String> {
        let mut done = None;
        for d in code.chars() {
            done = f.digit(&d.to_string(), len);
        }
        done
    }

    #[test]
    fn turn_on() {
        let mut f = Flow::start(Kind::On);
        assert_eq!(f.step, Step::New);
        type_code(&mut f, "1234", None);
        assert_eq!(f.submit().as_deref(), Some("1234"));
        assert_eq!(f.accept("1234", |_| false), Outcome::Next);
        // confirm has a known length: completes by itself
        assert_eq!(type_code(&mut f, "1234", None).as_deref(), Some("1234"));
        assert_eq!(
            f.accept("1234", |_| false),
            Outcome::Finished(Some("1234".into()), "Passcode set")
        );
        assert_eq!(f.current(), None);
    }

    #[test]
    fn mismatch_starts_over() {
        let mut f = Flow::start(Kind::On);
        f.accept("1234", |_| false);
        f.accept("1235", |_| false);
        assert_eq!(
            (f.step, f.message.as_str()),
            (Step::New, "The passcodes did not match. Try again.")
        );
    }

    #[test]
    fn turn_off_needs_the_current_code() {
        let mut f = Flow::start(Kind::Off);
        assert_eq!(f.accept("0000", |c| c == "1234"), Outcome::Next);
        assert_eq!(f.message, "Wrong passcode");
        assert_eq!(f.accept("1234", |c| c == "1234"), Outcome::Finished(None, "Passcode removed"));
        assert_eq!(f.current(), Some("1234"));
    }

    #[test]
    fn change_goes_current_new_confirm() {
        let mut f = Flow::start(Kind::Change);
        assert_eq!(type_code(&mut f, "1234", Some(4)).as_deref(), Some("1234"));
        f.accept("1234", |c| c == "1234");
        assert_eq!(f.step, Step::New);
        assert_eq!(f.current(), Some("1234"));
        f.accept("567890", |_| false);
        assert_eq!(
            f.accept("567890", |_| false),
            Outcome::Finished(Some("567890".into()), "Passcode set")
        );
        assert_eq!(f.current(), Some("1234"));
    }

    #[test]
    fn short_codes_and_non_digits_are_refused() {
        let mut f = Flow::start(Kind::On);
        type_code(&mut f, "12", None);
        assert!(f.submit().is_none());
        assert!(f.digit("x", None).is_none());
        for _ in 0..MAX + 12 {
            f.digit("7", None);
        }
        assert_eq!(f.entry.len(), MAX);
    }
}
