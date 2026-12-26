//! Asking the user for files (docs/FILES.md): `taunus-filechooser` runs as a window of its own and
//! prints what was chosen. The protocol is here for both sides.
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const PROGRAM: &str = "taunus-filechooser";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Open,
    OpenMany,
    Folder,
    Save,
}

const MODES: [(&str, Mode); 4] = [
    ("open", Mode::Open),
    ("open-many", Mode::OpenMany),
    ("folder", Mode::Folder),
    ("save", Mode::Save),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub mode: Mode,
    /// the window's heading, else one that fits the mode
    pub title: Option<String>,
    /// `Save`: the suggested name
    pub name: Option<String>,
    /// only files ending in one of these (without the dot); empty: all
    pub extensions: Vec<String>,
    /// the folder to start in, else the home
    pub start: Option<PathBuf>,
}

impl Request {
    pub fn to_json(&self) -> Value {
        let mode = MODES.iter().find(|m| m.1 == self.mode).map_or("open", |m| m.0);
        json!({"mode": mode, "title": self.title, "name": self.name, "extensions": self.extensions,
            "start": self.start.as_ref().and_then(|p| p.to_str())})
    }

    /// Reads what `to_json` wrote; fails on bad JSON or an unknown mode, ignores fields of a wrong
    /// type.
    pub fn parse(text: &str) -> Result<Request, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("request: {e}"))?;
        let mode = v["mode"]
            .as_str()
            .and_then(|m| MODES.iter().find(|x| x.0 == m))
            .ok_or("request: unknown \"mode\"")?
            .1;
        let field = |k: &str| v[k].as_str().map(str::to_string);
        Ok(Request {
            mode,
            title: field("title"),
            name: field("name"),
            extensions: v["extensions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.as_str())
                .map(|e| e.trim_start_matches('.').to_lowercase())
                .collect(),
            start: field("start").map(PathBuf::from),
        })
    }

    /// Is a file of this name offered?
    pub fn accepts(&self, name: &str) -> bool {
        self.extensions.is_empty()
            || name
                .rsplit_once('.')
                .is_some_and(|(_, e)| self.extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
    }
}

/// The chooser's answer line.
pub fn answer(paths: &[PathBuf]) -> String {
    json!({"paths": paths.iter().filter_map(|p| p.to_str()).collect::<Vec<_>>()}).to_string()
}

fn parse_answer(out: &str) -> Option<Vec<PathBuf>> {
    let v: Value = out.lines().find_map(|l| serde_json::from_str(l).ok())?;
    let paths: Vec<PathBuf> =
        v["paths"].as_array()?.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect();
    (!paths.is_empty()).then_some(paths)
}

/// Show the chooser and wait for the user: None when cancelled, an error when it cannot be started.
/// Blocks, so not on the UI thread.
pub fn choose(request: &Request) -> Result<Option<Vec<PathBuf>>, String> {
    choose_with(request, &[])
}

/// [`choose`] with extra environment for the chooser: the shell starts it with the apps' Wayland
/// socket.
pub fn choose_with(
    request: &Request,
    env: &[(&str, &str)],
) -> Result<Option<Vec<PathBuf>>, String> {
    let out = Command::new(PROGRAM)
        .envs(env.iter().copied())
        .arg(request.to_json().to_string())
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{PROGRAM}: {e}"))?;
    // ended from outside (the shell) counts as cancelled
    Ok(parse_answer(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol() {
        let r = Request {
            mode: Mode::Save,
            title: Some("T".into()),
            name: Some("a.txt".into()),
            extensions: vec!["txt".into()],
            start: Some("/home/pad".into()),
        };
        assert_eq!(Request::parse(&r.to_json().to_string()).unwrap(), r);
        assert!(r.accepts("x.TXT") && !r.accepts("x.png") && !r.accepts("txt"));
        assert!(Request::parse(r#"{"mode":"delete"}"#).is_err());
        assert!(Request::default().accepts("anything"));
        assert_eq!(parse_answer(&format!("{}\n", answer(&["/a".into()]))), Some(vec!["/a".into()]));
        assert_eq!(parse_answer(""), None);
    }
}
