//! Tokens: the code traded for them, the refresh, and authorized requests.
use super::{Client, Endpoints, Flow};
use crate::{now_ms, Account};
use serde_json::Value;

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

pub(super) fn get(ag: &ureq::Agent, token: &str, url: &str) -> Result<Value, String> {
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
            (403, "accessNotConfigured") | (403, "SERVICE_DISABLED") => "The Google Calendar API \
                is not switched on for this device's app. Enable it in the Google Cloud \
                Console."
                .into(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
