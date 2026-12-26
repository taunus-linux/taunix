//! What became of the user's Wi-Fi connects. iwd keeps no record of a failed one and calls a
//! network "Connected" while it is still being joined, so the status shown per network comes from
//! here and the station's state.
use crate::Wifi;
use std::collections::HashMap;

/// How joining a network stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Connected,
    WrongPassword,
    Failed,
}

#[derive(Clone, Copy, Debug)]
enum Attempt {
    /// running; `asked`: iwd asked for the password
    Running {
        asked: bool,
    },
    Failed(Status),
}

/// The networks the user tried, by object path.
#[derive(Debug, Default)]
pub struct Attempts(HashMap<String, Attempt>);

impl Attempts {
    pub fn start(&mut self, path: &str) {
        self.0.insert(path.into(), Attempt::Running { asked: false });
    }

    pub fn asked(&mut self, path: &str) {
        if let Some(Attempt::Running { asked }) = self.0.get_mut(path) {
            *asked = true;
        }
    }

    /// The connect call returned; `error`: its D-Bus error name.
    pub fn done(&mut self, path: &str, error: Option<&str>) {
        let Some(error) = error else {
            self.0.remove(path);
            return;
        };
        match error.rsplit('.').next().unwrap_or("") {
            // a connect is running already: that one reports
            "InProgress" | "Busy" => {}
            // cancelled by the user (or by choosing another network): nothing went wrong
            "Aborted" => {
                self.0.remove(path);
            }
            kind => {
                // iwd has no "wrong password":
                // it is what makes a connect with a typed password fail
                let asked = matches!(self.0.get(path), Some(Attempt::Running { asked: true }));
                let wrong = kind == "InvalidFormat" || (kind == "Failed" && asked);
                self.0.insert(
                    path.into(),
                    Attempt::Failed(if wrong { Status::WrongPassword } else { Status::Failed }),
                );
            }
        }
    }

    /// Add what is known about the tried networks to the station's view.
    pub fn apply(&mut self, w: &mut Wifi) {
        for n in &mut w.networks {
            if n.connected {
                self.0.remove(&n.path); // an old failure is history
            } else if n.status.is_none() {
                n.status = self.0.get(&n.path).map(|a| match a {
                    Attempt::Running { .. } => Status::Connecting,
                    Attempt::Failed(s) => *s,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Network;

    fn status(a: &mut Attempts) -> Option<Status> {
        let mut w = Wifi {
            networks: vec![Network { path: "/n".into(), ..Default::default() }],
            ..Default::default()
        };
        a.apply(&mut w);
        w.networks[0].status
    }

    #[test]
    fn typed_password_that_fails_is_wrong() {
        let mut a = Attempts::default();
        assert_eq!(status(&mut a), None);
        a.start("/n");
        assert_eq!(status(&mut a), Some(Status::Connecting));
        a.asked("/n");
        a.done("/n", Some("net.connman.iwd.InProgress"));
        assert_eq!(status(&mut a), Some(Status::Connecting));
        a.done("/n", Some("net.connman.iwd.Failed"));
        assert_eq!(status(&mut a), Some(Status::WrongPassword));
    }

    #[test]
    fn other_outcomes() {
        let mut a = Attempts::default();
        a.start("/n");
        a.done("/n", Some("net.connman.iwd.Failed"));
        assert_eq!(status(&mut a), Some(Status::Failed));
        a.start("/n");
        a.done("/n", Some("net.connman.iwd.Aborted"));
        assert_eq!(status(&mut a), None);
        a.start("/n");
        a.done("/n", None);
        assert_eq!(status(&mut a), None);
    }

    #[test]
    fn connecting_clears_the_failure() {
        let mut a = Attempts::default();
        a.start("/n");
        a.done("/n", Some("net.connman.iwd.Failed"));
        let mut w = Wifi {
            networks: vec![Network {
                path: "/n".into(),
                connected: true,
                status: Some(Status::Connected),
                ..Default::default()
            }],
            ..Default::default()
        };
        a.apply(&mut w);
        assert_eq!(w.networks[0].status, Some(Status::Connected));
        assert_eq!(status(&mut a), None);
    }
}
