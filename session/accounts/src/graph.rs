//! Microsoft 365 / Outlook.com / Exchange Online through Microsoft Graph. Sign-in with the OAuth
//! device code flow: the device prints a short code, the user enters it at
//! microsoft.com/devicelogin on their phone. Needs an Azure app registration (public client, "Allow
//! public client flows").
use crate::{merge_cals, now_ms, Account, Cal, Event};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::Value;

const LOGIN: &str = "https://login.microsoftonline.com/common/oauth2/v2.0";
const GRAPH: &str = "https://graph.microsoft.com/v1.0";
pub const SCOPES: &str = "offline_access User.Read Calendars.Read";

#[derive(Deserialize, Debug, Clone)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default = "five")]
    pub interval: u64,
    #[serde(default)]
    pub expires_in: u64,
}

fn five() -> u64 {
    5
}

pub enum Poll {
    Pending,
    SlowDown,
    Done { access: String, refresh: String, expires_ms: i64 },
    Failed(String),
}

fn form(ag: &ureq::Agent, url: &str, f: &[(&str, &str)]) -> Result<Value, String> {
    let mut r = ag.post(url).send_form(f.iter().copied()).map_err(|e| crate::net_text(&e))?;
    r.body_mut().read_json::<Value>().map_err(|e| crate::net_text(&e))
}

pub fn device_start(ag: &ureq::Agent, client_id: &str) -> Result<DeviceCode, String> {
    if client_id.is_empty() {
        return Err(
            "Microsoft sign-in needs an app ID (microsoft_client_id in accounts.json).".into()
        );
    }
    let v =
        form(ag, &format!("{LOGIN}/devicecode"), &[("client_id", client_id), ("scope", SCOPES)])?;
    if let Some(e) = v.get("error_description").and_then(|e| e.as_str()) {
        return Err(e.lines().next().unwrap_or(e).to_string());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn tokens(v: &Value) -> Poll {
    match (v["access_token"].as_str(), v["error"].as_str()) {
        (Some(a), _) => Poll::Done {
            access: a.into(),
            refresh: v["refresh_token"].as_str().unwrap_or("").into(),
            expires_ms: now_ms() + v["expires_in"].as_i64().unwrap_or(3600) * 1000 - 60_000,
        },
        (_, Some("authorization_pending")) => Poll::Pending,
        (_, Some("slow_down")) => Poll::SlowDown,
        (_, Some("authorization_declined")) => Poll::Failed("Sign-in was declined.".into()),
        (_, Some("expired_token")) => Poll::Failed("The code expired. Try again.".into()),
        (_, e) => Poll::Failed(
            v["error_description"]
                .as_str()
                .or(e)
                .unwrap_or("Sign-in failed.")
                .lines()
                .next()
                .unwrap_or("")
                .into(),
        ),
    }
}

pub fn device_poll(ag: &ureq::Agent, client_id: &str, device_code: &str) -> Poll {
    match form(
        ag,
        &format!("{LOGIN}/token"),
        &[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", client_id),
            ("device_code", device_code),
        ],
    ) {
        Ok(v) => tokens(&v),
        Err(e) => Poll::Failed(e),
    }
}

/// A valid access token (refreshed when needed; the refresh token rotates).
pub fn access(ag: &ureq::Agent, a: &mut Account, client_id: &str) -> Result<String, String> {
    if !a.secret.is_empty() && a.expires_ms > now_ms() {
        return Ok(a.secret.clone());
    }
    if a.refresh.is_empty() {
        return Err("Signed out. Sign in again.".into());
    }
    let v = form(
        ag,
        &format!("{LOGIN}/token"),
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", &a.refresh),
            ("scope", SCOPES),
        ],
    )?;
    match tokens(&v) {
        Poll::Done { access, refresh, expires_ms } => {
            a.secret = access;
            if !refresh.is_empty() {
                a.refresh = refresh;
            }
            a.expires_ms = expires_ms;
            Ok(a.secret.clone())
        }
        Poll::Failed(e) => Err(format!("Signed out ({e}). Sign in again.")),
        _ => Err("Sign-in pending.".into()),
    }
}

fn get(ag: &ureq::Agent, token: &str, url: &str) -> Result<Value, String> {
    let mut r = ag
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Prefer", "outlook.timezone=\"UTC\"")
        .call()
        .map_err(|e| crate::net_text(&e))?;
    if !r.status().is_success() {
        return Err(crate::status_text(r.status().as_u16()));
    }
    r.body_mut().with_config().limit(32 << 20).read_json::<Value>().map_err(|e| crate::net_text(&e))
}

/// The signed-in user's address, for the account name.
pub fn me(ag: &ureq::Agent, token: &str) -> Result<String, String> {
    let v = get(ag, token, &format!("{GRAPH}/me?$select=mail,userPrincipalName,displayName"))?;
    Ok(v["mail"]
        .as_str()
        .or(v["userPrincipalName"].as_str())
        .or(v["displayName"].as_str())
        .unwrap_or("Microsoft")
        .to_string())
}

fn utc_ms(v: &Value) -> Option<i64> {
    let s = v["dateTime"].as_str()?;
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|n| n.and_utc().timestamp_millis())
}

fn iso(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// Graph's preset colour names → hex
fn color(v: &Value) -> String {
    if let Some(h) = v["hexColor"].as_str().filter(|h| h.starts_with('#')) {
        return h.to_string();
    }
    match v["color"].as_str().unwrap_or("") {
        "lightBlue" => "#5ea0ef",
        "lightGreen" => "#6cc04a",
        "lightOrange" => "#f2a341",
        "lightGray" => "#a0a0a0",
        "lightYellow" => "#e8d44d",
        "lightTeal" => "#4cc2c4",
        "lightPink" => "#ee7bb8",
        "lightBrown" => "#b58863",
        "lightRed" => "#e8605a",
        _ => "",
    }
    .into()
}

pub fn sync(
    ag: &ureq::Agent,
    a: &mut Account,
    client_id: &str,
    from: i64,
    to: i64,
) -> Result<crate::Fetched, String> {
    let token = access(ag, a, client_id)?;
    let v = get(ag, &token, &format!("{GRAPH}/me/calendars?$select=id,name,color,hexColor"))?;
    let cals = v["value"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|c| Cal {
                    id: c["id"].as_str().unwrap_or("").into(),
                    name: c["name"].as_str().unwrap_or("Calendar").into(),
                    color: color(c),
                    on: true,
                })
                .collect()
        })
        .unwrap_or_default();
    merge_cals(a, cals);
    Ok(crate::per_calendar(a, |c| {
        let mut out = vec![];
        let mut url = Some(format!(
            "{GRAPH}/me/calendars/{}/calendarView?startDateTime={}&endDateTime={}&$top=250&\
                $select=id,subject,start,end,isAllDay,location,isCancelled,showAs",
            crate::urlencode(&c.id),
            iso(from),
            iso(to)
        ));
        while let Some(u) = url.take() {
            let v = get(ag, &token, &u)?;
            for e in v["value"].as_array().into_iter().flatten() {
                if e["isCancelled"].as_bool() == Some(true) {
                    continue;
                }
                let (Some(mut s), Some(mut en)) = (utc_ms(&e["start"]), utc_ms(&e["end"])) else {
                    continue;
                };
                let all_day = e["isAllDay"].as_bool() == Some(true);
                if all_day {
                    // all-day events come as UTC midnights of the dates: anchor them to local
                    // midnight
                    let d = |ms: i64| {
                        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
                            .unwrap_or_default()
                            .date_naive()
                    };
                    let days = (en - s) / crate::DAY_MS;
                    s = crate::ics::when(&icalendar::DatePerhapsTime::Date(d(s)))
                        .map(|x| x.0)
                        .unwrap_or(s);
                    en = s + days.max(1) * crate::DAY_MS;
                }
                out.push(Event {
                    cal: c.id.clone(),
                    uid: e["id"].as_str().unwrap_or("").into(),
                    title: e["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or("Busy").into(),
                    location: e["location"]["displayName"].as_str().unwrap_or("").into(),
                    start_ms: s,
                    end_ms: en,
                    all_day,
                    ..Default::default()
                });
            }
            url = v["@odata.nextLink"].as_str().map(String::from);
        }
        Ok(out)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_answers() {
        assert!(matches!(
            tokens(&serde_json::json!({"error":"authorization_pending"})),
            Poll::Pending
        ));
        assert!(matches!(tokens(&serde_json::json!({"error":"expired_token"})), Poll::Failed(_)));
        match tokens(&serde_json::json!({"access_token":"a","refresh_token":"r","expires_in":3600}))
        {
            Poll::Done { access, refresh, expires_ms } => {
                assert_eq!((access.as_str(), refresh.as_str()), ("a", "r"));
                assert!(expires_ms > now_ms());
            }
            _ => panic!(),
        }
    }

    #[test]
    fn graph_times() {
        let v = serde_json::json!({"dateTime":"2026-11-24T08:30:00.0000000","timeZone":"UTC"});
        assert_eq!(
            utc_ms(&v),
            Some(
                chrono::DateTime::parse_from_rfc3339("2026-11-24T08:30:00Z")
                    .unwrap()
                    .timestamp_millis()
            )
        );
    }
}
