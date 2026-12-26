//! Sign-in and sync together, against a fake Google.
use super::*;
use crate::Account;
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// Plays the browser: asks the listener for `target`, returns the status line.
pub(super) fn visit(redirect: &str, target: &str) -> String {
    let addr = redirect.trim_start_matches("http://");
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\n\r\n").as_bytes()).unwrap();
    let mut r = String::new();
    s.read_to_string(&mut r).unwrap();
    r.lines().next().unwrap_or("").to_string()
}

/// A little fake of Google's servers on localhost: token endpoint, userinfo and the calendar API.
fn fake_google() -> Endpoints {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            // the head, then as many body bytes as it announces
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            let (head_end, len) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (i + 4, len);
                }
                if n == 0 {
                    break (buf.len(), 0);
                }
            };
            while buf.len() < head_end + len {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let req = String::from_utf8_lossy(&buf).to_string();
            let line = req.lines().next().unwrap_or("").to_string();
            let body = if line.starts_with("POST /token") {
                if req.contains("grant_type=refresh_token") {
                    json!({"access_token":"at2","expires_in":3600})
                } else {
                    assert!(
                        req.contains("code_verifier=") && req.contains("code=4%2Fgood"),
                        "{req}"
                    );
                    json!({"access_token":"at1","refresh_token":"rt1","expires_in":3600})
                }
            } else if !req.contains("Authorization: Bearer at")
                && !req.contains("authorization: Bearer at")
            {
                json!({"error":{"message":"no token"}})
            } else if line.contains("/userinfo") {
                json!({"email":"me@x.org"})
            } else if line.contains("/calendarList") {
                json!({"items":[
                    {"id":"me@x.org","summary":"me@x.org","backgroundColor":"#9fe1e7",
                        "selected":true},
                    {"id":"hol","summary":"Holidays"}]})
            } else if line.contains("/calendars/me%40x.org/events") {
                json!({"items":[{"id":"a","summary":"Standup",
                    "start":{"dateTime":"2026-11-24T09:30:00Z"},
                    "end":{"dateTime":"2026-11-24T10:00:00Z"}}]})
            } else {
                json!({"error":{"message":format!("unexpected {line}")}})
            };
            let b = body.to_string();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json";
            let len = b.len();
            let _ = s.write_all(
                format!("{head}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{b}")
                    .as_bytes(),
            );
        }
    });
    Endpoints {
        auth: format!("{base}/auth"),
        token: format!("{base}/token"),
        userinfo: format!("{base}/userinfo"),
        api: format!("{base}/calendar/v3"),
    }
}

#[test]
fn sign_in_and_sync_against_a_fake_google() {
    let ep = fake_google();
    let client = Client { id: "id".into(), secret: "sec".into() };
    let ag = crate::agent();
    let flow = begin(&ep, &client.id).unwrap();
    let (redirect, state) = (flow.redirect.clone(), flow.state.clone());
    std::thread::spawn(move || visit(&redirect, &format!("/?code=4%2Fgood&state={state}")));
    let Wait::Code(code) = flow.wait(|| false, Duration::from_secs(10)) else { panic!("no code") };
    let (access, refresh, expires) = exchange(&ag, &ep, &client, &flow, &code).unwrap();
    assert_eq!((access.as_str(), refresh.as_str()), ("at1", "rt1"));
    assert_eq!(email(&ag, &ep, &access).unwrap(), "me@x.org");
    let mut a = Account {
        kind: "google".into(),
        name: "me@x.org".into(),
        secret: access,
        refresh,
        expires_ms: expires,
        ..Default::default()
    };
    let (from, to) = (0, i64::MAX / 4);
    let ev = sync(&ag, &ep, &client, &mut a, from, to).unwrap().events;
    assert_eq!(a.calendars.len(), 2);
    assert_eq!(ev.len(), 1, "only the calendar that is on is read");
    assert_eq!((ev[0].title.as_str(), ev[0].cal.as_str()), ("Standup", "me@x.org"));
    // an expired token is refreshed
    a.expires_ms = 0;
    a.secret.clear();
    sync(&ag, &ep, &client, &mut a, from, to).unwrap();
    assert_eq!(a.secret, "at2");
    assert_eq!(a.refresh, "rt1", "the refresh token stays");
}
