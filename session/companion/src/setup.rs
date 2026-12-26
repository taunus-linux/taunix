//! setup.lead and setup.finish: the phone that sets the device up tells a running Setup who leads
//! and when to end. The passcode is not here: `setup.passcode` goes through linkd to authd's
//! window.
use crate::methods::{ok, params};
use serde_json::Value;
use taunus_companion_proto::api::{Lead, LeadParams, LeadState};
use taunus_companion_proto::Error;
use taunus_core::setup_link;

fn lead() -> Lead {
    if setup_link::read().phone_leads {
        Lead::Phone
    } else {
        Lead::Device
    }
}

pub fn call(method: &str, p: Value) -> Result<Value, Error> {
    let failed = |e: std::io::Error| Error::failed(format!("Setup: {e}"));
    match method {
        "setup.lead" => {
            if let Some(l) = params::<LeadParams>(p)?.lead {
                setup_link::set_lead(l == Lead::Phone).map_err(failed)?;
            }
            ok(LeadState { lead: lead() })
        }
        // linkd has seen to the passcode
        "setup.finish" => {
            setup_link::ask_finish().map_err(failed)?;
            ok(serde_json::json!({}))
        }
        _ => Err(Error::unsupported("not on this device yet")),
    }
}
