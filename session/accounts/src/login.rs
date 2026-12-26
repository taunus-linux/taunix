//! The sign-ins (Google page, Microsoft device code) in their threads.
use crate::{Daemon, Ev};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Duration;
use taunus_accounts::*;

impl Daemon {
    /// Google: the browser widget shows Google's sign-in page; the answer comes back to a listener
    /// on localhost.
    pub(crate) fn google_login_start(&mut self) {
        let client = google::Client::built_in();
        let gen = self.login_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cur = self.login_gen.clone();
        self.login = json!({"kind":"google","stage":"starting"});
        self.changed();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if !client.ready() {
                let _ = tx.send(Ev::LoginDone(
                    gen,
                    "google",
                    Err("This build has no Google sign-in.".into()),
                ));
                return;
            }
            let ag = agent();
            let ep = google::Endpoints::google();
            let flow = match google::begin(&ep, &client.id) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(Ev::LoginDone(gen, "google", Err(e)));
                    return;
                }
            };
            let _ = tx.send(Ev::Login(
                json!({"kind":"google","stage":"browser","url":flow.url,"gen":gen}),
            ));
            let code = match flow
                .wait(|| cur.load(Ordering::SeqCst) != gen, Duration::from_secs(15 * 60))
            {
                google::Wait::Code(c) => c,
                google::Wait::Cancelled => return,
                google::Wait::Denied(_) => {
                    let _ =
                        tx.send(Ev::LoginDone(gen, "google", Err("Sign-in was declined.".into())));
                    return;
                }
                google::Wait::Timeout => {
                    let _ = tx.send(Ev::LoginDone(
                        gen,
                        "google",
                        Err("Sign-in took too long. Try again.".into()),
                    ));
                    return;
                }
            };
            let _ = tx.send(Ev::Login(json!({"kind":"google","stage":"finishing","gen":gen})));
            let r = (|| {
                let (access, refresh, expires_ms) =
                    google::exchange(&ag, &ep, &client, &flow, &code)?;
                let name = google::email(&ag, &ep, &access).unwrap_or_else(|_| "Google".into());
                Ok(Account {
                    kind: "google".into(),
                    name,
                    secret: access,
                    refresh,
                    expires_ms,
                    ..Default::default()
                })
            })();
            let _ = tx.send(Ev::LoginDone(gen, "google", r));
        });
    }

    pub(crate) fn login_start(&mut self) {
        let cid = self.store.ms_client_id();
        let gen = self.login_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cur = self.login_gen.clone();
        self.login = json!({"kind":"microsoft","stage":"starting"});
        self.changed();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ag = agent();
            let dc = match graph::device_start(&ag, &cid) {
                Ok(d) => d,
                Err(e) => {
                    let _ = tx.send(Ev::LoginDone(gen, "microsoft", Err(e)));
                    return;
                }
            };
            let until = now_ms() + dc.expires_in.max(60) as i64 * 1000;
            let _ = tx.send(Ev::Login(json!({"kind":"microsoft","stage":"code",
                "code":dc.user_code,"url":dc.verification_uri,"until":until,"gen":gen})));
            let mut wait = dc.interval.max(1);
            loop {
                std::thread::sleep(Duration::from_secs(wait));
                if now_ms() > until {
                    let _ = tx.send(Ev::LoginDone(
                        gen,
                        "microsoft",
                        Err("The code expired. Try again.".into()),
                    ));
                    return;
                }
                // cancelled or restarted
                if cur.load(Ordering::SeqCst) != gen {
                    return;
                }
                match graph::device_poll(&ag, &cid, &dc.device_code) {
                    graph::Poll::Pending => {}
                    graph::Poll::SlowDown => wait += 5,
                    graph::Poll::Failed(e) => {
                        let _ = tx.send(Ev::LoginDone(gen, "microsoft", Err(e)));
                        return;
                    }
                    graph::Poll::Done { access, refresh, expires_ms } => {
                        let name = graph::me(&ag, &access).unwrap_or_else(|_| "Microsoft".into());
                        let a = Account {
                            kind: "microsoft".into(),
                            name,
                            secret: access,
                            refresh,
                            expires_ms,
                            ..Default::default()
                        };
                        let _ = tx.send(Ev::LoginDone(gen, "microsoft", Ok(a)));
                        return;
                    }
                }
            }
        });
    }
}
