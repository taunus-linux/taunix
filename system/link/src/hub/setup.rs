//! `setup.passcode` and the check behind `setup.finish`: the setup phone helps with the first
//! passcode, which only taunus-authd's window sets. The phone presses keys; authd draws the pad,
//! counts the digits and stores the code. linkd is the one that may talk to authd for it (authd
//! checks the program), and only for the setup role.
use super::Hub;
use serde_json::{json, Value};
use taunus_companion_proto::api::{is_pad_key, Do, PasscodeParams, PasscodeState};
use taunus_companion_proto::Error;

impl Hub {
    fn authd(&self, line: &str) -> Result<String, Error> {
        (self.settings.authd)(line).map_err(|e| Error::failed(format!("the auth service: {e}")))
    }

    /// Whether the device has a passcode.
    pub(super) fn passcode_set(&self) -> Result<bool, Error> {
        Ok(self.authd("status")?.starts_with("set"))
    }

    pub(super) fn setup_passcode(&mut self, p: Value) -> Result<Value, Error> {
        let p: PasscodeParams =
            serde_json::from_value(p).map_err(|e| Error::invalid(e.to_string()))?;
        match p.action {
            Do::Open => match self.authd("passcode open on")?.as_str() {
                "ok" | "busy" => {}
                other => {
                    return Err(Error::failed(format!("the device would not open it: {other}")))
                }
            },
            Do::Key => {
                let key = p
                    .key
                    .as_deref()
                    .filter(|k| is_pad_key(k))
                    .ok_or_else(|| Error::invalid("no such key"))?;
                if self.authd(&format!("passcode key {key}"))? != "ok" {
                    return Err(Error::failed("the passcode window is not open"));
                }
            }
            Do::Close => {
                self.authd("passcode close")?;
            }
            Do::State => {}
        }
        Ok(json!(PasscodeState {
            set: self.passcode_set()?,
            open: self.authd("passcode state")? == "open"
        }))
    }

    /// Setup may only end with a passcode.
    pub(super) fn finish_allowed(&self) -> Result<(), Error> {
        self.passcode_set()?.then_some(()).ok_or_else(|| Error::failed("set a passcode first"))
    }
}
