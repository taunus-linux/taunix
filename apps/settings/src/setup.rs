//! Setup: the first-boot flow and "what's new after an update". It is the Settings window in
//! another mode (see ui/setup.slint); this file knows the steps, what a user has already seen, and
//! where they are.
//!
//! Steps are versioned. What a user has been through is kept in settings.json as `setup_seen`
//! {id: revision}. A step whose revision is higher than the one seen (or that was never seen) is
//! pending. To present a new setting after an update: add it to its page and bump that step's
//! revision (and add a line to CHANGES), or add a new step. First start: everything is pending;
//! after an update only the changes.
use crate::report::{save_setting, shell};
use crate::{Backend, SettingsWindow};
use serde_json::{Map, Value};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use taunus_core::{form::FormFactor, settings::Settings};
use taunus_i18n::t;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub id: &'static str,
    pub revision: i64,
    /// the Settings page it shows (sidebar order, see app.slint)
    pub page: i32,
}

/// Wi-Fi, display, and the passcode last (sound is not part of Setup).
pub const STEPS: [Step; 3] = [
    Step { id: "wifi", revision: 1, page: 0 },
    Step { id: "display", revision: 1, page: 2 },
    Step { id: "security", revision: 1, page: 5 },
];

/// What changed in a revision, shown on the welcome page after an update: (step id, revision,
/// text).
const CHANGES: &[(&str, i64, &str)] = &[];

fn seen_map(v: Option<&Value>) -> Map<String, Value> {
    v.and_then(Value::as_object).cloned().unwrap_or_default()
}

pub fn pending(seen: Option<&Value>, everything: bool) -> Vec<Step> {
    let seen = seen_map(seen);
    STEPS
        .iter()
        .copied()
        .filter(|s| {
            everything || seen.get(s.id).and_then(Value::as_i64).is_none_or(|r| r < s.revision)
        })
        .collect()
}

/// The `setup_seen` value after the user finished `step`.
pub fn marked(seen: Option<&Value>, step: Step) -> Value {
    let mut m = seen_map(seen);
    let old = m.get(step.id).and_then(Value::as_i64).unwrap_or(0);
    m.insert(step.id.into(), Value::from(old.max(step.revision)));
    Value::Object(m)
}

/// First start = nothing was ever recorded (or `--all`).
pub fn first_run(seen: Option<&Value>, everything: bool) -> bool {
    everything || !seen.is_some_and(Value::is_object)
}

fn phones_possible() -> bool {
    std::path::Path::new(taunus_companion_ipc::SOCKET).exists()
        && std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|mut d| d.next().is_some())
}

struct Flow {
    steps: Vec<Step>,
    first_run: bool,
    pos: i32,
}

impl Flow {
    fn count(&self) -> i32 {
        self.steps.len() as i32
    }

    fn welcome(&self) -> (String, String, String) {
        if self.first_run {
            let mut sub = t!("setup.welcome-sub");
            // a phone with the companion app can do the whole of Setup (taunus-linkd advertises
            // a new device)
            if phones_possible() {
                sub = format!("{sub}\n\n{}", t!("setup.use-phone"));
            }
            (t!("setup.welcome-title"), sub, t!("setup.set-up"))
        } else {
            let news: Vec<&str> = self
                .steps
                .iter()
                .filter_map(|s| {
                    CHANGES.iter().find(|c| c.0 == s.id && c.1 == s.revision).map(|c| c.2)
                })
                .collect();
            let sub = if news.is_empty() { t!("setup.update-sub") } else { news.join(" ") };
            (t!("setup.new-settings"), sub, t!("common.continue"))
        }
    }

    fn show(&self, ui: &SettingsWindow) {
        let b = ui.global::<Backend>();
        b.set_setup_pos(self.pos);
        b.set_setup_count(self.count());
        let page = self
            .steps
            .get(self.pos.max(0) as usize)
            .filter(|_| self.pos >= 0)
            .map_or(-1, |s| s.page);
        b.set_setup_page(page);
        if self.pos < 0 {
            let (title, sub, label) = self.welcome();
            b.set_setup_title(title.into());
            b.set_setup_sub(sub.into());
            b.set_setup_next_label(label.into());
        } else if self.pos >= self.count() {
            let (title, sub, label) = if self.first_run {
                let how = match taunus_core::form::form_factor() {
                    FormFactor::Tv => t!("setup.all-set-sub.tv"),
                    FormFactor::Tab => t!("setup.all-set-sub"),
                };
                (t!("setup.all-set"), how, t!("setup.lets-go"))
            } else {
                (t!("setup.done"), t!("setup.saved"), t!("common.close"))
            };
            b.set_setup_title(title.into());
            b.set_setup_sub(sub.into());
            b.set_setup_next_label(label.into());
        }
        if page >= 0 {
            b.invoke_page_opened(page);
        }
    }
}

/// Switch the window into Setup mode and drive it. `steps` must not be empty.
pub fn start(ui: &SettingsWindow, steps: Vec<Step>, first_run: bool) {
    let flow = Rc::new(RefCell::new(Flow { steps, first_run, pos: -1 }));
    ui.global::<Backend>().set_setup(true);
    flow.borrow().show(ui);
    crate::setup_phone::watch(ui, flow.borrow().steps.clone());

    let (weak, f) = (ui.as_weak(), flow.clone());
    ui.global::<Backend>().on_setup_next(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut f = f.borrow_mut();
        if f.pos >= f.count() {
            let _ = slint::quit_event_loop();
            return;
        }
        if let Some(step) = usize::try_from(f.pos).ok().and_then(|i| f.steps.get(i)).copied() {
            let seen = Settings::load().get("setup_seen").cloned();
            save_setting("setup_seen", marked(seen.as_ref(), step));
        }
        f.pos += 1;
        f.show(&ui);
    });
    ui.global::<Backend>().on_setup_finishing(|| {
        shell("setup-ending");
    });
    let (weak, f) = (ui.as_weak(), flow);
    ui.global::<Backend>().on_setup_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut f = f.borrow_mut();
        f.pos = (f.pos - 1).max(-1);
        f.show(&ui);
        shell("keyboard hide");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn first_start_everything_is_pending() {
        assert_eq!(pending(None, false).len(), STEPS.len());
        assert!(first_run(None, false));
    }

    #[test]
    fn seen_steps_are_skipped_until_their_revision_grows() {
        let seen = json!({"wifi": 1, "display": 1, "security": 0});
        let p = pending(Some(&seen), false);
        assert_eq!(p.iter().map(|s| s.id).collect::<Vec<_>>(), vec!["security"]);
        assert!(!first_run(Some(&seen), false));
        assert_eq!(pending(Some(&seen), true).len(), STEPS.len()); // --all
        assert!(first_run(Some(&seen), true));
    }

    #[test]
    fn marking_keeps_the_highest_revision_and_other_steps() {
        let seen = json!({"wifi": 5});
        let m = marked(Some(&seen), STEPS[0]);
        assert_eq!(m["wifi"], 5);
        let m = marked(Some(&m), STEPS[1]);
        assert_eq!((m["wifi"].as_i64(), m["display"].as_i64()), (Some(5), Some(1)));
    }
}
