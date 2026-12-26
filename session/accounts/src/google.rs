//! Google Calendar through the Google Calendar API (read-only).
//!
//! Sign-in is OAuth 2.0 for installed apps: Settings shows Google's own sign-in page in the browser widget; the
//! authorization code comes back to a one-shot listener on `http://127.0.0.1:<port>` (PKCE, so the code alone is
//! useless to anyone else), and `taunus-accountsd` trades it for an access token and a refresh token. Only the
//! daemon ever holds the tokens. It needs an OAuth client of type "Desktop app" from the Google Cloud Console
//! (Google Calendar API enabled), compiled in from build.conf: see [`Client`].
use crate::{merge_cals, now_ms, urlencode, Account, Cal, Event};
use chrono::{DateTime, NaiveDate};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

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

/// The OAuth client (type "Desktop app") this image was built with: build.conf, see build.conf.example.
/// It can be read out of the image; for installed apps Google does not treat the secret as confidential.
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

fn b64url(b: &[u8]) -> String {
    crate::base64(b).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// PKCE (RFC 7636) S256 challenge of a verifier.
pub fn challenge(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

fn random_token(bytes: usize) -> Result<String, String> {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(b64url(&b))
}

// ---------------------------------------------------------------- sign-in

/// One sign-in in progress: the page to show, and the listener waiting for Google to come back.
pub struct Flow {
    pub url: String,
    listener: TcpListener,
    verifier: String,
    state: String,
    redirect: String,
}

pub enum Wait {
    Code(String),
    /// the user said no, or Google refused (its error code)
    Denied(String),
    Cancelled,
    Timeout,
}

pub fn begin(ep: &Endpoints, client_id: &str) -> Result<Flow, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Can't wait for Google: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_token(48)?;
    let state = random_token(24)?;
    let url = format!(
        "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt={}",
        ep.auth,
        urlencode(client_id),
        urlencode(&redirect),
        urlencode(SCOPES),
        challenge(&verifier),
        state,
        urlencode("select_account consent"),
    );
    Ok(Flow { url, listener, verifier, state, redirect })
}

fn hex(c: &u8) -> Option<u8> {
    (*c as char).to_digit(16).map(|d| d as u8)
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            // on bytes: a multi-byte character after the % must not be cut
            b'%' => match (b.get(i + 1).and_then(hex), b.get(i + 2).and_then(hex)) {
                (Some(h), Some(l)) => {
                    out.push(h << 4 | l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `?a=b&c=d` of a request target.
fn query(target: &str) -> Option<Vec<(String, String)>> {
    let (path, q) = target.split_once('?')?;
    if path != "/" && !path.is_empty() {
        return None;
    }
    Some(
        q.split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (urldecode(k), urldecode(v))
            })
            .collect(),
    )
}

fn page(ok: bool) -> String {
    let (title, text) = if ok {
        ("Signed in", "You are signed in. You can go back to the device.")
    } else {
        ("Not signed in", "Sign-in was not completed. You can go back to the device.")
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><title>{title}</title>\
         <body style=\"font-family:sans-serif;background:#0f1115;color:#f3f2f5;display:flex;align-items:center;justify-content:center;height:100vh;margin:0\">\
         <div style=\"text-align:center\"><h1 style=\"font-weight:600\">{title}</h1><p style=\"color:#a8b0bd;font-size:1.2em\">{text}</p></div>"
    );
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}", body.len())
}

fn plain(code: &str) -> String {
    format!("HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

impl Flow {
    /// Waits for Google's redirect. `cancelled` is asked every 100 ms.
    pub fn wait(&self, cancelled: impl Fn() -> bool, timeout: Duration) -> Wait {
        let _ = self.listener.set_nonblocking(true);
        let start = Instant::now();
        loop {
            if cancelled() {
                return Wait::Cancelled;
            }
            if start.elapsed() > timeout {
                return Wait::Timeout;
            }
            match self.listener.accept() {
                Ok((s, _)) => {
                    if let Some(w) = self.answer(s) {
                        return w;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    /// One connection: Some when it was Google's redirect (the browser also asks for /favicon.ico and the like).
    fn answer(&self, mut s: TcpStream) -> Option<Wait> {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let head = String::from_utf8_lossy(&buf);
        let mut first = head.lines().next().unwrap_or("").split_whitespace();
        let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
        let q = match (method, query(target)) {
            ("GET", Some(q)) => q,
            _ => {
                let _ = s.write_all(plain("404 Not Found").as_bytes());
                return None;
            }
        };
        let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        if get("state") != Some(self.state.as_str()) {
            let _ = s.write_all(plain("400 Bad Request").as_bytes());
            return None;
        }
        if let Some(e) = get("error") {
            let _ = s.write_all(page(false).as_bytes());
            return Some(Wait::Denied(e.to_string()));
        }
        match get("code") {
            Some(c) if !c.is_empty() => {
                let _ = s.write_all(page(true).as_bytes());
                Some(Wait::Code(c.to_string()))
            }
            _ => {
                let _ = s.write_all(plain("400 Bad Request").as_bytes());
                None
            }
        }
    }
}

// ---------------------------------------------------------------- tokens

/// Google's failure in words a person can act on.
fn oauth_error(v: &Value, status: u16) -> String {
    match v["error"].as_str() {
        Some("invalid_grant") => "Signed out. Sign in again.".into(),
        Some("invalid_client") | Some("unauthorized_client") => {
            "Google does not accept this device's app ID. Check build.conf and build again.".into()
        }
        Some("access_denied") => "Sign-in was declined.".into(),
        _ => v["error_description"]
            .as_str()
            .or(v["error"]["message"].as_str())
            .map(|s| s.lines().next().unwrap_or(s).to_string())
            .unwrap_or_else(|| crate::status_text(status)),
    }
}

fn tokens(v: &Value) -> Option<(String, String, i64)> {
    let access = v["access_token"].as_str()?;
    Some((
        access.into(),
        v["refresh_token"].as_str().unwrap_or("").into(),
        now_ms() + v["expires_in"].as_i64().unwrap_or(3600) * 1000 - 60_000,
    ))
}

fn token_call(ag: &ureq::Agent, ep: &Endpoints, form: &[(&str, &str)]) -> Result<Value, String> {
    let mut r =
        ag.post(&ep.token).send_form(form.iter().copied()).map_err(|e| crate::net_text(&e))?;
    let status = r.status().as_u16();
    let v = r.body_mut().read_json::<Value>().unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(oauth_error(&v, status));
    }
    Ok(v)
}

/// The code Google handed back → tokens.
pub fn exchange(
    ag: &ureq::Agent,
    ep: &Endpoints,
    client: &Client,
    flow: &Flow,
    code: &str,
) -> Result<(String, String, i64), String> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", flow.redirect.as_str()),
        ("client_id", client.id.as_str()),
        ("code_verifier", flow.verifier.as_str()),
    ];
    if !client.secret.is_empty() {
        form.push(("client_secret", client.secret.as_str()));
    }
    let v = token_call(ag, ep, &form)?;
    let (access, refresh, expires) = tokens(&v).ok_or("Google did not answer with a sign-in.")?;
    if refresh.is_empty() {
        return Err("Google did not allow long-term access. Try again.".into());
    }
    Ok((access, refresh, expires))
}

/// A valid access token (refreshed when needed).
pub fn access(
    ag: &ureq::Agent,
    ep: &Endpoints,
    client: &Client,
    a: &mut Account,
) -> Result<String, String> {
    if !a.secret.is_empty() && a.expires_ms > now_ms() {
        return Ok(a.secret.clone());
    }
    if a.refresh.is_empty() {
        return Err("Signed out. Sign in again.".into());
    }
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", a.refresh.as_str()),
        ("client_id", client.id.as_str()),
    ];
    if !client.secret.is_empty() {
        form.push(("client_secret", client.secret.as_str()));
    }
    let v = token_call(ag, ep, &form)?;
    let (access, refresh, expires) = tokens(&v).ok_or("Google did not answer with a sign-in.")?;
    a.secret = access;
    if !refresh.is_empty() {
        a.refresh = refresh;
    }
    a.expires_ms = expires;
    Ok(a.secret.clone())
}

fn get(ag: &ureq::Agent, token: &str, url: &str) -> Result<Value, String> {
    let mut r = ag
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| crate::net_text(&e))?;
    let status = r.status().as_u16();
    let v = r.body_mut().with_config().limit(32 << 20).read_json::<Value>().unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let reason = v["error"]["errors"][0]["reason"]
            .as_str()
            .or(v["error"]["status"].as_str())
            .unwrap_or("");
        return Err(match (status, reason) {
            (403, "accessNotConfigured") | (403, "SERVICE_DISABLED") => "The Google Calendar API is not switched on for this device's app. Enable it in the Google Cloud Console.".into(),
            (401, _) => "Signed out. Sign in again.".into(),
            _ => oauth_error(&v, status),
        });
    }
    Ok(v)
}

/// The signed-in user's address, for the account name.
pub fn email(ag: &ureq::Agent, ep: &Endpoints, token: &str) -> Result<String, String> {
    let v = get(ag, token, &ep.userinfo)?;
    Ok(v["email"].as_str().unwrap_or("Google").to_string())
}

// ---------------------------------------------------------------- calendars and events

fn cals(v: &Value) -> Vec<Cal> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["deleted"].as_bool() != Some(true) && c["id"].as_str().is_some())
        .map(|c| Cal {
            id: c["id"].as_str().unwrap_or("").into(),
            name: c["summaryOverride"]
                .as_str()
                .or(c["summary"].as_str())
                .unwrap_or("Calendar")
                .into(),
            color: c["backgroundColor"].as_str().unwrap_or("").into(),
            // what the user has switched on in Google Calendar
            on: c["selected"].as_bool() == Some(true),
        })
        .collect()
}

fn when(v: &Value) -> Option<(i64, bool)> {
    if let Some(s) = v["dateTime"].as_str() {
        return DateTime::parse_from_rfc3339(s).ok().map(|d| (d.timestamp_millis(), false));
    }
    let d = NaiveDate::parse_from_str(v["date"].as_str()?, "%Y-%m-%d").ok()?;
    crate::ics::when(&icalendar::DatePerhapsTime::Date(d))
}

/// The events of one `events.list` answer.
fn events(v: &Value, cal: &str) -> Vec<Event> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["status"].as_str() != Some("cancelled"))
        .filter_map(|e| {
            let (start, all_day) = when(&e["start"])?;
            let (mut end, _) = when(&e["end"]).unwrap_or((start, all_day));
            if end <= start {
                end = start + if all_day { crate::DAY_MS } else { 0 };
            }
            Some(Event {
                cal: cal.into(),
                uid: e["id"].as_str().unwrap_or("").into(),
                title: e["summary"].as_str().filter(|s| !s.is_empty()).unwrap_or("Busy").into(),
                location: e["location"].as_str().unwrap_or("").lines().next().unwrap_or("").into(),
                start_ms: start,
                end_ms: end,
                all_day,
                ..Default::default()
            })
        })
        .collect()
}

fn rfc3339(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn sync(
    ag: &ureq::Agent,
    ep: &Endpoints,
    client: &Client,
    a: &mut Account,
    from: i64,
    to: i64,
) -> Result<crate::Fetched, String> {
    let token = access(ag, ep, client, a)?;
    // the calendars (paged)
    let mut found = vec![];
    let mut page: Option<String> = None;
    loop {
        let mut url =
            format!("{}/users/me/calendarList?minAccessRole=reader&maxResults=250", ep.api);
        if let Some(p) = &page {
            url += &format!("&pageToken={}", urlencode(p));
        }
        let v = get(ag, &token, &url)?;
        found.extend(cals(&v));
        match v["nextPageToken"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => break,
        }
    }
    merge_cals(a, found);
    Ok(crate::per_calendar(a, |c| {
        let mut out = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/calendars/{}/events?singleEvents=true&orderBy=startTime&maxResults=250&timeMin={}&timeMax={}&fields=nextPageToken,items(id,status,summary,location,start,end)",
                ep.api,
                urlencode(&c.id),
                urlencode(&rfc3339(from)),
                urlencode(&rfc3339(to)),
            );
            if let Some(p) = &page {
                url += &format!("&pageToken={}", urlencode(p));
            }
            let v = get(ag, &token, &url)?;
            out.extend(events(&v, &c.id));
            match v["nextPageToken"].as_str() {
                Some(p) => page = Some(p.to_string()),
                None => break,
            }
        }
        Ok(out)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;

    #[test]
    fn pkce_challenge_matches_the_rfc_example() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn decoding() {
        assert_eq!(urldecode("a%2Fb+c%3D"), "a/b c=");
        // a multi-byte character after %, a % at the end: no panic
        assert_eq!(urldecode("%é1"), "%é1");
        assert_eq!(urldecode("x%4"), "x%4");
        assert_eq!(urldecode("%41"), "A");
        assert_eq!(urldecode("100%"), "100%");
        assert_eq!(urldecode("%zz"), "%zz");
        let q = query("/?code=4%2F0Ab&state=xyz&scope=email+openid").unwrap();
        assert_eq!(q[0], ("code".to_string(), "4/0Ab".to_string()));
        assert_eq!(q[2].1, "email openid");
        assert!(query("/favicon.ico?x=1").is_none());
        assert!(query("/").is_none());
    }

    #[test]
    fn the_sign_in_address() {
        let f = begin(&Endpoints::google(), "id-123.apps.googleusercontent.com").unwrap();
        assert!(f.url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?client_id=id-123.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
        assert!(
            f.url.contains("code_challenge_method=S256") && f.url.contains("access_type=offline")
        );
        assert!(
            f.url.contains("calendar.readonly")
                && f.url.contains(&format!("code_challenge={}", challenge(&f.verifier)))
        );
        assert!(f.redirect.starts_with("http://127.0.0.1:"));
    }

    /// Plays the browser: asks the listener for `target`, returns the status line.
    fn visit(redirect: &str, target: &str) -> String {
        let addr = redirect.trim_start_matches("http://");
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\n\r\n").as_bytes()).unwrap();
        let mut r = String::new();
        s.read_to_string(&mut r).unwrap();
        r.lines().next().unwrap_or("").to_string()
    }

    #[test]
    fn the_listener_takes_only_googles_answer() {
        let f = begin(&Endpoints::google(), "id").unwrap();
        let (redirect, state) = (f.redirect.clone(), f.state.clone());
        let t = std::thread::spawn(move || f.wait(|| false, Duration::from_secs(10)));
        assert_eq!(visit(&redirect, "/favicon.ico"), "HTTP/1.1 404 Not Found");
        assert_eq!(visit(&redirect, "/?code=evil&state=wrong"), "HTTP/1.1 400 Bad Request");
        assert_eq!(visit(&redirect, &format!("/?state={state}")), "HTTP/1.1 400 Bad Request");
        assert_eq!(visit(&redirect, &format!("/?code=4%2Fgood&state={state}")), "HTTP/1.1 200 OK");
        match t.join().unwrap() {
            Wait::Code(c) => assert_eq!(c, "4/good"),
            _ => panic!("no code"),
        }
    }

    #[test]
    fn declining_and_cancelling() {
        let f = begin(&Endpoints::google(), "id").unwrap();
        let (redirect, state) = (f.redirect.clone(), f.state.clone());
        let t = std::thread::spawn(move || f.wait(|| false, Duration::from_secs(10)));
        visit(&redirect, &format!("/?error=access_denied&state={state}"));
        assert!(matches!(t.join().unwrap(), Wait::Denied(e) if e == "access_denied"));
        let f = begin(&Endpoints::google(), "id").unwrap();
        assert!(matches!(f.wait(|| true, Duration::from_secs(10)), Wait::Cancelled));
        assert!(matches!(f.wait(|| false, Duration::from_millis(250)), Wait::Timeout));
    }

    #[test]
    fn calendars_of_the_list() {
        let v = json!({"items":[
            {"id":"me@x.org","summary":"me@x.org","backgroundColor":"#9fe1e7","selected":true,"primary":true},
            {"id":"fam","summary":"Family","summaryOverride":"Us","selected":true},
            {"id":"holidays","summary":"Holidays"},
            {"id":"gone","deleted":true}]});
        let c = cals(&v);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].color.as_str(), c[0].on), ("#9fe1e7", true));
        assert_eq!(c[1].name, "Us");
        assert!(!c[2].on);
    }

    #[test]
    fn events_of_the_list() {
        let v = json!({"items":[
            {"id":"a","summary":"Standup","location":"Room 1\nFloor 2","start":{"dateTime":"2026-11-24T09:30:00+01:00"},"end":{"dateTime":"2026-11-24T10:00:00+01:00"}},
            {"id":"b","summary":"Holiday","start":{"date":"2026-12-24"},"end":{"date":"2026-12-26"}},
            {"id":"c","status":"cancelled","summary":"Nope","start":{"dateTime":"2026-11-24T09:30:00Z"},"end":{"dateTime":"2026-11-24T10:00:00Z"}},
            {"id":"d","start":{"dateTime":"2026-11-25T09:30:00Z"},"end":{"dateTime":"2026-11-25T10:00:00Z"}}]});
        let e = events(&v, "cal");
        assert_eq!(e.len(), 3);
        assert_eq!(
            e[0].start_ms,
            DateTime::parse_from_rfc3339("2026-11-24T08:30:00Z").unwrap().timestamp_millis()
        );
        assert_eq!(
            (e[0].end_ms - e[0].start_ms, e[0].location.as_str(), e[0].all_day),
            (30 * 60_000, "Room 1", false)
        );
        assert!(e[1].all_day);
        assert_eq!(
            e[1].end_ms - e[1].start_ms,
            2 * crate::DAY_MS,
            "two days (the end date is not included)"
        );
        assert_eq!(e[2].title, "Busy");
        assert_eq!(e[0].cal, "cal");
    }

    #[test]
    fn google_errors_in_words() {
        assert_eq!(
            oauth_error(&json!({"error":"invalid_grant"}), 400),
            "Signed out. Sign in again."
        );
        assert!(oauth_error(&json!({"error":"invalid_client"}), 401).contains("app ID"));
        assert_eq!(
            oauth_error(&json!({"error":{"message":"Rate Limit Exceeded"}}), 403),
            "Rate Limit Exceeded"
        );
        assert_eq!(oauth_error(&Value::Null, 500), crate::status_text(500));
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
                    json!({"items":[{"id":"me@x.org","summary":"me@x.org","backgroundColor":"#9fe1e7","selected":true},{"id":"hol","summary":"Holidays"}]})
                } else if line.contains("/calendars/me%40x.org/events") {
                    json!({"items":[{"id":"a","summary":"Standup","start":{"dateTime":"2026-11-24T09:30:00Z"},"end":{"dateTime":"2026-11-24T10:00:00Z"}}]})
                } else {
                    json!({"error":{"message":format!("unexpected {line}")}})
                };
                let b = body.to_string();
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).as_bytes());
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
        let Wait::Code(code) = flow.wait(|| false, Duration::from_secs(10)) else {
            panic!("no code")
        };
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
}
