//! Places by name and names of places, from OpenStreetMap's Nominatim (its policy: a real
//! User-Agent, at most one request a second, no searching as you type). Blocking: call off the UI
//! thread.
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// "Frankfurt am Main, Hessen, Germany"
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Up to 5 places called `q`, in the device's language; none for a blank `q`. Fails with a message
/// for the user (no connection, HTTP error, unreadable answer).
pub fn search(q: &str) -> Result<Vec<Place>, String> {
    let q = q.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let v = get("search", &[("q", q), ("format", "jsonv2"), ("limit", "5")])?;
    Ok(places(&v))
}

/// The name of the place at (lat, lon) (a town, not a street), "" if Nominatim knows none there.
/// Fails like [`search`].
pub fn reverse(lat: f64, lon: f64) -> Result<String, String> {
    let v = get(
        "reverse",
        &[
            ("lat", &format!("{lat:.5}")),
            ("lon", &format!("{lon:.5}")),
            ("format", "jsonv2"),
            ("zoom", "10"),
        ],
    )?;
    Ok(v["display_name"].as_str().map(short).unwrap_or_default())
}

fn get(path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    // one request a second, across threads
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some(t) = *last {
        std::thread::sleep(Duration::from_secs(1).saturating_sub(t.elapsed()));
    }
    let ag: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent(crate::USER_AGENT)
        .build()
        .into();
    let mut req = ag
        .get(format!("https://nominatim.openstreetmap.org/{path}"))
        .header("Accept-Language", lang());
    for (k, v) in query {
        req = req.query(*k, *v);
    }
    let r = req.call();
    *last = Some(Instant::now());
    let mut r = r.map_err(|e| match e {
        ureq::Error::StatusCode(c) => format!("The search answered {c}."),
        _ => "No connection to the internet.".to_string(),
    })?;
    r.body_mut().read_json::<Value>().map_err(|e| e.to_string())
}

fn lang() -> String {
    let l = taunus_i18n::current();
    let l = l.split(['_', '.', '-']).next().unwrap_or("en");
    if l.is_empty() || l == "C" {
        "en".into()
    } else {
        format!("{l},en")
    }
}

fn places(v: &Value) -> Vec<Place> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let n = |k: &str| p[k].as_str().and_then(|s| s.parse::<f64>().ok());
            Some(Place { name: short(p["display_name"].as_str()?), lat: n("lat")?, lon: n("lon")? })
        })
        .collect()
}

/// Nominatim's names list everything ("Römer, 11, Römerberg, Altstadt, Innenstadt 1, Frankfurt am
/// Main, Hessen, 60311, Deutschland"): the first part and the last three without postcodes are
/// enough.
fn short(name: &str) -> String {
    let parts: Vec<&str> = name
        .split(", ")
        .filter(|p| !p.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-'))
        .collect();
    if parts.len() <= 4 {
        return parts.join(", ");
    }
    let mut out = vec![parts[0]];
    out.extend(&parts[parts.len() - 3..]);
    out.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search() {
        let json = r#"[
            {"lat":"50.1106444","lon":"8.6820917",
             "display_name":"Frankfurt am Main, Hessen, Deutschland"},
            {"lat":"x","lon":"1","display_name":"broken"}
        ]"#;
        let v: Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            places(&v),
            vec![Place {
                name: "Frankfurt am Main, Hessen, Deutschland".into(),
                lat: 50.1106444,
                lon: 8.6820917
            }]
        );
    }

    #[test]
    fn short_names() {
        let long = "Römer, 11, Römerberg, Altstadt, Innenstadt 1, Frankfurt am Main, Hessen, \
                    60311, Deutschland";
        assert_eq!(short(long), "Römer, Frankfurt am Main, Hessen, Deutschland");
        assert_eq!(short("Berlin, Deutschland"), "Berlin, Deutschland");
    }

    #[test]
    #[ignore = "needs the internet"]
    fn live_search() {
        let p = search("Frankfurt am Main").unwrap();
        assert!((p[0].lat - 50.11).abs() < 0.1, "{p:?}");
        assert!(reverse(p[0].lat, p[0].lon).unwrap().contains("Frankfurt"));
    }
}
