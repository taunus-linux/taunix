//! CalDAV (RFC 4791): discovery (principal → calendar home → calendars) and a time-range query
//! per calendar. iCloud: https://caldav.icloud.com with an app-specific password.
use crate::{basic, ics, merge_cals, Account, Cal};
use chrono::{DateTime, Utc};

pub const ICLOUD: &str = "https://caldav.icloud.com/";

struct Dav<'a> {
    ag: &'a ureq::Agent,
    auth: String,
}

/// Multistatus responses: (href, the `<prop>` element's children as (local name, text / nested
/// href)).
type Props = Vec<(String, Vec<(String, String, Vec<String>)>)>;

fn origin(url: &str) -> &str {
    let rest = url.find("://").map(|i| i + 3).unwrap_or(0);
    match url[rest..].find('/') {
        Some(i) => &url[..rest + i],
        None => url,
    }
}

pub fn join(base: &str, href: &str) -> String {
    if href.contains("://") {
        href.to_string()
    } else if href.starts_with('/') {
        format!("{}{}", origin(base), href)
    } else {
        format!("{}/{}", base.trim_end_matches('/'), href)
    }
}

impl Dav<'_> {
    fn req(&self, method: &str, url: &str, depth: &str, body: &str) -> Result<String, String> {
        let req = ureq::http::Request::builder()
            .method(method)
            .uri(url)
            .header("Authorization", &self.auth)
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_string())
            .map_err(|e| e.to_string())?;
        let mut r = self.ag.run(req).map_err(|e| crate::net_text(&e))?;
        let code = r.status().as_u16();
        if code != 207 && !(200..300).contains(&code) {
            return Err(crate::status_text(code));
        }
        r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| crate::net_text(&e))
    }

    fn props(&self, method: &str, url: &str, depth: &str, body: &str) -> Result<Props, String> {
        parse(&self.req(method, url, depth, body)?)
    }
}

pub fn parse(xml: &str) -> Result<Props, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("Bad server answer: {e}"))?;
    let mut out = vec![];
    for resp in doc.descendants().filter(|n| n.tag_name().name() == "response") {
        let href = resp
            .children()
            .find(|n| n.tag_name().name() == "href")
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut props = vec![];
        for ps in resp.children().filter(|n| n.tag_name().name() == "propstat") {
            let ok = ps
                .children()
                .find(|n| n.tag_name().name() == "status")
                .and_then(|n| n.text())
                .map(|s| s.contains(" 200"))
                .unwrap_or(true);
            if !ok {
                continue;
            }
            for prop in ps.children().filter(|n| n.tag_name().name() == "prop") {
                for p in prop.children().filter(|n| n.is_element()) {
                    let text = p.text().unwrap_or("").trim().to_string();
                    // nested: hrefs (principal, home) and child element names (resourcetype, comp
                    // names)
                    let mut kids = vec![];
                    for k in p.descendants().skip(1).filter(|n| n.is_element()) {
                        match k.tag_name().name() {
                            "href" => kids.push(k.text().unwrap_or("").trim().to_string()),
                            "comp" => {
                                kids.push(format!("comp:{}", k.attribute("name").unwrap_or("")))
                            }
                            n => kids.push(format!("el:{n}")),
                        }
                    }
                    props.push((p.tag_name().name().to_string(), text, kids));
                }
            }
        }
        out.push((href, props));
    }
    Ok(out)
}

fn prop<'a>(
    p: &'a [(String, String, Vec<String>)],
    name: &str,
) -> Option<&'a (String, String, Vec<String>)> {
    p.iter().find(|x| x.0 == name)
}

fn color(c: &str) -> String {
    // Apple sends #RRGGBBAA
    let c = c.trim();
    match c.get(..7) {
        Some(rgb) if c.len() == 9 && c.starts_with('#') => rgb.to_string(),
        _ => c.to_string(),
    }
}

fn base(a: &Account) -> String {
    if a.kind == "icloud" {
        ICLOUD.to_string()
    } else {
        crate::clean_url(&a.url)
    }
}

const PRINCIPAL: &str = concat!(
    r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" "#,
    r#"xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:current-user-principal/>"#,
    r#"<c:calendar-home-set/></d:prop></d:propfind>"#,
);
const HOME: &str = concat!(
    r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" "#,
    r#"xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-home-set/></d:prop>"#,
    r#"</d:propfind>"#,
);
const CALENDARS: &str = concat!(
    r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" "#,
    r#"xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/"><d:prop>"#,
    r#"<d:resourcetype/><d:displayname/><a:calendar-color/>"#,
    r#"<c:supported-calendar-component-set/></d:prop></d:propfind>"#,
);

/// The URL of the collection that holds the calendars.
fn calendar_home(d: &Dav, start: &str) -> Result<String, String> {
    let r = d.props("PROPFIND", start, "0", PRINCIPAL)?;
    let first = r.first().map(|x| x.1.clone()).unwrap_or_default();
    if let Some(h) = prop(&first, "calendar-home-set").and_then(|p| p.2.first()) {
        return Ok(join(start, h));
    }
    let principal = prop(&first, "current-user-principal")
        .and_then(|p| p.2.first())
        .ok_or("This server does not offer calendars (no CalDAV principal).")?;
    let principal = join(start, principal);
    let r = d.props("PROPFIND", &principal, "0", HOME)?;
    r.first()
        .and_then(|x| prop(&x.1, "calendar-home-set").and_then(|p| p.2.first()))
        .map(|h| join(&principal, h))
        .ok_or_else(|| "No calendar home on this server.".into())
}

/// The collection's entry as a calendar, if it is one that holds events.
fn calendar(home: &str, href: &str, p: &[(String, String, Vec<String>)]) -> Option<Cal> {
    let is_cal = prop(p, "resourcetype").is_some_and(|r| r.2.iter().any(|k| k == "el:calendar"));
    let comps = prop(p, "supported-calendar-component-set").map(|r| r.2.as_slice()).unwrap_or(&[]);
    let events = comps.is_empty() || comps.iter().any(|c| c == "comp:VEVENT");
    if !is_cal || !events {
        return None;
    }
    let name = prop(p, "displayname")
        .map(|x| x.1.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Calendar".into());
    Some(Cal {
        id: join(home, href),
        name,
        color: prop(p, "calendar-color").map(|x| color(&x.1)).unwrap_or_default(),
        on: true,
    })
}

/// Finds the calendars of the account.
fn discover(d: &Dav, start: &str) -> Result<Vec<Cal>, String> {
    let home = calendar_home(d, start)?;
    let r = d.props("PROPFIND", &home, "1", CALENDARS)?;
    let cals: Vec<Cal> = r.iter().filter_map(|(href, p)| calendar(&home, href, p)).collect();
    if cals.is_empty() {
        return Err("No calendars found in this account.".into());
    }
    Ok(cals)
}

fn stamp(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

pub fn sync(
    ag: &ureq::Agent,
    a: &mut Account,
    from: i64,
    to: i64,
) -> Result<crate::Fetched, String> {
    let d = Dav { ag, auth: basic(&a.user, &a.secret) };
    let cals = discover(&d, &base(a))?;
    merge_cals(a, cals);
    let q = format!(
        concat!(
            r#"<?xml version="1.0"?><c:calendar-query xmlns:d="DAV:" "#,
            r#"xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-data/></d:prop>"#,
            r#"<c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT">"#,
            r#"<c:time-range start="{}" end="{}"/></c:comp-filter></c:comp-filter>"#,
            r#"</c:filter></c:calendar-query>"#,
        ),
        stamp(from),
        stamp(to)
    );
    Ok(crate::per_calendar(a, |c| {
        let mut out = vec![];
        for (_, p) in d.props("REPORT", &c.id, "1", &q)? {
            if let Some(data) = prop(&p, "calendar-data") {
                for mut e in ics::events(&data.1, from, to) {
                    e.cal = c.id.clone();
                    out.push(e);
                }
            }
        }
        Ok(out)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_with_alpha_lose_it() {
        assert_eq!(color("#11223344"), "#112233");
        assert_eq!(color("#112233"), "#112233");
        assert_eq!(color("#11223é4"), "#11223é4");
    }

    #[test]
    fn joins() {
        assert_eq!(
            join("https://caldav.icloud.com/", "/123/principal/"),
            "https://caldav.icloud.com/123/principal/"
        );
        assert_eq!(
            join("https://a.b/x/", "https://p1.b:443/9/calendars/"),
            "https://p1.b:443/9/calendars/"
        );
        assert_eq!(origin("https://p1.b:443/9/x"), "https://p1.b:443");
    }

    #[test]
    fn parses_calendar_list() {
        let xml = r#"<?xml version="1.0"?>
<multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
 <response><href>/9/calendars/</href><propstat><prop>
   <resourcetype><collection/></resourcetype></prop>
   <status>HTTP/1.1 200 OK</status></propstat></response>
 <response><href>/9/calendars/home/</href><propstat><prop>
   <resourcetype><collection/><C:calendar/></resourcetype><displayname>Home</displayname>
   <calendar-color xmlns="http://apple.com/ns/ical/">#FF2968FF</calendar-color>
   <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
   </prop><status>HTTP/1.1 200 OK</status></propstat></response>
 <response><href>/9/calendars/tasks/</href><propstat><prop>
   <resourcetype><collection/><C:calendar/></resourcetype><displayname>Reminders</displayname>
   <C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set>
   </prop><status>HTTP/1.1 200 OK</status></propstat></response>
</multistatus>"#;
        let r = parse(xml).unwrap();
        assert_eq!(r.len(), 3);
        let home = &r[1].1;
        assert!(prop(home, "resourcetype").unwrap().2.contains(&"el:calendar".to_string()));
        assert_eq!(color(&prop(home, "calendar-color").unwrap().1), "#FF2968");
        assert_eq!(
            prop(&r[2].1, "supported-calendar-component-set").unwrap().2,
            vec!["comp:VTODO"]
        );
    }
}
