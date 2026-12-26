//! Installed apps from .desktop files (what Gio.AppInfo.get_all() gave the Python shell), their
//! icons (freedesktop icon theme lookup, PNG/SVG paths) and launching them.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// desktop id, e.g. "org.mozilla.firefox.desktop"
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub exec: String,
    pub wm_class: Option<String>,
    pub path: PathBuf,
    shown: bool,
}

impl App {
    /// Should appear on the home grid.
    pub fn should_show(&self) -> bool {
        self.shown && !crate::HIDDEN_APPS.contains(&self.id.as_str())
    }

    /// A Taunus app (Clock, Calendar, Browser, ...): its desktop id or the program it starts is `taunus-...`.
    pub fn is_taunus(&self) -> bool {
        let prog = self.argv().into_iter().next().unwrap_or_default();
        let prog = prog.rsplit('/').next().unwrap_or("");
        self.id.starts_with("taunus-") || prog.starts_with("taunus-")
    }

    /// On the launcher: Taunus apps, and other apps only when `enabled` (Settings > Developer > Launcher apps) lists them.
    pub fn in_launcher(&self, enabled: &[String]) -> bool {
        self.should_show() && (self.is_taunus() || enabled.contains(&self.id))
    }

    /// Does a window with this app_id belong to this app (desktop id or StartupWMClass)?
    pub fn matches(&self, app_id: &str) -> bool {
        let want = app_id.to_lowercase();
        let id = self.id.to_lowercase();
        let id = id.strip_suffix(".desktop").unwrap_or(&id);
        let wm = self.wm_class.as_deref().unwrap_or("").to_lowercase();
        want == id || (!wm.is_empty() && want == wm) || id.ends_with(&format!(".{want}"))
    }

    /// argv from Exec= (field codes dropped, desktop-entry quoting rules).
    pub fn argv(&self) -> Vec<String> {
        exec_argv(&self.exec, &self.name, self.icon.as_deref(), &self.path)
    }

    /// Start the app detached, with extra environment (e.g. the sandbox WAYLAND_DISPLAY); its pid.
    pub fn launch(&self, env: &[(&str, &str)]) -> std::io::Result<u32> {
        use std::os::unix::process::CommandExt;
        let argv = self.argv();
        let Some((prog, args)) = argv.split_first() else {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty Exec"));
        };
        let mut c = std::process::Command::new(prog);
        c.args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        for (k, v) in env {
            c.env(k, v);
        }
        c.env_remove("DESKTOP_STARTUP_ID");
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = c.spawn()?;
        let pid = child.id();
        std::thread::spawn(move || child.wait());
        Ok(pid)
    }
}

/// Settings has no desktop entry: this stands in for it where an `App` is needed (the launch animation).
pub fn settings_app() -> App {
    App {
        id: crate::SETTINGS_APP_ID.into(),
        name: taunus_i18n::t!("apps.settings").into(),
        icon: None,
        exec: "taunus-settings".into(),
        wm_class: Some(crate::SETTINGS_APP_ID.into()),
        path: PathBuf::new(),
        shown: true,
    }
}

/// $XDG_DATA_HOME plus $XDG_DATA_DIRS, most important first.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut v = vec![std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))];
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let sys = if sys.is_empty() { "/usr/local/share:/usr/share".to_string() } else { sys };
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

/// All apps, first definition of a desktop id wins (user overrides system), sorted by name.
pub fn all() -> Vec<App> {
    all_in(&data_dirs())
}

pub fn all_in(dirs: &[PathBuf]) -> Vec<App> {
    let mut by_id: HashMap<String, App> = HashMap::new();
    for d in dirs {
        let apps = d.join("applications");
        let mut files = Vec::new();
        collect(&apps, &mut files);
        for f in files {
            let Ok(rel) = f.strip_prefix(&apps) else { continue };
            let id = rel.to_string_lossy().replace('/', "-");
            if by_id.contains_key(&id) {
                continue;
            }
            if let Some(app) = parse(&f, &id) {
                by_id.insert(id, app);
            }
        }
    }
    let mut v: Vec<App> = by_id.into_values().collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "desktop") {
            out.push(p);
        }
    }
}

fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse the [Desktop Entry] group of one file.
pub fn parse(path: &Path, id: &str) -> Option<App> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_group = false;
    let mut kv: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            kv.entry(k.trim()).or_insert(v.trim());
        }
    }
    if kv.get("Type") != Some(&"Application") {
        return None;
    }
    let yes = |k: &str| kv.get(k).is_some_and(|v| *v == "true");
    let desks = current_desktops();
    let list = |k: &str| {
        kv.get(k).map(|v| {
            v.split(';').map(|s| s.to_lowercase()).filter(|s| !s.is_empty()).collect::<Vec<_>>()
        })
    };
    let mut shown = !yes("NoDisplay") && !yes("Hidden");
    if let Some(only) = list("OnlyShowIn") {
        shown &= desks.iter().any(|d| only.contains(d));
    }
    if let Some(not) = list("NotShowIn") {
        shown &= !desks.iter().any(|d| not.contains(d));
    }
    if let Some(t) = kv.get("TryExec") {
        shown &= which(t).is_some();
    }
    let exec = kv.get("Exec").map(|s| s.to_string()).unwrap_or_default();
    if exec.is_empty() {
        shown = false;
    }
    Some(App {
        id: id.to_string(),
        name: unescape(kv.get("Name").copied().unwrap_or(id)),
        icon: kv.get("Icon").map(|s| s.to_string()).filter(|s| !s.is_empty()),
        exec,
        wm_class: kv.get("StartupWMClass").map(|s| s.to_string()),
        path: path.to_path_buf(),
        shown,
    })
}

fn unescape(s: &str) -> String {
    s.replace("\\s", " ").replace("\\n", "\n").replace("\\t", "\t").replace("\\\\", "\\")
}

fn which(prog: &str) -> Option<PathBuf> {
    if prog.contains('/') {
        return Path::new(prog).exists().then(|| PathBuf::from(prog));
    }
    std::env::var("PATH")
        .unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into())
        .split(':')
        .map(|d| Path::new(d).join(prog))
        .find(|p| p.exists())
}

/// Split Exec= into argv: double quotes group, `\` escapes inside them, field codes dropped
/// (%f %F %u %U and the deprecated ones), %c = name, %i = --icon <icon>, %k = file, %% = %.
pub fn exec_argv(exec: &str, name: &str, icon: Option<&str>, file: &Path) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut have = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                have = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !quoted => {
                if have || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            _ => cur.push(c),
        }
    }
    if have || !cur.is_empty() {
        args.push(cur);
    }
    let mut out = Vec::new();
    for a in args {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            "%i" => {
                if let Some(i) = icon {
                    out.push("--icon".into());
                    out.push(i.into());
                }
            }
            "%c" => out.push(name.into()),
            "%k" => out.push(file.to_string_lossy().into_owned()),
            _ => {
                let s = a
                    .replace("%%", "\u{0}")
                    .replace("%c", name)
                    .replace("%k", &file.to_string_lossy());
                let s: String = {
                    let mut r = String::new();
                    let mut it = s.chars().peekable();
                    while let Some(c) = it.next() {
                        if c == '%' && it.peek().is_some_and(|n| n.is_ascii_alphabetic()) {
                            it.next();
                        } else {
                            r.push(c);
                        }
                    }
                    r
                };
                out.push(s.replace('\u{0}', "%"));
            }
        }
    }
    out
}

/// Find an icon file (PNG or SVG) for a themed icon name or an absolute path.
/// Looks in `themes` (then hicolor) at the size closest to `size`, then /usr/share/pixmaps.
pub fn icon_path(name: &str, size: u32, themes: &[&str]) -> Option<PathBuf> {
    icon_path_in(name, size, themes, &data_dirs())
}

pub fn icon_path_in(name: &str, size: u32, themes: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Path::new(name).exists().then(|| PathBuf::from(name));
    }
    let mut chain: Vec<&str> = themes.to_vec();
    if !chain.contains(&"hicolor") {
        chain.push("hicolor");
    }
    for theme in chain {
        let mut best: Option<(u32, PathBuf)> = None;
        for d in dirs {
            let base = d.join("icons").join(theme);
            let Ok(rd) = std::fs::read_dir(&base) else { continue };
            for e in rd.flatten() {
                let dir_name = e.file_name().to_string_lossy().into_owned();
                // "48x48", "scalable", "symbolic", "48x48@2"
                let dsize = if dir_name == "scalable" {
                    Some(0)
                } else {
                    dir_name.split(['x', '@']).next().and_then(|s| s.parse::<u32>().ok())
                };
                let Some(dsize) = dsize else { continue };
                let Ok(cats) = std::fs::read_dir(e.path()) else { continue };
                for cat in cats.flatten() {
                    for ext in ["svg", "png"] {
                        let f = cat.path().join(format!("{name}.{ext}"));
                        if f.exists() {
                            // scalable fits every size; otherwise prefer the smallest size >= wanted
                            let score = if dsize == 0 {
                                1
                            } else if dsize >= size {
                                dsize - size + 2
                            } else {
                                10_000 + size - dsize
                            };
                            if best.as_ref().is_none_or(|(s, _)| score < *s) {
                                best = Some((score, f));
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, p)) = best {
            return Some(p);
        }
    }
    for d in dirs.iter().map(|d| d.join("pixmaps")).chain([PathBuf::from("/usr/share/pixmaps")]) {
        for ext in ["svg", "png"] {
            let f = d.join(format!("{name}.{ext}"));
            if f.exists() {
                return Some(f);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_shows_taunus_apps_and_the_enabled_ones() {
        let d = tempfile::tempdir().unwrap();
        let mk = |name: &str, body: &str| {
            let p = d.path().join(name);
            std::fs::write(&p, body).unwrap();
            parse(&p, name).unwrap()
        };
        let clock = mk(
            "taunus-alarm.desktop",
            "[Desktop Entry]\nType=Application\nName=Clock\nExec=taunus-alarm\n",
        );
        let by_exec = mk(
            "org.example.Notes.desktop",
            "[Desktop Entry]\nType=Application\nName=Notes\nExec=/usr/local/bin/taunus-notes %u\n",
        );
        let ff = mk(
            "org.mozilla.firefox.desktop",
            "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\n",
        );
        let none: Vec<String> = Vec::new();
        assert!(clock.in_launcher(&none) && by_exec.in_launcher(&none));
        assert!(!ff.in_launcher(&none));
        assert!(ff.in_launcher(&["org.mozilla.firefox.desktop".to_string()]));
    }

    #[test]
    fn exec_parsing() {
        let f = Path::new("/a/b.desktop");
        assert_eq!(exec_argv("firefox %u", "Firefox", None, f), ["firefox"]);
        assert_eq!(
            exec_argv(r#"sh -c "echo \"hi there\"" %F"#, "x", None, f),
            ["sh", "-c", "echo \"hi there\""]
        );
        assert_eq!(
            exec_argv("app %i --name=%c 100%%", "My App", Some("ic"), f),
            ["app", "--icon", "ic", "--name=My App", "100%"]
        );
        assert_eq!(
            exec_argv(r#"/usr/bin/env --unset=X prog --mode=full @@u %U @@"#, "B", None, f),
            ["/usr/bin/env", "--unset=X", "prog", "--mode=full", "@@u", "@@"]
        );
        assert_eq!(exec_argv(r#"prog """#, "x", None, f), ["prog", ""]);
    }

    #[test]
    fn listing_and_matching() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("user");
        let sys = d.path().join("sys");
        for (dir, file, body) in [
            (&sys, "org.mozilla.firefox.desktop", "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nIcon=firefox\nStartupWMClass=firefox\n[Desktop Action new]\nName=New Window\n"),
            (&sys, "hidden.desktop", "[Desktop Entry]\nType=Application\nName=Hidden\nExec=x\nNoDisplay=true\n"),
            (&sys, "foot-server.desktop", "[Desktop Entry]\nType=Application\nName=Foot Server\nExec=foot --server\n"),
            (&sys, "link.desktop", "[Desktop Entry]\nType=Link\nName=Link\n"),
            (&sys, "alpha.desktop", "[Desktop Entry]\nType=Application\nName=alpha\nExec=a\nTryExec=/nonexistent/a\n"),
            (&user, "org.mozilla.firefox.desktop", "[Desktop Entry]\nType=Application\nName=Firefox (mine)\nExec=firefox --mine\n"),
        ] {
            std::fs::create_dir_all(dir.join("applications")).unwrap();
            std::fs::write(dir.join("applications").join(file), body).unwrap();
        }
        let apps = all_in(&[user, sys]);
        let names: Vec<_> = apps.iter().map(|a| (a.name.as_str(), a.should_show())).collect();
        assert_eq!(
            names,
            [("alpha", false), ("Firefox (mine)", true), ("Foot Server", false), ("Hidden", false)]
        );
        let ff = apps.iter().find(|a| a.id == "org.mozilla.firefox.desktop").unwrap();
        assert!(ff.matches("org.mozilla.firefox") && ff.matches("firefox") && !ff.matches("fire"));
    }

    #[test]
    fn icons() {
        let d = tempfile::tempdir().unwrap();
        for p in [
            "icons/hicolor/48x48/apps/a.png",
            "icons/hicolor/128x128/apps/a.png",
            "icons/hicolor/scalable/apps/b.svg",
            "icons/Papirus/64x64/apps/a.svg",
            "pixmaps/c.png",
        ] {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let dirs = [d.path().to_path_buf()];
        let rel = |p: Option<PathBuf>| {
            p.map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(
            rel(icon_path_in("a", 96, &[], &dirs)).as_deref(),
            Some("icons/hicolor/128x128/apps/a.png")
        );
        assert_eq!(
            rel(icon_path_in("a", 96, &["Papirus"], &dirs)).as_deref(),
            Some("icons/Papirus/64x64/apps/a.svg")
        );
        assert_eq!(
            rel(icon_path_in("b", 96, &[], &dirs)).as_deref(),
            Some("icons/hicolor/scalable/apps/b.svg")
        );
        assert_eq!(rel(icon_path_in("c", 96, &[], &dirs)).as_deref(), Some("pixmaps/c.png"));
        assert_eq!(icon_path_in("zzz", 96, &[], &dirs), None);
    }
}
