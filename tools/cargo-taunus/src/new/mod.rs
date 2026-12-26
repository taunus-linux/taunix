//! `cargo taunus new`: a starter project. Without a folder, in a terminal, it asks (wizard.rs); with one, the flags
//! say it all (scripts, tests). Kinds: a GUI app (Rust, Ruby), a service (a background program other programs talk
//! to over a socket) and a skill for the assistant (Ruby), each in its languages (templates.rs).
mod templates;
mod wizard;

use crate::names;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub const DEFAULT_GIT: &str = "https://github.com/taunus-linux/taunix";

/// Where the framework crates (Rust apps) and the Ruby SDK (Ruby apps) come from.
#[derive(Clone, Debug)]
pub enum Sdk {
    Path(PathBuf),
    Git(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    App,
    Service,
    Skill,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind, String> {
        match s {
            "app" | "gui" => Ok(Kind::App),
            "service" => Ok(Kind::Service),
            "skill" => Ok(Kind::Skill),
            other => Err(format!("unknown kind \"{other}\": app, service or skill")),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::App => "GUI app",
            Kind::Service => "service",
            Kind::Skill => "skill for the assistant",
        }
    }

    /// The languages this kind can be written in (C# windows are not there yet).
    pub fn langs(self) -> &'static [Lang] {
        match self {
            Kind::App => &[Lang::Rust, Lang::Ruby],
            // they run in the sandbox of taunus-skillsd, with the system's Ruby
            Kind::Skill => &[Lang::Ruby],
            Kind::Service => &[Lang::Rust, Lang::Ruby, Lang::CSharp],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Rust,
    CSharp,
    Ruby,
}

impl Lang {
    pub fn parse(s: &str) -> Result<Lang, String> {
        match s {
            "rust" | "rs" => Ok(Lang::Rust),
            "csharp" | "cs" | "c#" => Ok(Lang::CSharp),
            "ruby" | "rb" => Ok(Lang::Ruby),
            other => Err(format!("unknown language \"{other}\": rust, csharp or ruby")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::CSharp => "C#",
            Lang::Ruby => "Ruby",
        }
    }
}

/// Everything a project is made from.
#[derive(Clone, Debug)]
pub struct Plan {
    pub kind: Kind,
    pub lang: Lang,
    pub dir: PathBuf,
    pub name: String,
    pub app_id: String,
    pub title: String,
    pub socket: String,
    pub description: String,
    /// apps only
    pub sdk: Option<Sdk>,
}

impl Plan {
    /// The defaults one name gives.
    pub fn new(kind: Kind, lang: Lang, dir: PathBuf, name: &str) -> Plan {
        let pascal = names::pascal(name);
        Plan {
            kind,
            lang,
            dir,
            name: name.into(),
            app_id: format!("com.example.{pascal}"),
            title: pascal,
            socket: format!("{name}.sock"),
            description: format!(
                "Greets a person by name. Use it when someone asks {name} to say hello."
            ),
            sdk: None,
        }
    }

    /// The paths it will write, relative to its folder.
    pub fn files(&self) -> Vec<String> {
        templates::files(self.kind, self.lang)
            .iter()
            .map(|(rel, _, _)| templates::fill(self, rel))
            .collect()
    }

    pub fn check(&self) -> Result<(), String> {
        names::check_package(&self.name)?;
        names::check_app_id(&self.app_id)?;
        if !self.kind.langs().contains(&self.lang) {
            return Err(format!(
                "a {} cannot be written in {} yet",
                self.kind.label(),
                self.lang.name()
            ));
        }
        if self.dir.exists() {
            return Err(format!("{} exists already", self.dir.display()));
        }
        match (&self.kind, &self.lang, &self.sdk) {
            (Kind::App, Lang::Ruby, Some(Sdk::Path(root)))
                if !root.join("sdk/ruby/lib/taunus/ui.rb").is_file() =>
            {
                Err(format!(
                    "{} is not a checkout of taunix (no sdk/ruby/lib/taunus/ui.rb)",
                    root.display()
                ))
            }
            (Kind::App, Lang::Ruby, Some(Sdk::Git(_)) | None) => {
                Err("Ruby apps need the SDK as files: --sdk-path DIR (a checkout of taunix)".into())
            }
            _ => Ok(()),
        }
    }

    pub fn write(&self) -> Result<(), String> {
        self.check()?;
        for (rel, text, exec) in templates::files(self.kind, self.lang) {
            write_file(&self.dir, &templates::fill(self, rel), &templates::fill(self, text), exec)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn example(kind: Kind, lang: Lang) -> Plan {
        let mut p = Plan::new(kind, lang, "/nonexistent/weather-now".into(), "weather-now");
        p.app_id = "com.example.Weather".into();
        p.sdk = Some(Sdk::Path("/src/taunix".into()));
        p
    }
}

/// A checkout of taunix to offer by default: TAUNUS_SDK, else the one this tool was built from (if it is still there).
pub fn default_checkout() -> Option<PathBuf> {
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::env::var_os("TAUNUS_SDK")
        .map(PathBuf::from)
        .into_iter()
        .chain([built])
        .find(|p| p.join("sdk/ruby/lib").is_dir())
        .and_then(|p| p.canonicalize().ok())
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        if !std::io::stdin().is_terminal() {
            return Err(
                "which folder? cargo taunus new PATH (or run it in a terminal to be asked)".into(),
            );
        }
        let Some(plan) = wizard::ask()? else { return Ok(()) };
        return create(&plan);
    }
    let (mut path, mut id, mut sdk, mut lang, mut kind) = (None, None, None, Lang::Rust, Kind::App);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| it.next().cloned().ok_or(format!("{what} needs a value"));
        match a.as_str() {
            "--id" => id = Some(value("--id")?),
            "--lang" => lang = Lang::parse(&value("--lang")?)?,
            "--kind" => kind = Kind::parse(&value("--kind")?)?,
            "--sdk-path" => {
                sdk = Some(Sdk::Path(
                    Path::new(&value("--sdk-path")?).canonicalize().map_err(|e| e.to_string())?,
                ))
            }
            "--sdk-git" => sdk = Some(Sdk::Git(value("--sdk-git")?)),
            p if !p.starts_with('-') && path.is_none() => path = Some(PathBuf::from(p)),
            other => return Err(format!("unexpected \"{other}\"")),
        }
    }
    let path = path.ok_or("which folder? cargo taunus new PATH")?;
    let name =
        path.file_name().and_then(|n| n.to_str()).ok_or("the folder needs a name")?.to_string();
    let mut plan = Plan::new(kind, lang, path, &name);
    if let Some(id) = id {
        plan.app_id = id;
    }
    if kind == Kind::App {
        plan.sdk = Some(sdk.unwrap_or_else(|| Sdk::Git(DEFAULT_GIT.into())));
    } else if kind == Kind::Skill {
        // trying it on the PC needs the Ruby SDK's files
        plan.sdk = sdk.or_else(|| default_checkout().map(Sdk::Path));
    }
    create(&plan)
}

fn create(plan: &Plan) -> Result<(), String> {
    plan.write()?;
    println!(
        "created {} ({} in {}, app ID {}); try: {}",
        plan.dir.display(),
        plan.kind.label(),
        plan.lang.name(),
        plan.app_id,
        templates::next_steps(plan)
    );
    Ok(())
}

fn write_file(root: &Path, rel: &str, text: &str, exec: bool) -> Result<(), String> {
    let to = root.join(rel);
    std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| format!("{}: {e}", to.display()))?;
    std::fs::write(&to, text).map_err(|e| format!("{}: {e}", to.display()))?;
    if exec {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert!(matches!(Lang::parse("rb"), Ok(Lang::Ruby)));
        assert!(Lang::parse("python").is_err());
        assert!(matches!(Kind::parse("service"), Ok(Kind::Service)));
        assert!(Kind::parse("widget").is_err());
    }

    #[test]
    fn plans_are_checked() {
        let mut p = Plan::example(Kind::App, Lang::CSharp);
        assert!(p.check().is_err(), "no C# windows yet");
        p.lang = Lang::Rust;
        p.app_id = "nodots".into();
        assert!(p.check().is_err());
        let mut r = Plan::example(Kind::App, Lang::Ruby);
        r.sdk = Some(Sdk::Git("x".into()));
        assert!(r.check().is_err(), "Ruby apps need a checkout");
    }

    #[test]
    fn writes_every_kind() {
        let d = std::env::temp_dir().join(format!("cargo-taunus-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for kind in [Kind::Service, Kind::Skill] {
            for &lang in kind.langs() {
                let mut p = Plan::example(kind, lang);
                p.dir = d.join(format!("{kind:?}-{lang:?}").to_lowercase());
                p.write().unwrap();
                for f in p.files() {
                    assert!(p.dir.join(&f).is_file(), "{f}");
                }
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
