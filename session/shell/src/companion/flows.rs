//! flow.open: a change that needs the passcode. The phone asks, the device shows its own screens,
//! the person enters the passcode there (with the phone's remote or by touch), and the phone is
//! told how it ended.
use crate::overlays::{Ask, RootInfo};
use crate::*;
use taunus_companion_ipc::{Request, ToLink};
use taunus_companion_proto::api::{Flow, FlowDone, FlowResult, OpenFlow};
use taunus_companion_proto::Error;
use taunus_core::settings::APP_LOCK_APPS;

const TIMEOUT: Duration = Duration::from_secs(120);
/// An account's name and password are typed with the remote.
const TIMEOUT_SIGN_IN: Duration = Duration::from_secs(600);

pub struct Running {
    flow: Flow,
    conn: u64,
    since: Instant,
    /// Settings was in front since it was opened
    seen: bool,
    /// seconds nothing of the flow was on screen
    gone: u8,
    /// Google accounts there were
    before: usize,
    timer: slint::Timer,
}

fn google_accounts() -> usize {
    let file = taunus_core::paths::config_dir().join("accounts.json");
    let v: serde_json::Value =
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    v["accounts"].as_array().map_or(0, |a| a.iter().filter(|a| a["kind"] == "google").count())
}

impl Shell {
    pub(super) fn flow_request(&mut self, r: Request) {
        let result = match serde_json::from_value::<OpenFlow>(r.p.clone()) {
            Err(e) => Err(Error::invalid(e.to_string())),
            Ok(o) if r.m == "flow.open" => self.flow_open(o.flow, r.conn),
            Ok(o) => {
                if self.companion.flow.as_ref().is_some_and(|f| f.flow == o.flow) {
                    self.flow_cancel();
                }
                Ok(())
            }
        };
        if let Some(id) = r.id {
            let (ok, err) = match result {
                Ok(()) => (Some(serde_json::json!({})), None),
                Err(e) => (None, Some(e)),
            };
            self.companion.send(ToLink::Reply { conn: r.conn, id, ok, err });
        }
    }

    fn flow_open(&mut self, flow: Flow, conn: u64) -> Result<(), Error> {
        let busy = || {
            Error::new(taunus_companion_proto::Code::Busy, "the device is asking something else")
        };
        if self.companion.flow.is_some()
            || self.applock.asking()
            || self.w.dialog.window().is_visible()
        {
            return Err(busy());
        }
        // the rooted-debugging prompts take no input while a guest is connected
        if flow == Flow::Rooted && self.companion.guest() {
            return Err(Error::forbidden());
        }
        if flow == Flow::Rooted && !Settings::load().developer() {
            return Err(Error::failed("turn on developer mode first"));
        }
        if self.nav.state == State::Off {
            self.screen_on();
        }
        let before = google_accounts();
        match flow {
            Flow::Passcode => self.open_settings("security"),
            Flow::Google => self.open_settings("accounts"),
            Flow::FactoryReset => self.factory_reset_begin(),
            Flow::Developer => {
                if !Settings::load().developer() {
                    self.ask(Ask::Developer);
                }
            }
            Flow::Rooted => self.developer_root_ask(),
            Flow::BrowserUnlock | Flow::AodNoLock => {}
        }
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with(|sh| sh.flow_tick());
        });
        self.companion.flow = Some(Running {
            flow,
            conn,
            since: Instant::now(),
            seen: false,
            gone: 0,
            before,
            timer,
        });
        if matches!(flow, Flow::BrowserUnlock | Flow::AodNoLock) {
            // without a passcode there is nothing that locks
            if self.pc.none() {
                self.flow_confirmed(flow);
            } else if !self.flow_passcode(flow) {
                return Err(busy());
            }
        }
        Ok(())
    }

    fn flow_end(&mut self, result: FlowResult) {
        let Some(f) = self.companion.flow.take() else { return };
        f.timer.stop();
        if let Ok(p) = serde_json::to_value(FlowDone { flow: f.flow, result }) {
            self.companion.send(ToLink::Event { name: "flow.done".into(), p, conn: Some(f.conn) });
        }
    }

    fn flow_cancel(&mut self) {
        match self.companion.flow.as_ref().map(|f| f.flow) {
            Some(Flow::FactoryReset | Flow::BrowserUnlock | Flow::AodNoLock | Flow::Rooted) => {
                self.drop_dialogs(|a| {
                    matches!(a, Ask::FactoryReset | Ask::DeveloperRoot | Ask::RootPick { .. })
                });
                if self.applock.pending().is_some() {
                    self.auth_cancel();
                }
            }
            Some(Flow::Developer) => self.drop_dialogs(|a| matches!(a, Ask::Developer)),
            Some(Flow::Passcode | Flow::Google) | None => {}
        }
        self.flow_end(FlowResult::Cancelled);
    }

    /// The right passcode for a change that only needed that.
    pub fn flow_confirmed(&mut self, flow: Flow) {
        let r = match flow {
            Flow::BrowserUnlock => {
                let mut list = Settings::load().app_lock();
                list.retain(|a| a != APP_LOCK_APPS[0].0);
                Settings::save([("app_lock".to_string(), serde_json::json!(list))])
            }
            Flow::AodNoLock => Settings::save([("aod_nolock".to_string(), true.into())]),
            _ => return,
        };
        self.flow_end(if r.is_ok() { FlowResult::Done } else { FlowResult::Failed });
    }

    pub fn flow_passcode_changed(&mut self) {
        if self.companion.flow.as_ref().is_some_and(|f| f.flow == Flow::Passcode) {
            self.flow_end(FlowResult::Done);
        }
    }

    /// Once a second while a flow runs: how far it got.
    fn flow_tick(&mut self) {
        let front_settings = self
            .front()
            .and_then(|h| self.tops.get(&h))
            .is_some_and(|t| t.app_id == taunus_core::SETTINGS_APP_ID);
        let Some(f) = &self.companion.flow else { return };
        let (flow, since, before) = (f.flow, f.since, f.before);
        let done = match flow {
            Flow::Developer => Settings::load().developer(),
            Flow::Rooted => taunus_core::rootdebug::state().is_some(),
            Flow::FactoryReset => self.dialog_shows(|a| matches!(a, Ask::Erasing)),
            Flow::Google => google_accounts() > before,
            _ => false,
        };
        if done {
            return self.flow_end(FlowResult::Done);
        }
        if self.dialog_shows(|a| matches!(a, Ask::RootInfo(RootInfo::Failed))) {
            return self.flow_end(FlowResult::Failed);
        }
        if since.elapsed() > if flow == Flow::Google { TIMEOUT_SIGN_IN } else { TIMEOUT } {
            return self.flow_end(FlowResult::Timeout);
        }
        let asking = self.applock.pending().is_some()
            || self.dialog_shows(|a| {
                matches!(
                    a,
                    Ask::Developer | Ask::FactoryReset | Ask::DeveloperRoot | Ask::RootPick { .. }
                )
            });
        let Some(f) = &mut self.companion.flow else { return };
        let on_screen = match flow {
            // Settings has its own screens; it was left when it is no longer in front
            Flow::Passcode | Flow::Google => {
                f.seen |= front_settings;
                front_settings || !f.seen
            }
            _ => asking,
        };
        f.gone = if on_screen { 0 } else { f.gone + 1 };
        // an answer being checked leaves a moment with nothing on screen
        if f.gone >= 3 {
            self.flow_end(FlowResult::Cancelled);
        }
    }
}
