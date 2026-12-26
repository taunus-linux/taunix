//! Google Calendar through the Google Calendar API (read-only).
//!
//! Sign-in is OAuth 2.0 for installed apps: Settings shows Google's own sign-in page in the browser
//! widget; the authorization code comes back to a one-shot listener on `http://127.0.0.1:<port>`
//! (PKCE, so the code alone is useless to anyone else), and `taunus-accountsd` trades it for an
//! access token and a refresh token. Only the daemon ever holds the tokens. It needs an OAuth
//! client of type "Desktop app" from the Google Cloud Console (Google Calendar API enabled),
//! compiled in from build.conf: see [`Client`].

mod calendar;
mod signin;
#[cfg(test)]
mod tests;
mod tokens;

pub use calendar::sync;
pub use signin::{begin, challenge, Flow, Wait};
pub use tokens::{access, email, exchange};

pub const SCOPES: &str = "openid email https://www.googleapis.com/auth/calendar.readonly";

/// Where Google's services are (replaced in tests).
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub userinfo: String,
    pub api: String,
}

impl Endpoints {
    pub fn google() -> Endpoints {
        Endpoints {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            userinfo: "https://openidconnect.googleapis.com/v1/userinfo".into(),
            api: "https://www.googleapis.com/calendar/v3".into(),
        }
    }
}

/// The OAuth client (type "Desktop app") this image was built with: build.conf, see
/// build.conf.example. It can be read out of the image; for installed apps Google does not treat
/// the secret as confidential.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Client {
    pub id: String,
    pub secret: String,
}

impl Client {
    /// `cargo xtask` passes build.conf's values in while compiling; empty in a build without them.
    pub fn built_in() -> Client {
        Client {
            id: option_env!("TAUNUS_GOOGLE_CLIENT_ID").unwrap_or("").into(),
            secret: option_env!("TAUNUS_GOOGLE_CLIENT_SECRET").unwrap_or("").into(),
        }
    }

    pub fn ready(&self) -> bool {
        !self.id.is_empty()
    }
}
