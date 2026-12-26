//! Sign-in: PKCE, the page to show, and the one-shot listener Google redirects back to.
use super::{Endpoints, SCOPES};
use crate::urlencode;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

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

/// One sign-in in progress: the page to show, and the listener waiting for Google to come back.
pub struct Flow {
    pub url: String,
    listener: TcpListener,
    pub(super) verifier: String,
    pub(super) state: String,
    pub(super) redirect: String,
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
        "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&\
            code_challenge_method=S256&state={}&access_type=offline&prompt={}",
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
        "<!doctype html><meta charset=utf-8><meta name=viewport \
            content=\"width=device-width,initial-scale=1\"><title>{title}</title>\
         <body style=\"font-family:sans-serif;background:#0f1115;color:#f3f2f5;display:flex;\
         align-items:center;justify-content:center;height:100vh;margin:0\">\
         <div style=\"text-align:center\"><h1 style=\"font-weight:600\">{title}</h1><p \
         style=\"color:#a8b0bd;font-size:1.2em\">{text}</p></div>"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: \
    {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    )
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

    /// One connection: Some when it was Google's redirect (the browser also asks for /favicon.ico
    /// and the like).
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

#[cfg(test)]
mod tests {
    use super::super::tests::visit;
    use super::*;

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
        assert!(f.url.starts_with(concat!(
            "https://accounts.google.com/o/oauth2/v2/auth",
            "?client_id=id-123.apps.googleusercontent.com",
            "&redirect_uri=http%3A%2F%2F127.0.0.1%3A",
        )));
        assert!(
            f.url.contains("code_challenge_method=S256") && f.url.contains("access_type=offline")
        );
        assert!(
            f.url.contains("calendar.readonly")
                && f.url.contains(&format!("code_challenge={}", challenge(&f.verifier)))
        );
        assert!(f.redirect.starts_with("http://127.0.0.1:"));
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
}
